//! Ask your library, with the owner's own key (ADR 0008).
//!
//! A fake provider stands in for Anthropic or an OpenAI-compatible
//! server, and records exactly what HomeCloud sent it. Most of these
//! tests are about that: what leaves the server, and what is allowed to
//! come back.

mod support;

use std::sync::{Arc, Mutex};

use axum::http::{HeaderMap, StatusCode};
use homecloud_ai::remote::{ApiKey, Provider, QuestionReader, RemoteConfig, Url};
use serde_json::{json, Value};
use support::{TestApp, TestResponse};
use uuid::Uuid;

const KEY: &str = "sk-test-do-not-leak-0123456789";

/// One request the fake provider received.
#[derive(Clone)]
struct Received {
    path: String,
    headers: HeaderMap,
    body: String,
}

/// A provider on a local port that answers every request the same way.
struct FakeProvider {
    url: String,
    received: Arc<Mutex<Vec<Received>>>,
}

impl FakeProvider {
    async fn start(status: StatusCode, reply: Value) -> Self {
        let received: Arc<Mutex<Vec<Received>>> = Arc::default();
        let log = received.clone();
        let app = axum::Router::new().fallback(move |request: axum::extract::Request| {
            let log = log.clone();
            let reply = reply.clone();
            async move {
                let path = request.uri().path().to_owned();
                let headers = request.headers().clone();
                let body = axum::body::to_bytes(request.into_body(), 1 << 20)
                    .await
                    .unwrap_or_default();
                log.lock().unwrap().push(Received {
                    path,
                    headers,
                    body: String::from_utf8_lossy(&body).into_owned(),
                });
                (status, axum::Json(reply))
            }
        });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("a free port");
        let address = listener.local_addr().expect("an address");
        tokio::spawn(async move {
            axum::serve(listener, app).await.ok();
        });
        Self {
            url: format!("http://{address}"),
            received,
        }
    }

    /// An Anthropic provider whose model understood the question as this.
    async fn anthropic_answering(filters: Value) -> Self {
        Self::start(
            StatusCode::OK,
            json!({
                "id": "msg_test",
                "type": "message",
                "role": "assistant",
                "model": "claude-opus-5-5",
                "stop_reason": "end_turn",
                "content": [
                    { "type": "thinking", "thinking": "" },
                    { "type": "text", "text": filters.to_string() }
                ]
            }),
        )
        .await
    }

    fn requests(&self) -> Vec<Received> {
        self.received.lock().unwrap().clone()
    }

    fn reader(&self, provider: Provider) -> Arc<QuestionReader> {
        let base = match provider {
            Provider::Anthropic => self.url.clone(),
            Provider::OpenAiCompatible => format!("{}/v1", self.url),
        };
        Arc::new(
            QuestionReader::new(RemoteConfig {
                provider,
                base_url: Url::parse(&base).unwrap(),
                model: match provider {
                    Provider::Anthropic => "claude-opus-5-5".into(),
                    Provider::OpenAiCompatible => "local-model".into(),
                },
                key: ApiKey::new(KEY),
            })
            .expect("a client"),
        )
    }
}

async fn app_with(reader: Option<Arc<QuestionReader>>) -> Option<TestApp> {
    TestApp::create_with(|settings| homecloud_api::app::AppSettings {
        remote: reader,
        ..settings
    })
    .await
}

async fn put_ai(app: &TestApp, library: &str, body: Value) -> TestResponse {
    app.send(
        axum::http::Request::builder()
            .method("PUT")
            .uri(format!("/api/v1/libraries/{library}/ai"))
            .header(axum::http::header::CONTENT_TYPE, "application/json")
            .body(axum::body::Body::from(body.to_string()))
            .expect("valid request"),
    )
    .await
}

async fn ask(app: &TestApp, library: &str, question: &str) -> TestResponse {
    app.post_json(
        &format!("/api/v1/libraries/{library}/ask"),
        json!({ "question": question }),
    )
    .await
}

fn names(response: &TestResponse) -> Vec<String> {
    response.json()["results"]
        .as_array()
        .expect("results")
        .iter()
        .map(|hit| hit["name"].as_str().unwrap_or_default().to_owned())
        .collect()
}

async fn set_taken(app: &TestApp, library: &str, name: &str, taken: &str) {
    sqlx::query("UPDATE items SET taken_at = $3::timestamptz WHERE library_id = $1 AND name = $2")
        .bind(Uuid::parse_str(library).unwrap())
        .bind(name)
        .bind(taken)
        .execute(&app.db.pool)
        .await
        .expect("set the capture date");
}

