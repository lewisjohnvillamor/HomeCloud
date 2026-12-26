//! Copying the library to the backup disk, reading it back, and
//! restoring it.
//!
//! All of this blocks. Callers run it off the request executor.

use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::destination::{
    free_bytes, Destination, DONE_LIST, FILES, LIST, REPLACED, UNFINISHED_LIST,
};
use crate::manifest::{is_inside, order, Entry, Reader, Writer};
use crate::walk::{nanoseconds, Found, Kind, Walk};
use crate::{BackupError, Phase, Problems, Progress};

const CHUNK: usize = 1024 * 1024;

/// How much work may be lost to a power cut.
const SYNC_EVERY: Duration = Duration::from_secs(20);
const SYNC_ENTRIES: usize = 5_000;

/// Left free on the backup disk, for lists and the database.
const ROOM: u64 = 200 * 1000 * 1000;

/// A file is read back again when this long has passed since the last time.
const CHECK_AGAIN_DAYS: i64 = 30;
/// Read back in one go: this, or enough to get through a larger library in
/// two weeks.
const CHECK_BYTES: u64 = 200 * 1000 * 1000 * 1000;
const CHECK_SHARE: u64 = 14;

#[derive(Debug, Default, Clone)]
pub struct Copied {
    pub files: u64,
    pub bytes: u64,
    /// New or changed since the last backup.
    pub copied: u64,
    pub copied_bytes: u64,
    pub gone: u64,
    /// Links and other things that are not files.
    pub left_out: u64,
    pub problems: Problems,
}

#[derive(Debug, Default, Clone)]
pub struct Checked {
    /// Read back from the backup disk just now.
    pub files: u64,
    /// Never yet read back, for want of time.
    pub waiting: u64,
    pub problems: Problems,
}

type Entries = Box<dyn Iterator<Item = Result<Entry, BackupError>>>;

/// The last backup's list. If this backup was interrupted, what it had
/// done takes the place of the beginning.
fn last_list(to: &Destination, name: &str) -> Result<Entries, BackupError> {
    let last = to
        .snapshots()?
        .into_iter()
        .rfind(|one| one.name.as_str() < name);
    let last: Entries = match last {
        Some(last) => Box::new(
            Reader::finished(&to.folder_of(&last.name).join(LIST))
                .map_err(BackupError::Destination)?,
        ),
        None => Box::new(std::iter::empty()),
    };
    let done = to.folder_of(name).join(DONE_LIST);
    let mut reached = None;
    match Reader::unfinished(&done) {
        Ok(reader) => {
            for entry in reader {
                reached = Some(entry?.path);
            }
        }
        Err(error) if error.kind() == ErrorKind::NotFound => {}
        Err(error) => return Err(BackupError::Destination(error)),
    }
    let Some(reached) = reached else {
        return Ok(last);
    };
    let done = Reader::unfinished(&done).map_err(BackupError::Destination)?;
    Ok(Box::new(done.chain(last.skip_while(move |entry| {
        entry
            .as_ref()
            .is_ok_and(|entry| order(&entry.path, &reached) != Ordering::Greater)
    }))))
}

/// What one path comes to, comparing the library with the last backup.
enum Step {
    There(Found, Option<Entry>),
    Gone(Entry),
    /// It cannot be told, so the last backup's stays.
    Unknown(Entry),
    Unreadable(String, String),
}

struct Steps {
    walk: std::iter::Peekable<Walk>,
    last: std::iter::Peekable<Entries>,
    /// The last thing that could not be looked at, or in.
    closed: Option<String>,
    left_out: std::rc::Rc<std::cell::Cell<u64>>,
}

impl Iterator for Steps {
    type Item = Result<Step, BackupError>;

