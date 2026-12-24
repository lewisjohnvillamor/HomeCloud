# Installing HomeCloud with Docker Compose

This runs HomeCloud on a Linux home server with three containers: the web
app, the API and PostgreSQL. Your files stay ordinary files in a folder you
choose. The database only holds what HomeCloud knows about them.

You need a 64-bit x86 Linux machine (amd64) with
[Docker Engine](https://docs.docker.com/engine/install/) and the Compose
plugin. For a first scan of a photo library, 4 GB of RAM and any processor
from the last decade are enough.

## Install

```bash
mkdir -p ~/homecloud && cd ~/homecloud
curl -LO https://raw.githubusercontent.com/lewisjohnvillamor/HomeCloud/main/deploy/compose.yml
curl -L -o .env https://raw.githubusercontent.com/lewisjohnvillamor/HomeCloud/main/deploy/.env.example
```

Edit `.env` and set the three required values:

| Setting | What to put |
|---|---|
| `HOMECLOUD_LIBRARY` | The folder with your files, such as `/srv/photos`. It's used in place, not copied. |
| `HOMECLOUD_PUBLIC_ORIGIN` | The address you'll open in a browser, such as `http://192.168.1.10:3000` |
| `POSTGRES_PASSWORD` | Any long random string: `openssl rand -hex 24` |

If the library folder belongs to someone other than the first user on the
machine, also set `HOMECLOUD_UID` and `HOMECLOUD_GID` to that person's IDs
(from `id -u` and `id -g`).

No release has been published yet. Until one is, build the images first, as the
[README](../README.md#install) shows, and set `HOMECLOUD_VERSION=local`.

Then start it:

```bash
docker compose up -d
docker compose ps        # all three should become "healthy" within a minute
```

Open the address you set and create the owner account. Write down the recovery
code it shows you, because it's shown only once. HomeCloud then scans the
library folder.

## Update

```bash
docker compose pull && docker compose up -d
```

The database schema is upgraded automatically on start. To stay on one
release, set `HOMECLOUD_VERSION` in `.env` to a version such as `0.1.0`
instead of `latest`.

## Back up

- **Your files** are the library folder. Back it up the way you back up any
  folder.
- **HomeCloud's own records** (accounts, albums, favourites, share links,
  file history) are in the database:

  ```bash
  docker compose exec postgres pg_dump -U homecloud homecloud > homecloud-$(date +%F).sql
  ```

Search text, thumbnails and AI labels are rebuilt by a rescan, so they don't
need backing up.

## Opening it as a network drive

In Settings → Devices, choose **Connect a device**. It gives you an address,
your name and a password made for that device. Enter them in:

- **macOS:** Finder → Go → Connect to Server.
- **Windows:** This PC → Map network drive → Connect to a website. Windows only
  accepts an `https://` address (see the next section), and refuses files over
  50 MB until its `FileSizeLimitInBytes` setting is raised.
- **Phones:** a file manager that supports WebDAV.
- **rclone:** type `webdav`, vendor `owncloud`, which also keeps file dates.

Deleting on the drive moves files to HomeCloud's trash, and saving over a file
keeps the earlier version. A connection stops working as soon as you disconnect
the device. Copying a whole folder *within* the drive is not supported; copy the
files in it, or copy from your computer.

If you installed HomeCloud before this existed, take the new `compose.yml` too.
The API is now the published service and serves pages from the web one; with the
old file, anything over 10 MB sent in one request is still cut short.

## Keeping a folder in sync

A network drive needs a connection to open anything. `homecloud-sync` keeps a
real folder on a computer the same as one in HomeCloud, so files open offline
and changes travel both ways. Until a release includes it, build it with
`cargo build --release -p homecloud-sync`.

1. In Settings → Devices, connect a device, and save its password in a file
   only you can read.
2. Create the folder in HomeCloud, and an empty one on the computer.
3. Run it, with the library's name and the folder in the address:

   ```sh
   homecloud-sync ~/Documents/HomeCloud https://home.example/dav/Home/Documents \
     --name Ada --password-file ~/.homecloud-password
   ```

It looks for changes every minute, and each look asks the server about every
folder; sync the folders you work in, not a library of a million files. To keep
it running, start it from your system's startup programs (systemd, launchd, Task
Scheduler).

What it does when it matters:

- **Changed in both places:** both are kept. The one from this computer gets a
  name like `report (from Ada's laptop, 2026-12-24).docx`.
