# ADR 0011: View-Only Members and Storage Limits

- Status: Accepted
- Date: 2026-12-24

## Decision

**A third role, `viewer`.** Viewers read everything in a library. They change
nothing anyone else sees and let nobody else in: no uploads, links, albums,
televisions or scans, and a read-only network drive. Their own favourites and
devices are theirs. Making someone a viewer ends the links and unfinished
uploads they set up.

Handlers that change something call `authorize_change`. A test reads the route
table and tries every route that is not a plain read as a viewer, so one added
without the check fails.

**Storage limits** belong to a membership, and are off until the owner sets
one. What counts is what a person caused to be stored: files whose contents
they last wrote, trash included, earlier versions kept because of their
changes, uploads they have begun, and files sent through their upload links.
Files that were there before this, or that arrive without HomeCloud, count
against nobody.

The room left is checked before an upload and again when it has arrived. Two
that finish in the same instant can together go slightly over.

**Deleting forever.** Until now nothing in HomeCloud removed a file from the
disk, which would leave someone at their limit with no way back under it. Items
in the trash can now be deleted forever, with their earlier versions, one at a
time and after a confirmation. Only the owner may do it to files someone else
added, or that someone else has written to: saving over a file moves it to the
saver's storage count, not into their ownership. Nothing does it automatically.

## Consequences

- Access is still to a whole library. Access to single folders is not built: it
  has to hold in search, photos, memories, albums, maps, duplicates and the
  network drive, or it only looks private.
