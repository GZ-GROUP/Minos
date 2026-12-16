//! Error type shared by every app command. Serialized as `{ code, message }`; the
//! frontend translates `code` and may show `message` as technical detail.

use std::io;

use serde::Serialize;

#[derive(Debug, Serialize, PartialEq, Eq, Clone, Copy)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    NotFound,
    Exists,
    PermissionDenied,
    InvalidName,
    InvalidInput,
    OutsideHome,
    NotEmpty,
    InvalidPdf,
    ConversionFailed,
    UnsupportedFormat,
    Unreachable,
    AuthFailed,
    HostKeyChanged,
    NotConnected,
    Timeout,
    InvalidRepositoryUrl,
    InvalidModule,
    UnsupportedPlatform,
    RateLimited,
    DuplicateName,
    KeychainUnavailable,
    TransferCancelled,
    Io,
}

#[derive(Debug, Serialize)]
pub struct AppError {
    pub code: ErrorCode,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fingerprint: Option<String>,
}

impl AppError {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            fingerprint: None,
        }
    }

    pub fn with_fingerprint(
        code: ErrorCode,
        message: impl Into<String>,
        fingerprint: impl Into<String>,
    ) -> Self {
        Self {
            code,
            message: message.into(),
            fingerprint: Some(fingerprint.into()),
        }
    }
}

impl From<io::Error> for AppError {
    fn from(error: io::Error) -> Self {
        let code = match error.kind() {
            io::ErrorKind::NotFound => ErrorCode::NotFound,
            io::ErrorKind::AlreadyExists => ErrorCode::Exists,
            io::ErrorKind::PermissionDenied => ErrorCode::PermissionDenied,
            io::ErrorKind::DirectoryNotEmpty => ErrorCode::NotEmpty,
            io::ErrorKind::TimedOut => ErrorCode::Timeout,
            _ => ErrorCode::Io,
        };
        Self::new(code, error.to_string())
    }
}

impl From<lopdf::Error> for AppError {
    fn from(error: lopdf::Error) -> Self {
        match error {
            lopdf::Error::IO(io) => io.into(),
            other => Self::new(ErrorCode::InvalidPdf, other.to_string()),
        }
    }
}

impl From<rusqlite::Error> for AppError {
    fn from(error: rusqlite::Error) -> Self {
        let code = match &error {
            rusqlite::Error::QueryReturnedNoRows => ErrorCode::NotFound,
            rusqlite::Error::SqliteFailure(failure, _)
                if failure.code == rusqlite::ErrorCode::ConstraintViolation =>
            {
                ErrorCode::Exists
            }
            _ => ErrorCode::Io,
        };
        Self::new(code, error.to_string())
    }
}

impl From<serde_json::Error> for AppError {
    fn from(error: serde_json::Error) -> Self {
        Self::new(ErrorCode::Io, error.to_string())
    }
}

impl std::fmt::Display for AppError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for AppError {}

pub type AppResult<T> = Result<T, AppError>;
