//! People who can see only some folders of a library.

mod support;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use base64::Engine;
use serde_json::{json, Value};
use support::TestApp;

/// A library in which everything the guest may not see says "secret", and
/// a guest who was given `Family/2024`.
struct World {
    app: TestApp,
    library: String,
    owner: Option<String>,
    guest: Option<String>,
    guest_id: String,
    granted: String,
}

impl World {
    async fn create(role: &str) -> Option<Self> {
        let app = TestApp::create().await?;
        app.sign_up_owner().await;
        let library = app.library_id().await;
        for folder in ["Family", "Family/2024", "Family/2024 secret", "Secret"] {
            app.make_dir_on_disk(folder);
        }
        for (path, contents) in [
            ("secret.txt", "secret words"),
            ("Family/secret plan.txt", "secret words"),
            ("Family/2024/notes.txt", "holiday words"),
            ("Family/2024/beach.jpg", "one picture"),
            ("Family/2024/again.jpg", "one picture"),
            ("Family/2024 secret/beach.jpg", "one picture"),
            ("Secret/secret.jpg", "secret picture"),
        ] {
            app.put_on_disk(path, contents.as_bytes());
        }
        app.scan(&library).await;
        sqlx::query(
            "UPDATE items SET latitude = 1, longitude = 1,
                    content_hash = CASE WHEN name = 'secret.jpg' THEN 'other'::bytea ELSE 'same'::bytea END
              WHERE name LIKE '%.jpg'",
        )
        .execute(&app.db.pool)
        .await
        .expect("places");
        let owner = app.session_cookie();
        let mut world = Self {
            granted: String::new(),
            guest_id: String::new(),
            guest: None,
            app,
            library,
            owner,
        };
        world.granted = world.id("Family/2024").await;

        let made = world
            .ok(
                "POST",
                &format!("/api/v1/libraries/{}/invitations", world.library),
                json!({ "role": role, "folders": [world.granted] }),
            )
            .await;
        let pending = world
            .ok(
                "GET",
                &format!("/api/v1/libraries/{}/invitations", world.library),
                Value::Null,
            )
            .await;
        assert_eq!(pending[0]["folders"][0]["path"], "Family/2024");
        world.app.forget_session();
        let token = made["token"].as_str().expect("token").to_owned();
        let joined = world
            .ok(
                "POST",
                &format!("/api/v1/invitations/{token}/accept"),
                json!({ "display_name": "Grace", "password": "a perfectly good passphrase" }),
            )
            .await;
        world.guest = world.app.session_cookie();
        world.guest_id = joined["user_id"].as_str().expect("id").to_owned();
        Some(world)
    }

    fn as_owner(&self) {
        self.app.use_session(self.owner.clone());
    }
    fn as_guest(&self) {
        self.app.use_session(self.guest.clone());
    }

    /// An item's id, whoever may see it.
    async fn id(&self, path: &str) -> String {
        sqlx::query_scalar(
            "SELECT id::text FROM items WHERE relative_path = $1 AND trashed_at IS NULL",
        )
        .bind(path)
        .fetch_one(&self.app.db.pool)
        .await
        .unwrap_or_else(|error| panic!("{path}: {error}"))
    }

    async fn call(&self, method: &str, path: &str, body: Value) -> (StatusCode, String) {
        let request = Request::builder()
            .method(method)
            .uri(path)
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .expect("request");
        let response = self.app.send(request).await;
        (
            response.status,
            String::from_utf8_lossy(&response.body).into_owned(),
        )
    }

    async fn ok(&self, method: &str, path: &str, body: Value) -> Value {
        let (status, text) = self.call(method, path, body).await;
        assert!(status.is_success(), "{method} {path}: {status} {text}");
        serde_json::from_str(&text).unwrap_or(Value::Null)
    }

    async fn status(&self, method: &str, path: &str, body: Value) -> StatusCode {
        self.call(method, path, body).await.0
    }

    async fn give(&self, folders: Value) -> StatusCode {
        self.as_owner();
        let status = self
            .status(
                "PUT",
                &format!(
                    "/api/v1/libraries/{}/members/{}/folders",
                    self.library, self.guest_id
                ),
                json!({ "folders": folders }),
            )
            .await;
        self.as_guest();
        status
    }

