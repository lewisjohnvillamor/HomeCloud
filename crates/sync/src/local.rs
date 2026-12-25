//! This computer's side.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};

use crate::plan::Local;

/// Where the sync keeps its own things, inside the folder it syncs so
/// that moving a file there is a rename and not a copy.
pub const OWN: &str = ".homecloud-sync";

/// How long something set aside is kept.
const KEEP_SET_ASIDE: Duration = Duration::from_secs(30 * 24 * 60 * 60);

#[derive(Debug, Default)]
pub struct Tree {
    pub files: BTreeMap<String, Local>,
    pub folders: BTreeSet<String>,
    /// Things here that are left alone, and on the server too: not seeing
    /// a file is not the same as its having been deleted.
    pub held: BTreeMap<String, &'static str>,
}

/// Files systems leave in folders, which nobody means to keep.
fn is_litter(name: &str) -> bool {
    matches!(name, ".DS_Store" | "Thumbs.db" | "desktop.ini") || name.starts_with("._")
}

/// Whether a path is none of the sync's business, on either side.
pub fn is_ignored(path: &str) -> bool {
    path.split('/').any(|name| name == OWN || is_litter(name))
}

pub fn snapshot(metadata: &fs::Metadata) -> io::Result<Local> {
    let modified = metadata.modified()?;
    Ok(Local {
        size: metadata.len(),
        modified_ns: match modified.duration_since(UNIX_EPOCH) {
            Ok(after) => after.as_nanos() as i128,
            Err(before) => -(before.duration().as_nanos() as i128),
        },
    })
}

/// What is at a path now, or `None`.
pub fn look(path: &Path) -> io::Result<Option<Local>> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_file() => snapshot(&metadata).map(Some),
        Ok(_) => Err(io::Error::other("something else is there now")),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// The whole tree, or an error. Never part of it, for the same reason as
/// the server's: what is left out would look deleted.
pub fn tree(root: &Path) -> Result<Tree> {
    let mut tree = Tree::default();
    let mut waiting = vec![(root.to_path_buf(), String::new())];
    while let Some((folder, inside)) = waiting.pop() {
        let entries =
            fs::read_dir(&folder).with_context(|| format!("cannot read {}", folder.display()))?;
        for entry in entries {
            let entry = entry.with_context(|| format!("cannot read {}", folder.display()))?;
            let name = entry.file_name();
            let Some(name) = name.to_str() else {
                // Named so it can be found and renamed; what it is called
                // cannot be sent.
                tree.held.insert(
                    join(&inside, &name.to_string_lossy()),
                    "its name is not valid text",
                );
                continue;
            };
            let path = join(&inside, name);
            if is_ignored(&path) {
                continue;
            }
            let metadata = match fs::symlink_metadata(entry.path()) {
                Ok(metadata) => metadata,
                // Deleted since the folder was listed.
                Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                Err(error) => {
                    return Err(error)
                        .with_context(|| format!("cannot read {}", entry.path().display()))
                }
            };
            if metadata.is_dir() {
                waiting.push((entry.path(), path.clone()));
                tree.folders.insert(path);
            } else if metadata.is_file() {
                tree.files.insert(path, snapshot(&metadata)?);
            } else {
                tree.held.insert(path, "it is a link, not a file");
            }
        }
    }
    Ok(tree)
}

fn join(folder: &str, name: &str) -> String {
    if folder.is_empty() {
        name.to_owned()
    } else {
        format!("{folder}/{name}")
    }
}

/// Whether this disk treats `A` and `a` as one name, which decides
/// whether it can hold two files a server can.
pub fn ignores_case(own: &Path) -> io::Result<bool> {
    fs::create_dir_all(own)?;
    let probe = own.join("case-probe");
    fs::write(&probe, b"")?;
    let same = own.join("CASE-PROBE").exists();
    let _ = fs::remove_file(&probe);
    Ok(same)
}

/// Why this computer cannot have a file by this name.
pub fn cannot_hold(path: &str) -> Option<&'static str> {
    if cfg!(windows) && !windows_can_hold(path) {
        return Some("Windows does not allow its name");
    }
    None
}

fn windows_can_hold(path: &str) -> bool {
    path.split('/').all(|name| {
        let stem = name
            .split('.')
            .next()
            .unwrap_or_default()
            .to_ascii_uppercase();
        let numbered = |prefix: &str| {
            stem.strip_prefix(prefix)
                .is_some_and(|rest| rest.len() == 1 && rest.bytes().all(|b| b.is_ascii_digit()))
        };
        !name.contains(['<', '>', ':', '"', '|', '?', '*', '\\'])
            && !name.chars().any(char::is_control)
            && !name.ends_with(['.', ' '])
            && !matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
            && !numbered("COM")
            && !numbered("LPT")
    })
}

