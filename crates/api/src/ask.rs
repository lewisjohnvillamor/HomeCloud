//! Ask your library: a question, read by the owner's own remote model,
//! answered by HomeCloud's own search (ADR 0008).
//!
//! The model sees the question and today's date, nothing else. It returns
//! filters; this server runs them against its catalogue. So every result
//! is a real file, every fact shown about it comes from the catalogue,
//! and what the model understood is returned alongside so a wrong reading
//! is visible rather than silently trusted.

use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use axum::extract::{Path, State};
use axum::Json;
use homecloud_ai::remote::{Interpretation, KindFilter, RemoteError, MAX_QUESTION_CHARS};
use homecloud_domain::identity::UserId;
use serde::{Deserialize, Serialize};

use crate::app::AppState;
use crate::auth::CurrentUser;
use crate::error::{ApiError, ErrorCode};
use crate::library::{authorize, parse_library, result_views};
use crate::view::SearchResultView;

/// Results returned for one question.
const RESULT_LIMIT: i64 = 60;

/// Questions one person may ask in [`ASK_WINDOW`]. Every one is paid for
/// by the owner's key, and any member can ask once the owner says yes.
const ASKS_PER_WINDOW: usize = 30;
const ASK_WINDOW: Duration = Duration::from_secs(10 * 60);
/// Most people tracked at once, so the map stays bounded.
const MAX_TRACKED: usize = 4096;

#[derive(Debug, Deserialize)]
pub struct AskRequest {
    pub question: String,
    /// The date where the person is, so "yesterday" is theirs.
    pub today: Option<String>,
}

/// What was understood, in the words the interface shows.
#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct UnderstoodView {
    pub words: String,
    pub kind: KindFilter,
    /// `YYYY-MM-DD`, inclusive.
    pub from: Option<String>,
    pub to: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct AskResponse {
    pub understood: UnderstoodView,
    pub results: Vec<SearchResultView>,
}

/// `POST /api/v1/libraries/{library}/ask`
pub async fn ask(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Path(library): Path<String>,
    Json(request): Json<AskRequest>,
) -> Result<Json<AskResponse>, ApiError> {
    let library = parse_library(&library)?;
    let access = authorize(&state, user, library).await?;

    let question = request.question.trim();
    if question.is_empty() {
        return Err(ApiError::bad_request("Type a question first."));
    }
    if question.chars().count() > MAX_QUESTION_CHARS {
        return Err(ApiError::bad_request(format!(
            "Ask in at most {MAX_QUESTION_CHARS} characters."
        )));
    }

    let choices = crate::ai::choices_of(state.db(), library).await?;
    let reader = match state.remote() {
        Some(reader) if choices.ask_remote => reader,
        _ => {
            return Err(ApiError::conflict(
                "Asking is turned off for this library. Use ordinary search instead.",
            ))
        }
    };

    state.ask_limiter().allow(user)?;

    let today = crate::library::today(request.today.as_deref()).date();
    let started = Instant::now();
    let interpretation = reader.interpret(question, today).await.map_err(|error| {
        // The outcome and timing, never the question or the reply.
        tracing::warn!(
            provider = reader.provider().label(),
            error = %error,
            elapsed_ms = started.elapsed().as_millis() as u64,
            "a question could not be read by the remote model"
        );
        unavailable(&error)
    })?;
    tracing::info!(
        provider = reader.provider().label(),
        elapsed_ms = started.elapsed().as_millis() as u64,
        "a question was read by the remote model"
    );

    let hits = homecloud_search::query::search_filtered(
        state.db(),
        library,
        &access.reach,
        &interpretation.words,
        &filters(&interpretation),
        RESULT_LIMIT,
    )
    .await
    .map_err(|error| {
        tracing::warn!(error = %error, "search for a question failed");
        ApiError::dependency_unavailable("database")
    })?;

    Ok(Json(AskResponse {
        understood: understood(&interpretation),
        results: result_views(&state, library, &hits).await?,
    }))
}

