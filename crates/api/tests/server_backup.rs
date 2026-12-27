//! Backing a server up, and bringing it back somewhere else.

mod support;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use homecloud_api::server_backup::{self, Answers};
use homecloud_backup::Progress;
use serde_json::json;
use sqlx::{Connection, Executor, PgConnection};
use support::TestApp;
use tempfile::TempDir;

/// A server with an account, a few files and something in every corner a
/// restore could forget.
async fn server(disk: Option<&Path>) -> Option<(TestApp, String)> {
    let disk = disk.map(PathBuf::from);
    let app = TestApp::create_with(|settings| homecloud_api::app::AppSettings {
        backup_root: disk,
        ..settings
    })
    .await?;
    app.sign_up_owner().await;
    let library = app.library_id().await;
    app.upload(&library, "letter.txt", b"dear reader").await;
    app.make_dir_on_disk("holiday");
    app.put_on_disk("holiday/beach \u{1F3D6}.txt", b"sand");
    app.scan(&library).await;
    Some((app, library))
}

async fn back_up(app: &TestApp) -> serde_json::Value {
    assert!(server_backup::run(&app.state(), Answers::default())
        .await
        .expect("recorded"));
    app.get("/api/v1/server/backup").await.json()
}

/// An empty database to restore into, on the same PostgreSQL.
struct Elsewhere {
    admin: String,
    name: String,
}

impl Elsewhere {
    async fn create() -> Self {
        let admin = std::env::var("DATABASE_URL").expect("configured");
        let name = format!("homecloud_test_{}", uuid::Uuid::new_v4().simple());
        let mut connection = PgConnection::connect(&admin).await.expect("connect");
        connection
            .execute(format!("CREATE DATABASE {name}").as_str())
            .await
            .expect("create");
        Self { admin, name }
    }

    fn options(&self) -> sqlx::postgres::PgConnectOptions {
        let options: sqlx::postgres::PgConnectOptions = self.admin.parse().expect("address");
        options.database(&self.name)
    }

    async fn remove(self) {
        let mut connection = PgConnection::connect(&self.admin).await.expect("connect");
        connection
            .execute(format!("DROP DATABASE {} WITH (FORCE)", self.name).as_str())
            .await
            .expect("drop");
    }
}

#[tokio::test]
async fn a_server_comes_back_whole_on_another_machine() {
    let disk = TempDir::new().expect("disk");
    let Some((app, library)) = server(Some(disk.path())).await else {
        return;
    };
    // Text with everything in it that a format could trip over.
    let album = "Tabs\tand\nlines \\N \\. \u{1F600} \"quoted\"";
    sqlx::query(
        "INSERT INTO albums (library_id, name, created_by)
         SELECT $1::uuid, $2, id FROM users",
    )
    .bind(&library)
    .bind(album)
    .execute(&app.db.pool)
    .await
    .expect("album");
    let letter = app.find_item(&library, "", "letter.txt").await;
    let letter = letter["id"].as_str().expect("id").to_owned();
    app.send(
        axum::http::Request::put(format!("/api/v1/items/{letter}/favorite"))
            .header("cookie", app.session_cookie().expect("signed in"))
            .body(axum::body::Body::empty())
            .expect("request"),
    )
    .await;

    let view = back_up(&app).await;
    assert_eq!(view["last"]["state"], "done", "{view}");
    assert_eq!(view["last"]["files"], 2);
    assert_eq!(view["last"]["checked_files"], 2);
    assert_eq!(view["kept"], 1);
    assert_eq!(view["place"], "ready");

    let elsewhere = Elsewhere::create().await;
    let folder = TempDir::new().expect("library");
    let restored = server_backup::restore(
        disk.path().into(),
        None,
        folder.path().into(),
        &elsewhere.options(),
        Arc::new(Progress::default()),
    )
    .await
    .expect("restore");
    assert_eq!(restored.files.files, 2);
    assert_eq!(
        std::fs::read(folder.path().join("letter.txt")).expect("letter"),
        b"dear reader"
    );

    let pool = sqlx::PgPool::connect_with(elsewhere.options())
        .await
        .expect("connect");
    let (name, root): (String, String) = sqlx::query_as(
        "SELECT a.name, l.root_path FROM albums a JOIN libraries l ON l.id = a.library_id",
    )
    .fetch_one(&pool)
    .await
    .expect("album");
    assert_eq!(name, album);
    assert_eq!(root, folder.path().to_string_lossy());
    let favourite: String = sqlx::query_scalar("SELECT item_id::text FROM item_favorites")
        .fetch_one(&pool)
        .await
        .expect("favourite");
    assert_eq!(favourite, letter, "the same item, not a new one");
    // Nobody is signed in on the new server, and everybody can sign in.
    let sessions: i64 = sqlx::query_scalar("SELECT count(*) FROM sessions")
        .fetch_one(&pool)
        .await
        .expect("sessions");
    assert_eq!(sessions, 0);

    // The restored server is used as any other, on the restored files.
    let state = homecloud_api::app::AppState::new(
        pool.clone(),
        homecloud_api::app::AppSettings::development(folder.path().into()),
    );
    use tower::ServiceExt;
    let response = homecloud_api::app::router(state)
        .oneshot(
            axum::http::Request::post("/api/v1/auth/login")
                .header("content-type", "application/json")
                .body(axum::body::Body::from(
                    json!({"display_name": "Ada", "password": "correct horse battery staple"})
                        .to_string(),
                ))
                .expect("request"),
        )
        .await
        .expect("answer");
    assert_eq!(response.status(), 200, "the owner signs in as before");

    // A second restore has somebody's server in front of it, and stops.
    pool.close().await;
    let other = TempDir::new().expect("library");
    let refused = server_backup::restore(
        disk.path().into(),
        None,
        other.path().into(),
        &elsewhere.options(),
        Arc::new(Progress::default()),
    )
    .await
    .expect_err("refused");
    assert!(refused.to_string().contains("accounts"), "{refused}");
    assert_eq!(std::fs::read_dir(other.path()).expect("list").count(), 0);

    elsewhere.remove().await;
    app.cleanup().await;
}

