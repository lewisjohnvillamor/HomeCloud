//! Catalog queries.
//!
//! Every read is scoped by library id, and callers must have already
//! established that the user is a member of that library: the catalog
//! never widens access on its own.

use std::collections::HashMap;

use homecloud_domain::identity::{ItemId, LibraryId, UserId};
use homecloud_storage::LibraryPath;
use sqlx::postgres::PgRow;
use sqlx::{PgPool, Row};
use time::OffsetDateTime;

use crate::item::{Item, ItemKind};
use crate::scan::Found;

#[derive(Debug, thiserror::Error)]
pub enum CatalogError {
    #[error("the item does not exist")]
    NotFound,
    #[error("the path is not valid: {0}")]
    InvalidPath(#[from] homecloud_storage::PathError),
    #[error(transparent)]
    Database(#[from] sqlx::Error),
}

const ITEM_COLUMNS: &str = "id, library_id, parent_id, relative_path, name, kind, size_bytes, \
                            content_type, modified_at, taken_at, camera, latitude, longitude, \
                            picture_width, picture_height, trashed_at, \
                            missing_since";

fn item_from_row(row: &PgRow) -> Result<Item, CatalogError> {
    let path: String = row.try_get("relative_path")?;
    let kind: String = row.try_get("kind")?;

    Ok(Item {
        id: ItemId::from_uuid(row.try_get("id")?),
        library: LibraryId::from_uuid(row.try_get("library_id")?),
        parent: row
            .try_get::<Option<uuid::Uuid>, _>("parent_id")?
            .map(ItemId::from_uuid),
        path: LibraryPath::parse(&path)?,
        name: row.try_get("name")?,
        kind: ItemKind::parse(&kind).unwrap_or(ItemKind::File),
        size_bytes: row.try_get("size_bytes")?,
        content_type: row.try_get("content_type")?,
        modified_at: row.try_get("modified_at")?,
        taken_at: row.try_get("taken_at")?,
        camera: row.try_get("camera")?,
        latitude: row.try_get("latitude")?,
        longitude: row.try_get("longitude")?,
        // Zero is "looked, and could not tell".
        picture_size: row
            .try_get::<Option<i32>, _>("picture_width")?
            .zip(row.try_get::<Option<i32>, _>("picture_height")?)
            .filter(|(width, height)| *width > 0 && *height > 0),
        trashed_at: row.try_get("trashed_at")?,
        missing_since: row.try_get("missing_since")?,
    })
}

fn items_from_rows(rows: Vec<PgRow>) -> Result<Vec<Item>, CatalogError> {
    rows.iter().map(item_from_row).collect()
}

/// A library the user can see.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LibrarySummary {
    pub id: LibraryId,
    pub name: String,
    pub root_path: Option<String>,
    pub role: String,
}

/// Libraries the user is a member of. A user who is a member of nothing
/// sees nothing; there is no implicit access to any library.
pub async fn libraries_for_user(
    pool: &PgPool,
    user: UserId,
) -> Result<Vec<LibrarySummary>, CatalogError> {
    let rows = sqlx::query(
        "SELECT l.id, l.name, l.root_path, m.role
         FROM libraries l
         JOIN library_members m ON m.library_id = l.id
         WHERE m.user_id = $1
         ORDER BY l.name",
    )
    .bind(user.as_uuid())
    .fetch_all(pool)
    .await?;

    rows.iter()
        .map(|row| {
            Ok(LibrarySummary {
                id: LibraryId::from_uuid(row.try_get("id")?),
                name: row.try_get("name")?,
                root_path: row.try_get("root_path")?,
                role: row.try_get("role")?,
            })
        })
        .collect()
}

/// Whether the user may act inside this library. The single place that
/// answers that question for catalog and transfer routes alike.
pub async fn is_member(
    pool: &PgPool,
    user: UserId,
    library: LibraryId,
) -> Result<bool, CatalogError> {
    let member: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM library_members WHERE user_id = $1 AND library_id = $2)",
    )
    .bind(user.as_uuid())
    .bind(library.as_uuid())
    .fetch_one(pool)
    .await?;

    Ok(member)
}

