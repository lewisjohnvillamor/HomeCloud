//! The list of every file in a backup.
//!
//! One line each, in the order a walk meets them, so two lists are
//! compared side by side without holding either in memory: a library can
//! have millions of files.

use std::cmp::Ordering;
use std::fs::File;
use std::io::{BufRead, BufReader, BufWriter, Write};
use std::path::Path;

use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use flate2::Compression;
use serde::{Deserialize, Serialize};

use crate::BackupError;

fn no(value: &bool) -> bool {
    !value
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub path: String,
    #[serde(default, skip_serializing_if = "no")]
    pub folder: bool,
    #[serde(default)]
    pub size: u64,
    /// Nanoseconds since 1970.
    #[serde(default)]
    pub modified: i64,
    /// BLAKE3, in hex.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub hash: String,
    /// When it was last read back from the backup disk and matched, in
    /// seconds since 1970. Zero is never.
    #[serde(default)]
    pub checked: i64,
    /// What is on the backup disk did not match, so copy it again.
    #[serde(default, skip_serializing_if = "no")]
    pub damaged: bool,
}

/// Folder by folder: everything in `a` comes before `a.txt`.
pub fn order(a: &str, b: &str) -> Ordering {
    a.split('/').cmp(b.split('/'))
}

pub fn is_inside(path: &str, folder: &str) -> bool {
    path.strip_prefix(folder)
        .is_some_and(|rest| rest.starts_with('/'))
}

/// Whether a path from a list may be joined to a folder. The disk may
/// have been anywhere since the list was written.
pub fn is_safe(path: &str) -> bool {
    // On Windows these would mean another folder or another disk.
    let special = if cfg!(windows) {
        path.contains(['\0', '\\', ':'])
    } else {
        path.contains('\0')
    };
    !special
        && path
            .split('/')
            .all(|part| !part.is_empty() && part != "." && part != "..")
}

pub struct Reader {
    lines: Box<dyn BufRead + Send>,
    /// Ends at the first line that is not whole, as a list still being
    /// written when the power went does.
    unfinished: bool,
}

impl Reader {
    pub fn finished(path: &Path) -> std::io::Result<Self> {
        Ok(Self {
            lines: Box::new(BufReader::new(GzDecoder::new(BufReader::new(File::open(
                path,
            )?)))),
            unfinished: false,
        })
    }

    pub fn unfinished(path: &Path) -> std::io::Result<Self> {
        Ok(Self {
            lines: Box::new(BufReader::new(File::open(path)?)),
            unfinished: true,
        })
    }
}

impl Iterator for Reader {
    type Item = Result<Entry, BackupError>;

    fn next(&mut self) -> Option<Self::Item> {
        let mut line = String::new();
        let read = self.lines.read_line(&mut line);
        if matches!(read, Ok(0)) {
            return None;
        }
        let entry = read
            .ok()
            .filter(|_| line.ends_with('\n'))
            .and_then(|_| serde_json::from_str::<Entry>(&line).ok())
            .filter(|entry| is_safe(&entry.path));
        match entry {
            Some(entry) => Some(Ok(entry)),
            None if self.unfinished => None,
            None => Some(Err(BackupError::Unusable(
                "The list of files in this backup is damaged.".into(),
            ))),
        }
    }
}

pub struct Writer<W: Write>(W);

impl Writer<BufWriter<File>> {
    pub fn plain(file: File) -> Self {
        Self(BufWriter::new(file))
    }

    pub fn sync(&mut self) -> std::io::Result<()> {
        self.0.flush()?;
        self.0.get_ref().sync_data()
    }
}

impl Writer<GzEncoder<BufWriter<File>>> {
    pub fn compressed(file: File) -> Self {
        Self(GzEncoder::new(BufWriter::new(file), Compression::fast()))
    }

    pub fn finish(self) -> std::io::Result<()> {
        let file = self.0.finish()?.into_inner().map_err(|e| e.into_error())?;
        file.sync_all()
    }
}

impl<W: Write> Writer<W> {
    pub fn write(&mut self, entry: &Entry) -> std::io::Result<()> {
        serde_json::to_writer(&mut self.0, entry)?;
        self.0.write_all(b"\n")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_comes_right_before_what_is_in_it() {
        let mut paths = ["a.txt", "a/b", "a", "a-b", "a/b/c", "a/b.txt"];
        paths.sort_by(|a, b| order(a, b));
        assert_eq!(paths, ["a", "a/b", "a/b/c", "a/b.txt", "a-b", "a.txt"]);
    }

    #[test]
    fn a_list_cannot_name_a_file_outside_the_folder() {
        for bad in ["", "/etc/passwd", "../x", "a/../../x", "a//b", "./a"] {
            assert!(!is_safe(bad), "{bad}");
        }
        assert!(is_safe("a/..b/c"));
    }
}
