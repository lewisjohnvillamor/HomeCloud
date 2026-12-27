//! Content search: finding a document by what is written inside it.

mod support;

use axum::http::StatusCode;
use support::TestApp;

async fn library_with_documents(app: &TestApp) -> String {
    app.sign_up_owner().await;
    let library = app.library_id().await;

    app.put_on_disk(
        "invoices/march.txt",
        b"Invoice 4021. One standby generator, delivered to the workshop.",
    );
    app.put_on_disk(
        "invoices/april.txt",
        b"Invoice 4088. Two desk lamps and a kettle.",
    );
    app.put_on_disk("photos/beach.jpg", b"\xFF\xD8\xFF\xE0 not really a jpeg");
    app.scan(&library).await;

    library
}

fn names(response: &support::TestResponse) -> Vec<String> {
    response
        .json()
        .as_array()
        .expect("results")
        .iter()
        .map(|hit| hit["name"].as_str().unwrap_or_default().to_owned())
        .collect()
}

#[tokio::test]
async fn a_document_is_found_by_a_word_inside_it() {
    let Some(app) = TestApp::create().await else {
        return;
    };
    let library = library_with_documents(&app).await;

    let response = app
        .get(&format!("/api/v1/libraries/{library}/search?q=generator"))
        .await;

    assert_eq!(response.status, StatusCode::OK);
    assert_eq!(names(&response), vec!["march.txt"]);
    assert_eq!(response.json()[0]["matched"], "content");

    app.cleanup().await;
}

#[tokio::test]
async fn a_content_match_comes_back_with_a_snippet_showing_why() {
    let Some(app) = TestApp::create().await else {
        return;
    };
    let library = library_with_documents(&app).await;

    let response = app
        .get(&format!("/api/v1/libraries/{library}/search?q=generator"))
        .await;

    let snippet = response.json()[0]["snippet"]
        .as_str()
        .expect("a snippet")
        .to_owned();
    assert!(snippet.contains("<<generator>>"), "{snippet}");
    // Highlighting is markers, not markup: a document cannot inject HTML
    // into the page through a snippet.
    assert!(
        !snippet.contains('<') || !snippet.contains("<b>"),
        "{snippet}"
    );

    app.cleanup().await;
}

#[tokio::test]
async fn a_name_match_still_works_and_is_labelled_as_one() {
    let Some(app) = TestApp::create().await else {
        return;
    };
    let library = library_with_documents(&app).await;

    let response = app
        .get(&format!("/api/v1/libraries/{library}/search?q=april"))
        .await;

    assert_eq!(names(&response), vec!["april.txt"]);
    assert!(
        response.json()[0]["matched"] == "name"
            || response.json()[0]["matched"] == "name_and_content",
        "{}",
        response.text()
    );

    app.cleanup().await;
}

#[tokio::test]
async fn a_word_in_both_the_name_and_the_text_ranks_first() {
    let Some(app) = TestApp::create().await else {
        return;
    };
    let library = library_with_documents(&app).await;
    app.put_on_disk(
        "generator-manual.txt",
        b"How to start the generator safely.",
    );
    app.scan(&library).await;

    let response = app
        .get(&format!("/api/v1/libraries/{library}/search?q=generator"))
        .await;

    let results = names(&response);
    assert_eq!(
        results.first().map(String::as_str),
        Some("generator-manual.txt")
    );
    assert_eq!(response.json()[0]["matched"], "name_and_content");
    assert!(results.contains(&"march.txt".to_owned()), "{results:?}");

    app.cleanup().await;
}

#[tokio::test]
async fn a_multi_word_search_matches_documents_containing_all_of_them() {
    let Some(app) = TestApp::create().await else {
        return;
    };
    let library = library_with_documents(&app).await;

    let both = app
        .get(&format!(
            "/api/v1/libraries/{library}/search?q=generator%20workshop"
        ))
        .await;
    let neither = app
        .get(&format!(
            "/api/v1/libraries/{library}/search?q=generator%20kettle"
        ))
        .await;

    assert_eq!(names(&both), vec!["march.txt"]);
    assert!(names(&neither).is_empty(), "{}", neither.text());

    app.cleanup().await;
}