    async fn names(&self, path: &str) -> Vec<String> {
        let listed = self.ok("GET", path, Value::Null).await;
        let items = if listed.is_array() {
            &listed
        } else {
            &listed["items"]
        };
        let mut names: Vec<String> = items
            .as_array()
            .expect("a list")
            .iter()
            .map(|item| item["name"].as_str().expect("name").to_owned())
            .collect();
        names.sort();
        names
    }

    async fn drive(&self, method: &str, path: &str, to: Option<&str>) -> (StatusCode, String) {
        let password: Value = self
            .ok("POST", "/api/v1/auth/devices", json!({ "name": "mac" }))
            .await;
        let login = base64::engine::general_purpose::STANDARD.encode(format!(
            "Grace:{}",
            password["password"].as_str().expect("password")
        ));
        let mut request = Request::builder()
            .method(method)
            .uri(path)
            .header("authorization", format!("Basic {login}"))
            .header("depth", "1");
        if let Some(to) = to {
            request = request.header("destination", to);
        }
        let response = self
            .app
            .send(request.body(Body::empty()).expect("request"))
            .await;
        (
            response.status,
            String::from_utf8_lossy(&response.body).into_owned(),
        )
    }
}

/// Every route in the table the server uses, with its methods.
fn routes() -> Vec<(&'static str, String)> {
    let table = include_str!("../src/app.rs");
    let mut found = Vec::new();
    for route in table.split(".route(").skip(1) {
        let path = route.split('"').nth(1).expect("a path");
        let handler = &route[route.find(path).expect("itself") + path.len()..];
        for method in ["GET", "POST", "PUT", "PATCH", "DELETE"] {
            let marker = format!("{}(", method.to_lowercase());
            if handler
                .match_indices(&marker)
                .any(|(at, _)| !handler[..at].ends_with(|c: char| c.is_alphanumeric() || c == '_'))
            {
                found.push((method, path.to_owned()));
            }
        }
    }
    found
}

/// What stands for each `{name}` in a path.
struct Ids {
    library: String,
    file: String,
    folder: String,
    trashed: String,
    album: String,
    share: String,
    link: String,
    version: String,
    invitation: String,
    member: String,
}

impl Ids {
    fn fill(&self, path: &str) -> String {
        let item = if path.ends_with("/restore") && !path.contains("versions")
            || path.ends_with("/forever")
        {
            &self.trashed
        } else if path.ends_with("/upload-requests") || path.ends_with("/children") {
            &self.folder
        } else {
            &self.file
        };
        let none = "00000000-0000-4000-8000-000000000000";
        let real = path
            .replace("{library}", &self.library)
            .replace("{item}", item)
            .replace("{album}", &self.album)
            .replace("{share}", &self.share)
            .replace("{version}", &self.version)
            .replace("{invitation}", &self.invitation)
            .replace("{member}", &self.member)
            .replace("{device}", none)
            .replace("{code}", "ABC123")
            .replace("{key}", "trip")
            .replace(
                "{id}",
                if path.contains("upload-requests") {
                    &self.link
                } else {
                    none
                },
            );
        assert!(!real.contains('{'), "{path}: say what to try it with");
        real
    }
}

