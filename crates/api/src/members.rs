//! Library membership: invitations, members, and who may administer.
//!
//! Membership is the authorization boundary of the whole system, so the
//! rules live in one place: `require_owner` is the only thing that
//! decides whether a caller may change who has access.

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::Json;
use homecloud_auth::token::{self, Token};
use homecloud_domain::identity::{LibraryId, UserId};
use homecloud_domain::library::LibraryRole;
use serde::{Deserialize, Serialize};
use time::{Duration, OffsetDateTime};

use crate::allowance;
use crate::app::AppState;
use crate::auth::{self, CurrentUser};
use crate::error::ApiError;
use crate::library::{authorize, parse_library};

/// Longest invitation lifetime. An invitation is a way into someone's
/// files; one that never expires is a liability sitting in an inbox.
const MAX_EXPIRY_DAYS: i64 = 30;
const DEFAULT_EXPIRY_DAYS: i64 = 7;

fn rfc3339(value: OffsetDateTime) -> String {
    value
        .format(&time::format_description::well_known::Rfc3339)
        .unwrap_or_default()
}

/// The caller's role in a library, or `None` when they are not a member.
pub(crate) async fn role_of(
    state: &AppState,
    user: UserId,
    library: LibraryId,
) -> Result<Option<LibraryRole>, ApiError> {
    let role: Option<String> = sqlx::query_scalar(
        "SELECT role FROM library_members WHERE library_id = $1 AND user_id = $2",
    )
    .bind(library.as_uuid())
    .bind(user.as_uuid())
    .fetch_optional(state.db())
    .await
    .map_err(|error| {
        tracing::warn!(error = %error, "membership lookup failed");
        ApiError::dependency_unavailable("database")
    })?;

    Ok(role.and_then(|role| LibraryRole::parse(&role).ok()))
}

/// The single place that decides whether a caller may change who has
/// access to a library.
///
/// A non-member gets "not found" — whether a library exists is itself
/// private — while a member who is not the owner is told plainly that
/// this is the owner's to do.
async fn require_owner(state: &AppState, user: UserId, library: LibraryId) -> Result<(), ApiError> {
    match role_of(state, user, library).await? {
        Some(LibraryRole::Owner) => Ok(()),
        Some(LibraryRole::Member | LibraryRole::Viewer) => Err(ApiError::forbidden(
            "Only the library owner can manage who has access.",
        )),
        None => Err(ApiError::not_found()),
    }
}

#[derive(Debug, Serialize)]
pub struct MemberView {
    pub user_id: String,
    pub display_name: String,
    pub role: &'static str,
    pub added_at: String,
    /// True for the caller, so the UI can avoid offering "remove me".
    pub is_you: bool,
    /// `None` for no limit. Told, with what is used, to the owner and to
    /// the person it is about.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub storage_limit_bytes: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub used_bytes: Option<i64>,
    /// The folders this person can see, when that is not the whole
    /// library. Told to the same two people.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub folders: Option<Vec<FolderView>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FolderView {
    pub id: String,
    pub path: String,
}

/// SQL for some folders as [`FolderView`]s, given the query that finds
/// their ids. Those in the trash give nobody access, and are left out.
fn folders_sql(ids: &str) -> String {
    format!(
        "(SELECT COALESCE(json_agg(json_build_object('id', f.id, 'path', f.relative_path)
                                   ORDER BY f.relative_path), '[]')
            FROM items f WHERE f.trashed_at IS NULL AND f.id IN ({ids}))"
    )
}

