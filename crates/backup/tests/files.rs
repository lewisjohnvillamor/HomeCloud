//! Backups of a real folder, and what comes back out of them.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::time::{Duration, SystemTime};

use homecloud_backup::destination::{Destination, Place, Snapshot};
use homecloud_backup::files::{self, Backup, Checked, Copied};
use homecloud_backup::{BackupError, Progress};
use tempfile::TempDir;
use time::OffsetDateTime;

struct Server {
    library: TempDir,
    disk: TempDir,
    to: Destination,
    day: i64,
}

impl Server {
    fn new() -> Self {
        let disk = TempDir::new().expect("disk");
        Self {
            library: TempDir::new().expect("library"),
            to: Destination::create(disk.path()).expect("destination"),
            disk,
            day: 0,
        }
    }

    fn put(&self, path: &str, contents: &str) {
        put(self.library.path(), path, contents);
    }

    fn backed_up(&self, path: &str) -> Option<String> {
        fs::read_to_string(self.disk.path().join("homecloud-backup/files").join(path)).ok()
    }

    fn begin(&mut self) -> String {
        self.day += 1;
        let now = OffsetDateTime::from_unix_timestamp(1_700_000_000).expect("time")
            + time::Duration::days(self.day);
        self.to.begin(now).expect("begin")
    }

    fn copy(&self, name: &str, accept_gone: bool) -> Result<Copied, BackupError> {
        self.job(name, accept_gone, |backup| backup.copy())
    }

    fn job<T>(&self, name: &str, accept_gone: bool, run: impl Fn(&Backup) -> T) -> T {
        run(&Backup {
            library: self.library.path(),
            to: &self.to,
            name,
            progress: &Progress::default(),
            accept_gone,
        })
    }

    fn back_up(&mut self) -> (String, Copied, Checked) {
        let name = self.begin();
        let copied = self.copy(&name, true).expect("copy");
        let checked = self
            .job(&name, true, |backup| backup.check())
            .expect("check");
        self.finish(&name, &copied);
        (name, copied, checked)
    }

    fn finish(&self, name: &str, copied: &Copied) {
        self.to
            .finish(&Snapshot {
                format: 1,
                name: name.to_owned(),
                files: copied.files,
                bytes: copied.bytes,
                library: String::new(),
                schema: 1,
                server: String::new(),
                database_checked: true,
            })
            .expect("finish");
        self.job(name, true, |backup| backup.tidy());
    }

    fn restore(&self, name: &str) -> BTreeMap<String, String> {
        let into = TempDir::new().expect("restore folder");
        let restored =
            files::restore(&self.to, name, into.path(), &Progress::default()).expect("restore");
        assert_eq!(restored.problems.count, 0, "{:?}", restored.problems.first);
        files::restore_is_done(into.path()).expect("done");
        contents(into.path())
    }
}

fn put(root: &Path, path: &str, contents: &str) {
    let path = root.join(path);
    fs::create_dir_all(path.parent().expect("parent")).expect("folder");
    fs::write(&path, contents).expect("write");
}

/// Every file and empty folder under one, by path.
fn contents(root: &Path) -> BTreeMap<String, String> {
    fn walk(root: &Path, folder: &Path, found: &mut BTreeMap<String, String>) {
        for entry in fs::read_dir(folder).expect("list") {
            let path = entry.expect("entry").path();
            let name = path.strip_prefix(root).expect("inside").to_string_lossy();
            if path.is_dir() {
                found.insert(format!("{name}/"), String::new());
                walk(root, &path, found);
            } else {
                found.insert(name.into(), fs::read_to_string(&path).expect("read"));
            }
        }
    }
    let mut found = BTreeMap::new();
    walk(root, root, &mut found);
    found
}

#[test]
fn every_backup_comes_back_as_the_library_was_then() {
    let mut server = Server::new();
    let mut then = Vec::new();

    server.put("letters/a.txt", "first");
    server.put("letters/b.txt", "stays");
    server.put("letters.old/c.txt", "sorts between");
    server.put("thing", "a file");
    server.put("other/deep/x.txt", "x");
    fs::create_dir(server.library.path().join("empty")).expect("empty");
    then.push((server.back_up().0, contents(server.library.path())));

    // Changed, gone, and a file and a folder trading places.
    server.put("letters/a.txt", "second");
    fs::remove_file(server.library.path().join("letters.old/c.txt")).expect("remove");
    fs::remove_file(server.library.path().join("thing")).expect("remove");
    server.put("thing/inside.txt", "a folder now");
    fs::remove_dir_all(server.library.path().join("other")).expect("remove");
    server.put("other", "a file now");
    then.push((server.back_up().0, contents(server.library.path())));

    server.put("letters/a.txt", "third");
    server.put("letters.old/c.txt", "back, and different");
    fs::remove_dir_all(server.library.path().join("thing")).expect("remove");
    then.push((server.back_up().0, contents(server.library.path())));

    for (name, library) in then {
        assert_eq!(server.restore(&name), library, "{name}");
    }
    assert_eq!(server.backed_up("letters/a.txt").as_deref(), Some("third"));
    assert!(server.backed_up("thing/inside.txt").is_none());
}