    fn next(&mut self) -> Option<Self::Item> {
        let which = match (self.walk.peek(), self.last.peek()) {
            (None, None) => return None,
            (_, Some(Err(_))) => {
                return self.last.next().and_then(Result::err).map(Err);
            }
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (Some(found), Some(Ok(entry))) => order(&found.path, &entry.path),
        };
        if which == Ordering::Greater {
            let entry = self.last.next()?.ok()?;
            let unknown = self
                .closed
                .as_ref()
                .is_some_and(|closed| entry.path == *closed || is_inside(&entry.path, closed));
            return Some(Ok(if unknown {
                Step::Unknown(entry)
            } else {
                Step::Gone(entry)
            }));
        }
        // An unreadable path leaves the last backup's entry where it is, to
        // come out as unknown next.
        if let Some(found) = self
            .walk
            .next_if(|found| matches!(found.kind, Kind::Unreadable(_)))
        {
            let Kind::Unreadable(why) = found.kind else {
                return None;
            };
            self.closed = Some(found.path.clone());
            return Some(Ok(Step::Unreadable(found.path, why)));
        }
        let found = self.walk.next()?;
        let entry = match which {
            Ordering::Equal => self.last.next()?.ok(),
            _ => None,
        };
        Some(Ok(Step::There(found, entry)))
    }
}

fn steps(library: &Path, to: &Destination, name: &str) -> Result<Steps, BackupError> {
    let walk = Walk::new(library, to.folds_case()).map_err(BackupError::Library)?;
    Ok(Steps {
        left_out: walk.left_out.clone(),
        walk: walk.peekable(),
        last: last_list(to, name)?.peekable(),
        closed: None,
    })
}

fn is_unchanged(size: u64, modified: i64, entry: &Entry) -> bool {
    !entry.folder && !entry.damaged && entry.size == size && entry.modified == modified
}

pub struct Backup<'a> {
    pub library: &'a Path,
    pub to: &'a Destination,
    /// From [`Destination::begin`].
    pub name: &'a str,
    pub progress: &'a Progress,
    /// The owner said that most of the library being gone is right.
    pub accept_gone: bool,
}

