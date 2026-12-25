//! Keeps a folder on this computer the same as one in HomeCloud.
//!
//! What it promises, above speed and above being finished:
//!
//! - A file changed in both places is kept twice, never merged or chosen
//!   between.
//! - Nothing is deleted. What goes from the server goes to its trash; what
//!   goes from here is set aside for a month.
//! - Every change on the server names the version it is based on, so one
//!   made elsewhere in the meantime is not written over.
//! - If it cannot see all of either side it does nothing at all.

mod local;
pub mod plan;
mod remote;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{bail, ensure, Context, Result};
use futures::stream::{self, StreamExt};
use serde::{Deserialize, Serialize};

use local::OWN;
use plan::{Agreed, Local, Remote, Step};
use remote::{Outcome, Server};

/// Longer than any disk's clock takes to move on.
const SETTLED: Duration = Duration::from_millis(50);
/// Files moved at once.
const AT_ONCE: usize = 4;
/// Files finished between writing down that they are.
const SAVE_EVERY: usize = 100;
/// A pass can make work for another: keeping both copies of a conflict
/// leaves one still to send.
const PASSES: usize = 3;

pub struct Options {
    pub folder: PathBuf,
    pub address: String,
    pub name: String,
    pub password: String,
    /// What to call this computer in the name of a kept copy.
    pub computer: String,
    /// Go ahead even if it would remove most of what is there.
    pub allow_deletes: bool,
}

/// What one run did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Report {
    pub uploaded: usize,
    pub downloaded: usize,
    pub deleted: usize,
    /// Where a file changed on both sides, the copy kept beside it.
    pub conflicts: Vec<String>,
    /// Left alone, and why. Nothing is wrong with them or done to them.
    pub held: Vec<(String, String)>,
    /// Tried and not managed. They are tried again next time.
    pub failed: Vec<(String, String)>,
}

/// What both sides were when they last agreed.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Memory {
    address: String,
    files: BTreeMap<String, Agreed>,
    folders: BTreeSet<String>,
}

pub struct Sync {
    options: Options,
    server: Server,
    root: PathBuf,
    ignores_case: bool,
    memory: Memory,
    /// Held for as long as this runs, so two cannot work on one folder.
    _only: fs::File,
}

/// What happened to one file.
enum Done {
    Uploaded(Agreed),
    Downloaded(Agreed),
    Same(Agreed),
    Conflict(Agreed, String),
    Deleted,
    Forgotten,
    /// Something changed since it was looked at. Next pass will see.
    Later,
}

impl Sync {
    pub fn open(options: Options) -> Result<Self> {
        let root = fs::canonicalize(&options.folder)
            .with_context(|| format!("{} is not there", options.folder.display()))?;
        ensure!(root.is_dir(), "{} is not a folder", root.display());
        let server = Server::new(
            &options.address,
            options.name.clone(),
            options.password.clone(),
        )?;

        let own = root.join(OWN);
        let ignores_case = local::ignores_case(&own)
            .with_context(|| format!("cannot write in {}", root.display()))?;
        let only = fs::File::create(own.join("lock"))?;
        ensure!(
            only.try_lock().is_ok(),
            "another sync is already running on this folder"
        );
        // Downloads a previous run did not finish.
        let _ = fs::remove_dir_all(own.join("incoming"));
        fs::create_dir_all(own.join("incoming"))?;
        local::forget_old(&root)?;

        let memory = match fs::read(own.join("memory.json")) {
            Ok(bytes) => serde_json::from_slice::<Memory>(&bytes).context(
                "what the last sync remembered cannot be read; delete .homecloud-sync/memory.json to compare everything afresh",
            )?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => Memory {
                address: options.address.clone(),
                ..Memory::default()
            },
            Err(error) => return Err(error.into()),
        };
        // Remembered about another place, every file here would look
        // deleted there.
        ensure!(
            memory.address == options.address,
            "this folder is synced with {}; use another folder, or delete .homecloud-sync to start again with {}",
            memory.address,
            options.address
        );

        Ok(Self {
            options,
            server,
            root,
            ignores_case,
            memory,
            _only: only,
        })
    }