/// `GET /api/v1/libraries/{library}/members`
///
/// Any member may see who else is in the library: people sharing a
/// library should not have to guess who can read their files.
pub async fn list_members(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Path(library): Path<String>,
) -> Result<Json<Vec<MemberView>>, ApiError> {
    let library = parse_library(&library)?;
    authorize(&state, user, library).await?.any();

    let is_owner = role_of(&state, user, library).await? == Some(LibraryRole::Owner);

    type Row = (
        uuid::Uuid,
        String,
        String,
        OffsetDateTime,
        Option<i64>,
        Option<i64>,
        Option<sqlx::types::Json<Vec<FolderView>>>,
    );
    let rows: Vec<Row> = sqlx::query_as(&format!(
        "SELECT u.id, u.display_name, m.role, m.added_at,
                CASE WHEN $3 OR m.user_id = $4 THEN m.storage_limit_bytes END,
                CASE WHEN $3 OR m.user_id = $4 THEN ({})::bigint END,
                CASE WHEN NOT m.whole_library AND ($3 OR m.user_id = $4) THEN {} END
         FROM library_members m
         JOIN users u ON u.id = m.user_id
         WHERE m.library_id = $1
         ORDER BY (m.role = 'owner') DESC, lower(u.display_name)",
        allowance::USED,
        folders_sql(
            "SELECT folder_id FROM member_folders g
              WHERE g.library_id = m.library_id AND g.user_id = m.user_id"
        )
    ))
    .bind(library.as_uuid())
    .bind(None::<uuid::Uuid>)
    .bind(is_owner)
    .bind(user.as_uuid())
    .fetch_all(state.db())
    .await
    .map_err(|error| {
        tracing::warn!(error = %error, "member listing failed");
        ApiError::dependency_unavailable("database")
    })?;

    Ok(Json(
        rows.into_iter()
            .map(
                |(id, display_name, role, added_at, storage_limit_bytes, used_bytes, folders)| {
                    MemberView {
                        user_id: id.to_string(),
                        display_name,
                        // Anything unknown is shown as the least it could be.
                        role: LibraryRole::parse(&role)
                            .unwrap_or(LibraryRole::Viewer)
                            .as_str(),
                        added_at: rfc3339(added_at),
                        is_you: id == user.as_uuid(),
                        storage_limit_bytes,
                        used_bytes,
                        folders: folders.map(|folders| folders.0),
                    }
                },
            )
            .collect(),
    ))
}

/// `DELETE /api/v1/libraries/{library}/members/{user}`
pub async fn remove_member(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Path((library, member)): Path<(String, String)>,
) -> Result<StatusCode, ApiError> {
    let library = parse_library(&library)?;
    require_owner(&state, user, library).await?;

    let member = uuid::Uuid::parse_str(&member).map_err(|_| ApiError::not_found())?;

    let failed = |error: sqlx::Error| {
        tracing::warn!(error = %error, "member removal failed");
        ApiError::dependency_unavailable("database")
    };

    // Ending the membership ends everything that stood in for it, in the
    // same transaction: a removed member's account survives, and the
    // links, screens and half-finished uploads they set up do not ask
    // for a session. Left alone, a shared link kept serving, a TV they
    // approved kept reading every photo, and they could sign back in and
    // finish writing an upload into the library.
    let mut transaction = state.db().begin().await.map_err(failed)?;

    // The owner cannot be removed — the domain says so, and the query
    // says so too, so neither layer alone can be talked out of it.
    let removed = sqlx::query(
        "DELETE FROM library_members
         WHERE library_id = $1 AND user_id = $2 AND role <> 'owner'",
    )
    .bind(library.as_uuid())
    .bind(member)
    .execute(&mut *transaction)
    .await
    .map_err(failed)?
    .rows_affected();

    if removed == 0 {
        return Err(ApiError::not_found());
    }

    end_what_they_set_up(&mut transaction, library, member)
        .await
        .map_err(failed)?;

    transaction.commit().await.map_err(failed)?;

    // Access ends now, not when their session happens to expire.
    if let Err(error) =
        homecloud_auth::session::revoke_all_for_user(state.db(), UserId::from_uuid(member)).await
    {
        tracing::warn!(error = %error, "could not end the removed member's sessions");
    }

    tracing::info!("a member was removed from a library");

    Ok(StatusCode::NO_CONTENT)
}

