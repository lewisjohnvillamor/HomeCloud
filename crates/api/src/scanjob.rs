//! Background library scans.
//!
//! One scan per library at a time, tracked in process. A scan is
//! restartable and idempotent, so losing this state on restart costs
//! nothing but a rerun.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use homecloud_ai::objects::ObjectDetector;
use homecloud_ai::Profile;
use homecloud_catalog::scan::{self, ScanSummary};
use homecloud_domain::identity::LibraryId;
use homecloud_search::IndexSummary;
use homecloud_storage::FilesystemStorage;
use serde::Serialize;
use sqlx::PgPool;
use time::OffsetDateTime;

#[derive(Debug, Clone, Serialize)]
pub struct ScanStatusView {
    pub running: bool,
    /// The scan is done and new files are listed; their dates, text and
    /// fingerprints are still being read in the background.
    pub catching_up: bool,
    /// RFC 3339 timestamp of when the last scan finished.
    pub finished_at: Option<String>,
    pub last_summary: Option<ScanSummary>,
    /// What document indexing did in the same pass.
    pub last_index: Option<IndexSummary>,
    /// A short, non-sensitive description of why the last scan failed.
    pub last_error: Option<String>,
}

#[derive(Debug, Default, Clone)]
struct ScanState {
    running: bool,
    catching_up: bool,
    /// Set when a scan finishes while one is catching up: what it found
    /// may sort before the point already reached.
    catch_up_again: bool,
    /// Set when a scan is asked for while one is already running. The
    /// request is honoured after the current pass rather than dropped:
    /// the caller usually just changed something on disk.
    rescan_requested: bool,
    finished_at: Option<OffsetDateTime>,
    last_summary: Option<ScanSummary>,
    last_index: Option<IndexSummary>,
    last_error: Option<String>,
}

impl ScanStatusView {
    /// Whether it is running, and nothing about what it found.
    pub fn without_counts(self) -> Self {
        Self {
            running: self.running,
            catching_up: self.catching_up,
            finished_at: self.finished_at,
            last_summary: None,
            last_index: None,
            last_error: None,
        }
    }
}

impl ScanState {
    fn view(&self) -> ScanStatusView {
        ScanStatusView {
            running: self.running,
            catching_up: self.catching_up,
            finished_at: self.finished_at.and_then(|value| {
                value
                    .format(&time::format_description::well_known::Rfc3339)
                    .ok()
            }),
            last_summary: self.last_summary,
            last_index: self.last_index,
            last_error: self.last_error.clone(),
        }
    }
}

/// Tracks scans across libraries.
#[derive(Debug, Default)]
pub struct ScanRegistry {
    states: Mutex<HashMap<uuid::Uuid, ScanState>>,
    /// The object model, when one loaded. Shared by every library's scan:
    /// it is tens of megabytes and a second to load.
    objects: Option<Arc<ObjectDetector>>,
}

impl ScanRegistry {
    pub fn new(objects: Option<Arc<ObjectDetector>>) -> Self {
        Self {
            states: Mutex::default(),
            objects,
        }
    }

    pub fn status(&self, library: LibraryId) -> ScanStatusView {
        self.lock()
            .get(&library.as_uuid())
            .cloned()
            .unwrap_or_default()
            .view()
    }

    /// Starts a scan unless one is already running for this library.
    /// Asking twice is not an error: the caller gets the running scan.
    pub fn start(
        self: &Arc<Self>,
        library: LibraryId,
        pool: PgPool,
        storage: FilesystemStorage,
    ) -> ScanStatusView {
        {
            let mut states = self.lock();
            let state = states.entry(library.as_uuid()).or_default();

            if state.running {
                state.rescan_requested = true;
                return state.view();
            }

            state.running = true;
            state.last_error = None;
        }

        let registry = Arc::clone(self);
        let objects = self.objects.clone();
        let scan = tokio::spawn(async move {
            loop {
                let outcome = scan::reconcile(&pool, library, &storage).await;

                // Reconciliation decides what exists; indexing then reads
                // the documents that are new or changed, and the photos
                // say when they were taken.
                let index = if outcome.is_ok() {
                    crate::photometa::describe_library(&pool, library, &storage).await;
                    // Text first, then hashes: search is what a person
                    // reaches for immediately, duplicates can wait a
                    // moment longer.
                    let indexed = crate::indexing::index_library(&pool, library, &storage).await;
                    crate::hashing::hash_library(&pool, library, &storage).await;

                    // Last, and only if the owner asked for it: reading
                    // text out of pictures is the most expensive thing
                    // here, and everything above must finish first.
                    if let Ok(profile) = crate::ai::profile_of(&pool, library).await {
                        if profile.includes_ocr() {
                            crate::ocr::read_library(&pool, library, &storage).await;
                        }

                        // After OCR: a photograph's text is cheaper to
                        // read than its contents are to recognise.
                        if let (true, Some(detector)) = (profile.includes_objects(), &objects) {
                            crate::objects::label_library(&pool, library, &storage, detector).await;
                        }
                    }

                    Some(indexed)
                } else {
                    None
                };

                let mut states = registry.lock();
                let state = states.entry(library.as_uuid()).or_default();
                state.finished_at = Some(OffsetDateTime::now_utc());

                state.last_index = index;

                match outcome {
                    Ok(summary) => {
                        state.last_summary = Some(summary);
                        state.last_error = None;
                    }
                    Err(error) => {
                        tracing::error!(error = %error, "library scan failed");
                        // Deliberately generic: the detail is in the
                        // logs, not in a response body.
                        state.last_error = Some("The scan could not finish.".to_owned());
                    }
                }

                if !state.rescan_requested {
                    // `running` stays true until here, so a caller never
                    // observes a gap between a finished pass and the
                    // requested one starting.
                    state.running = false;
                    drop(states);
                    registry.catch_up(library, pool, storage);
                    return;
                }

                state.rescan_requested = false;
                drop(states);
            }
        });
        self.watch(library, scan, |state| {
            state.running = false;
            state.rescan_requested = false;
            state.last_error = Some("The scan could not finish.".to_owned());
        });

        self.status(library)
    }

