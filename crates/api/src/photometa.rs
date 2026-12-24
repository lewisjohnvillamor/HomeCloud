//! Reading what photos say about themselves.
//!
//! Runs after a library scan, beside document indexing: reconciliation
//! decides what exists, then this reads the header of each new or
//! changed picture to find when it was taken and what took it.
//!
//! Only the first few megabytes of each file are read, parsing happens
//! off the request executor, and one pass is bounded — a library of
//! forty thousand photos is enriched over several scans rather than in
//! one burst that blocks everything else.

use homecloud_domain::identity::{ItemId, LibraryId};
use homecloud_media::exif;
use homecloud_storage::{FilesystemStorage, LibraryPath};
use sqlx::PgPool;
use time::OffsetDateTime;

/// Photos read in one pass.
const MAX_PHOTOS_PER_PASS: i64 = 500;

/// Read from a photo whose date and camera are already known and only
/// its size is not: enough to reach past a camera's embedded preview,
/// and little enough to go through a large library's back catalogue.
const SIZE_HEADER_BYTES: usize = 256 * 1024;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct MetadataSummary {
    /// Files that turned out to have something to say.
    pub described: u64,
    /// Files read and found to say nothing. Recorded so the next scan
    /// does not open them again.
    pub silent: u64,
}

/// A photo whose header has not been read since it last changed.
struct Pending {
    item: ItemId,
    path: String,
    source: Source,
    /// Everything but the picture's size has been read already.
    only_size: bool,
}

/// The version of a file a header was read from.
#[derive(Debug, Clone, Copy)]
struct Source {
    size_bytes: i64,
    modified_at: Option<OffsetDateTime>,
}

/// Reads headers for photos whose metadata is missing or stale, newest
/// first.
pub async fn describe_library(
    pool: &PgPool,
    library: LibraryId,
    storage: &FilesystemStorage,
) -> MetadataSummary {
    describe_after(pool, library, storage, None).await.0
}

/// One pass, and the last photo it tried, to carry on from.
pub async fn describe_after(
    pool: &PgPool,
    library: LibraryId,
    storage: &FilesystemStorage,
    after: Option<uuid::Uuid>,
) -> (MetadataSummary, Option<uuid::Uuid>) {
    let mut summary = MetadataSummary::default();

    let pending = match pending(pool, library, MAX_PHOTOS_PER_PASS, after).await {
        Ok(pending) => pending,
        Err(error) => {
            tracing::warn!(error = %error, "could not list photos to describe");
            return (summary, None);
        }
    };
    let last = pending.last().map(|photo| photo.item.as_uuid());

    for photo in pending {
        let Ok(path) = LibraryPath::parse(&photo.path) else {
            tracing::warn!("skipping a photo whose stored path is not valid");
            continue;
        };

        // Only the header: metadata lives at the front of the file, and
        // a 60 MB raw file should not be read whole to find a date.
        let enough = if photo.only_size {
            SIZE_HEADER_BYTES
        } else {
            exif::MAX_HEADER_BYTES
        };
        let source = match storage.read_bounded_prefix(&path, enough as u64).await {
            Ok(source) => source,
            Err(error) => {
                tracing::debug!(error = %error, "a photo could not be read for its metadata");
                continue;
            }
        };

        let Ok((metadata, size)) = tokio::task::spawn_blocking(move || read(&source)).await else {
            tracing::warn!("the metadata task failed");
            continue;
        };

        if photo.only_size {
            if let Err(error) = record_size(pool, photo.item, size).await {
                tracing::warn!(error = %error, "could not store a photo's size");
            }
            continue;
        }

        if metadata.is_empty() {
            summary.silent += 1;
        } else {
            summary.described += 1;
        }

        if let Err(error) = record(pool, photo.item, photo.source, &metadata, size).await {
            tracing::warn!(error = %error, "could not store a photo's metadata");
        }
    }

    if summary != MetadataSummary::default() {
        tracing::info!(
            described = summary.described,
            silent = summary.silent,
            "photo metadata read"
        );
    }

    (summary, last)
}

