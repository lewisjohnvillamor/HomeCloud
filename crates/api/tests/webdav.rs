//! The library as a drive. Driven the way file managers drive it.

mod support;

use axum::http::{Request, StatusCode};
use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use serde_json::json;
use support::{TestApp, TestResponse};

struct Drive {
    app: TestApp,
    credentials: String,
}

impl Drive {
    async fn create() -> Option<Self> {
        let app = TestApp::create().await?;
        app.sign_up_owner().await;
        let created = app
            .post_json("/api/v1/auth/devices", json!({ "name": "Laptop" }))
            .await;
        assert_eq!(created.status, StatusCode::OK, "{}", created.text());
        let password = created.json()["password"]
            .as_str()
            .expect("password")
            .to_owned();
        app.forget_session();
        Some(Self {
            app,
            credentials: basic("ada", &password),
        })
    }

    async fn send(
        &self,
        method: &str,
        path: &str,
        headers: &[(&str, &str)],
        body: &[u8],
    ) -> TestResponse {
        let mut request = Request::builder()
            .method(method)
            .uri(format!("/dav{path}"))
            .header("authorization", &self.credentials);
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        self.app
            .send(
                request
                    .body(axum::body::Body::from(body.to_vec()))
                    .expect("request"),
            )
            .await
    }

    async fn put(&self, path: &str, body: &[u8]) -> StatusCode {
        self.send("PUT", path, &[], body).await.status
    }

    fn disk(&self, path: &str) -> Option<Vec<u8>> {
        std::fs::read(self.app.root_path().join(path)).ok()
    }

    async fn count(&self, sql: &str) -> i64 {
        sqlx::query_scalar(sql)
            .fetch_one(&self.app.db.pool)
            .await
            .expect("count")
    }
}

fn basic(name: &str, password: &str) -> String {
    format!("Basic {}", STANDARD.encode(format!("{name}:{password}")))
}

const LOCK: &[u8] = br#"<?xml version="1.0"?><D:lockinfo xmlns:D="DAV:"><D:lockscope><D:exclusive/></D:lockscope><D:locktype><D:write/></D:locktype><D:owner><D:href>Finder</D:href></D:owner></D:lockinfo>"#;

#[tokio::test]
async fn files_go_in_and_come_back_out() {
    let Some(drive) = Drive::create().await else {
        return;
    };

    assert_eq!(
        drive.send("MKCOL", "/Home/Work", &[], b"").await.status,
        StatusCode::CREATED
    );
    assert_eq!(
        drive.put("/Home/Work/A%20%26%20B%3F.txt", b"hello").await,
        StatusCode::CREATED
    );
    assert_eq!(drive.disk("Work/A & B?.txt").expect("on disk"), b"hello");

    let whole = drive
        .send("GET", "/Home/Work/A%20%26%20B%3F.txt", &[], b"")
        .await;
    assert_eq!(
        (whole.status, whole.body.as_slice()),
        (StatusCode::OK, &b"hello"[..])
    );
    let part = drive
        .send(
            "GET",
            "/Home/Work/A%20%26%20B%3F.txt",
            &[("range", "bytes=1-2")],
            b"",
        )
        .await;
    assert_eq!(
        (part.status, part.body.as_slice()),
        (StatusCode::PARTIAL_CONTENT, &b"el"[..])
    );

    let listing = drive
        .send("PROPFIND", "/Home/Work", &[("depth", "1")], b"")
        .await;
    assert_eq!(listing.status.as_u16(), 207);
    let text = listing.text();
    assert!(text.contains("<D:href>/dav/Home/Work/</D:href>"), "{text}");
    assert!(
        text.contains("<D:href>/dav/Home/Work/A%20%26%20B%3F.txt</D:href>"),
        "{text}"
    );
    assert!(
        text.contains("<D:displayname>A &amp; B?.txt</D:displayname>"),
        "{text}"
    );
    assert!(
        text.contains("<D:getcontentlength>5</D:getcontentlength>"),
        "{text}"
    );
    roxmltree::Document::parse(&text).expect("valid XML");

    // What was put in by drive is in the app too, without a scan.
    assert_eq!(
        drive
            .count("SELECT count(*) FROM items WHERE name = 'A & B?.txt' AND parent_id IS NOT NULL")
            .await,
        1
    );

    drive.app.cleanup().await;
}

