//! Copying a file: the one file operation that leaves the original
//! where it is.

mod support;

use axum::http::StatusCode;
use support::TestApp;

#[tokio::test]
async fn a_file_can_be_copied_and_both_copies_stay() {
    let Some(app) = TestApp::create().await else {
        return;
    };
    app.sign_up_owner().await;
    let library = app.library_id().await;

    let uploaded = app.upload(&library, "report.pdf", b"the contents").await;
    let id = uploaded.json()["id"].as_str().expect("id").to_owned();

    let copied = app
        .post_json(
            &format!("/api/v1/items/{id}/copy"),
            serde_json::json!({ "path": "archive/report.pdf" }),
        )
        .await;
    assert_eq!(copied.status, StatusCode::OK, "{}", copied.text());
    assert_eq!(copied.json()["path"], "archive/report.pdf");

    // The copy has the same bytes, and the original is untouched.
    let copy_id = copied.json()["id"].as_str().expect("id").to_owned();
    assert_eq!(
        app.get(&format!("/api/v1/items/{copy_id}/content"))
            .await
            .body,
        b"the contents"
    );
    assert_eq!(
        app.get(&format!("/api/v1/items/{id}/content")).await.body,
        b"the contents"
    );
}

#[tokio::test]
async fn copying_onto_a_taken_name_keeps_both() {
    let Some(app) = TestApp::create().await else {
        return;
    };
    app.sign_up_owner().await;
    let library = app.library_id().await;

    let uploaded = app.upload(&library, "notes.txt", b"first").await;
    app.upload(&library, "copy.txt", b"something else").await;
    let id = uploaded.json()["id"].as_str().expect("id").to_owned();

    let copied = app
        .post_json(
            &format!("/api/v1/items/{id}/copy"),
            serde_json::json!({ "path": "copy.txt" }),
        )
        .await;

    // Never overwrite, here as anywhere else.
    assert_eq!(copied.json()["name"], "copy (2).txt");
    assert_eq!(
        app.get(&format!("/api/v1/items/{id}/content")).await.body,
        b"first"
    );
}

#[tokio::test]
async fn a_folder_cannot_be_copied_yet_and_says_so() {
    let Some(app) = TestApp::create().await else {
        return;
    };
    app.sign_up_owner().await;
    let library = app.library_id().await;

    let created = app
        .post_json(
            &format!("/api/v1/libraries/{library}/folders"),
            serde_json::json!({ "path": "trip" }),
        )
        .await;
    let id = created.json()["id"].as_str().expect("id").to_owned();

    let refused = app
        .post_json(
            &format!("/api/v1/items/{id}/copy"),
            serde_json::json!({ "path": "trip-copy" }),
        )
        .await;

    assert_eq!(refused.status, StatusCode::BAD_REQUEST);
    assert!(refused.text().contains("folder"), "{}", refused.text());
}

#[tokio::test]
async fn a_copy_cannot_be_written_outside_the_library() {
    let Some(app) = TestApp::create().await else {
        return;
    };
    app.sign_up_owner().await;
    let library = app.library_id().await;

    let uploaded = app.upload(&library, "notes.txt", b"contents").await;
    let id = uploaded.json()["id"].as_str().expect("id").to_owned();

    let refused = app
        .post_json(
            &format!("/api/v1/items/{id}/copy"),
            serde_json::json!({ "path": "../escaped.txt" }),
        )
        .await;

    assert_eq!(refused.status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn moving_into_a_folder_the_catalog_has_not_seen_keeps_the_file_findable() {
    let Some(app) = TestApp::create().await else {
        return;
    };
    app.sign_up_owner().await;
    let library = app.library_id().await;
    let item = app.upload(&library, "note.txt", b"hello").await.json();
    let id = item["id"].as_str().expect("id").to_owned();
    // Made by something else, and no scan since.
    app.make_dir_on_disk("elsewhere");

    let moved = app
        .post_json(
            &format!("/api/v1/items/{id}/move"),
            serde_json::json!({ "path": "elsewhere/note.txt" }),
        )
        .await;
    assert_eq!(moved.status, StatusCode::OK, "{}", moved.text());

    app.find_item(&library, "", "elsewhere").await;
    app.find_item(&library, "elsewhere", "note.txt").await;

    app.cleanup().await;
}

/// Uploads `path`, and returns the id of the folder `name` it went into.
async fn folder_with(app: &TestApp, library: &str, folder: &str, file: &str, text: &str) -> String {
    let path = format!("{folder}/{file}");
    let sent = app.upload(library, &path, text.as_bytes()).await;
    assert_eq!(sent.status, StatusCode::OK, "{}", sent.text());
    app.find_item(library, "", folder).await["id"]
        .as_str()
        .expect("id")
        .to_owned()
}

#[tokio::test]
async fn two_trashed_folders_of_one_name_keep_their_own_contents() {
    let Some(app) = TestApp::create().await else {
        return;
    };
    app.sign_up_owner().await;
    let library = app.library_id().await;
    let first = folder_with(&app, &library, "A", "x.txt", "first x").await;
    app.delete(&format!("/api/v1/items/{first}")).await;
    let second = folder_with(&app, &library, "A", "x.txt", "second x").await;
    app.upload(&library, "A/y.txt", b"second y").await;
    app.delete(&format!("/api/v1/items/{second}")).await;

    let restore = |id: String| format!("/api/v1/items/{id}/restore");
    let back = app.post_json(&restore(first), serde_json::json!({})).await;
    assert_eq!(back.status, StatusCode::OK, "{}", back.text());
    let inside = app
        .get(&format!("/api/v1/libraries/{library}/browse?path=A"))
        .await
        .json();
    let names: Vec<_> = inside["items"]
        .as_array()
        .expect("items")
        .iter()
        .map(|item| item["name"].as_str().expect("name").to_owned())
        .collect();
    assert_eq!(names, ["x.txt"], "what was in the other stays with it");
    let x = app.find_item(&library, "A", "x.txt").await["id"]
        .as_str()
        .expect("id")
        .to_owned();
    let content = app.get(&format!("/api/v1/items/{x}/content")).await;
    assert_eq!(content.body, b"first x");

    let back = app.post_json(&restore(second), serde_json::json!({})).await;
    assert_eq!(back.status, StatusCode::OK, "{}", back.text());
    let live: i64 =
        sqlx::query_scalar("SELECT count(*) FROM items WHERE trashed_at IS NULL AND kind = 'file'")
            .fetch_one(&app.db.pool)
            .await
            .expect("count");
    assert_eq!(live, 3);

    app.cleanup().await;
}

#[tokio::test]
async fn renaming_a_folder_leaves_an_older_one_in_the_trash_alone() {
    let Some(app) = TestApp::create().await else {
        return;
    };
    app.sign_up_owner().await;
    let library = app.library_id().await;
    let old = folder_with(&app, &library, "A", "old.txt", "old").await;
    app.delete(&format!("/api/v1/items/{old}")).await;
    let new = folder_with(&app, &library, "A", "new.txt", "new").await;
    let moved = app
        .post_json(
            &format!("/api/v1/items/{new}/move"),
            serde_json::json!({ "path": "B" }),
        )
        .await;
    assert_eq!(moved.status, StatusCode::OK, "{}", moved.text());

    app.post_json(
        &format!("/api/v1/items/{old}/restore"),
        serde_json::json!({}),
    )
    .await;
    app.find_item(&library, "A", "old.txt").await;
    app.find_item(&library, "B", "new.txt").await;

    app.cleanup().await;
}