/// Loads an item the user is allowed to see. Membership is part of the
/// query rather than a separate check, so a missing item and an item in
/// someone else's library are indistinguishable to the caller.
pub async fn item_for_user(
    pool: &PgPool,
    user: UserId,
    item: ItemId,
) -> Result<Item, CatalogError> {
    let row = sqlx::query(&format!(
        "SELECT {ITEM_COLUMNS}
         FROM items i
         WHERE i.id = $1
           AND EXISTS (
               SELECT 1 FROM library_members m
               WHERE m.library_id = i.library_id AND m.user_id = $2
           )"
    ))
    .bind(item.as_uuid())
    .bind(user.as_uuid())
    .fetch_optional(pool)
    .await?
    .ok_or(CatalogError::NotFound)?;

    item_from_row(&row)
}

/// Loads an item by id within a library, without a membership check.
///
/// For callers that have already established access another way — a
/// share capability, for instance — and must not widen it to the whole
/// library.
pub async fn item_in_library(
    pool: &PgPool,
    library: LibraryId,
    item: ItemId,
) -> Result<Item, CatalogError> {
    let row = sqlx::query(&format!(
        "SELECT {ITEM_COLUMNS} FROM items WHERE id = $1 AND library_id = $2"
    ))
    .bind(item.as_uuid())
    .bind(library.as_uuid())
    .fetch_optional(pool)
    .await?
    .ok_or(CatalogError::NotFound)?;

    item_from_row(&row)
}

/// Looks an item up by its current path.
pub async fn item_at_path(
    pool: &PgPool,
    library: LibraryId,
    path: &LibraryPath,
) -> Result<Item, CatalogError> {
    let row = sqlx::query(&format!(
        "SELECT {ITEM_COLUMNS} FROM items
         WHERE library_id = $1 AND relative_path = $2 AND trashed_at IS NULL"
    ))
    .bind(library.as_uuid())
    .bind(path.to_string())
    .fetch_optional(pool)
    .await?
    .ok_or(CatalogError::NotFound)?;

    item_from_row(&row)
}

/// Direct children of a folder, or of the library root when `parent` is
/// `None`. Folders first, then by name, which is the order the file list
/// renders in; sorting in SQL keeps it stable across pages.
pub async fn children(
    pool: &PgPool,
    library: LibraryId,
    parent: Option<ItemId>,
) -> Result<Vec<Item>, CatalogError> {
    let rows = sqlx::query(&format!(
        "SELECT {ITEM_COLUMNS} FROM items
         WHERE library_id = $1
           AND {}
           AND trashed_at IS NULL
           AND missing_since IS NULL
         ORDER BY (kind = 'folder') DESC, lower(name)",
        in_folder(parent)
    ))
    .bind(library.as_uuid())
    .bind(parent.map(|id| id.as_uuid()))
    .fetch_all(pool)
    .await?;

    items_from_rows(rows)
}

/// Photos and videos, newest first, for the Photos view.
///
/// Video belongs in a photo timeline: a holiday is not sorted into
/// stills and clips in anyone's memory of it.
pub async fn visual_media(
    pool: &PgPool,
    library: LibraryId,
    limit: i64,
    offset: i64,
) -> Result<Vec<Item>, CatalogError> {
    let rows = sqlx::query(&format!(
        "SELECT {ITEM_COLUMNS} FROM items
         WHERE library_id = $1
           AND (content_type LIKE 'image/%' OR content_type LIKE 'video/%')
           AND trashed_at IS NULL
           AND missing_since IS NULL
         ORDER BY COALESCE(taken_at, modified_at) DESC NULLS LAST, lower(name)
         LIMIT $2 OFFSET $3"
    ))
    .bind(library.as_uuid())
    .bind(limit)
    .bind(offset)
    .fetch_all(pool)
    .await?;

    items_from_rows(rows)
}

/// Images taken on this day in previous years.
///
/// Deliberately deterministic: the day and month come from the file's
/// own timestamp, so "on this day" means the same thing to everyone and
/// works with no model, no clustering, and no network.
pub async fn on_this_day(
    pool: &PgPool,
    library: LibraryId,
    today: OffsetDateTime,
    limit: i64,
) -> Result<Vec<Item>, CatalogError> {
    let rows = sqlx::query(&format!(
        "SELECT {ITEM_COLUMNS} FROM items
         WHERE library_id = $1
           AND content_type LIKE 'image/%'
           AND trashed_at IS NULL
           AND missing_since IS NULL
           AND COALESCE(taken_at, modified_at) IS NOT NULL
           AND extract(month FROM COALESCE(taken_at, modified_at)) = $2
           AND extract(day FROM COALESCE(taken_at, modified_at)) = $3
           AND date_trunc('day', COALESCE(taken_at, modified_at))
               < date_trunc('day', $4::timestamptz)
         ORDER BY COALESCE(taken_at, modified_at) DESC
         LIMIT $5"
    ))
    .bind(library.as_uuid())
    .bind(i32::from(u8::from(today.month())))
    .bind(i32::from(today.day()))
    .bind(today)
    .bind(limit)
    .fetch_all(pool)
    .await?;

    items_from_rows(rows)
}

