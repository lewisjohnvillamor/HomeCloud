//! Backing the whole server up to another disk (ADR 0012).
//!
//! The copying and checking are in `homecloud-backup`. This decides when,
//! keeps a record, and lets the owner of the server see and change it.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use axum::extract::State;
use axum::Json;
use homecloud_backup::destination::{self, Destination, Place, Snapshot};
use homecloud_backup::files::{self, Backup, Checked, Copied};
use homecloud_backup::{database, BackupError, Phase, Problems, Progress};
use homecloud_domain::identity::UserId;
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::app::AppState;
use crate::auth::CurrentUser;
use crate::error::ApiError;

const LOOK_EVERY: Duration = Duration::from_secs(60);
/// A disk that was not plugged in is looked for again this often.
const TRY_AGAIN: time::Duration = time::Duration::HOUR;
/// How long the record of runs goes back.
const KEEP_RUNS_DAYS: i32 = 90;

/// The one backup that may be running.
#[derive(Debug, Default)]
pub struct Runner(Mutex<Option<Arc<Progress>>>);

impl Runner {
    fn current(&self) -> std::sync::MutexGuard<'_, Option<Arc<Progress>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Asks a running backup to stop. The next one carries on.
    pub fn stop(&self) {
        if let Some(progress) = self.current().as_ref() {
            progress.stop();
        }
    }
}

/// Clears the runner however the work ends.
struct Turn(AppState, Arc<Progress>);

impl Turn {
    fn take(state: &AppState) -> Option<Self> {
        let mut current = state.server_backup().current();
        if current.is_some() {
            return None;
        }
        let progress = Arc::new(Progress::default());
        *current = Some(progress.clone());
        Some(Self(state.clone(), progress))
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        *self.0.server_backup().current() = None;
    }
}

#[derive(Debug, Clone, sqlx::FromRow)]
struct Settings {
    enabled: bool,
    minute_utc: i32,
    keep_days: i32,
    destination: Option<Uuid>,
}

async fn settings(state: &AppState) -> Result<Settings, sqlx::Error> {
    sqlx::query_as("SELECT enabled, minute_utc, keep_days, destination FROM server_backup_settings")
        .fetch_one(state.db())
        .await
}

/// What the owner may say yes to when starting one by hand.
#[derive(Debug, Default, Clone, Copy, Deserialize)]
pub struct Answers {
    /// Most of the library being gone is right.
    #[serde(default)]
    pub accept_gone: bool,
    /// The backup that was there is not coming back; begin a new one.
    #[serde(default)]
    pub start_over: bool,
}

/// Where backups go, or why they cannot.
enum Where {
    /// The operator has not said.
    Unset,
    New(PathBuf),
    Ready(Destination),
    /// There was a backup here and now there is not: an unplugged disk.
    Missing(PathBuf),
    Unusable(String),
}

const MISSING: &str = "The backup that was here is gone. Most often the disk is not plugged in, \
                       or not mounted. Once it is, restart HomeCloud so that it sees it.";

/// Looks at the backup disk. Blocks.
fn look(parent: Option<&Path>, library: &Path, known: Option<Uuid>) -> Where {
    let Some(parent) = parent else {
        return Where::Unset;
    };
    let real = match parent.canonicalize() {
        Ok(real) => real,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound && known.is_some() => {
            return Where::Missing(parent.to_path_buf());
        }
        Err(error) => return Where::Unusable(BackupError::Destination(error).to_string()),
    };
    if real.starts_with(library) || library.starts_with(&real) {
        return Where::Unusable(
            "The backup folder and the library folder are inside one another. Choose a folder \
             somewhere else, on another disk."
                .into(),
        );
    }
    match Destination::look(&real) {
        Ok(Place::New) if known.is_some() => Where::Missing(real),
        Ok(Place::New) => Where::New(real),
        Ok(Place::Ready(found)) if Some(found.id()) == known => Where::Ready(found),
        Ok(Place::Ready(_)) => Where::Unusable(
            "The folder already holds a backup of another server, or of this one before it was \
             set up again. Restore it, or choose an empty folder."
                .into(),
        ),
        Err(error) => Where::Unusable(error.to_string()),
    }
}