#[test]
fn only_what_changed_is_copied_again() {
    let mut server = Server::new();
    server.put("a", "one");
    server.put("b", "two");
    let (_, first, checked) = server.back_up();
    assert_eq!((first.files, first.copied, checked.files), (2, 2, 2));

    server.put("b", "changed");
    let (_, second, checked) = server.back_up();
    assert_eq!((second.files, second.copied), (2, 1));
    // The other was read back a moment ago.
    assert_eq!(checked.files, 1);
}

#[test]
fn dates_come_back_exactly() {
    let mut server = Server::new();
    server.put("photo.jpg", "x");
    let taken = SystemTime::UNIX_EPOCH + Duration::new(1_000_000_000, 123_456_789);
    fs::File::options()
        .write(true)
        .open(server.library.path().join("photo.jpg"))
        .and_then(|file| file.set_modified(taken))
        .expect("date");
    let (name, _, _) = server.back_up();

    let into = TempDir::new().expect("folder");
    files::restore(&server.to, &name, into.path(), &Progress::default()).expect("restore");
    let meta = fs::metadata(into.path().join("photo.jpg")).expect("restored");
    assert_eq!(meta.modified().expect("date"), taken);
}

#[test]
fn a_library_that_went_away_does_not_empty_the_backup() {
    let mut server = Server::new();
    server.put("a", "one");
    server.put("b", "two");
    server.back_up();

    fs::remove_file(server.library.path().join("a")).expect("remove");
    fs::remove_file(server.library.path().join("b")).expect("remove");
    let name = server.begin();
    assert!(matches!(
        server.copy(&name, false),
        Err(BackupError::MostlyGone { gone: 2, total: 2 })
    ));
    assert_eq!(server.backed_up("a").as_deref(), Some("one"));

    // Unless that is what its owner meant.
    assert_eq!(server.copy(&name, true).expect("copy").gone, 2);
    assert!(server.backed_up("a").is_none());
}

#[cfg(unix)]
#[test]
fn what_cannot_be_read_keeps_its_last_copy() {
    use std::os::unix::fs::PermissionsExt;
    let mut server = Server::new();
    server.put("shut/a.txt", "inside");
    server.put("b.txt", "beside");
    let (_, _, _) = server.back_up();

    let shut = server.library.path().join("shut");
    fs::set_permissions(&shut, fs::Permissions::from_mode(0o000)).expect("shut");
    if fs::read_dir(&shut).is_ok() {
        return; // Run by root, whom nothing stops.
    }
    let name = server.begin();
    let copied = server.copy(&name, false).expect("copy");
    fs::set_permissions(&shut, fs::Permissions::from_mode(0o755)).expect("open");
    assert_eq!(
        (copied.gone, copied.problems.count, copied.files),
        (0, 1, 2)
    );
    assert_eq!(server.backed_up("shut/a.txt").as_deref(), Some("inside"));
}

#[cfg(unix)]
#[test]
fn links_are_not_followed_and_are_counted() {
    let mut server = Server::new();
    let outside = TempDir::new().expect("outside");
    put(outside.path(), "secret", "not yours");
    server.put("a", "one");
    std::os::unix::fs::symlink(outside.path(), server.library.path().join("link")).expect("link");
    let (name, copied, _) = server.back_up();
    assert_eq!((copied.files, copied.left_out), (1, 1));
    assert_eq!(server.restore(&name).len(), 1);
}

#[test]
fn thumbnails_and_half_sent_files_are_left_out_and_versions_are_not() {
    let mut server = Server::new();
    server.put(".homecloud-derivatives/t.webp", "rebuilt");
    server.put(".homecloud-incoming/upload-1", "half");
    server.put(".homecloud-versions/v1", "an earlier letter");
    server.put(".homecloud-trash/1-letter", "thrown away");
    let (name, _, _) = server.back_up();
    let restored = server.restore(&name);
    assert!(restored.contains_key(".homecloud-versions/v1"));
    assert!(restored.contains_key(".homecloud-trash/1-letter"));
    assert!(!restored
        .keys()
        .any(|path| path.contains("incoming") || path.contains("deriv")));
}

#[test]
fn a_damaged_copy_is_noticed_and_copied_again() {
    let mut server = Server::new();
    server.put("a", "the right words");
    let name = server.begin();
    let copied = server.copy(&name, false).expect("copy");
    put(
        server.disk.path(),
        "homecloud-backup/files/a",
        "the wrong words",
    );
    let checked = server
        .job(&name, false, |backup| backup.check())
        .expect("check");
    assert_eq!((checked.files, checked.problems.count), (0, 1));
    server.finish(&name, &copied);

    let (name, copied, checked) = server.back_up();
    assert_eq!((copied.copied, checked.problems.count), (1, 0));
    assert_eq!(server.restore(&name)["a"], "the right words");
}

