//! Upload request links.
//!
//! The mirror image of a share. A share lets someone read one thing; an
//! upload request lets someone write into one folder without seeing what
//! is already in it. "Send me the wedding photos" is the case, and the
//! person sending them should not need an account.
//!
//! This is the only capability in the product that lets an
//! unauthenticated stranger write, so it is the most tightly bounded.
//! A link names one folder and nothing else, cannot read anything at
//! all, carries its own limits on how many files and how many bytes it
//! will ever accept, and names files itself rather than taking a path
//! from whoever is uploading.

use std::collections::HashMap;

use axum::body::Body;
use axum::extract::{Path, Query, State};
use axum::Json;
use futures::StreamExt;
use homecloud_auth::token::{self, Token};
use homecloud_catalog::reach::within;
use homecloud_catalog::repository;
use homecloud_domain::identity::{ItemId, LibraryId};
use homecloud_storage::LibraryPath;
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use time::{Duration, OffsetDateTime};

use crate::allowance;
use crate::app::AppState;
use crate::auth::CurrentUser;
use crate::error::ApiError;
use crate::items::{record_uploaded_file, storage_error};
use crate::library::{
    authorize, authorize_sharing, catalog_error, parse_item, parse_library, storage_for,
};
use crate::view::ItemView;

/// Longest expiry a request link may carry.
const MAX_EXPIRY_DAYS: i64 = 365;

/// Defaults, deliberately modest. A link that lets a stranger write is
/// not the place for generous limits, and an owner can make another one.
const DEFAULT_MAX_FILES: i32 = 50;
const DEFAULT_MAX_BYTES: i64 = 2 * 1024 * 1024 * 1024;

/// Ceilings an owner cannot raise past.
const LIMIT_MAX_FILES: i32 = 500;
const LIMIT_MAX_BYTES: i64 = 20 * 1024 * 1024 * 1024;

/// Longest title accepted, so it cannot become a payload.
const MAX_TITLE: usize = 96;

/// Longest name accepted from an uploader, before it is sanitised.
const MAX_NAME: usize = 200;

/// One row of the owner's list, as the database returns it.
type LinkRow = (
    uuid::Uuid,
    uuid::Uuid,
    String,
    String,
    OffsetDateTime,
    Option<OffsetDateTime>,
    i32,
    i64,
    i32,
    i64,
);

/// One resolved link, as the database returns it.
type CapabilityRow = (
    uuid::Uuid,
    uuid::Uuid,
    uuid::Uuid,
    uuid::Uuid,
    String,
    String,
    i32,
    i64,
    i32,
    i64,
);

fn rfc3339(value: OffsetDateTime) -> String {
    value
        .format(&time::format_description::well_known::Rfc3339)
        .unwrap_or_default()
}

#[derive(Debug, Deserialize)]
pub struct CreateRequest {
    /// What to call this, for whoever opens the link.
    pub title: Option<String>,
    pub expires_in_days: Option<i64>,
    pub max_files: Option<i32>,
    pub max_bytes: Option<i64>,
}

#[derive(Debug, Serialize)]
pub struct RequestView {
    pub id: String,
    pub item_id: String,
    pub folder_name: String,
    pub title: String,
    pub created_at: String,
    pub expires_at: Option<String>,
    pub max_files: i32,
    pub max_bytes: i64,
    pub received_files: i32,
    pub received_bytes: i64,
    /// Only on the response that creates the link: the token is never
    /// stored and cannot be shown again.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub token: Option<String>,
}

