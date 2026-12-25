//! How much a person may store in a library.
//!
//! Counted against them: files whose contents they last wrote, trash
//! included; earlier versions kept because of a change they made; and
//! uploads they have begun. Each is disk in use because of something they
//! did, so none can be used to store more than the limit.

use homecloud_domain::identity::{ItemId, LibraryId, UserId};

use crate::app::AppState;
use crate::error::{ApiError, ErrorCode};

fn database(error: sqlx::Error) -> ApiError {
    tracing::warn!(error = %error, "storage allowance lookup failed");
    ApiError::dependency_unavailable("database")
}

/// Bytes counted against each person in a library. `$1` is the library and
/// `m` the membership; `$2` an upload to leave out, or NULL.
pub(crate) const USED: &str = "
    (SELECT COALESCE(sum(i.size_bytes), 0) FROM items i
     WHERE i.library_id = $1 AND i.added_by = m.user_id AND i.missing_since IS NULL)
  + (SELECT COALESCE(sum(v.size_bytes), 0) FROM content_versions v
     JOIN items i ON i.id = v.item_id
     WHERE v.created_by = m.user_id AND i.library_id = $1)
  + (SELECT COALESCE(sum(s.declared_size), 0) FROM upload_sessions s
     WHERE s.created_by = m.user_id AND s.library_id = $1
       AND s.completed_at IS NULL AND s.expires_at > now()
       AND s.id IS DISTINCT FROM $2)";

/// How much more this person may store, or `None` for no limit.
///
/// `besides` is an upload already counted, when asking about that one.
pub async fn room(
    state: &AppState,
    user: UserId,
    library: LibraryId,
    besides: Option<uuid::Uuid>,
) -> Result<Option<u64>, ApiError> {
    // Most people have no limit, and are not made to wait for a sum.
    let limit: Option<Option<i64>> = sqlx::query_scalar(
        "SELECT storage_limit_bytes FROM library_members
         WHERE library_id = $1 AND user_id = $2",
    )
    .bind(library.as_uuid())
    .bind(user.as_uuid())
    .fetch_optional(state.db())
    .await
    .map_err(database)?;
    let Some(limit) = limit.flatten() else {
        return Ok(None);
    };

    let used: i64 = sqlx::query_scalar(&format!(
        "SELECT ({USED})::bigint FROM library_members m
         WHERE m.library_id = $1 AND m.user_id = $3"
    ))
    .bind(library.as_uuid())
    .bind(besides)
    .bind(user.as_uuid())
    .fetch_one(state.db())
    .await
    .map_err(database)?;
    Ok(Some(limit.saturating_sub(used).max(0) as u64))
}

/// Refuses `bytes` more than this person may store.
pub async fn ensure(
    state: &AppState,
    user: UserId,
    library: LibraryId,
    bytes: u64,
    besides: Option<uuid::Uuid>,
) -> Result<(), ApiError> {
    match room(state, user, library, besides).await? {
        Some(room) if bytes > room => Err(full()),
        _ => Ok(()),
    }
}

pub fn full() -> ApiError {
    ApiError::new(
        ErrorCode::StorageFull,
        "This would go over the storage limit set for you. Files in the trash count too: delete \
         some of yours forever, or ask the library's owner for more.",
    )
}

/// Counts a file against whoever has just added it, and records that it is
/// theirs. A name whose earlier file went missing may still have that
/// file's history, which is not.
pub async fn credit_new(state: &AppState, item: ItemId, user: UserId) -> Result<(), ApiError> {
    sqlx::query(
        "UPDATE items SET added_by = $2, first_added_by = CASE
             WHEN EXISTS (SELECT 1 FROM content_versions WHERE item_id = $1)
             THEN first_added_by ELSE $2 END
         WHERE id = $1",
    )
    .bind(item.as_uuid())
    .bind(user.as_uuid())
    .execute(state.db())
    .await
    .map_err(database)?;
    Ok(())
}

/// Counts an item's contents against whoever has just written them. Whose
/// file it is does not change.
pub async fn credit(state: &AppState, item: ItemId, user: UserId) -> Result<(), ApiError> {
    sqlx::query("UPDATE items SET added_by = $2 WHERE id = $1 AND added_by IS DISTINCT FROM $2")
        .bind(item.as_uuid())
        .bind(user.as_uuid())
        .execute(state.db())
        .await
        .map_err(database)?;
    Ok(())
}
