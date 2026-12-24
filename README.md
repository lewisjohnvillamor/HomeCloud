# Project HomeCloud

> **Working title.** An open-source personal cloud built around one principle:
> **your files remain yours, on storage you control**.

HomeCloud brings together the good parts of Google Drive, Google Photos and a
media library in one self-hosted app for a home PC, mini-PC, NAS or server. It
works from phones, tablets, laptops and TVs. Your photos and documents stay
ordinary files in ordinary folders: delete HomeCloud tomorrow and nothing is
lost or locked in a format only it can read.

**Status:** usable end to end for a household. Pre-1.0: expect breaking changes
between releases, and keep your own backup of the library folder.

![The photo timeline: photographs grouped by when they were taken, with favourites ringed in red pencil](docs/screenshots/photos.jpg)

**Search your photos for what is in them** — with private AI switched on, a
search for "puppy", "bicycle" or "airplane" finds photos nobody named, on
your own server:

![Searching for puppy, bicycle and airplane, each finding photos by what a local model recognised in them](docs/screenshots/search-demo.gif)

## Install

On a Linux home server with Docker:

```bash
mkdir -p ~/homecloud && cd ~/homecloud
curl -LO https://raw.githubusercontent.com/lewisjohnvillamor/HomeCloud/main/deploy/compose.yml
curl -L -o .env https://raw.githubusercontent.com/lewisjohnvillamor/HomeCloud/main/deploy/.env.example
# edit .env: your library folder, the address you'll use, a database password
docker compose up -d
```

That runs the web app, the API and PostgreSQL, with FFmpeg, Tesseract, ONNX
Runtime and the YOLOX-s model included (and off until you turn them on).
[`deploy/README.md`](deploy/README.md) covers updates, backups, HTTPS and
choosing a different object model.

## What works today

**Files**
- Browse, upload, download (with byte ranges, so videos seek), new folder,
  rename, move, copy, and delete to a trash folder that keeps files on disk.
- Open a photo, video, song or text file without downloading it, and step to
  the next with the arrow keys or a swipe. Sort by any column, show files as a
  list or a grid, tick several to move or delete together, and undo a delete
  from the message that reports it.
- Drop files anywhere on the page to upload them into the folder you are in.
- Uploads never overwrite. A name that is taken is saved beside the original,
  and the transfer tray says which name it landed under. Large files go in
  chunks and pick up where they stopped after a dropped connection.
- **History:** replacing a file through HomeCloud keeps what it was, so you can
  read it back or restore it. A file changed by another program is not kept,
  because it changed before any scan saw it.
- **Duplicates:** files that are byte-for-byte identical, found by hashing in
  the background. Exact matches only, and nothing is deleted for you.
- A library can span more than one disk, for example an external drive mounted
  inside it. Moves, trash and versions still work across the boundary.

**Photos**
- A timeline grouped by when each picture was *taken* (from the camera's own
  metadata, since copying files rewrites their dates). Thumbnails follow the way
  the camera was held, and videos get a poster frame when FFmpeg is installed.
- **Albums**, shared by the whole library, arranged in your order, and owning
  no bytes. **Favourites**, personal to each person.
- **Places:** photos plotted by where they were taken. It's a coordinate plot,
  not a street map, because asking a tile service for map squares tells that
  service where your photos are.
- **Memories:** on this day, trips worked out from dates and coordinates, and
  recently added. These are plain arithmetic, so they work with AI switched off.
  Dismissing a memory hides the memory, never the photos.