impl Backup<'_> {
    /// Brings the copy up to date, setting aside what it replaces.
    pub fn copy(&self) -> Result<Copied, BackupError> {
        self.progress.enter(Phase::Looking, 0);
        self.gather().map_err(BackupError::Destination)?;
        let needed = self.look_first()?;
        self.progress.enter(Phase::Copying, needed);

        let folder = self.to.folder_of(self.name);
        let list = folder.join(UNFINISHED_LIST);
        let mut work = Work {
            backup: self,
            files: self.to.files(),
            aside: folder.join(REPLACED),
            part: self.to.root().join("incoming.part"),
            list: Writer::plain(File::create(&list).map_err(BackupError::Destination)?),
            waiting: Vec::new(),
            synced: Instant::now(),
            result: Copied::default(),
        };
        let mut gone_folders = Vec::new();
        let mut steps = steps(self.library, self.to, self.name)?;
        for step in &mut steps {
            self.progress.go_on()?;
            match step? {
                Step::There(found, last) => work.there(found, last)?,
                Step::Unknown(entry) => work.keep(entry)?,
                Step::Unreadable(path, why) => {
                    work.result.problems.add(format!("{path}: {why}"));
                }
                Step::Gone(entry) if entry.folder => gone_folders.push(entry.path),
                Step::Gone(entry) => {
                    work.result.gone += 1;
                    work.set_aside(&entry.path)?;
                }
            }
        }
        work.sync()?;
        let mut result = work.result;
        result.left_out = steps.left_out.get();

        // From the inside out. One that still holds something stays.
        for path in gone_folders.iter().rev() {
            let _ = fs::remove_dir(self.to.files().join(path));
        }
        // The whole list, where a next attempt will look for it.
        fs::rename(&list, folder.join(DONE_LIST)).map_err(BackupError::Destination)?;
        Ok(result)
    }

    /// Puts what an interrupted attempt had done in front of what the
    /// attempts before it had.
    fn gather(&self) -> std::io::Result<()> {
        let folder = self.to.folder_of(self.name);
        let (unfinished, done) = (folder.join(UNFINISHED_LIST), folder.join(DONE_LIST));
        if !unfinished.exists() {
            return Ok(());
        }
        let beside = folder.join("files.jsonl.gathered");
        let mut list = Writer::plain(File::create(&beside)?);
        let mut reached: Option<String> = None;
        for entry in Reader::unfinished(&unfinished)?.flatten() {
            list.write(&entry)?;
            reached = Some(entry.path);
        }
        if done.exists() {
            for entry in Reader::unfinished(&done)?.flatten() {
                if reached
                    .as_ref()
                    .is_none_or(|reached| order(&entry.path, reached) == Ordering::Greater)
                {
                    list.write(&entry)?;
                }
            }
        }
        list.sync()?;
        fs::rename(&beside, &done)?;
        fs::remove_file(&unfinished)
    }

    /// Whether to begin at all: enough room, and a library that is there.
    fn look_first(&self) -> Result<u64, BackupError> {
        let (mut needed, mut gone, mut before) = (0u64, 0u64, 0u64);
        for step in steps(self.library, self.to, self.name)? {
            self.progress.go_on()?;
            match step? {
                Step::There(found, last) => {
                    let had = last.as_ref().is_some_and(|last| !last.folder);
                    before += u64::from(had);
                    if let Kind::File { size, modified } = found.kind {
                        if !last.is_some_and(|last| is_unchanged(size, modified, &last)) {
                            needed += size;
                        }
                    } else {
                        gone += u64::from(had);
                    }
                }
                Step::Gone(entry) if !entry.folder => {
                    gone += 1;
                    before += 1;
                }
                _ => {}
            }
        }
        // What a disk that went away looks like. The old copies would be
        // kept a while, but not for ever.
        let most = gone == before || (before >= 10 && gone * 2 > before);
        if gone > 0 && most && !self.accept_gone {
            return Err(BackupError::MostlyGone {
                gone,
                total: before,
            });
        }
        if let Some(free) = self.to.free_bytes() {
            if needed.saturating_add(ROOM) > free {
                return Err(BackupError::NoRoom {
                    needed: needed + ROOM,
                    free,
                });
            }
        }
        Ok(needed)
    }

    /// Reads copies back from the backup disk and compares them with what
    /// was in the library, those that waited longest first.
    pub fn check(&self) -> Result<Checked, BackupError> {
        self.check_within(CHECK_BYTES)
    }

    pub fn check_within(&self, bytes: u64) -> Result<Checked, BackupError> {
        let folder = self.to.folder_of(self.name);
        let done = folder.join(DONE_LIST);
        let read = || Reader::unfinished(&done).map_err(BackupError::Destination);
        let now = seconds(SystemTime::now());
        let day = |checked: i64| checked / 86_400;
        let is_due = |entry: &Entry| {
            !entry.folder && !entry.damaged && day(now) - day(entry.checked) >= CHECK_AGAIN_DAYS
        };

        let mut by_day: BTreeMap<i64, u64> = BTreeMap::new();
        let mut total = 0;
        for entry in read()? {
            let entry = entry?;
            total += entry.size;
            if is_due(&entry) {
                *by_day.entry(day(entry.checked)).or_default() += entry.size;
            }
        }
        let budget = bytes.max(if bytes == CHECK_BYTES {
            total / CHECK_SHARE
        } else {
            0
        });
        let due: u64 = by_day.values().sum();
        self.progress.enter(Phase::Checking, due.min(budget));
        // Days wholly within the budget, and as much of the next as fits.
        let mut left = budget;
        let mut whole = None;
        for (day, size) in &by_day {
            let Some(rest) = left.checked_sub(*size) else {
                break;
            };
            left = rest;
            whole = Some(*day);
        }

        let mut result = Checked::default();
        let beside = folder.join("files.jsonl.tmp");
        let mut list = Writer::compressed(File::create(&beside).map_err(BackupError::Destination)?);
        for entry in read()? {
            self.progress.go_on()?;
            let mut entry = entry?;
            if is_due(&entry) {
                let now_or_later = if whole.is_some_and(|whole| day(entry.checked) <= whole) {
                    true
                } else if let Some(rest) = left.checked_sub(entry.size) {
                    left = rest;
                    true
                } else {
                    false
                };
                if now_or_later {
                    match hash_of(&self.to.files().join(&entry.path), self.progress) {
                        Ok(hash) if hash == entry.hash => {
                            entry.checked = now;
                            result.files += 1;
                        }
                        other => {
                            self.progress.go_on()?;
                            if !self.to.is_there() {
                                return Err(went_away());
                            }
                            let why = match other {
                                Err(error) => error.to_string(),
                                Ok(_) => "the copy did not match".into(),
                            };
                            result
                                .problems
                                .add(format!("{}: {why}. It will be copied again.", entry.path));
                            entry.damaged = true;
                            entry.checked = 0;
                        }
                    }
                } else if entry.checked == 0 {
                    result.waiting += 1;
                }
            }
            list.write(&entry).map_err(BackupError::Destination)?;
        }
        list.finish()
            .and_then(|()| fs::rename(&beside, folder.join(LIST)))
            .map_err(BackupError::Destination)?;
        Ok(result)
    }

    /// The unfinished list is only for a next attempt.
    pub fn tidy(&self) {
        let _ = fs::remove_file(self.to.folder_of(self.name).join(DONE_LIST));
    }
}