#[tokio::test]
async fn a_backup_from_before_the_last_update_can_be_restored() {
    let disk = TempDir::new().expect("disk");
    let Some((app, _)) = server(Some(disk.path())).await else {
        return;
    };
    back_up(&app).await;

    // As an older server would have written it: without the newest table.
    let snapshot = std::fs::read_dir(disk.path().join("homecloud-backup/snapshots"))
        .expect("list")
        .next()
        .expect("one")
        .expect("entry")
        .path();
    let list = snapshot.join("database/tables.json");
    let mut tables: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&list).expect("tables")).expect("json");
    tables["schema"] = json!(33);
    let kept: Vec<_> = tables["tables"]
        .as_array()
        .expect("tables")
        .iter()
        .filter(|table| table["name"] != "server_backup_settings")
        .cloned()
        .collect();
    tables["tables"] = json!(kept);
    std::fs::write(&list, tables.to_string()).expect("write");

    let elsewhere = Elsewhere::create().await;
    homecloud_backup::database::load(
        &elsewhere.options(),
        &snapshot.join("database"),
        &homecloud_api::db::MIGRATOR,
    )
    .await
    .expect("loads into the layout it came from");
    let mut connection = PgConnection::connect_with(&elsewhere.options())
        .await
        .expect("connect");
    let version: i64 = sqlx::query_scalar("SELECT max(version) FROM _sqlx_migrations")
        .fetch_one(&mut connection)
        .await
        .expect("version");
    assert!(version >= 34, "and is brought up to date");
    connection.close().await.ok();

    elsewhere.remove().await;
    app.cleanup().await;
}

#[tokio::test]
async fn a_database_that_would_not_restore_is_not_called_backed_up() {
    let disk = TempDir::new().expect("disk");
    let Some((app, _)) = server(Some(disk.path())).await else {
        return;
    };
    // A row that the tables made by the migrations would refuse.
    sqlx::raw_sql(
        "ALTER TABLE libraries DROP CONSTRAINT libraries_name_check;
         UPDATE libraries SET name = ''",
    )
    .execute(&app.db.pool)
    .await
    .expect("break it");
    let view = back_up(&app).await;
    assert_eq!(view["last"]["state"], "problems", "{view}");
    assert!(view["last_good_at"].is_null());
    let said = view["last"]["problems"][0].as_str().expect("a reason");
    assert!(said.contains("could not be tried"), "{said}");
    app.cleanup().await;
}

