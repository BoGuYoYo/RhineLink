use crate::error::{AppError, AppResult};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

/// 返回 Windows System32 下系统工具的绝对路径，防止从当前目录或应用目录劫持裸命令名（CWD Binary Planting）
#[cfg(windows)]
pub fn system32_exe(exe_name: &str) -> PathBuf {
    if let Some(root) = std::env::var_os("SystemRoot") {
        let candidate = PathBuf::from(root).join("System32").join(exe_name);
        if candidate.is_file() {
            return candidate;
        }
    }
    PathBuf::from(r"C:\Windows\System32").join(exe_name)
}

#[cfg(not(windows))]
pub fn system32_exe(exe_name: &str) -> PathBuf {
    PathBuf::from(exe_name)
}

/// 易失性清零敏感内存缓冲区，避免被编译器优化消除
fn volatile_zero(buf: &mut [u8]) {
    for b in buf.iter_mut() {
        unsafe {
            std::ptr::write_volatile(b, 0);
        }
    }
    std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
}

/// 使用 Windows DPAPI (CryptProtectData) 将敏感字节加密并绑定至当前用户账户
#[cfg(windows)]
pub fn dpapi_protect(plaintext: &[u8]) -> AppResult<Vec<u8>> {
    use windows::Win32::Foundation::LocalFree;
    use windows::Win32::Security::Cryptography::{
        CryptProtectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };

    let cb_data = u32::try_from(plaintext.len())
        .map_err(|_| AppError::Auth("DPAPI 输入长度超出 32 位上限".to_string()))?;

    let mut empty_sentinel: u8 = 0;
    let in_blob = CRYPT_INTEGER_BLOB {
        cbData: cb_data,
        pbData: if plaintext.is_empty() {
            &mut empty_sentinel as *mut u8
        } else {
            plaintext.as_ptr() as *mut u8
        },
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

        let result = if out_blob.pbData.is_null() || out_blob.cbData == 0 {
            Vec::new()
        } else {
            std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize).to_vec()
        };
        if !out_blob.pbData.is_null() {
            let _ = LocalFree(windows::Win32::Foundation::HLOCAL(out_blob.pbData as *mut _));
        }
        Ok(result)
    }
}

#[cfg(not(windows))]
pub fn dpapi_protect(_plaintext: &[u8]) -> AppResult<Vec<u8>> {
    Err(AppError::Auth(
        "当前非 Windows 平台不支持 DPAPI，拒绝明文落盘敏感密钥".to_string(),
    ))
}

/// 使用 Windows DPAPI (CryptUnprotectData) 解密绑定至当前用户账户的敏感字节（并在释放前清零堆缓冲区）
#[cfg(windows)]
pub fn dpapi_unprotect(ciphertext: &[u8]) -> AppResult<Vec<u8>> {
    use windows::Win32::Foundation::LocalFree;
    use windows::Win32::Security::Cryptography::{
        CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };

    let cb_data = u32::try_from(ciphertext.len())
        .map_err(|_| AppError::Auth("DPAPI 密文长度超出 32 位上限".to_string()))?;

    let mut empty_sentinel: u8 = 0;
    let in_blob = CRYPT_INTEGER_BLOB {
        cbData: cb_data,
        pbData: if ciphertext.is_empty() {
            &mut empty_sentinel as *mut u8
        } else {
            ciphertext.as_ptr() as *mut u8
        },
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

        let result = if out_blob.pbData.is_null() || out_blob.cbData == 0 {
            Vec::new()
        } else {
            let slice = std::slice::from_raw_parts_mut(out_blob.pbData, out_blob.cbData as usize);
            let out = slice.to_vec();
            volatile_zero(slice);
            out
        };
        if !out_blob.pbData.is_null() {
            let _ = LocalFree(windows::Win32::Foundation::HLOCAL(out_blob.pbData as *mut _));
        }
        Ok(result)
    }
}

#[cfg(not(windows))]
pub fn dpapi_unprotect(_ciphertext: &[u8]) -> AppResult<Vec<u8>> {
    Err(AppError::Auth(
        "当前非 Windows 平台不支持 DPAPI 解密".to_string(),
    ))
}