fn went_away() -> BackupError {
    BackupError::Stopped("The backup disk went away while it was being used.")
}

fn seconds(at: SystemTime) -> i64 {
    at.duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs() as i64)
}

struct Work<'a> {
    backup: &'a Backup<'a>,
    files: PathBuf,
    aside: PathBuf,
    part: PathBuf,
    list: Writer<std::io::BufWriter<File>>,
    /// Copied, but perhaps not yet on the disk itself.
    waiting: Vec<Entry>,
    synced: Instant,
    result: Copied,
}

impl Work<'_> {
    fn there(&mut self, found: Found, last: Option<Entry>) -> Result<(), BackupError> {
        let Kind::File { size, modified } = found.kind else {
            return self.folder(found.path, last);
        };
        let copy = self.files.join(&found.path);
        if let Some(last) = &last {
            // The disk is asked as well: somebody may have tidied it.
            if is_unchanged(size, modified, last)
                && fs::symlink_metadata(&copy)
                    .is_ok_and(|meta| meta.is_file() && meta.len() == size)
            {
                self.result.files += 1;
                self.result.bytes += size;
                return self.note(last.clone());
            }
        }

        let source = self.backup.library.join(&found.path);
        let entry = match self.bring(&source, &found.path)? {
            Brought::Copied(entry) => entry,
            Brought::Vanished => {
                return match last {
                    Some(last) if !last.folder => self.set_aside(&last.path),
                    _ => Ok(()),
                }
            }
            Brought::Failed(why) => {
                self.result.problems.add(format!("{}: {why}", found.path));
                // The copy from last time is still the best there is.
                return last.map_or(Ok(()), |last| self.keep(last));
            }
        };
        // Only the date changed, or the copy was damaged: nothing worth
        // keeping is replaced.
        let same = last.as_ref().is_some_and(|last| last.hash == entry.hash);
        if last.is_some() && !same {
            self.set_aside(&found.path)?;
        }
        let placed = || -> std::io::Result<()> {
            if let Some(folder) = copy.parent() {
                fs::create_dir_all(folder)?;
            }
            fs::rename(&self.part, &copy)
        };
        if let Err(error) = placed() {
            self.can_go_on(&error)?;
            self.result.problems.add(format!("{}: {error}", found.path));
            return Ok(());
        }
        self.result.files += 1;
        self.result.bytes += entry.size;
        self.result.copied += 1;
        self.result.copied_bytes += entry.size;
        self.note(entry)
    }

    fn folder(&mut self, path: String, last: Option<Entry>) -> Result<(), BackupError> {
        if last.is_some_and(|last| !last.folder) {
            self.result.gone += 1;
            self.set_aside(&path)?;
        }
        if let Err(error) = fs::create_dir_all(self.files.join(&path)) {
            self.can_go_on(&error)?;
            self.result.problems.add(format!("{path}: {error}"));
            return Ok(());
        }
        self.note(Entry {
            path,
            folder: true,
            size: 0,
            modified: 0,
            hash: String::new(),
            checked: 0,
            damaged: false,
        })
    }

    /// Leaves the last backup's copy as it is, and still part of this one.
    fn keep(&mut self, last: Entry) -> Result<(), BackupError> {
        if !last.folder {
            self.result.files += 1;
            self.result.bytes += last.size;
        }
        self.note(last)
    }

    /// Moves what is in `files` out of the way, under this backup.
    ///
    /// Only the first time: if this backup was interrupted, what is in
    /// `files` by now may be the new one, and the old one is safe already.
    fn set_aside(&mut self, path: &str) -> Result<(), BackupError> {
        let (copy, aside) = (self.files.join(path), self.aside.join(path));
        if fs::symlink_metadata(&aside).is_ok() || fs::symlink_metadata(&copy).is_err() {
            return Ok(());
        }
        let moved = || -> std::io::Result<()> {
            if let Some(folder) = aside.parent() {
                fs::create_dir_all(folder)?;
            }
            fs::rename(&copy, &aside)
        };
        // Going on would lose it, so any failure here ends the backup.
        moved().map_err(BackupError::Destination)
    }

    /// Copies a file to the backup disk, though not yet to its place.
    fn bring(&mut self, source: &Path, path: &str) -> Result<Brought, BackupError> {
        // A file being written is tried again, then left for next time.
        for _ in 0..3 {
            let (mut file, before) = match open(source) {
                Ok(open) => open,
                Err(error) if error.kind() == ErrorKind::NotFound => {
                    return Ok(Brought::Vanished);
                }
                Err(error) => return Ok(Brought::Failed(error.to_string())),
            };
            let mut part = match File::create(&self.part) {
                Ok(part) => part,
                Err(error) => {
                    self.can_go_on(&error)?;
                    return Err(BackupError::Destination(error));
                }
            };
            let progress = self.backup.progress;
            let (hash, size) = match pour(&mut file, Some(&mut part), progress) {
                Ok(poured) => poured,
                Err(Poured::Stopped) => {
                    progress.go_on()?;
                    return Err(went_away());
                }
                Err(Poured::Source(error)) => return Ok(Brought::Failed(error.to_string())),
                Err(Poured::Target(error)) => {
                    self.can_go_on(&error)?;
                    return Ok(Brought::Failed(error.to_string()));
                }
            };
            let after = file.metadata().map_err(BackupError::Library)?;
            let modified = nanoseconds(&after);
            if size != after.len() || modified != nanoseconds(&before) {
                continue;
            }
            // Only for people looking through the folder; the list has it
            // exactly.
            let _ = set_modified(&part, modified);
            return Ok(Brought::Copied(Entry {
                path: path.to_owned(),
                folder: false,
                size,
                modified,
                hash,
                checked: 0,
                damaged: false,
            }));
        }
        Ok(Brought::Failed(
            "it was being changed. The next backup will try again.".into(),
        ))
    }

    /// Whether a failure on the backup disk is about one file, such as a
    /// name it cannot hold, or about the disk.
    fn can_go_on(&self, error: &std::io::Error) -> Result<(), BackupError> {
        let to = self.backup.to;
        if error.kind() == ErrorKind::StorageFull {
            return Err(BackupError::NoRoom {
                needed: ROOM,
                free: to.free_bytes().unwrap_or(0),
            });
        }
        if !to.is_there() {
            return Err(went_away());
        }
        if error.kind() == ErrorKind::ReadOnlyFilesystem {
            return Err(BackupError::Destination(std::io::Error::from(error.kind())));
        }
        Ok(())
    }

    fn note(&mut self, entry: Entry) -> Result<(), BackupError> {
        self.waiting.push(entry);
        if self.waiting.len() >= SYNC_ENTRIES || self.synced.elapsed() >= SYNC_EVERY {
            self.sync()?;
        }
        Ok(())
    }

    /// Makes sure the copies are on the disk, and only then lists them.
    fn sync(&mut self) -> Result<(), BackupError> {
        let mut write = || -> std::io::Result<()> {
            #[cfg(target_os = "linux")]
            rustix::fs::syncfs(File::open(&self.files)?)?;
            for entry in &self.waiting {
                self.list.write(entry)?;
            }
            self.list.sync()
        };
        write().map_err(BackupError::Destination)?;
        self.waiting.clear();
        self.synced = Instant::now();
        Ok(())
    }
}

