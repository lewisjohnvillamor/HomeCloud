//! The sync program against a real server.

mod support;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use homecloud_sync::{Options, Report, Sync};
use serde_json::json;
use support::TestApp;

struct World {
    app: TestApp,
    address: String,
    password: String,
}

impl World {
    async fn create() -> Option<Self> {
        let app = TestApp::create().await?;
        app.sign_up_owner().await;
        let made = app
            .post_json("/api/v1/auth/devices", json!({ "name": "t" }))
            .await;
        let password = made.json()["password"]
            .as_str()
            .expect("password")
            .to_owned();
        fs::create_dir(app.root_path().join("Docs")).expect("docs");
        let address = format!("{}/dav/Home/Docs", app.serve().await);
        Some(Self {
            app,
            address,
            password,
        })
    }

    fn server(&self) -> PathBuf {
        self.app.root_path().join("Docs")
    }

    fn computer(&self, name: &str) -> Computer<'_> {
        Computer {
            world: self,
            name: name.to_owned(),
            folder: tempfile::tempdir().expect("folder"),
        }
    }
}

struct Computer<'a> {
    world: &'a World,
    name: String,
    folder: tempfile::TempDir,
}

impl Computer<'_> {
    fn path(&self) -> &Path {
        self.folder.path()
    }

    fn options(&self) -> Options {
        Options {
            folder: self.path().to_owned(),
            address: self.world.address.clone(),
            name: "Ada".to_owned(),
            password: self.world.password.clone(),
            computer: self.name.clone(),
            allow_deletes: false,
        }
    }

    /// As a program started afresh each time, so memory has to survive.
    async fn sync(&self) -> Report {
        let report = Sync::open(self.options())
            .expect("open")
            .run()
            .await
            .expect("run");
        assert_eq!(report.failed, [], "on {}", self.name);
        report
    }
}

fn write(root: &Path, path: &str, contents: &str) {
    let file = root.join(path);
    fs::create_dir_all(file.parent().expect("parent")).expect("mkdir");
    fs::write(file, contents).expect("write");
}

fn read(root: &Path, path: &str) -> Option<String> {
    fs::read_to_string(root.join(path)).ok()
}

/// Every file under a folder and what is in it, leaving out the sync's own.
fn contents(root: &Path) -> BTreeMap<String, String> {
    fn walk(root: &Path, at: &Path, into: &mut BTreeMap<String, String>) {
        for entry in fs::read_dir(at).expect("read") {
            let path = entry.expect("entry").path();
            if path.is_dir() {
                walk(root, &path, into);
            } else {
                into.insert(
                    path.strip_prefix(root)
                        .expect("inside")
                        .to_str()
                        .expect("text")
                        .to_owned(),
                    fs::read_to_string(&path).expect("text"),
                );
            }
        }
    }
    let mut all = BTreeMap::new();
    walk(root, root, &mut all);
    all.retain(|path, _| !path.starts_with(".homecloud-sync/"));
    all
}

