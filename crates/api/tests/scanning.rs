//! Reconciling the catalog with the disk, and reading what it finds.

mod support;

use homecloud_catalog::scan::{self, ScanSummary};
use homecloud_domain::identity::LibraryId;
use homecloud_storage::FilesystemStorage;
use support::TestApp;

struct Library {
    app: TestApp,
    id: LibraryId,
    storage: FilesystemStorage,
}

impl Library {
    async fn create() -> Option<Self> {
        let app = TestApp::create().await?;
        app.sign_up_owner().await;
        let id = LibraryId::from_uuid(app.library_id().await.parse().expect("uuid"));
        let storage = FilesystemStorage::open(app.root_path())
            .await
            .expect("open");
        Some(Self { app, id, storage })
    }

    async fn scan(&self) -> ScanSummary {
        scan::reconcile(&self.app.db.pool, self.id, &self.storage)
            .await
            .expect("scan")
    }

    /// Paths the catalog shows as present.
    async fn live(&self) -> Vec<String> {
        sqlx::query_scalar(
            "SELECT relative_path FROM items
             WHERE missing_since IS NULL AND trashed_at IS NULL ORDER BY relative_path",
        )
        .fetch_all(&self.app.db.pool)
        .await
        .expect("paths")
    }

    async fn id_of(&self, path: &str) -> uuid::Uuid {
        sqlx::query_scalar("SELECT id FROM items WHERE relative_path = $1")
            .bind(path)
            .fetch_one(&self.app.db.pool)
            .await
            .expect("id")
    }
}

#[tokio::test]
async fn a_second_look_at_an_unchanged_library_writes_nothing() {
    let Some(library) = Library::create().await else {
        return;
    };
    // More than one write's worth in one folder, and folders within folders.
    for n in 0..1_100 {
        library.app.put_on_disk(&format!("many/{n}.txt"), b"x");
    }
    library.app.put_on_disk("a/b/c/deep.txt", b"deep");
    library.app.put_on_disk("top.jpg", b"top");

    let first = library.scan().await;
    assert_eq!(
        (first.scanned, first.changed, first.missing),
        (1_106, 1_106, 0)
    );
    assert_eq!(library.live().await.len(), 1_106);

    let second = library.scan().await;
    assert_eq!(
        (second.scanned, second.changed, second.missing),
        (1_106, 0, 0)
    );

    // One file changing is one write. (Its folder is not touched.)
    library.app.put_on_disk("a/b/c/deep.txt", b"deeper");
    assert_eq!(library.scan().await.changed, 1);

    library.app.cleanup().await;
}

#[tokio::test]
async fn what_vanishes_is_missing_with_everything_in_it_and_comes_back_as_itself() {
    let Some(library) = Library::create().await else {
        return;
    };
    let app = &library.app;
    app.put_on_disk("keep/here.txt", b"1");
    app.put_on_disk("drive/photos/2019/beach.jpg", b"2");
    app.put_on_disk("was-a-folder/inside.txt", b"3");
    library.scan().await;
    let beach = library.id_of("drive/photos/2019/beach.jpg").await;

    std::fs::rename(
        app.root_path().join("drive"),
        app.root_path().join("../away"),
    )
    .expect("unplug");
    std::fs::remove_dir_all(app.root_path().join("was-a-folder")).expect("remove");
    app.put_on_disk("was-a-folder", b"now a file");
    let gone = library.scan().await;
    assert_eq!(
        gone.missing, 5,
        "drive, photos, 2019, beach.jpg, inside.txt"
    );
    assert_eq!(
        library.live().await,
        ["keep", "keep/here.txt", "was-a-folder"]
    );
    assert_eq!(library.scan().await.missing, 0, "missing is counted once");

    std::fs::rename(
        app.root_path().join("../away"),
        app.root_path().join("drive"),
    )
    .expect("replug");
    library.scan().await;
    assert_eq!(library.id_of("drive/photos/2019/beach.jpg").await, beach);
    assert!(library
        .live()
        .await
        .contains(&"drive/photos/2019/beach.jpg".to_owned()));

    library.app.cleanup().await;
}

#[tokio::test]
async fn trashed_files_stay_trashed_when_their_name_is_used_again() {
    let Some(library) = Library::create().await else {
        return;
    };
    library.app.put_on_disk("note.txt", b"old");
    library.scan().await;
    let old = library.id_of("note.txt").await;
    library.app.delete(&format!("/api/v1/items/{old}")).await;
    library.app.put_on_disk("note.txt", b"new");

    let found = library.scan().await;

    assert_eq!((found.changed, found.missing), (1, 0));
    let trashed: bool =
        sqlx::query_scalar("SELECT trashed_at IS NOT NULL FROM items WHERE id = $1")
            .bind(old)
            .fetch_one(&library.app.db.pool)
            .await
            .expect("row");
    assert!(trashed);

    library.app.cleanup().await;
}

#[tokio::test]
async fn one_scan_is_enough_to_read_a_library_of_any_size() {
    let Some(library) = Library::create().await else {
        return;
    };
    // More than two helpings (500 at a time), so finishing takes more than
    // the one a scan does itself.
    for n in 0..1_200 {
        library
            .app
            .put_on_disk(&format!("p/{n}.png"), b"\x89PNG\r\n\x1a\n");
    }
    // Started, not waited for with the helper, whose patience is for a
    // handful of files. What matters is that nobody asks a second time.
    let started = library
        .app
        .post_json(
            &format!("/api/v1/libraries/{}/scan", library.app.library_id().await),
            serde_json::json!({}),
        )
        .await;
    assert!(started.status.is_success(), "{}", started.text());

    let waiting = "SELECT count(*) FROM items i LEFT JOIN item_text t ON t.item_id = i.id
         WHERE i.kind = 'file'
           AND (i.photo_metadata_at IS NULL OR t.item_id IS NULL OR i.content_hash IS NULL)";
    let mut left = 1;
    for _ in 0..600 {
        left = sqlx::query_scalar::<_, i64>(waiting)
            .fetch_one(&library.app.db.pool)
            .await
            .expect("count");
        let found: i64 = sqlx::query_scalar("SELECT count(*) FROM items WHERE kind = 'file'")
            .fetch_one(&library.app.db.pool)
            .await
            .expect("count");
        if left == 0 && found == 1_200 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    assert_eq!(left, 0, "still unread, with nothing going to read them");

    library.app.cleanup().await;
}

#[tokio::test]
async fn a_reading_that_ends_after_ai_is_turned_off_is_not_kept() {
    let Some(library) = Library::create().await else {
        return;
    };
    // The library has not said yes, which is also what a pass already
    // under way finds when the owner says no.
    library.app.put_on_disk("scan.png", b"not really a picture");
    library.scan().await;

    homecloud_api::ocr::read_library(&library.app.db.pool, library.id, &library.storage).await;

    let written: i64 = sqlx::query_scalar("SELECT count(*) FROM item_text WHERE source = 'ocr'")
        .fetch_one(&library.app.db.pool)
        .await
        .expect("count");
    assert_eq!(written, 0);

    library.app.cleanup().await;
}