/// Ends the links, screens and unfinished uploads one person set up.
async fn end_what_they_set_up(
    transaction: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    library: LibraryId,
    member: uuid::Uuid,
) -> Result<(), sqlx::Error> {
    for statement in [
        "UPDATE shares SET revoked_at = now()
         WHERE library_id = $1 AND created_by = $2 AND revoked_at IS NULL",
        "UPDATE upload_requests SET revoked_at = now()
         WHERE library_id = $1 AND created_by = $2 AND revoked_at IS NULL",
        "UPDATE tv_devices SET revoked_at = now()
         WHERE library_id = $1 AND approved_by = $2 AND revoked_at IS NULL",
        // Expired rather than deleted, so the sweep that removes an
        // abandoned upload's staged bytes removes these too.
        "UPDATE upload_sessions SET expires_at = now()
         WHERE library_id = $1 AND created_by = $2 AND completed_at IS NULL",
    ] {
        sqlx::query(statement)
            .bind(library.as_uuid())
            .bind(member)
            .execute(&mut **transaction)
            .await?;
    }
    Ok(())
}

#[derive(Debug, Deserialize)]
pub struct UpdateMemberRequest {
    /// `member` or `viewer`.
    pub role: String,
    /// `null` for no limit. Always sent, so that leaving it out by
    /// mistake cannot lift one.
    #[serde(deserialize_with = "Option::deserialize")]
    pub storage_limit_bytes: Option<i64>,
}

/// `PUT /api/v1/libraries/{library}/members/{user}` — what someone may do,
/// and how much they may store.
pub async fn update_member(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Path((library, member)): Path<(String, String)>,
    Json(request): Json<UpdateMemberRequest>,
) -> Result<StatusCode, ApiError> {
    let library = parse_library(&library)?;
    require_owner(&state, user, library).await?;
    let member = uuid::Uuid::parse_str(&member).map_err(|_| ApiError::not_found())?;
    let role = grantable(&request.role)?;
    if request.storage_limit_bytes.is_some_and(|bytes| bytes < 0) {
        return Err(ApiError::bad_request("A storage limit cannot be negative."));
    }

    let failed = |error: sqlx::Error| {
        tracing::warn!(error = %error, "member update failed");
        ApiError::dependency_unavailable("database")
    };
    let mut transaction = state.db().begin().await.map_err(failed)?;
    let updated = sqlx::query(
        "UPDATE library_members SET role = $3, storage_limit_bytes = $4
         WHERE library_id = $1 AND user_id = $2 AND role <> 'owner'",
    )
    .bind(library.as_uuid())
    .bind(member)
    .bind(role.as_str())
    .bind(request.storage_limit_bytes)
    .execute(&mut *transaction)
    .await
    .map_err(failed)?
    .rows_affected();
    if updated == 0 {
        return Err(ApiError::not_found());
    }
    // Someone who may not let others in must not go on doing so through
    // a link made when they could.
    if !role.can_change() {
        end_what_they_set_up(&mut transaction, library, member)
            .await
            .map_err(failed)?;
    }
    transaction.commit().await.map_err(failed)?;

    tracing::info!(role = role.as_str(), "a member's access was changed");
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize)]
pub struct MemberFoldersRequest {
    /// Ids of the folders someone can see; `null` for the whole library.
    /// Always sent, so that leaving it out by mistake opens nothing.
    #[serde(deserialize_with = "Option::deserialize")]
    pub folders: Option<Vec<String>>,
}

