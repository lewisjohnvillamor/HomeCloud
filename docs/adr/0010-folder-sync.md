# ADR 0010: Folder Sync Compares Three Trees over WebDAV

- Status: Accepted
- Date: 2026-12-24

## Context

A network drive needs a connection. People also want a folder that is on their
computer, works offline, and is the same everywhere.

## Decision

`homecloud-sync` is a separate small program. For each path it compares what is
here, what is on the server, and what both were when they last agreed. Without
the third, a file on one side only could equally be new there or deleted here.

It speaks only WebDAV, with a device password, so it can do nothing a network
drive cannot, and every change passes through the same trash, versions and
permissions.

Its promises rank above speed and above being finished:

- A file changed on both sides is kept twice.
- Nothing is deleted outright. The server has its trash; the computer has a
  folder where files wait a month.
- Each change names the version it is based on (`If-Match`), and the server
  refuses it if that is no longer the current one.
- If any part of either side cannot be listed, it does nothing. If most files
  would be removed, it stops and asks.

Versions are told apart by size and time to the nanosecond. Whole seconds, the
protocol's own precision, lost edits in testing: two saves of the same length
within a second looked like one. Two *different* files of one length written on
two computers in the same few milliseconds would still be taken for the same.

## Consequences

- Each look lists every folder, so cost grows with the number of folders. A
  change feed would remove that, and is the step to take if it matters.
- A rename is an upload and a trip to the trash, not a move.
- Automatic phone backup is left to apps that already upload to WebDAV. A web
  page cannot run in the background, and a native app is a separate product.
