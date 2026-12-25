//! Reconciliation.
//!
//! The filesystem is the source of truth. A scan walks the library root
//! and makes the catalog agree with what is actually on disk. It never
//! creates, moves, or deletes a file, and an entry that has vanished is
//! marked missing rather than removed: a disconnected drive must not
//! destroy metadata.

use std::collections::HashMap;
use std::time::Instant;

use homecloud_domain::identity::{ItemId, LibraryId};
use homecloud_storage::{Entry, EntryKind, FilesystemStorage, LibraryPath, ReadOnlyStorage};
use serde::Serialize;
use sqlx::PgPool;
use time::OffsetDateTime;

use crate::item::{guess_content_type, ItemKind};
use crate::repository::{self, CatalogError};

/// Deepest directory nesting followed. Bounds the work a pathological
/// tree (or a directory loop that survives the symlink policy) can cause.
const MAX_DEPTH: usize = 32;

/// Rows written in one statement. A folder is usually far smaller; one
/// with a hundred thousand files goes in several.
const WRITE_BATCH: usize = 1_000;

/// Directory holding trashed files. Skipped while scanning so trashed
/// items are not re-indexed as live ones.
pub const TRASH_DIRECTORY: &str = ".homecloud-trash";

/// Temporary directory for in-flight uploads. Skipped for the same
/// reason: a half-written file is not library content.
pub const UPLOAD_DIRECTORY: &str = ".homecloud-incoming";

/// Generated derivatives. Skipped because they are rebuildable output,
/// not something a person put in their library.
pub const DERIVATIVES_DIRECTORY: &str = ".homecloud-derivatives";

/// Previous contents of replaced files. Managed by the app, never
/// library content, so a scan walks straight past it.
pub const VERSIONS_DIRECTORY: &str = ".homecloud-versions";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ScanSummary {
    /// Entries seen on disk.
    pub scanned: u64,
    /// Entries that are now recorded as missing.
    pub missing: u64,
    /// Folders whose listing could not be read; the scan continues.
    pub unreadable: u64,
    /// Entries that were new or had changed, and so were written.
    pub changed: u64,
    pub duration_ms: u64,
}

/// Walks the library root and reconciles the catalog with it.
///
/// One folder at a time: what is on disk against what the catalog has
/// for that folder, writing only the differences. So a rescan of an
/// unchanged library writes nothing, memory is bounded by the largest
/// folder rather than the library, and an entry is only ever marked
/// missing by a listing it is absent from. (It used to compare the whole
/// library with a list of everything seen, stop at 500,000, and mark the
/// rest missing.)
pub async fn reconcile(
    pool: &PgPool,
    library: LibraryId,
    storage: &FilesystemStorage,
) -> Result<ScanSummary, CatalogError> {
    let started = Instant::now();
    // The database's clock, because it is compared with `indexed_at`.
    // Anything recorded after this was put there by someone else while
    // the scan ran, and a listing taken before it cannot call it missing.
    let started_at: OffsetDateTime = sqlx::query_scalar("SELECT now()").fetch_one(pool).await?;

    let mut queue: Vec<(LibraryPath, Option<ItemId>, usize)> = vec![(LibraryPath::root(), None, 0)];
    let mut scanned = 0u64;
    let mut changed = 0u64;
    let mut missing = 0u64;
    let mut unreadable = 0u64;

    while let Some((folder, parent, depth)) = queue.pop() {
        // Reading the directory happens outside any transaction: a
        // database transaction must never wait on filesystem I/O.
        let entries = match storage.list(&folder).await {
            Ok(entries) => entries,
            Err(error) => {
                // Not knowing what is in a folder is not knowing that it
                // is empty: what the catalog has for it is left alone.
                tracing::warn!(error = %error, "skipping a folder that could not be listed");
                unreadable += 1;
                continue;
            }
        };

        let mut known = repository::known_in_folder(pool, library, parent).await?;
        let mut folders: Vec<(LibraryPath, Option<ItemId>)> = Vec::new();
        let mut writes: Vec<Found> = Vec::new();
        // Whatever was under a folder that is now gone, or is now a file.
        let mut vanished: Vec<ItemId> = Vec::new();

        for entry in entries {
            if is_reserved(&entry, depth) {
                continue;
            }
            scanned += 1;

            let found = Found::from(entry);
            let existing = known.remove(&found.path.to_string());
            let is_folder = found.kind == ItemKind::Folder;

            if let Some(existing) = &existing {
                if existing.kind == ItemKind::Folder && !is_folder {
                    vanished.push(existing.id);
                }
            }
            if is_folder && depth + 1 < MAX_DEPTH {
                folders.push((found.path.clone(), existing.as_ref().map(|item| item.id)));
            }
            if existing.is_none_or(|existing| !existing.matches(&found)) {
                writes.push(found);
            }
        }

        let mut written = HashMap::new();
        for batch in writes.chunks(WRITE_BATCH) {
            written.extend(repository::upsert_many(pool, library, parent, batch).await?);
        }
        changed += writes.len() as u64;

        // Left over: in the catalog for this folder and not on disk.
        let gone: Vec<ItemId> = known
            .into_values()
            .filter(|item| !item.missing)
            .map(|item| item.id)
            .collect();
        missing += repository::mark_missing(pool, library, &gone, &vanished, started_at).await?;

        for (path, id) in folders {
            if let Some(id) = id.or_else(|| written.get(&path.to_string()).copied()) {
                queue.push((path, Some(id), depth + 1));
            }
        }
    }

    let summary = ScanSummary {
        scanned,
        missing,
        unreadable,
        changed,
        duration_ms: started.elapsed().as_millis() as u64,
    };

    tracing::info!(
        scanned = summary.scanned,
        changed = summary.changed,
        missing = summary.missing,
        unreadable = summary.unreadable,
        duration_ms = summary.duration_ms,
        "library scan finished"
    );

    Ok(summary)
}

/// An entry on disk, as the catalog would record it.
#[derive(Debug, Clone)]
pub struct Found {
    pub path: LibraryPath,
    pub name: String,
    pub kind: ItemKind,
    pub size_bytes: i64,
    pub content_type: Option<String>,
    pub modified_at: Option<OffsetDateTime>,
}

impl From<Entry> for Found {
    fn from(entry: Entry) -> Self {
        let kind = match entry.kind {
            EntryKind::Directory => ItemKind::Folder,
            EntryKind::File => ItemKind::File,
        };
        Self {
            content_type: match kind {
                ItemKind::File => guess_content_type(&entry.name),
                ItemKind::Folder => None,
            },
            kind,
            path: entry.path,
            name: entry.name,
            size_bytes: entry.size_bytes as i64,
            modified_at: entry.modified.and_then(crate::timestamp),
        }
    }
}

/// HomeCloud's own directories live inside the root so everything a user
/// owns stays in one place, but they are not library content.
///
/// Without regard to case, matching the API's check: on a
/// case-insensitive volume ".HOMECLOUD-TRASH" is the trash.
fn is_reserved(entry: &Entry, depth: usize) -> bool {
    depth == 0
        && [
            TRASH_DIRECTORY,
            UPLOAD_DIRECTORY,
            DERIVATIVES_DIRECTORY,
            VERSIONS_DIRECTORY,
        ]
        .iter()
        .any(|reserved| reserved.eq_ignore_ascii_case(&entry.name))
}