    /// Puts a library's state right if the work on it panics. Without it
    /// one file that did that left the library "being scanned" for good,
    /// and nothing new was found until a restart.
    fn watch(
        self: &Arc<Self>,
        library: LibraryId,
        work: tokio::task::JoinHandle<()>,
        reset: fn(&mut ScanState),
    ) {
        let registry = Arc::clone(self);
        tokio::spawn(async move {
            if let Err(error) = work.await {
                tracing::error!(error = %error, "work on a library stopped unexpectedly");
                reset(registry.lock().entry(library.as_uuid()).or_default());
            }
        });
    }

    /// Reads everything still waiting to be read, however much there is,
    /// after the scan that found it has finished.
    ///
    /// A scan reads one helping of each kind so that new files are ready
    /// at once, and a large library used to get the next helping only at
    /// the next scan: 500 photographs at a time, three thousand scans for
    /// a million and a half. This carries on until there is nothing left,
    /// one file at a time so the machine stays usable.
    ///
    /// Safe to call at any time, and to interrupt: what has been read is
    /// recorded as it goes, so after a restart it picks up what is left.
    pub fn catch_up(
        self: &Arc<Self>,
        library: LibraryId,
        pool: PgPool,
        storage: FilesystemStorage,
    ) {
        {
            let mut states = self.lock();
            let state = states.entry(library.as_uuid()).or_default();
            if state.catching_up {
                state.catch_up_again = true;
                return;
            }
            state.catching_up = true;
        }

        let registry = Arc::clone(self);
        let reading = tokio::spawn(async move {
            loop {
                registry.read_everything(library, &pool, &storage).await;

                let mut states = registry.lock();
                let state = states.entry(library.as_uuid()).or_default();
                if !std::mem::take(&mut state.catch_up_again) {
                    state.catching_up = false;
                    return;
                }
            }
        });
        self.watch(library, reading, |state| {
            state.catching_up = false;
            state.catch_up_again = false;
        });
    }

    /// The same order as a scan, for the same reasons: what people look
    /// for first comes first, and the most expensive comes last.
    async fn read_everything(
        &self,
        library: LibraryId,
        pool: &PgPool,
        storage: &FilesystemStorage,
    ) {
        let from_the_start = Some(uuid::Uuid::nil());

        let mut after = from_the_start;
        while after.is_some() {
            after = crate::photometa::describe_after(pool, library, storage, after)
                .await
                .1;
        }
        let mut after = from_the_start;
        while after.is_some() {
            after = crate::indexing::index_after(pool, library, storage, after)
                .await
                .1;
        }
        let mut after = from_the_start;
        while after.is_some() {
            after = crate::hashing::hash_after(pool, library, storage, after)
                .await
                .1;
        }

        let mut after = from_the_start;
        while after.is_some()
            && crate::ocr::still_wanted(pool, library, Profile::includes_ocr).await
        {
            after = crate::ocr::read_after(pool, library, storage, after)
                .await
                .1;
        }
        if let Some(detector) = &self.objects {
            while crate::ocr::still_wanted(pool, library, Profile::includes_objects).await {
                let done = crate::objects::label_library(pool, library, storage, detector).await;
                if done.labelled + done.unreadable == 0 {
                    break;
                }
            }
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<uuid::Uuid, ScanState>> {
        self.states.lock().unwrap_or_else(|poisoned| {
            tracing::warn!("scan registry lock was poisoned; continuing");
            poisoned.into_inner()
        })
    }
}