/// `POST /api/v1/items/{item}/upload-requests`
pub async fn create(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Path(item): Path<String>,
    Json(request): Json<CreateRequest>,
) -> Result<Json<RequestView>, ApiError> {
    let item_id = parse_item(&item)?;
    let folder = repository::item_for_user(state.db(), user, item_id)
        .await
        .map_err(catalog_error)?;
    authorize_sharing(&state, user, &folder).await?;

    // Files have to land somewhere: a link pointed at a file would have
    // nowhere to put anything.
    if !folder.is_folder() {
        return Err(ApiError::bad_request(
            "An upload link points at a folder, not a file.",
        ));
    }
    if folder.trashed_at.is_some() || folder.missing_since.is_some() {
        return Err(ApiError::conflict(
            "Restore this folder before asking for uploads to it.",
        ));
    }

    let expires_at = match request.expires_in_days {
        None => None,
        Some(days) if (1..=MAX_EXPIRY_DAYS).contains(&days) => {
            Some(OffsetDateTime::now_utc() + Duration::days(days))
        }
        Some(_) => {
            return Err(ApiError::bad_request(format!(
                "Choose an expiry between 1 and {MAX_EXPIRY_DAYS} days."
            )))
        }
    };

    let max_files = request.max_files.unwrap_or(DEFAULT_MAX_FILES);
    let max_bytes = request.max_bytes.unwrap_or(DEFAULT_MAX_BYTES);

    if !(1..=LIMIT_MAX_FILES).contains(&max_files) {
        return Err(ApiError::bad_request(format!(
            "A link accepts between 1 and {LIMIT_MAX_FILES} files."
        )));
    }
    if !(1..=LIMIT_MAX_BYTES).contains(&max_bytes) {
        return Err(ApiError::bad_request(
            "That total size is outside what a link may accept.",
        ));
    }

    let title = match request.title.as_deref().map(str::trim) {
        None | Some("") => format!("Send files to {}", folder.name),
        Some(title) if title.chars().count() > MAX_TITLE => {
            return Err(ApiError::bad_request(format!(
                "A title is at most {MAX_TITLE} characters."
            )))
        }
        Some(title) if title.chars().any(char::is_control) => {
            return Err(ApiError::bad_request(
                "That title contains control characters.",
            ))
        }
        Some(title) => title.to_owned(),
    };

    let token = Token::generate().map_err(|_| {
        tracing::error!("no entropy available for an upload request token");
        ApiError::internal()
    })?;

    let row: (uuid::Uuid, OffsetDateTime) = sqlx::query_as(
        "INSERT INTO upload_requests
            (library_id, item_id, created_by, token_hash, title, expires_at, max_files, max_bytes)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
         RETURNING id, created_at",
    )
    .bind(folder.library.as_uuid())
    .bind(folder.id.as_uuid())
    .bind(user.as_uuid())
    .bind(token::hash(token.expose()))
    .bind(&title)
    .bind(expires_at)
    .bind(max_files)
    .bind(max_bytes)
    .fetch_one(state.db())
    .await
    .map_err(|error| {
        tracing::error!(error = %error, "could not create an upload request");
        ApiError::internal()
    })?;

    tracing::info!("an upload request link was created");

    Ok(Json(RequestView {
        id: row.0.to_string(),
        item_id: folder.id.to_string(),
        folder_name: folder.name.clone(),
        title,
        created_at: rfc3339(row.1),
        expires_at: expires_at.map(rfc3339),
        max_files,
        max_bytes,
        received_files: 0,
        received_bytes: 0,
        token: Some(token.expose().to_owned()),
    }))
}

/// `GET /api/v1/libraries/{library}/upload-requests`
pub async fn list(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Path(library): Path<String>,
) -> Result<Json<Vec<RequestView>>, ApiError> {
    let library = parse_library(&library)?;
    let access = authorize(&state, user, library).await?;

    let rows: Vec<LinkRow> = sqlx::query_as(&format!(
        "SELECT r.id, r.item_id, i.name, r.title, r.created_at, r.expires_at,
                r.max_files, r.max_bytes, r.received_files, r.received_bytes
         FROM upload_requests r
         JOIN items i ON i.id = r.item_id
         WHERE r.library_id = $1
           AND r.revoked_at IS NULL
           AND (r.expires_at IS NULL OR r.expires_at > now())
           AND ($2::text[] IS NULL OR (i.trashed_at IS NULL AND {}))
         ORDER BY r.created_at DESC",
        within("i", 2)
    ))
    .bind(library.as_uuid())
    .bind(access.reach.bind())
    .fetch_all(state.db())
    .await
    .map_err(|error| {
        tracing::warn!(error = %error, "could not list upload requests");
        ApiError::dependency_unavailable("database")
    })?;

    Ok(Json(
        rows.into_iter()
            .map(|row| RequestView {
                id: row.0.to_string(),
                item_id: row.1.to_string(),
                folder_name: row.2,
                title: row.3,
                created_at: rfc3339(row.4),
                expires_at: row.5.map(rfc3339),
                max_files: row.6,
                max_bytes: row.7,
                received_files: row.8,
                received_bytes: row.9,
                token: None,
            })
            .collect(),
    ))
}

