use serde::Serialize;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum AppError {
    #[error("I/O 错误: {0}")]
    Io(#[from] std::io::Error),

    #[error("配置错误: {0}")]
    Config(String),

    #[error("Tailscale 错误: {0}")]
    Tailscale(String),

    #[error("Sunshine 错误: {0}")]
    Sunshine(String),

    #[error("Moonlight 错误: {0}")]
    Moonlight(String),

    #[error("Agent 控制通道错误: {0}")]
    Agent(String),

    #[error("鉴权失败: {0}")]
    Auth(String),

    #[error("显示器管理错误: {0}")]
    Display(String),

    #[error("文件传输错误: {0}")]
    Transfer(String),

    #[error("电源/唤醒错误: {0}")]
    Power(String),

    #[error("提权操作失败: {0}")]
    Elevation(String),

    #[error("未找到资源: {0}")]
    NotFound(String),

    #[error("参数无效: {0}")]
    InvalidInput(String),

    #[error("网络请求错误: {0}")]
    Http(#[from] reqwest::Error),

    #[error("序列化错误: {0}")]
    Serde(#[from] serde_json::Error),

    #[error("内部错误: {0}")]
    Other(String),
}

impl Serialize for AppError {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        serializer.serialize_str(&self.to_string())
    }
}

pub type AppResult<T> = Result<T, AppError>;