async fn look_now(state: &AppState, known: Option<Uuid>) -> Where {
    let parent = state.backup_root().map(Path::to_path_buf);
    let library = state.storage_root().to_path_buf();
    // A disk that is failing can take a long time to say so.
    let look = tokio::task::spawn_blocking(move || look(parent.as_deref(), &library, known));
    match tokio::time::timeout(Duration::from_secs(10), look).await {
        Ok(Ok(place)) => place,
        _ => Where::Unusable("The backup disk does not answer.".into()),
    }
}

/// What came of one backup.
#[derive(Debug, Default)]
struct Outcome {
    copied: Copied,
    checked: Checked,
    records: u64,
    problems: Problems,
}

/// Makes one backup, if none is being made, and records how it went.
/// Returns whether it was this call that made it.
pub async fn run(state: &AppState, answers: Answers) -> Result<bool, sqlx::Error> {
    match Turn::take(state) {
        Some(turn) => run_in(turn, answers).await.map(|()| true),
        None => Ok(false),
    }
}

async fn run_in(turn: Turn, answers: Answers) -> Result<(), sqlx::Error> {
    let Turn(state, progress) = &turn;
    let run: Uuid =
        sqlx::query_scalar("INSERT INTO server_backup_runs DEFAULT VALUES RETURNING id")
            .fetch_one(state.db())
            .await?;
    tracing::info!("backing up the server");
    let outcome = back_up(state, progress, answers).await;

    match outcome {
        Ok(outcome) => {
            let state_name = if outcome.problems.count == 0 {
                "done"
            } else {
                "problems"
            };
            tracing::info!(
                files = outcome.copied.files,
                copied = outcome.copied.copied,
                checked = outcome.checked.files,
                records = outcome.records,
                problems = outcome.problems.count,
                "the server is backed up"
            );
            sqlx::query(
                "UPDATE server_backup_runs
                 SET finished_at = now(), state = $2, files = $3, bytes = $4,
                     copied_files = $5, copied_bytes = $6, gone_files = $7, left_out = $8,
                     checked_files = $9, unchecked_files = $10, records = $11,
                     problem_count = $12, problems = $13
                 WHERE id = $1",
            )
            .bind(run)
            .bind(state_name)
            .bind(count(outcome.copied.files))
            .bind(count(outcome.copied.bytes))
            .bind(count(outcome.copied.copied))
            .bind(count(outcome.copied.copied_bytes))
            .bind(count(outcome.copied.gone))
            .bind(count(outcome.copied.left_out))
            .bind(count(outcome.checked.files))
            .bind(count(outcome.checked.waiting))
            .bind(count(outcome.records))
            .bind(count(outcome.problems.count))
            .bind(&outcome.problems.first)
            .execute(state.db())
            .await?;
        }
        Err(error) => {
            // The words can hold a path of the server's, never a secret.
            tracing::warn!(error = %error, "the server could not be backed up");
            let (state_name, kind) = match &error {
                BackupError::Stopped(_) => ("interrupted", None),
                BackupError::MostlyGone { .. } => ("failed", Some("mostly_gone")),
                BackupError::NoRoom { .. } => ("failed", Some("no_room")),
                _ => ("failed", None),
            };
            sqlx::query(
                "UPDATE server_backup_runs
                 SET finished_at = now(), state = $2, error = $3, error_kind = $4
                 WHERE id = $1",
            )
            .bind(run)
            .bind(state_name)
            .bind(error.to_string())
            .bind(kind)
            .execute(state.db())
            .await?;
        }
    }
    // The last good one stays however old, to say how old it is.
    sqlx::query(
        "DELETE FROM server_backup_runs
         WHERE started_at < now() - make_interval(days => $1)
           AND id IS DISTINCT FROM (
               SELECT id FROM server_backup_runs WHERE state = 'done'
               ORDER BY started_at DESC LIMIT 1)",
    )
    .bind(KEEP_RUNS_DAYS)
    .execute(state.db())
    .await?;
    Ok(())
}

fn count(value: u64) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}

/// The library folder, as the database has it.
///
/// Every library is in one folder today. If that ever changes, a backup
/// must not quietly cover only some of them.
async fn library_root(state: &AppState) -> Result<PathBuf, BackupError> {
    let roots: Vec<Option<String>> = sqlx::query_scalar("SELECT DISTINCT root_path FROM libraries")
        .fetch_all(state.db())
        .await?;
    for root in roots.iter().flatten() {
        if Path::new(root) != state.storage_root() {
            return Err(BackupError::Unusable(format!(
                "A library is kept in {root}, outside this server's library folder, and would \
                 not be in the backup."
            )));
        }
    }
    Ok(state.storage_root().to_path_buf())
}