#[tokio::test]
async fn indexing_skips_files_it_cannot_read_and_says_so_once() {
    let Some(app) = TestApp::create().await else {
        return;
    };
    let library = library_with_documents(&app).await;

    let status = app.get(&format!("/api/v1/libraries/{library}/scan")).await;
    let index = &status.json()["last_index"];

    assert!(
        index["indexed"].as_u64().unwrap_or(0) >= 2,
        "{}",
        status.text()
    );
    // The image is skipped rather than parsed as text.
    assert!(
        index["skipped"].as_u64().unwrap_or(0) >= 1,
        "{}",
        status.text()
    );

    let recorded: (String,) = sqlx::query_as(
        "SELECT status FROM item_text t JOIN items i ON i.id = t.item_id WHERE i.name = 'beach.jpg'",
    )
    .fetch_one(&app.db.pool)
    .await
    .expect("the image was recorded as unreadable");
    assert_eq!(recorded.0, "unsupported");

    app.cleanup().await;
}

#[tokio::test]
async fn a_rescan_does_not_re_read_unchanged_documents() {
    let Some(app) = TestApp::create().await else {
        return;
    };
    let library = library_with_documents(&app).await;

    app.scan(&library).await;
    let status = app.get(&format!("/api/v1/libraries/{library}/scan")).await;

    // Nothing changed on disk, so the second pass has nothing to read.
    assert_eq!(
        status.json()["last_index"]["indexed"],
        0,
        "{}",
        status.text()
    );

    app.cleanup().await;
}

#[tokio::test]
async fn edited_text_is_found_by_its_new_contents() {
    let Some(app) = TestApp::create().await else {
        return;
    };
    let library = library_with_documents(&app).await;

    app.put_on_disk(
        "invoices/march.txt",
        b"Invoice 4021. One transformer instead.",
    );
    app.scan(&library).await;

    let old = app
        .get(&format!("/api/v1/libraries/{library}/search?q=generator"))
        .await;
    let new = app
        .get(&format!("/api/v1/libraries/{library}/search?q=transformer"))
        .await;

    assert!(names(&old).is_empty(), "{}", old.text());
    assert_eq!(names(&new), vec!["march.txt"]);

    app.cleanup().await;
}

#[tokio::test]
async fn trashed_documents_drop_out_of_search() {
    let Some(app) = TestApp::create().await else {
        return;
    };
    let library = library_with_documents(&app).await;
    let item = app.find_item(&library, "invoices", "march.txt").await;
    let id = item["id"].as_str().expect("id").to_owned();

    app.delete(&format!("/api/v1/items/{id}")).await;

    let response = app
        .get(&format!("/api/v1/libraries/{library}/search?q=generator"))
        .await;

    assert!(names(&response).is_empty(), "{}", response.text());

    app.cleanup().await;
}

#[tokio::test]
async fn hostile_queries_are_answered_rather_than_breaking_the_search() {
    let Some(app) = TestApp::create().await else {
        return;
    };
    let library = library_with_documents(&app).await;

    for hostile in [
        "'; DROP TABLE item_text; --",
        "%%%",
        "\"unclosed quote",
        "or or or",
        "&|!():*",
    ] {
        let encoded = urlencoding(hostile);
        let response = app
            .get(&format!("/api/v1/libraries/{library}/search?q={encoded}"))
            .await;

        assert_eq!(response.status, StatusCode::OK, "failed on `{hostile}`");
    }

    // The index is still there and still works.
    let after = app
        .get(&format!("/api/v1/libraries/{library}/search?q=generator"))
        .await;
    assert_eq!(names(&after), vec!["march.txt"]);

    app.cleanup().await;
}

#[tokio::test]
async fn search_stays_inside_the_callers_libraries() {
    let Some(app) = TestApp::create().await else {
        return;
    };
    let library = library_with_documents(&app).await;

    app.forget_session();
    let response = app
        .get(&format!("/api/v1/libraries/{library}/search?q=generator"))
        .await;

    assert_eq!(response.status, StatusCode::UNAUTHORIZED);

    app.cleanup().await;
}

/// Percent-encodes a query string value for the tests above.
fn urlencoding(value: &str) -> String {
    value
        .bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (byte as char).to_string()
            }
            _ => format!("%{byte:02X}"),
        })
        .collect()
}

