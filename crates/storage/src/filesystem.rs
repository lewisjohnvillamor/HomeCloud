//! Local filesystem backend.
//!
//! The root is canonicalised once at construction. Every resolved path is
//! checked to be inside that root, and symbolic links are never followed,
//! so a link planted inside the library cannot be used to read the rest
//! of the host.

use std::future::Future;
use std::io;
use std::path::{Path, PathBuf};
use std::pin::Pin;

use tokio::fs;
use tokio::io::AsyncWriteExt;

use crate::path::LibraryPath;
use crate::{
    Entry, EntryKind, MutableStorage, ReadOnlyStorage, StorageError, DERIVATIVES_DIRECTORY,
    TRASH_DIRECTORY, UPLOAD_DIRECTORY, VERSIONS_DIRECTORY,
};

#[derive(Debug, Clone)]
pub struct FilesystemStorage {
    root: PathBuf,
}

impl FilesystemStorage {
    /// Opens a library root. The directory must already exist: creating
    /// it implicitly would turn a typo in configuration into a silently
    /// empty library.
    pub async fn open(root: impl AsRef<Path>) -> Result<Self, StorageError> {
        let root = fs::canonicalize(root.as_ref())
            .await
            .map_err(map_io_error)?;

        let metadata = fs::metadata(&root).await.map_err(map_io_error)?;
        if !metadata.is_dir() {
            return Err(StorageError::NotADirectory);
        }

        Ok(Self { root })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Resolves a library path to a filesystem path.
    ///
    /// Each component is inspected with `symlink_metadata`, which does
    /// not follow links, so a symlink anywhere along the path is refused
    /// rather than traversed. The result is then compared against the
    /// canonical root as a second, independent check.
    async fn resolve(&self, path: &LibraryPath) -> Result<PathBuf, StorageError> {
        let mut resolved = self.root.clone();

        for component in path.as_path().components() {
            resolved.push(component);

            let metadata = fs::symlink_metadata(&resolved)
                .await
                .map_err(map_io_error)?;
            if metadata.is_symlink() {
                tracing::debug!("refused to follow a symbolic link inside the library root");
                return Err(StorageError::SymlinkNotFollowed);
            }
        }

        if !resolved.starts_with(&self.root) {
            return Err(StorageError::OutsideRoot);
        }

        Ok(resolved)
    }

    fn entry_for(path: LibraryPath, resolved: &Path, metadata: &std::fs::Metadata) -> Entry {
        let name = match resolved.file_name() {
            Some(name) => name.to_string_lossy().into_owned(),
            // Only the root has no file name of its own.
            None => String::new(),
        };

        Entry {
            path,
            name,
            kind: if metadata.is_dir() {
                EntryKind::Directory
            } else {
                EntryKind::File
            },
            size_bytes: metadata.len(),
            modified: metadata.modified().ok(),
        }
    }
}

impl ReadOnlyStorage for FilesystemStorage {
    async fn stat(&self, path: &LibraryPath) -> Result<Entry, StorageError> {
        let resolved = self.resolve(path).await?;
        let metadata = fs::symlink_metadata(&resolved)
            .await
            .map_err(map_io_error)?;

        Ok(Self::entry_for(path.clone(), &resolved, &metadata))
    }

