use crate::error::{AppError, AppResult};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;

/// 使用 Windows DPAPI (CryptProtectData) 将敏感字节加密并绑定至当前用户账户
#[cfg(windows)]
pub fn dpapi_protect(plaintext: &[u8]) -> AppResult<Vec<u8>> {
    use windows::Win32::Foundation::LocalFree;
    use windows::Win32::Security::Cryptography::{
        CryptProtectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };

    let in_blob = CRYPT_INTEGER_BLOB {
        cbData: plaintext.len() as u32,
        pbData: plaintext.as_ptr() as *mut u8,
    };
    let mut out_blob = CRYPT_INTEGER_BLOB::default();

    unsafe {
        CryptProtectData(
            &in_blob,
            windows::core::PCWSTR::null(),
            None,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out_blob,
        )
        .map_err(|e| AppError::Auth(format!("DPAPI 加密失败: {e}")))?;

        let slice = std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize);
        let result = slice.to_vec();
        let _ = LocalFree(windows::Win32::Foundation::HLOCAL(out_blob.pbData as *mut _));
        Ok(result)
    }
}

#[cfg(not(windows))]
pub fn dpapi_protect(plaintext: &[u8]) -> AppResult<Vec<u8>> {
    Ok(plaintext.to_vec())
}

/// 使用 Windows DPAPI (CryptUnprotectData) 解密绑定至当前用户账户的敏感字节
#[cfg(windows)]
pub fn dpapi_unprotect(ciphertext: &[u8]) -> AppResult<Vec<u8>> {
    use windows::Win32::Foundation::LocalFree;
    use windows::Win32::Security::Cryptography::{
        CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };

    let in_blob = CRYPT_INTEGER_BLOB {
        cbData: ciphertext.len() as u32,
        pbData: ciphertext.as_ptr() as *mut u8,
    };
    let mut out_blob = CRYPT_INTEGER_BLOB::default();

    unsafe {
        CryptUnprotectData(
            &in_blob,
            None,
            None,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out_blob,
        )
        .map_err(|e| AppError::Auth(format!("DPAPI 解密失败: {e}")))?;

        let slice = std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize);
        let result = slice.to_vec();
        let _ = LocalFree(windows::Win32::Foundation::HLOCAL(out_blob.pbData as *mut _));
        Ok(result)
    }
}

#[cfg(not(windows))]
pub fn dpapi_unprotect(ciphertext: &[u8]) -> AppResult<Vec<u8>> {
    Ok(ciphertext.to_vec())
}

/// 将文件 ACL 收紧为仅当前用户完全控制（移除继承权限）
#[cfg(windows)]
pub fn restrict_file_to_current_user(path: &Path) -> AppResult<()> {
    use std::os::windows::process::CommandExt;
    use std::process::Command;

    let user = std::env::var("USERNAME")
        .map_err(|_| AppError::Auth("无法获取当前 Windows 用户名以设置文件 ACL".to_string()))?;
    let grant = format!("{user}:(F)");
    let out = Command::new("icacls")
        .arg(path)
        .args(["/inheritance:r", "/grant:r", &grant])
        .creation_flags(0x0800_0000)
        .output()?;
    if !out.status.success() {
        return Err(AppError::Auth(format!(
            "设置密钥文件 ACL 失败: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        )));
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn restrict_file_to_current_user(_path: &Path) -> AppResult<()> {
    Ok(())
}

/// 校验敏感文件的 Windows ACL 不包含宽泛用户组（Everyone / Users / Authenticated Users）
#[cfg(windows)]
pub fn verify_file_acl_restrictive(path: &Path) -> AppResult<()> {
    use std::os::windows::process::CommandExt;
    use std::process::Command;

    let out = Command::new("icacls")
        .arg(path)
        .creation_flags(0x0800_0000)
        .output()?;
    if !out.status.success() {
        return Err(AppError::Auth("无法读取密钥文件 ACL 权限".to_string()));
    }
    let text = String::from_utf8_lossy(&out.stdout).to_lowercase();
    let forbidden = [
        "everyone:",
        "builtin\\users:",
        "nt authority\\authenticated users:",
        "s-1-1-0:",
        "s-1-5-11:",
    ];
    for group in forbidden {
        if text.contains(group) {
            return Err(AppError::Auth(format!(
                "拒绝加载密钥文件 {}：文件权限过宽（包含 {group}），请重置权限或重新生成身份密钥",
                path.display()
            )));
        }
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn verify_file_acl_restrictive(_path: &Path) -> AppResult<()> {
    Ok(())
}

/// 覆写清零后再删除敏感文件
pub fn secure_wipe_and_remove(path: &Path) {
    if let Ok(meta) = fs::metadata(path) {
        let len = meta.len() as usize;
        if let Ok(mut f) = OpenOptions::new().write(true).open(path) {
            let zeros = vec![0u8; len.min(64 * 1024)];
            let mut remaining = len;
            while remaining > 0 {
                let n = remaining.min(zeros.len());
                if f.write_all(&zeros[..n]).is_err() {
                    break;
                }
                remaining -= n;
            }
            let _ = f.flush();
        }
    }
    let _ = fs::remove_file(path);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dpapi_roundtrip_and_acl_enforcement() {
        let secret = b"rhinelink-32-byte-ed25519-secret";
        let encrypted = dpapi_protect(secret).expect("dpapi protect");
        assert_ne!(encrypted.as_slice(), secret);
        let decrypted = dpapi_unprotect(&encrypted).expect("dpapi unprotect");
        assert_eq!(decrypted.as_slice(), secret);

        let tmp = std::env::temp_dir().join(format!("rl-acl-{}.bin", uuid::Uuid::new_v4()));
        fs::write(&tmp, &encrypted).unwrap();
        restrict_file_to_current_user(&tmp).expect("restrict acl");
        verify_file_acl_restrictive(&tmp).expect("acl should be restrictive");
        secure_wipe_and_remove(&tmp);
        assert!(!tmp.exists());
    }
}
