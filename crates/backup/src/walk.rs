//! Everything in the library, in the order the list of files is kept in,
//! one folder in memory at a time.

use std::cell::Cell;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::UNIX_EPOCH;

/// Rebuilt or thrown away by the server itself: thumbnails, and uploads
/// still arriving. Only at the top; a person may call a folder anything.
const LEFT_OUT: [&str; 2] = [".homecloud-derivatives", ".homecloud-incoming"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Kind {
    Folder,
    File {
        size: u64,
        modified: i64,
    },
    /// Could not be looked at. Whatever was backed up from here before is
    /// kept, because nobody knows that it is gone.
    Unreadable(String),
}

#[derive(Debug, Clone)]
pub(crate) struct Found {
    pub path: String,
    pub kind: Kind,
}

pub(crate) struct Walk {
    root: PathBuf,
    /// What is left of each open folder, last name first.
    open: Vec<Vec<Found>>,
    /// The backup disk cannot tell `A` from `a`.
    fold_case: bool,
    /// Links, sockets and the like, which are not backed up.
    pub left_out: Rc<Cell<u64>>,
}

pub(crate) fn nanoseconds(meta: &fs::Metadata) -> i64 {
    let Ok(modified) = meta.modified() else {
        return 0;
    };
    match modified.duration_since(UNIX_EPOCH) {
        Ok(after) => i64::try_from(after.as_nanos()).unwrap_or(i64::MAX),
        Err(before) => i64::try_from(before.duration().as_nanos()).map_or(i64::MIN, |n| -n),
    }
}

impl Walk {
    pub fn new(root: &Path, fold_case: bool) -> std::io::Result<Self> {
        let mut walk = Self {
            root: root.to_path_buf(),
            open: Vec::new(),
            fold_case,
            left_out: Rc::default(),
        };
        let top = walk.list("")?;
        walk.open.push(top);
        Ok(walk)
    }

    fn list(&mut self, folder: &str) -> std::io::Result<Vec<Found>> {
        let mut found = Vec::new();
        for entry in fs::read_dir(self.root.join(folder))? {
            let entry = entry?;
            let name = entry.file_name();
            let shown = name.to_string_lossy();
            if folder.is_empty() && LEFT_OUT.iter().any(|one| shown.eq_ignore_ascii_case(one)) {
                continue;
            }
            let path = if folder.is_empty() {
                shown.to_string()
            } else {
                format!("{folder}/{shown}")
            };
            if name.to_str().is_none() {
                found.push(Found {
                    path,
                    kind: Kind::Unreadable("its name is not valid text".into()),
                });
                continue;
            }
            // Of the entry itself: links are never followed.
            let kind = match entry.metadata() {
                Ok(meta) if meta.is_dir() => Kind::Folder,
                Ok(meta) if meta.is_file() => Kind::File {
                    size: meta.len(),
                    modified: nanoseconds(&meta),
                },
                Ok(_) => {
                    self.left_out.set(self.left_out.get() + 1);
                    continue;
                }
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                Err(error) => Kind::Unreadable(error.to_string()),
            };
            found.push(Found { path, kind });
        }
        // Siblings share all but the last name, so this is by name.
        found.sort_by(|a, b| a.path.cmp(&b.path));
        if self.fold_case {
            let mut seen = HashSet::new();
            for one in &mut found {
                if !seen.insert(one.path.to_lowercase()) {
                    one.kind = Kind::Unreadable(
                        "another name here differs only in capitals, which the backup disk \
                         cannot keep apart"
                            .into(),
                    );
                }
            }
        }
        found.reverse();
        Ok(found)
    }
}

impl Iterator for Walk {
    type Item = Found;

    fn next(&mut self) -> Option<Found> {
        loop {
            let Some(next) = self.open.last_mut()?.pop() else {
                self.open.pop();
                continue;
            };
            if next.kind != Kind::Folder {
                return Some(next);
            }
            return Some(match self.list(&next.path) {
                Ok(inside) => {
                    self.open.push(inside);
                    next
                }
                Err(error) => Found {
                    path: next.path,
                    kind: Kind::Unreadable(error.to_string()),
                },
            });
        }
    }
}