#[tokio::test]
async fn percent_and_underscore_are_letters_in_a_search_not_wildcards() {
    let Some(app) = TestApp::create().await else {
        return;
    };
    app.sign_up_owner().await;
    let library = app.library_id().await;
    app.upload(&library, "budget.txt", b"a").await;
    app.upload(&library, "my_notes.txt", b"b").await;
    app.upload(&library, "100% done.txt", b"c").await;
    app.upload(&library, "1000 things.txt", b"d").await;

    let names = |query: &'static str| {
        let app = &app;
        let library = library.clone();
        async move {
            let mut names: Vec<String> = app
                .get(&format!(
                    "/api/v1/libraries/{library}/search?q={}",
                    query.replace('%', "%25")
                ))
                .await
                .json()
                .as_array()
                .expect("results")
                .iter()
                .map(|item| item["name"].as_str().expect("name").to_owned())
                .collect();
            names.sort();
            names
        }
    };

    // "_" matched every name, and "100%" matched anything with "100" in it.
    assert_eq!(names("_").await, ["my_notes.txt"]);
    assert_eq!(names("100%").await, ["100% done.txt"]);

    app.cleanup().await;
}

/// Search gathers its matches from one index per way of matching. This
/// holds it to the plain rule those indexes stand in for, evaluated row
/// by row with no index involved.
#[tokio::test]
async fn the_indexes_find_exactly_what_reading_every_file_would() {
    let Some(app) = TestApp::create().await else {
        return;
    };
    app.sign_up_owner().await;
    let library = app.library_id().await;
    for (name, text) in [
        ("Invoice March.txt", "boiler service and warranty"),
        ("notes_2024.txt", "the invoice is in the other folder"),
        ("100% wool.txt", "care label"),
        ("ÉCOLE.txt", "school"),
        ("back\\slash.txt", "nothing here"),
        ("gone.txt", "invoice"),
        ("plain.txt", "unrelated words"),
    ] {
        let uploaded = app.upload(&library, name, text.as_bytes()).await;
        assert_eq!(uploaded.status, StatusCode::OK, "{}", uploaded.text());
        if name == "gone.txt" {
            let id = uploaded.json()["id"].as_str().expect("id").to_owned();
            app.delete(&format!("/api/v1/items/{id}")).await;
        }
    }
    app.scan(&library).await;
    // Labels a picture without needing a model to run.
    sqlx::query(
        "INSERT INTO item_objects
             (item_id, library_id, model, status, labels, confidences,
              search_vector, source_size)
         SELECT id, library_id, 'test', 'labelled', ARRAY['invoice'], ARRAY[0.9],
                to_tsvector('simple', 'invoice'), size_bytes
         FROM items WHERE name = 'plain.txt'",
    )
    .execute(&app.db.pool)
    .await
    .expect("label");

    let id = uuid::Uuid::parse_str(&library).expect("uuid");
    let library_id = homecloud_domain::identity::LibraryId::from_uuid(id);
    let mut found_something = 0;
    for words in [
        "invoice",
        "voic",
        "INVOICE",
        "warranty",
        "_",
        "%",
        "100%",
        "\\",
        "é",
        "école",
        "a",
        "invoice -boiler",
        "-invoice",
        "\"service and\"",
        "or",
        "'",
        "zebra",
        "2024.txt",
    ] {
        let mut expected: Vec<uuid::Uuid> = sqlx::query_scalar(
            "SELECT i.id FROM items i
             LEFT JOIN item_text t ON t.item_id = i.id
             LEFT JOIN item_objects o ON o.item_id = i.id
             WHERE i.library_id = $1 AND i.trashed_at IS NULL AND i.missing_since IS NULL
               AND (strpos(lower(i.name), lower($2)) > 0
                    OR to_tsvector('simple', replace(i.name, '.', ' '))
                       @@ websearch_to_tsquery('simple', $2)
                    OR t.search_vector @@ websearch_to_tsquery('simple', $2)
                    OR o.search_vector @@ websearch_to_tsquery('simple', $2))",
        )
        .bind(id)
        .bind(words)
        .fetch_all(&app.db.pool)
        .await
        .expect("oracle");
        let mut found: Vec<uuid::Uuid> = homecloud_search::query::search_filtered(
            &app.db.pool,
            library_id,
            &homecloud_catalog::Reach::Whole,
            words,
            &Default::default(),
            100,
        )
        .await
        .expect("search")
        .iter()
        .map(|hit| hit.item.as_uuid())
        .collect();
        expected.sort();
        found.sort();
        found_something += expected.len();
        assert_eq!(found, expected, "searching for {words:?}");
    }
    assert!(
        found_something > 20,
        "the oracle matched too little to prove anything"
    );

    app.cleanup().await;
}
