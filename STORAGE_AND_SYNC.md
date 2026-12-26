# Storage and Sync

## The folder is the truth

If the library folder is `/mnt/data/Family`, then a folder made in HomeCloud is
`/mnt/data/Family/Photos/2026/Tokyo`, and it opens in anything. The database
describes the files and is never needed to read them (ADR 0001).

HomeCloud keeps four folders of its own inside the library. Scans skip them, and
nobody can upload into them:

| Folder | Holds | Safe to delete |
|---|---|---|
| `.homecloud-trash` | Files deleted in HomeCloud | No, unless you mean to empty the trash |
| `.homecloud-versions` | Earlier contents of replaced files | No |
| `.homecloud-incoming` | Uploads in progress | Only when nothing is uploading |
| `.homecloud-derivatives` | Thumbnails and video posters | Yes, they are made again |

## Paths

- The library folder is resolved once at startup, and every path is checked to be
  inside it.
- Symlinks are never followed, anywhere along a path.
- File names are untrusted input. They are never used as temporary names or put in
  a shell command, and are never changed to a different Unicode form.

## Several disks in one library

The library is one folder, but parts of it can be other disks, such as an external
drive mounted at `library/photos`. The two operations the storage layer relies on,
`rename` and `hard_link`, refuse to cross from one disk to another, so both fall
back to a copy that keeps the same guarantee:

- **Linking** (finishing an upload, restoring a version) also falls back when the
  disk has no hard links at all, as with exFAT and FAT32, which is how most
  external drives are sold. Those report `EPERM`, which looks the same as a real
  refusal, so both try the copy. A copy that truly is not allowed fails the same
  way.
- **Renaming** (moving, trashing, keeping a version) falls back only on a real
  cross-device error. Any other failure is genuine, and copying instead would turn
  a refusal into a duplicate.

The copy refuses a name that exists, in one step, so two uploads of the same name
cannot lose each other. A copy that fails partway removes what it wrote, because a
cut-off file looks real to every later scan. The original goes only once its copy
is complete.

## Scanning

People also put files in the folder without HomeCloud. A scan finds them, at
startup and every `HOMECLOUD_SCAN_INTERVAL_HOURS` (24 by default), or from
Settings → Library. The first scan has to walk the whole folder, and so does every
later one; only new and changed files are then read.

A file that is gone is marked missing, not forgotten. If its disk comes back, so do
its albums and favourites. A file moved outside HomeCloud is a missing file and a
new one: it is not recognised as the same.

## Hashes and duplicates

Each file gets a BLAKE3 hash in the background, smallest first. If a file changes
while it is being hashed, the result is thrown away. Files with the same hash are
listed as duplicates in Settings → Library. Only exact copies are, and nothing is
deleted for you.

## Versions

Replacing a file through the app, the network drive or folder sync keeps the
earlier contents, up to 50 for each file. Past that the oldest go. A change made by
another program directly in the folder is not kept: by the time a scan sees it, the
old contents are gone.

## Folder sync

`homecloud-sync` keeps a folder on a computer the same as one on the server
(ADR 0010). It compares three things: what is here, what is there, and what both
were when they last agreed. What it promises:

- a file changed on both sides is kept twice;
- a deletion goes to the trash on the server, and is set aside for a month on the
  computer;
- if it cannot see all of either side, it does nothing.

Each look lists every folder on the server, so it suits the folders you work in
rather than a whole library. A list of changes since last time would remove that
cost, and does not exist yet.

[`deploy/README.md`](deploy/README.md#keeping-a-folder-in-sync) explains how to set
it up.

## Sync is not a backup

Sync and the network drive carry a mistake everywhere: a file deleted in one place is
deleted in the others too. The trash and earlier versions are on the same disk as the
files.

The server backup copies everything to another disk once a day and tries the copy out
(ADR 0012). It is off until the owner gives it a place and turns it on. HomeCloud says
"backed up" only of a backup that passed its checks.