/// Sets up one of everything, in what the guest cannot see.
async fn secrets(world: &World) -> Ids {
    let library = &world.library;
    let file = world.id("secret.txt").await;
    let folder = world.id("Secret").await;
    let inside = world.id("Family/2024/beach.jpg").await;
    let picture = world.id("Secret/secret.jpg").await;
    // Starred while the guest could still see it.
    world.give(Value::Null).await;
    world
        .ok(
            "PUT",
            &format!("/api/v1/items/{picture}/favorite"),
            json!({}),
        )
        .await;
    world.give(json!([world.granted])).await;
    world.as_owner();

    let album = |name: &'static str, items: Vec<String>| async move {
        let made = world
            .ok(
                "POST",
                &format!("/api/v1/libraries/{library}/albums"),
                json!({ "name": name }),
            )
            .await;
        let id = made["id"].as_str().expect("id").to_owned();
        world
            .ok(
                "POST",
                &format!("/api/v1/albums/{id}/items"),
                json!({ "items": items }),
            )
            .await;
        id
    };
    album("Mixed", vec![picture.clone(), inside.clone()]).await;
    let hidden = album("secret album", vec![picture]).await;
    world
        .ok(
            "POST",
            &format!("/api/v1/albums/{hidden}/shares"),
            json!({}),
        )
        .await;
    let share = world
        .ok("POST", &format!("/api/v1/items/{file}/shares"), json!({}))
        .await;
    let link = world
        .ok(
            "POST",
            &format!("/api/v1/items/{folder}/upload-requests"),
            json!({ "title": "secret upload" }),
        )
        .await;
    let invitation = world
        .ok(
            "POST",
            &format!("/api/v1/libraries/{library}/invitations"),
            json!({}),
        )
        .await;
    world
        .ok(
            "PUT",
            &format!("/api/v1/items/{file}/content"),
            json!("secret"),
        )
        .await;
    let versions = world
        .ok(
            "GET",
            &format!("/api/v1/items/{file}/versions"),
            Value::Null,
        )
        .await;
    world.app.put_on_disk("old secret.txt", b"secret");
    world.app.scan(library).await;
    let trashed = world.id("old secret.txt").await;
    world
        .ok("DELETE", &format!("/api/v1/items/{trashed}"), json!({}))
        .await;
    world.as_guest();
    let text = |value: &Value| value["id"].as_str().expect("id").to_owned();
    Ids {
        library: library.clone(),
        file,
        folder,
        trashed,
        album: hidden,
        share: text(&share),
        link: text(&link),
        version: text(&versions[0]),
        invitation: text(&invitation),
        member: world.guest_id.clone(),
    }
}

#[tokio::test]
async fn nothing_outside_the_folders_is_told_by_any_route() {
    let Some(world) = World::create("member").await else {
        return;
    };
    let ids = secrets(&world).await;

    let mut asked = 0;
    let mut told = Vec::new();
    for (method, path) in routes() {
        if method != "GET" || path.starts_with("/health") || path.starts_with("/dav") {
            continue;
        }
        let real = ids.fill(&path.replace("{token}", "x").replace("{poll_token}", "x"));
        let real = match path.as_str() {
            "/api/v1/libraries/{library}/search" => format!("{real}?q=words"),
            // A television's own way in, which nobody here has.
            path if path.starts_with("/api/v1/tv/") => format!("{real}?token=x"),
            _ => real,
        };
        let (status, text) = world.call("GET", &real, Value::Null).await;
        assert_ne!(
            status,
            StatusCode::BAD_REQUEST,
            "{path} was not really tried: {text}"
        );
        let secret = text.to_lowercase().contains("secret")
            || [&ids.file, &ids.folder, &ids.trashed, &ids.album]
                .iter()
                .any(|id| text.contains(id.as_str()));
        if secret || (status.is_success() && path.contains("{item}")) {
            told.push(format!("{path}: {status} {text}"));
        }
        asked += 1;
    }
    assert!(told.is_empty(), "{told:#?}");
    assert!(asked >= 30, "only {asked} routes were found");

    // A search for the secret itself, and walking to it.
    let library = &world.library;
    assert!(world
        .names(&format!("/api/v1/libraries/{library}/search?q=secret"))
        .await
        .is_empty());
    for path in ["Secret", "Family/2024%20secret", "secret.txt"] {
        assert_eq!(
            world
                .status(
                    "GET",
                    &format!("/api/v1/libraries/{library}/browse?path={path}"),
                    Value::Null
                )
                .await,
            StatusCode::NOT_FOUND
        );
    }

    // And what is theirs is there, in all of the same places.
    let two = ["again.jpg", "beach.jpg"];
    let at = |rest: &str| format!("/api/v1/libraries/{library}/{rest}");
    assert_eq!(world.names(&at("photos")).await, two);
    assert_eq!(world.names(&at("places")).await, two);
    assert_eq!(world.names(&at("search?q=words")).await, ["notes.txt"]);
    assert_eq!(world.names(&at("browse")).await, ["Family"]);
    assert_eq!(world.names(&at("browse?path=Family")).await, ["2024"]);
    assert_eq!(world.names(&at("browse?path=Family/2024")).await.len(), 3);
    let albums = world.ok("GET", &at("albums"), Value::Null).await;
    assert_eq!(albums.as_array().map(Vec::len), Some(1), "{albums}");
    assert_eq!(albums[0]["item_count"], 1);
    let album = albums[0]["id"].as_str().expect("id");
    assert_eq!(
        world.names(&format!("/api/v1/albums/{album}")).await,
        ["beach.jpg"]
    );
    let same = world.ok("GET", &at("duplicates"), Value::Null).await;
    let same = if same.is_array() {
        &same
    } else {
        &same["groups"]
    };
    assert_eq!(same[0]["items"].as_array().map(Vec::len), Some(2), "{same}");
    let libraries = world.ok("GET", "/api/v1/libraries", Value::Null).await;
    assert_eq!(libraries[0]["whole"], false);
    assert_eq!(libraries[0]["root_path"], Value::Null);
    world.app.cleanup().await;
}

