//! Members who may look and not change, storage limits, and deleting
//! forever.

mod support;

use std::collections::BTreeSet;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use base64::Engine;
use serde_json::{json, Value};
use support::TestApp;

/// Someone invited to the owner's library, and both sessions.
struct Guest {
    app: TestApp,
    library: String,
    owner: Option<String>,
    guest: Option<String>,
    guest_id: String,
}

impl Guest {
    async fn invited_as(role: &str) -> Option<Self> {
        let app = TestApp::create().await?;
        app.sign_up_owner().await;
        let library = app.library_id().await;
        let owner = app.session_cookie();
        let made = app
            .post_json(
                &format!("/api/v1/libraries/{library}/invitations"),
                json!({ "role": role }),
            )
            .await;
        assert_eq!(made.status, StatusCode::OK, "{}", made.text());
        app.forget_session();
        let token = made.json()["token"].as_str().expect("token").to_owned();
        app.post_json(
            &format!("/api/v1/invitations/{token}/accept"),
            json!({ "display_name": "Grace", "password": "a perfectly good passphrase" }),
        )
        .await;
        let guest = app.session_cookie();
        let members = app
            .get(&format!("/api/v1/libraries/{library}/members"))
            .await
            .json();
        let me = members
            .as_array()
            .expect("members")
            .iter()
            .find(|m| m["is_you"] == true)
            .expect("me")
            .clone();
        assert_eq!(me["role"], role);
        Some(Self {
            guest_id: me["user_id"].as_str().expect("id").to_owned(),
            app,
            library,
            owner,
            guest,
        })
    }

    fn as_owner(&self) {
        self.app.use_session(self.owner.clone());
    }
    fn as_guest(&self) {
        self.app.use_session(self.guest.clone());
    }

    async fn set(&self, role: &str, limit: Option<i64>) {
        self.as_owner();
        let done = self
            .call(
                "PUT",
                &format!(
                    "/api/v1/libraries/{}/members/{}",
                    self.library, self.guest_id
                ),
                json!({ "role": role, "storage_limit_bytes": limit }),
            )
            .await;
        assert_eq!(done.0, StatusCode::NO_CONTENT, "{}", done.1);
        self.as_guest();
    }

    async fn call(&self, method: &str, path: &str, body: Value) -> (StatusCode, Value) {
        let request = Request::builder()
            .method(method)
            .uri(path)
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .expect("request");
        let response = self.app.send(request).await;
        (
            response.status,
            serde_json::from_slice(&response.body).unwrap_or(Value::Null),
        )
    }

    async fn send_file(&self, name: &str, bytes: usize) -> (StatusCode, Value) {
        let request = Request::builder()
            .method("POST")
            .uri(format!(
                "/api/v1/libraries/{}/upload?path={name}",
                self.library
            ))
            .body(Body::from(vec![b'x'; bytes]))
            .expect("request");
        let response = self.app.send(request).await;
        (
            response.status,
            serde_json::from_slice(&response.body).unwrap_or(Value::Null),
        )
    }

    async fn used(&self) -> i64 {
        let members = self
            .app
            .get(&format!("/api/v1/libraries/{}/members", self.library))
            .await
            .json();
        members
            .as_array()
            .expect("members")
            .iter()
            .find(|m| m["user_id"] == self.guest_id.as_str())
            .expect("guest")["used_bytes"]
            .as_i64()
            .expect("used")
    }
}

/// Routes that change something and that a view-only member may use: their
/// own account, their own favourites, and what needs no membership.
const ALLOWED: &[&str] = &[
    "/api/v1/setup",
    "/api/v1/auth/",
    "/api/v1/libraries/{library}/ask",
    "/api/v1/items/{item}/favorite",
    "/api/v1/invitations/{token}/accept",
    "/api/v1/public/",
    "/api/v1/tv/pairings",
];