#[tokio::test]
async fn only_a_device_password_opens_the_drive_and_only_until_it_is_withdrawn() {
    let Some(drive) = Drive::create().await else {
        return;
    };
    let ask = |credentials: Option<String>| {
        let mut request = Request::builder()
            .method("PROPFIND")
            .uri("/dav/")
            .header("depth", "1");
        if let Some(credentials) = credentials {
            request = request.header("authorization", credentials);
        }
        drive
            .app
            .send(request.body(axum::body::Body::empty()).expect("request"))
    };

    let anonymous = ask(None).await;
    assert_eq!(anonymous.status, StatusCode::UNAUTHORIZED);
    assert!(anonymous.headers.contains_key("www-authenticate"));
    let account = ask(Some(basic("Ada", "correct horse battery staple"))).await;
    assert_eq!(
        account.status,
        StatusCode::UNAUTHORIZED,
        "not the account's own password"
    );
    let password =
        String::from_utf8(STANDARD.decode(&drive.credentials[6..]).expect("base64")).expect("text");
    let password = password.split_once(':').expect("pair").1;
    assert_eq!(
        ask(Some(basic("Grace", password))).await.status,
        StatusCode::UNAUTHORIZED
    );
    let mine = ask(Some(drive.credentials.clone())).await;
    assert!(mine.text().contains("/dav/Home/"), "{}", mine.text());

    drive
        .app
        .post_json(
            "/api/v1/auth/login",
            json!({"display_name": "Ada", "password": "correct horse battery staple"}),
        )
        .await;
    let devices = drive.app.get("/api/v1/auth/devices").await.json();
    assert_eq!(devices[0]["name"], "Laptop");
    assert!(devices[0]["last_used_at"].is_string());
    assert!(devices[0].get("password").is_none(), "shown once");
    let id = devices[0]["id"].as_str().expect("id");
    assert_eq!(
        drive
            .app
            .delete(&format!("/api/v1/auth/devices/{id}"))
            .await
            .status,
        StatusCode::NO_CONTENT
    );
    drive.app.forget_session();
    assert_eq!(
        ask(Some(drive.credentials.clone())).await.status,
        StatusCode::UNAUTHORIZED
    );

    drive.app.cleanup().await;
}