/// Name search.
///
/// The query is a user-supplied string: it is passed as a bind parameter
/// and matched with `websearch_to_tsquery`, which never fails on weird
/// input, rather than being interpolated into SQL.
pub async fn search(
    pool: &PgPool,
    library: LibraryId,
    query: &str,
    limit: i64,
) -> Result<Vec<Item>, CatalogError> {
    let rows = sqlx::query(&format!(
        "SELECT {ITEM_COLUMNS} FROM items
         WHERE library_id = $1
           AND trashed_at IS NULL
           AND missing_since IS NULL
           AND (
             to_tsvector('simple', replace(name, '.', ' ')) @@ websearch_to_tsquery('simple', $2)
             OR strpos(lower(name), lower($2)) > 0
           )
         ORDER BY (kind = 'folder') DESC, lower(name)
         LIMIT $3"
    ))
    .bind(library.as_uuid())
    .bind(query)
    .bind(limit)
    .fetch_all(pool)
    .await?;

    items_from_rows(rows)
}

/// Loads items by id, in the order the ids were given.
///
/// For search, where ranking happens in the query that produced the ids
/// and must survive the fetch.
/// Photos that recorded where they were taken, newest first.
pub async fn located_media(
    pool: &PgPool,
    library: LibraryId,
    limit: i64,
    offset: i64,
) -> Result<Vec<Item>, CatalogError> {
    let rows = sqlx::query(&format!(
        "SELECT {ITEM_COLUMNS} FROM items
         WHERE library_id = $1
           AND latitude IS NOT NULL
           AND longitude IS NOT NULL
           AND trashed_at IS NULL
           AND missing_since IS NULL
         ORDER BY coalesce(taken_at, modified_at) DESC NULLS LAST
         LIMIT $2 OFFSET $3"
    ))
    .bind(library.as_uuid())
    .bind(limit)
    .bind(offset)
    .fetch_all(pool)
    .await?;

    items_from_rows(rows)
}

/// Every live file in a library with a given content hash.
///
/// Ordered oldest first, so the copy that arrived first — usually the
/// one someone means to keep — reads as the original.
pub async fn items_with_hash(
    pool: &PgPool,
    library: LibraryId,
    hash: &[u8],
) -> Result<Vec<Item>, CatalogError> {
    let rows = sqlx::query(&format!(
        "SELECT {ITEM_COLUMNS} FROM items
         WHERE library_id = $1
           AND content_hash = $2
           AND trashed_at IS NULL
           AND missing_since IS NULL
         ORDER BY indexed_at, relative_path"
    ))
    .bind(library.as_uuid())
    .bind(hash)
    .fetch_all(pool)
    .await?;

    items_from_rows(rows)
}

pub async fn items_by_ids(
    pool: &PgPool,
    library: LibraryId,
    ids: &[ItemId],
) -> Result<Vec<Item>, CatalogError> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }

    let uuids: Vec<uuid::Uuid> = ids.iter().map(|id| id.as_uuid()).collect();
    let rows = sqlx::query(&format!(
        "SELECT {ITEM_COLUMNS} FROM items WHERE library_id = $1 AND id = ANY($2)"
    ))
    .bind(library.as_uuid())
    .bind(&uuids)
    .fetch_all(pool)
    .await?;

    let mut by_id: std::collections::HashMap<ItemId, Item> = items_from_rows(rows)?
        .into_iter()
        .map(|item| (item.id, item))
        .collect();

    // In the order asked for, each item once. (Callers pass distinct ids:
    // an album's members, a page of search hits.)
    Ok(ids.iter().filter_map(|id| by_id.remove(id)).collect())
}

