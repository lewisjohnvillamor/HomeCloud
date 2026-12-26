#![forbid(unsafe_code)]

use std::process::ExitCode;

use axum::serve::ListenerExt;
use homecloud_api::app::{router, AppState};
use homecloud_api::config::ServerConfig;
use homecloud_api::{db, SERVICE_NAME};
use tokio::net::TcpListener;
use tokio::signal;

fn main() -> ExitCode {
    // Before anything is set up: this process may be here only to read one
    // file that could take it down.
    if std::env::args().nth(1).as_deref() == Some(homecloud_api::pdf::ARGUMENT) {
        return if homecloud_api::pdf::answer() {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        };
    }
    if std::env::args().nth(1).as_deref() == Some("restore") {
        return restore();
    }
    serve()
}

const RESTORE_HELP: &str = "\
Brings a whole HomeCloud back from a backup, into an empty library folder and an
unused database. It never replaces anything.

  homecloud-api restore               the newest backup
  homecloud-api restore --list        which backups there are
  homecloud-api restore --from WHEN   one of those

The backup is looked for in HOMECLOUD_BACKUP_ROOT.";

#[tokio::main]
async fn restore() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(2).collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    let outcome = match arguments.as_slice() {
        [] => restore_from(None).await,
        ["--from", which] => restore_from(Some((*which).to_owned())).await,
        ["--list"] => list_backups().await,
        _ => {
            println!("{RESTORE_HELP}");
            return ExitCode::FAILURE;
        }
    };
    match outcome {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(error) => {
            eprintln!("{error:#}");
            ExitCode::FAILURE
        }
    }
}

fn backup_root(config: &ServerConfig) -> anyhow::Result<std::path::PathBuf> {
    config.backup_root.clone().ok_or_else(|| {
        anyhow::anyhow!("Set HOMECLOUD_BACKUP_ROOT to the folder that has homecloud-backup in it.")
    })
}

async fn list_backups() -> anyhow::Result<bool> {
    let config = ServerConfig::from_env()?;
    let (_, backups) = homecloud_api::server_backup::list(backup_root(&config)?).await?;
    if backups.is_empty() {
        println!("There is no finished backup yet.");
    }
    for backup in backups {
        println!(
            "{}  {} files, {}{}",
            backup.name,
            backup.files,
            homecloud_backup::size(backup.bytes),
            if backup.database_checked {
                ""
            } else {
                "  (its accounts and albums were never tried out)"
            }
        );
    }
    Ok(true)
}

/// Returns whether everything came back.
async fn restore_from(which: Option<String>) -> anyhow::Result<bool> {
    let config = ServerConfig::from_env()?;
    let from = backup_root(&config)?;
    tokio::fs::create_dir_all(&config.storage_root).await?;
    let library = tokio::fs::canonicalize(&config.storage_root).await?;
    let database: sqlx::postgres::PgConnectOptions = config.database.database_url().parse()?;

    let progress = std::sync::Arc::new(homecloud_backup::Progress::default());
    let watched = progress.clone();
    let watcher = tokio::spawn(async move {
        loop {
            tokio::time::sleep(std::time::Duration::from_secs(5)).await;
            match watched.now() {
                (homecloud_backup::Phase::Records, ..) => println!("accounts and albums..."),
                (_, done, total) => println!(
                    "{} of {}",
                    homecloud_backup::size(done),
                    homecloud_backup::size(total)
                ),
            }
        }
    });
    println!("Restoring. If this is interrupted, run it again and it carries on.");
    let outcome =
        homecloud_api::server_backup::restore(from, which, library, &database, progress).await;
    watcher.abort();
    let restored = outcome?;

    println!(
        "Restored the backup from {}: {} files, {}, and {} records of accounts, albums and settings.",
        restored.name,
        restored.files.files,
        homecloud_backup::size(restored.files.bytes),
        restored.records
    );
    if restored.files.problems.count > 0 {
        println!(
            "{} files could not be brought back:",
            restored.files.problems.count
        );
        for problem in &restored.files.problems.first {
            println!("  {problem}");
        }
    }
    println!("Start HomeCloud and sign in as before.");
    Ok(restored.files.problems.count == 0)
}

#[tokio::main]
async fn serve() -> ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "info,homecloud_api=debug".into()),
        )
        .init();

    match run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            // `{error:#}` prints the source chain without a panic backtrace.
            tracing::error!(
                error = format!("{error:#}"),
                "{SERVICE_NAME} failed to start"
            );
            ExitCode::FAILURE
        }
    }
}