/// Moves a file out of the way, to where it can be found for a month.
pub fn set_aside(root: &Path, path: &str) -> io::Result<PathBuf> {
    let to = root
        .join(OWN)
        .join("set-aside")
        .join(uuid::Uuid::new_v4().simple().to_string())
        .join(path);
    fs::create_dir_all(to.parent().expect("it has a parent"))?;
    fs::rename(root.join(path), &to)?;
    Ok(to)
}

/// Puts a finished file in place, and never over one that is there.
pub fn put(from: &Path, to: &Path) -> io::Result<()> {
    if let Some(parent) = to.parent() {
        fs::create_dir_all(parent)?;
    }
    match fs::hard_link(from, to) {
        Ok(()) => fs::remove_file(from),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Err(error),
        // A disk without links (exFAT). The check is not atomic here.
        Err(_) if to.symlink_metadata().is_ok() => Err(io::ErrorKind::AlreadyExists.into()),
        Err(_) => fs::rename(from, to),
    }
}

/// Removes a folder that has nothing in it but litter.
pub fn remove_if_empty(folder: &Path) -> io::Result<bool> {
    let mut litter = Vec::new();
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        if !entry.file_name().to_str().is_some_and(is_litter) || !entry.file_type()?.is_file() {
            return Ok(false);
        }
        litter.push(entry.path());
    }
    for file in litter {
        fs::remove_file(file)?;
    }
    fs::remove_dir(folder)?;
    Ok(true)
}

/// Clears out what was set aside more than a month ago.
pub fn forget_old(root: &Path) -> io::Result<()> {
    let folder = root.join(OWN).join("set-aside");
    let entries = match fs::read_dir(&folder) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    for entry in entries {
        let entry = entry?;
        // The folder is made as something is put in it, so its time is
        // when that happened. The file keeps its own.
        let since = entry.metadata()?.modified()?;
        if SystemTime::now()
            .duration_since(since)
            .is_ok_and(|age| age > KEEP_SET_ASIDE)
        {
            // Finder leaves a file of its own in any folder it opens. One
            // that will not go is no reason not to sync.
            let _ = if entry.file_type()?.is_dir() {
                fs::remove_dir_all(entry.path())
            } else {
                fs::remove_file(entry.path())
            };
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_never_put_over_another() {
        let folder = tempfile::tempdir().expect("folder");
        let (new, old) = (folder.path().join("new"), folder.path().join("a/old"));
        fs::write(&new, b"new").expect("write");
        fs::create_dir(folder.path().join("a")).expect("mkdir");
        fs::write(&old, b"old").expect("write");
        assert_eq!(
            put(&new, &old).expect_err("taken").kind(),
            io::ErrorKind::AlreadyExists
        );
        assert_eq!(fs::read(&old).expect("old"), b"old");
        assert_eq!(fs::read(&new).expect("new"), b"new");

        put(&new, &folder.path().join("b/c")).expect("free");
        assert_eq!(fs::read(folder.path().join("b/c")).expect("c"), b"new");
    }

    #[test]
    fn names_windows_refuses_are_known() {
        for good in [
            "a.txt",
            "a/b c/ü.txt",
            "console.txt",
            "com.txt",
            "COM10",
            ".hidden",
        ] {
            assert!(windows_can_hold(good), "{good}");
        }
        for bad in [
            "a:b",
            "a\\b",
            "what?.txt",
            "a./b",
            "end ",
            "x/NUL",
            "con.txt",
            "LPT1.log",
        ] {
            assert!(!windows_can_hold(bad), "{bad}");
        }
    }

    #[test]
    fn only_a_folder_of_litter_is_empty() {
        let folder = tempfile::tempdir().expect("folder");
        let sub = folder.path().join("sub");
        fs::create_dir(&sub).expect("mkdir");
        fs::write(sub.join(".DS_Store"), b"x").expect("write");
        fs::write(sub.join("real.txt"), b"x").expect("write");
        assert!(!remove_if_empty(&sub).expect("look"));
        assert!(sub.join(".DS_Store").exists());
        fs::remove_file(sub.join("real.txt")).expect("remove");
        assert!(remove_if_empty(&sub).expect("look"));
        assert!(!sub.exists());
    }
}