/// Items currently in the trash, most recently trashed first.
pub async fn trashed(pool: &PgPool, library: LibraryId) -> Result<Vec<Item>, CatalogError> {
    let rows = sqlx::query(&format!(
        "SELECT {ITEM_COLUMNS} FROM items
         WHERE library_id = $1 AND trashed_at IS NOT NULL
         ORDER BY trashed_at DESC"
    ))
    .bind(library.as_uuid())
    .fetch_all(pool)
    .await?;

    items_from_rows(rows)
}

/// Records a file or folder found on disk, keyed by its path.
///
/// Re-running a scan updates size and timestamps in place and clears any
/// previous "missing" mark, so an item that comes back keeps its id and
/// everything attached to it.
#[allow(clippy::too_many_arguments)]
pub async fn upsert(
    executor: impl sqlx::PgExecutor<'_>,
    library: LibraryId,
    parent: Option<ItemId>,
    path: &LibraryPath,
    name: &str,
    kind: ItemKind,
    size_bytes: i64,
    content_type: Option<&str>,
    modified_at: Option<OffsetDateTime>,
) -> Result<ItemId, CatalogError> {
    let id: uuid::Uuid = sqlx::query_scalar(
        "INSERT INTO items
             (library_id, parent_id, relative_path, name, kind, size_bytes, content_type, modified_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
         ON CONFLICT (library_id, relative_path) WHERE trashed_at IS NULL
         DO UPDATE SET
             parent_id = EXCLUDED.parent_id,
             name = EXCLUDED.name,
             kind = EXCLUDED.kind,
             size_bytes = EXCLUDED.size_bytes,
             content_type = EXCLUDED.content_type,
             modified_at = EXCLUDED.modified_at,
             indexed_at = now(),
             missing_since = NULL
         RETURNING id",
    )
    .bind(library.as_uuid())
    .bind(parent.map(|id| id.as_uuid()))
    .bind(path.to_string())
    .bind(name)
    .bind(kind.as_str())
    .bind(size_bytes)
    .bind(content_type)
    .bind(modified_at)
    .fetch_one(executor)
    .await?;

    Ok(ItemId::from_uuid(id))
}

/// What the catalog already has for one entry of a folder being scanned.
#[derive(Debug, Clone)]
pub struct Known {
    pub id: ItemId,
    pub kind: ItemKind,
    pub missing: bool,
    size_bytes: i64,
    content_type: Option<String>,
    modified_at: Option<OffsetDateTime>,
}

impl Known {
    /// Whether the catalog already says what is on disk.
    pub fn matches(&self, found: &Found) -> bool {
        !self.missing
            && self.kind == found.kind
            && self.size_bytes == found.size_bytes
            && self.content_type == found.content_type
            && micros(self.modified_at) == micros(found.modified_at)
    }
}

/// A timestamp as the database keeps it: disks record nanoseconds,
/// PostgreSQL microseconds, and compared as they are nothing would ever
/// look unchanged.
fn micros(value: Option<OffsetDateTime>) -> Option<i128> {
    value.map(|value| value.unix_timestamp_nanos().div_euclid(1_000))
}

/// Everything recorded directly inside one folder, missing entries
/// included, by path.
pub async fn known_in_folder(
    pool: &PgPool,
    library: LibraryId,
    parent: Option<ItemId>,
) -> Result<HashMap<String, Known>, CatalogError> {
    type Row = (
        uuid::Uuid,
        String,
        String,
        i64,
        Option<String>,
        Option<OffsetDateTime>,
        bool,
    );
    let rows: Vec<Row> = sqlx::query_as(&format!(
        "SELECT id, relative_path, kind, size_bytes, content_type, modified_at,
                missing_since IS NOT NULL
         FROM items
         WHERE library_id = $1 AND {} AND trashed_at IS NULL",
        in_folder(parent)
    ))
    .bind(library.as_uuid())
    .bind(parent.map(|id| id.as_uuid()))
    .fetch_all(pool)
    .await?;

    rows.into_iter()
        .map(
            |(id, path, kind, size_bytes, content_type, modified_at, missing)| {
                Ok((
                    path,
                    Known {
                        id: ItemId::from_uuid(id),
                        kind: ItemKind::parse(&kind).unwrap_or(ItemKind::File),
                        missing,
                        size_bytes,
                        content_type,
                        modified_at,
                    },
                ))
            },
        )
        .collect()
}

/// The condition for "directly inside `$2`", in a form an index can
/// answer. `parent_id IS NOT DISTINCT FROM $2` says the same for both
/// cases, and no index can be used for it: opening any folder read every
/// row in the library.
fn in_folder(parent: Option<ItemId>) -> &'static str {
    match parent {
        Some(_) => "parent_id = $2",
        // `$2` is NULL here, and still has to appear with a type.
        None => "parent_id IS NULL AND $2::uuid IS NULL",
    }
}

