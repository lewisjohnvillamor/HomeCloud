# ADR 0012: A Backup Is Ordinary Files, and Is Tried Out Before It Is Called One

- Status: Accepted
- Date: 2026-12-26

## Context

HomeCloud holds the only copy of things people cannot make again, up to a million
files and more. Until now it told them to back up a folder and a database
themselves. Most people do not, and few who do have ever tried a restore.

## Decision

Once a day, HomeCloud copies the whole server to a folder on another disk
(`HOMECLOUD_BACKUP_ROOT`), with no other program or service.

**Ordinary files.** `homecloud-backup/files` is the library as it was at the last
backup. It can be read with no HomeCloud. What a later backup replaces or finds
gone moves into that backup's own folder, and stays there for as long as the owner
chose (30 days unless changed). A deduplicating archive would take less room, but
would need its own program to read, on the worst day to need one.

**The database through `COPY`, not `pg_dump`.** `pg_dump` must be at least as new as
the server, and the API and PostgreSQL are updated separately. Each table is
written as PostgreSQL's own text, from one read-only snapshot. That transaction
stays open while the tables are written, which is the one exception to our rule
about short transactions: tables read at different moments would not fit together.
It takes no lock that stops anybody working. No file is copied while it is open.

**Tried out every time.** Each backup loads its database into an empty one beside
the real one, through the same code a restore uses, and drops it. Files are read
back from the disk, not from memory, and compared with their BLAKE3 hash: what was
just copied first, then the ones not read for 30 days, up to 200 GB or a fourteenth
of the backup a night, whichever is more. The app says "Backed up and checked" only
when nothing went wrong, and says how many files are still to be read back.

**It never follows the library off a cliff.** If most files are gone it stops and
asks, because an unplugged disk looks the same as an emptied one. The backup folder
carries a mark; if the mark is missing, the disk is not plugged in and nothing is
written. A folder with another server's backup is refused.

**A restore only writes into nothing.** The library folder must be empty and the
database without accounts. Files come first and the database last, so a restore that
is interrupted is run again and carries on.

## What is not in it

- Sessions, unfinished uploads, and codes waiting on a TV. People sign in again.
- Thumbnails, the text in documents and the names of objects. They are made again.
- The `.env` file. Keep a copy of it.

## Consequences

- The backup is not encrypted. Whoever holds the disk can read it.
- A share link ended after a backup works again if that backup is restored.
- A folder that is moved or renamed is copied again, and its old copy is kept until
  its backup is too old. Both take room meanwhile.
- The scratch database needs a role that may create databases. The one in our
  Compose file can. Where it cannot, the backup is made, and reported as not tried.
- Files are copied while people work. A file that changes while it is read is
  tried again, then listed as a problem and left for the next backup. The database is
  read after the files.
- It is one copy in one house. It does not survive a fire, or a theft of both disks.
- Measured with a debug build, 60,000 small files and 360,000 records: 36 seconds
  the first time, 24 with nothing changed, and 57 MB of memory both times, because
  lists are read and written as streams.