    async fn list(&self, path: &LibraryPath) -> Result<Vec<Entry>, StorageError> {
        let resolved = self.resolve(path).await?;

        let metadata = fs::symlink_metadata(&resolved)
            .await
            .map_err(map_io_error)?;
        if !metadata.is_dir() {
            return Err(StorageError::NotADirectory);
        }

        let mut reader = fs::read_dir(&resolved).await.map_err(map_io_error)?;
        let mut entries = Vec::new();

        while let Some(child) = reader.next_entry().await.map_err(map_io_error)? {
            let file_name = child.file_name();
            let Some(name) = file_name.to_str() else {
                // A name the platform cannot represent as UTF-8 cannot be
                // addressed by the API; skipping it is safer than
                // inventing a lossy name that resolves elsewhere.
                tracing::warn!("skipping directory entry with a non-UTF-8 name");
                continue;
            };

            // Symlinks are omitted rather than described: reporting one
            // would invite a caller to follow it, and its target may sit
            // outside the library root.
            let metadata = child.metadata().await.map_err(map_io_error)?;
            if metadata.is_symlink() {
                continue;
            }

            let child_path = path.join_segment(name)?;
            entries.push(Self::entry_for(child_path, &child.path(), &metadata));
        }

        Ok(entries)
    }
}

/// Maps filesystem errors to the storage vocabulary. Raw `io::Error`
/// messages can contain absolute host paths, so they are not propagated.
fn map_io_error(error: io::Error) -> StorageError {
    match error.kind() {
        io::ErrorKind::NotFound => StorageError::NotFound,
        io::ErrorKind::PermissionDenied => StorageError::PermissionDenied,
        io::ErrorKind::NotADirectory => StorageError::NotADirectory,
        _ => {
            tracing::warn!(kind = ?error.kind(), "unexpected storage error");
            StorageError::Unavailable
        }
    }
}

/// Whether a failed `rename` means the two paths are on different
/// filesystems.
///
/// A library root is one path to this server, but it need not be one
/// disk: mounting an external drive at `library/photos` is an ordinary
/// thing to do, and it makes moving a file out of that folder a copy
/// rather than a rename.
fn is_cross_device(error: &io::Error) -> bool {
    matches!(error.kind(), io::ErrorKind::CrossesDevices)
}

/// Whether a failed `hard_link` means this filesystem cannot link,
/// rather than that this particular link was refused.
fn cannot_link(error: &io::Error) -> bool {
    is_cross_device(error)
        || matches!(
            error.kind(),
            // exFAT and FAT32 — what most external drives are sold
            // formatted as — have no hard links at all. They report the
            // attempt as `EPERM` rather than as unsupported, which is
            // indistinguishable here from a genuine permission problem;
            // falling back on both costs nothing, because a copy that
            // is truly not permitted fails the same way and reports the
            // same error.
            io::ErrorKind::Unsupported | io::ErrorKind::PermissionDenied
        )
}

/// Copies `source` to `target`, which must not already exist.
///
/// `create_new` is what makes this a safe substitute for `hard_link`:
/// it refuses an existing destination in the same atomic step the link
/// would have, so two uploads racing for one name still cannot lose one
/// another on a filesystem that has no links.
async fn copy_into_new(source: &Path, target: &Path) -> io::Result<()> {
    let mut reader = fs::File::open(source).await?;
    let mut writer = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(target)
        .await?;

    // Anything that goes wrong from here leaves a partial file where a
    // whole one belongs, which is worse than the failure itself: it
    // looks like a real file to every later scan. So the destination is
    // removed on the way out.
    let copied = async {
        tokio::io::copy(&mut reader, &mut writer).await?;
        // A copy is only a move once the bytes are actually on the
        // other disk; the source is about to be deleted.
        writer.sync_all().await
    }
    .await;

    if let Err(error) = copied {
        drop(writer);
        let _ = fs::remove_file(target).await;
        return Err(error);
    }

    Ok(())
}

/// Links `source` at `target`, copying instead where the filesystem
/// cannot link. The source is left alone either way.
async fn link_into_new(source: &Path, target: &Path) -> io::Result<()> {
    match fs::hard_link(source, target).await {
        Err(error) if cannot_link(&error) => copy_into_new(source, target).await,
        other => other,
    }
}

/// Moves an entry that `rename` could not, by copying it across and
/// removing the original.
///
/// The whole tree is copied first and the original removed only once the
/// copy is complete. Removing each file as soon as it was copied left a
/// folder split across two disks when anything failed part-way, with the
/// moved half nowhere the catalog knew of. On failure the partial copy is
/// removed instead.
async fn move_across(source: PathBuf, target: PathBuf) -> io::Result<()> {
    if let Err(error) = copy_tree(source.clone(), target.clone()).await {
        let _ = remove_entry(&target).await;
        return Err(error);
    }
    remove_entry(&source).await
}

/// Copies an entry and everything under it to a target that must not
/// exist. Boxed because it recurses.
///
/// A symbolic link is recreated as the same link, never followed: opening
/// it as a file copied whatever it pointed at — anywhere on the machine —
/// into the library as an ordinary file. Anything that is neither file,
/// folder nor link (a FIFO, a device) is refused: opening a FIFO to read
/// it blocks for ever.
fn copy_tree(
    source: PathBuf,
    target: PathBuf,
) -> Pin<Box<dyn Future<Output = io::Result<()>> + Send>> {
    Box::pin(async move {
        let metadata = fs::symlink_metadata(&source).await?;
        let kind = metadata.file_type();

        if kind.is_symlink() {
            let points_to = fs::read_link(&source).await?;
            return fs::symlink(points_to, &target).await;
        }
        if kind.is_file() {
            return copy_into_new(&source, &target).await;
        }
        if !kind.is_dir() {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "not a file, folder or link",
            ));
        }

        fs::create_dir(&target).await?;
        let mut entries = fs::read_dir(&source).await?;
        while let Some(entry) = entries.next_entry().await? {
            copy_tree(entry.path(), target.join(entry.file_name())).await?;
        }
        Ok(())
    })
}