/// Records many entries of one folder at once, returning their ids by
/// path. The same rules as [`upsert`]: keyed by path, and an entry that
/// comes back keeps its id.
pub async fn upsert_many(
    pool: &PgPool,
    library: LibraryId,
    parent: Option<ItemId>,
    found: &[Found],
) -> Result<HashMap<String, ItemId>, CatalogError> {
    let rows: Vec<(String, uuid::Uuid)> = sqlx::query_as(
        "INSERT INTO items
             (library_id, parent_id, relative_path, name, kind, size_bytes, content_type, modified_at)
         SELECT $1, $2, * FROM unnest($3::text[], $4::text[], $5::text[], $6::bigint[],
                                      $7::text[], $8::timestamptz[])
         ON CONFLICT (library_id, relative_path) WHERE trashed_at IS NULL
         DO UPDATE SET
             parent_id = EXCLUDED.parent_id,
             name = EXCLUDED.name,
             kind = EXCLUDED.kind,
             size_bytes = EXCLUDED.size_bytes,
             content_type = EXCLUDED.content_type,
             modified_at = EXCLUDED.modified_at,
             indexed_at = now(),
             missing_since = NULL
         RETURNING relative_path, id",
    )
    .bind(library.as_uuid())
    .bind(parent.map(|id| id.as_uuid()))
    .bind(found.iter().map(|f| f.path.to_string()).collect::<Vec<_>>())
    .bind(found.iter().map(|f| f.name.clone()).collect::<Vec<_>>())
    .bind(
        found
            .iter()
            .map(|f| f.kind.as_str().to_owned())
            .collect::<Vec<_>>(),
    )
    .bind(found.iter().map(|f| f.size_bytes).collect::<Vec<_>>())
    .bind(
        found
            .iter()
            .map(|f| f.content_type.clone())
            .collect::<Vec<_>>(),
    )
    .bind(found.iter().map(|f| f.modified_at).collect::<Vec<_>>())
    .fetch_all(pool)
    .await?;

    Ok(rows
        .into_iter()
        .map(|(path, id)| (path, ItemId::from_uuid(id)))
        .collect())
}

/// Marks `gone`, and everything under them or under `emptied`, missing.
///
/// Missing is not deleted: the row, its id, and anything attached to it
/// survive, because a disconnected drive must not destroy metadata.
///
/// `scan_started_at` excludes items recorded *during* the scan — an
/// upload or a new folder created while the walk was in progress was
/// never going to be seen by it, and must not be marked missing.
pub async fn mark_missing(
    pool: &PgPool,
    library: LibraryId,
    gone: &[ItemId],
    emptied: &[ItemId],
    scan_started_at: OffsetDateTime,
) -> Result<u64, CatalogError> {
    if gone.is_empty() && emptied.is_empty() {
        return Ok(0);
    }

    let ids =
        |items: &[ItemId]| -> Vec<uuid::Uuid> { items.iter().map(|id| id.as_uuid()).collect() };
    let result = sqlx::query(
        "WITH RECURSIVE lost AS (
             SELECT id FROM items
             WHERE library_id = $1 AND trashed_at IS NULL AND indexed_at < $4
               AND (id = ANY($2) OR parent_id = ANY($3))
             UNION
             SELECT i.id FROM items i JOIN lost ON i.parent_id = lost.id
             WHERE i.library_id = $1 AND i.trashed_at IS NULL AND i.indexed_at < $4
         )
         UPDATE items SET missing_since = now()
         WHERE id IN (SELECT id FROM lost) AND missing_since IS NULL",
    )
    .bind(library.as_uuid())
    .bind(ids(gone))
    .bind(ids(emptied))
    .bind(scan_started_at)
    .execute(pool)
    .await?;

    Ok(result.rows_affected())
}

/// Total live items in a library, for the scan summary.
pub async fn count_live(pool: &PgPool, library: LibraryId) -> Result<i64, CatalogError> {
    let count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM items
         WHERE library_id = $1 AND trashed_at IS NULL AND missing_since IS NULL",
    )
    .bind(library.as_uuid())
    .fetch_one(pool)
    .await?;

    Ok(count)
}
