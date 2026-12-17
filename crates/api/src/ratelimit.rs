//! In-process attempt limiting.
//!
//! Deliberately not a distributed rate limiter: a home deployment is one
//! process, and adding Redis for this would fail the "measured need"
//! test in `AGENTS.md`. Losing counters on restart is acceptable — the
//! goal is to make online password guessing slow, not to build an audit
//! trail.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Failures tolerated inside one window before the account is paused.
const MAX_FAILURES: u32 = 10;

/// How long failures are remembered, and how long a lockout lasts.
const WINDOW: Duration = Duration::from_secs(15 * 60);

/// Most distinct keys tracked at once. Bounded so a flood of made-up
/// account names cannot grow this map without limit.
const MAX_TRACKED_KEYS: usize = 4096;

#[derive(Debug)]
struct Attempts {
    failures: u32,
    first_failure: Instant,
}

/// Tracks failed attempts per key (here, per account name).
#[derive(Debug, Default)]
pub struct AttemptLimiter {
    entries: Mutex<HashMap<String, Attempts>>,
}

impl AttemptLimiter {
    pub fn new() -> Self {
        Self::default()
    }

    /// Counts one attempt against `key`, before it is checked, or returns
    /// `Err(retry_after)` when the key is locked out.
    ///
    /// Counted up front, not after a failure: a failure is only known once
    /// the password hash has been verified, so a burst of hundreds of
    /// concurrent guesses all passed a check that came before any of them
    /// had failed. A success clears the count with [`Self::record_success`].
    pub fn begin(&self, key: &str) -> Result<(), Duration> {
        let mut entries = self.lock();

        if let Some(attempts) = entries.get(key) {
            let elapsed = attempts.first_failure.elapsed();
            if elapsed < WINDOW && attempts.failures >= MAX_FAILURES {
                return Err(WINDOW - elapsed);
            }
        }

        if entries.len() >= MAX_TRACKED_KEYS && !entries.contains_key(key) {
            entries.retain(|_, attempts| attempts.first_failure.elapsed() < WINDOW);
        }

        match entries.get_mut(key) {
            Some(attempts) if attempts.first_failure.elapsed() < WINDOW => {
                attempts.failures += 1;
            }
            _ => {
                entries.insert(
                    key.to_owned(),
                    Attempts {
                        failures: 1,
                        first_failure: Instant::now(),
                    },
                );
            }
        }

        Ok(())
    }

    /// A successful sign-in clears the count for that key.
    pub fn record_success(&self, key: &str) {
        self.lock().remove(key);
    }

    /// Recovers from a poisoned lock rather than propagating a panic: a
    /// panic elsewhere must not lock everyone out of signing in.
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, Attempts>> {
        self.entries.lock().unwrap_or_else(|poisoned| {
            tracing::warn!("attempt limiter lock was poisoned; continuing");
            poisoned.into_inner()
        })
    }
}

/// The key for guesses at an account's password or recovery code.
///
/// Lowercased because the account is found by `lower(display_name)`:
/// keyed on the name as typed, "ada", "Ada" and "ADA" each had their own
/// ten guesses at the same account.
pub fn account_key(display_name: &str) -> String {
    format!("account:{}", display_name.trim().to_lowercase())
}

/// The key for passkey sign-in, kept apart from [`account_key`]: a passkey
/// cannot be guessed, so someone spraying passwords at an account must not
/// be able to lock its owner out of the way in that still works.
pub fn passkey_key(display_name: &str) -> String {
    format!("passkey:{}", display_name.trim().to_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unknown_key_is_allowed() {
        assert!(AttemptLimiter::new().begin("ada").is_ok());
    }

    #[test]
    fn repeated_attempts_lock_the_key_out() {
        let limiter = AttemptLimiter::new();

        for _ in 0..MAX_FAILURES {
            assert!(limiter.begin("ada").is_ok());
        }

        assert!(limiter.begin("ada").is_err());
    }

    #[test]
    fn attempts_in_flight_count_before_they_fail() {
        // Concurrent guesses all start before any has been verified; each
        // must still use up one of the ten.
        let limiter = AttemptLimiter::new();
        let allowed = (0..100).filter(|_| limiter.begin("ada").is_ok()).count();

        assert_eq!(allowed, MAX_FAILURES as usize);
    }

    #[test]
    fn a_successful_sign_in_clears_the_count() {
        let limiter = AttemptLimiter::new();
        for _ in 0..MAX_FAILURES {
            let _ = limiter.begin("ada");
        }

        limiter.record_success("ada");

        assert!(limiter.begin("ada").is_ok());
    }

    #[test]
    fn one_account_cannot_lock_out_another() {
        let limiter = AttemptLimiter::new();
        for _ in 0..MAX_FAILURES {
            let _ = limiter.begin("ada");
        }

        assert!(limiter.begin("grace").is_ok());
    }

    #[test]
    fn the_case_a_name_is_typed_in_does_not_buy_more_guesses() {
        assert_eq!(account_key("Ada"), account_key("ADA"));
        assert_eq!(account_key(" ada "), account_key("ada"));
        assert_ne!(account_key("ada"), passkey_key("ada"));
    }
}