/// Removes a file, link or whole folder, never following a link.
async fn remove_entry(path: &Path) -> io::Result<()> {
    match fs::symlink_metadata(path).await {
        Ok(metadata) if metadata.is_dir() => fs::remove_dir_all(path).await,
        Ok(_) => fs::remove_file(path).await,
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

/// Renames `source` to `target`, falling back to a copy when the two are
/// on different filesystems.
async fn rename_or_move(source: &Path, target: &Path) -> io::Result<()> {
    match fs::rename(source, target).await {
        // Only a genuine cross-device rename falls back. Unlike linking,
        // renaming works on every filesystem here, so any other failure
        // is a real one and copying would not fix it.
        Err(error) if is_cross_device(&error) => {
            move_across(source.to_path_buf(), target.to_path_buf()).await
        }
        other => other,
    }
}

/// Renames `source` to `target` without ever replacing what is there.
///
/// `rename` silently replaces a file, so one that appeared between a check
/// and the move was lost. Linux can refuse in the same step.
#[cfg(target_os = "linux")]
async fn move_into_new(source: &Path, target: &Path) -> io::Result<()> {
    use rustix::fs::{renameat_with, RenameFlags, CWD};
    use rustix::io::Errno;

    let (from, to) = (source.to_path_buf(), target.to_path_buf());
    let result = tokio::task::spawn_blocking(move || {
        renameat_with(CWD, &from, CWD, &to, RenameFlags::NOREPLACE)
    })
    .await
    .map_err(io::Error::other)?;

    match result {
        Ok(()) => Ok(()),
        Err(Errno::XDEV) => move_across(source.to_path_buf(), target.to_path_buf()).await,
        // Some filesystems (network ones, mostly) cannot do it in one step.
        Err(Errno::INVAL | Errno::NOSYS | Errno::NOTSUP) => rename_or_move(source, target).await,
        Err(error) => Err(error.into()),
    }
}

#[cfg(not(target_os = "linux"))]
async fn move_into_new(source: &Path, target: &Path) -> io::Result<()> {
    rename_or_move(source, target).await
}

/// A staging file that is removed when it is let go, unless it is kept.
///
/// In `Drop` rather than at the end of the work: when a client
/// disconnects, the request is dropped at whatever `await` it had reached
/// and nothing after it runs. Every upload cut short that way used to
/// leave its bytes behind for good, and anyone holding an upload link
/// could fill the disk by hanging up.
struct Temporary {
    path: PathBuf,
    keep: bool,
}

impl Drop for Temporary {
    fn drop(&mut self) {
        if !self.keep {
            // Blocking, and brief: it unlinks one file. Often it is
            // already gone, having been finished or aborted.
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

/// Upload staging.
///
/// Bytes land in a temporary file inside the root and are renamed into
/// place only once the whole upload has arrived, so an interrupted
/// transfer never leaves a half-written file where a real one belongs.
pub struct StagedUpload {
    file: fs::File,
    temporary: Temporary,
    written: u64,
    limit: u64,
}

impl StagedUpload {
    /// Caps how much more this handle will accept, for a resumable
    /// upload whose total size was declared up front.
    pub fn with_limit(mut self, limit: u64) -> Self {
        self.limit = limit;
        self
    }

    pub async fn write_chunk(&mut self, chunk: &[u8]) -> Result<(), StorageError> {
        self.written = self.written.saturating_add(chunk.len() as u64);
        if self.written > self.limit {
            return Err(StorageError::TooLarge);
        }

        self.file.write_all(chunk).await.map_err(map_io_error)
    }

    pub fn written(&self) -> u64 {
        self.written
    }

    /// Gets the bytes written so far onto the disk.
    ///
    /// A resumable upload's whole promise is that what arrived survives,
    /// so a chunk is not acknowledged until it is durable: without this
    /// the bytes sit in the file handle's buffer, invisible to the next
    /// request and lost if the process stops.
    pub async fn persist(&mut self) -> Result<(), StorageError> {
        self.file.flush().await.map_err(map_io_error)?;
        self.file.sync_all().await.map_err(map_io_error)
    }

    /// Hands what was written to the system, so others see it.
    pub async fn flush(&mut self) -> Result<(), StorageError> {
        self.file.flush().await.map_err(map_io_error)
    }

    /// Abandons the upload and removes the temporary file.
    pub async fn abort(self) {
        drop(self.file);
        let _ = fs::remove_file(&self.temporary.path).await;
    }
}

impl FilesystemStorage {
    /// Resolves a path for writing.
    ///
    /// Unlike [`Self::resolve`], the final component may not exist yet —
    /// that is the point of a write. Every component that *does* exist is
    /// still checked for symlinks, so a planted link cannot redirect a
    /// write outside the root.
    async fn resolve_for_write(&self, path: &LibraryPath) -> Result<PathBuf, StorageError> {
        if path.is_root() {
            return Err(StorageError::RootIsNotAnEntry);
        }

        let mut resolved = self.root.clone();
        for component in path.as_path().components() {
            resolved.push(component);

            match fs::symlink_metadata(&resolved).await {
                Ok(metadata) if metadata.is_symlink() => {
                    return Err(StorageError::SymlinkNotFollowed);
                }
                Ok(_) => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(map_io_error(error)),
            }
        }

        if !resolved.starts_with(&self.root) {
            return Err(StorageError::OutsideRoot);
        }

        Ok(resolved)
    }

    /// Begins an upload of at most `limit` bytes.
    pub async fn begin_upload(&self, limit: u64) -> Result<StagedUpload, StorageError> {
        let staging = self.root.join(UPLOAD_DIRECTORY);
        fs::create_dir_all(&staging).await.map_err(map_io_error)?;

        // A random name: two concurrent uploads of the same file must not
        // write to the same temporary path.
        let temporary = staging.join(format!("upload-{}", uuid_like()));
        let file = fs::File::create(&temporary).await.map_err(map_io_error)?;

        Ok(StagedUpload {
            file,
            temporary: Temporary {
                path: temporary,
                keep: false,
            },
            written: 0,
            limit,
        })
    }

    /// Opens a named staging file for a resumable upload, creating it if
    /// this is the first chunk.
    ///
    /// Unlike `begin_upload`, the file outlives the request: a resumable
    /// upload is many requests, and the point is that the bytes already
    /// received survive a dropped connection. The name is chosen by the
    /// caller, which holds it in the upload session.
    pub async fn resume_upload(&self, name: &str) -> Result<StagedUpload, StorageError> {
        // The name is ours, not a client's, but it still goes through a
        // check: a staging file must land in the staging directory and
        // nowhere else, whatever a future caller passes.
        if name.is_empty()
            || !name
                .chars()
                .all(|character| character.is_ascii_alphanumeric() || character == '-')
        {
            return Err(StorageError::InvalidPath(crate::PathError::Traversal));
        }

        let staging = self.root.join(UPLOAD_DIRECTORY);
        fs::create_dir_all(&staging).await.map_err(map_io_error)?;

        let temporary = staging.join(name);
        let file = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&temporary)
            .await
            .map_err(map_io_error)?;
        let written = file.metadata().await.map_err(map_io_error)?.len();

        Ok(StagedUpload {
            file,
            // Outlives the request on purpose.
            temporary: Temporary {
                path: temporary,
                keep: true,
            },
            written,
            limit: u64::MAX,
        })
    }

    /// Sets when a file was last changed, for a copy that should keep the
    /// date the original had.
    pub async fn set_modified(
        &self,
        path: &LibraryPath,
        modified: std::time::SystemTime,
    ) -> Result<(), StorageError> {
        let (file, _) = self.open_file(path).await?;
        let file = file.into_std().await;
        tokio::task::spawn_blocking(move || file.set_modified(modified))
            .await
            .map_err(|error| map_io_error(io::Error::other(error)))?
            .map_err(map_io_error)
    }

    /// How many bytes a named staging file already holds, or zero when
    /// nothing has arrived yet.
    pub async fn staged_bytes(&self, name: &str) -> u64 {
        let path = self.root.join(UPLOAD_DIRECTORY).join(name);

        match fs::symlink_metadata(&path).await {
            Ok(metadata) if metadata.is_file() => metadata.len(),
            _ => 0,
        }
    }

    /// Removes a named staging file. Abandoning an upload must not leave
    /// its bytes on the disk.
    pub async fn discard_staged(&self, name: &str) {
        let path = self.root.join(UPLOAD_DIRECTORY).join(name);
        let _ = fs::remove_file(&path).await;
    }

    /// Removes single-request uploads that nobody is writing any more.
    ///
    /// They are removed as the request ends, but not when the server is
    /// stopped in the middle of one. Resumable uploads have names of their
    /// own and are swept with their sessions.
    pub async fn sweep_staging(&self, older_than: std::time::Duration) -> u64 {
        let Ok(mut entries) = fs::read_dir(self.root.join(UPLOAD_DIRECTORY)).await else {
            return 0;
        };
        let mut removed = 0;
        while let Ok(Some(entry)) = entries.next_entry().await {
            if !entry.file_name().to_string_lossy().starts_with("upload-") {
                continue;
            }
            // Every write moves this on, so a slow upload is not old.
            let idle = match entry.metadata().await {
                Ok(metadata) if metadata.is_file() => {
                    metadata.modified().ok().and_then(|at| at.elapsed().ok())
                }
                _ => None,
            };
            if idle.is_some_and(|idle| idle > older_than)
                && fs::remove_file(entry.path()).await.is_ok()
            {
                removed += 1;
            }
        }
        removed
    }

    /// Completes an upload by moving the staged file into place.
    ///
    /// The destination must not already exist; callers pick a free name
    /// with [`MutableStorage::available_path`] first.
    pub async fn finish_upload(
        &self,
        mut staged: StagedUpload,
        destination: &LibraryPath,
    ) -> Result<(), StorageError> {
        staged.file.flush().await.map_err(map_io_error)?;
        // Durability before visibility: the rename must not expose a file
        // whose contents are still only in the page cache.
        staged.file.sync_all().await.map_err(map_io_error)?;
        drop(staged.file);

        let target = self.resolve_for_write(destination).await?;
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).await.map_err(map_io_error)?;
        }

        // `hard_link` fails if the destination exists, and does so
        // atomically. `rename` would silently replace a file that
        // appeared between a check and the move, which is how two
        // simultaneous uploads of the same name lose one of them.
        let result = link_into_new(&staged.temporary.path, &target).await;
        let _ = fs::remove_file(&staged.temporary.path).await;

        match result {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                Err(StorageError::AlreadyExists)
            }
            Err(error) => Err(map_io_error(error)),
        }
    }

    /// Completes an upload under `desired`, or the next free name beside
    /// it, and returns the name it landed under.
    ///
    /// The free name is chosen at the moment of linking, and chosen again
    /// if something takes it first. Picking it before streaming, as the
    /// callers used to, meant two uploads of one name at once both chose
    /// "IMG_0001.JPG", and the slower was refused after sending the whole
    /// file — and its bytes deleted.
    ///
    /// On any other failure the staged bytes are removed only when
    /// `keep_on_failure` is false. A resumable upload keeps them, so
    /// finishing can be tried again without sending everything twice.
    pub async fn finish_upload_as_new(
        &self,
        mut staged: StagedUpload,
        desired: &LibraryPath,
        keep_on_failure: bool,
    ) -> Result<LibraryPath, StorageError> {
        /// Collisions survived before giving up: each one means another
        /// upload of the same name finished in the instant between
        /// choosing a name and linking it.
        const ATTEMPTS: usize = 32;

        let prepared = async {
            staged.file.flush().await.map_err(map_io_error)?;
            // Durability before visibility, as in `finish_upload`.
            staged.file.sync_all().await.map_err(map_io_error)
        }
        .await;
        let temporary = staged.temporary.path.clone();
        drop(staged.file);

        let outcome = match prepared {
            Ok(()) => self.link_to_free_name(&temporary, desired, ATTEMPTS).await,
            Err(error) => Err(error),
        };

        if outcome.is_ok() || !keep_on_failure {
            let _ = fs::remove_file(&temporary).await;
        }
        outcome
    }

    async fn link_to_free_name(
        &self,
        temporary: &Path,
        desired: &LibraryPath,
        attempts: usize,
    ) -> Result<LibraryPath, StorageError> {
        for _ in 0..attempts {
            let destination = self.available_path(desired).await?;
            let target = self.resolve_for_write(&destination).await?;
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent).await.map_err(map_io_error)?;
            }
            match link_into_new(temporary, &target).await {
                Ok(()) => return Ok(destination),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(map_io_error(error)),
            }
        }
        Err(StorageError::AlreadyExists)
    }

    /// The filesystem path of an existing entry, for the rare caller
    /// that must hand a real path to something else — an external tool
    /// reading a video, for instance.
    ///
    /// Goes through the same containment and symlink checks as every
    /// other read, so a path handed out here is one this backend would
    /// have opened itself.
    pub async fn resolve_existing(&self, path: &LibraryPath) -> Result<PathBuf, StorageError> {
        let resolved = self.resolve(path).await?;

        fs::symlink_metadata(&resolved)
            .await
            .map_err(map_io_error)?;

        Ok(resolved)
    }

    /// Opens a file for reading, refusing to follow symlinks.
    pub async fn open_file(&self, path: &LibraryPath) -> Result<(fs::File, u64), StorageError> {
        let resolved = self.resolve(path).await?;

        let metadata = fs::symlink_metadata(&resolved)
            .await
            .map_err(map_io_error)?;
        if metadata.is_dir() {
            return Err(StorageError::NotADirectory);
        }

        let file = fs::File::open(&resolved).await.map_err(map_io_error)?;

        Ok((file, metadata.len()))
    }
}