/// `DELETE /api/v1/upload-requests/{id}` — stop accepting files.
pub async fn revoke(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let id = uuid::Uuid::parse_str(&id).map_err(|_| ApiError::not_found())?;

    let found: Option<(uuid::Uuid, uuid::Uuid)> = sqlx::query_as(
        "SELECT library_id, item_id FROM upload_requests WHERE id = $1 AND revoked_at IS NULL",
    )
    .bind(id)
    .fetch_optional(state.db())
    .await
    .map_err(|error| {
        tracing::warn!(error = %error, "upload request lookup failed");
        ApiError::dependency_unavailable("database")
    })?;

    let Some((library, folder)) = found else {
        return Err(ApiError::not_found());
    };

    let access = authorize(&state, user, LibraryId::from_uuid(library)).await?;
    access.change()?;
    if !access.reach.is_whole() {
        repository::item_for_user(state.db(), user, ItemId::from_uuid(folder))
            .await
            .map_err(catalog_error)?;
    }

    sqlx::query("UPDATE upload_requests SET revoked_at = now() WHERE id = $1")
        .bind(id)
        .execute(state.db())
        .await
        .map_err(|error| {
            tracing::error!(error = %error, "could not revoke an upload request");
            ApiError::internal()
        })?;

    tracing::info!("an upload request link was revoked");

    Ok(Json(serde_json::json!({ "revoked": true })))
}

// --- What the person holding the link can do. No session. ---

/// A resolved upload request: exactly one folder, and the room left.
struct Capability {
    id: uuid::Uuid,
    created_by: uuid::Uuid,
    library: LibraryId,
    folder: ItemId,
    title: String,
    folder_name: String,
    files_left: i32,
    bytes_left: i64,
}

/// Resolves a token, answering unknown, expired, and revoked links
/// identically so a visitor cannot learn that one once existed.
async fn resolve(state: &AppState, token: &str) -> Result<Capability, ApiError> {
    if !token::is_plausible(token) {
        return Err(ApiError::not_found());
    }

    let row: Option<CapabilityRow> = sqlx::query_as(
        "SELECT r.id, r.created_by, r.library_id, r.item_id, r.title, i.name,
                    r.max_files, r.max_bytes, r.received_files, r.received_bytes
             FROM upload_requests r
             JOIN items i ON i.id = r.item_id
             WHERE r.token_hash = $1
               AND r.revoked_at IS NULL
               AND (r.expires_at IS NULL OR r.expires_at > now())
               AND i.trashed_at IS NULL
               AND i.missing_since IS NULL",
    )
    .bind(token::hash(token))
    .fetch_optional(state.db())
    .await
    .map_err(|error| {
        tracing::warn!(error = %error, "upload request lookup failed");
        ApiError::dependency_unavailable("database")
    })?;

    let Some((
        id,
        created_by,
        library,
        folder,
        title,
        folder_name,
        max_files,
        max_bytes,
        files,
        bytes,
    )) = row
    else {
        return Err(ApiError::not_found());
    };

    Ok(Capability {
        id,
        created_by,
        library: LibraryId::from_uuid(library),
        folder: ItemId::from_uuid(folder),
        title,
        folder_name,
        files_left: max_files - files,
        bytes_left: max_bytes - bytes,
    })
}

#[derive(Debug, Serialize)]
pub struct PublicRequestView {
    pub title: String,
    /// The folder's name, which is what the sender is told they are
    /// sending to. Never its path, and never its contents.
    pub folder_name: String,
    pub files_left: i32,
    pub bytes_left: i64,
}

/// `GET /api/v1/public/upload-requests/{token}` — what this link is for.
///
/// Deliberately says nothing about what is already in the folder: the
/// point of the feature is sending without seeing.
pub async fn public_view(
    State(state): State<AppState>,
    Path(token): Path<String>,
) -> Result<Json<PublicRequestView>, ApiError> {
    let capability = resolve(&state, &token).await?;

    Ok(Json(PublicRequestView {
        title: capability.title,
        folder_name: capability.folder_name,
        files_left: capability.files_left.max(0),
        bytes_left: capability.bytes_left.max(0),
    }))
}

#[derive(Debug, Deserialize)]
pub struct SendQuery {
    /// What the sender calls the file. Used for its name only — never as
    /// a path — so a link can never write outside its own folder.
    pub name: String,
}