    /// Makes both sides the same.
    pub async fn run(&mut self) -> Result<Report> {
        let mut report = Report::default();
        for _ in 0..PASSES {
            let before = report.uploaded + report.downloaded + report.deleted;
            let settled = self.pass(&mut report).await?;
            if settled || report.uploaded + report.downloaded + report.deleted == before {
                break;
            }
        }
        Ok(report)
    }

    /// One look at both sides and everything it calls for. `true` when
    /// there was nothing to do.
    async fn pass(&mut self, report: &mut Report) -> Result<bool> {
        ensure!(
            self.root.is_dir(),
            "{} is no longer there",
            self.root.display()
        );
        let root = self.root.clone();
        let here = tokio::task::spawn_blocking(move || local::tree(&root)).await??;
        let there = self.server.tree().await?;

        let held = self.held(&here, &there);
        report.held = held
            .iter()
            .map(|(path, why)| (path.clone(), (*why).to_owned()))
            .collect();
        report.failed.clear();
        let ours = |path: &String| {
            !local::is_ignored(path)
                && !held
                    .keys()
                    .any(|other| path == other || path.starts_with(&format!("{other}/")))
        };

        let local_files = keep(here.files, ours);
        let remote_files = keep(there.files.clone(), ours);
        let agreed = keep(self.memory.files.clone(), ours);
        let steps = plan::plan(&local_files, &remote_files, &agreed);
        if let (Some((side, going)), false) = (
            plan::alarming(&steps, agreed.len()),
            self.options.allow_deletes,
        ) {
            bail!(
                "stopped without changing anything: {going} of {} files would be removed {side}. \
                 If a disk is unplugged, plug it back in. If you meant it, run again with --allow-deletes.",
                agreed.len()
            );
        }

        let mut idle = steps.is_empty();
        idle &= !self
            .make_folders(&here.folders, &there.folders, &ours, report)
            .await?;
        self.make_room(&steps, &there.folders, report).await;

        // Removals last, and memory written as it goes, so an interruption
        // costs little and never leaves a file gone before its other
        // changes have been made.
        let (first, removals): (Vec<_>, Vec<_>) = steps.into_iter().partition(|(_, step)| {
            !matches!(step, Step::DeleteRemote { .. } | Step::SetAsideLocal)
        });
        for some in first.chunks(SAVE_EVERY).chain(removals.chunks(SAVE_EVERY)) {
            let this = &*self;
            let done: Vec<(String, Result<Done>)> = stream::iter(some.iter().cloned())
                .map(|(path, step)| {
                    let local = local_files.get(&path).cloned();
                    let remote = remote_files.get(&path).cloned();
                    async move {
                        let done = this.carry_out(&path, step, local, remote).await;
                        (path, done)
                    }
                })
                .buffer_unordered(AT_ONCE)
                .collect()
                .await;
            for (path, done) in done {
                self.note(path, done, report);
            }
            self.save()?;
        }

        idle &= !self
            .remove_folders(&here.folders, &there, &ours, report)
            .await?;
        self.save()?;
        Ok(idle)
    }