#[tokio::test]
async fn someone_who_may_only_look_is_refused_every_change() {
    let Some(world) = Guest::invited_as("viewer").await else {
        return;
    };
    let library = world.library.clone();
    world.as_owner();
    let file = world.send_file("plan.txt", 5).await.1["id"]
        .as_str()
        .expect("file")
        .to_owned();
    let trashed = world.send_file("old.txt", 5).await.1["id"]
        .as_str()
        .expect("old")
        .to_owned();
    world
        .call("DELETE", &format!("/api/v1/items/{trashed}"), json!({}))
        .await;
    let folder = world
        .call(
            "POST",
            &format!("/api/v1/libraries/{library}/folders"),
            json!({ "path": "in" }),
        )
        .await
        .1["id"]
        .as_str()
        .expect("folder")
        .to_owned();
    let album = world
        .call(
            "POST",
            &format!("/api/v1/libraries/{library}/albums"),
            json!({ "name": "A" }),
        )
        .await
        .1["id"]
        .as_str()
        .expect("album")
        .to_owned();
    let share = world
        .call("POST", &format!("/api/v1/items/{file}/shares"), json!({}))
        .await
        .1["id"]
        .as_str()
        .expect("share")
        .to_owned();
    let link = world
        .call(
            "POST",
            &format!("/api/v1/items/{folder}/upload-requests"),
            json!({ "title": "x" }),
        )
        .await
        .1["id"]
        .as_str()
        .expect("link")
        .to_owned();
    let invitation = world
        .call(
            "POST",
            &format!("/api/v1/libraries/{library}/invitations"),
            json!({}),
        )
        .await
        .1["id"]
        .as_str()
        .expect("invitation")
        .to_owned();
    let before = world
        .app
        .get(&format!("/api/v1/libraries/{library}/browse"))
        .await
        .text();
    let none = "00000000-0000-4000-8000-000000000000";
    world.as_guest();

    // Every route that is not only read, from the table the server uses.
    let table = include_str!("../src/app.rs");
    let mut tried = BTreeSet::new();
    let mut wrong = Vec::new();
    for route in table.split(".route(").skip(1) {
        let path = route.split('"').nth(1).expect("a path");
        // The drive has its own test below.
        if path.starts_with("/dav") || path.starts_with("/health") {
            continue;
        }
        let handler = &route[path.len()..];
        for (method, marker) in [
            ("POST", "post("),
            ("PUT", "put("),
            ("PATCH", "patch("),
            ("DELETE", "delete("),
        ] {
            let changes = handler
                .match_indices(marker)
                .any(|(at, _)| !handler[..at].ends_with(|c: char| c.is_alphanumeric() || c == '_'));
            if !changes || ALLOWED.iter().any(|allowed| path.starts_with(allowed)) {
                continue;
            }
            let item = if path.ends_with("/restore") && !path.contains("versions")
                || path.ends_with("/forever")
            {
                &trashed
            } else if path.ends_with("/upload-requests") {
                &folder
            } else {
                &file
            };
            let real = path
                .replace("{library}", &library)
                .replace("{item}", item)
                .replace("{album}", &album)
                .replace("{share}", &share)
                .replace("{invitation}", &invitation)
                .replace("{member}", &world.guest_id)
                .replace("{version}", none)
                .replace("{device}", none)
                .replace("{code}", "ABC123")
                .replace("{key}", "trip")
                .replace(
                    "{id}",
                    if path.contains("upload-requests") {
                        &link
                    } else {
                        none
                    },
                );
            let real = match path {
                "/api/v1/libraries/{library}/upload" => format!("{real}?path=new.txt"),
                "/api/v1/uploads/{id}" => {
                    format!("{real}?offset=0")
                }
                _ => real,
            };
            assert!(!real.contains('{'), "{path}: say what to try it with");
            // Everything any of them asks for, so none is refused for
            // being incomplete before it is refused for who is asking.
            let (status, answer) = world.call(method, &real, json!({
                "path": "elsewhere.txt", "name": "B", "title": "B", "items": [file], "library_id": library,
                "size_bytes": 5, "role": "member", "storage_limit_bytes": null,
                "folders": null, "key": "trip",
                "folder": "in", "hashes": [], "files": [], "profile": "basic", "device_name": "p",
                "code": "ABC123", "kind": "trip", "sent": 0, "uploaded": 0, "label": "p",
            })).await;
            let hidden = status == StatusCode::NOT_FOUND
                && (real.contains(none)
                    || path.ends_with("{share}")
                    || path.ends_with("{invitation}"));
            if status != StatusCode::FORBIDDEN && !hidden {
                wrong.push(format!("{method} {path}: {status} {answer}"));
            }
            tried.insert(format!("{method} {path}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    assert!(
        tried.len() >= 30,
        "only {} routes were found: {tried:#?}",
        tried.len()
    );

    // And nothing happened.
    world.as_owner();
    assert_eq!(
        world
            .app
            .get(&format!("/api/v1/libraries/{library}/browse"))
            .await
            .text(),
        before
    );
    assert_eq!(
        world
            .app
            .get(&format!("/api/v1/libraries/{library}/shares"))
            .await
            .json()
            .as_array()
            .map(Vec::len),
        Some(1)
    );

    // Looking, and what is only theirs, still work.
    world.as_guest();
    assert_eq!(
        world
            .app
            .get(&format!("/api/v1/items/{file}/content"))
            .await
            .text(),
        "xxxxx"
    );
    assert_eq!(
        world
            .call("PUT", &format!("/api/v1/items/{file}/favorite"), json!({}))
            .await
            .0,
        StatusCode::OK
    );

    world.app.cleanup().await;
}

#[tokio::test]
async fn the_network_drive_is_read_only_for_someone_who_may_only_look() {
    let Some(world) = Guest::invited_as("viewer").await else {
        return;
    };
    std::fs::write(world.app.root_path().join("plan.txt"), b"plan").expect("write");
    let password = world
        .call("POST", "/api/v1/auth/devices", json!({ "name": "mac" }))
        .await
        .1["password"]
        .as_str()
        .expect("password")
        .to_owned();
    let login = base64::engine::general_purpose::STANDARD.encode(format!("Grace:{password}"));
    for (method, allowed) in [
        ("GET", true),
        ("PROPFIND", true),
        ("PUT", false),
        ("DELETE", false),
        ("MKCOL", false),
        ("MOVE", false),
        ("COPY", false),
        ("LOCK", false),
        ("UNLOCK", false),
        ("PROPPATCH", false),
    ] {
        let request = Request::builder()
            .method(method)
            .uri("/dav/Home/plan.txt")
            .header("authorization", format!("Basic {login}"))
            .header("depth", "0")
            .header("destination", "/dav/Home/other.txt")
            .body(Body::empty())
            .expect("request");
        let status = world.app.send(request).await.status;
        assert_eq!(
            status != StatusCode::FORBIDDEN,
            allowed,
            "{method}: {status}"
        );
    }
    assert_eq!(
        std::fs::read(world.app.root_path().join("plan.txt")).expect("still"),
        b"plan"
    );
    world.app.cleanup().await;
}

#[tokio::test]
async fn being_made_view_only_ends_the_links_they_made() {
    let Some(world) = Guest::invited_as("member").await else {
        return;
    };
    let file = world.send_file("a.txt", 5).await.1["id"]
        .as_str()
        .expect("file")
        .to_owned();
    let share = world
        .call("POST", &format!("/api/v1/items/{file}/shares"), json!({}))
        .await
        .1["token"]
        .as_str()
        .expect("token")
        .to_owned();
    let upload = world
        .call(
            "POST",
            "/api/v1/uploads",
            json!({ "library_id": world.library, "path": "b.txt", "size_bytes": 0 }),
        )
        .await
        .1["id"]
        .as_str()
        .expect("upload")
        .to_owned();

    world.set("viewer", None).await;

    assert_eq!(
        world
            .app
            .get(&format!("/api/v1/public/{share}"))
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        world
            .call(
                "POST",
                &format!("/api/v1/uploads/{upload}/complete"),
                json!({})
            )
            .await
            .0,
        StatusCode::NOT_FOUND
    );

    // The owner is not theirs to demote, nor anyone a second owner.
    world.as_owner();
    let path = format!(
        "/api/v1/libraries/{}/members/{}",
        world.library, world.guest_id
    );
    assert_eq!(
        world
            .call(
                "PUT",
                &path,
                json!({ "role": "owner", "storage_limit_bytes": null })
            )
            .await
            .0,
        StatusCode::BAD_REQUEST
    );
    assert!(
        world
            .call("PUT", &path, json!({ "role": "member" }))
            .await
            .0
            .is_client_error(),
        "a limit left out is not a limit lifted"
    );
    world.app.cleanup().await;
}

#[tokio::test]
async fn a_storage_limit_holds_however_the_bytes_arrive() {
    let Some(world) = Guest::invited_as("member").await else {
        return;
    };
    world.as_owner();
    world.send_file("the-owners.txt", 5_000).await;
    world.set("member", Some(1_000)).await;
    assert_eq!(world.used().await, 0, "someone else's files are not theirs");

    let (status, file) = world.send_file("a.txt", 600).await;
    assert_eq!(status, StatusCode::OK);
    let id = file["id"].as_str().expect("id").to_owned();

    // Plain, in pieces, as a copy, over an existing file, and through a
    // link they made.
    let (status, answer) = world.send_file("b.txt", 600).await;
    assert_eq!(status, StatusCode::INSUFFICIENT_STORAGE, "{answer}");
    let begin =
        |bytes: usize| json!({ "library_id": world.library, "path": "c.txt", "size_bytes": bytes });
    assert_eq!(
        world.call("POST", "/api/v1/uploads", begin(600)).await.0,
        StatusCode::INSUFFICIENT_STORAGE
    );
    assert_eq!(
        world
            .call(
                "POST",
                &format!("/api/v1/items/{id}/copy"),
                json!({ "path": "d.txt" })
            )
            .await
            .0,
        StatusCode::INSUFFICIENT_STORAGE
    );
    let replace = Request::builder()
        .method("PUT")
        .uri(format!("/api/v1/items/{id}/content"))
        .body(Body::from(vec![b'y'; 600]))
        .expect("request");
    assert_eq!(
        world.app.send(replace).await.status,
        StatusCode::INSUFFICIENT_STORAGE
    );
    let folder = world
        .call(
            "POST",
            &format!("/api/v1/libraries/{}/folders", world.library),
            json!({ "path": "in" }),
        )
        .await
        .1["id"]
        .as_str()
        .expect("folder")
        .to_owned();
    let link = world
        .call(
            "POST",
            &format!("/api/v1/items/{folder}/upload-requests"),
            json!({ "title": "x" }),
        )
        .await
        .1["token"]
        .as_str()
        .expect("link")
        .to_owned();
    let send = Request::builder()
        .method("POST")
        .uri(format!(
            "/api/v1/public/upload-requests/{link}/files?name=e.txt"
        ))
        .body(Body::from(vec![b'z'; 600]))
        .expect("request");
    assert_eq!(world.app.send(send).await.status, StatusCode::CONFLICT);
    assert_eq!(world.used().await, 600);
    assert_eq!(
        std::fs::read(world.app.root_path().join("a.txt")).expect("a"),
        vec![b'x'; 600],
        "the file being replaced is untouched"
    );
    assert!(!world.app.root_path().join("in/e.txt").exists());

    // Uploads begun count before they finish, so several at once cannot
    // each be promised the same room.
    assert_eq!(
        world.call("POST", "/api/v1/uploads", begin(300)).await.0,
        StatusCode::OK
    );
    assert_eq!(
        world.call("POST", "/api/v1/uploads", begin(300)).await.0,
        StatusCode::INSUFFICIENT_STORAGE
    );
    assert_eq!(world.used().await, 900);

    // The trash still takes up room, until it is emptied on purpose.
    world
        .call("DELETE", &format!("/api/v1/items/{id}"), json!({}))
        .await;
    assert_eq!(world.used().await, 900);
    assert_eq!(
        world
            .call("DELETE", &format!("/api/v1/items/{id}/forever"), json!({}))
            .await
            .0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(world.used().await, 300);
    assert_eq!(world.send_file("f.txt", 600).await.0, StatusCode::OK);

    world.app.cleanup().await;
}

#[tokio::test]
async fn deleting_forever_removes_that_and_nothing_else() {
    let Some(world) = Guest::invited_as("member").await else {
        return;
    };
    let root = world.app.root_path().to_path_buf();
    let trash =
        || std::fs::read_dir(root.join(".homecloud-trash")).map_or(0, |entries| entries.count());
    let library = world.library.clone();
    world.as_owner();
    world
        .call(
            "POST",
            &format!("/api/v1/libraries/{library}/folders"),
            json!({ "path": "box" }),
        )
        .await;
    let early = world.send_file("box/early.txt", 3).await.1["id"]
        .as_str()
        .expect("id")
        .to_owned();
    let owners = world.send_file("box/owners.txt", 3).await.1["id"]
        .as_str()
        .expect("id")
        .to_owned();
    let forever = |id: &str| format!("/api/v1/items/{id}/forever");

    assert_eq!(
        world.call("DELETE", &forever(&owners), json!({})).await.0,
        StatusCode::CONFLICT,
        "it is not in the trash"
    );
    let replace = Request::builder()
        .method("PUT")
        .uri(format!("/api/v1/items/{owners}/content"))
        .body(Body::from("new"))
        .expect("request");
    world.app.send(replace).await;

    // One file trashed by itself, then the folder it was in.
    world
        .call("DELETE", &format!("/api/v1/items/{early}"), json!({}))
        .await;
    let listing = world
        .app
        .get(&format!("/api/v1/libraries/{library}/browse"))
        .await
        .json();
    let folder = listing["items"]
        .as_array()
        .expect("items")
        .iter()
        .find(|i| i["name"] == "box")
        .expect("box")["id"]
        .as_str()
        .expect("id")
        .to_owned();
    world
        .call("DELETE", &format!("/api/v1/items/{folder}"), json!({}))
        .await;
    assert_eq!(trash(), 2);

    world.as_guest();
    assert_eq!(
        world.call("DELETE", &forever(&folder), json!({})).await.0,
        StatusCode::FORBIDDEN,
        "it holds the owner's file"
    );
    assert_eq!(trash(), 2);

    world.as_owner();
    assert_eq!(
        world.call("DELETE", &forever(&folder), json!({})).await.0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(trash(), 1);
    assert_eq!(
        std::fs::read_dir(root.join(".homecloud-versions"))
            .expect("versions")
            .count(),
        0
    );
    assert_eq!(
        world
            .app
            .get(&format!("/api/v1/items/{owners}"))
            .await
            .status,
        StatusCode::NOT_FOUND
    );

    // What was trashed before the folder is its own thing, and comes back.
    let restored = world
        .call("POST", &format!("/api/v1/items/{early}/restore"), json!({}))
        .await;
    assert_eq!(restored.0, StatusCode::OK, "{}", restored.1);
    assert_eq!(
        std::fs::read(root.join("box/early.txt")).expect("back"),
        b"xxx"
    );

    world.app.cleanup().await;
}

#[tokio::test]
async fn saving_over_a_file_does_not_make_it_yours_to_destroy() {
    let Some(world) = Guest::invited_as("member").await else {
        return;
    };
    world.as_owner();
    let id = world.send_file("will.txt", 3).await.1["id"]
        .as_str()
        .expect("id")
        .to_owned();

    world.as_guest();
    let replace = Request::builder()
        .method("PUT")
        .uri(format!("/api/v1/items/{id}/content"))
        .body(Body::from("x"))
        .expect("request");
    assert_eq!(world.app.send(replace).await.status, StatusCode::OK);
    let item = format!("/api/v1/items/{id}");
    assert_eq!(
        world.call("DELETE", &item, json!({})).await.0,
        StatusCode::OK
    );
    assert_eq!(
        world
            .call("DELETE", &format!("{item}/forever"), json!({}))
            .await
            .0,
        StatusCode::FORBIDDEN
    );

    // Their own, edited by nobody else, still is.
    let own = world.send_file("own.txt", 3).await.1["id"]
        .as_str()
        .expect("id")
        .to_owned();
    let own = format!("/api/v1/items/{own}");
    world.call("DELETE", &own, json!({})).await;
    assert_eq!(
        world
            .call("DELETE", &format!("{own}/forever"), json!({}))
            .await
            .0,
        StatusCode::NO_CONTENT
    );

    world.app.cleanup().await;
}
