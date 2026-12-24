//! Reading text out of pictures, after a scan.
//!
//! Runs only when the library owner has turned private AI on, and only
//! on a machine that can actually do it. Bounded per pass like the text
//! extractor and the hasher beside it, so a library of forty thousand
//! photographs is read over many scans rather than in one burst that
//! makes the machine useless — the rule being that AI work must never
//! starve an upload or a preview.
//!
//! The text lands in the same `item_text` row a document extractor would
//! write, so search does not need to know where words came from. It is
//! marked as AI-derived so it can be removed on its own when someone
//! turns the feature off.

use homecloud_ai::ocr;
use homecloud_ai::Profile;
use homecloud_domain::identity::LibraryId;
use homecloud_storage::{FilesystemStorage, LibraryPath};
use sqlx::PgPool;

/// Images read in one pass. Deliberately small: recognition is seconds
/// per page, not milliseconds, and whatever is left is picked up by the
/// next scan.
const MAX_IMAGES_PER_PASS: i64 = 100;

#[derive(Debug, Default, PartialEq, Eq)]
pub struct OcrSummary {
    pub read: u64,
    pub empty: u64,
    pub failed: u64,
}

/// Reads text out of images that have not been read yet, smallest first.
pub async fn read_library(
    pool: &PgPool,
    library: LibraryId,
    storage: &FilesystemStorage,
) -> OcrSummary {
    read_after(pool, library, storage, None).await.0
}

/// One pass, and the last image it tried, to carry on from.
pub async fn read_after(
    pool: &PgPool,
    library: LibraryId,
    storage: &FilesystemStorage,
    after: Option<uuid::Uuid>,
) -> (OcrSummary, Option<uuid::Uuid>) {
    let mut summary = OcrSummary::default();

    let pending: Vec<(uuid::Uuid, String, i64, Option<time::OffsetDateTime>)> =
        match sqlx::query_as(&format!(
            "SELECT i.id, i.relative_path, i.size_bytes, i.modified_at
         FROM items i
         LEFT JOIN item_text t ON t.item_id = i.id
         WHERE i.library_id = $1
           AND ($3::uuid IS NULL OR i.id > $3)
           AND i.kind = 'file'
           AND i.trashed_at IS NULL
           AND i.missing_since IS NULL
           AND i.content_type LIKE 'image/%'
           AND (
               t.item_id IS NULL
               OR (t.source <> 'ocr' AND t.status = 'unsupported')
               OR t.source_size IS DISTINCT FROM i.size_bytes
           )
         ORDER BY {}
         LIMIT $2",
            if after.is_some() {
                "i.id"
            } else {
                "i.size_bytes"
            }
        ))
        .bind(library.as_uuid())
        .bind(MAX_IMAGES_PER_PASS)
        .bind(after)
        .persistent(false)
        .fetch_all(pool)
        .await
        {
            Ok(pending) => pending,
            Err(error) => {
                tracing::warn!(error = %error, "could not list images to read");
                return (summary, None);
            }
        };
    let mut last = pending.last().map(|(id, ..)| *id);

    for (id, path, size, modified) in pending {
        let Ok(parsed) = LibraryPath::parse(&path) else {
            summary.failed += 1;
            continue;
        };

        let Ok(resolved) = storage.resolve_existing(&parsed).await else {
            // Gone since the scan. Not an error worth recording.
            summary.failed += 1;
            continue;
        };

        let outcome = ocr::read_text(&resolved).await;

        // Asked after the reading, just before anything is written. A
        // page takes seconds and a pass takes minutes: when the owner
        // turned this off, what it had written was deleted, and a pass
        // still running wrote more.
        if !still_wanted(pool, library, Profile::includes_ocr).await {
            last = None;
            break;
        }

        match outcome {
            Ok(text) => {
                // A picture of a beach has no text in it, and that is an
                // answer. It is recorded so the next scan does not open
                // the same photograph again forever.
                let empty = text.is_empty();
                let status = if empty { "unsupported" } else { "indexed" };

                if record(pool, library, id, &text, status, size, modified)
                    .await
                    .is_err()
                {
                    summary.failed += 1;
                } else if empty {
                    summary.empty += 1;
                } else {
                    summary.read += 1;
                }
            }
            Err(error) => {
                tracing::debug!(error = %error, "could not read text from an image");
                // Remembered against this version of the file, so it is
                // not tried again until the file changes. Smallest files
                // are read first, so unremembered failures — icons, HEIC,
                // files that only claim to be pictures — were retried
                // every pass and OCR never reached a real photograph.
                if let Err(error) = record(pool, library, id, "", "failed", size, modified).await {
                    tracing::warn!(error = %error, "could not record an image that failed to read");
                }
                summary.failed += 1;
            }
        }
    }

    if summary.read > 0 || summary.failed > 0 {
        tracing::info!(
            read = summary.read,
            empty = summary.empty,
            failed = summary.failed,
            "text read from images"
        );
    }

    (summary, last)
}

/// Whether the owner still wants this kind of reading done. "No" when it
/// cannot be told: work nobody asked for is the worse mistake.
pub(crate) async fn still_wanted(
    pool: &PgPool,
    library: LibraryId,
    kind: fn(Profile) -> bool,
) -> bool {
    crate::ai::profile_of(pool, library).await.is_ok_and(kind)
}

/// Writes recognised text into the row search already reads.
async fn record(
    pool: &PgPool,
    library: LibraryId,
    item: uuid::Uuid,
    text: &str,
    status: &str,
    size: i64,
    modified: Option<time::OffsetDateTime>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO item_text
            (item_id, library_id, content, status, source, source_size, source_modified_at)
         VALUES ($1, $2, $3, $4, 'ocr', $5, $6)
         ON CONFLICT (item_id) DO UPDATE
         SET content = $3, status = $4, source = 'ocr', source_size = $5,
             source_modified_at = $6, extracted_at = now()",
    )
    .bind(item)
    .bind(library.as_uuid())
    .bind(text)
    .bind(status)
    .bind(size)
    .bind(modified)
    .execute(pool)
    .await?;

    Ok(())
}
