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

/// How many password hashes run at once. Argon2 here takes about 19 MiB
/// and tens of milliseconds of one core; sign-in needs no session, so
/// without a bound a flood of attempts with made-up names queued that on
/// the 512-thread blocking pool until memory ran out. Extra work waits
/// its turn instead.
fn hashing_slots() -> &'static tokio::sync::Semaphore {
    static SLOTS: std::sync::OnceLock<tokio::sync::Semaphore> = std::sync::OnceLock::new();
    SLOTS.get_or_init(|| {
        let cores = std::thread::available_parallelism().map_or(2, std::num::NonZeroUsize::get);
        tokio::sync::Semaphore::new(cores.max(1))
    })
}

/// Runs CPU-bound secret work off the async executor, a bounded number
/// at a time. `None` if the work could not run.
async fn bounded<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    let _slot = hashing_slots().acquire().await.ok()?;
    tokio::task::spawn_blocking(work).await.ok()
}

/// Hashes a password without blocking the async executor.
pub async fn hash_password(password: String) -> Result<String, PasswordError> {
    bounded(move || password::hash_password_blocking(&password))
        .await
        .unwrap_or(Err(PasswordError::Hashing))
}

/// Hashes a recovery code without blocking the async executor.
pub async fn hash_recovery_code(code: String) -> Result<String, PasswordError> {
    bounded(move || password::hash_recovery_code_blocking(&code))
        .await
        .unwrap_or(Err(PasswordError::Hashing))
}

/// Verifies a recovery code without blocking the async executor.
pub async fn verify_recovery_code(code: String, stored_hash: String) -> bool {
    bounded(move || password::verify_recovery_code_blocking(&code, &stored_hash))
        .await
        .unwrap_or(false)
}

/// Hashes a share-link password exactly as typed, without blocking.
///
/// Not a recovery code: those are normalised because case and dashes are
/// noise in something copied off paper. In a password they are the
/// password, and normalising dropped every non-ASCII character.
pub async fn hash_share_password(password: String) -> Result<String, PasswordError> {
    bounded(move || password::hash_share_password_blocking(&password))
        .await
        .unwrap_or(Err(PasswordError::Hashing))
}

/// Verifies a share-link password exactly as typed, without blocking.
pub async fn verify_share_password(password: String, stored_hash: String) -> bool {
    bounded(move || password::verify_password_blocking(&password, &stored_hash))
        .await
        .unwrap_or(false)
}

/// Verifies a password without blocking the async executor.
pub async fn verify_password(password: String, stored_hash: String) -> bool {
    bounded(move || password::verify_password_blocking(&password, &stored_hash))
        .await
        .unwrap_or(false)
}

#[cfg(test)]
mod bounded_tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn no_more_hashes_run_at_once_than_there_are_slots() {
        let running = Arc::new(AtomicUsize::new(0));
        let most = Arc::new(AtomicUsize::new(0));

        let jobs = (0..64).map(|_| {
            let running = running.clone();
            let most = most.clone();
            tokio::spawn(super::bounded(move || {
                let now = running.fetch_add(1, Ordering::SeqCst) + 1;
                most.fetch_max(now, Ordering::SeqCst);
                std::thread::sleep(std::time::Duration::from_millis(5));
                running.fetch_sub(1, Ordering::SeqCst);
            }))
        });
        for job in jobs {
            job.await.expect("joined").expect("ran");
        }

        assert!(most.load(Ordering::SeqCst) <= super::hashing_slots().available_permits());
    }
}