/// 查询当前进程 Token 的用户 SID 字符串（例如 `S-1-5-21-...`），不依赖可被篡改的环境变量或系统语言
#[cfg(windows)]
fn current_user_sid_string() -> AppResult<String> {
    use windows::core::PWSTR;
    use windows::Win32::Foundation::{CloseHandle, HANDLE, HLOCAL, LocalFree};
    use windows::Win32::Security::Authorization::ConvertSidToStringSidW;
    use windows::Win32::Security::{GetTokenInformation, TokenUser, TOKEN_QUERY, TOKEN_USER};
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token)
            .map_err(|e| AppError::Auth(format!("OpenProcessToken 失败: {e}")))?;

        let mut needed: u32 = 0;
        let _ = GetTokenInformation(token, TokenUser, None, 0, &mut needed);
        if needed == 0 {
            let _ = CloseHandle(token);
            return Err(AppError::Auth("获取当前用户 Token 信息长度失败".to_string()));
        }

        let mut buf = vec![0u8; needed as usize];
        let ok = GetTokenInformation(
            token,
            TokenUser,
            Some(buf.as_mut_ptr() as *mut _),
            needed,
            &mut needed,
        );
        let _ = CloseHandle(token);
        ok.map_err(|e| AppError::Auth(format!("GetTokenInformation(TokenUser) 失败: {e}")))?;

        let token_user = &*(buf.as_ptr() as *const TOKEN_USER);
        let mut sid_str = PWSTR::null();
        ConvertSidToStringSidW(token_user.User.Sid, &mut sid_str)
            .map_err(|e| AppError::Auth(format!("ConvertSidToStringSidW 失败: {e}")))?;

        let rendered = sid_str
            .to_string()
            .map_err(|e| AppError::Auth(format!("解析用户 SID 字符串失败: {e}")));
        let _ = LocalFree(HLOCAL(sid_str.0 as *mut _));
        rendered
    }
}

/// 通过 Win32 SetNamedSecurityInfoW 将文件 DACL 收紧为严格受保护白名单（仅当前用户 SID 与 SYSTEM，完全禁用继承）
#[cfg(windows)]
pub fn restrict_file_to_current_user(path: &Path) -> AppResult<()> {
    use windows::core::{HSTRING, PCWSTR};
    use windows::Win32::Foundation::{BOOL, HLOCAL, LocalFree};
    use windows::Win32::Security::Authorization::{
        ConvertStringSecurityDescriptorToSecurityDescriptorW, SetNamedSecurityInfoW,
        SDDL_REVISION_1, SE_FILE_OBJECT,
    };
    use windows::Win32::Security::{
        GetSecurityDescriptorDacl, ACL, DACL_SECURITY_INFORMATION,
        PROTECTED_DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR,
    };

    let user_sid = current_user_sid_string()?;
    // D:P = Protected DACL（拒绝继承），仅允许当前用户 SID 与 SYSTEM 完全控制
    let sddl = format!("D:P(A;;FA;;;{user_sid})(A;;FA;;;SY)");
    let sddl_h = HSTRING::from(&sddl);
    let path_h = HSTRING::from(path.as_os_str());

    unsafe {
        let mut sd = PSECURITY_DESCRIPTOR::default();
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            PCWSTR(sddl_h.as_ptr()),
            SDDL_REVISION_1,
            &mut sd,
            None,
        )
        .map_err(|e| AppError::Auth(format!("构造文件 SDDL 安全描述符失败: {e}")))?;

        let mut dacl_present = BOOL(0);
        let mut dacl_defaulted = BOOL(0);
        let mut dacl_ptr: *mut ACL = std::ptr::null_mut();
        let dacl_res = GetSecurityDescriptorDacl(
            sd,
            &mut dacl_present,
            &mut dacl_ptr,
            &mut dacl_defaulted,
        );

        let set_res = if let Err(e) = dacl_res {
            Err(AppError::Auth(format!("读取 SDDL DACL 失败: {e}")))
        } else if !dacl_present.as_bool() || dacl_ptr.is_null() {
            Err(AppError::Auth("生成的 SDDL 缺少有效 DACL".to_string()))
        } else {
            let err = SetNamedSecurityInfoW(
                PCWSTR(path_h.as_ptr()),
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
                None,
                None,
                Some(dacl_ptr),
                None,
            );
            if err.0 == 0 {
                Ok(())
            } else {
                Err(AppError::Auth(format!(
                    "设置密钥文件受限 DACL 失败 (Win32 错误码 {})",
                    err.0
                )))
            }
        };

        let _ = LocalFree(HLOCAL(sd.0));
        set_res
    }
}