enum Brought {
    Copied(Entry),
    Vanished,
    Failed(String),
}

/// Opens a file, and only a file: what was one when it was listed may be
/// a link by now.
fn open(path: &Path) -> std::io::Result<(File, fs::Metadata)> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        let flags = rustix::fs::OFlags::NOFOLLOW | rustix::fs::OFlags::NONBLOCK;
        options.custom_flags(flags.bits() as i32);
    }
    let file = options.open(path)?;
    let meta = file.metadata()?;
    if !meta.is_file() {
        return Err(std::io::Error::other("it is not a file any more"));
    }
    Ok((file, meta))
}

enum Poured {
    Stopped,
    Source(std::io::Error),
    Target(std::io::Error),
}

/// Reads to the end, hashing, and writes it all to `to`.
fn pour(
    from: &mut File,
    mut to: Option<&mut File>,
    progress: &Progress,
) -> Result<(String, u64), Poured> {
    let mut hasher = blake3::Hasher::new();
    let mut chunk = vec![0; CHUNK];
    let mut size = 0;
    loop {
        if progress.go_on().is_err() {
            return Err(Poured::Stopped);
        }
        let read = match from.read(&mut chunk) {
            Ok(0) => break,
            Ok(read) => read,
            Err(error) if error.kind() == ErrorKind::Interrupted => continue,
            Err(error) => return Err(Poured::Source(error)),
        };
        hasher.update(&chunk[..read]);
        if let Some(to) = to.as_mut() {
            to.write_all(&chunk[..read]).map_err(Poured::Target)?;
        }
        size += read as u64;
        progress.add(read as u64);
    }
    Ok((hasher.finalize().to_hex().to_string(), size))
}

