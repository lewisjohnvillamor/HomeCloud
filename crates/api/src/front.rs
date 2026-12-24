//! One door for everything (ADR 0009).
//!
//! With `HOMECLOUD_WEB_ORIGIN` set, this server is the one people reach:
//! it answers for files and data itself and fetches pages from the web
//! server. The other way round, which is how it used to be deployed,
//! every photo and upload went through the web server as well, and that
//! keeps only the first 10 MB of a request. Nothing larger could be sent
//! in one, and a file manager cannot send a file any other way.

use axum::body::Body;
use axum::extract::Request;
use axum::http::{header, HeaderMap, HeaderName, Method, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::Router;
use futures::TryStreamExt;
use tower::ServiceExt;

/// What this server answers itself. Everything else is a page.
const OWN: [&str; 3] = ["/api", "/dav", "/health"];

/// Headers about one connection, which must not be carried to another.
const HOP_BY_HOP: [HeaderName; 7] = [
    header::CONNECTION,
    header::PROXY_AUTHENTICATE,
    header::PROXY_AUTHORIZATION,
    header::TE,
    header::TRAILER,
    header::TRANSFER_ENCODING,
    header::UPGRADE,
];

fn is_own(path: &str) -> bool {
    OWN.iter().any(|prefix| {
        path.strip_prefix(prefix)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
    })
}

/// Puts `api` in front of the web server at `web`.
pub fn with_pages(api: Router, web: reqwest::Url) -> Result<Router, reqwest::Error> {
    // Something has to be chosen even though this only speaks plain HTTP,
    // to a server beside this one. An error is that it already was.
    let _ = rustls::crypto::ring::default_provider().install_default();
    let client = reqwest::Client::builder()
        // A page that redirects is telling the browser, not this server.
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(std::time::Duration::from_secs(5))
        .timeout(std::time::Duration::from_secs(60))
        .no_proxy()
        .build()?;

    Ok(Router::new().fallback(move |request: Request| {
        let (api, client, web) = (api.clone(), client.clone(), web.clone());
        async move {
            if is_own(request.uri().path()) {
                match api.oneshot(request).await {
                    Ok(response) => response,
                    Err(never) => match never {},
                }
            } else {
                page(&client, web, request).await
            }
        }
    }))
}

async fn page(client: &reqwest::Client, web: reqwest::Url, request: Request) -> Response {
    // Pages are only read. Changing anything is the API's.
    if !matches!(*request.method(), Method::GET | Method::HEAD) {
        return StatusCode::METHOD_NOT_ALLOWED.into_response();
    }

    let mut headers = request.headers().clone();
    strip(&mut headers);
    // The page needs neither: it is the same for everyone, and asks this
    // server for anything about a person once it is in the browser.
    headers.remove(header::COOKIE);
    headers.remove(header::AUTHORIZATION);
    headers.remove(header::HOST);

    let sent = client
        .request(request.method().clone(), address(web, request.uri()))
        .headers(headers)
        .send()
        .await;
    match sent {
        Ok(answer) => {
            let status = answer.status();
            let mut headers = answer.headers().clone();
            strip(&mut headers);
            let mut response = Response::new(Body::from_stream(
                answer.bytes_stream().map_err(std::io::Error::other),
            ));
            *response.status_mut() = status;
            *response.headers_mut() = headers;
            response
        }
        Err(error) => {
            tracing::warn!(error = %error, "the web server did not answer");
            (
                StatusCode::BAD_GATEWAY,
                [(header::RETRY_AFTER, "5")],
                "HomeCloud is starting, or its web server is not running. Try again in a moment.\n",
            )
                .into_response()
        }
    }
}

/// The page's address on the web server. Only the path and query are the
/// visitor's: the host is always the configured one, whatever was asked.
fn address(mut web: reqwest::Url, asked: &Uri) -> reqwest::Url {
    web.set_path(asked.path());
    web.set_query(asked.query());
    web
}

fn strip(headers: &mut HeaderMap) {
    for name in &HOP_BY_HOP {
        headers.remove(name);
    }
    headers.remove("keep-alive");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_is_whatever_is_not_this_servers_own() {
        for own in [
            "/api",
            "/api/v1/session",
            "/dav",
            "/dav/Home/a.txt",
            "/health/live",
        ] {
            assert!(is_own(own), "{own}");
        }
        for page in ["/", "/files", "/davenport", "/apiary", "/_next/static/x.js"] {
            assert!(!is_own(page), "{page}");
        }
    }

    #[test]
    fn a_visitor_cannot_choose_which_server_is_asked() {
        let web = reqwest::Url::parse("http://web:3000").expect("url");
        for asked in [
            "//evil.example/x",
            "/@evil.example/",
            "/\\evil.example",
            "/files?path=a",
        ] {
            let Ok(asked) = asked.parse::<Uri>() else {
                continue;
            };
            let to = address(web.clone(), &asked);
            assert_eq!(
                (to.host_str(), to.port()),
                (Some("web"), Some(3000)),
                "{asked}"
            );
        }
    }
}
