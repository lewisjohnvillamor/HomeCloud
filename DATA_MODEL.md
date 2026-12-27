# Data Model

PostgreSQL holds what HomeCloud knows *about* files. The files themselves are
ordinary files in the library folder and are never stored here. `migrations/` is
the schema; this is a map of it.

## Rules

- **An item has an ID of its own.** Its path is where it is now, not what it is,
  so albums, links and favourites survive a move made in HomeCloud.
- **Everything belongs to a library**, and queries are scoped by it.
- **Secrets are stored as hashes.** A copy of the database gives no working
  session, link or device password.
- **Derived data says so.** Tables marked *derived* below can be emptied, and a
  scan fills them again.
- **Transactions are short** and never open during file, network or model work.

## People and access

| Table | Holds |
|---|---|
| `users` | Name, password hash, recovery code hash, and who owns the server |
| `sessions` | Signed-in browsers: token hash and expiry |
| `credentials` | Passkeys (public keys only) |
| `device_passwords` | Passwords for the network drive, one per device |
| `libraries` | A library and its folder |
| `library_members` | Who is in a library, as `owner`, `member` or `viewer`, their storage limit, and whether they see all of it |
| `member_folders` | The only folders someone sees, when it is not the whole library |
| `invitations` | One-time links that add someone |
| `invitation_folders` | The only folders an invitation opens |

The database itself allows one owner per server and one per library.

## Files

| Table | Holds |
|---|---|
| `items` | Every file and folder: path, size, dates, type, trash state; for photos the date taken, camera, place and picture size; and the content hash |
| `content_versions` | What a file held before HomeCloud replaced it. The bytes are in `.homecloud-versions` |
| `item_text` | *Derived.* Text from documents, or read from pictures (`source` says which), with its search index |
| `item_objects` | *Derived.* What a model recognised in a photo, with the model's name |
| `upload_sessions` | Large uploads in progress. The bytes are in `.homecloud-incoming` |

A file that a scan no longer finds is marked with `missing_since`, not deleted, so
an unplugged disk does not lose its albums. Trashed files keep their row and move
to `.homecloud-trash`. Within a library no two live items share a path.

The date, place, hash, text and labels each remember the size and modified time
they were read from. When those no longer match the file, they are read again.

## Photos and sharing

| Table | Holds |
|---|---|
| `albums`, `album_items` | Albums, and their pictures in order |
| `item_favorites` | Stars, per person |
| `hidden_memories` | Memories a library dismissed |
| `shares` | Links to one item or one album, with optional expiry and password |
| `upload_requests` | Links that let someone send files in, with their limits |
| `backup_devices` | Phones that send photos here |
| `tv_pairings`, `tv_devices` | Codes waiting for approval, and paired screens |
| `ai_settings` | What a library's owner has turned on |
| `deployment` | One row: that this server was set up |
| `server_backup_settings` | One row: when to back up, how long to keep, and which backup folder is ours |
| `server_backup_runs` | What each backup did, for 90 days |

## Indexes

Each index answers a query the app makes. The ones that matter at a million files:

| Query | Index |
|---|---|
| Open a folder | `items_by_parent`, `items_in_folder` |
| Photo timeline | `items_timeline` |
| Places | `items_located` |
| Part of a file name | `items_name_trigrams` (`pg_trgm`) |
| Words in names, documents and labels | `items_name_search`, `item_text_search`, `item_objects_search` |
| Duplicates | `items_by_content_hash` |
| Someone's storage use | `items_added_by` |
| Move, trash, restore or delete a folder with what is in it | `items_children` |

Most are partial: they leave out trashed and missing files, which no page shows.

## Changing the schema

Add a numbered file to `migrations/` and never edit one that has shipped. The API
applies pending migrations when it starts. Creating an index locks writes to its
table while it builds, so say in the pull request how long that takes on a large
library, and what an older version of the server does if it meets the new schema.

## Backing up

The server backup writes every table except the ones in `LEFT_OUT`
(`crates/backup/src/database.rs`), and a restore loads them into the layout they came
from before running newer migrations (ADR 0012). So a new table is backed up without
anything being done. When you add one, decide whether it should be: leave out what can
be made again or must not outlive a restore, such as a session. A migration that has
shipped must keep working on old data, because a restore runs it.

By hand, take the library folder and a `pg_dump` together. The folder includes
`.homecloud-versions` and `.homecloud-trash`, which hold real data. The
`.homecloud-derivatives` folder is a cache and can be left out.