/// Reads a copy back, from the disk rather than from memory.
fn hash_of(path: &Path, progress: &Progress) -> std::io::Result<String> {
    let (mut file, _) = open(path)?;
    #[cfg(target_os = "linux")]
    let _ = rustix::fs::fadvise(&file, 0, None, rustix::fs::Advice::DontNeed);
    match pour(&mut file, None, progress) {
        Ok((hash, _)) => Ok(hash),
        Err(Poured::Source(error) | Poured::Target(error)) => Err(error),
        Err(Poured::Stopped) => Err(ErrorKind::Interrupted.into()),
    }
}

fn set_modified(file: &File, nanoseconds: i64) -> std::io::Result<()> {
    let since = Duration::from_nanos(nanoseconds.unsigned_abs());
    let at = if nanoseconds < 0 {
        UNIX_EPOCH.checked_sub(since)
    } else {
        UNIX_EPOCH.checked_add(since)
    };
    file.set_modified(at.ok_or(ErrorKind::InvalidInput)?)
}

/// Says that a folder is being restored into, so that a restore that was
/// interrupted can go on, and nothing else is ever written over.
const RESTORING: &str = ".homecloud-restoring";

#[derive(Debug, Default)]
pub struct Restored {
    pub files: u64,
    pub bytes: u64,
    pub problems: Problems,
}

/// Whether a restore may write here: an empty folder, or one a restore of
/// the same backup was interrupted in.
pub fn may_restore_into(library: &Path, name: &str) -> Result<(), BackupError> {
    match fs::read_to_string(library.join(RESTORING)) {
        Ok(begun) if begun == name => return Ok(()),
        Ok(begun) => {
            return Err(BackupError::Unusable(format!(
                "A restore of the backup from {begun} was begun in this folder. Finish that one, \
                 or empty the folder first."
            )))
        }
        Err(_) => {}
    }
    for entry in fs::read_dir(library).map_err(BackupError::Library)? {
        let name = entry.map_err(BackupError::Library)?.file_name();
        let name = name.to_string_lossy();
        // What a new disk, or a server that has only just started, has.
        if name != "lost+found" && !name.starts_with(".homecloud-") {
            return Err(BackupError::Unusable(format!(
                "The library folder is not empty: it has \"{name}\" in it. A restore only writes \
                 into an empty folder, so that it can never replace anything."
            )));
        }
    }
    Ok(())
}