fn filters(interpretation: &Interpretation) -> homecloud_search::Filters {
    use homecloud_search::KindFilter as Kind;

    homecloud_search::Filters {
        kind: match interpretation.kind {
            KindFilter::Any => None,
            KindFilter::Photos => Some(Kind::Photos),
            KindFilter::Videos => Some(Kind::Videos),
            KindFilter::Documents => Some(Kind::Documents),
        },
        // Whole days in UTC. A photo taken late on the last evening in a
        // time zone far from UTC can fall a day outside; the dates shown
        // let a person see and widen the range.
        from: interpretation.from.map(|day| day.midnight().assume_utc()),
        until: interpretation
            .to
            .and_then(|day| day.next_day())
            .map(|day| day.midnight().assume_utc()),
    }
}

fn understood(interpretation: &Interpretation) -> UnderstoodView {
    UnderstoodView {
        words: interpretation.words.clone(),
        kind: interpretation.kind,
        from: interpretation.from.map(|day| day.to_string()),
        to: interpretation.to.map(|day| day.to_string()),
    }
}

/// A failure the person can act on, always with the way around it.
fn unavailable(error: &RemoteError) -> ApiError {
    let reason = match error {
        RemoteError::KeyRejected => "The remote model did not accept this server's key.",
        RemoteError::RateLimited => "The remote model is limiting requests right now.",
        RemoteError::Declined => "The remote model declined this question.",
        RemoteError::Unreachable => "The remote model could not be reached.",
        RemoteError::Failed(_) | RemoteError::Malformed => {
            "The remote model's answer could not be used."
        }
    };
    ApiError::new(
        ErrorCode::DependencyUnavailable,
        format!("{reason} Use ordinary search instead, or try again later."),
    )
}

/// A sliding window of questions per person.
#[derive(Debug, Default)]
pub struct AskLimiter {
    asked: Mutex<HashMap<UserId, VecDeque<Instant>>>,
}

impl AskLimiter {
    pub fn new() -> Self {
        Self::default()
    }

    fn allow(&self, user: UserId) -> Result<(), ApiError> {
        let now = Instant::now();
        let mut asked = self
            .asked
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());

        if asked.len() >= MAX_TRACKED && !asked.contains_key(&user) {
            asked.retain(|_, times| {
                times
                    .back()
                    .is_some_and(|last| now.duration_since(*last) < ASK_WINDOW)
            });
        }

        let times = asked.entry(user).or_default();
        while times
            .front()
            .is_some_and(|first| now.duration_since(*first) >= ASK_WINDOW)
        {
            times.pop_front();
        }
        if times.len() >= ASKS_PER_WINDOW {
            let retry = times
                .front()
                .map(|first| ASK_WINDOW.saturating_sub(now.duration_since(*first)))
                .unwrap_or(ASK_WINDOW);
            return Err(ApiError::too_many_requests(retry));
        }
        times.push_back(now);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::{date, datetime};

    #[test]
    fn the_last_day_is_included_whole() {
        let filters = filters(&Interpretation {
            words: "dog".into(),
            kind: KindFilter::Photos,
            from: Some(date!(2026 - 06 - 01)),
            to: Some(date!(2026 - 08 - 31)),
        });
        assert_eq!(filters.from, Some(datetime!(2026-06-01 0:00 UTC)));
        assert_eq!(filters.until, Some(datetime!(2026-09-01 0:00 UTC)));
        assert_eq!(filters.kind, Some(homecloud_search::KindFilter::Photos));
    }

    #[test]
    fn one_person_cannot_spend_the_owners_key_without_limit() {
        let limiter = AskLimiter::new();
        let user = UserId::from_uuid(uuid::Uuid::new_v4());
        for _ in 0..ASKS_PER_WINDOW {
            assert!(limiter.allow(user).is_ok());
        }
        assert!(limiter.allow(user).is_err());

        let someone_else = UserId::from_uuid(uuid::Uuid::new_v4());
        assert!(limiter.allow(someone_else).is_ok());
    }
}
