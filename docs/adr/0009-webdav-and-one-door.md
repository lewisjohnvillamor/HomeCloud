# ADR 0009: A Network Drive, and the API as the One Door

- Status: Accepted
- Date: 2026-12-24

## Context

The largest gap between HomeCloud and Nextcloud was that a library could only
be opened in a browser. WebDAV is what Finder, Windows Explorer, phone file
managers and rclone already speak.

Building it exposed a fault in how HomeCloud was deployed. The web server was
the published one and passed API requests on, and it keeps only the first 10 MB
of any request it passes on. Large browser uploads stalled because of it. They
could be sent in smaller pieces; a file manager sends a file in one request and
has no other way to.

## Decision

**The drive.** `/dav/` lists a person's libraries and `/dav/<library>/…` is the
files, read from the disk. Every change goes through the functions the app uses:
deleting is the trash, overwriting keeps a version, and a program that saves by
moving a temporary file over the original leaves the original's links, albums
and history in place.

**Device passwords.** Each device has its own 256-bit password, shown once and
stored as a hash. The account password is not accepted: it would be kept in a
drive mapping, could not be withdrawn from one device, and costs tens of
milliseconds to check on each of hundreds of requests. Account recovery
disconnects every device.

**Locks** are exclusive, in memory, and honoured. macOS mounts a drive read-only
without them. A restart forgets them; a program relying on a lock that is gone
is refused rather than allowed to save over newer work.

**One door.** The API is the published service. It answers `/api`, `/dav` and
`/health`, and fetches pages from the web server at `HOMECLOUD_WEB_ORIGIN`. No
proxy is added to the deployment, and files no longer pass through Node.

## Consequences

- An existing deployment needs the new `compose.yml` to benefit. With the old
  one everything works as before, including the 10 MB limit.
- In development the web server stays in front.
- Not supported: copying a whole folder on the server, storing arbitrary
  properties, shared locks, `Depth: infinity`, moving between libraries.
  The `litmus` suite passes its basic and HTTP groups in full; what fails is
  these.
- Properties that cannot be kept are answered as accepted, because Windows
  otherwise reports a finished copy as failed. Modified times are kept.
