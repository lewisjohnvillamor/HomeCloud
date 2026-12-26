//! The folder on the backup disk, and the backups in it.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use time::macros::format_description;
use time::{OffsetDateTime, PrimitiveDateTime};
use uuid::Uuid;

use crate::BackupError;

const FOLDER: &str = "homecloud-backup";
const MARK: &str = "backup.json";
const FORMAT: u32 = 1;

pub(crate) const FILES: &str = "files";
pub(crate) const REPLACED: &str = "replaced";
pub(crate) const LIST: &str = "files.jsonl.gz";
/// What an attempt has copied so far.
pub(crate) const UNFINISHED_LIST: &str = "files.jsonl.unfinished";
/// What the attempts before it had, or all of it before the checking.
pub(crate) const DONE_LIST: &str = "files.jsonl.done";
/// The folder of a backup its database goes in.
pub const DATABASE: &str = "database";
const SNAPSHOT: &str = "snapshot.json";

const README: &str = "\
This is a HomeCloud backup.

files/      Your files as they were at the last backup, in their own folders.
            To get one back, copy it. HomeCloud is not needed.

snapshots/  One folder for each backup. `replaced` in it holds what that backup
            replaced, or found gone from the library, under the same names.

To bring back a whole server, accounts and albums included, see \"Restore\" in
deploy/README.md: https://github.com/lewisjohnvillamor/HomeCloud

This folder is not encrypted. Keep the disk somewhere you would keep the files.
Please do not change anything in here: the next backup compares with it.
";

/// Says whose backup this is. If the disk is not plugged in, the folder it
/// would be at is often still there and empty, and copying into that would
/// fill the wrong disk and look like a backup.
#[derive(Debug, Serialize, Deserialize)]
struct Mark {
    format: u32,
    id: Uuid,
}

/// One finished backup.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snapshot {
    pub format: u32,
    /// The name of its folder, which is when it began.
    #[serde(skip)]
    pub name: String,
    pub files: u64,
    pub bytes: u64,
    /// Where the library was, for an answer to "which folder was this?".
    pub library: String,
    /// The version of the database's layout.
    pub schema: i64,
    pub server: String,
    /// Whether the database in it was loaded into an empty one and every
    /// row arrived.
    pub database_checked: bool,
}

#[derive(Debug, Clone)]
pub struct Destination {
    root: PathBuf,
    id: Uuid,
}

/// What is at the place backups should go.
#[derive(Debug)]
pub enum Place {
    /// Nothing is there yet.
    New,
    Ready(Destination),
}

