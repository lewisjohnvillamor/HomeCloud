//! The private AI switch.
//!
//! Off by default and off unless someone turns it on. Two questions are
//! kept apart on purpose: what the owner asked for, and what this
//! machine can actually do. Conflating them would let the interface
//! accept a setting and quietly do nothing, which is the failure mode
//! this whole feature has to avoid.
//!
//! Only the owner changes it. Face grouping in particular is required to
//! be an explicit choice rather than something that arrives with an
//! upgrade, and the same reasoning covers the rest: enabling this
//! commits someone else's machine to work.

use axum::extract::{Path, State};
use axum::Json;
use homecloud_ai::{Capabilities, Profile};
use homecloud_domain::identity::{LibraryId, UserId};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;

use crate::app::AppState;
use crate::auth::CurrentUser;
use crate::error::ApiError;
use crate::library::{authorize, parse_library};

#[derive(Debug, Serialize)]
pub struct AiSettingsView {
    /// What the owner asked for.
    pub profile: &'static str,
    /// What this machine can do, whatever was asked for.
    pub ocr_available: bool,
    /// Whether an object model loaded, so photographs can be searched for
    /// what is in them.
    pub objects_available: bool,
    /// Which model file, by name, so an owner can see what is doing the
    /// looking. The file name only: never the path on the server.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub objects_model: Option<String>,
    /// The most this deployment can honour, so the interface can say
    /// plainly that a choice will not take effect yet.
    pub supported_profile: &'static str,
    /// How many files are waiting to be read, so enabling this is not a
    /// silent commitment of somebody's evening.
    pub pending_items: i64,
    /// How many photographs are waiting to be looked at for what is in
    /// them. Zero unless photo understanding is chosen and available.
    pub objects_pending: i64,
    /// Whether the operator configured a remote model for asking.
    pub remote_available: bool,
    /// Whether the owner said yes to sending questions to it.
    pub ask_remote: bool,
    /// Who the questions go to, so the yes is an informed one: the
    /// provider, the model and the host. Never the key.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remote_provider: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remote_model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remote_host: Option<String>,
}

/// Either setting may be changed alone.
#[derive(Debug, Deserialize)]
pub struct AiSettingsRequest {
    #[serde(default)]
    pub profile: Option<String>,
    #[serde(default)]
    pub ask_remote: Option<bool>,
}

/// What a library has said yes to.
#[derive(Debug, Clone, Copy, Default)]
pub struct AiChoices {
    pub profile: Profile,
    pub ask_remote: bool,
}

/// `GET /api/v1/libraries/{library}/ai`
pub async fn read(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Path(library): Path<String>,
) -> Result<Json<AiSettingsView>, ApiError> {
    let library = parse_library(&library)?;
    authorize(&state, user, library).await?.any();

    let choices = choices_of(state.db(), library).await?;

    Ok(Json(view(&state, library, choices).await))
}

/// `PUT /api/v1/libraries/{library}/ai`
pub async fn update(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Path(library): Path<String>,
    Json(request): Json<AiSettingsRequest>,
) -> Result<Json<AiSettingsView>, ApiError> {
    let library = parse_library(&library)?;
    require_owner(&state, user, library).await?;

    if request.profile.is_none() && request.ask_remote.is_none() {
        return Err(ApiError::bad_request("Nothing to change."));
    }
    let current = choices_of(state.db(), library).await?;
    let profile = match request.profile.as_deref() {
        None => current.profile,
        Some(raw) => Profile::parse(raw.trim())
            .ok_or_else(|| ApiError::bad_request("Choose one of: off, text, photos, people."))?,
    };
    let mut ask_remote = request.ask_remote.unwrap_or(current.ask_remote);
    if ask_remote && state.remote().is_none() {
        return Err(ApiError::conflict(
            "No remote model is configured on this server. The operator sets one up first.",
        ));
    }
    // Off means off: one switch stops everything AI, the remote half
    // included.
    if profile.is_off() && request.profile.is_some() {
        ask_remote = false;
    }

    sqlx::query(
        "INSERT INTO ai_settings (library_id, profile, ask_remote, updated_by)
         VALUES ($1, $2, $3, $4)
         ON CONFLICT (library_id)
         DO UPDATE SET profile = $2, ask_remote = $3, updated_by = $4, updated_at = now()",
    )
    .bind(library.as_uuid())
    .bind(profile.as_str())
    .bind(ask_remote)
    .bind(user.as_uuid())
    .execute(state.db())
    .await
    .map_err(|error| {
        tracing::error!(error = %error, "could not save the AI setting");
        ApiError::internal()
    })?;

    // Turning something off takes what it wrote with it. Everything AI
    // wrote is derived: dropping it costs a rescan and nothing else, and
    // leaving it behind after someone said no would be the wrong answer
    // to the only question they asked.
    // Only when the profile was what changed: flipping the asking switch
    // alone is not a request to clear anything.
    if request.profile.is_some() {
        if !profile.includes_objects() {
            let removed = forget_labels(state.db(), library).await?;
            if removed > 0 {
                tracing::info!(
                    removed,
                    "photo understanding turned off and its labels removed"
                );
            }
        }
        if profile.is_off() {
            let removed = forget_derived(state.db(), library).await?;
            tracing::info!(removed, "private AI turned off and its text removed");
        } else {
            tracing::info!(profile = profile.as_str(), "private AI turned on");
        }
    }
    if ask_remote != current.ask_remote {
        tracing::info!(ask_remote, "asking with a remote model changed");
    }

    Ok(Json(
        view(
            &state,
            library,
            AiChoices {
                profile,
                ask_remote,
            },
        )
        .await,
    ))
}