#[test]
fn a_large_library_is_read_back_over_several_backups() {
    let mut server = Server::new();
    for name in ["a", "b", "c"] {
        server.put(name, "12345");
    }
    let mut waiting = Vec::new();
    for _ in 0..3 {
        let name = server.begin();
        let copied = server.copy(&name, false).expect("copy");
        let checked = server
            .job(&name, false, |backup| backup.check_within(5))
            .expect("check");
        assert_eq!(checked.files, 1);
        waiting.push(checked.waiting);
        server.finish(&name, &copied);
    }
    assert_eq!(waiting, [2, 1, 0]);
}

/// Interrupted at every point it can be, as by a power cut: what is on the
/// disk is whatever had been moved, and the list ends mid-line.
#[test]
fn an_interrupted_backup_goes_on_without_losing_the_one_before() {
    let mut server = Server::new();
    for name in ["a", "b", "c", "d"] {
        server.put(name, &format!("old {name}"));
    }
    let (first, _, _) = server.back_up();
    let before = contents(server.library.path());
    for name in ["a", "b", "c", "d"] {
        server.put(name, &format!("newer {name}"));
    }

    let name = server.begin();
    server.copy(&name, false).expect("copy");
    // As if only `a` had been listed when the power went, though all four
    // had been moved.
    let folder = server.to.folder_of(&name);
    let done = fs::read_to_string(folder.join("files.jsonl.done")).expect("list");
    let end_of_a = done.find('\n').expect("line") + 1;
    fs::write(folder.join("files.jsonl.unfinished"), &done[..end_of_a + 9]).expect("cut");
    fs::remove_file(folder.join("files.jsonl.done")).expect("remove");
    // And then `b` changed once more.
    server.put("b", "newest b");

    let (again, copied, _) = server.back_up();
    assert_eq!(again, name, "the same backup is finished");
    assert_eq!(copied.files, 4);
    assert_eq!(server.restore(&first), before);
    assert_eq!(server.restore(&again), contents(server.library.path()));
}

#[test]
fn old_backups_go_and_the_rest_still_come_back() {
    let mut server = Server::new();
    let mut names = Vec::new();
    for text in ["1", "2", "3"] {
        server.put("a", &format!("version {text}"));
        names.push(server.back_up().0);
    }
    let second = homecloud_backup::destination::time_of(&names[1]).expect("time");
    assert_eq!(server.to.prune(second).expect("prune"), 1);
    assert_eq!(server.restore(&names[1])["a"], "version 2");
    assert_eq!(server.restore(&names[2])["a"], "version 3");
    // However old it is, the newest stays.
    let later = second + time::Duration::days(1000);
    assert_eq!(server.to.prune(later).expect("prune"), 1);
    assert_eq!(server.restore(&names[2])["a"], "version 3");
}

#[test]
fn a_restore_never_writes_over_anything() {
    let mut server = Server::new();
    server.put("a", "one");
    server.put("b", "two");
    let (name, _, _) = server.back_up();

    let into = TempDir::new().expect("folder");
    put(into.path(), "mine.txt", "keep me");
    let refused = files::restore(&server.to, &name, into.path(), &Progress::default());
    assert!(refused
        .expect_err("refused")
        .to_string()
        .contains("mine.txt"));
    assert_eq!(contents(into.path()).len(), 1);

    // One that was interrupted goes on.
    let into = TempDir::new().expect("folder");
    put(into.path(), ".homecloud-restoring", &name);
    put(into.path(), "a", "on");
    let restored =
        files::restore(&server.to, &name, into.path(), &Progress::default()).expect("restore");
    assert_eq!(restored.files, 2);
    assert_eq!(fs::read_to_string(into.path().join("a")).expect("a"), "one");
}

#[test]
fn a_restore_says_which_files_are_damaged_and_brings_the_rest() {
    let mut server = Server::new();
    server.put("a", "one");
    server.put("b", "two");
    let (name, _, _) = server.back_up();
    put(server.disk.path(), "homecloud-backup/files/a", "eno");
    let into = TempDir::new().expect("folder");
    let restored =
        files::restore(&server.to, &name, into.path(), &Progress::default()).expect("restore");
    assert_eq!((restored.files, restored.problems.count), (1, 1));
    assert!(
        !into.path().join("a").exists(),
        "a damaged file is not passed off as good"
    );
}

#[test]
fn an_empty_mount_point_is_not_taken_for_the_backup_disk() {
    let server = Server::new();
    let unplugged = TempDir::new().expect("folder");
    assert!(matches!(
        Destination::look(unplugged.path()).expect("look"),
        Place::New
    ));
    let Place::Ready(found) = Destination::look(server.disk.path()).expect("look") else {
        panic!("the disk is there");
    };
    assert_eq!(found.id(), server.to.id());
    assert!(Destination::create(server.disk.path()).is_err());
}

#[test]
fn a_stopped_backup_is_not_a_backup() {
    let mut server = Server::new();
    server.put("a", "one");
    let name = server.begin();
    let progress = Progress::default();
    progress.stop();
    let stopped = Backup {
        library: server.library.path(),
        to: &server.to,
        name: &name,
        progress: &progress,
        accept_gone: false,
    }
    .copy();
    assert!(matches!(stopped, Err(BackupError::Stopped(_))));
    assert!(server.to.snapshots().expect("list").is_empty());
}
