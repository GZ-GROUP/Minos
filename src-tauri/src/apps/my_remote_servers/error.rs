//! Internal errors are typed with `thiserror` and converted once into the
//! scaffold's serializable `AppError` before crossing the IPC boundary.

use thiserror::Error;

use crate::apps::error::{AppError, ErrorCode};

#[derive(Debug, Error)]
pub enum RemoteError {
    #[error("a server with that name already exists")]
    DuplicateName,
    #[error("keychain is unavailable: {0}")]
    Keychain(String),
    #[error("transfer cancelled by the user")]
    TransferCancelled,
    #[error("remote command failed: {0}")]
    Command(String),
    #[error(transparent)]
    App(#[from] AppError),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Sql(#[from] rusqlite::Error),
}

impl From<RemoteError> for AppError {
    fn from(error: RemoteError) -> Self {
        match error {
            RemoteError::App(app) => app,
            RemoteError::DuplicateName => {
                AppError::new(ErrorCode::DuplicateName, error.to_string())
            }
            RemoteError::Keychain(_) => {
                AppError::new(ErrorCode::KeychainUnavailable, error.to_string())
            }
            RemoteError::TransferCancelled => {
                AppError::new(ErrorCode::TransferCancelled, error.to_string())
            }
            RemoteError::Command(_) | RemoteError::Io(_) | RemoteError::Sql(_) => {
                AppError::new(ErrorCode::Io, error.to_string())
            }
        }
    }
}

pub type RemoteResult<T> = Result<T, RemoteError>;
