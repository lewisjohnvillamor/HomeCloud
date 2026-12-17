//! Credentials, sessions, and access decisions.

// Application crates have no need for `unsafe`; an exception requires an ADR.
#![forbid(unsafe_code)]

pub mod passkey;
pub mod password;
pub mod session;
pub mod token;

pub use passkey::{PasskeyError, PasskeyService};
pub use password::{PasswordError, MAX_PASSWORD_LENGTH, MIN_PASSWORD_LENGTH};
pub use session::{Session, SessionError, SessionToken, SESSION_TTL};
pub use token::Token;

/// Hashes a password without blocking the async executor.
pub async fn hash_password(password: String) -> Result<String, PasswordError> {
    tokio::task::spawn_blocking(move || password::hash_password_blocking(&password))
        .await
        .unwrap_or(Err(PasswordError::Hashing))
}

/// Hashes a recovery code without blocking the async executor.
pub async fn hash_recovery_code(code: String) -> Result<String, PasswordError> {
    tokio::task::spawn_blocking(move || password::hash_recovery_code_blocking(&code))
        .await
        .unwrap_or(Err(PasswordError::Hashing))
}

/// Verifies a recovery code without blocking the async executor.
pub async fn verify_recovery_code(code: String, stored_hash: String) -> bool {
    tokio::task::spawn_blocking(move || {
        password::verify_recovery_code_blocking(&code, &stored_hash)
    })
    .await
    .unwrap_or(false)
}

/// Hashes a share-link password exactly as typed, without blocking.
///
/// Not a recovery code: those are normalised because case and dashes are
/// noise in something copied off paper. In a password they are the
/// password, and normalising dropped every non-ASCII character.
pub async fn hash_share_password(password: String) -> Result<String, PasswordError> {
    tokio::task::spawn_blocking(move || password::hash_share_password_blocking(&password))
        .await
        .unwrap_or(Err(PasswordError::Hashing))
}

/// Verifies a share-link password exactly as typed, without blocking.
pub async fn verify_share_password(password: String, stored_hash: String) -> bool {
    tokio::task::spawn_blocking(move || password::verify_password_blocking(&password, &stored_hash))
        .await
        .unwrap_or(false)
}

/// Verifies a password without blocking the async executor.
pub async fn verify_password(password: String, stored_hash: String) -> bool {
    tokio::task::spawn_blocking(move || password::verify_password_blocking(&password, &stored_hash))
        .await
        .unwrap_or(false)
}