/// Reads one photo's header immediately, for the upload path.
///
/// Returns the item with whatever was found already applied, so the
/// response to an upload carries the right date rather than one that
/// appears a scan later. A failure here is not worth refusing an upload
/// over: the next scan will pick the file up.
pub async fn describe_one(
    pool: &PgPool,
    storage: &FilesystemStorage,
    mut item: homecloud_catalog::Item,
) -> homecloud_catalog::Item {
    if !item.is_image() {
        return item;
    }

    let Ok(source) = storage
        .read_bounded_prefix(&item.path, exif::MAX_HEADER_BYTES as u64)
        .await
    else {
        return item;
    };

    let Ok((metadata, size)) = tokio::task::spawn_blocking(move || read(&source)).await else {
        return item;
    };

    let source = Source {
        size_bytes: item.size_bytes,
        modified_at: item.modified_at,
    };
    if let Err(error) = record(pool, item.id, source, &metadata, size).await {
        tracing::warn!(error = %error, "could not store an uploaded photo's metadata");
        return item;
    }

    item.taken_at = metadata.taken_at;
    item.camera = metadata.camera;
    item.latitude = metadata.latitude;
    item.longitude = metadata.longitude;
    item.picture_size = size;

    item
}

/// Everything a header says, and how large the picture is.
fn read(header: &[u8]) -> (exif::PhotoMetadata, Option<(i32, i32)>) {
    let size = homecloud_media::picture_size(header)
        .and_then(|(width, height)| Some((width.try_into().ok()?, height.try_into().ok()?)));

    (exif::read(header), size)
}

/// Photos that have never been read, or that changed since they were.
///
/// `after` continues a walk through the whole library in id order, from
/// the item it names. Without it, the order is the one that is useful
/// first. Walking on from the last one tried, rather than asking again
/// for whatever is pending, is what lets a pass finish: a file that keeps
/// failing stays pending, and enough of them were a whole pass.
async fn pending(
    pool: &PgPool,
    library: LibraryId,
    limit: i64,
    after: Option<uuid::Uuid>,
) -> Result<Vec<Pending>, sqlx::Error> {
    // Changed means the file is not the one the header was read from.
    // Not `photo_metadata_at < indexed_at`: `indexed_at` says when the
    // row was recorded, not that the picture is a different one.
    const CHANGED: &str = "(photo_metadata_at IS NULL
                OR photo_metadata_size IS DISTINCT FROM size_bytes
                OR photo_metadata_modified IS DISTINCT FROM modified_at)";
    let rows: Vec<(uuid::Uuid, String, i64, Option<OffsetDateTime>, bool)> =
        sqlx::query_as(&format!(
            "SELECT id, relative_path, size_bytes, modified_at, NOT {CHANGED} FROM items
         WHERE library_id = $1
           AND ($3::uuid IS NULL OR id > $3)
           AND kind = 'file'
           AND content_type LIKE 'image/%'
           AND trashed_at IS NULL
           AND missing_since IS NULL
           AND ({CHANGED} OR picture_width IS NULL)
         ORDER BY {}
         LIMIT $2",
            if after.is_some() {
                "id"
            } else {
                "indexed_at DESC"
            }
        ))
        .bind(library.as_uuid())
        .bind(limit)
        .bind(after)
        .persistent(false)
        .fetch_all(pool)
        .await?;

    Ok(rows
        .into_iter()
        .map(|(id, path, size_bytes, modified_at, only_size)| Pending {
            item: ItemId::from_uuid(id),
            path,
            source: Source {
                size_bytes,
                modified_at,
            },
            only_size,
        })
        .collect())
}

/// Stores what was found, including nothing.
///
/// `photo_metadata_at` is set either way: a photo with no header is a
/// finished question, not one to ask again on the next scan.
async fn record(
    pool: &PgPool,
    item: ItemId,
    source: Source,
    metadata: &exif::PhotoMetadata,
    size: Option<(i32, i32)>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE items
         SET taken_at = $2, camera = $3, photo_metadata_at = $4,
             latitude = $5, longitude = $6,
             photo_metadata_size = $7, photo_metadata_modified = $8,
             picture_width = $9, picture_height = $10
         WHERE id = $1",
    )
    .bind(item.as_uuid())
    .bind(metadata.taken_at)
    .bind(metadata.camera.as_deref())
    .bind(OffsetDateTime::now_utc())
    .bind(metadata.latitude)
    .bind(metadata.longitude)
    .bind(source.size_bytes)
    .bind(source.modified_at)
    .bind(size.map_or(0, |(width, _)| width))
    .bind(size.map_or(0, |(_, height)| height))
    .execute(pool)
    .await?;

    Ok(())
}

/// Stores a picture's size alone, or that it could not be told.
async fn record_size(
    pool: &PgPool,
    item: ItemId,
    size: Option<(i32, i32)>,
) -> Result<(), sqlx::Error> {
    let (width, height) = size.unwrap_or((0, 0));
    sqlx::query("UPDATE items SET picture_width = $2, picture_height = $3 WHERE id = $1")
        .bind(item.as_uuid())
        .bind(width)
        .bind(height)
        .execute(pool)
        .await?;

    Ok(())
}
