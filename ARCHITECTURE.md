# Architecture

One Rust server, one Next.js web app, one PostgreSQL database, and a folder of
ordinary files.

```mermaid
flowchart LR
    B[Browser, phone, TV] --> API
    D[Finder, Explorer, homecloud-sync] -->|WebDAV| API
    API[homecloud-api] -->|pages| WEB[Next.js web app]
    API --> DB[(PostgreSQL)]
    API --> FS[Library folder]
    API -.->|child processes| T[FFmpeg, Tesseract]
    API -.->|loaded library| O[ONNX Runtime]
```

In the Docker package only the API is published. It answers for data and files and
fetches pages from the web app (ADR 0009). In development it is the other way
round: the Next.js server proxies `/api` to the API.

## Crates

| Crate | Responsibility | Depends on |
|---|---|---|
| `domain` | Identifiers and rules that hold everywhere. No I/O | nothing |
| `storage` | Reading and changing files, confined to one folder | nothing |
| `media` | EXIF, thumbnails, video posters | nothing |
| `ai` | OCR, object labels, reading a question. All optional | nothing |
| `auth` | Passwords, sessions, passkeys, recovery codes | `domain` |
| `catalog` | The database's picture of the files: scanning, moving, hashing, trips | `domain`, `storage` |
| `search` | Text extraction and the ranked query | `domain` |
| `backup` | Copying a server to another disk, checking the copy, restoring it | nothing |
| `api` | HTTP, WebDAV, sharing, the scan pipeline; joins the rest | all of the above |
| `sync` | `homecloud-sync`, a separate program for people's computers | none; it speaks WebDAV |

It is one process on purpose (ADR 0003). A new service needs a measured reason and
an ADR.

## A scan

A scan runs at startup, every `HOMECLOUD_SCAN_INTERVAL_HOURS`, and when asked for.
One runs per library at a time, in the background:

1. **Reconcile:** compare the folder with the database. New files can be browsed
   from here on.
2. **Describe:** dates, places and picture sizes from photos.
3. **Index:** text from documents.
4. **Hash:** BLAKE3, for finding duplicates.
5. **Recognise:** text in pictures, then things in photos, if the owner turned
   them on. Last, so it never holds up the rest.

Each step is limited per pass, and what is left waits for the next one. Nothing
about a scan is stored except its results. One interrupted by a restart
starts again and does no harm.

There is no job queue, and nothing watches the folder for changes. Both would help
a scan start sooner; neither may replace it, because watchers miss events and do
not work on network disks.

## Changing files

- Permission is checked first, then the path is resolved inside the library
  folder. Links are refused.
- New content is written to a temporary file in the library and then put in place
  in one step, so a half-written file never appears under its real name.
- A name that is taken is never overwritten.
- Deleting moves to the trash; replacing keeps a version.
- Where two disks meet, a move becomes a copy, and the original goes only once the
  copy is complete and written to disk. See `STORAGE_AND_SYNC.md`.

## Background and blocking work

Decoding, hashing, parsing and password hashing run on a blocking pool, never on
the threads that answer requests. FFmpeg and Tesseract run as child processes with
a time limit and an argument list, never through a shell.

## Logging

`tracing`, with a request id on every line that belongs to a request; error answers
carry the same id. Tokens, passwords, document text and questions are never logged,
and the request log records paths without their query, because links carry keys
there.

## A change is wrong if it

- goes around `storage` to reach library files;
- stores file contents in PostgreSQL;
- does heavy work on a request thread;
- needs AI for browsing, search by name, photos or sharing;
- makes something other than the folder the truth about what files exist;
- adds a service without a measured need;
- checks permission only in the browser.