/// Two photographs of a dog, a year apart, a video, and a document with
/// the word in it. The file names are private on purpose: none of them
/// may reach the provider.
async fn library_with_a_dog(app: &TestApp) -> String {
    app.sign_up_owner().await;
    let library = app.library_id().await;

    app.put_on_disk("Sardinia trip/IMG_dog_beach.jpg", b"\xFF\xD8\xFF\xE0 a");
    app.put_on_disk("Sardinia trip/IMG_dog_old.jpg", b"\xFF\xD8\xFF\xE0 b");
    app.put_on_disk(
        "Sardinia trip/dog_swimming.mp4",
        b"\x00\x00\x00\x18ftypmp42",
    );
    app.put_on_disk("dog licence.txt", b"Renewal due in March.");
    app.scan(&library).await;

    set_taken(app, &library, "IMG_dog_beach.jpg", "2026-07-14T10:00:00Z").await;
    set_taken(app, &library, "IMG_dog_old.jpg", "2025-07-14T10:00:00Z").await;
    set_taken(app, &library, "dog_swimming.mp4", "2026-07-15T10:00:00Z").await;

    library
}

#[tokio::test]
async fn without_a_provider_the_server_says_so_and_refuses_to_turn_it_on() {
    let Some(app) = app_with(None).await else {
        return;
    };
    app.sign_up_owner().await;
    let library = app.library_id().await;

    let settings = app.get(&format!("/api/v1/libraries/{library}/ai")).await;
    assert_eq!(settings.json()["remote_available"], false);
    assert_eq!(settings.json()["ask_remote"], false);
    assert!(settings.json().get("remote_host").is_none());

    let turned_on = put_ai(&app, &library, json!({ "ask_remote": true })).await;
    assert_eq!(
        turned_on.status,
        StatusCode::CONFLICT,
        "{}",
        turned_on.text()
    );

    app.cleanup().await;
}

#[tokio::test]
async fn a_configured_provider_stays_off_until_the_owner_turns_it_on() {
    let provider = FakeProvider::anthropic_answering(json!({ "words": "dog" })).await;
    let Some(app) = app_with(Some(provider.reader(Provider::Anthropic))).await else {
        return;
    };
    let library = library_with_a_dog(&app).await;

    let settings = app.get(&format!("/api/v1/libraries/{library}/ai")).await;
    assert_eq!(settings.json()["remote_available"], true);
    assert_eq!(settings.json()["ask_remote"], false);
    assert_eq!(settings.json()["remote_provider"], "Anthropic");
    assert_eq!(settings.json()["remote_model"], "claude-opus-5-5");
    assert_eq!(settings.json()["remote_host"], "127.0.0.1");
    assert!(!settings.text().contains(KEY), "the key is never returned");

    let refused = ask(&app, &library, "my dog").await;
    assert_eq!(refused.status, StatusCode::CONFLICT, "{}", refused.text());
    assert!(provider.requests().is_empty(), "nothing left the server");

    app.cleanup().await;
}

#[tokio::test]
async fn a_question_becomes_filters_and_only_the_question_leaves() {
    let provider = FakeProvider::anthropic_answering(json!({
        "words": "dog",
        "kind": "photos",
        "from": "2026-06-01",
        "to": "2026-08-31"
    }))
    .await;
    let Some(app) = app_with(Some(provider.reader(Provider::Anthropic))).await else {
        return;
    };
    let library = library_with_a_dog(&app).await;
    let on = put_ai(&app, &library, json!({ "ask_remote": true })).await;
    assert_eq!(on.status, StatusCode::OK, "{}", on.text());
    assert_eq!(on.json()["ask_remote"], true);

    let response = ask(&app, &library, "photos of the dog last summer").await;

    assert_eq!(response.status, StatusCode::OK, "{}", response.text());
    // Only the photograph from this summer: not last year's, not the
    // video, not the document.
    assert_eq!(names(&response), ["IMG_dog_beach.jpg"]);
    // What was understood is shown, so a wrong reading is visible.
    assert_eq!(
        response.json()["understood"],
        json!({ "words": "dog", "kind": "photos", "from": "2026-06-01", "to": "2026-08-31" })
    );

    let sent = provider.requests();
    assert_eq!(sent.len(), 1);
    let request = &sent[0];
    assert_eq!(request.path, "/v1/messages");
    assert_eq!(request.headers["x-api-key"], KEY);
    assert_eq!(request.headers["anthropic-version"], "2026-10-21");
    assert!(request.body.contains("photos of the dog last summer"));
    for private in [
        "IMG_dog_beach",
        "IMG_dog_old",
        "dog_swimming",
        "Sardinia",
        "licence",
        "Renewal",
    ] {
        assert!(
            !request.body.contains(private),
            "{private} must not leave the server: {}",
            request.body
        );
    }

    app.cleanup().await;
}