async fn run() -> anyhow::Result<()> {
    let config = ServerConfig::from_env()?;

    let pool = db::connect(&config.database).await?;
    db::run_migrations(&pool).await?;

    // Create the library root if it does not exist yet: the path is
    // explicit configuration, and a first run should not fail because an
    // empty directory is missing. Existing directories are left alone.
    tokio::fs::create_dir_all(&config.storage_root).await?;
    let storage_root = tokio::fs::canonicalize(&config.storage_root).await?;
    tracing::info!(root = %storage_root.display(), "library root ready");

    // Video previews are optional; an operator should learn they are off
    // from a log line rather than from a gap in their Photos view.
    if homecloud_media::video::is_available().await {
        tracing::info!("video previews enabled");
    } else {
        tracing::warn!("video previews are disabled: ffmpeg was not found on PATH");
    }

    let objects = load_object_model(&config).await;
    let remote = question_reader(&config);

    let listener = TcpListener::bind(config.listen_addr).await?;
    let bound = listener.local_addr()?;

    tracing::info!(
        service = SERVICE_NAME,
        address = %bound,
        environment = ?config.environment,
        "listening"
    );

    let state = AppState::new(
        pool.clone(),
        homecloud_api::app::AppSettings {
            storage_root,
            backup_root: config.backup_root.clone(),
            production: config.environment.is_production(),
            trusted_origins: config.trusted_origins.clone(),
            public_origin: config.public_origin.clone(),
            objects,
            remote,
        },
    );

    // After the state exists: sweeping abandoned uploads needs storage,
    // not just the database.
    spawn_maintenance(pool, state.clone());
    spawn_library_care(state.clone(), config.scan_interval);
    homecloud_api::server_backup::keep(state.clone());
    let stopping = state.clone();

    let app = match config.web_origin.clone() {
        Some(web) => {
            tracing::info!(web = %web, "serving pages from the web server");
            homecloud_api::front::with_pages(router(state), web)?
        }
        None => router(state),
    };

    // Without this, the end of a small file waits for the other side to
    // acknowledge its beginning: 44 ms for every file after the first on a
    // connection, thumbnails included.
    let listener = listener.tap_io(|connection| {
        if let Err(error) = connection.set_nodelay(true) {
            tracing::debug!(%error, "a connection will be slower than it could be");
        }
    });
    axum::serve(listener, app)
        .with_graceful_shutdown(async move {
            shutdown_signal().await;
            // It would hold the process open; the next one carries on.
            stopping.server_backup().stop();
        })
        .await?;

    Ok(())
}

/// The remote question reader, when the operator configured one. Its key
/// is never logged; the provider, model and host are, so an operator can
/// see where questions would go.
fn question_reader(
    config: &ServerConfig,
) -> Option<std::sync::Arc<homecloud_ai::remote::QuestionReader>> {
    let remote = config.remote_ai.clone()?;
    let insecure = remote.base_url.scheme() == "http";
    match homecloud_ai::remote::QuestionReader::new(remote) {
        Ok(reader) => {
            tracing::info!(
                provider = reader.provider().label(),
                model = reader.model(),
                host = %reader.host(),
                "a remote model is configured for asking; each library owner decides whether to use it"
            );
            if insecure {
                tracing::warn!(
                    host = %reader.host(),
                    "questions would be sent over plain http; use https unless the model runs on this machine or network"
                );
            }
            Some(std::sync::Arc::new(reader))
        }
        Err(error) => {
            tracing::warn!(error = %error, "asking is unavailable: the remote client could not be built");
            None
        }
    }
}

/// Loads the model photo understanding uses, when one is configured.
///
/// Never fails startup. A missing or broken model leaves photo
/// understanding unavailable — the settings screen says so — and
/// everything else unaffected.
async fn load_object_model(
    config: &ServerConfig,
) -> Option<std::sync::Arc<homecloud_ai::objects::ObjectDetector>> {
    let Some(model) = config.object_model.clone() else {
        tracing::info!("photo understanding is unavailable: no object model is configured");
        return None;
    };
    let runtime = config.onnxruntime.clone();

    let loaded = tokio::task::spawn_blocking(move || {
        homecloud_ai::objects::ObjectDetector::load(runtime.as_deref(), &model)
    })
    .await;

    match loaded {
        Ok(Ok(detector)) => {
            tracing::info!(
                model = detector.model(),
                family = detector.family().name(),
                "photo understanding enabled"
            );
            Some(std::sync::Arc::new(detector))
        }
        Ok(Err(error)) => {
            tracing::warn!(error = %error, "photo understanding is unavailable: the object model did not load");
            None
        }
        Err(error) => {
            tracing::error!(error = %error, "loading the object model panicked");
            None
        }
    }
}

