//! Catalog writes.
//!
//! These functions keep the catalog in step with filesystem operations
//! that have already happened. The filesystem moves first; if a catalog
//! write then fails, the next scan reconciles the difference — the
//! reverse order would leave the catalog claiming things that are not
//! true on disk.

use homecloud_domain::identity::{ItemId, LibraryId};
use homecloud_storage::LibraryPath;
use sqlx::PgPool;
use time::OffsetDateTime;

use crate::item::{guess_content_type, ItemKind};
use crate::repository::{self, CatalogError};

/// Records an entry that now exists on disk, returning its id.
///
/// Any ancestor folders that are not catalogued yet are recorded first,
/// so a deeply created path never leaves an item pointing at a parent
/// that does not exist.
pub async fn record_entry(
    pool: &PgPool,
    library: LibraryId,
    path: &LibraryPath,
    kind: ItemKind,
    size_bytes: i64,
    modified_at: Option<OffsetDateTime>,
) -> Result<ItemId, CatalogError> {
    let name = path
        .as_path()
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or_default()
        .to_owned();

    let parent = ensure_ancestors(pool, library, path).await?;
    let content_type = match kind {
        ItemKind::File => guess_content_type(&name),
        ItemKind::Folder => None,
    };

    repository::upsert(
        pool,
        library,
        parent,
        path,
        &name,
        kind,
        size_bytes,
        content_type.as_deref(),
        modified_at,
    )
    .await
}

/// Updates the catalog after an entry has been renamed or moved.
///
/// Descendants keep their ids and their position in the tree; only the
/// stored path text changes, because a path is data, not identity.
pub async fn record_move(
    pool: &PgPool,
    library: LibraryId,
    item: ItemId,
    from: &LibraryPath,
    to: &LibraryPath,
) -> Result<(), CatalogError> {
    // The folder may be on disk and not yet in the catalog, when something
    // else made it since the last scan. Moved into it without recording
    // it, the item was in no folder anyone could open.
    let parent = ensure_ancestors(pool, library, to).await?;
    let from = from.to_string();
    let to = to.to_string();
    let name = to.rsplit('/').next().unwrap_or(&to).to_owned();

    let mut tx = pool.begin().await?;
    give_way(&mut tx, library, item, &from, &to, false).await?;

    sqlx::query(
        "UPDATE items
         SET relative_path = $3, name = $4, parent_id = $5,
             -- Recorded now: a scan that listed the folder before this
             -- arrived in it must not take it for missing.
             indexed_at = now()
         WHERE library_id = $1 AND id = $2",
    )
    .bind(library.as_uuid())
    .bind(item.as_uuid())
    .bind(&to)
    .bind(&name)
    .bind(parent.map(|id| id.as_uuid()))
    .execute(&mut *tx)
    .await?;

    // What is in it, found by the folder it is in and not by its path: a
    // folder of the same name may be in the trash, and what is in that one
    // stays there. `left(...) = prefix` rather than `LIKE prefix || '%'`
    // so a path containing `%` or `_` cannot match more than it should.
    let prefix = format!("{from}/");
    sqlx::query(
        "WITH RECURSIVE inside AS (
             SELECT id FROM items WHERE parent_id = $2
             UNION
             SELECT i.id FROM items i JOIN inside ON i.parent_id = inside.id
         )
         UPDATE items
         SET relative_path = $4 || substring(relative_path from (length($3) + 1)),
             indexed_at = now()
         WHERE library_id = $1
           AND id IN (SELECT id FROM inside)
           AND left(relative_path, length($3)) = $3",
    )
    .bind(library.as_uuid())
    .bind(item.as_uuid())
    .bind(&prefix)
    .bind(format!("{to}/"))
    .execute(&mut *tx)
    .await?;

    tx.commit().await?;

    Ok(())
}

/// Marks an item, and everything inside it, as trashed.
pub async fn record_trash(
    pool: &PgPool,
    library: LibraryId,
    item: ItemId,
    trash_path: &LibraryPath,
) -> Result<(), CatalogError> {
    let mut tx = pool.begin().await?;

    sqlx::query(
        "UPDATE items SET trashed_at = now(), trash_path = $3
         WHERE library_id = $1 AND id = $2",
    )
    .bind(library.as_uuid())
    .bind(item.as_uuid())
    .bind(trash_path.to_string())
    .execute(&mut *tx)
    .await?;

    sqlx::query(
        "WITH RECURSIVE inside AS (
             SELECT id FROM items WHERE parent_id = $2 AND trashed_at IS NULL
             UNION
             SELECT i.id FROM items i JOIN inside ON i.parent_id = inside.id
              WHERE i.trashed_at IS NULL
         )
         UPDATE items SET trashed_at = now()
         WHERE library_id = $1 AND id IN (SELECT id FROM inside)",
    )
    .bind(library.as_uuid())
    .bind(item.as_uuid())
    .execute(&mut *tx)
    .await?;

    tx.commit().await?;

    Ok(())
}