/// `PUT /api/v1/libraries/{library}/members/{user}/folders`
pub async fn update_member_folders(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Path((library, member)): Path<(String, String)>,
    Json(request): Json<MemberFoldersRequest>,
) -> Result<StatusCode, ApiError> {
    let library = parse_library(&library)?;
    require_owner(&state, user, library).await?;
    let member = uuid::Uuid::parse_str(&member).map_err(|_| ApiError::not_found())?;
    let folders = existing_folders(&state, library, request.folders).await?;

    let failed = |error: sqlx::Error| {
        tracing::warn!(error = %error, "member folder update failed");
        ApiError::dependency_unavailable("database")
    };
    let mut transaction = state.db().begin().await.map_err(failed)?;
    // Locked, so of two changes at once one is made after the other.
    let had_whole: bool = sqlx::query_scalar(
        "SELECT whole_library FROM library_members
         WHERE library_id = $1 AND user_id = $2 AND role <> 'owner' FOR UPDATE",
    )
    .bind(library.as_uuid())
    .bind(member)
    .fetch_optional(&mut *transaction)
    .await
    .map_err(failed)?
    .ok_or_else(ApiError::not_found)?;

    sqlx::query(
        "UPDATE library_members SET whole_library = $3 WHERE library_id = $1 AND user_id = $2",
    )
    .bind(library.as_uuid())
    .bind(member)
    .bind(folders.is_none())
    .execute(&mut *transaction)
    .await
    .map_err(failed)?;
    let removed: Vec<uuid::Uuid> = sqlx::query_scalar(
        "DELETE FROM member_folders WHERE library_id = $1 AND user_id = $2 RETURNING folder_id",
    )
    .bind(library.as_uuid())
    .bind(member)
    .fetch_all(&mut *transaction)
    .await
    .map_err(failed)?;
    if let Some(folders) = &folders {
        sqlx::query(
            "INSERT INTO member_folders (library_id, user_id, folder_id)
             SELECT $1, $2, unnest($3::uuid[])",
        )
        .bind(library.as_uuid())
        .bind(member)
        .bind(folders)
        .execute(&mut *transaction)
        .await
        .map_err(failed)?;

        // Someone who can see less than before must not go on showing it
        // to others through a link or a screen they set up when they could.
        if had_whole || removed.iter().any(|folder| !folders.contains(folder)) {
            end_what_they_set_up(&mut transaction, library, member)
                .await
                .map_err(failed)?;
        }
    }
    transaction.commit().await.map_err(failed)?;

    tracing::info!(
        whole = folders.is_none(),
        "what a member can see was changed"
    );
    Ok(StatusCode::NO_CONTENT)
}

/// Most folders one person may be given. Past this, give them a folder
/// that holds them.
const MAX_FOLDERS: usize = 100;

/// Checks a choice of folders: some, each a folder in this library now.
async fn existing_folders(
    state: &AppState,
    library: LibraryId,
    asked: Option<Vec<String>>,
) -> Result<Option<Vec<uuid::Uuid>>, ApiError> {
    let Some(asked) = asked else {
        return Ok(None);
    };
    if asked.is_empty() || asked.len() > MAX_FOLDERS {
        return Err(ApiError::bad_request(format!(
            "Choose between 1 and {MAX_FOLDERS} folders."
        )));
    }
    let mut ids = asked
        .iter()
        .map(|id| uuid::Uuid::parse_str(id).map_err(|_| ApiError::not_found()))
        .collect::<Result<Vec<_>, _>>()?;
    ids.sort_unstable();
    ids.dedup();
    let found: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM items
         WHERE library_id = $1 AND id = ANY($2) AND kind = 'folder'
           AND trashed_at IS NULL AND missing_since IS NULL",
    )
    .bind(library.as_uuid())
    .bind(&ids)
    .fetch_one(state.db())
    .await
    .map_err(|error| {
        tracing::warn!(error = %error, "folder lookup failed");
        ApiError::dependency_unavailable("database")
    })?;
    if found != ids.len() as i64 {
        return Err(ApiError::bad_request(
            "One of those folders is not there any more. Choose again.",
        ));
    }
    Ok(Some(ids))
}

/// A role the owner may give someone.
fn grantable(raw: &str) -> Result<LibraryRole, ApiError> {
    match LibraryRole::parse(raw) {
        Ok(role @ (LibraryRole::Member | LibraryRole::Viewer)) => Ok(role),
        _ => Err(ApiError::bad_request("Choose member or viewer.")),
    }
}

#[derive(Debug, Deserialize)]
pub struct CreateInvitationRequest {
    /// `member`, which is also what leaving it out means, or `viewer`.
    pub role: Option<String>,
    /// Ids of the only folders they will see. Left out for all of them.
    pub folders: Option<Vec<String>>,
    pub expires_in_days: Option<i64>,
}

#[derive(Debug, Serialize)]
pub struct InvitationView {
    pub id: String,
    pub library_name: String,
    pub invited_by: String,
    pub created_at: String,
    pub expires_at: String,
    /// Only on the response that creates it; the token is not stored.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub token: Option<String>,
    /// The only folders it opens; absent for the whole library.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub folders: Option<Vec<FolderView>>,
}

