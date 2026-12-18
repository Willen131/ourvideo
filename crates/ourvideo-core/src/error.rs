use thiserror::Error;

pub type Result<T> = std::result::Result<T, OurVideoError>;

#[derive(Debug, Error)]
pub enum OurVideoError {
    #[error("invalid scene IR: {0}")]
    InvalidScene(String),

    #[error("not found: {0}")]
    NotFound(String),

    #[error("property locked by human: layer={layer_id} property={property_path}")]
    HumanLocked {
        layer_id: String,
        property_path: String,
    },

    #[error("epoch conflict: expected={expected} actual={actual}")]
    EpochConflict { expected: u64, actual: u64 },

    #[error("unauthorized: {0}")]
    Unauthorized(String),

    #[error("protocol error: {0}")]
    Protocol(String),

    #[error("path traversal rejected: {0}")]
    PathViolation(String),

    #[error("render error: {0}")]
    Render(String),

    #[error("openfx error ({code}): {message}")]
    OpenFx { code: i32, message: String },

    #[error("interchange error: {0}")]
    Interchange(String),

    #[error("baker error: {0}")]
    Baker(String),

    #[error("io error: {0}")]
    Io(#[from] std::io::Error),

    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
}