    /// Paths neither side should be touched at, and why.
    fn held(&self, here: &local::Tree, there: &remote::Tree) -> BTreeMap<String, &'static str> {
        let mut held = here.held.clone();
        let remote = || there.files.keys().chain(&there.folders);
        for path in remote() {
            if let Some(why) = local::cannot_hold(path) {
                held.insert(path.clone(), why);
            }
        }
        for path in here
            .files
            .keys()
            .filter(|path| there.folders.contains(*path))
        {
            held.insert(path.clone(), "it is a file here and a folder on the server");
        }
        for path in there
            .files
            .keys()
            .filter(|path| here.folders.contains(*path))
        {
            held.insert(path.clone(), "it is a folder here and a file on the server");
        }
        if self.ignores_case {
            // Two files there would be one here, and the second to arrive
            // would look like a change to the first.
            let mut names: BTreeMap<String, BTreeSet<&String>> = BTreeMap::new();
            for path in remote().chain(here.files.keys()).chain(&here.folders) {
                names.entry(path.to_lowercase()).or_default().insert(path);
            }
            for clash in names.values().filter(|paths| paths.len() > 1) {
                for path in clash {
                    held.insert(
                        (*path).clone(),
                        "another name differs only in capitals, and this disk cannot tell them apart",
                    );
                }
            }
        }
        held
    }

    async fn carry_out(
        &self,
        path: &str,
        step: Step,
        local: Option<Local>,
        remote: Option<Remote>,
    ) -> Result<Done> {
        let file = self.root.join(path);
        // A disk's clock moves in steps of some milliseconds. A second save
        // within the step the first was in leaves the time as it was, so a
        // file is not taken as read until that step is over.
        if let Some(local) = &local {
            let age = SystemTime::now()
                .duration_since(UNIX_EPOCH)?
                .as_nanos()
                .saturating_sub(local.modified_ns.max(0) as u128);
            if age < SETTLED.as_nanos() {
                tokio::time::sleep(SETTLED).await;
            }
        }
        // Everything that follows was decided on a look some time ago.
        if local::look(&file)? != local {
            return Ok(Done::Later);
        }
        match step {
            Step::Forget => Ok(Done::Forgotten),
            Step::Upload { replacing } => {
                let local = local.context("nothing to send")?;
                match self
                    .server
                    .upload(
                        path,
                        &file,
                        local.size,
                        local.modified_ns,
                        replacing.as_deref(),
                    )
                    .await?
                {
                    // Recorded as it was when it was read. If it changed
                    // while it was being sent, it will not match, and is
                    // sent again.
                    Outcome::Done(etag) => Ok(Done::Uploaded(Agreed { local, etag })),
                    Outcome::Changed => Ok(Done::Later),
                }
            }
            Step::Download => {
                let remote = remote.context("nothing to fetch")?;
                let Some((arrived, etag)) = self.fetch(path, &remote).await? else {
                    return Ok(Done::Later);
                };
                if local::look(&file)? != local {
                    let _ = fs::remove_file(&arrived);
                    return Ok(Done::Later);
                }
                if local.is_some() {
                    local::set_aside(&self.root, path)?;
                }
                self.place(&arrived, &file, etag).map(Done::Downloaded)
            }
            Step::DeleteRemote { etag } => match self.server.delete(path, Some(&etag)).await? {
                Outcome::Done(_) => Ok(Done::Deleted),
                Outcome::Changed => Ok(Done::Later),
            },
            Step::SetAsideLocal => {
                local::set_aside(&self.root, path)?;
                Ok(Done::Deleted)
            }
            Step::Reconcile => {
                let (local, remote) = (
                    local.context("nothing here")?,
                    remote.context("nothing there")?,
                );
                self.reconcile(path, &file, local, remote).await
            }
        }
    }

    /// Two versions with nothing to say one follows the other. The same
    /// contents after all, or both are kept.
    async fn reconcile(
        &self,
        path: &str,
        file: &Path,
        local: Local,
        remote: Remote,
    ) -> Result<Done> {
        // Starting on a folder copied by other means, or carrying on
        // without memory of last time: the same size at the same
        // nanosecond is the same file, and a whole library need not be
        // fetched to find that out. The same second would not do.
        if local.size == remote.size && remote.modified_ns == Some(local.modified_ns) {
            return Ok(Done::Same(Agreed {
                local,
                etag: remote.etag,
            }));
        }

        let Some((arrived, etag)) = self.fetch(path, &remote).await? else {
            return Ok(Done::Later);
        };
        if local.size == remote.size && same_contents(&arrived, file)? {
            let _ = fs::remove_file(&arrived);
            return Ok(Done::Same(Agreed { local, etag }));
        }
        if local::look(file)? != Some(local) {
            let _ = fs::remove_file(&arrived);
            return Ok(Done::Later);
        }

        let copy = self.conflict_name(path)?;
        local::put(file, &self.root.join(&copy))?;
        self.place(&arrived, file, etag)
            .map(|agreed| Done::Conflict(agreed, copy))
    }

    async fn fetch(&self, path: &str, remote: &Remote) -> Result<Option<(PathBuf, String)>> {
        let arrived = self
            .root
            .join(OWN)
            .join("incoming")
            .join(uuid::Uuid::new_v4().simple().to_string());
        let fetched = self.server.download(path, &arrived).await;
        match fetched {
            Ok(Outcome::Done(etag)) => {
                if let Some(at) = remote.modified_ns.filter(|_| etag == remote.etag) {
                    let to = UNIX_EPOCH + Duration::from_nanos(at.max(0) as u64);
                    fs::File::options()
                        .write(true)
                        .open(&arrived)?
                        .set_modified(to)?;
                }
                Ok(Some((arrived, etag)))
            }
            Ok(Outcome::Changed) => Ok(None),
            Err(error) => {
                let _ = fs::remove_file(&arrived);
                Err(error)
            }
        }
    }

    fn place(&self, arrived: &Path, file: &Path, etag: String) -> Result<Agreed> {
        // Looked at before it is where anyone can change it.
        let local = local::look(arrived)?.context("the download is gone")?;
        local::put(arrived, file)?;
        Ok(Agreed { local, etag })
    }

    /// `report (from Ada's laptop, 2026-12-24).docx`, or the next free one.
    fn conflict_name(&self, path: &str) -> Result<String> {
        let (folder, name) = path.rsplit_once('/').map_or(("", path), |(a, b)| (a, b));
        let (stem, extension) = match name.rsplit_once('.') {
            Some((stem, extension)) if !stem.is_empty() => (stem, format!(".{extension}")),
            _ => (name, String::new()),
        };
        let computer: String = self
            .options
            .computer
            .chars()
            .map(|c| {
                if c.is_alphanumeric() || " -_'".contains(c) {
                    c
                } else {
                    '-'
                }
            })
            .take(40)
            .collect();
        let today = time::OffsetDateTime::now_utc().date();
        let folder = if folder.is_empty() {
            String::new()
        } else {
            format!("{folder}/")
        };
        for n in 1..1_000 {
            let again = if n == 1 {
                String::new()
            } else {
                format!(" {n}")
            };
            let candidate = format!("{folder}{stem} (from {computer}, {today}{again}){extension}");
            if self.root.join(&candidate).symlink_metadata().is_err() {
                return Ok(candidate);
            }
        }
        bail!("there are too many kept copies of it already")
    }

    fn note(&mut self, path: String, done: Result<Done>, report: &mut Report) {
        let agreed = match done {
            Ok(Done::Uploaded(agreed)) => {
                report.uploaded += 1;
                agreed
            }
            Ok(Done::Downloaded(agreed)) => {
                report.downloaded += 1;
                agreed
            }
            Ok(Done::Same(agreed)) => agreed,
            Ok(Done::Conflict(agreed, copy)) => {
                report.downloaded += 1;
                report.conflicts.push(copy);
                agreed
            }
            Ok(Done::Deleted) => {
                report.deleted += 1;
                self.memory.files.remove(&path);
                return;
            }
            Ok(Done::Forgotten) => {
                self.memory.files.remove(&path);
                return;
            }
            Ok(Done::Later) => return,
            Err(error) => {
                report.failed.push((path, format!("{error:#}")));
                return;
            }
        };
        self.memory.files.insert(path, agreed);
    }

    /// New folders, on whichever side lacks them. `true` if there were any.
    async fn make_folders(
        &mut self,
        here: &BTreeSet<String>,
        there: &BTreeSet<String>,
        ours: &impl Fn(&String) -> bool,
        report: &mut Report,
    ) -> Result<bool> {
        let mut any = false;
        // In order, so a folder comes before what is in it.
        for folder in here.union(there).filter(|folder| ours(folder)) {
            let known = self.memory.folders.contains(folder);
            let made = match (here.contains(folder), there.contains(folder)) {
                (true, true) => Ok(()),
                (true, false) if !known => {
                    any = true;
                    self.server.make_folder(folder).await
                }
                (false, true) if !known => {
                    any = true;
                    fs::create_dir_all(self.root.join(folder)).map_err(Into::into)
                }
                // Removed on one side. Something may yet need it there;
                // that is known once the files have been seen to.
                _ => continue,
            };
            // One that is refused, as someone who may only look is, must
            // not keep everything else from arriving.
            match made {
                Ok(()) => {
                    self.memory.folders.insert(folder.clone());
                }
                Err(error) => report.failed.push((folder.clone(), format!("{error:#}"))),
            }
        }
        Ok(any)
    }

    /// Folders deleted on the server that something is about to be sent
    /// into, because it was changed here since.
    async fn make_room(
        &mut self,
        steps: &BTreeMap<String, Step>,
        there: &BTreeSet<String>,
        report: &mut Report,
    ) {
        let mut needed = BTreeSet::new();
        for (path, step) in steps {
            if !matches!(step, Step::Upload { .. }) {
                continue;
            }
            for (at, _) in path.match_indices('/') {
                let folder = &path[..at];
                // The others were made just now, or could not be.
                if !there.contains(folder) && self.memory.folders.contains(folder) {
                    needed.insert(folder.to_owned());
                }
            }
        }
        for folder in needed {
            if let Err(error) = self.server.make_folder(&folder).await {
                report.failed.push((folder, format!("{error:#}")));
            }
        }
    }

    /// Folders gone from one side go from the other, once nothing is left
    /// in them. `true` if there were any.
    async fn remove_folders(
        &mut self,
        here: &BTreeSet<String>,
        there: &remote::Tree,
        ours: &impl Fn(&String) -> bool,
        report: &mut Report,
    ) -> Result<bool> {
        let known: Vec<String> = self
            .memory
            .folders
            .iter()
            .filter(|folder| ours(folder))
            .cloned()
            .collect();
        let mut any = false;
        // Deepest first.
        for folder in known.into_iter().rev() {
            let inside = format!("{folder}/");
            let removed = match (here.contains(&folder), there.folders.contains(&folder)) {
                (true, true) => continue,
                (false, false) => true,
                (true, false) => {
                    let path = self.root.join(&folder);
                    !path.is_dir() || local::remove_if_empty(&path)?
                }
                (false, true) => {
                    // Everything the server had in it has gone by now, or
                    // it stays. Files still remembered are still there.
                    let left = there.files.keys().any(|file| {
                        file.starts_with(&inside)
                            && (local::is_ignored(file) || self.memory.files.contains_key(file))
                    });
                    let failed = report
                        .failed
                        .iter()
                        .any(|(file, _)| file.starts_with(&inside));
                    // Asked again just before: deleting a folder takes
                    // whatever is in it, including what has just arrived.
                    if left
                        || failed
                        || self.root.join(&folder).is_dir()
                        || !self.server.is_empty(&folder).await?
                    {
                        false
                    } else {
                        self.server.delete(&folder, None).await? != Outcome::Changed
                    }
                }
            };
            if removed {
                self.memory.folders.remove(&folder);
                any = true;
            }
        }
        Ok(any)
    }

    fn save(&self) -> Result<()> {
        let own = self.root.join(OWN);
        let new = own.join("memory.json.new");
        let file = fs::File::create(&new)?;
        serde_json::to_writer(io::BufWriter::new(&file), &self.memory)?;
        file.sync_all()?;
        fs::rename(new, own.join("memory.json"))?;
        Ok(())
    }
}

fn keep<T>(map: BTreeMap<String, T>, ours: impl Fn(&String) -> bool) -> BTreeMap<String, T> {
    map.into_iter().filter(|(path, _)| ours(path)).collect()
}

fn same_contents(a: &Path, b: &Path) -> io::Result<bool> {
    use std::io::Read;
    let (mut a, mut b) = (
        io::BufReader::with_capacity(1 << 20, fs::File::open(a)?),
        io::BufReader::with_capacity(1 << 20, fs::File::open(b)?),
    );
    let (mut from_a, mut from_b) = (vec![0u8; 1 << 16], vec![0u8; 1 << 16]);
    loop {
        let read = a.read(&mut from_a)?;
        if read == 0 {
            return Ok(b.read(&mut from_b)? == 0);
        }
        if b.read_exact(&mut from_b[..read]).is_err() || from_a[..read] != from_b[..read] {
            return Ok(false);
        }
    }
}