/// `POST /api/v1/public/upload-requests/{token}/files?name=`
///
/// Takes no session. The body is the file.
pub async fn send(
    State(state): State<AppState>,
    Path(token): Path<String>,
    Query(query): Query<SendQuery>,
    body: Body,
) -> Result<Json<ItemView>, ApiError> {
    let capability = resolve(&state, &token).await?;

    if capability.files_left <= 0 || capability.bytes_left <= 0 {
        return Err(full());
    }

    // It is the person who made the link who said these files are welcome,
    // so they are counted against that person.
    let maker = homecloud_domain::identity::UserId::from_uuid(capability.created_by);
    let allowed = allowance::room(&state, maker, capability.library, None)
        .await?
        .map_or(capability.bytes_left, |room| {
            capability
                .bytes_left
                .min(i64::try_from(room).unwrap_or(i64::MAX))
        });
    if allowed <= 0 {
        return Err(full());
    }

    // The name is treated as a name, never as a path: whatever arrives,
    // the file lands in this link's folder and nowhere else.
    let name = safe_name(&query.name)?;
    let folder = repository::item_in_library(state.db(), capability.library, capability.folder)
        .await
        .map_err(catalog_error)?;

    let requested = LibraryPath::parse(&format!("{}/{}", folder.path, name))
        .map_err(|error| ApiError::bad_request(error.to_string()))?;

    let storage = storage_for(&state, capability.library).await?;

    let mut room = state
        .link_uploads()
        .begin(capability.id, capability.files_left)
        .ok_or_else(full)?;
    let mut staged = storage
        .begin_upload(allowed as u64)
        .await
        .map_err(storage_error)?;

    let mut stream = body.into_data_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = match chunk {
            Ok(chunk) => chunk,
            Err(error) => {
                tracing::debug!(error = %error, "an upload through a link was cut short");
                staged.abort().await;
                return Err(ApiError::bad_request("The upload did not complete."));
            }
        };

        if !room.take(chunk.len() as i64, allowed) {
            staged.abort().await;
            return Err(full());
        }

        if let Err(error) = staged.write_chunk(&chunk).await {
            staged.abort().await;
            return Err(storage_error(error));
        }
    }

    let received = staged.written();

    // Counted before the file is put in place, and conditionally: `room`
    // knows about uploads still arriving, this knows about the ones that
    // have finished since this one looked.
    let counted = sqlx::query(
        "UPDATE upload_requests
         SET received_files = received_files + 1,
             received_bytes = received_bytes + $2,
             last_used_at = now()
         WHERE id = $1
           AND received_files < max_files
           AND received_bytes + $2 <= max_bytes",
    )
    .bind(capability.id)
    .bind(received as i64)
    .execute(state.db())
    .await
    .map_err(|error| {
        tracing::warn!(error = %error, "could not record an upload through a link");
        ApiError::dependency_unavailable("database")
    })?
    .rows_affected();

    if counted == 0 {
        staged.abort().await;
        return Err(full());
    }

    let destination = match storage
        .finish_upload_as_new(staged, &requested, false)
        .await
    {
        Ok(destination) => destination,
        Err(error) => {
            uncount(&state, capability.id, received as i64).await;
            return Err(storage_error(error));
        }
    };
    drop(room);

    let item = record_uploaded_file(&state, capability.library, &destination).await?;
    allowance::credit_new(&state, item.id, maker).await?;

    tracing::info!(bytes = received, "a file arrived through an upload link");

    Ok(Json(ItemView::from(&item).for_outsider()))
}

fn full() -> ApiError {
    ApiError::conflict("This link has received everything it was set up to accept.")
}

/// Gives back what was counted for a file that then could not be put in
/// place, so a failure on this side does not use up the sender's link.
async fn uncount(state: &AppState, link: uuid::Uuid, bytes: i64) {
    if let Err(error) = sqlx::query(
        "UPDATE upload_requests
         SET received_files = greatest(received_files - 1, 0),
             received_bytes = greatest(received_bytes - $2, 0)
         WHERE id = $1",
    )
    .bind(link)
    .bind(bytes)
    .execute(state.db())
    .await
    {
        tracing::warn!(error = %error, "could not give back room on an upload link");
    }
}

