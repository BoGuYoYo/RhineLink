pub mod api;
pub mod apps;
pub mod conf;
pub mod installer;

use crate::error::{AppError, AppResult};

const KEYRING_SERVICE: &str = "RhineLink";
const KEYRING_SUNSHINE_PW: &str = "sunshine-api-password";

pub fn store_sunshine_password(password: &str) -> AppResult<()> {
    let entry = keyring::Entry::new(KEYRING_SERVICE, KEYRING_SUNSHINE_PW)
        .map_err(|e| AppError::Sunshine(format!("初始化凭据管理器失败: {e}")))?;
    entry
        .set_password(password)
        .map_err(|e| AppError::Sunshine(format!("保存 Sunshine 密码到凭据管理器失败: {e}")))?;
    Ok(())
}

pub fn load_sunshine_password() -> AppResult<Option<String>> {
    let entry = keyring::Entry::new(KEYRING_SERVICE, KEYRING_SUNSHINE_PW)
        .map_err(|e| AppError::Sunshine(format!("初始化凭据管理器失败: {e}")))?;
    match entry.get_password() {
        Ok(pw) => Ok(Some(pw)),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(e) => Err(AppError::Sunshine(format!("读取 Sunshine 密码失败: {e}"))),
    }
}