async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, BackupError> + Send + 'static,
) -> Result<T, BackupError> {
    tokio::task::spawn_blocking(work).await.unwrap_or_else(|_| {
        Err(BackupError::Unusable(
            "The backup stopped unexpectedly.".into(),
        ))
    })
}

async fn back_up(
    state: &AppState,
    progress: &Arc<Progress>,
    answers: Answers,
) -> Result<Outcome, BackupError> {
    let settings = settings(state).await?;
    let library = library_root(state).await?;
    let to = match look_now(state, settings.destination).await {
        Where::Ready(to) => to,
        Where::New(parent) => create(state, parent).await?,
        Where::Missing(parent) if answers.start_over => create(state, parent).await?,
        Where::Missing(_) => return Err(BackupError::Unusable(MISSING.into())),
        Where::Unset => {
            return Err(BackupError::Unusable(
                "This server has not been given a place for backups.".into(),
            ))
        }
        Where::Unusable(why) => return Err(BackupError::Unusable(why)),
    };

    let now = OffsetDateTime::now_utc();
    let name = {
        let to = to.clone();
        blocking(move || to.begin(now)).await?
    };
    let job = Arc::new(Job {
        library,
        to,
        name,
        progress: progress.clone(),
        accept_gone: answers.accept_gone,
    });

    let copying = job.clone();
    let copied = blocking(move || copying.backup().copy()).await?;

    // After the files: an album whose photo is not in the backup yet is
    // mended by the next one, and by then most of the time has passed.
    progress.enter(Phase::Records, 0);
    let options = state.db().connect_options();
    let folder = job.to.folder_of(&job.name).join(destination::DATABASE);
    let contents = database::save(&options, &folder).await?;
    let mut problems = copied.problems.clone();
    let database_checked = match database::try_out(&options, &folder, &crate::db::MIGRATOR).await {
        Ok(_) => true,
        Err(error) => {
            problems.add(format!(
                "Accounts, albums and settings were copied, but restoring them could not be \
                 tried: {error}"
            ));
            false
        }
    };

    let checking = job.clone();
    let checked = blocking(move || checking.backup().check()).await?;
    problems.absorb(checked.problems.clone());

    let snapshot = Snapshot {
        format: 1,
        name: job.name.clone(),
        files: copied.files,
        bytes: copied.bytes,
        library: job.library.to_string_lossy().into_owned(),
        schema: contents.schema,
        server: env!("CARGO_PKG_VERSION").into(),
        database_checked,
    };
    let oldest = now - time::Duration::days(i64::from(settings.keep_days));
    blocking(move || {
        job.to.finish(&snapshot)?;
        job.backup().tidy();
        if let Err(error) = job.to.prune(oldest) {
            tracing::warn!(error = %error, "old backups could not be removed");
        }
        Ok(())
    })
    .await?;

    Ok(Outcome {
        records: contents.rows(),
        copied,
        checked,
        problems,
    })
}

struct Job {
    library: PathBuf,
    to: Destination,
    name: String,
    progress: Arc<Progress>,
    accept_gone: bool,
}

impl Job {
    fn backup(&self) -> Backup<'_> {
        Backup {
            library: &self.library,
            to: &self.to,
            name: &self.name,
            progress: &self.progress,
            accept_gone: self.accept_gone,
        }
    }
}

async fn create(state: &AppState, parent: PathBuf) -> Result<Destination, BackupError> {
    let to = blocking(move || Destination::create(&parent)).await?;
    sqlx::query("UPDATE server_backup_settings SET destination = $1")
        .bind(to.id())
        .execute(state.db())
        .await?;
    Ok(to)
}

/// Whether a backup should begin, given how the last one went.
fn is_due(
    now: OffsetDateTime,
    minute_utc: i32,
    last: Option<(&str, OffsetDateTime, OffsetDateTime)>,
) -> bool {
    let Some((state, started, finished)) = last else {
        return true;
    };
    match state {
        // The server was stopped in the middle: nothing to wait for.
        "interrupted" => return true,
        "failed" if now - finished >= TRY_AGAIN => return true,
        _ => {}
    }
    let today = now.replace_time(time::Time::MIDNIGHT) + time::Duration::minutes(minute_utc.into());
    let latest = if today <= now {
        today
    } else {
        today - time::Duration::DAY
    };
    started < latest
}