impl MutableStorage for FilesystemStorage {
    async fn create_folder(&self, path: &LibraryPath) -> Result<(), StorageError> {
        let target = self.resolve_for_write(path).await?;

        if fs::symlink_metadata(&target).await.is_ok() {
            return Err(StorageError::AlreadyExists);
        }

        fs::create_dir_all(&target).await.map_err(map_io_error)
    }

    async fn move_entry(&self, from: &LibraryPath, to: &LibraryPath) -> Result<(), StorageError> {
        // Moving a folder into its own subtree would detach it from the
        // library; the filesystem reports this inconsistently, so it is
        // rejected here.
        if to.as_path().starts_with(from.as_path()) {
            return Err(StorageError::WouldMoveIntoItself);
        }

        let source = self.resolve(from).await?;
        let target = self.resolve_for_write(to).await?;

        if fs::symlink_metadata(&target).await.is_ok() {
            return Err(StorageError::AlreadyExists);
        }
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).await.map_err(map_io_error)?;
        }

        // Checked above for the clear answer; refused here for certain,
        // since something may have taken the name in between.
        move_into_new(&source, &target)
            .await
            .map_err(|error| match error.kind() {
                io::ErrorKind::AlreadyExists => StorageError::AlreadyExists,
                _ => map_io_error(error),
            })
    }

    async fn move_to_trash(&self, path: &LibraryPath) -> Result<LibraryPath, StorageError> {
        let source = self.resolve(path).await?;
        let name = path
            .as_path()
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or(StorageError::RootIsNotAnEntry)?;

        let trash_root = self.root.join(TRASH_DIRECTORY);
        fs::create_dir_all(&trash_root)
            .await
            .map_err(map_io_error)?;

        // Prefixed with a unique token so two files with the same name,
        // trashed from different folders, cannot collide.
        let trash_path = LibraryPath::parse(&format!("{TRASH_DIRECTORY}/{}-{name}", uuid_like()))?;
        let target = self.resolve_for_write(&trash_path).await?;

        rename_or_move(&source, &target)
            .await
            .map_err(map_io_error)?;

        Ok(trash_path)
    }

    async fn available_path(&self, desired: &LibraryPath) -> Result<LibraryPath, StorageError> {
        let target = self.resolve_for_write(desired).await?;
        if fs::symlink_metadata(&target).await.is_err() {
            return Ok(desired.clone());
        }

        let path = desired.as_path();
        let stem = path
            .file_stem()
            .and_then(|value| value.to_str())
            .unwrap_or("file");
        let extension = path.extension().and_then(|value| value.to_str());
        let parent = path.parent().and_then(|value| value.to_str()).unwrap_or("");

        // Bounded: a folder with thousands of same-named files should
        // report a conflict rather than spin.
        for suffix in 2..=1000 {
            let candidate_name = match extension {
                Some(extension) => format!("{stem} ({suffix}).{extension}"),
                None => format!("{stem} ({suffix})"),
            };
            let candidate = if parent.is_empty() {
                LibraryPath::parse(&candidate_name)?
            } else {
                LibraryPath::parse(&format!("{parent}/{candidate_name}"))?
            };

            let resolved = self.resolve_for_write(&candidate).await?;
            if fs::symlink_metadata(&resolved).await.is_err() {
                return Ok(candidate);
            }
        }

        Err(StorageError::AlreadyExists)
    }
}

