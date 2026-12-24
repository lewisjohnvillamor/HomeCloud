//! The API as the one door: pages come from the web server, files do not.

mod support;

use axum::body::Body;
use axum::http::{HeaderMap, Request, StatusCode};
use axum::routing::any;
use axum::Router;
use tower::ServiceExt;

/// A web server that says what it was asked and with what.
async fn web_server() -> reqwest::Url {
    let app = Router::new().fallback(any(|request: Request<Body>| async move {
        let headers: &HeaderMap = request.headers();
        let secret = headers.contains_key("cookie") || headers.contains_key("authorization");
        (
            [
                ("content-security-policy", "default-src 'self'"),
                ("x-from", "web"),
            ],
            format!("page {} secret={secret}", request.uri()),
        )
    }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let address = listener.local_addr().expect("address");
    tokio::spawn(async move { axum::serve(listener, app).await });
    format!("http://{address}").parse().expect("url")
}

async fn ask(door: &Router, method: &str, path: &str) -> (StatusCode, HeaderMap, String) {
    let request = Request::builder()
        .method(method)
        .uri(path)
        .header("cookie", "homecloud_session=secret")
        .body(Body::empty())
        .expect("request");
    let response = door.clone().oneshot(request).await.expect("answer");
    let (parts, body) = response.into_parts();
    let body = axum::body::to_bytes(body, 1 << 20).await.expect("body");
    (
        parts.status,
        parts.headers,
        String::from_utf8_lossy(&body).into_owned(),
    )
}

#[tokio::test]
async fn pages_come_from_the_web_server_and_everything_else_is_answered_here() {
    let api = Router::new().fallback(any(|| async { "api" }));
    let door = homecloud_api::front::with_pages(api, web_server().await).expect("door");

    let (status, headers, body) = ask(&door, "GET", "/files?path=a%20b").await;
    assert_eq!(
        (status, body.as_str()),
        (StatusCode::OK, "page /files?path=a%20b secret=false")
    );
    // The page's own policy, not the API's, which would stop it running.
    assert_eq!(headers["content-security-policy"], "default-src 'self'");

    for path in ["/api/v1/session", "/dav/Home/x", "/health/live"] {
        assert_eq!(ask(&door, "GET", path).await.2, "api", "{path}");
    }
    assert_eq!(ask(&door, "PROPFIND", "/dav/").await.2, "api");
    assert_eq!(
        ask(&door, "POST", "/files").await.0,
        StatusCode::METHOD_NOT_ALLOWED
    );
}

#[tokio::test]
async fn files_still_work_while_the_web_server_is_away() {
    let api = Router::new().fallback(any(|| async { "api" }));
    let nobody = "http://127.0.0.1:9".parse().expect("url");
    let door = homecloud_api::front::with_pages(api, nobody).expect("door");

    let (status, _, body) = ask(&door, "GET", "/").await;
    assert_eq!(status, StatusCode::BAD_GATEWAY);
    assert!(body.contains("Try again"), "{body}");
    assert_eq!(ask(&door, "GET", "/api/x").await.2, "api");
}
