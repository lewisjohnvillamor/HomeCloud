//! Device passwords: how something other than a browser signs in.

use axum::extract::{Path, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::Json;
use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use homecloud_auth::token::{self, Token};
use homecloud_domain::identity::UserId;
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

use crate::app::AppState;
use crate::auth::CurrentUser;
use crate::error::ApiError;

/// Connected devices one person may have.
const MAX_DEVICES: i64 = 50;
const MAX_NAME: usize = 64;

#[derive(Debug, Deserialize)]
pub struct CreateDeviceRequest {
    pub name: String,
}

#[derive(Debug, Serialize)]
pub struct DevicePasswordView {
    pub id: String,
    pub name: String,
    pub created_at: String,
    pub last_used_at: Option<String>,
    /// Only in the response that creates it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub password: Option<String>,
}

fn rfc3339(value: OffsetDateTime) -> String {
    value
        .format(&time::format_description::well_known::Rfc3339)
        .unwrap_or_default()
}

fn unavailable(error: sqlx::Error) -> ApiError {
    tracing::warn!(error = %error, "device password query failed");
    ApiError::dependency_unavailable("database")
}

/// `POST /api/v1/auth/devices`
pub async fn create(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Json(request): Json<CreateDeviceRequest>,
) -> Result<Json<DevicePasswordView>, ApiError> {
    let name: String = request.name.trim().chars().take(MAX_NAME).collect();
    if name.is_empty() {
        return Err(ApiError::bad_request(
            "Name the device, so you can tell it apart later.",
        ));
    }

    let password = Token::generate().map_err(|_| {
        tracing::error!("no entropy available for a device password");
        ApiError::internal()
    })?;

    let row: Option<(uuid::Uuid, OffsetDateTime)> = sqlx::query_as(
        "INSERT INTO device_passwords (user_id, name, token_hash)
         SELECT $1, $2, $3
         WHERE (SELECT count(*) FROM device_passwords WHERE user_id = $1) < $4
         RETURNING id, created_at",
    )
    .bind(user.as_uuid())
    .bind(&name)
    .bind(token::hash(password.expose()))
    .bind(MAX_DEVICES)
    .fetch_optional(state.db())
    .await
    .map_err(unavailable)?;
    let Some((id, created_at)) = row else {
        return Err(ApiError::conflict(
            "You have as many devices connected as this server allows. Disconnect one first.",
        ));
    };

    tracing::info!("a device password was created");

    Ok(Json(DevicePasswordView {
        id: id.to_string(),
        name,
        created_at: rfc3339(created_at),
        last_used_at: None,
        password: Some(password.expose().to_owned()),
    }))
}

/// `GET /api/v1/auth/devices`
pub async fn list(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
) -> Result<Json<Vec<DevicePasswordView>>, ApiError> {
    let rows: Vec<(uuid::Uuid, String, OffsetDateTime, Option<OffsetDateTime>)> = sqlx::query_as(
        "SELECT id, name, created_at, last_used_at FROM device_passwords
         WHERE user_id = $1 ORDER BY created_at DESC",
    )
    .bind(user.as_uuid())
    .fetch_all(state.db())
    .await
    .map_err(unavailable)?;

    Ok(Json(
        rows.into_iter()
            .map(|(id, name, created_at, last_used_at)| DevicePasswordView {
                id: id.to_string(),
                name,
                created_at: rfc3339(created_at),
                last_used_at: last_used_at.map(rfc3339),
                password: None,
            })
            .collect(),
    ))
}

/// `DELETE /api/v1/auth/devices/{device}` — takes effect on that
/// device's next request.
pub async fn revoke(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Path(device): Path<String>,
) -> Result<StatusCode, ApiError> {
    let device = uuid::Uuid::parse_str(&device).map_err(|_| ApiError::not_found())?;
    let removed = sqlx::query("DELETE FROM device_passwords WHERE id = $1 AND user_id = $2")
        .bind(device)
        .bind(user.as_uuid())
        .execute(state.db())
        .await
        .map_err(unavailable)?
        .rows_affected();

    if removed == 0 {
        return Err(ApiError::not_found());
    }
    Ok(StatusCode::NO_CONTENT)
}

/// Disconnects everything a person had connected.
pub async fn revoke_all(state: &AppState, user: UserId) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM device_passwords WHERE user_id = $1")
        .bind(user.as_uuid())
        .execute(state.db())
        .await
        .map(|_| ())
}

/// Who a request's Basic credentials belong to, if anyone.
///
/// The password alone identifies the account: it is a 256-bit token, so
/// there is nothing to guess and nothing to throttle. The name has to
/// match as well, so a file manager never shows one person's name over
/// another's files.
pub async fn authenticate(
    state: &AppState,
    headers: &HeaderMap,
) -> Result<Option<UserId>, ApiError> {
    let Some((name, password)) = basic(headers) else {
        return Ok(None);
    };
    if !token::is_plausible(&password) {
        return Ok(None);
    }

    let row: Option<(uuid::Uuid, uuid::Uuid, bool)> = sqlx::query_as(
        "SELECT d.id, d.user_id,
                d.last_used_at IS NULL OR d.last_used_at < now() - interval '1 hour'
         FROM device_passwords d JOIN users u ON u.id = d.user_id
         WHERE d.token_hash = $1 AND lower(u.display_name) = lower($2)",
    )
    .bind(token::hash(&password))
    .bind(name.trim())
    .fetch_optional(state.db())
    .await
    .map_err(unavailable)?;

    let Some((device, user, stale)) = row else {
        return Ok(None);
    };

    // Hourly is enough to tell a device in use from a forgotten one, and
    // opening one folder makes hundreds of requests.
    if stale {
        if let Err(error) =
            sqlx::query("UPDATE device_passwords SET last_used_at = now() WHERE id = $1")
                .bind(device)
                .execute(state.db())
                .await
        {
            tracing::debug!(error = %error, "could not note a device's use");
        }
    }

    Ok(Some(UserId::from_uuid(user)))
}

fn basic(headers: &HeaderMap) -> Option<(String, String)> {
    let value = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    let (scheme, encoded) = value.split_once(' ')?;
    if !scheme.eq_ignore_ascii_case("basic") {
        return None;
    }
    let decoded = String::from_utf8(STANDARD.decode(encoded.trim()).ok()?).ok()?;
    let (name, password) = decoded.split_once(':')?;
    Some((name.to_owned(), password.to_owned()))
}
