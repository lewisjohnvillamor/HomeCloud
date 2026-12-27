//! Backing a server up to another disk, and getting it back (ADR 0012).
//!
//! The copy is an ordinary folder of ordinary files, so the newest backup
//! can be read with no HomeCloud at all:
//!
//! ```text
//! homecloud-backup/
//!   README.txt
//!   backup.json                which server's backup this is
//!   files/                     the library, as it was at the last backup
//!   snapshots/<when>/
//!     snapshot.json            written last: without it, not a backup
//!     files.jsonl.gz           every file there was, with its hash
//!     database/                every table, as PostgreSQL's own text
//!     replaced/                what this backup replaced or found gone
//! ```
//!
//! An older backup is put together from its own list: each file is in the
//! `replaced` folder of the first later backup that has it, or else in
//! `files`.

// Application crates have no need for `unsafe`; an exception requires an ADR.
#![forbid(unsafe_code)]

pub mod database;
pub mod destination;
pub mod files;
pub mod manifest;
mod walk;

use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};

/// Why a backup or a restore stopped. The text is shown to the owner, so
/// it says what to do and names no secrets.
#[derive(Debug, thiserror::Error)]
pub enum BackupError {
    #[error("{0}")]
    Stopped(&'static str),
    #[error("The backup disk is full: this needs {} and has {} free. Free some space, or keep backups for fewer days.", size(*.needed), size(*.free))]
    NoRoom { needed: u64, free: u64 },
    #[error("{gone} of {total} files are gone from the library since the last backup. If its disk is unplugged, plug it back in. Nothing was changed in the backup.")]
    MostlyGone { gone: u64, total: u64 },
    #[error("The backup disk could not be used: {0}")]
    Destination(std::io::Error),
    #[error("The library folder could not be read: {0}")]
    Library(std::io::Error),
    #[error("The database could not be read or written: {0}")]
    Database(#[from] sqlx::Error),
    #[error("{0}")]
    Unusable(String),
}

/// A size as a person reads it.
pub fn size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "kB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1000.0 && unit < UNITS.len() - 1 {
        value /= 1000.0;
        unit += 1;
    }
    if unit == 0 || value >= 10.0 {
        format!("{value:.0} {}", UNITS[unit])
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

/// How far along the work is, and a way to ask it to stop.
#[derive(Debug, Default)]
pub struct Progress {
    stop: AtomicBool,
    phase: AtomicU8,
    done: AtomicU64,
    total: AtomicU64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Phase {
    Looking = 0,
    Copying = 1,
    Records = 2,
    Checking = 3,
}

impl Phase {
    pub fn name(self) -> &'static str {
        match self {
            Phase::Looking => "looking",
            Phase::Copying => "copying",
            Phase::Records => "records",
            Phase::Checking => "checking",
        }
    }
}

impl Progress {
    pub fn enter(&self, phase: Phase, total: u64) {
        self.done.store(0, Ordering::Relaxed);
        self.total.store(total, Ordering::Relaxed);
        self.phase.store(phase as u8, Ordering::Relaxed);
    }

    pub(crate) fn add(&self, bytes: u64) {
        self.done.fetch_add(bytes, Ordering::Relaxed);
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    pub(crate) fn go_on(&self) -> Result<(), BackupError> {
        if self.stop.load(Ordering::Relaxed) {
            Err(BackupError::Stopped(
                "The backup was stopped. The next one carries on from there.",
            ))
        } else {
            Ok(())
        }
    }

    /// The phase, and bytes done of bytes to do.
    pub fn now(&self) -> (Phase, u64, u64) {
        let phase = match self.phase.load(Ordering::Relaxed) {
            1 => Phase::Copying,
            2 => Phase::Records,
            3 => Phase::Checking,
            _ => Phase::Looking,
        };
        (
            phase,
            self.done.load(Ordering::Relaxed),
            self.total.load(Ordering::Relaxed),
        )
    }
}

/// Things that went wrong with single files. The rest were still done.
#[derive(Debug, Default, Clone)]
pub struct Problems {
    pub count: u64,
    /// The first few, in words.
    pub first: Vec<String>,
}

impl Problems {
    const KEPT: usize = 20;

    pub fn add(&mut self, what: String) {
        self.count += 1;
        if self.first.len() < Self::KEPT {
            self.first.push(what);
        }
    }

    pub fn absorb(&mut self, other: Problems) {
        self.count += other.count;
        self.first.extend(other.first);
        self.first.truncate(Self::KEPT);
    }
}