- **Phone backup:** open `/backup` on a phone and choose photos, and only the
  ones the library doesn't already hold are sent. It's a page you open, not a
  background service, because a web page can't read a camera roll while it's
  closed. For automatic backup, point a WebDAV photo app at the
  [network drive](deploy/README.md#backing-up-a-phones-photos-automatically).

**On your computers**
- **Network drive:** open the library in Finder, Windows Explorer or any WebDAV
  app, with a separate password for each device.
- **Folder sync:** `homecloud-sync` keeps a folder on your computer the same as
  one in HomeCloud, offline included. A file changed in both places is kept
  twice. See [how to set it up](deploy/README.md#keeping-a-folder-in-sync).

**Search**
- Finds files by name, by the text inside documents (plain text and PDF), and
  with private AI turned on, by the words in a picture and the things in a
  photo. Photo results show a thumbnail. A match the model made is labelled
  "Recognised in the photo", because it's an inference, not a fact.

**Sharing and people**
- **Share links** to a file, folder or album. They're read-only, optionally
  expire and optionally need a password, and can be revoked at any time. A
  protected link reveals nothing, not even the name, until the password is
  given. A shared album opens as a photo grid in its arranged order and shows
  nothing else in the library.
- **Asking for files:** a link that lets someone send files *into* one folder
  without an account, without seeing what's already there, and up to a limit
  you set.
- **People:** invite with a one-time link. Let each person change files or
  only look, and set how much they may store. Only the owner manages
  membership. Removing someone ends their sessions
  immediately.

**Living room**
- `/tv` is a remote-first photo wall and slideshow: arrow keys move, Enter plays
  or pauses, Escape goes back. When left alone it becomes a photo frame with a
  drifting clock (so nothing burns into an OLED panel).
- A TV pairs with a short code or QR square instead of a password form. It
  gets a credential that shows one library's photos and nothing else.

**Private AI (off by default)**
- An owner-only switch in **Settings, Private AI**, with three levels:
  - **Off:** nothing runs.
  - **Read text in pictures:** OCR with Tesseract.
  - **Also recognise what is in photos:** object labels from a local model.
- Everything runs on the server's processor and nothing leaves the machine.
- Turning a level off deletes what it wrote. Your files are never touched.
- A server without the tools installed says so, instead of offering a switch
  that does nothing.

**Ask in plain language, with your own key (optional)**
- Bring an Anthropic or OpenAI-compatible key (OpenAI, OpenRouter, Groq, or a
  local Ollama or LM Studio), and Search gains an **Ask** mode: "photos of the
  dog last summer", "videos from Christmas".
- Only the question and today's date are sent. Files, names, folders and photos
  are never sent. The model turns the question into a search that runs on your
  server, and the page shows what it understood.
- Off until the operator adds a key *and* the library owner turns it on. The
  key lives in the server's environment, never in the database or a backup. See
  [the install guide](deploy/README.md#asking-in-plain-language-with-your-own-key)
  and ADR 0008.

**Accounts and security**
- Argon2id passwords, passkeys (when `HOMECLOUD_PUBLIC_ORIGIN` is set), and a
  recovery code shown once at setup, because there is no email reset on a
  server in someone's house.
- `HttpOnly` session cookies and throttled sign-in.
- Library membership is checked by the server on every route, every path is
  kept inside the library folder, and symlinks are never followed.

## Screenshots

| | |
|---|---|
| ![Home: recently added photos on a strip of film, then the library's folders and what is shared now](docs/screenshots/home.jpg) | ![Search for "airplane": each result shows a thumbnail and "Recognised in the photo: airplane"](docs/screenshots/search.png) |
| **Home** — memories and recently added | **Search** — by name, document text, or what is in a photo |
| ![Files: one line per file with a tick box, Download, Share and an open menu showing Rename, Move, Copy, History and Delete](docs/screenshots/files.png) | ![A shared album as a visitor sees it: the photos in order, each with Download](docs/screenshots/shared-album.jpg) |
| **Files** — everything a file can do, on its row | **A shared album** — what someone with the link sees |
| ![The TV photo wall: large tiles on a dark background, navigated with a remote](docs/screenshots/living-room.jpg) | ![The Private AI settings: off, read text in pictures, and recognise what is in photos, with the model in use named](docs/screenshots/private-ai.png) |
| **Living room** — `/tv`, made for a remote | **Private AI** — off until the owner chooses a level |

On a phone:

![Photos, search and files on a phone, with the bottom navigation bar](docs/screenshots/phone.jpg)

The photographs in these screenshots are from the
[NASA Image and Video Library](https://images.nasa.gov) and are in the public
domain; `scripts/fetch-demo-library.sh` downloads the same set (see
[Try it with demo photos](#try-it-with-demo-photos)).

**Not built yet:** open-ended semantic search ("sunset by the lake"), faces and
people, answers written by a model (Ask turns a question into a search; it does
not read your files), video transcoding for playback, a phone app,
OIDC sign-in, ARM (Raspberry Pi) images, and native packages without Docker.
See `ROADMAP.md`.

## Try it with demo photos

To see HomeCloud with something in it before pointing it at your own files:

```bash
scripts/fetch-demo-library.sh ~/homecloud-demo   # 19 NASA photos, 3 documents, a short video
```

Then point HomeCloud at it — `HOMECLOUD_LIBRARY=/home/you/homecloud-demo` in
the Docker `.env`, or `HOMECLOUD_STORAGE_ROOT` for a development checkout — and
start it. Turn on **Also recognise what is in photos** in Settings, Private AI, run a
scan from Settings, Library, and search for "dog", "boat" or "airplane".

## Development

You need Rust (the version is pinned by `rust-toolchain.toml`), Node.js 22+,
pnpm 10+, and Docker (only for PostgreSQL; the API and web app run natively).
FFmpeg and Tesseract are optional, for video posters and reading text in
pictures.

```bash
make setup     # install web dependencies, create .env from .env.example
make db-up     # start PostgreSQL and wait for it to accept connections
make dev       # run the API and the web app together
```

Open <http://127.0.0.1:3000> and create the owner account. The server indexes
the folder `HOMECLOUD_STORAGE_ROOT` points at (default `./data/library`).

The web app runs on port 3000, the API on 8080, and PostgreSQL on 5432 (all
loopback only). The web dev server proxies `/api` and `/health` to the API, so
the browser talks to one origin. To use an existing PostgreSQL server, point
`HOMECLOUD_DATABASE_URL` at it and skip `make db-up`.

```bash
curl http://127.0.0.1:8080/health/ready     # {"status":"ready"} once the DB is up
curl http://127.0.0.1:3000/api/v1/bootstrap # {"needs_owner":true} on a fresh install
```

The API applies pending migrations at startup and skips ones already applied,
so restarting never reinitialises data. `make db-reset` deletes the development
database. Nothing else does.

## Configuration

All settings are environment variables, documented in `.env.example`:

| Variable | Default | What it does |
|---|---|---|
| `HOMECLOUD_DATABASE_URL` | required | PostgreSQL connection string |
| `HOMECLOUD_STORAGE_ROOT` | `./data/library` | The library folder |
| `HOMECLOUD_LISTEN_ADDR` | `127.0.0.1:8080` | Where the API listens; exposing it is your decision |
| `HOMECLOUD_ENV` | `development` | `production` tightens cookies and origin checks |
| `HOMECLOUD_PUBLIC_ORIGIN` | — | The address people use; needed for passkeys |
| `HOMECLOUD_TRUSTED_ORIGINS` | — | Extra origins, for a proxy that rewrites `Host` |
| `HOMECLOUD_DATABASE_MAX_CONNECTIONS` | `8` | Pool size, 1–128 |
| `HOMECLOUD_SCAN_INTERVAL_HOURS` | `24` | How often to look for files that arrived without HomeCloud, and once at startup. `0` turns it off |
| `HOMECLOUD_WEB_ORIGIN` | — | The web server to fetch pages from, when the API is the address people use. Needed for files over 10 MB by drive or upload link (ADR 0009) |
| `HOMECLOUD_OBJECT_MODEL` | — | Object model file, for photo understanding |
| `HOMECLOUD_ONNXRUNTIME` | system loader | ONNX Runtime library, if not installed system-wide |
| `HOMECLOUD_REMOTE_AI_PROVIDER` | — | `anthropic` or `openai`, to let owners turn on Ask (ADR 0008) |
| `HOMECLOUD_REMOTE_AI_KEY` / `_KEY_FILE` | — | The provider key, or a file holding it |
| `HOMECLOUD_REMOTE_AI_MODEL` | `claude-opus-5-5` for Anthropic | Required for `openai` |
| `HOMECLOUD_REMOTE_AI_URL` | the provider's API | For OpenRouter, Groq, or a local server |

`HOMECLOUD_API_ORIGIN` is read when the web app is *built*: `next build` bakes
the proxy rules in. Behind a real reverse proxy that serves both apps from one
origin you don't need it.

## Photo understanding (optional)

Recognising what is in photos needs two things the operator installs: an
object model file and ONNX Runtime. Neither is needed to build or run
HomeCloud.

### Choose a model

Measured on 300 COCO photos through HomeCloud's own pipeline, on 2 threads of a
4-core machine (ADR 0006 has the method):

| Model | Time per photo | Download | Labels right | Visible things found | Pick it when |
|---|---|---|---|---|---|
| **YOLOX-s** | 114 ms | 35 MB | 92.2% | 79.2% | You want the default |
| **D-FINE-N** | 89 ms | 15 MB | 93.1% | 76.0% | The server is a NAS or small board |
| **D-FINE-S** | 185 ms | 42 MB | 93.7% | 80.4% | You have a desktop CPU and want the best labels |

All three are Apache-2.0, run on the processor only, recognise the same 80
everyday things (people, pets, vehicles, food, furniture, and so on) and are
picked up automatically: HomeCloud reads which kind of model a file is.
Switching models relabels the library on the next scans.

**YOLOX-s** is published as ONNX by its authors:

```bash
mkdir -p ~/homecloud-models && cd ~/homecloud-models
curl -LO https://github.com/Megvii-BaseDetection/YOLOX/releases/download/0.1.1rc0/yolox_s.onnx
sha256sum yolox_s.onnx
# c5c2d13e59ae883e6af3b45daea64af4833a4951c92d116ec270d9ddbe998063
```

**D-FINE** is exported once from the official weights, on any machine with
Python. It's reproducible, so your file's checksum will match:

```bash
python3 -m venv .venv && . .venv/bin/activate
pip install --index-url https://download.pytorch.org/whl/cpu torch==2.15.0
pip install transformers==5.25.0 onnx onnxscript
python3 scripts/export-object-model.py n   # dfine_n_coco.onnx  eba1cdfa…46434f
python3 scripts/export-object-model.py s   # dfine_s_coco.onnx  a0ce6d87…feca5ab
```

Don't use the onnx-community conversion of D-FINE-N found online. It predates
a fix to the upstream weights and finds almost nothing.

### Install ONNX Runtime

Any release from 1.20 on works. Either take the release archive from
<https://github.com/microsoft/onnxruntime/releases> (`onnxruntime-linux-x64-<version>.tgz`,
library in `lib/`), or use the copy inside the Python package:

```bash
pip download onnxruntime --no-deps -d /tmp/ort && cd /tmp/ort && unzip -o onnxruntime-*.whl
ls onnxruntime/capi/libonnxruntime.so.*
```

To use an older NVIDIA card later, pin a release built against CUDA 12 (1.26 or
earlier). This release is processor-only.

### Turn it on

In `.env`, with absolute paths (`~` and `$HOME` are not expanded there):

```bash
HOMECLOUD_OBJECT_MODEL=/home/you/homecloud-models/dfine_n_coco.onnx
HOMECLOUD_ONNXRUNTIME=/home/you/homecloud-models/libonnxruntime.so.1.26.0
```

Restart the API. It logs `photo understanding enabled` with the model's name
and kind, or says why not. As owner, choose **Also recognise what is in
photos** in Settings, Private AI. That page shows which model is in use. Each scan
then labels photos newest first, for up to ten minutes, using half the
processor so uploads and previews stay quick.

To compare models on your own hardware, run:

```bash
cargo run --release -p homecloud-ai --example object_benchmark -- <model.onnx> <manifest.tsv> <images/> [libonnxruntime.so]
```

## Developer commands

```bash
make check       # everything CI runs except the browser tests
make check-rust  # cargo fmt --check, clippy -D warnings, cargo test
make check-web   # eslint, tsc --noEmit, vitest
make e2e         # Playwright UI checks, desktop and mobile viewports
make e2e-full    # full-stack journeys: real API, real PostgreSQL, built web app
```

`cargo test --workspace` runs the database tests when `DATABASE_URL` points at a
PostgreSQL server it may create and drop databases on. Without it they skip and
say so. The real-model tests run when `HOMECLOUD_OBJECT_MODEL` is set.
`scripts/smoke-test-package.sh` starts the Docker package from locally built
images and checks setup, scanning, search and AI availability; CI runs it on
every pull request. `make e2e-full` recreates the `homecloud_e2e` database first, because the
journeys start at first-run setup. CI (`.github/workflows/ci.yml`) runs exactly
these commands.

## Repository layout

```text
apps/web/            Next.js app: the product UI, public share pages, and /tv
crates/
  api/               Axum HTTP API, scan pipeline, settings, sharing, uploads
  auth/              passwords, sessions, passkeys
  catalog/           files and folders in PostgreSQL, scanning, hashing
  storage/           filesystem access, confined to the library root
  media/             EXIF, thumbnails, video posters
  search/            text extraction and the ranked search query
  ai/                optional local AI: OCR, object labels
  domain/            shared identifiers and invariants
migrations/          PostgreSQL schema, applied at startup
deploy/              Docker Compose install: compose.yml, .env.example, README
docker/              Dockerfiles for the API and web images
docs/screenshots/    the images in this README
scripts/             developer and operator scripts, the package smoke test
docs/adr/            architecture decisions
docs/superpowers/plans/  implementation plans
```

## Stack

| Layer | Today |
|---|---|
| API | Rust, Axum, Tokio, SQLx |
| Metadata | PostgreSQL (originals are never stored in it) |
| Files | Native filesystem, confined to one library root |
| Hashing | BLAKE3 |
| Web | Next.js, React, TypeScript, CSS Modules with design tokens |
| Media | `image` crate for thumbnails, FFmpeg for video posters |
| Search | PostgreSQL full-text search |
| Local AI | Tesseract for OCR; ONNX Runtime for object labels |
| Auth | Argon2id passwords, WebAuthn passkeys, session cookies |
| Packaging | Docker Compose: API and web images on GitHub's container registry, published on each `v*` tag (ADR 0007) |

Planned, not built: an S3-compatible backend, OIDC, vector search for semantic
queries, ARM images, and native packages.

## Principles

1. **No lock-in.** Metadata enriches files and is never needed to recover them.
2. **Local-first.** The internet helps with sharing and remote access, and
   nothing core depends on it.
3. **AI is optional.** Every core feature works with AI off. AI output is
   derived, labelled as inferred, and deleted when switched off.
4. **Security is a feature.** Least privilege, revocable links, and safe
   defaults.
5. **Accessible from day one.** Keyboard, screen reader, focus, touch targets,
   reduced motion and TV remotes are acceptance criteria.
6. **A modular monolith.** One server process until measurement proves a split
   is needed.

## Documentation

- `PRODUCT_SPEC.md`: scope, personas, requirements.
- `EXPERIENCE_SPEC.md`: interaction design across devices.
- `ARCHITECTURE.md`: components and boundaries.
- `STORAGE_AND_SYNC.md`: the filesystem model, indexing and hashes.
- `DATA_MODEL.md`: the PostgreSQL schema.
- `API_CONTRACT.md`: the HTTP API.
- `AI_AND_SEARCH.md`: private AI and search, with implementation status.
- `SECURITY_AND_PRIVACY.md` and `SECURITY.md`: threat model, controls,
  reporting.
- `ENGINEERING_STANDARDS.md`, `CONTRIBUTING.md`,
  `SKILLS_AND_AGENT_WORKFLOW.md`: how work is done here.
- `ROADMAP.md`: phases and release gates.
- `deploy/README.md`: installing, updating and backing up with Docker Compose.
- `docs/adr/`: binding decisions, including 0005 and 0006 on the object models
  and 0007 on packaging.