/// `POST /api/v1/libraries/{library}/invitations`
pub async fn create_invitation(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Path(library): Path<String>,
    Json(request): Json<CreateInvitationRequest>,
) -> Result<Json<InvitationView>, ApiError> {
    let library = parse_library(&library)?;
    require_owner(&state, user, library).await?;

    let days = request.expires_in_days.unwrap_or(DEFAULT_EXPIRY_DAYS);
    if !(1..=MAX_EXPIRY_DAYS).contains(&days) {
        return Err(ApiError::bad_request(format!(
            "Choose an expiry between 1 and {MAX_EXPIRY_DAYS} days."
        )));
    }

    let role = grantable(request.role.as_deref().unwrap_or("member"))?;
    let folders = existing_folders(&state, library, request.folders).await?;

    let token = Token::generate().map_err(|_| {
        tracing::error!("no entropy available for an invitation token");
        ApiError::internal()
    })?;
    let expires_at = OffsetDateTime::now_utc() + Duration::days(days);

    // One statement, so there is never an invitation without its limits.
    let row: (uuid::Uuid, OffsetDateTime, String, String) = sqlx::query_as(
        "WITH inserted AS (
             INSERT INTO invitations
                 (library_id, created_by, token_hash, role, expires_at, whole_library)
             VALUES ($1, $2, $3, $5, $4, $6::uuid[] IS NULL)
             RETURNING id, created_at, library_id, created_by
         ), folders AS (
             INSERT INTO invitation_folders (invitation_id, folder_id)
             SELECT inserted.id, folder FROM inserted, unnest($6::uuid[]) AS folder
         )
         SELECT inserted.id, inserted.created_at, l.name, u.display_name
         FROM inserted
         JOIN libraries l ON l.id = inserted.library_id
         JOIN users u ON u.id = inserted.created_by",
    )
    .bind(library.as_uuid())
    .bind(user.as_uuid())
    .bind(token::hash(token.expose()))
    .bind(expires_at)
    .bind(role.as_str())
    .bind(&folders)
    .fetch_one(state.db())
    .await
    .map_err(|error| {
        tracing::error!(error = %error, "invitation creation failed");
        ApiError::internal()
    })?;

    tracing::info!("an invitation was created");

    Ok(Json(InvitationView {
        id: row.0.to_string(),
        library_name: row.2,
        invited_by: row.3,
        created_at: rfc3339(row.1),
        expires_at: rfc3339(expires_at),
        token: Some(token.expose().to_owned()),
        folders: None,
    }))
}

/// `GET /api/v1/libraries/{library}/invitations` — pending invitations.
pub async fn list_invitations(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Path(library): Path<String>,
) -> Result<Json<Vec<InvitationView>>, ApiError> {
    let library = parse_library(&library)?;
    require_owner(&state, user, library).await?;

    type Row = (
        uuid::Uuid,
        OffsetDateTime,
        OffsetDateTime,
        String,
        String,
        Option<sqlx::types::Json<Vec<FolderView>>>,
    );
    let rows: Vec<Row> = sqlx::query_as(&format!(
        "SELECT i.id, i.created_at, i.expires_at, l.name, u.display_name,
                CASE WHEN NOT i.whole_library THEN {} END
         FROM invitations i
         JOIN libraries l ON l.id = i.library_id
         JOIN users u ON u.id = i.created_by
         WHERE i.library_id = $1
           AND i.accepted_at IS NULL
           AND i.revoked_at IS NULL
           AND i.expires_at > now()
         ORDER BY i.created_at DESC",
        folders_sql("SELECT folder_id FROM invitation_folders g WHERE g.invitation_id = i.id")
    ))
    .bind(library.as_uuid())
    .fetch_all(state.db())
    .await
    .map_err(|error| {
        tracing::warn!(error = %error, "invitation listing failed");
        ApiError::dependency_unavailable("database")
    })?;

    Ok(Json(
        rows.into_iter()
            .map(
                |(id, created_at, expires_at, library_name, invited_by, folders)| InvitationView {
                    id: id.to_string(),
                    library_name,
                    invited_by,
                    created_at: rfc3339(created_at),
                    expires_at: rfc3339(expires_at),
                    token: None,
                    folders: folders.map(|folders| folders.0),
                },
            )
            .collect(),
    ))
}