/// A short random token for temporary and trashed file names.
///
/// Uniqueness is what matters here, not unpredictability, so this avoids
/// pulling a UUID dependency into the storage crate.
fn uuid_like() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_nanos())
        .unwrap_or_default();
    let sequence = COUNTER.fetch_add(1, Ordering::Relaxed);

    format!("{nanos:x}-{sequence:x}")
}

impl FilesystemStorage {
    /// Reads a whole file, refusing anything above `max_bytes`.
    ///
    /// For deriving thumbnails, where the file has to be in memory. The
    /// size is checked before reading, so an enormous file costs a
    /// `stat` rather than an allocation.
    pub async fn read_bounded(
        &self,
        path: &LibraryPath,
        max_bytes: u64,
    ) -> Result<Vec<u8>, StorageError> {
        let resolved = self.resolve(path).await?;

        let metadata = fs::symlink_metadata(&resolved)
            .await
            .map_err(map_io_error)?;
        if metadata.is_dir() {
            return Err(StorageError::NotADirectory);
        }
        if metadata.len() > max_bytes {
            return Err(StorageError::TooLarge);
        }

        fs::read(&resolved).await.map_err(map_io_error)
    }

    /// Copies a file, leaving the original where it is.
    ///
    /// Only files: copying a folder means copying a tree, which is a
    /// long-running job with its own progress and cancellation, and
    /// pretending it is one request would be a lie about how long it
    /// takes.
    pub async fn copy_file(
        &self,
        from: &LibraryPath,
        to: &LibraryPath,
    ) -> Result<u64, StorageError> {
        let source = self.resolve(from).await?;

        let metadata = fs::symlink_metadata(&source).await.map_err(map_io_error)?;
        if !metadata.is_file() {
            return Err(StorageError::NotADirectory);
        }

        // Through the staging directory and then linked into place, so a
        // half-written copy is never visible at the destination and the
        // final step refuses an existing file atomically.
        let mut staged = self.begin_upload(u64::MAX).await?;

        let mut reader = fs::File::open(&source).await.map_err(map_io_error)?;
        let mut buffer = vec![0u8; 256 * 1024];

        loop {
            use tokio::io::AsyncReadExt;

            let read = reader.read(&mut buffer).await.map_err(map_io_error)?;
            if read == 0 {
                break;
            }
            staged.write_chunk(&buffer[..read]).await?;
        }

        let written = staged.written();
        self.finish_upload(staged, to).await?;

        Ok(written)
    }