impl Destination {
    /// Looks without changing anything.
    pub fn look(parent: &Path) -> Result<Place, BackupError> {
        let meta = fs::metadata(parent).map_err(BackupError::Destination)?;
        if !meta.is_dir() {
            return Err(BackupError::Unusable(
                "The backup location is not a folder.".into(),
            ));
        }
        let root = parent.join(FOLDER);
        let mark = match fs::read(root.join(MARK)) {
            Ok(mark) => mark,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Place::New),
            Err(error) => return Err(BackupError::Destination(error)),
        };
        let mark: Mark = serde_json::from_slice(&mark).map_err(|_| {
            BackupError::Unusable("The backup folder's backup.json is damaged.".into())
        })?;
        if mark.format != FORMAT {
            return Err(BackupError::Unusable(
                "This backup was made by a newer HomeCloud. Update this server first.".into(),
            ));
        }
        Ok(Place::Ready(Self { root, id: mark.id }))
    }

    /// Starts a backup folder where there is none.
    pub fn create(parent: &Path) -> Result<Self, BackupError> {
        if let Place::Ready(_) = Self::look(parent)? {
            return Err(BackupError::Unusable(
                "There is already a backup in this folder.".into(),
            ));
        }
        let made = || -> std::io::Result<Self> {
            let root = parent.join(FOLDER);
            fs::create_dir_all(&root)?;
            // It holds everybody's files and the hashes of their
            // passwords. A disk that keeps no permissions refuses, and
            // there is nothing to be done about that.
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = fs::set_permissions(&root, fs::Permissions::from_mode(0o700));
            }
            fs::create_dir_all(root.join(FILES))?;
            fs::create_dir_all(root.join("snapshots"))?;
            write_whole(&root.join("README.txt"), README.as_bytes())?;
            let id = Uuid::new_v4();
            write_whole(
                &root.join(MARK),
                &serde_json::to_vec_pretty(&Mark { format: FORMAT, id })?,
            )?;
            Ok(Self { root, id })
        };
        made().map_err(BackupError::Destination)
    }

    pub fn id(&self) -> Uuid {
        self.id
    }

    pub(crate) fn root(&self) -> &Path {
        &self.root
    }

    pub(crate) fn files(&self) -> PathBuf {
        self.root.join(FILES)
    }

    pub fn folder_of(&self, snapshot: &str) -> PathBuf {
        self.root.join("snapshots").join(snapshot)
    }

    /// Still plugged in, as far as can be told.
    pub(crate) fn is_there(&self) -> bool {
        fs::read(self.root.join(MARK))
            .ok()
            .and_then(|mark| serde_json::from_slice::<Mark>(&mark).ok())
            .is_some_and(|mark| mark.id == self.id)
    }

    /// `A` and `a` are one file here, as on most USB disks.
    pub(crate) fn folds_case(&self) -> bool {
        self.root.join(MARK.to_uppercase()).exists()
    }

    /// The folders of all backups, finished or not, oldest first.
    pub(crate) fn folders(&self) -> std::io::Result<Vec<String>> {
        let mut names: Vec<String> = fs::read_dir(self.root.join("snapshots"))?
            .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
            .filter(|name| time_of(name).is_some())
            .collect();
        names.sort();
        Ok(names)
    }

    /// Every finished backup, oldest first.
    pub fn snapshots(&self) -> Result<Vec<Snapshot>, BackupError> {
        let mut found = Vec::new();
        for name in self.folders().map_err(BackupError::Destination)? {
            let bytes = match fs::read(self.folder_of(&name).join(SNAPSHOT)) {
                Ok(bytes) => bytes,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                Err(error) => return Err(BackupError::Destination(error)),
            };
            match serde_json::from_slice::<Snapshot>(&bytes) {
                Ok(snapshot) => found.push(Snapshot { name, ..snapshot }),
                Err(_) => tracing::warn!(backup = %name, "a backup's description is damaged"),
            }
        }
        Ok(found)
    }

    /// The backup to work on: the one that was interrupted, or a new one.
    pub fn begin(&self, now: OffsetDateTime) -> Result<String, BackupError> {
        let begin = || -> std::io::Result<String> {
            let folders = self.folders()?;
            if let Some(last) = folders.last() {
                if !self.folder_of(last).join(SNAPSHOT).exists() {
                    return Ok(last.clone());
                }
            }
            // After the last one even if the clock was set back: the order
            // of the names is the order things happened in.
            let mut at = now;
            if let Some(last) = folders.last().and_then(|name| time_of(name)) {
                at = at.max(last + time::Duration::SECOND);
            }
            let name = name_of(at);
            fs::create_dir_all(self.folder_of(&name))?;
            Ok(name)
        };
        begin().map_err(BackupError::Destination)
    }

    /// Makes it a backup. Everything it needs is on the disk by now.
    pub fn finish(&self, snapshot: &Snapshot) -> Result<(), BackupError> {
        let write = || {
            write_whole(
                &self.folder_of(&snapshot.name).join(SNAPSHOT),
                &serde_json::to_vec_pretty(snapshot)?,
            )
        };
        write().map_err(BackupError::Destination)
    }

    /// Removes backups older than `oldest`, always keeping the newest.
    ///
    /// From the oldest on, because a backup's `replaced` folder serves
    /// only those before it.
    pub fn prune(&self, oldest: OffsetDateTime) -> Result<u64, BackupError> {
        let finished = self.snapshots()?;
        let Some(newest) = finished.last() else {
            return Ok(0);
        };
        let mut removed = 0;
        for name in self.folders().map_err(BackupError::Destination)? {
            if name >= newest.name || time_of(&name).is_none_or(|at| at >= oldest) {
                break;
            }
            let folder = self.folder_of(&name);
            // First, so that one half removed is not taken for a backup.
            let _ = fs::remove_file(folder.join(SNAPSHOT));
            fs::remove_dir_all(&folder).map_err(BackupError::Destination)?;
            removed += 1;
        }
        Ok(removed)
    }

    pub fn free_bytes(&self) -> Option<u64> {
        free_bytes(&self.root)
    }
}

const NAME: &[time::format_description::BorrowedFormatItem<'_>] =
    format_description!("[year]-[month]-[day]T[hour]-[minute]-[second]Z");

fn name_of(at: OffsetDateTime) -> String {
    at.to_offset(time::UtcOffset::UTC)
        .format(NAME)
        .unwrap_or_default()
}

/// When a backup began, from its name.
pub fn time_of(name: &str) -> Option<OffsetDateTime> {
    PrimitiveDateTime::parse(name, NAME)
        .ok()
        .map(PrimitiveDateTime::assume_utc)
}

pub fn free_bytes(path: &Path) -> Option<u64> {
    #[cfg(unix)]
    {
        let stat = rustix::fs::statvfs(path).ok()?;
        Some(stat.f_bavail.saturating_mul(stat.f_frsize))
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        None
    }
}

/// Whether both are on one disk, as far as the system says. A backup there
/// survives a mistake but not the disk.
pub fn same_disk(a: &Path, b: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        match (fs::metadata(a), fs::metadata(b)) {
            (Ok(a), Ok(b)) => a.dev() == b.dev(),
            _ => false,
        }
    }
    #[cfg(not(unix))]
    {
        let _ = (a, b);
        false
    }
}

/// Written beside and renamed, so a reader sees all of it or none.
pub(crate) fn write_whole(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let beside = path.with_extension("tmp");
    let mut file = fs::File::create(&beside)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    fs::rename(&beside, path)?;
    if let Some(folder) = path.parent() {
        // Not every system can sync a folder.
        let _ = fs::File::open(folder).and_then(|folder| folder.sync_all());
    }
    Ok(())
}
