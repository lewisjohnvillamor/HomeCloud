//! Shared harness for tests that need a real PostgreSQL database.
//!
//! Each test gets its own database created from the configured server so
//! tests never observe each other's writes. When no database is
//! configured the harness reports it and the test skips, so a
//! contributor without PostgreSQL still gets a useful `cargo test` run
//! while CI (which always sets the variable) enforces the real thing.

#![allow(dead_code)]

use sqlx::postgres::PgPoolOptions;
use sqlx::{Connection, Executor, PgConnection, PgPool};
use uuid::Uuid;

/// Connection string of a PostgreSQL server that tests may create and
/// drop databases on.
pub const DATABASE_URL_VAR: &str = "DATABASE_URL";

/// An isolated database that is dropped when the test finishes.
pub struct TestDatabase {
    pub pool: PgPool,
    admin_url: String,
    name: String,
    removed: bool,
}

impl TestDatabase {
    /// Creates a fresh database and applies all migrations to it.
    /// Returns `None` when no PostgreSQL server is configured.
    pub async fn create() -> Option<Self> {
        let admin_url = match std::env::var(DATABASE_URL_VAR) {
            Ok(url) if !url.trim().is_empty() => url,
            _ => {
                eprintln!(
                    "skipping database test: set {DATABASE_URL_VAR} to a PostgreSQL server to run it"
                );
                return None;
            }
        };

        let name = format!("homecloud_test_{}", Uuid::new_v4().simple());

        // Bounded, because an unreachable server is not always a server
        // that refuses. A wedged container accepts the connection and
        // then says nothing, and an unbounded wait there does not fail
        // the test — it hangs the job until the six-hour CI timeout
        // kills it, with no output saying why. Ten seconds is far longer
        // than a healthy server needs and far shorter than a wasted
        // afternoon.
        let mut admin = tokio::time::timeout(
            std::time::Duration::from_secs(10),
            PgConnection::connect(&admin_url),
        )
        .await
        .expect("the configured PostgreSQL server did not answer within ten seconds")
        .expect("connect to the configured PostgreSQL server");
        admin
            .execute(format!(r#"CREATE DATABASE "{name}""#).as_str())
            .await
            .expect("create isolated test database");
        admin.close().await.ok();

        let pool = PgPoolOptions::new()
            .max_connections(4)
            .connect(&database_url_for(&admin_url, &name))
            .await
            .expect("connect to isolated test database");

        homecloud_api::db::run_migrations(&pool)
            .await
            .expect("migrations apply to a clean database");

        Some(Self {
            pool,
            admin_url,
            name,
            removed: false,
        })
    }

    pub fn url(&self) -> String {
        database_url_for(&self.admin_url, &self.name)
    }

    /// Drops the database. Called explicitly at the end of a test that
    /// passes; [`Drop`] covers the one that does not.
    pub async fn cleanup(mut self) {
        self.pool.close().await;

        if let Ok(mut admin) = PgConnection::connect(&self.admin_url).await {
            let _ = admin
                .execute(
                    format!(r#"DROP DATABASE IF EXISTS "{}" WITH (FORCE)"#, self.name).as_str(),
                )
                .await;
            let _ = admin.close().await;
        }

        self.removed = true;
    }
}

impl Drop for TestDatabase {
    /// A failing test fails by panicking, which skips the `cleanup` call
    /// at the end of its body and leaves the database behind. One is
    /// nothing. A day of them filled the disk and took the PostgreSQL
    /// server down with it, which then failed every later run for a
    /// reason that had nothing to do with the code under test.
    ///
    /// `Drop` cannot await, so the removal runs on a thread of its own
    /// and is waited for: the test process may exit immediately after,
    /// and a detached thread would not survive it.
    fn drop(&mut self) {
        if self.removed {
            return;
        }

        let admin_url = self.admin_url.clone();
        let name = self.name.clone();

        let removal = std::thread::spawn(move || {
            let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            else {
                return;
            };

            runtime.block_on(async move {
                // Bounded, because this is joined: a cleanup that hung
                // would hang the whole test process with it, and a
                // database left behind is much the better failure. It
                // also cannot connect when the server is the thing that
                // died, which is exactly when this runs.
                let removal = async {
                    if let Ok(mut admin) = PgConnection::connect(&admin_url).await {
                        let _ = admin
                            .execute(
                                format!(r#"DROP DATABASE IF EXISTS "{name}" WITH (FORCE)"#)
                                    .as_str(),
                            )
                            .await;
                        let _ = admin.close().await;
                    }
                };

                let _ = tokio::time::timeout(std::time::Duration::from_secs(10), removal).await;
            });
        });

        let _ = removal.join();
    }
}

/// Rewrites the database name in a PostgreSQL connection string.
fn database_url_for(admin_url: &str, database: &str) -> String {
    let (base, query) = match admin_url.split_once('?') {
        Some((base, query)) => (base, Some(query)),
        None => (admin_url, None),
    };

    let trimmed = base.trim_end_matches('/');
    let without_database = match trimmed.rfind('/') {
        Some(index) if index > "postgres://".len() => &trimmed[..index],
        _ => trimmed,
    };

    match query {
        Some(query) => format!("{without_database}/{database}?{query}"),
        None => format!("{without_database}/{database}"),
    }
}

/// A running application backed by an isolated database and a temporary
/// library root, plus a client that remembers its session cookie.
pub struct TestApp {
    pub db: TestDatabase,
    pub root: tempfile::TempDir,
    // One state for the whole test, as in production: per-request state
    // would silently reset in-process counters such as login throttling.
    state: homecloud_api::app::AppState,
    cookie: std::sync::Mutex<Option<String>>,
}

/// One HTTP response, decoded far enough for assertions.
pub struct TestResponse {
    pub status: axum::http::StatusCode,
    pub headers: axum::http::HeaderMap,
    pub body: Vec<u8>,
}

impl TestResponse {
    /// The body as JSON. Panics if it is not JSON, which in a test is
    /// the correct outcome.
    pub fn json(&self) -> serde_json::Value {
        serde_json::from_slice(&self.body).unwrap_or_else(|error| {
            panic!(
                "expected a JSON body, got `{}`: {error}",
                String::from_utf8_lossy(&self.body)
            )
        })
    }

    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
}

impl TestApp {
    pub async fn create() -> Option<Self> {
        Self::create_with(|settings| settings).await
    }

    /// A test server with some settings changed from the defaults.
    pub async fn create_with(
        customise: impl FnOnce(homecloud_api::app::AppSettings) -> homecloud_api::app::AppSettings,
    ) -> Option<Self> {
        // The tests are not the server, which is what reads PDFs.
        homecloud_api::pdf::use_reader(env!("CARGO_BIN_EXE_homecloud-api").into());
        let db = TestDatabase::create().await?;
        let root = tempfile::TempDir::new().expect("temporary library root");
        let state = homecloud_api::app::AppState::new(
            db.pool.clone(),
            customise(homecloud_api::app::AppSettings {
                // Passkeys are bound to an origin, and the test client
                // speaks to the router directly, so the ceremonies are
                // exercised against this one.
                public_origin: Some("http://localhost:3000".to_owned()),
                ..homecloud_api::app::AppSettings::development(root.path().to_path_buf())
            }),
        );

        Some(Self {
            db,
            root,
            state,
            cookie: std::sync::Mutex::new(None),
        })
    }

    pub fn root_path(&self) -> &std::path::Path {
        self.root.path()
    }

    pub fn state(&self) -> homecloud_api::app::AppState {
        self.state.clone()
    }

    pub fn router(&self) -> axum::Router {
        homecloud_api::app::router(self.state())
    }

    /// Sends a request through the whole middleware stack, carrying the
    /// session cookie from any earlier sign-in.
    pub async fn send(&self, request: axum::http::Request<axum::body::Body>) -> TestResponse {
        use tower::ServiceExt;

        let mut request = request;

        // Only when the caller has not supplied one: a test that sends a
        // specific session must not have it replaced by the jar.
        if !request.headers().contains_key(axum::http::header::COOKIE) {
            if let Some(cookie) = self.cookie.lock().expect("cookie lock").clone() {
                request.headers_mut().insert(
                    axum::http::header::COOKIE,
                    axum::http::HeaderValue::from_str(&cookie).expect("valid cookie"),
                );
            }
        }

        let response = self
            .router()
            .oneshot(request)
            .await
            .expect("router responds");

        let status = response.status();
        let headers = response.headers().clone();

        if let Some(set_cookie) = headers
            .get(axum::http::header::SET_COOKIE)
            .and_then(|value| value.to_str().ok())
        {
            let pair = set_cookie.split(';').next().unwrap_or_default().to_owned();
            let cleared = pair.ends_with('=');
            *self.cookie.lock().expect("cookie lock") = (!cleared).then_some(pair);
        }

        let body = axum::body::to_bytes(response.into_body(), 64 * 1024 * 1024)
            .await
            .expect("read body")
            .to_vec();

        TestResponse {
            status,
            headers,
            body,
        }
    }

    /// Serves the app on a real port, for a client that has to connect.
    pub async fn serve(&self) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("a free port");
        let address = listener.local_addr().expect("an address");
        let app = homecloud_api::app::router(self.state.clone());
        tokio::spawn(async move { axum::serve(listener, app).await });
        format!("http://{address}")
    }

    pub async fn get(&self, path: &str) -> TestResponse {
        self.send(
            axum::http::Request::builder()
                .uri(path)
                .body(axum::body::Body::empty())
                .expect("valid request"),
        )
        .await
    }

    pub async fn post_json(&self, path: &str, body: serde_json::Value) -> TestResponse {
        self.send(
            axum::http::Request::builder()
                .method("POST")
                .uri(path)
                .header(axum::http::header::CONTENT_TYPE, "application/json")
                .body(axum::body::Body::from(body.to_string()))
                .expect("valid request"),
        )
        .await
    }

    pub async fn patch_json(&self, path: &str, body: serde_json::Value) -> TestResponse {
        self.send(
            axum::http::Request::builder()
                .method("PATCH")
                .uri(path)
                .header(axum::http::header::CONTENT_TYPE, "application/json")
                .body(axum::body::Body::from(body.to_string()))
                .expect("valid request"),
        )
        .await
    }

    /// Creates the owner account and signs in, the precondition for
    /// every authenticated test.
    pub async fn sign_up_owner(&self) -> TestResponse {
        self.post_json(
            "/api/v1/setup",
            serde_json::json!({
                "display_name": "Ada",
                "password": "correct horse battery staple",
                "library_name": "Home",
            }),
        )
        .await
    }

    /// The cookie header this client would send, if it has a session.
    pub fn session_cookie(&self) -> Option<String> {
        self.cookie.lock().expect("cookie lock").clone()
    }

    /// Goes back to being someone `session` was kept for.
    pub fn use_session(&self, session: Option<String>) {
        *self.cookie.lock().expect("cookie lock") = session;
    }

    /// Drops the remembered cookie without telling the server, which is
    /// what an unauthenticated caller looks like.
    pub fn forget_session(&self) {
        *self.cookie.lock().expect("cookie lock") = None;
    }

    pub async fn cleanup(self) {
        self.db.cleanup().await;
    }
}

impl TestApp {
    /// The id of the library created during setup.
    pub async fn library_id(&self) -> String {
        let response = self.get("/api/v1/libraries").await;
        response.json()[0]["id"]
            .as_str()
            .expect("the owner has a library")
            .to_owned()
    }

    /// Writes a file directly into the library root, as if a person had
    /// copied it there outside HomeCloud.
    pub fn put_on_disk(&self, relative: &str, contents: &[u8]) {
        let target = self.root_path().join(relative);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).expect("create parent");
        }
        std::fs::write(target, contents).expect("write file");
    }

    pub fn make_dir_on_disk(&self, relative: &str) {
        std::fs::create_dir_all(self.root_path().join(relative)).expect("create dir");
    }

    /// Runs a scan and waits for it to finish.
    pub async fn scan(&self, library: &str) {
        let response = self
            .post_json(
                &format!("/api/v1/libraries/{library}/scan"),
                serde_json::json!({}),
            )
            .await;
        assert!(
            response.status.is_success(),
            "scan did not start: {}",
            response.text()
        );

        for _ in 0..800 {
            let status = self.get(&format!("/api/v1/libraries/{library}/scan")).await;
            if status.json()["running"] == false && !status.json()["finished_at"].is_null() {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        }

        panic!("the scan never finished");
    }

    pub async fn upload(&self, library: &str, path: &str, contents: &[u8]) -> TestResponse {
        let encoded = path.replace(' ', "%20").replace('/', "%2F");

        self.send(
            axum::http::Request::builder()
                .method("POST")
                .uri(format!("/api/v1/libraries/{library}/upload?path={encoded}"))
                .header(axum::http::header::CONTENT_TYPE, "application/octet-stream")
                .body(axum::body::Body::from(contents.to_vec()))
                .expect("valid request"),
        )
        .await
    }

    pub async fn delete(&self, path: &str) -> TestResponse {
        self.send(
            axum::http::Request::builder()
                .method("DELETE")
                .uri(path)
                .body(axum::body::Body::empty())
                .expect("valid request"),
        )
        .await
    }

    /// Finds a browsed item by name, for tests that work in terms of
    /// what a person sees rather than ids.
    pub async fn find_item(&self, library: &str, folder: &str, name: &str) -> serde_json::Value {
        let response = self
            .get(&format!("/api/v1/libraries/{library}/browse?path={folder}"))
            .await;

        response.json()["items"]
            .as_array()
            .expect("items array")
            .iter()
            .find(|item| item["name"] == name)
            .unwrap_or_else(|| panic!("`{name}` is not in `{folder}`: {}", response.text()))
            .clone()
    }
}