#[cfg(not(windows))]
pub fn restrict_file_to_current_user(path: &Path) -> AppResult<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
        return Ok(());
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        Err(AppError::Auth("当前平台无法收紧密钥文件权限".to_string()))
    }
}

/// 原子创建仅当前用户可访问的密钥文件（先在同目录临时文件设置受限 DACL，再写入并原子替换，消除落盘 TOCTOU）
pub fn write_restricted_secret_file(path: &Path, data: &[u8]) -> AppResult<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    let tmp = path.with_file_name(format!(".secret.{}.tmp", uuid::Uuid::new_v4().simple()));
    let res = (|| -> AppResult<()> {
        // 先创建空文件并立刻收紧 DACL，再写入敏感内容，避免宽权限窗口
        {
            let _ = OpenOptions::new().create_new(true).write(true).open(&tmp)?;
        }
        restrict_file_to_current_user(&tmp)?;
        {
            let mut f = OpenOptions::new().write(true).truncate(true).open(&tmp)?;
            f.write_all(data)?;
            f.flush()?;
            f.sync_all()?;
        }
        if let Err(e) = fs::rename(&tmp, path) {
            // Windows 上若目标已存在则先删再移
            if path.exists() {
                let _ = fs::remove_file(path);
                fs::rename(&tmp, path)?;
            } else {
                return Err(AppError::Io(e));
            }
        }
        restrict_file_to_current_user(path)?;
        Ok(())
    })();

    if let Err(e) = res {
        secure_wipe_and_remove(&tmp);
        return Err(e);
    }
    Ok(())
}

/// 严格白名单校验敏感文件的 Windows DACL：
/// 使用 Win32 GetNamedSecurityInfoW 遍历所有 ACCESS_ALLOWED_ACE 的 SID（与系统语言和编码完全无关），
/// 仅允许当前用户 SID、SYSTEM (S-1-5-18) 和 BUILTIN\Administrators (S-1-5-32-544)。
#[cfg(windows)]
pub fn verify_file_acl_restrictive(path: &Path) -> AppResult<()> {
    use windows::core::{HSTRING, PCWSTR, PWSTR};
    use windows::Win32::Foundation::{HLOCAL, LocalFree};
    use windows::Win32::Security::Authorization::{
        ConvertSidToStringSidW, GetNamedSecurityInfoW, SE_FILE_OBJECT,
    };
    use windows::Win32::Security::{
        GetAce, GetAclInformation, AclSizeInformation, ACCESS_ALLOWED_ACE, ACL,
        ACL_SIZE_INFORMATION, DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID,
    };

    let current_sid = current_user_sid_string()?;
    let path_h = HSTRING::from(path.as_os_str());

    unsafe {
        let mut dacl: *mut ACL = std::ptr::null_mut();
        let mut sd = PSECURITY_DESCRIPTOR::default();
        let err = GetNamedSecurityInfoW(
            PCWSTR(path_h.as_ptr()),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            None,
            None,
            Some(&mut dacl),
            None,
            &mut sd,
        );
        if err.0 != 0 {
            return Err(AppError::Auth(format!(
                "无法读取密钥文件安全描述符 (Win32 错误码 {})",
                err.0
            )));
        }

        let check_res = (|| -> AppResult<()> {
            if dacl.is_null() {
                return Err(AppError::Auth(
                    "拒绝加载密钥文件：NULL DACL 允许所有用户访问".to_string(),
                ));
            }

            let mut info = ACL_SIZE_INFORMATION::default();
            GetAclInformation(
                dacl,
                &mut info as *mut _ as *mut _,
                std::mem::size_of::<ACL_SIZE_INFORMATION>() as u32,
                AclSizeInformation,
            )
            .map_err(|e| AppError::Auth(format!("读取密钥文件 DACL 信息失败: {e}")))?;

            for idx in 0..info.AceCount {
                let mut ace_ptr: *mut std::ffi::c_void = std::ptr::null_mut();
                GetAce(dacl, idx, &mut ace_ptr)
                    .map_err(|e| AppError::Auth(format!("读取 DACL ACE 失败: {e}")))?;
                if ace_ptr.is_null() {
                    continue;
                }
                let header = &*(ace_ptr as *const windows::Win32::Security::ACE_HEADER);
                // 0 = ACCESS_ALLOWED_ACE_TYPE
                if header.AceType != 0 {
                    continue;
                }
                let allowed_ace = &*(ace_ptr as *const ACCESS_ALLOWED_ACE);
                let sid_ptr = PSID(&allowed_ace.SidStart as *const u32 as *mut _);
                let mut sid_pwstr = PWSTR::null();
                ConvertSidToStringSidW(sid_ptr, &mut sid_pwstr)
                    .map_err(|e| AppError::Auth(format!("解析 ACE SID 失败: {e}")))?;
                let sid_str = sid_pwstr.to_string().unwrap_or_default();
                let _ = LocalFree(HLOCAL(sid_pwstr.0 as *mut _));

                let allowed = sid_str.eq_ignore_ascii_case(&current_sid)
                    || sid_str.eq_ignore_ascii_case("S-1-5-18") // LOCAL SYSTEM
                    || sid_str.eq_ignore_ascii_case("S-1-5-32-544"); // BUILTIN\Administrators
                if !allowed {
                    return Err(AppError::Auth(format!(
                        "拒绝加载密钥文件 {}：包含非当前用户的宽泛权限 SID ({sid_str})",
                        path.display()
                    )));
                }
            }
            Ok(())
        })();

        if !sd.0.is_null() {
            let _ = LocalFree(HLOCAL(sd.0));
        }
        check_res
    }
}