/// What is arriving through upload links right now.
///
/// A link's limits are kept in the database, which learns of a file only
/// once it has all arrived. Until then every sender saw the same room
/// left and was given all of it, so fifty at once could write fifty times
/// the limit to disk before any was refused. In process, like the sign-in
/// throttle: one server writes to a library.
#[derive(Debug, Default)]
pub struct LinkUploads {
    arriving: std::sync::Arc<std::sync::Mutex<HashMap<uuid::Uuid, Arriving>>>,
}

#[derive(Debug, Default, Clone, Copy)]
struct Arriving {
    files: i32,
    bytes: i64,
}

impl LinkUploads {
    /// Claims a place for one more file, or `None` when the files already
    /// arriving would use up what the link has left.
    fn begin(&self, link: uuid::Uuid, files_left: i32) -> Option<Room> {
        let mut arriving = lock(&self.arriving);
        let entry = arriving.entry(link).or_default();
        if entry.files >= files_left {
            return None;
        }
        entry.files += 1;
        Some(Room {
            arriving: self.arriving.clone(),
            link,
            bytes: 0,
        })
    }
}

/// One upload's claim on its link, given back when it ends however it
/// ends, including the sender hanging up.
struct Room {
    arriving: std::sync::Arc<std::sync::Mutex<HashMap<uuid::Uuid, Arriving>>>,
    link: uuid::Uuid,
    bytes: i64,
}

impl Room {
    /// Claims room for bytes about to be written.
    fn take(&mut self, bytes: i64, bytes_left: i64) -> bool {
        let mut arriving = lock(&self.arriving);
        let entry = arriving.entry(self.link).or_default();
        if entry.bytes.saturating_add(bytes) > bytes_left {
            return false;
        }
        entry.bytes += bytes;
        self.bytes += bytes;
        true
    }
}

impl Drop for Room {
    fn drop(&mut self) {
        let mut arriving = lock(&self.arriving);
        if let Some(entry) = arriving.get_mut(&self.link) {
            entry.files -= 1;
            entry.bytes -= self.bytes;
            if entry.files <= 0 {
                arriving.remove(&self.link);
            }
        }
    }
}

/// A panic elsewhere must not stop every link from working.
fn lock(
    arriving: &std::sync::Mutex<HashMap<uuid::Uuid, Arriving>>,
) -> std::sync::MutexGuard<'_, HashMap<uuid::Uuid, Arriving>> {
    arriving
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Reduces whatever a sender calls a file to a plain name.
///
/// Everything that could make it a path — separators, parent references,
/// nulls, control characters — is removed rather than rejected, because
/// a stranger sending a holiday photo should not have to debug a file
/// name. What cannot be salvaged is refused.
fn safe_name(raw: &str) -> Result<String, ApiError> {
    let candidate = raw.rsplit(['/', '\\']).next().unwrap_or_default();

    let cleaned: String = candidate
        .chars()
        .filter(|character| !character.is_control() && *character != '\0')
        .take(MAX_NAME)
        .collect();
    let cleaned = cleaned.trim().trim_matches('.').trim();

    if cleaned.is_empty() {
        return Err(ApiError::bad_request("That file needs a name."));
    }

    Ok(cleaned.to_owned())
}

/// Marks expired links revoked, so an owner's list stays truthful.
pub async fn purge_expired(pool: &PgPool) -> Result<u64, sqlx::Error> {
    let result = sqlx::query(
        "UPDATE upload_requests SET revoked_at = now()
         WHERE revoked_at IS NULL AND expires_at IS NOT NULL AND expires_at <= now()",
    )
    .execute(pool)
    .await?;

    Ok(result.rows_affected())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_a_name_and_never_a_path() {
        assert_eq!(safe_name("../../etc/passwd").unwrap(), "passwd");
        assert_eq!(safe_name("C:\\Users\\me\\photo.jpg").unwrap(), "photo.jpg");
        assert_eq!(safe_name("holiday.jpg").unwrap(), "holiday.jpg");
    }

    #[test]
    fn a_name_that_is_only_dots_or_blanks_is_refused() {
        assert!(safe_name("..").is_err());
        assert!(safe_name("   ").is_err());
        assert!(safe_name("").is_err());
        assert!(safe_name("/").is_err());
    }

    #[test]
    fn control_characters_are_stripped_rather_than_kept() {
        assert_eq!(safe_name("holi\u{7}day.jpg").unwrap(), "holiday.jpg");
    }
}