/// Puts the library back as it was at one backup.
pub fn restore(
    from: &Destination,
    name: &str,
    library: &Path,
    progress: &Progress,
) -> Result<Restored, BackupError> {
    may_restore_into(library, name)?;
    let list =
        || Reader::finished(&from.folder_of(name).join(LIST)).map_err(BackupError::Destination);
    let mut total = 0;
    for entry in list()? {
        total += entry?.size;
    }
    if let Some(free) = free_bytes(library) {
        // Less what an interrupted restore brought already, which is not
        // counted: better to ask for too much.
        if total > free && !library.join(RESTORING).exists() {
            return Err(BackupError::Unusable(format!(
                "The library's disk is too small: the backup is {} and {} is free.",
                crate::size(total),
                crate::size(free)
            )));
        }
    }
    fs::write(library.join(RESTORING), name).map_err(BackupError::Library)?;
    progress.enter(Phase::Copying, total);

    // Where each file may be, the most likely first.
    let mut places: Vec<PathBuf> = from
        .folders()
        .map_err(BackupError::Destination)?
        .into_iter()
        .filter(|later| later.as_str() > name)
        .map(|later| from.folder_of(&later).join(REPLACED))
        .filter(|replaced| replaced.is_dir())
        .collect();
    places.push(from.root().join(FILES));

    let mut result = Restored::default();
    for entry in list()? {
        progress.go_on()?;
        let entry = entry?;
        let target = library.join(&entry.path);
        if entry.folder {
            fs::create_dir_all(&target).map_err(BackupError::Library)?;
            continue;
        }
        let there = fs::symlink_metadata(&target).is_ok_and(|meta| {
            meta.is_file() && meta.len() == entry.size && nanoseconds(&meta) == entry.modified
        });
        if there {
            progress.add(entry.size);
        } else if let Err(why) = bring_back(&places, &entry, &target, library, progress)? {
            result.problems.add(format!("{}: {why}", entry.path));
            continue;
        }
        result.files += 1;
        result.bytes += entry.size;
    }
    #[cfg(target_os = "linux")]
    File::open(library)
        .and_then(|folder| Ok(rustix::fs::syncfs(folder)?))
        .map_err(BackupError::Library)?;
    Ok(result)
}

/// Called when the database is back as well.
pub fn restore_is_done(library: &Path) -> Result<(), BackupError> {
    fs::remove_file(library.join(RESTORING)).map_err(BackupError::Library)
}

fn bring_back(
    places: &[PathBuf],
    entry: &Entry,
    target: &Path,
    library: &Path,
    progress: &Progress,
) -> Result<Result<(), String>, BackupError> {
    let part = library.join(".homecloud-restoring.part");
    let mut why = "it is not on the backup disk".to_owned();
    for place in places {
        let (mut file, meta) = match open(&place.join(&entry.path)) {
            Ok(open) => open,
            Err(error) if error.kind() == ErrorKind::NotFound => continue,
            Err(error) => {
                why = error.to_string();
                continue;
            }
        };
        if meta.len() != entry.size {
            why = "the copy does not match".into();
            continue;
        }
        let mut out = File::create(&part).map_err(BackupError::Library)?;
        match pour(&mut file, Some(&mut out), progress) {
            Ok((hash, _)) if hash == entry.hash => {
                set_modified(&out, entry.modified).map_err(BackupError::Library)?;
                if let Some(folder) = target.parent() {
                    fs::create_dir_all(folder).map_err(BackupError::Library)?;
                }
                fs::rename(&part, target).map_err(BackupError::Library)?;
                return Ok(Ok(()));
            }
            Ok(_) => why = "the copy does not match".into(),
            Err(Poured::Source(error)) => why = error.to_string(),
            Err(Poured::Target(error)) => return Err(BackupError::Library(error)),
            Err(Poured::Stopped) => progress.go_on()?,
        }
    }
    let _ = fs::remove_file(&part);
    Ok(Err(why))
}