/// Brings an item back from the trash at `destination`, with the
/// descendants that went into the trash with it.
///
/// One transaction, paths first: `destination` differs from `original`
/// when the old name was taken in the meantime, and clearing the trash
/// mark at the old path before moving the row collided with the newer
/// file there, so the restore failed after the bytes had already moved
/// and the item could never be restored.
///
/// Descendants that were trashed on their own before the folder have
/// their own `trash_path`, and stay in the trash: their bytes are not in
/// the folder being restored.
pub async fn record_restore(
    pool: &PgPool,
    library: LibraryId,
    item: ItemId,
    original: &LibraryPath,
    destination: &LibraryPath,
) -> Result<(), CatalogError> {
    let parent = ensure_ancestors(pool, library, destination).await?;
    let to = destination.to_string();
    let name = to.rsplit('/').next().unwrap_or(&to).to_owned();

    let mut tx = pool.begin().await?;
    let from = original.to_string();
    give_way(&mut tx, library, item, &from, &to, true).await?;

    sqlx::query(
        "UPDATE items
         SET trashed_at = NULL, trash_path = NULL, missing_since = NULL,
             relative_path = $3, name = $4, parent_id = $5, indexed_at = now()
         WHERE library_id = $1 AND id = $2",
    )
    .bind(library.as_uuid())
    .bind(item.as_uuid())
    .bind(&to)
    .bind(&name)
    .bind(parent.map(|id| id.as_uuid()))
    .execute(&mut *tx)
    .await?;

    sqlx::query(
        "WITH RECURSIVE inside AS (
             SELECT id FROM items
              WHERE parent_id = $2 AND trashed_at IS NOT NULL AND trash_path IS NULL
             UNION
             SELECT i.id FROM items i JOIN inside ON i.parent_id = inside.id
              WHERE i.trashed_at IS NOT NULL AND i.trash_path IS NULL
         )
         UPDATE items
         SET trashed_at = NULL, indexed_at = now(),
             relative_path = $4 || substring(relative_path from (length($3) + 1))
         WHERE library_id = $1
           AND id IN (SELECT id FROM inside)
           AND left(relative_path, length($3)) = $3",
    )
    .bind(library.as_uuid())
    .bind(item.as_uuid())
    .bind(format!("{original}/"))
    .bind(format!("{to}/"))
    .execute(&mut *tx)
    .await?;

    tx.commit().await?;

    Ok(())
}

/// Where an item's bytes are while it is in the trash.
pub async fn trash_location(
    pool: &PgPool,
    library: LibraryId,
    item: ItemId,
) -> Result<Option<LibraryPath>, CatalogError> {
    let stored: Option<Option<String>> =
        sqlx::query_scalar("SELECT trash_path FROM items WHERE library_id = $1 AND id = $2")
            .bind(library.as_uuid())
            .bind(item.as_uuid())
            .fetch_optional(pool)
            .await?;

    match stored.flatten() {
        Some(path) => Ok(Some(LibraryPath::parse(&path)?)),
        None => Ok(None),
    }
}

/// A trashed item and everything that went into the trash inside it.
#[derive(Debug)]
pub struct Trashed {
    pub items: Vec<uuid::Uuid>,
    /// Names of earlier versions kept of any of them.
    pub versions: Vec<String>,
    /// For each file, who added it and who wrote what it holds now;
    /// `None` when that is not known.
    people: Vec<[Option<uuid::Uuid>; 2]>,
}

impl Trashed {
    /// Whether nobody else has had a part in any of it.
    pub fn all_added_by(&self, user: homecloud_domain::identity::UserId) -> bool {
        self.people
            .iter()
            .flatten()
            .all(|by| *by == Some(user.as_uuid()))
    }
}

/// An item, who added it, who last wrote it, its kind, and its versions.
type TrashedRow = (
    uuid::Uuid,
    Option<uuid::Uuid>,
    Option<uuid::Uuid>,
    String,
    Vec<String>,
);

/// What a trashed item holds, leaving out anything inside it that was
/// trashed on its own beforehand: that has its own place in the trash.
pub async fn trashed_with(pool: &PgPool, item: ItemId) -> Result<Trashed, CatalogError> {
    let rows: Vec<TrashedRow> = sqlx::query_as(
        "WITH RECURSIVE inside AS (
             SELECT id, first_added_by, added_by, kind FROM items WHERE id = $1 AND trashed_at IS NOT NULL
             UNION ALL
             SELECT i.id, i.first_added_by, i.added_by, i.kind FROM items i JOIN inside ON i.parent_id = inside.id
             WHERE i.trashed_at IS NOT NULL AND i.trash_path IS NULL
         )
         SELECT inside.id, inside.first_added_by, inside.added_by, inside.kind,
                ARRAY(SELECT storage_name FROM content_versions v WHERE v.item_id = inside.id)
         FROM inside",
    )
    .bind(item.as_uuid())
    .fetch_all(pool)
    .await?;

    let mut trashed = Trashed {
        items: Vec::with_capacity(rows.len()),
        versions: Vec::new(),
        people: Vec::new(),
    };
    for (id, first, last, kind, versions) in rows {
        // An empty folder is nobody's: anyone who can change the library
        // may delete it.
        if kind == ItemKind::File.as_str() {
            trashed.people.push([first, last]);
        }
        trashed.items.push(id);
        trashed.versions.extend(versions);
    }
    Ok(trashed)
}