#[tokio::test]
async fn nothing_done_by_drive_loses_anything() {
    let Some(drive) = Drive::create().await else {
        return;
    };
    drive.put("/Home/plan.txt", b"first draft").await;
    let versions = "SELECT count(*) FROM content_versions";

    // Written over directly, and over by a program that saves to a
    // temporary file and moves it into place. The document stays the same
    // item throughout, so its links and albums still point at it.
    let id = "SELECT count(DISTINCT id) FROM items WHERE relative_path = 'plan.txt'";
    let original: uuid::Uuid =
        sqlx::query_scalar("SELECT id FROM items WHERE relative_path = 'plan.txt'")
            .fetch_one(&drive.app.db.pool)
            .await
            .expect("id");
    assert_eq!(
        drive.put("/Home/plan.txt", b"second").await,
        StatusCode::NO_CONTENT
    );
    assert_eq!(drive.count(versions).await, 1);
    drive.put("/Home/~tmp", b"third").await;
    let moved = drive
        .send(
            "MOVE",
            "/Home/~tmp",
            &[("destination", "http://nas.local/dav/Home/plan.txt")],
            b"",
        )
        .await;
    assert_eq!(moved.status, StatusCode::NO_CONTENT, "{}", moved.text());
    assert_eq!(drive.disk("plan.txt").expect("file"), b"third");
    assert_eq!(drive.disk("~tmp"), None);
    assert_eq!((drive.count(versions).await, drive.count(id).await), (2, 1));
    let now: uuid::Uuid =
        sqlx::query_scalar("SELECT id FROM items WHERE relative_path = 'plan.txt'")
            .fetch_one(&drive.app.db.pool)
            .await
            .expect("id");
    assert_eq!(now, original);

    // Told not to replace, it does not.
    drive.put("/Home/other.txt", b"other").await;
    let refused = drive
        .send(
            "MOVE",
            "/Home/other.txt",
            &[("destination", "/dav/Home/plan.txt"), ("overwrite", "F")],
            b"",
        )
        .await;
    assert_eq!(refused.status, StatusCode::PRECONDITION_FAILED);
    let refused = drive
        .send("PUT", "/Home/plan.txt", &[("if-none-match", "*")], b"x")
        .await;
    assert_eq!(refused.status, StatusCode::PRECONDITION_FAILED);
    let refused = drive
        .send("PUT", "/Home/plan.txt", &[("if-match", "\"stale\"")], b"x")
        .await;
    assert_eq!(refused.status, StatusCode::PRECONDITION_FAILED);
    assert_eq!(drive.disk("plan.txt").expect("file"), b"third");

    // Deleting is the trash.
    assert_eq!(
        drive
            .send("DELETE", "/Home/plan.txt", &[], b"")
            .await
            .status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(drive.disk("plan.txt"), None);
    assert_eq!(
        drive
            .count("SELECT count(*) FROM items WHERE trashed_at IS NOT NULL")
            .await,
        1
    );

    drive.app.cleanup().await;
}

#[tokio::test]
async fn an_empty_catalog_entry_does_not_cost_a_file_its_contents() {
    let Some(drive) = Drive::create().await else {
        return;
    };
    drive.put("/Home/log.txt", b"").await;
    // Filled by something else since; the catalog still says empty.
    drive.app.put_on_disk("log.txt", b"a week of notes");

    drive.put("/Home/log.txt", b"new").await;

    assert_eq!(
        drive.count("SELECT count(*) FROM content_versions").await,
        1
    );
    // And one that really was empty leaves nothing to keep.
    drive.put("/Home/new.txt", b"").await;
    drive.put("/Home/new.txt", b"now written").await;
    assert_eq!(
        drive.count("SELECT count(*) FROM content_versions").await,
        1
    );

    drive.app.cleanup().await;
}

#[tokio::test]
async fn the_drive_ends_at_the_library() {
    let Some(drive) = Drive::create().await else {
        return;
    };
    let outside = drive.app.root_path().join("../outside.txt");
    std::fs::write(&outside, b"secret").expect("outside");
    drive.put("/Home/a.txt", b"a").await;
    drive.send("DELETE", "/Home/a.txt", &[], b"").await;

    for path in [
        "/Home/../outside.txt",
        "/Home/%2e%2e/outside.txt",
        "/Home/x%2f..%2f..%2foutside.txt",
        "/Home/.homecloud-trash",
        "/Home/.HOMECLOUD-TRASH/",
        "/Elsewhere/a.txt",
    ] {
        for method in ["GET", "PUT", "DELETE", "MKCOL"] {
            let got = drive.send(method, path, &[], b"").await;
            assert!(
                got.status.is_client_error(),
                "{method} {path}: {}",
                got.status
            );
        }
    }
    drive.put("/Home/b.txt", b"b").await;
    for destination in [
        "/dav/Home/../b.txt",
        "/dav/Home/.homecloud-versions/b.txt",
        "/dav/",
        "/etc/b.txt",
        "/dav/Home/no-such/b.txt",
        "/dav/Home",
    ] {
        let got = drive
            .send("MOVE", "/Home/b.txt", &[("destination", destination)], b"")
            .await;
        assert!(
            got.status.is_client_error(),
            "{destination}: {}",
            got.status
        );
    }
    assert!(drive.disk("b.txt").is_some());
    let root = drive
        .send("PROPFIND", "/Home", &[("depth", "1")], b"")
        .await
        .text();
    assert!(!root.contains("homecloud-"), "{root}");
    assert_eq!(std::fs::read(&outside).expect("still there"), b"secret");
    std::fs::remove_file(outside).expect("clean up");

    drive.app.cleanup().await;
}

#[tokio::test]
async fn a_file_open_in_one_program_is_not_changed_by_another() {
    let Some(drive) = Drive::create().await else {
        return;
    };
    // As macOS starts a copy: lock a name that is not there yet.
    let locked = drive
        .send(
            "LOCK",
            "/Home/report.docx",
            &[("depth", "0"), ("timeout", "Second-60")],
            LOCK,
        )
        .await;
    assert_eq!(locked.status, StatusCode::CREATED, "{}", locked.text());
    let token = locked.headers["lock-token"]
        .to_str()
        .expect("token")
        .to_owned();
    assert_eq!(drive.disk("report.docx").expect("reserved"), b"");

    assert_eq!(
        drive.put("/Home/report.docx", b"x").await,
        StatusCode::LOCKED
    );
    assert_eq!(
        drive
            .send("DELETE", "/Home/report.docx", &[], b"")
            .await
            .status,
        StatusCode::LOCKED
    );
    assert_eq!(
        drive
            .send("LOCK", "/Home/report.docx", &[], LOCK)
            .await
            .status,
        StatusCode::LOCKED
    );
    let condition = format!("({token})");
    let written = drive
        .send("PUT", "/Home/report.docx", &[("if", &condition)], b"mine")
        .await;
    assert_eq!(written.status, StatusCode::NO_CONTENT);
    let renewed = drive
        .send("LOCK", "/Home/report.docx", &[("if", &condition)], b"")
        .await;
    assert_eq!(renewed.status, StatusCode::OK);

    assert_eq!(
        drive
            .send(
                "UNLOCK",
                "/Home/report.docx",
                &[("lock-token", &token)],
                b""
            )
            .await
            .status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        drive.put("/Home/report.docx", b"anyone").await,
        StatusCode::NO_CONTENT
    );

    drive.app.cleanup().await;
}

#[tokio::test]
async fn a_copied_file_keeps_its_date() {
    let Some(drive) = Drive::create().await else {
        return;
    };
    let sent = drive
        .send(
            "PUT",
            "/Home/old.jpg",
            &[("x-oc-mtime", "1000000000")],
            b"x",
        )
        .await;
    assert_eq!(sent.headers["x-oc-mtime"], "accepted");
    let modified = |drive: &Drive| {
        std::fs::metadata(drive.app.root_path().join("old.jpg"))
            .expect("file")
            .modified()
            .expect("time")
            .duration_since(std::time::UNIX_EPOCH)
            .expect("after")
            .as_secs()
    };
    assert_eq!(modified(&drive), 1_000_000_000);

    // Windows sets it afterwards instead, and fails the copy on an error.
    let patched = drive.send("PROPPATCH", "/Home/old.jpg", &[], br#"<?xml version="1.0"?><D:propertyupdate xmlns:D="DAV:" xmlns:Z="urn:schemas-microsoft-com:"><D:set><D:prop><Z:Win32LastModifiedTime>Tue, 02 Jan 2001 03:04:05 GMT</Z:Win32LastModifiedTime><Z:Win32FileAttributes>00000020</Z:Win32FileAttributes></D:prop></D:set></D:propertyupdate>"#).await;
    assert_eq!(patched.status.as_u16(), 207);
    assert!(patched.text().contains("200 OK"), "{}", patched.text());
    assert_eq!(modified(&drive), 978_404_645);

    drive.app.cleanup().await;
}