#[tokio::test]
async fn nothing_outside_the_folders_can_be_changed_by_any_route() {
    let Some(world) = World::create("member").await else {
        return;
    };
    let ids = secrets(&world).await;
    let picture = |app: &TestApp| std::fs::read(app.root_path().join("secret.txt")).expect("still");
    let before = picture(&world.app);

    let mut tried = 0;
    let mut wrong = Vec::new();
    for (method, path) in routes() {
        let own = [
            "/health",
            "/dav",
            "/api/v1/setup",
            "/api/v1/auth/",
            "/api/v1/public/",
            "/api/v1/tv/pairings",
            "/api/v1/invitations/{token}",
        ];
        if method == "GET"
            || own.iter().any(|start| path.starts_with(start)) && !path.ends_with("/approve")
            || path.ends_with("/ask")
        {
            continue;
        }
        let real = ids.fill(&path);
        let real = match path.as_str() {
            "/api/v1/libraries/{library}/upload" => format!("{real}?path=Secret/new.txt"),
            "/api/v1/uploads/{id}" => format!("{real}?offset=0"),
            _ => real,
        };
        let (status, answer) = world
            .call(
                method,
                &real,
                json!({
                    "path": "Secret/elsewhere.txt", "name": "B", "title": "B", "items": [ids.file],
                    "library_id": ids.library, "size_bytes": 5, "role": "member", "folders": null,
                    "storage_limit_bytes": null, "key": "trip", "hashes": [], "files": [],
                    "profile": "basic", "device_name": "p", "code": "ABC123", "sent": 0,
                    "uploaded": 0, "label": "p", "folder": "in",
                }),
            )
            .await;
        if !matches!(status, StatusCode::FORBIDDEN | StatusCode::NOT_FOUND) {
            wrong.push(format!("{method} {path}: {status} {answer}"));
        }
        tried += 1;
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    assert!(tried >= 30, "only {tried} routes were found");
    assert_eq!(picture(&world.app), before);
    assert!(!world.app.root_path().join("Secret/new.txt").exists());
    world.app.cleanup().await;
}

#[tokio::test]
async fn what_is_inside_is_theirs_to_change_and_the_folder_is_not() {
    let Some(world) = World::create("member").await else {
        return;
    };
    let library = world.library.clone();
    let folder = |path: &str| {
        (
            format!("/api/v1/libraries/{library}/folders"),
            json!({ "path": path }),
        )
    };
    let (path, body) = folder("Family/2024/new");
    world.ok("POST", &path, body).await;
    for outside in ["new", "Family/new", "Family/2024x", "Secret/new"] {
        let (path, body) = folder(outside);
        assert_eq!(
            world.status("POST", &path, body).await,
            StatusCode::FORBIDDEN
        );
    }

    let notes = world.id("Family/2024/notes.txt").await;
    let item = |id: &str, rest: &str| format!("/api/v1/items/{id}{rest}");
    let to = |path: &str| json!({ "path": path });
    for (verb, there) in [
        ("/move", "Secret/n.txt"),
        ("/copy", "n.txt"),
        ("/move", "Family/2024"),
    ] {
        assert_eq!(
            world.status("POST", &item(&notes, verb), to(there)).await,
            StatusCode::FORBIDDEN,
            "{verb} {there}"
        );
    }
    world
        .ok("POST", &item(&notes, "/move"), to("Family/2024/new/n.txt"))
        .await;
    world.ok("POST", &item(&notes, "/shares"), json!({})).await;

    let granted = world.granted.clone();
    assert_eq!(
        world
            .status("POST", &item(&granted, "/move"), to("Family/2024/x"))
            .await,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        world.status("DELETE", &item(&granted, ""), json!({})).await,
        StatusCode::FORBIDDEN
    );

    // Into the trash, seen there, and back.
    world.ok("DELETE", &item(&notes, ""), json!({})).await;
    assert_eq!(
        world
            .names(&format!("/api/v1/libraries/{library}/trash"))
            .await,
        ["n.txt"]
    );
    world.ok("POST", &item(&notes, "/restore"), json!({})).await;
    world.app.cleanup().await;
}

#[tokio::test]
async fn access_follows_the_folder_and_ends_with_it() {
    let Some(world) = World::create("member").await else {
        return;
    };
    let library = world.library.clone();
    let at = |rest: &str| format!("/api/v1/libraries/{library}/{rest}");
    let granted = format!("/api/v1/items/{}", world.granted);

    world.as_owner();
    world
        .ok(
            "POST",
            &format!("{granted}/move"),
            json!({ "path": "Pictures" }),
        )
        .await;
    world.as_guest();
    assert_eq!(world.names(&at("browse")).await, ["Pictures"]);

    // Someone else's folder with the old name gives nothing away, not
    // even once it is in the trash, where it has the name it had.
    world.app.make_dir_on_disk("Family/2024");
    world.app.put_on_disk("Family/2024/secret.txt", b"secret");
    world.as_owner();
    world.app.scan(&library).await;
    world.as_guest();
    assert_eq!(world.names(&at("browse")).await, ["Pictures"]);
    let other = world.id("Family/2024").await;
    let secret = world.id("Family/2024/secret.txt").await;
    world.as_owner();
    world
        .ok("DELETE", &format!("/api/v1/items/{other}"), json!({}))
        .await;
    world
        .ok(
            "POST",
            &format!("{granted}/move"),
            json!({ "path": "Family/2024" }),
        )
        .await;
    world.as_guest();
    assert!(world.names(&at("trash")).await.is_empty());
    assert_eq!(
        world
            .status(
                "GET",
                &format!("/api/v1/items/{secret}/content"),
                Value::Null
            )
            .await,
        StatusCode::NOT_FOUND
    );

    // With the folder gone there is nothing left, rather than everything.
    let beach = world.id("Family/2024/beach.jpg").await;
    world.as_owner();
    world.ok("DELETE", &granted, json!({})).await;
    world.as_guest();
    for list in ["browse", "photos", "trash", "search?q=secret"] {
        assert!(world.names(&at(list)).await.is_empty(), "{list}");
    }
    assert_eq!(
        world
            .status("GET", &format!("/api/v1/items/{beach}"), Value::Null)
            .await,
        StatusCode::NOT_FOUND
    );
    world.as_owner();
    world
        .ok("DELETE", &format!("{granted}/forever"), json!({}))
        .await;
    world.as_guest();
    assert!(world.names(&at("photos")).await.is_empty());
    world.app.cleanup().await;
}

#[tokio::test]
async fn seeing_less_ends_the_links_made_when_they_saw_more() {
    let Some(world) = World::create("member").await else {
        return;
    };
    let secret = world.id("Secret").await;
    assert_eq!(
        world.give(json!([world.granted, secret])).await,
        StatusCode::NO_CONTENT
    );
    let share = world
        .ok("POST", &format!("/api/v1/items/{secret}/shares"), json!({}))
        .await;
    let upload = world
        .ok(
            "POST",
            "/api/v1/uploads",
            json!({ "library_id": world.library, "path": "Secret/b.txt", "size_bytes": 0 }),
        )
        .await;
    let link = format!("/api/v1/public/{}", share["token"].as_str().expect("token"));
    assert_eq!(
        world.status("GET", &link, Value::Null).await,
        StatusCode::OK
    );

    assert_eq!(
        world.give(json!([world.granted])).await,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        world.status("GET", &link, Value::Null).await,
        StatusCode::NOT_FOUND
    );
    let finish = format!(
        "/api/v1/uploads/{}/complete",
        upload["id"].as_str().expect("id")
    );
    assert_eq!(
        world.status("POST", &finish, json!({})).await,
        StatusCode::NOT_FOUND
    );

    // Choices that are not choices.
    let file = world.id("secret.txt").await;
    for bad in [json!([]), json!([file]), json!([world.library])] {
        assert_eq!(world.give(bad).await, StatusCode::BAD_REQUEST);
    }
    world.app.cleanup().await;
}

#[tokio::test]
async fn the_network_drive_shows_only_the_way_to_their_folders() {
    let Some(world) = World::create("member").await else {
        return;
    };
    for (path, there) in [
        ("/dav/Home/", "Family"),
        ("/dav/Home/Family/", "2024"),
        ("/dav/Home/Family/2024/", "beach.jpg"),
    ] {
        let (status, text) = world.drive("PROPFIND", path, None).await;
        assert_eq!(status, StatusCode::MULTI_STATUS, "{path}");
        assert!(text.contains(there), "{path}: {text}");
        assert!(!text.to_lowercase().contains("secret"), "{path}: {text}");
    }
    for path in [
        "/dav/Home/secret.txt",
        "/dav/Home/Secret/secret.jpg",
        "/dav/Home/Secret/",
    ] {
        for method in ["GET", "PROPFIND"] {
            let status = world.drive(method, path, None).await.0;
            assert_eq!(status, StatusCode::NOT_FOUND, "{method} {path}");
        }
        for method in ["PUT", "DELETE", "MKCOL", "LOCK", "PROPPATCH", "UNLOCK"] {
            let status = world.drive(method, path, None).await.0;
            assert_eq!(status, StatusCode::FORBIDDEN, "{method} {path}");
        }
    }
    // Nor the library itself: a lock on it would hold up everyone.
    for method in ["LOCK", "DELETE", "PROPPATCH"] {
        assert_eq!(
            world.drive(method, "/dav/Home/", None).await.0,
            StatusCode::FORBIDDEN
        );
    }
    let mine = "/dav/Home/Family/2024/notes.txt";
    for method in ["MOVE", "COPY"] {
        for to in [
            "/dav/Home/Secret/n.txt",
            "/dav/Home/secret.txt",
            "/dav/Home/n.txt",
        ] {
            let status = world.drive(method, mine, Some(to)).await.0;
            assert_eq!(status, StatusCode::FORBIDDEN, "{method} to {to}");
        }
        let status = world
            .drive(
                method,
                "/dav/Home/secret.txt",
                Some("/dav/Home/Family/2024/s.txt"),
            )
            .await
            .0;
        assert_eq!(status, StatusCode::FORBIDDEN, "{method} out");
    }
    for path in ["/dav/Home/Family/2024/", "/dav/Home/Family/"] {
        assert_eq!(
            world.drive("DELETE", path, None).await.0,
            StatusCode::FORBIDDEN
        );
    }
    let status = world
        .drive("MOVE", mine, Some("/dav/Home/Family/2024/renamed.txt"))
        .await
        .0;
    assert_eq!(status, StatusCode::CREATED);
    world.app.cleanup().await;
}

#[tokio::test]
async fn someone_who_may_only_look_changes_nothing_in_their_folder() {
    let Some(world) = World::create("viewer").await else {
        return;
    };
    let notes = world.id("Family/2024/notes.txt").await;
    let item = format!("/api/v1/items/{notes}");
    assert_eq!(
        world
            .call("GET", &format!("{item}/content"), Value::Null)
            .await,
        (StatusCode::OK, "holiday words".to_owned())
    );
    let listed = world
        .ok(
            "GET",
            &format!(
                "/api/v1/libraries/{}/browse?path=Family/2024",
                world.library
            ),
            Value::Null,
        )
        .await;
    assert_eq!(listed["can_change"], false);
    assert_eq!(
        world.status("DELETE", &item, json!({})).await,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        world
            .status("POST", &format!("{item}/shares"), json!({}))
            .await,
        StatusCode::FORBIDDEN
    );
    world.app.cleanup().await;
}