#[cfg(not(windows))]
pub fn verify_file_acl_restrictive(path: &Path) -> AppResult<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::symlink_metadata(path)?.permissions().mode();
        if mode & 0o077 != 0 {
            return Err(AppError::Auth(format!(
                "拒绝加载密钥文件 {}：权限 {:o} 过于宽松（要求 0600）",
                path.display(),
                mode & 0o777
            )));
        }
        return Ok(());
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        Err(AppError::Auth("当前平台无法验证密钥文件权限".to_string()))
    }
}

/// 覆写清零并 sync_all 后再删除敏感文件（使用 symlink_metadata 不跟随符号链接）
pub fn secure_wipe_and_remove(path: &Path) {
    if let Ok(meta) = fs::symlink_metadata(path) {
        if meta.file_type().is_file() {
            let len = meta.len();
            if let Ok(mut f) = OpenOptions::new().write(true).open(path) {
                let zeros = vec![0u8; (len.min(64 * 1024)) as usize];
                let mut remaining = len;
                while remaining > 0 {
                    let n = remaining.min(zeros.len() as u64) as usize;
                    if f.write_all(&zeros[..n]).is_err() {
                        break;
                    }
                    remaining -= n as u64;
                }
                let _ = f.flush();
                let _ = f.sync_all();
            }
        }
    }
    let _ = fs::remove_file(path);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dpapi_roundtrip_empty_and_acl_enforcement() {
        let secret = b"rhinelink-32-byte-ed25519-secret";
        let encrypted = dpapi_protect(secret).expect("dpapi protect");
        assert_ne!(encrypted.as_slice(), secret);
        let decrypted = dpapi_unprotect(&encrypted).expect("dpapi unprotect");
        assert_eq!(decrypted.as_slice(), secret);

        // 空字节加解密不应触发空指针 UB
        let empty_enc = dpapi_protect(&[]).expect("dpapi empty protect");
        let empty_dec = dpapi_unprotect(&empty_enc).expect("dpapi empty unprotect");
        assert!(empty_dec.is_empty());

        let tmp = std::env::temp_dir().join(format!("rl-acl-{}.bin", uuid::Uuid::new_v4()));
        write_restricted_secret_file(&tmp, &encrypted).expect("write restricted file");
        verify_file_acl_restrictive(&tmp).expect("acl should be restrictive");
        secure_wipe_and_remove(&tmp);
        assert!(!tmp.exists());
    }
}