async fn view(state: &AppState, library: LibraryId, choices: AiChoices) -> AiSettingsView {
    let AiChoices {
        profile,
        ask_remote,
    } = choices;
    let remote = state.remote();
    let capabilities = Capabilities::detect(state.objects().is_some()).await;
    let objects_pending = match state.objects() {
        Some(detector) if profile.includes_objects() => {
            objects_pending_count(state.db(), library, detector.model()).await
        }
        _ => 0,
    };

    AiSettingsView {
        profile: profile.as_str(),
        ocr_available: capabilities.ocr,
        objects_available: capabilities.objects,
        objects_model: state
            .objects()
            .and_then(|detector| detector.model().split_once('#'))
            .map(|(name, _)| name.to_owned()),
        supported_profile: capabilities.supported().as_str(),
        // Text nobody can read is not waiting to be read. Without this, a
        // server with a model but no recogniser promised work it would
        // never do.
        pending_items: if capabilities.ocr {
            pending_count(state.db(), library, profile).await
        } else {
            0
        },
        objects_pending,
        remote_available: remote.is_some(),
        ask_remote: ask_remote && remote.is_some(),
        remote_provider: remote.map(|reader| reader.provider().label()),
        remote_model: remote.map(|reader| reader.model().to_owned()),
        remote_host: remote.map(|reader| reader.host()),
    }
}

/// What a library has turned on. Absent means off.
pub async fn profile_of(pool: &PgPool, library: LibraryId) -> Result<Profile, ApiError> {
    Ok(choices_of(pool, library).await?.profile)
}

/// Everything a library has said yes to. Absent means no to all of it.
pub async fn choices_of(pool: &PgPool, library: LibraryId) -> Result<AiChoices, ApiError> {
    let stored: Option<(String, bool)> =
        sqlx::query_as("SELECT profile, ask_remote FROM ai_settings WHERE library_id = $1")
            .bind(library.as_uuid())
            .fetch_optional(pool)
            .await
            .map_err(|error| {
                tracing::warn!(error = %error, "could not read the AI setting");
                ApiError::dependency_unavailable("database")
            })?;

    Ok(stored
        .map(|(profile, ask_remote)| AiChoices {
            profile: Profile::parse(&profile).unwrap_or_default(),
            ask_remote,
        })
        .unwrap_or_default())
}

/// Removes everything AI wrote for a library, leaving text read straight
/// out of files alone.
pub async fn forget_derived(pool: &PgPool, library: LibraryId) -> Result<u64, ApiError> {
    let removed = sqlx::query("DELETE FROM item_text WHERE library_id = $1 AND source = 'ocr'")
        .bind(library.as_uuid())
        .execute(pool)
        .await
        .map_err(|error| {
            tracing::error!(error = %error, "could not remove AI-derived text");
            ApiError::internal()
        })?
        .rows_affected();

    Ok(removed)
}

/// Removes every object label for a library. The photographs are not
/// touched; nothing here ever is.
pub async fn forget_labels(pool: &PgPool, library: LibraryId) -> Result<u64, ApiError> {
    let removed = sqlx::query("DELETE FROM item_objects WHERE library_id = $1")
        .bind(library.as_uuid())
        .execute(pool)
        .await
        .map_err(|error| {
            tracing::error!(error = %error, "could not remove object labels");
            ApiError::internal()
        })?
        .rows_affected();

    Ok(removed)
}

/// Photographs not yet looked at by the current model, including ones
/// changed since. Best effort, like the count below.
async fn objects_pending_count(pool: &PgPool, library: LibraryId, model: &str) -> i64 {
    sqlx::query_scalar::<_, i64>(
        "SELECT count(*) FROM items i
         LEFT JOIN item_objects o ON o.item_id = i.id
         WHERE i.library_id = $1
           AND i.kind = 'file'
           AND i.trashed_at IS NULL
           AND i.missing_since IS NULL
           AND i.content_type LIKE 'image/%'
           AND (
               o.item_id IS NULL
               OR o.model <> $2
               OR o.source_size IS DISTINCT FROM i.size_bytes
               OR o.source_modified_at IS DISTINCT FROM i.modified_at
           )",
    )
    .bind(library.as_uuid())
    .bind(model)
    .fetch_one(pool)
    .await
    .unwrap_or(0)
}

/// How much work turning this on would mean. Best effort: a number the
/// interface shows, never something a request depends on.
async fn pending_count(pool: &PgPool, library: LibraryId, profile: Profile) -> i64 {
    if !profile.includes_ocr() {
        return 0;
    }

    sqlx::query_scalar::<_, i64>(
        "SELECT count(*) FROM items i
         LEFT JOIN item_text t ON t.item_id = i.id
         WHERE i.library_id = $1
           AND i.kind = 'file'
           AND i.trashed_at IS NULL
           AND i.missing_since IS NULL
           AND i.content_type LIKE 'image/%'
           AND (t.item_id IS NULL OR t.source <> 'ocr')",
    )
    .bind(library.as_uuid())
    .fetch_one(pool)
    .await
    .unwrap_or(0)
}

/// Enabling this commits the machine to work and, for faces, to grouping
/// pictures of people. Both are the owner's call.
async fn require_owner(state: &AppState, user: UserId, library: LibraryId) -> Result<(), ApiError> {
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

    match role.as_deref() {
        Some("owner") => Ok(()),
        Some(_) => Err(ApiError::forbidden(
            "Only the library owner can turn private AI on or off.",
        )),
        None => Err(ApiError::not_found()),
    }
}