#[tokio::test]
async fn an_unplugged_disk_is_said_and_not_written_to() {
    let disk = TempDir::new().expect("disk");
    let Some((app, _)) = server(Some(disk.path())).await else {
        return;
    };
    back_up(&app).await;
    let plugged = disk.path().join("homecloud-backup");
    let away = TempDir::new().expect("elsewhere");
    std::fs::rename(&plugged, away.path().join("disk")).expect("unplug");

    let view = back_up(&app).await;
    assert_eq!(view["place"], "missing");
    assert_eq!(view["last"]["state"], "failed");
    assert!(!plugged.exists(), "nothing was written where it was");
    assert!(
        view["last_good_at"].is_string(),
        "the one before still counts"
    );

    // Unless the owner says that it is gone for good.
    server_backup::run(
        &app.state(),
        Answers {
            start_over: true,
            ..Answers::default()
        },
    )
    .await
    .expect("recorded");
    let view = app.get("/api/v1/server/backup").await.json();
    assert_eq!(view["last"]["state"], "done", "{view}");
    app.cleanup().await;
}

#[tokio::test]
async fn somebody_elses_backup_is_left_alone() {
    let disk = TempDir::new().expect("disk");
    let Some((first, _)) = server(Some(disk.path())).await else {
        return;
    };
    back_up(&first).await;
    let Some((second, _)) = server(Some(disk.path())).await else {
        return;
    };
    let view = back_up(&second).await;
    assert_eq!(view["place"], "unusable");
    assert_eq!(view["last"]["state"], "failed");
    first.cleanup().await;
    second.cleanup().await;
}

#[tokio::test]
async fn a_backup_inside_the_library_is_refused() {
    let Some(app) = TestApp::create_with(|settings| homecloud_api::app::AppSettings {
        backup_root: Some(settings.storage_root.clone()),
        ..settings
    })
    .await
    else {
        return;
    };
    app.sign_up_owner().await;
    let view = back_up(&app).await;
    assert_eq!(view["place"], "unusable");
    assert_eq!(view["last"]["state"], "failed");
    app.cleanup().await;
}

#[tokio::test]
async fn only_the_owner_of_the_server_sees_or_changes_it() {
    let disk = TempDir::new().expect("disk");
    let Some((app, library)) = server(Some(disk.path())).await else {
        return;
    };
    assert_eq!(
        app.get("/api/v1/session").await.json()["server_owner"],
        true
    );
    let put = |body: serde_json::Value| {
        axum::http::Request::put("/api/v1/server/backup")
            .header("content-type", "application/json")
            .header("cookie", app.session_cookie().unwrap_or_default())
            .body(axum::body::Body::from(body.to_string()))
            .expect("request")
    };
    let changed = app
        .send(put(
            json!({"enabled": true, "minute_utc": 60, "keep_days": 7}),
        ))
        .await;
    assert_eq!(changed.status, 200, "{}", changed.text());
    assert_eq!(changed.json()["minute_utc"], 60);
    for bad in [json!({"minute_utc": 1440}), json!({"keep_days": 0})] {
        assert_eq!(app.send(put(bad)).await.status, 400);
    }

    let invited = app
        .post_json(
            &format!("/api/v1/libraries/{library}/invitations"),
            json!({}),
        )
        .await
        .json();
    let token = invited["token"].as_str().expect("token").to_owned();
    app.forget_session();
    let joined = app
        .post_json(
            &format!("/api/v1/invitations/{token}/accept"),
            json!({"display_name": "Grace", "password": "another long password"}),
        )
        .await;
    assert_eq!(joined.status, 200, "{}", joined.text());
    assert_eq!(
        app.get("/api/v1/session").await.json()["server_owner"],
        false
    );
    assert_eq!(app.get("/api/v1/server/backup").await.status, 403);
    assert_eq!(app.send(put(json!({"enabled": false}))).await.status, 403);
    let run = app.post_json("/api/v1/server/backup/run", json!({})).await;
    assert_eq!(run.status, 403);

    app.forget_session();
    assert_eq!(app.get("/api/v1/server/backup").await.status, 401);
    app.cleanup().await;
}

#[tokio::test]
async fn without_a_place_it_says_so_and_cannot_be_turned_on() {
    let Some((app, _)) = server(None).await else {
        return;
    };
    assert_eq!(
        app.get("/api/v1/server/backup").await.json()["place"],
        "unset"
    );
    let run = app.post_json("/api/v1/server/backup/run", json!({})).await;
    assert_eq!(run.status, 409);
    app.cleanup().await;
}
