//! What reaches the request log. For a public link, an invitation or a
//! TV pairing poll, the path *is* the credential, so the log records the
//! route, never the path as sent.

mod support;

use std::io::Write;
use std::sync::{Arc, Mutex};

use serde_json::json;
use support::TestApp;

#[derive(Clone, Default)]
struct Captured(Arc<Mutex<Vec<u8>>>);

impl Write for Captured {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().expect("log buffer").extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Captured {
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.0.lock().expect("log buffer")).into_owned()
    }
}

#[tokio::test]
async fn a_share_token_never_reaches_the_request_log() {
    let Some(app) = TestApp::create().await else {
        return;
    };
    app.sign_up_owner().await;
    let library = app.library_id().await;
    let uploaded = app.upload(&library, "notes.txt", b"contents").await;
    let id = uploaded.json()["id"].as_str().expect("id").to_owned();
    let share = app
        .post_json(&format!("/api/v1/items/{id}/shares"), json!({}))
        .await;
    let token = share.json()["token"].as_str().expect("token").to_owned();
    app.forget_session();

    let logs = Captured::default();
    let writer = logs.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::INFO)
        .with_ansi(false)
        .with_writer(move || writer.clone())
        .finish();
    let guard = tracing::subscriber::set_default(subscriber);

    let view = app.get(&format!("/api/v1/public/{token}")).await;
    let content = app.get(&format!("/api/v1/public/{token}/content")).await;
    let unknown = app.get("/api/v1/no-such-route/secret-looking-thing").await;
    drop(guard);

    assert_eq!(view.status, axum::http::StatusCode::OK);
    assert_eq!(content.status, axum::http::StatusCode::OK);
    assert_eq!(unknown.status, axum::http::StatusCode::NOT_FOUND);

    let text = logs.text();
    assert!(
        text.contains("request completed"),
        "nothing was logged: {text}"
    );
    assert!(!text.contains(&token), "the token was logged: {text}");
    assert!(
        text.contains("/api/v1/public/{token}"),
        "route not logged: {text}"
    );
    assert!(
        !text.contains("secret-looking-thing"),
        "an unmatched path was logged: {text}"
    );

    app.cleanup().await;
}