/// Makes a backup every day, for as long as the server runs.
pub fn keep(state: AppState) {
    if state.backup_root().is_none() {
        return;
    }
    tokio::spawn(async move {
        // Whatever was running when the server stopped is not running now.
        let mut tidied = false;
        loop {
            if !tidied {
                tidied = sqlx::query(
                    "UPDATE server_backup_runs
                     SET state = 'interrupted', finished_at = now(),
                         error = 'The server was stopped. The next backup carries on from there.'
                     WHERE state = 'running'",
                )
                .execute(state.db())
                .await
                .is_ok();
            }
            match due(&state).await {
                Ok(true) => {
                    if let Err(error) = run(&state, Answers::default()).await {
                        tracing::warn!(error = %error, "a backup could not be recorded");
                    }
                }
                Ok(false) => {}
                Err(error) => tracing::warn!(error = %error, "could not look up the last backup"),
            }
            tokio::time::sleep(LOOK_EVERY).await;
        }
    });
}

async fn due(state: &AppState) -> Result<bool, sqlx::Error> {
    let settings = settings(state).await?;
    if !settings.enabled {
        return Ok(false);
    }
    let last: Option<(String, OffsetDateTime, Option<OffsetDateTime>)> = sqlx::query_as(
        "SELECT state, started_at, finished_at FROM server_backup_runs
         ORDER BY started_at DESC LIMIT 1",
    )
    .fetch_optional(state.db())
    .await?;
    let last = last
        .as_ref()
        .map(|(state, started, finished)| (state.as_str(), *started, finished.unwrap_or(*started)));
    Ok(is_due(OffsetDateTime::now_utc(), settings.minute_utc, last))
}