#[tokio::test(flavor = "multi_thread")]
async fn two_computers_and_the_server_stay_the_same() {
    let Some(world) = World::create().await else {
        return;
    };
    let (desk, lap) = (world.computer("desk"), world.computer("lap"));

    write(desk.path(), "plans/a & b #1?.txt", "one");
    write(desk.path(), "top.txt", "two");
    fs::create_dir(desk.path().join("empty")).expect("mkdir");
    assert_eq!(desk.sync().await.uploaded, 2);
    assert_eq!(lap.sync().await.downloaded, 2);
    assert_eq!(contents(lap.path()), contents(desk.path()));
    assert_eq!(contents(&world.server()), contents(desk.path()));
    assert!(lap.path().join("empty").is_dir());

    // Nothing more to do, on either.
    assert_eq!(desk.sync().await, Report::default());
    assert_eq!(lap.sync().await, Report::default());

    // An edit, a new file on the server, and a deletion.
    write(lap.path(), "top.txt", "two, edited");
    write(&world.server(), "from-the-web.txt", "three");
    fs::remove_dir_all(lap.path().join("plans")).expect("remove");
    lap.sync().await;
    desk.sync().await;
    for side in [desk.path(), &world.server()] {
        assert_eq!(read(side, "top.txt").as_deref(), Some("two, edited"));
        assert_eq!(read(side, "from-the-web.txt").as_deref(), Some("three"));
        assert!(!side.join("plans").exists(), "{}", side.display());
    }

    world.app.cleanup().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_changed_in_both_places_is_kept_twice() {
    let Some(world) = World::create().await else {
        return;
    };
    let (desk, lap) = (world.computer("desk"), world.computer("Ada's lap/top"));
    write(desk.path(), "essay.txt", "draft");
    desk.sync().await;
    lap.sync().await;

    write(desk.path(), "essay.txt", "the desk's ending");
    write(lap.path(), "essay.txt", "the laptop's own ending");
    desk.sync().await;
    let report = lap.sync().await;
    desk.sync().await;

    let copy = &report.conflicts[0];
    assert!(
        copy.starts_with("essay (from Ada's lap-top, 20") && copy.ends_with(").txt"),
        "{copy}"
    );
    for side in [desk.path(), lap.path(), &world.server()] {
        assert_eq!(
            read(side, "essay.txt").as_deref(),
            Some("the desk's ending")
        );
        assert_eq!(read(side, copy).as_deref(), Some("the laptop's own ending"));
    }

    // Changed the same way in both is no conflict.
    write(desk.path(), "essay.txt", "agreed");
    write(lap.path(), "essay.txt", "agreed");
    desk.sync().await;
    assert_eq!(lap.sync().await.conflicts, Vec::<String>::new());

    world.app.cleanup().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_disk_that_is_not_there_deletes_nothing() {
    let Some(world) = World::create().await else {
        return;
    };
    let desk = world.computer("desk");
    for n in 0..5 {
        write(desk.path(), &format!("{n}.txt"), "x");
    }
    desk.sync().await;

    // The files are gone and the folder is not, as when a disk mounted
    // there has gone away but something remembers the last sync.
    for n in 0..5 {
        fs::remove_file(desk.path().join(format!("{n}.txt"))).expect("remove");
    }
    let refused = Sync::open(desk.options())
        .expect("open")
        .run()
        .await
        .expect_err("stopped");
    assert!(refused.to_string().contains("--allow-deletes"), "{refused}");
    assert_eq!(contents(&world.server()).len(), 5);

    // And the other way: the server's disk away.
    for n in 0..5 {
        write(desk.path(), &format!("{n}.txt"), "x");
    }
    desk.sync().await;
    fs::remove_dir_all(world.server()).expect("unplug");
    fs::create_dir(world.server()).expect("empty mount");
    Sync::open(desk.options())
        .expect("open")
        .run()
        .await
        .expect_err("stopped");
    assert_eq!(contents(desk.path()).len(), 5);

    // Meant, and said so.
    let mut options = desk.options();
    options.allow_deletes = true;
    let report = Sync::open(options).expect("open").run().await.expect("run");
    assert_eq!(report.deleted, 5);
    assert_eq!(contents(desk.path()).len(), 0);

    world.app.cleanup().await;
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn what_cannot_be_synced_is_left_alone_and_not_taken_for_deleted() {
    let Some(world) = World::create().await else {
        return;
    };
    let desk = world.computer("desk");
    write(desk.path(), "real.txt", "x");
    write(desk.path(), "other.txt", "y");
    desk.sync().await;

    let outside = tempfile::tempdir().expect("outside");
    write(outside.path(), "secret.txt", "secret");
    fs::remove_file(desk.path().join("real.txt")).expect("remove");
    std::os::unix::fs::symlink(
        outside.path().join("secret.txt"),
        desk.path().join("real.txt"),
    )
    .expect("link");
    let report = desk.sync().await;

    assert_eq!(report.held.len(), 1, "{:?}", report.held);
    assert_eq!(report.deleted + report.uploaded, 0);
    assert_eq!(read(&world.server(), "real.txt").as_deref(), Some("x"));

    world.app.cleanup().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_wrong_password_or_a_second_copy_stops_before_anything_happens() {
    let Some(world) = World::create().await else {
        return;
    };
    let desk = world.computer("desk");
    write(desk.path(), "a.txt", "a");
    let mut options = desk.options();
    options.password = "wrong".to_owned();
    let refused = Sync::open(options)
        .expect("open")
        .run()
        .await
        .expect_err("refused");
    assert!(refused.to_string().contains("password"), "{refused}");

    let running = Sync::open(desk.options()).expect("open");
    assert!(
        Sync::open(desk.options()).is_err(),
        "two at once on one folder"
    );
    drop(running);
    desk.sync().await;
    // Pointed somewhere else, the same folder would look all deleted.
    let mut elsewhere = desk.options();
    elsewhere.address = elsewhere.address.replace("/Docs", "");
    assert!(Sync::open(elsewhere).is_err());

    world.app.cleanup().await;
}

/// Small and repeatable: a seed that fails, fails again.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % sides as u64) as usize
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn whatever_happens_everyone_agrees_and_nothing_written_is_lost() {
    let names = [
        "a.txt",
        "b.txt",
        "x/a.txt",
        "x/y/c.txt",
        "z/d.txt",
        "é ü.txt",
    ];
    // More than the usual few when hunting: HOMECLOUD_SYNC_SEEDS=200.
    let seeds = std::env::var("HOMECLOUD_SYNC_SEEDS")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(4u64);
    let mut checked = 0;
    for seed in 1..=seeds {
        let Some(world) = World::create().await else {
            return;
        };
        let computers = [world.computer("desk"), world.computer("lap")];
        // So that the alarm for losing everything stays quiet.
        for n in 0..6 {
            write(
                &world.server(),
                &format!("keep/{n}.txt"),
                &format!("keep {n}"),
            );
        }
        let mut dice = Dice(seed * 7_919);
        // Everything the server or a sync has seen, and so must not lose.
        let mut seen = BTreeSet::new();

        for step in 0..70 {
            // Longer than a step of the disk's clock. Two computers saving
            // files of one length within the same one is a coincidence of
            // milliseconds that size and time cannot tell apart.
            std::thread::sleep(std::time::Duration::from_millis(12));
            let place = dice.roll(3);
            let root = computers
                .get(place)
                .map_or_else(|| world.server(), |c| c.path().to_owned());
            let name = names[dice.roll(names.len())];
            match dice.roll(8) {
                0..=2 => {
                    let text = format!("{seed}.{step} at {place}");
                    // Into the drive as a person would, not behind it, so
                    // the server has the chance to keep what it replaces.
                    if place == 2 {
                        put(&world, name, &text).await;
                        seen.insert(text);
                    } else {
                        write(&root, name, &text);
                    }
                }
                3 if place == 2 => delete(&world, name).await,
                4 if place < 2 => {
                    let to = names[dice.roll(names.len())];
                    if root.join(name).exists() && !root.join(to).exists() {
                        fs::create_dir_all(root.join(to).parent().expect("parent")).expect("mkdir");
                        fs::rename(root.join(name), root.join(to)).expect("rename");
                    }
                }
                _ if place < 2 => {
                    seen.extend(contents(computers[place].path()).into_values());
                    computers[place].sync().await;
                }
                _ => {}
            }
        }
        for _ in 0..3 {
            for computer in &computers {
                seen.extend(contents(computer.path()).into_values());
                computer.sync().await;
            }
        }

        let truth = contents(&world.server());
        for computer in &computers {
            assert_eq!(
                contents(computer.path()),
                truth,
                "seed {seed}: {} differs",
                computer.name
            );
        }

        // Live, in a trash, set aside or an old version: somewhere.
        let mut found = BTreeSet::new();
        for root in [
            world.app.root_path().to_owned(),
            computers[0].path().to_owned(),
            computers[1].path().to_owned(),
        ] {
            found.extend(everything(&root));
        }
        let lost: Vec<_> = seen.difference(&found).collect();
        assert!(lost.is_empty(), "seed {seed}: lost {lost:?}");
        checked += seen.len();

        world.app.cleanup().await;
    }
    assert!(
        checked as u64 > seeds * 15,
        "too little happened to prove anything"
    );
}

fn everything(root: &Path) -> BTreeSet<String> {
    let mut all = BTreeSet::new();
    let mut waiting = vec![root.to_owned()];
    while let Some(folder) = waiting.pop() {
        for entry in fs::read_dir(folder).expect("read") {
            let path = entry.expect("entry").path();
            if path.is_dir() {
                waiting.push(path);
            } else if let Ok(text) = fs::read_to_string(path) {
                all.insert(text);
            }
        }
    }
    all
}

async fn drive(world: &World, method: &str, path: &str, body: &str) -> u16 {
    use base64::Engine;
    let credentials =
        base64::engine::general_purpose::STANDARD.encode(format!("Ada:{}", world.password));
    let path = path
        .replace(' ', "%20")
        .replace('é', "%C3%A9")
        .replace('ü', "%C3%BC");
    let request = axum::http::Request::builder()
        .method(method)
        .uri(format!("/dav/Home/Docs/{path}"))
        .header("authorization", format!("Basic {credentials}"))
        .body(axum::body::Body::from(body.to_owned()))
        .expect("request");
    world.app.send(request).await.status.as_u16()
}

async fn put(world: &World, path: &str, text: &str) {
    let mut folder = String::new();
    for name in path
        .split('/')
        .rev()
        .skip(1)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
    {
        folder = format!("{folder}{name}/");
        drive(world, "MKCOL", &folder, "").await;
    }
    let status = drive(world, "PUT", path, text).await;
    assert!(matches!(status, 201 | 204), "{path}: {status}");
}

async fn delete(world: &World, path: &str) {
    let status = drive(world, "DELETE", path, "").await;
    assert!(matches!(status, 204 | 404), "{path}: {status}");
}

#[tokio::test]
async fn an_edit_in_a_folder_deleted_on_the_server_puts_the_folder_back() {
    let Some(world) = World::create().await else {
        return;
    };
    let desk = world.computer("desk");
    for name in ["Trip/Day 1/a.txt", "b.txt", "c.txt", "d.txt"] {
        write(desk.path(), name, "first");
    }
    desk.sync().await;
    delete(&world, "Trip").await;
    write(desk.path(), "Trip/Day 1/a.txt", "edited since");

    let report = desk.sync().await;

    assert!(report.failed.is_empty(), "{:?}", report.failed);
    assert_eq!(
        read(&world.server(), "Trip/Day 1/a.txt").as_deref(),
        Some("edited since")
    );
    world.app.cleanup().await;
}

#[tokio::test]
async fn one_awkward_thing_does_not_stop_the_rest() {
    let Some(world) = World::create().await else {
        return;
    };
    // A name Linux allows, and a file Finder left where only HomeCloud's
    // own folders are expected.
    write(&world.server(), "a\\b.txt", "odd");
    write(&world.server(), "plain.txt", "plain");
    let desk = world.computer("desk");
    let litter = desk.path().join(".homecloud-sync/set-aside/.DS_Store");
    write(desk.path(), ".homecloud-sync/set-aside/.DS_Store", "");
    fs::File::options()
        .write(true)
        .open(&litter)
        .expect("open")
        .set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(40 * 86_400))
        .expect("age");

    desk.sync().await;
    assert_eq!(read(desk.path(), "a\\b.txt").as_deref(), Some("odd"));
    assert!(!litter.exists());

    // Someone who may only look still gets what is new.
    sqlx::query("UPDATE library_members SET role = 'viewer'")
        .execute(&world.app.db.pool)
        .await
        .expect("viewer");
    fs::create_dir(desk.path().join("mine")).expect("folder");
    write(&world.server(), "later.txt", "later");
    let report = Sync::open(desk.options())
        .expect("opens")
        .run()
        .await
        .expect("runs");
    assert_eq!(read(desk.path(), "later.txt").as_deref(), Some("later"));
    assert_eq!(report.failed.len(), 1, "{:?}", report.failed);
    assert_eq!(report.failed[0].0, "mine");

    world.app.cleanup().await;
}

#[tokio::test]
async fn ordinary_punctuation_in_a_folder_name_is_fine() {
    let Some(world) = World::create().await else {
        return;
    };
    let library = world.address.trim_end_matches("/Docs").to_owned();
    for name in ["Ada's", "Old (2)", "R&D", "a, b + c!", "é"] {
        let there = world.app.root_path().join(name);
        fs::create_dir(&there).expect("folder");
        write(&there, "x.txt", name);
        let desk = world.computer("desk");
        let options = Options {
            address: format!("{library}/{name}"),
            ..desk.options()
        };
        Sync::open(options)
            .expect("opens")
            .run()
            .await
            .unwrap_or_else(|error| panic!("{name}: {error:#}"));
        assert_eq!(read(desk.path(), "x.txt").as_deref(), Some(name));
    }
    world.app.cleanup().await;
}
