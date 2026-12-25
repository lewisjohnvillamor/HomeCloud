//! PDFs that would take the server down with them.

mod support;

use std::time::Duration;

use homecloud_search::extract::Status;
use support::TestApp;

/// A PDF of these objects, numbered from one; the first is the catalog.
fn pdf(objects: &[&str]) -> Vec<u8> {
    let mut file = String::from("%PDF-1.7\n");
    let mut offsets = Vec::new();
    for (index, object) in objects.iter().enumerate() {
        offsets.push(file.len());
        file.push_str(&format!("{} 0 obj\n{object}\nendobj\n", index + 1));
    }
    let xref = file.len();
    let size = objects.len() + 1;
    file.push_str(&format!("xref\n0 {size}\n0000000000 65535 f \n"));
    for offset in offsets {
        file.push_str(&format!("{offset:010} 00000 n \n"));
    }
    file.push_str(&format!(
        "trailer\n<</Size {size}/Root 1 0 R>>\nstartxref\n{xref}\n%%EOF\n"
    ));
    file.into_bytes()
}

const CATALOG: &str = "<</Type/Catalog/Pages 2 0 R>>";
const PAGES: &str = "<</Type/Pages/Kids[3 0 R]/Count 1>>";

fn ordinary() -> Vec<u8> {
    let text = "BT /F 12 Tf 10 50 Td (Boiler warranty) Tj ET";
    pdf(&[
        CATALOG,
        PAGES,
        "<</Type/Page/Parent 2 0 R/MediaBox[0 0 200 99]/Contents 4 0 R/Resources<</Font<</F 5 0 R>>>>>>",
        &format!("<</Length {}>>stream\n{text}\nendstream", text.len()),
        "<</Type/Font/Subtype/Type1/BaseFont/Helvetica/Encoding/WinAnsiEncoding>>",
    ])
}

/// Its picture contains itself: reading it runs out of stack, which ends
/// the process rather than raising an error.
fn contains_itself() -> Vec<u8> {
    pdf(&[
        CATALOG,
        PAGES,
        "<</Type/Page/Parent 2 0 R/MediaBox[0 0 9 9]/Contents 4 0 R/Resources<</XObject<</X 5 0 R>>>>>>",
        "<</Length 5>>stream\n/X Do\nendstream",
        "<</Type/XObject/Subtype/Form/BBox[0 0 9 9]/Resources<</XObject<</X 5 0 R>>>>/Length 5>>stream\n/X Do\nendstream",
    ])
}

/// Its page is its own parent: reading it never ends.
fn its_own_parent() -> Vec<u8> {
    pdf(&[
        CATALOG,
        PAGES,
        "<</Type/Page/Parent 3 0 R/Contents 4 0 R>>",
        "<</Length 5>>stream\nBT ET\nendstream",
    ])
}

#[tokio::test]
async fn a_hostile_pdf_is_unreadable_and_the_others_are_still_found() {
    let Some(app) = TestApp::create().await else {
        return;
    };
    app.sign_up_owner().await;
    let library = app.library_id().await;
    app.put_on_disk("a-trap.pdf", &contains_itself());
    app.put_on_disk("b-boiler.pdf", &ordinary());
    app.scan(&library).await;

    let found = app
        .get(&format!("/api/v1/libraries/{library}/search?q=warranty"))
        .await;
    assert!(found.text().contains("b-boiler.pdf"), "{}", found.text());

    // Recorded, so the next start does not try it again.
    let status: String = sqlx::query_scalar(
        "SELECT status FROM item_text t JOIN items i ON i.id = t.item_id WHERE i.name = 'a-trap.pdf'",
    )
    .fetch_one(&app.db.pool)
    .await
    .expect("recorded");
    assert_eq!(status, "failed");

    app.cleanup().await;
}

#[tokio::test]
async fn a_pdf_that_never_ends_is_given_up_on() {
    homecloud_api::pdf::use_reader(env!("CARGO_BIN_EXE_homecloud-api").into());

    let read = homecloud_api::pdf::read_within(its_own_parent(), Duration::from_secs(2)).await;

    assert_eq!(read.status, Status::Failed);
}