/// Drops the records of items whose files are gone.
pub async fn forget(pool: &PgPool, trashed: &Trashed) -> Result<(), CatalogError> {
    let mut tx = pool.begin().await?;
    // Deleting a folder's row takes its children's with it. Those not in
    // the list still have files somewhere, so they are let go first.
    sqlx::query(
        "UPDATE items SET parent_id = NULL WHERE parent_id = ANY($1) AND NOT (id = ANY($1))",
    )
    .bind(&trashed.items)
    .execute(&mut *tx)
    .await?;
    sqlx::query("DELETE FROM items WHERE id = ANY($1)")
        .bind(&trashed.items)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}

/// Clears the names an item, and what is in it, is about to take of
/// records of files that are gone.
///
/// A file removed outside HomeCloud is remembered as missing and keeps its
/// path, which nothing else could then be recorded under: the move had
/// happened on disk and was reported as a database failure. What takes
/// the name takes over the history, whose bytes are still kept.
async fn give_way(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    library: LibraryId,
    item: ItemId,
    from: &str,
    to: &str,
    restoring: bool,
) -> Result<(), CatalogError> {
    let pairs: Vec<(uuid::Uuid, uuid::Uuid)> = sqlx::query_as(
        "WITH RECURSIVE inside AS (
             SELECT id FROM items WHERE id = $2
             UNION
             SELECT i.id FROM items i JOIN inside ON i.parent_id = inside.id
              WHERE (i.trashed_at IS NOT NULL) = $5 AND i.trash_path IS NULL
         )
         SELECT gone.id, moving.id
           FROM inside
           JOIN items moving ON moving.id = inside.id
           JOIN items gone
             ON gone.library_id = moving.library_id
            AND gone.trashed_at IS NULL
            AND gone.missing_since IS NOT NULL
            AND gone.relative_path = $4 || substring(moving.relative_path from (length($3) + 1))
          WHERE moving.library_id = $1
            AND (moving.id = $2 OR left(moving.relative_path, length($3) + 1) = $3 || '/')
            AND gone.id <> moving.id",
    )
    .bind(library.as_uuid())
    .bind(item.as_uuid())
    .bind(from)
    .bind(to)
    .bind(restoring)
    .fetch_all(&mut **tx)
    .await?;
    if pairs.is_empty() {
        return Ok(());
    }

    let (gone, moving): (Vec<_>, Vec<_>) = pairs.into_iter().unzip();
    for sql in [
        // With a history that is not only its own, it is not only the
        // property of whoever added it either.
        "UPDATE items SET first_added_by = NULL
           FROM unnest($1::uuid[], $2::uuid[]) AS pair(gone, moving)
          WHERE items.id = pair.moving
            AND EXISTS (SELECT 1 FROM content_versions v WHERE v.item_id = pair.gone)
            AND first_added_by IS DISTINCT FROM
                (SELECT g.first_added_by FROM items g WHERE g.id = pair.gone)",
        "UPDATE content_versions SET item_id = pair.moving
           FROM unnest($1::uuid[], $2::uuid[]) AS pair(gone, moving)
          WHERE item_id = pair.gone",
        "UPDATE items SET parent_id = pair.moving
           FROM unnest($1::uuid[], $2::uuid[]) AS pair(gone, moving)
          WHERE parent_id = pair.gone",
    ] {
        sqlx::query(sql)
            .bind(&gone)
            .bind(&moving)
            .execute(&mut **tx)
            .await?;
    }
    sqlx::query("DELETE FROM items WHERE id = ANY($1)")
        .bind(&gone)
        .execute(&mut **tx)
        .await?;
    Ok(())
}

/// Records every ancestor folder of `path` that is missing from the
/// catalog, returning the id of its immediate parent (or `None` when the
/// item sits directly in the library root).
async fn ensure_ancestors(
    pool: &PgPool,
    library: LibraryId,
    path: &LibraryPath,
) -> Result<Option<ItemId>, CatalogError> {
    let full = path.to_string();
    let Some((parent_path, _)) = full.rsplit_once('/') else {
        return Ok(None);
    };

    let mut parent = None;
    let mut so_far = String::new();

    for segment in parent_path.split('/') {
        if !so_far.is_empty() {
            so_far.push('/');
        }
        so_far.push_str(segment);

        let ancestor = LibraryPath::parse(&so_far)?;
        parent = Some(
            repository::upsert(
                pool,
                library,
                parent,
                &ancestor,
                segment,
                ItemKind::Folder,
                0,
                None,
                None,
            )
            .await?,
        );
    }

    Ok(parent)
}