/// `DELETE /api/v1/invitations/{invitation}`
pub async fn revoke_invitation(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Path(invitation): Path<String>,
) -> Result<StatusCode, ApiError> {
    let invitation = uuid::Uuid::parse_str(&invitation).map_err(|_| ApiError::not_found())?;

    let revoked = sqlx::query(
        "UPDATE invitations i
         SET revoked_at = now()
         WHERE i.id = $1
           AND i.revoked_at IS NULL
           AND EXISTS (
               SELECT 1 FROM library_members m
               WHERE m.library_id = i.library_id
                 AND m.user_id = $2
                 AND m.role = 'owner'
           )",
    )
    .bind(invitation)
    .bind(user.as_uuid())
    .execute(state.db())
    .await
    .map_err(|error| {
        tracing::warn!(error = %error, "invitation revocation failed");
        ApiError::dependency_unavailable("database")
    })?
    .rows_affected();

    if revoked == 0 {
        return Err(ApiError::not_found());
    }

    Ok(StatusCode::NO_CONTENT)
}

// --- Accepting an invitation. No session required. ---

#[derive(Debug, Serialize)]
pub struct InvitationPreview {
    pub library_name: String,
    pub invited_by: String,
    pub expires_at: String,
}

/// `GET /api/v1/invitations/{token}`
///
/// Tells someone holding an invitation what it is for, and nothing else:
/// a library name and who sent it. No file names, no member list, no id.
pub async fn preview_invitation(
    State(state): State<AppState>,
    Path(token): Path<String>,
) -> Result<Json<InvitationPreview>, ApiError> {
    let (_, library_name, invited_by, expires_at) = load_open_invitation(&state, &token).await?;

    Ok(Json(InvitationPreview {
        library_name,
        invited_by,
        expires_at: rfc3339(expires_at),
    }))
}

#[derive(Debug, Deserialize)]
pub struct AcceptInvitationRequest {
    /// Supplied when the person does not have an account yet.
    pub display_name: Option<String>,
    pub password: Option<String>,
}