#[tokio::test]
async fn a_question_about_only_a_time_lists_what_fits() {
    let provider = FakeProvider::anthropic_answering(json!({
        "words": "",
        "kind": "videos",
        "from": "2026-07-01",
        "to": "2026-07-31"
    }))
    .await;
    let Some(app) = app_with(Some(provider.reader(Provider::Anthropic))).await else {
        return;
    };
    let library = library_with_a_dog(&app).await;
    put_ai(&app, &library, json!({ "ask_remote": true })).await;

    let response = ask(&app, &library, "videos from July").await;

    assert_eq!(response.status, StatusCode::OK, "{}", response.text());
    assert_eq!(names(&response), ["dog_swimming.mp4"]);
    assert_eq!(response.json()["results"][0]["matched"], "filters");

    app.cleanup().await;
}

#[tokio::test]
async fn an_openai_compatible_server_is_asked_the_same_way() {
    let provider = FakeProvider::start(
        StatusCode::OK,
        json!({
            "choices": [{
                "finish_reason": "stop",
                "message": { "role": "assistant", "content": "{\"words\":\"licence\",\"kind\":\"documents\",\"from\":null,\"to\":null}" }
            }]
        }),
    )
    .await;
    let Some(app) = app_with(Some(provider.reader(Provider::OpenAiCompatible))).await else {
        return;
    };
    let library = library_with_a_dog(&app).await;
    put_ai(&app, &library, json!({ "ask_remote": true })).await;

    let response = ask(&app, &library, "where is the dog licence?").await;

    assert_eq!(response.status, StatusCode::OK, "{}", response.text());
    assert_eq!(names(&response), ["dog licence.txt"]);
    let request = &provider.requests()[0];
    assert_eq!(request.path, "/v1/chat/completions");
    assert_eq!(request.headers["authorization"], format!("Bearer {KEY}"));

    app.cleanup().await;
}

#[tokio::test]
async fn a_failing_provider_offers_ordinary_search_and_never_echoes_the_key() {
    let provider = FakeProvider::start(
        StatusCode::UNAUTHORIZED,
        json!({ "error": { "message": format!("invalid x-api-key {KEY}") } }),
    )
    .await;
    let Some(app) = app_with(Some(provider.reader(Provider::Anthropic))).await else {
        return;
    };
    let library = library_with_a_dog(&app).await;
    put_ai(&app, &library, json!({ "ask_remote": true })).await;

    let response = ask(&app, &library, "my dog").await;

    assert_eq!(response.status, StatusCode::SERVICE_UNAVAILABLE);
    assert!(response.text().contains("key"), "{}", response.text());
    assert!(
        response.text().contains("ordinary search"),
        "a recovery: {}",
        response.text()
    );
    assert!(!response.text().contains(KEY));

    app.cleanup().await;
}

#[tokio::test]
async fn a_question_is_a_sentence_not_a_document() {
    let provider = FakeProvider::anthropic_answering(json!({ "words": "dog" })).await;
    let Some(app) = app_with(Some(provider.reader(Provider::Anthropic))).await else {
        return;
    };
    let library = library_with_a_dog(&app).await;
    put_ai(&app, &library, json!({ "ask_remote": true })).await;

    let long = "a".repeat(301);
    assert_eq!(
        ask(&app, &library, &long).await.status,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        ask(&app, &library, "   ").await.status,
        StatusCode::BAD_REQUEST
    );
    assert!(provider.requests().is_empty());

    app.cleanup().await;
}

#[tokio::test]
async fn turning_private_ai_off_turns_asking_off_too() {
    let provider = FakeProvider::anthropic_answering(json!({ "words": "dog" })).await;
    let Some(app) = app_with(Some(provider.reader(Provider::Anthropic))).await else {
        return;
    };
    let library = library_with_a_dog(&app).await;
    put_ai(
        &app,
        &library,
        json!({ "profile": "text", "ask_remote": true }),
    )
    .await;

    let off = put_ai(&app, &library, json!({ "profile": "off" })).await;

    assert_eq!(off.status, StatusCode::OK, "{}", off.text());
    assert_eq!(off.json()["ask_remote"], false);
    assert_eq!(
        ask(&app, &library, "my dog").await.status,
        StatusCode::CONFLICT
    );

    app.cleanup().await;
}

#[tokio::test]
async fn asking_needs_a_session() {
    let provider = FakeProvider::anthropic_answering(json!({ "words": "dog" })).await;
    let Some(app) = app_with(Some(provider.reader(Provider::Anthropic))).await else {
        return;
    };
    let library = library_with_a_dog(&app).await;
    put_ai(&app, &library, json!({ "ask_remote": true })).await;
    app.forget_session();

    assert_eq!(
        ask(&app, &library, "my dog").await.status,
        StatusCode::UNAUTHORIZED
    );
    assert!(provider.requests().is_empty());

    app.cleanup().await;
}
