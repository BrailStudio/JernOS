use thiserror::Error;

#[derive(Debug, Error)]
pub enum AgentError {
    #[error("model error: {0}")]
    Provider(String),
    #[error("network error: {0}")]
    Net(#[from] reqwest::Error),
    #[error("not enough free memory (need about {need_mb} MB, have {have_mb} MB). Press Free RAM or close an app.")]
    LowMemory { need_mb: u64, have_mb: u64 },
    #[error("{0}")]
    Tool(String),
    #[error("database error: {0}")]
    Db(#[from] rusqlite::Error),
    #[error("file error: {0}")]
    Io(#[from] std::io::Error),
}

pub type Result<T> = std::result::Result<T, AgentError>;