/// `POST /api/v1/invitations/{token}/accept`
///
/// Creates an account when one is needed, adds the membership, and signs
/// the person in. The whole thing is one transaction so a half-accepted
/// invitation cannot exist.
pub async fn accept_invitation(
    State(state): State<AppState>,
    parts: axum::http::request::Parts,
    Path(token): Path<String>,
    Json(request): Json<AcceptInvitationRequest>,
) -> Result<axum::response::Response, ApiError> {
    let (invitation, _, _, _) = load_open_invitation(&state, &token).await?;

    // Someone already signed in accepts as themselves; anyone else has
    // to create the account the invitation is for.
    let existing = auth::current_user(&state, &parts).await;

    // Hashed before the transaction opens: it takes a while on purpose.
    let account = if existing.is_none() {
        Some(new_account(&request).await?)
    } else {
        None
    };

    // The account, the claim and the membership together. The account used
    // to be made first, so an invitation withdrawn at that moment left
    // someone with a name and password and nothing to open.
    let mut tx = state.db().begin().await.map_err(|error| {
        tracing::error!(error = %error, "could not begin the acceptance transaction");
        ApiError::internal()
    })?;

    let (user, display_name) = match existing {
        Some(user) => {
            let display_name: String =
                sqlx::query_scalar("SELECT display_name FROM users WHERE id = $1")
                    .bind(user.as_uuid())
                    .fetch_one(&mut *tx)
                    .await
                    .map_err(|error| {
                        tracing::warn!(error = %error, "user lookup failed");
                        ApiError::dependency_unavailable("database")
                    })?;

            (user, display_name)
        }
        None => {
            let (display_name, password_hash) = account.ok_or_else(ApiError::internal)?;

            let created: uuid::Uuid = sqlx::query_scalar(
                "INSERT INTO users (display_name, password_hash) VALUES ($1, $2) RETURNING id",
            )
            .bind(&display_name)
            .bind(&password_hash)
            .fetch_one(&mut *tx)
            .await
            .map_err(|error| {
                if auth::is_unique_violation(&error) {
                    ApiError::conflict("An account with that name already exists.")
                } else {
                    tracing::error!(error = %error, "account creation failed");
                    ApiError::internal()
                }
            })?;

            (UserId::from_uuid(created), display_name)
        }
    };

    let claimed: Option<(uuid::Uuid, String, bool)> = sqlx::query_as(
        "UPDATE invitations
         SET accepted_at = now(), accepted_by = $2
         WHERE id = $1 AND accepted_at IS NULL AND revoked_at IS NULL AND expires_at > now()
         RETURNING library_id, role, whole_library",
    )
    .bind(invitation)
    .bind(user.as_uuid())
    .fetch_optional(&mut *tx)
    .await
    .map_err(|error| {
        tracing::error!(error = %error, "invitation claim failed");
        ApiError::internal()
    })?;

    let Some((library, role, whole)) = claimed else {
        return Err(ApiError::not_found());
    };

    // Someone who is a member already keeps exactly what they had.
    sqlx::query(
        "WITH joined AS (
             INSERT INTO library_members (library_id, user_id, role, whole_library)
             VALUES ($1, $2, $3, $4)
             ON CONFLICT (library_id, user_id) DO NOTHING
             RETURNING library_id, user_id
         )
         INSERT INTO member_folders (library_id, user_id, folder_id)
         SELECT joined.library_id, joined.user_id, g.folder_id
         FROM joined, invitation_folders g WHERE g.invitation_id = $5",
    )
    .bind(library)
    .bind(user.as_uuid())
    .bind(role)
    .bind(whole)
    .bind(invitation)
    .execute(&mut *tx)
    .await
    .map_err(|error| {
        tracing::error!(error = %error, "membership creation failed");
        ApiError::internal()
    })?;

    tx.commit().await.map_err(|error| {
        tracing::error!(error = %error, "could not commit the acceptance");
        ApiError::internal()
    })?;

    tracing::info!("an invitation was accepted");

    auth::issue_session(&state, user, display_name).await
}

/// The name and password hash of the account someone is asking for.
async fn new_account(request: &AcceptInvitationRequest) -> Result<(String, String), ApiError> {
    let display_name = request
        .display_name
        .as_deref()
        .map(str::trim)
        .filter(|name| !name.is_empty() && name.chars().count() <= 64)
        .ok_or_else(|| ApiError::bad_request("Enter a name of 1 to 64 characters."))?
        .to_owned();
    let password = request
        .password
        .clone()
        .ok_or_else(|| ApiError::bad_request("Choose a password."))?;

    homecloud_auth::password::check_policy(&password)
        .map_err(|error| ApiError::bad_request(error.to_string()))?;
    let password_hash = homecloud_auth::hash_password(password)
        .await
        .map_err(|_| ApiError::internal())?;

    Ok((display_name, password_hash))
}

/// Loads an invitation that is still open, or reports "not found".
///
/// Unknown, expired, revoked, and already-accepted all look the same: a
/// visitor must not learn that an invitation once existed.
async fn load_open_invitation(
    state: &AppState,
    token: &str,
) -> Result<(uuid::Uuid, String, String, OffsetDateTime), ApiError> {
    if !token::is_plausible(token) {
        return Err(ApiError::not_found());
    }

    let row: Option<(uuid::Uuid, String, String, OffsetDateTime)> = sqlx::query_as(
        "SELECT i.id, l.name, u.display_name, i.expires_at
         FROM invitations i
         JOIN libraries l ON l.id = i.library_id
         JOIN users u ON u.id = i.created_by
         WHERE i.token_hash = $1
           AND i.accepted_at IS NULL
           AND i.revoked_at IS NULL
           AND i.expires_at > now()",
    )
    .bind(token::hash(token))
    .fetch_optional(state.db())
    .await
    .map_err(|error| {
        tracing::warn!(error = %error, "invitation lookup failed");
        ApiError::dependency_unavailable("database")
    })?;

    row.ok_or_else(ApiError::not_found)
}
