//! Reading PDFs in a process of their own.
//!
//! The PDF library follows references wherever a file points them. One
//! small file whose picture refers to itself runs the stack out, and Rust
//! ends the whole process for that: it is not a panic that can be caught.
//! Anyone holding an upload link could stop the server with one, and the
//! scan at the next start would stop it again. Another shape never ends.
//!
//! So the server runs itself again, just to read one PDF, with a limit on
//! time and memory. If that process dies, the file is unreadable and
//! nothing else happened.

use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::OnceLock;
use std::time::Duration;

use homecloud_search::extract::{self, Extraction, Status};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::Command;

/// The argument that makes the server read a PDF instead of serving.
pub const ARGUMENT: &str = "read-pdf";

/// A real document takes well under a second for each few pages.
const TIME_LIMIT: Duration = Duration::from_secs(30);

/// Compressed streams can unpack to far more than the file.
#[cfg(target_os = "linux")]
const MEMORY_LIMIT: u64 = 1024 * 1024 * 1024;

/// More than the longest text kept, in UTF-8.
const MAX_OUTPUT: u64 = extract::MAX_TEXT_CHARS as u64 * 4 + 1;

static READER: OnceLock<PathBuf> = OnceLock::new();

/// Says which program reads PDFs, when it is not this one. Tests run as
/// another program, so they name the server.
pub fn use_reader(program: PathBuf) {
    let _ = READER.set(program);
}

pub fn is_pdf(source: &[u8]) -> bool {
    source.starts_with(b"%PDF-")
}

/// Reads the text of a PDF.
pub async fn read(source: Vec<u8>) -> Extraction {
    read_within(source, TIME_LIMIT).await
}

/// The same, giving up after `limit`.
pub async fn read_within(source: Vec<u8>, limit: Duration) -> Extraction {
    match tokio::time::timeout(limit, ask(source)).await {
        Ok(Ok(Some(extraction))) => extraction,
        Ok(Ok(None)) => Extraction::unreadable(Status::Failed),
        Ok(Err(error)) => {
            tracing::warn!(error = %error, "could not start reading a pdf");
            Extraction::unreadable(Status::Failed)
        }
        Err(_) => {
            tracing::warn!("a pdf took too long to read; recorded as unreadable");
            Extraction::unreadable(Status::Failed)
        }
    }
}

async fn ask(source: Vec<u8>) -> std::io::Result<Option<Extraction>> {
    let program = match READER.get() {
        Some(program) => program.clone(),
        None => std::env::current_exe()?,
    };
    let mut child = Command::new(program)
        .arg(ARGUMENT)
        // It handles a stranger's file and needs none of the secrets the
        // server was started with.
        .env_clear()
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()?;

    let mut stdin = child.stdin.take().ok_or(std::io::ErrorKind::BrokenPipe)?;
    let stdout = child.stdout.take().ok_or(std::io::ErrorKind::BrokenPipe)?;
    let mut answer = Vec::new();
    let mut limited = stdout.take(MAX_OUTPUT);
    let (_, read) = tokio::join!(
        async {
            // It may stop listening early; its answer says how it went.
            let _ = stdin.write_all(&source).await;
            drop(stdin);
        },
        limited.read_to_end(&mut answer),
    );
    read?;
    drop(limited);

    if !child.wait().await?.success() {
        return Ok(None);
    }
    // The first byte says whether the text was cut short.
    let Some((&truncated, text)) = answer.split_first() else {
        return Ok(None);
    };
    Ok(String::from_utf8(text.to_vec())
        .ok()
        .map(|text| Extraction {
            text,
            status: Status::Indexed,
            truncated: truncated == b'1',
        }))
}

/// What the other process does: a PDF comes in, its text goes out.
/// Returns whether it could be read.
pub fn answer() -> bool {
    limit_memory();

    let mut source = Vec::new();
    if std::io::stdin()
        .take(extract::MAX_SOURCE_BYTES + 1)
        .read_to_end(&mut source)
        .is_err()
    {
        return false;
    }

    let extraction = extract::extract(&source, Some("application/pdf"), "document.pdf");
    if extraction.status != Status::Indexed {
        return false;
    }
    let mut out = std::io::stdout();
    out.write_all(if extraction.truncated { b"1" } else { b"0" })
        .and_then(|()| out.write_all(extraction.text.as_bytes()))
        .and_then(|()| out.flush())
        .is_ok()
}

#[cfg(target_os = "linux")]
fn limit_memory() {
    use rustix::process::{setrlimit, Resource, Rlimit};

    let limit = Rlimit {
        current: Some(MEMORY_LIMIT),
        maximum: Some(MEMORY_LIMIT),
    };
    let _ = setrlimit(Resource::As, limit);
    // Dying is an expected answer here, not something to keep a dump of.
    let none = Rlimit {
        current: Some(0),
        maximum: Some(0),
    };
    let _ = setrlimit(Resource::Core, none);
}

#[cfg(not(target_os = "linux"))]
fn limit_memory() {}