- **Deleted here:** goes to HomeCloud's trash. **Deleted there:** set aside in
  `.homecloud-sync/set-aside` for a month.
- **Edited on one side and deleted on the other:** the edit stays.
- **Most files gone at once,** as when a disk is unplugged: it stops and changes
  nothing until you say `--allow-deletes`.

Links, and names this computer cannot store, are left alone and listed.

This is not a backup: a deletion travels too.

## Backing up a phone's photos automatically

A web page cannot run in the background on a phone, so HomeCloud's own `/backup`
page sends photos only while it is open. For automatic backup, use an app that
uploads to WebDAV on its own, with the address, name and device password from
Settings → Devices. PhotoSync (iPhone and Android) and FolderSync (Android)
are two that offer it. Choose one-way upload, to a folder such as
`/dav/Home/Phone`, so that freeing space on the phone deletes nothing here.

## Reaching it from outside your home

Only one port is published, and it serves plain HTTP. Before you make
it reachable from the internet, put HTTPS in front of it. For example:

- **Tailscale:** reach the server privately from your phone. Add its Tailscale
  address to `HOMECLOUD_TRUSTED_ORIGINS`.
- **Caddy or another reverse proxy** with a certificate. Set
  `HOMECLOUD_PUBLIC_ORIGIN` to the `https://` address. Session cookies are then
  marked Secure automatically.

## Private AI

Everything is included and everything is off until the library owner turns it
on in Settings → Private AI:

- **Read text in pictures** uses Tesseract (English).
- **Recognise what is in photos** uses YOLOX-s, which is in the image, through
  ONNX Runtime.

Both run on the processor, using half its cores for photo recognition, and
nothing leaves the server.

### Choosing the object model

The image carries YOLOX-s, the balanced default. To use D-FINE-N (cheaper) or
D-FINE-S (more accurate) instead, export it once with
`scripts/export-object-model.py` from the repository (ADR 0006 has the
comparison). Put the file in a `models` folder next to `compose.yml` and set
this in `.env`:

```bash
HOMECLOUD_OBJECT_MODEL=/models/dfine_s_coco.onnx
```

Then run `docker compose up -d`. The settings screen shows which model is in
use, and the library is relabelled over the next scans.

### Asking in plain language, with your own key

Search finds words. With a key from Anthropic or any OpenAI-compatible
service, people can also *ask*, for example "photos of the dog last summer" or
"videos from Christmas". This is the only feature that sends anything off the
server, and what it sends is narrow:

- **Sent:** the question someone typed, and today's date.
- **Never sent:** files, file names, folders, photos, labels or document text.
  The provider turns the question into a search, which runs on your server.

Add to `.env`, then run `docker compose up -d`:

```bash
# Anthropic (model defaults to claude-opus-5-5; claude-haiku-5-5 costs less)
HOMECLOUD_REMOTE_AI_PROVIDER=anthropic
HOMECLOUD_REMOTE_AI_KEY=sk-ant-...

# or OpenAI, OpenRouter, Groq... (name a model)
HOMECLOUD_REMOTE_AI_PROVIDER=openai
HOMECLOUD_REMOTE_AI_KEY=sk-...
HOMECLOUD_REMOTE_AI_MODEL=gpt-5-mini
HOMECLOUD_REMOTE_AI_URL=https://openrouter.ai/api/v1   # only if not OpenAI

# or a model on your own network, so nothing leaves it (no key needed)
HOMECLOUD_REMOTE_AI_PROVIDER=openai
HOMECLOUD_REMOTE_AI_URL=http://192.168.1.20:11434/v1
HOMECLOUD_REMOTE_AI_MODEL=llama3.2
```

Then the library owner turns it on in Settings → Private AI. The screen shows
which provider, model and address questions go to. Search gains an **Ask**
mode, which shows what each question was understood as. The key stays in
`.env`: it is not stored in the database, so it is never in a backup, and it
is never shown or logged. Turning it off leaves nothing to delete, because
nothing from the questions is kept.

## Logs and troubleshooting

```bash
docker compose logs -f api       # the server: scans, AI, errors
docker compose logs -f web
```

- **Sign-in fails with "Cross-origin requests are not accepted by this server":** the address in the
  browser must match `HOMECLOUD_PUBLIC_ORIGIN` exactly, including the port, or
  be listed in `HOMECLOUD_TRUSTED_ORIGINS`.
- **The scan finds nothing, or uploads fail:** the API runs as
  `HOMECLOUD_UID`. That user must be able to read and write the library folder.
