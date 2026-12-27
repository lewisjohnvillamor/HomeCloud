//! The catalog: what HomeCloud knows about the files in a library.
//!
//! Metadata here enriches the filesystem; it never becomes required to
//! recover a file. Everything in this crate can be rebuilt by rescanning
//! the library root.

// Application crates have no need for `unsafe`; an exception requires an ADR.
#![forbid(unsafe_code)]

pub mod hashing;
pub mod item;
pub mod mutation;
pub mod reach;
pub mod repository;
pub mod scan;
pub mod trips;

/// A file's time, if it is one a person or PostgreSQL would recognise.
///
/// Some disks hold any number at all as a date, and the plain conversion
/// panics past the year 9999: one file stamped in millinanos stopped
/// every scan of its library.
pub fn timestamp(at: std::time::SystemTime) -> Option<time::OffsetDateTime> {
    let nanos = match at.duration_since(std::time::UNIX_EPOCH) {
        Ok(after) => i128::try_from(after.as_nanos()).ok()?,
        Err(before) => -i128::try_from(before.duration().as_nanos()).ok()?,
    };
    time::OffsetDateTime::from_unix_timestamp_nanos(nanos)
        .ok()
        .filter(|at| (1..=9999).contains(&at.year()))
}

pub use item::{guess_content_type, Item, ItemKind};
pub use reach::Reach;
pub use repository::{CatalogError, LibrarySummary};
pub use scan::{
    ScanSummary, DERIVATIVES_DIRECTORY, TRASH_DIRECTORY, UPLOAD_DIRECTORY, VERSIONS_DIRECTORY,
};

#[cfg(test)]
mod tests {
    use super::timestamp;
    use std::time::{Duration, UNIX_EPOCH};

    #[test]
    fn a_date_no_calendar_has_is_no_date() {
        let after = |seconds| timestamp(UNIX_EPOCH + Duration::from_secs(seconds));
        assert_eq!(
            after(1_700_000_000).map(|at| at.unix_timestamp()),
            Some(1_700_000_000)
        );
        // Milliseconds written as seconds.
        assert_eq!(after(1_700_000_000_000), None);
        let before = UNIX_EPOCH - Duration::from_millis(1500);
        assert_eq!(
            timestamp(before).map(|at| at.unix_timestamp_nanos()),
            Some(-1_500_000_000)
        );
    }
}