    /// Moves a file's current contents into the version store, returning
    /// the name it was kept under.
    ///
    /// A move, not a copy: the bytes are the same bytes, so replacing a
    /// file costs no extra space and cannot half-succeed on a full disk.
    pub async fn keep_version(&self, path: &LibraryPath) -> Result<String, StorageError> {
        let source = self.resolve(path).await?;

        let store = self.root.join(VERSIONS_DIRECTORY);
        fs::create_dir_all(&store).await.map_err(map_io_error)?;

        let name = format!("version-{}", uuid_like());
        rename_or_move(&source, &store.join(&name))
            .await
            .map_err(map_io_error)?;

        Ok(name)
    }

    /// Opens a kept version for reading.
    pub async fn open_version(&self, name: &str) -> Result<(fs::File, u64), StorageError> {
        let path = self.version_path(name)?;

        let metadata = fs::symlink_metadata(&path).await.map_err(map_io_error)?;
        if !metadata.is_file() {
            return Err(StorageError::NotFound);
        }

        let file = fs::File::open(&path).await.map_err(map_io_error)?;

        Ok((file, metadata.len()))
    }

    /// Puts a kept version back at a path, which must be free.
    pub async fn restore_version(
        &self,
        name: &str,
        destination: &LibraryPath,
    ) -> Result<(), StorageError> {
        let source = self.version_path(name)?;
        let target = self.resolve_for_write(destination).await?;

        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).await.map_err(map_io_error)?;
        }

        // As with finishing an upload: `hard_link` refuses an existing
        // destination atomically, where `rename` would replace it.
        let result = link_into_new(&source, &target).await;

        match result {
            Ok(()) => {
                let _ = fs::remove_file(&source).await;
                Ok(())
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                Err(StorageError::AlreadyExists)
            }
            Err(error) => Err(map_io_error(error)),
        }
    }

    /// Removes something from the trash permanently. Refuses any path that
    /// is not one thing directly in the trash. Already gone is fine.
    pub async fn delete_trashed(&self, path: &LibraryPath) -> Result<(), StorageError> {
        let parts: Vec<_> = path.as_path().components().collect();
        if parts.len() != 2 || parts[0].as_os_str() != TRASH_DIRECTORY {
            return Err(StorageError::OutsideRoot);
        }
        let target = match self.resolve(path).await {
            Ok(target) => target,
            Err(StorageError::NotFound) => return Ok(()),
            Err(error) => return Err(error),
        };
        let metadata = fs::symlink_metadata(&target).await.map_err(map_io_error)?;
        // Neither follows links: a link inside is removed, not what it
        // points to.
        if metadata.is_dir() {
            fs::remove_dir_all(&target).await
        } else {
            fs::remove_file(&target).await
        }
        .map_err(map_io_error)
    }

    /// Removes a kept version permanently.
    pub async fn discard_version(&self, name: &str) {
        if let Ok(path) = self.version_path(name) {
            let _ = fs::remove_file(&path).await;
        }
    }

    /// The path of a kept version.
    ///
    /// The name is the server's own, but it is checked anyway: a stored
    /// name must resolve inside the version store and nowhere else.
    fn version_path(&self, name: &str) -> Result<PathBuf, StorageError> {
        if name.is_empty()
            || !name
                .chars()
                .all(|character| character.is_ascii_alphanumeric() || character == '-')
        {
            return Err(StorageError::InvalidPath(crate::PathError::Traversal));
        }

        Ok(self.root.join(VERSIONS_DIRECTORY).join(name))
    }

    /// Reads at most the first `max_bytes` of a file.
    ///
    /// Unlike `read_bounded`, a file larger than the bound is not an
    /// error: the caller wants a header, and a 60 MB raw photo keeps its
    /// date in the first few kilobytes.
    pub async fn read_bounded_prefix(
        &self,
        path: &LibraryPath,
        max_bytes: u64,
    ) -> Result<Vec<u8>, StorageError> {
        use tokio::io::AsyncReadExt;

        let resolved = self.resolve(path).await?;

        let metadata = fs::symlink_metadata(&resolved)
            .await
            .map_err(map_io_error)?;
        if metadata.is_dir() {
            return Err(StorageError::NotADirectory);
        }

        let file = fs::File::open(&resolved).await.map_err(map_io_error)?;
        let mut prefix = Vec::new();
        file.take(max_bytes)
            .read_to_end(&mut prefix)
            .await
            .map_err(map_io_error)?;

        Ok(prefix)
    }

    /// Reads a cached derivative, or `None` when it has not been made
    /// yet. A cache miss is normal, never an error.
    pub async fn read_derivative(&self, key: &str) -> Option<Vec<u8>> {
        let path = self.derivative_path(key)?;

        fs::read(&path).await.ok()
    }

    /// Stores a derivative. Written to a temporary file and renamed, so
    /// a concurrent reader never sees a half-written thumbnail.
    pub async fn write_derivative(&self, key: &str, bytes: &[u8]) -> Result<(), StorageError> {
        let Some(path) = self.derivative_path(key) else {
            return Err(StorageError::InvalidPath(crate::PathError::Traversal));
        };

        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).await.map_err(map_io_error)?;
        }

        let temporary = path.with_extension(format!("tmp-{}", uuid_like()));
        fs::write(&temporary, bytes).await.map_err(map_io_error)?;

        match fs::rename(&temporary, &path).await {
            Ok(()) => Ok(()),
            Err(error) => {
                let _ = fs::remove_file(&temporary).await;
                Err(map_io_error(error))
            }
        }
    }

    /// Resolves a derivative cache key to a path inside the cache
    /// directory. Keys are generated by the server, but they are
    /// validated anyway: a key that could escape the cache is refused.
    fn derivative_path(&self, key: &str) -> Option<PathBuf> {
        let safe = key.chars().all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '-' | '_' | '.')
        });

        (safe && !key.is_empty() && !key.contains(".."))
            .then(|| self.root.join(DERIVATIVES_DIRECTORY).join(key))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The asymmetry between the two predicates is deliberate and easy to
    /// undo by accident, so it is written down as a test.
    ///
    /// `hard_link` has to fall back on a refusal, because a filesystem
    /// with no links reports one. `rename` must not: it works everywhere,
    /// so a refusal there is a real refusal, and copying instead would
    /// turn "you may not touch this" into a duplicate file.
    #[test]
    fn only_linking_falls_back_on_a_refusal() {
        let refused = io::Error::from(io::ErrorKind::PermissionDenied);
        assert!(cannot_link(&refused));
        assert!(!is_cross_device(&refused));

        let elsewhere = io::Error::from(io::ErrorKind::CrossesDevices);
        assert!(cannot_link(&elsewhere));
        assert!(is_cross_device(&elsewhere));

        let unsupported = io::Error::from(io::ErrorKind::Unsupported);
        assert!(cannot_link(&unsupported));
        assert!(!is_cross_device(&unsupported));

        // Everything else is a real failure that a copy would not fix.
        let missing = io::Error::from(io::ErrorKind::NotFound);
        assert!(!cannot_link(&missing));
        assert!(!is_cross_device(&missing));
    }

    /// The guarantee `copy_into_new` exists to preserve. Losing it would
    /// mean an upload silently replacing a file of the same name on a
    /// filesystem that happens not to support links.
    #[tokio::test]
    async fn copying_refuses_a_destination_that_already_exists() {
        let temp = tempfile::TempDir::new().expect("temp dir");
        let source = temp.path().join("new.txt");
        let target = temp.path().join("taken.txt");

        std::fs::write(&source, b"the new bytes").expect("write source");
        std::fs::write(&target, b"the bytes already there").expect("write target");

        let error = copy_into_new(&source, &target).await;

        assert_eq!(
            error
                .expect_err("an occupied destination must be refused")
                .kind(),
            io::ErrorKind::AlreadyExists
        );
        assert_eq!(
            std::fs::read_to_string(&target).expect("read"),
            "the bytes already there",
            "the existing file was overwritten"
        );
    }
}