#[derive(Debug, Serialize)]
pub struct BackupView {
    /// `unset`, `new`, `ready`, `missing` or `unusable`.
    pub place: &'static str,
    /// Why it cannot be used, when it cannot.
    pub place_detail: Option<String>,
    pub path: Option<String>,
    /// The backup is on the disk it should protect against losing.
    pub same_disk: bool,
    pub free_bytes: Option<u64>,
    pub enabled: bool,
    pub minute_utc: i32,
    pub keep_days: i32,
    pub running: Option<RunningView>,
    pub last: Option<RunView>,
    /// When the last backup without problems finished.
    pub last_good_at: Option<String>,
    /// Finished backups on the disk that can be restored, and the oldest.
    pub kept: usize,
    pub oldest: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct RunningView {
    pub phase: &'static str,
    pub done_bytes: u64,
    pub total_bytes: u64,
}

#[derive(Debug, Serialize, sqlx::FromRow)]
pub struct RunView {
    pub state: String,
    #[serde(with = "time::serde::rfc3339")]
    pub started_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339::option")]
    pub finished_at: Option<OffsetDateTime>,
    pub files: i64,
    pub bytes: i64,
    pub copied_files: i64,
    pub copied_bytes: i64,
    pub gone_files: i64,
    pub left_out: i64,
    pub checked_files: i64,
    pub unchecked_files: i64,
    pub records: i64,
    pub problem_count: i64,
    pub problems: Vec<String>,
    pub error: Option<String>,
    pub error_kind: Option<String>,
}

fn unavailable(error: sqlx::Error) -> ApiError {
    tracing::warn!(error = %error, "backup query failed");
    ApiError::dependency_unavailable("database")
}

/// It covers everybody's files and names some of them, so it is for the
/// person whose server it is.
async fn require_server_owner(state: &AppState, user: UserId) -> Result<(), ApiError> {
    let owner: Option<bool> =
        sqlx::query_scalar("SELECT is_deployment_owner FROM users WHERE id = $1")
            .bind(user.as_uuid())
            .fetch_optional(state.db())
            .await
            .map_err(unavailable)?;
    if owner == Some(true) {
        Ok(())
    } else {
        Err(ApiError::forbidden(
            "Only the owner of this server can see or change its backup.",
        ))
    }
}

/// `GET /api/v1/server/backup`
pub async fn read(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
) -> Result<Json<BackupView>, ApiError> {
    require_server_owner(&state, user).await?;
    view(&state).await.map(Json)
}

async fn view(state: &AppState) -> Result<BackupView, ApiError> {
    let settings = settings(state).await.map_err(unavailable)?;
    let place = look_now(state, settings.destination).await;
    let last: Option<RunView> =
        sqlx::query_as("SELECT * FROM server_backup_runs ORDER BY started_at DESC LIMIT 1")
            .fetch_optional(state.db())
            .await
            .map_err(unavailable)?;
    let last_good: Option<OffsetDateTime> = sqlx::query_scalar(
        "SELECT finished_at FROM server_backup_runs WHERE state = 'done'
         ORDER BY started_at DESC LIMIT 1",
    )
    .fetch_optional(state.db())
    .await
    .map_err(unavailable)?
    .flatten();

    let running = state.server_backup().current().as_ref().map(|progress| {
        let (phase, done_bytes, total_bytes) = progress.now();
        RunningView {
            phase: phase.name(),
            done_bytes,
            total_bytes,
        }
    });
    let mut view = BackupView {
        place: "unset",
        place_detail: None,
        path: state.backup_root().map(|path| path.display().to_string()),
        same_disk: false,
        free_bytes: None,
        enabled: settings.enabled,
        minute_utc: settings.minute_utc,
        keep_days: settings.keep_days,
        running,
        last,
        last_good_at: last_good.and_then(rfc3339),
        kept: 0,
        oldest: None,
    };
    match place {
        Where::Unset => {}
        Where::New(parent) => {
            view.place = "new";
            view.same_disk = destination::same_disk(&parent, state.storage_root());
            view.free_bytes = destination::free_bytes(&parent);
        }
        Where::Ready(to) => {
            view.place = "ready";
            view.free_bytes = to.free_bytes();
            view.same_disk = destination::same_disk(&to.folder_of(""), state.storage_root());
            if let Ok(kept) = blocking(move || to.snapshots()).await {
                view.kept = kept.len();
                view.oldest = kept
                    .first()
                    .and_then(|one| destination::time_of(&one.name))
                    .and_then(rfc3339);
            }
        }
        Where::Missing(_) => {
            view.place = "missing";
            view.place_detail = Some(MISSING.into());
        }
        Where::Unusable(why) => {
            view.place = "unusable";
            view.place_detail = Some(why);
        }
    }
    Ok(view)
}

fn rfc3339(at: OffsetDateTime) -> Option<String> {
    at.format(&time::format_description::well_known::Rfc3339)
        .ok()
}

#[derive(Debug, Deserialize)]
pub struct ChangeRequest {
    pub enabled: Option<bool>,
    pub minute_utc: Option<i32>,
    pub keep_days: Option<i32>,
}

/// `PUT /api/v1/server/backup`. Turning it off stops one that is running,
/// and removes nothing.
pub async fn change(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Json(request): Json<ChangeRequest>,
) -> Result<Json<BackupView>, ApiError> {
    require_server_owner(&state, user).await?;
    if request
        .minute_utc
        .is_some_and(|minute| !(0..1440).contains(&minute))
    {
        return Err(ApiError::bad_request("Choose a time of day."));
    }
    if request
        .keep_days
        .is_some_and(|days| !(1..=3650).contains(&days))
    {
        return Err(ApiError::bad_request("Keep backups for 1 to 3650 days."));
    }
    if request.enabled == Some(true) && state.backup_root().is_none() {
        return Err(ApiError::conflict(
            "This server has not been given a place for backups.",
        ));
    }
    sqlx::query(
        "UPDATE server_backup_settings
         SET enabled = coalesce($1, enabled),
             minute_utc = coalesce($2, minute_utc),
             keep_days = coalesce($3, keep_days)",
    )
    .bind(request.enabled)
    .bind(request.minute_utc)
    .bind(request.keep_days)
    .execute(state.db())
    .await
    .map_err(unavailable)?;
    if request.enabled == Some(false) {
        state.server_backup().stop();
    }
    view(&state).await.map(Json)
}

/// `POST /api/v1/server/backup/run`. Answers at once; the backup goes on.
pub async fn start(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Json(answers): Json<Answers>,
) -> Result<Json<BackupView>, ApiError> {
    require_server_owner(&state, user).await?;
    if state.backup_root().is_none() {
        return Err(ApiError::conflict(
            "This server has not been given a place for backups.",
        ));
    }
    // Asking twice is not an error: the caller sees the one running.
    if let Some(turn) = Turn::take(&state) {
        tokio::spawn(async move {
            if let Err(error) = run_in(turn, answers).await {
                tracing::warn!(error = %error, "a backup could not be recorded");
            }
        });
    }
    view(&state).await.map(Json)
}

/// What a restore brought back.
#[derive(Debug)]
pub struct Restoration {
    pub name: String,
    pub files: files::Restored,
    pub records: u64,
}

/// The backups at a place, oldest first.
pub async fn list(parent: PathBuf) -> Result<(Destination, Vec<Snapshot>), BackupError> {
    blocking(move || match Destination::look(&parent)? {
        Place::Ready(from) => {
            let snapshots = from.snapshots()?;
            Ok((from, snapshots))
        }
        Place::New => Err(BackupError::Unusable(format!(
            "There is no HomeCloud backup in {}.",
            parent.display()
        ))),
    })
    .await
}

/// Brings a whole server back: the files first, then the database, so that
/// until everything is there it is still a server nobody has begun to use,
/// and the restore can be run again.
pub async fn restore(
    parent: PathBuf,
    which: Option<String>,
    library: PathBuf,
    database: &sqlx::postgres::PgConnectOptions,
    progress: Arc<Progress>,
) -> Result<Restoration, BackupError> {
    let (from, snapshots) = list(parent).await?;
    let snapshot = match &which {
        None => snapshots.last(),
        Some(which) => snapshots.iter().find(|one| one.name == *which),
    }
    .cloned()
    .ok_or_else(|| {
        BackupError::Unusable(match which {
            None => "There is no finished backup in this folder.".into(),
            Some(which) => format!("There is no backup from {which}."),
        })
    })?;

    // Everything that could refuse does so before a file is written.
    let name = snapshot.name.clone();
    {
        let (library, name) = (library.clone(), name.clone());
        blocking(move || files::may_restore_into(&library, &name)).await?;
    }
    if !crate::db::MIGRATOR.version_exists(snapshot.schema) {
        return Err(BackupError::Unusable(
            "This backup was made by a newer HomeCloud. Update this server first.".into(),
        ));
    }
    database::clear_unused(database).await?;

    let folder = from.folder_of(&name).join(destination::DATABASE);
    let files = {
        let (library, name, progress) = (library.clone(), name.clone(), progress.clone());
        blocking(move || files::restore(&from, &name, &library, &progress)).await?
    };
    progress.enter(Phase::Records, 0);
    let contents = database::load(database, &folder, &crate::db::MIGRATOR).await?;

    // The library may be somewhere else on this machine.
    let pool = sqlx::PgPool::connect_with(database.clone()).await?;
    sqlx::query("UPDATE libraries SET root_path = $1")
        .bind(library.to_string_lossy())
        .execute(&pool)
        .await?;
    pool.close().await;
    blocking(move || files::restore_is_done(&library)).await?;
    Ok(Restoration {
        name,
        files,
        records: contents.rows(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::datetime;

    #[test]
    fn a_backup_is_due_once_a_day_and_again_after_trouble() {
        let now = datetime!(2026-12-26 12:00 UTC);
        let three = 180;
        let day_before = datetime!(2026-12-25 03:00 UTC);
        let today = datetime!(2026-12-26 03:00 UTC);
        let just_now = datetime!(2026-12-26 11:30 UTC);

        assert!(is_due(now, three, None), "the first one does not wait");
        assert!(is_due(now, three, Some(("done", day_before, day_before))));
        assert!(!is_due(now, three, Some(("done", today, today))));
        assert!(!is_due(now, three, Some(("problems", today, today))));
        assert!(is_due(
            now,
            three,
            Some(("interrupted", just_now, just_now))
        ));
        assert!(!is_due(now, three, Some(("failed", just_now, just_now))));
        assert!(is_due(now, three, Some(("failed", today, today))));
        // Later than now today, so yesterday's is the latest there was.
        assert!(!is_due(now, 13 * 60, Some(("done", today, today))));
        assert!(is_due(now, 13 * 60, Some(("done", day_before, day_before))));
    }
}