/// Looks at every library now and then for files that arrived without
/// HomeCloud, and finishes reading whatever a restart interrupted.
///
/// Files are the source of truth and people put them there in other ways:
/// a network drive, a script, a copied disk. Before this they appeared
/// only once somebody pressed Scan.
fn spawn_library_care(state: AppState, interval: Option<std::time::Duration>) {
    tokio::spawn(async move {
        loop {
            let libraries: Vec<uuid::Uuid> = match sqlx::query_scalar("SELECT id FROM libraries")
                .fetch_all(state.db())
                .await
            {
                Ok(libraries) => libraries,
                Err(error) => {
                    tracing::warn!(error = %error, "could not list libraries to look at");
                    Vec::new()
                }
            };
            for library in libraries {
                let library = homecloud_domain::identity::LibraryId::from_uuid(library);
                // Logged where it fails. A library whose disk is away is
                // skipped, not scanned as empty.
                let Ok(storage) = homecloud_api::library::storage_for(&state, library).await else {
                    continue;
                };
                if interval.is_some() {
                    state.scans().start(library, state.db().clone(), storage);
                } else {
                    state.scans().catch_up(library, state.db().clone(), storage);
                }
            }

            let Some(interval) = interval else { return };
            tokio::time::sleep(interval).await;
        }
    });
}

/// Periodically removes what has expired: sessions, share links,
/// pairing codes, and abandoned uploads.
///
/// Correctness does not depend on this — every lookup checks expiry in
/// the database — so a failure is logged and the loop continues.
fn spawn_maintenance(pool: sqlx::PgPool, state: AppState) {
    const INTERVAL: std::time::Duration = std::time::Duration::from_secs(6 * 60 * 60);

    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(INTERVAL);
        // The first tick fires immediately; skip it so startup does no
        // database work it does not need to.
        ticker.tick().await;

        loop {
            ticker.tick().await;

            match homecloud_auth::session::purge_expired(&pool).await {
                Ok(0) => {}
                Ok(removed) => tracing::info!(removed, "purged expired sessions"),
                Err(error) => tracing::warn!(error = %error, "session purge failed"),
            }

            // Expired share links are marked revoked in the same sweep,
            // so an owner's list of live links stays truthful.
            match homecloud_api::shares::purge_expired(&pool).await {
                Ok(0) => {}
                Ok(expired) => tracing::info!(expired, "closed expired share links"),
                Err(error) => tracing::warn!(error = %error, "share purge failed"),
            }

            // Expired upload request links, so an owner's list stays
            // truthful.
            match homecloud_api::requests::purge_expired(&pool).await {
                Ok(0) => {}
                Ok(expired) => tracing::info!(expired, "closed expired upload links"),
                Err(error) => tracing::warn!(error = %error, "upload link purge failed"),
            }

            // Abandoned uploads, and the bytes they were holding. This
            // sweep touches the disk: an unfinished upload is not just a
            // row.
            match homecloud_api::uploads::purge_expired(&pool, &state).await {
                Ok(0) => {}
                Ok(removed) => tracing::info!(removed, "removed abandoned uploads"),
                Err(error) => tracing::warn!(error = %error, "upload purge failed"),
            }

            // Pairing codes nobody used. Expiry is enforced on every
            // lookup; this only stops the table growing forever.
            match homecloud_api::tv::purge_expired(&pool).await {
                Ok(0) => {}
                Ok(expired) => tracing::info!(expired, "removed expired pairing codes"),
                Err(error) => tracing::warn!(error = %error, "pairing purge failed"),
            }
        }
    });
}

/// Stops accepting new connections on Ctrl-C or SIGTERM so in-flight
/// requests can finish instead of being cut off mid-response.
async fn shutdown_signal() {
    let interrupt = async {
        signal::ctrl_c().await.ok();
    };

    #[cfg(unix)]
    let terminate = async {
        match signal::unix::signal(signal::unix::SignalKind::terminate()) {
            Ok(mut stream) => {
                stream.recv().await;
            }
            Err(error) => tracing::warn!(error = %error, "cannot listen for SIGTERM"),
        }
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        () = interrupt => {}
        () = terminate => {}
    }

    tracing::info!("shutdown signal received");
}
