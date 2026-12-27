# Security and Privacy Architecture

## 1. Security Objective

A self-hosted product must assume it may be exposed through a reverse proxy, VPN, tunnel, or public Internet. “It runs at home” is not a security control.

## 2. Threat Model

Protect against:
- stolen/guessed credentials;
- malicious public share recipients;
- path traversal and symlink escapes;
- crafted media/document files;
- CSRF/XSS/session theft;
- brute force and enumeration;
- unauthorized cross-library access;
- SSRF through previews/importers/webhooks;
- malicious filenames and content types;
- decompression/archive bombs;
- resource-exhaustion uploads/transcodes/AI jobs;
- supply-chain compromise;
- compromised client device;
- accidental admin misconfiguration.

Out of initial scope:
- protecting data from a fully compromised server/root administrator;
- sophisticated hardware/firmware attacks.

## 3. Identity

Preferred login:
- passkeys/WebAuthn;
- recovery codes generated once and stored hashed/encrypted as appropriate;
- optional OIDC for advanced deployments (not built).

Password login, if included, uses a modern password hash (Argon2id) and remains optional.

Sessions:
- high-entropy random token;
- only token hash server-side where practical;
- HttpOnly + Secure cookies in HTTPS deployments;
- session rotation on privilege/auth events;
- revoke per-device/all sessions;
- bounded idle and absolute expiry configurable.

## 4. Authorization

Authorization is enforced in Rust domain/application services, not only routes or UI.

Objects belong to a library. Every resource query includes library/user scope or is fetched through an authorization-aware repository/service.

Capabilities/public links have narrower permissions than user sessions.

## 5. Share Links

- capability secret is high entropy;
- DB stores a hash, not plaintext capability;
- optional password uses Argon2id;
- optional expiration;
- revocation immediate;
- upload-only shares cannot list folder content;
- cache headers appropriate to private content;
- robots/noindex on public share pages by default.

## 6. Filesystem Boundary

- root allowlist configured by administrator;
- canonical path containment check;
- symlink policy explicit;
- all write operations use safe destination resolution;
- temporary files have randomized names and restrictive permissions;
- no shell interpolation of filenames;
- FFmpeg/image tools invoked with argument arrays and sandbox/resource constraints.

## 7. File Processing Sandbox

Media/document parsers receive untrusted input.

Initial baseline:
- process workers with reduced privileges;
- CPU/time/memory limits where platform allows;
- no network access for media processing workers unless required;
- temporary directory quotas;
- input size/pixel/duration limits configurable;
- keep parsing libraries patched.

Stronger sandboxing (containers/seccomp) is a deployment profile, not a reason to omit basic limits.

## 8. Browser Security

Use a restrictive Content Security Policy compatible with the final frontend.

Also:
- no unsafe HTML from filenames/metadata;
- trusted type/sanitization approach for rich previews;
- `X-Content-Type-Options: nosniff` where appropriate;
- clickjacking protection on authenticated UI;
- correct CORS: default same-origin, explicit exceptions only;
- CSRF defense for cookie-auth mutations;
- safe download disposition for untrusted HTML/SVG and active formats.

## 9. Encryption

### In transit
HTTPS expected for non-localhost production use.

### At rest
The app should integrate with disk/filesystem encryption rather than promise magical app-level encryption for every filesystem use case.

Application secrets/config credentials must support encrypted storage using a server-held master key or OS secret mechanism.

A future encrypted-vault mode may encrypt file contents, but it changes preview/search/server processing guarantees and requires a separate threat model.

## 10. Privacy Controls

- local AI default;
- face recognition opt-in;
- location metadata can be hidden from general UI/public shares;
- audit logs avoid content and secrets;
- telemetry opt-in only, with transparent event schema;
- no third-party analytics scripts in the self-hosted UI by default.

## 11. Security Headers / Reverse Proxy

Provide a documented secure reverse proxy profile for Caddy/Traefik/Nginx including:
- TLS;
- forwarded-header trust boundaries;
- upload size behavior;
- long-lived streaming/SSE settings;
- request timeouts;
- HSTS guidance only after operator understands domain consequences.

## 12. Dependency and Supply Chain

CI:
- Rust dependency audit;
- npm lockfile integrity/audit strategy;
- secret scanning;
- SAST where useful;
- container image scan;
- pinned major/minor toolchain policy;
- signed checksums/releases targeted for stable release.

## 13. Security Release Gate

No release candidate if:
- known critical/high exploitable dependency issue without mitigation;
- path containment tests fail;
- cross-library authorization tests fail;
- public share brute-force controls fail;
- session invalidation tests fail;
- upload resource limits can trivially exhaust the service.

## 14. Deployment: Reverse Proxy Requirements

The API binds to loopback by default and terminates no TLS of its own. A
deployment that is reachable from a network must run it behind a reverse
proxy configured as follows.

**The proxy must:**

- terminate TLS and redirect plaintext HTTP to HTTPS;
- pass the browser's `Host` and `Origin` headers through unchanged — the
  server compares them to reject cross-origin state-changing requests;
- **strip client-supplied `X-Forwarded-*` and `Forwarded` headers** before
  setting its own, so a client cannot spoof its address or scheme;
- set `X-Request-Id` only if it generates the value itself; an inbound id
  is accepted only when it is short and alphanumeric, and is replaced
  otherwise;
- apply its own connection, rate, and body limits in front of the API.

**The server does not:**

- trust any forwarded header for authorization decisions;
- emit CORS headers, so no other origin can read an API response;
- serve the web app and the API from different origins in the default
  deployment. Splitting them requires an explicit CORS policy and a
  cookie/CSRF design review first.

Baseline response headers set by the API on every response:
`Content-Security-Policy: default-src 'none'; frame-ancestors 'none'; sandbox`,
`X-Content-Type-Options: nosniff`, `Referrer-Policy: no-referrer`,
`Cross-Origin-Resource-Policy: same-origin`,
`Cross-Origin-Opener-Policy: same-origin`, `Permissions-Policy` with all
optional capabilities disabled, and `Cache-Control: no-store`.

Metadata request bodies are capped at 64 KiB. File transfers have their own,
larger limits: 64 MiB for one chunk of a resumable upload and 512 GiB for a
resumable or network drive file.

## 15. Image Derivatives

Thumbnail generation decodes files that arrived from cameras, phones, chat
apps, and downloads, so it is treated as parsing hostile input:

- format is decided by content, never by file extension;
- image dimensions are read from the header and refused above 80 megapixels,
  so a decompression bomb is rejected before any pixel buffer is allocated;
- decoder allocation is capped, and source files above 96 MiB are not read;
- generation runs on a blocking pool, never on an async request executor;
- a damaged or unreadable file produces a normal client error, not a panic and
  not a server error;
- derivatives are written to a cache directory inside the library root, keyed
  by item, size, and a fingerprint of the source, and are excluded from scans.
  Deleting that directory costs a regeneration and nothing else.

## 16. Share Links

A share link is a capability, deliberately narrower than a session:

- it names exactly one item, and for a folder, only what is inside that
  folder — an id from anywhere else resolves to "not found", including a
  sibling folder in the same library;
- it is read-only. Every mutating route requires a session, so a link cannot
  upload, rename, move, delete, or create further links;
- it carries 256 bits of entropy and is stored only as a SHA-256 hash, the
  same rule sessions follow: a database copy yields no working links;
- unknown, expired, and revoked tokens are answered identically, so a visitor
  cannot learn that a link once existed;
- revocation takes effect on the next request, and responses through a link
  are never cached by a shared cache;
- the public page is `noindex`, and the shared view renders paths relative to
  the shared item, so a recipient never learns where it sits in the library.

A link may also carry a password, for the common case of a link sent over a
channel the sender does not fully trust — a group chat, an email that will be
forwarded:

- the password is hashed with Argon2id, like an account password, and is
  never returned by any endpoint;
- a protected link discloses **nothing** before the password is proved: not
  the item's name, size, or kind. The listing request itself is refused with
  `password_required`, so the gate is on the data, not on the page;
- attempts are throttled per link through the same limiter that guards
  sign-in, so a password sent in a message cannot be guessed at speed;
- proving the password returns an opaque unlock key, good for one hour and
  bound to that one link. A key from one link does not open another, and
  there is a test for exactly that;
- the key travels as `?key=`, not as a header, because an `<img>` tag and a
  download link cannot send headers. The request log records paths only, and
  the browser holds the key in memory rather than in the URL bar or in
  storage, so a copied address carries no access with it;
- the number of live keys is bounded and expired ones are swept, so unlocking
  cannot be used to grow server memory without limit.

Not yet implemented: download limits and per-link rate limiting beyond the
password throttle.

## 17. Membership and Invitations

Library membership is the authorization boundary the rest of the system rests
on, so the rules are deliberately few and enforced server-side:

- **Three roles.** A viewer only reads (ADR 0011). A member reads and writes
  library content. Only the owner
  manages who has access. One function answers "may this caller change
  membership", and every such route goes through it.
- **The whole library, or some folders** (ADR 0013). What is outside is not found,
  in lists, search, albums, places and the network drive alike. Someone does see the
  names of the folders theirs are in. If a chosen folder is deleted they see
  nothing, never everything.
- **One owner.** The database rejects a second owner per library, and an
  invitation can only grant `member` or `viewer` — there is no path that makes
  a second owner.
- **The owner cannot be removed**, in the domain and in the delete statement.
- **Removal is immediate.** Deleting a membership also revokes that person's
  sessions, so an open browser tab loses access at once rather than at expiry.
- **Invitations are bearer tokens** with the same rules as sessions and share
  links: 256 bits of entropy, stored hashed, bounded lifetime (30 days
  maximum), single use, and revocable.
- **An invitation discloses only what it is for** — the library's name and who
  sent it. Unknown, expired, revoked, and already-accepted invitations are
  answered identically.
- **A non-member gets "not found"**, never "forbidden": whether a library
  exists is itself private. A member who lacks a power is told plainly, because
  they already know the library exists.

Not yet implemented: an audit log of membership changes (they are logged, but not queryable).

## 18. Passkeys

Passkeys are a second credential against the same session model as a password:

- the relying-party origin comes from configuration, never from a request
  header — a server that trusted `Host` would let an attacker register
  credentials for their own domain;
- challenges are held in memory for five minutes, bound to the account that
  started them, single-use, and capped in number;
- a registration challenge issued for one account cannot be completed by
  another, even with a valid session for that other account;
- the signature counter is written back after every sign-in, which is what
  makes cloned-authenticator detection meaningful;
- a request for a passkey challenge answers identically for an unknown account
  and for one with no passkey, and is subject to the same sign-in throttle;
- stored credentials contain public keys only; nothing here is a secret of the
  user's;
- a passkey never replaces the password, so losing a device does not lock
  someone out of a server sitting in their own house.

## 19. Account Recovery

A server in someone's house has no support desk, and this deployment may have
no way to send email at all. Making the most fragile flow depend on the most
fragile infrastructure is how people lose access to their own files, so
recovery is a code rather than a reset link:

- a code is generated at setup whether or not it was asked for, and shown
  once. The server stores only an Argon2id hash, so it genuinely cannot be
  shown again — the UI says so;
- the alphabet excludes `O`, `0`, `I`, `1`, and `L`, and case and separators
  are ignored on entry, because this is a string a person copies off paper;
- recovery shares the sign-in throttle rather than offering an unlimited side
  door, and spends the same time whether or not the account exists and
  whether or not it has a code, so neither is readable from the clock;
- a correct code sets the new password and clears itself in the same
  statement, so it cannot be used twice even under a race;
- every existing session is revoked, because recovery is also what someone
  does after a compromise;
- a fresh code is issued in the same response. An account with no way back in
  is the state this feature exists to prevent.

Replacing a code is one action from **Settings, Account**, which is what someone does when
the paper copy has been seen by somebody else.

## 20. Video Poster Frames

Video files are the least trustworthy input in a personal cloud — arbitrary
containers and codecs from arbitrary sources — so FFmpeg runs as a child
process rather than a linked library:

- a child can be given a wall clock and killed; a linked decoder that hangs
  takes the server with it. Extraction is bounded at 20 seconds and the process
  dies with the request that started it;
- arguments are passed as an argument vector, never a shell command line, so a
  file named `clip; rm -rf ~ .mp4` is a file name and nothing else. There is a
  test that proves it;
- output is bounded, and only one frame of one video stream is requested, so an
  attached cover image or a subtitle track cannot be selected instead;
- FFmpeg's own error text goes to the log, never to a client: it contains host
  paths;
- FFmpeg is optional. Where it is absent the server says so once at startup,
  videos report no preview, and nothing else changes.

Transcoding for playback is not implemented. It is a long-running, per-viewer
workload with a different resource model and needs its own review.

## 21. Shared Albums

A share has always pointed at one item. An album is not an item — it owns no
bytes and has no path — so a link to one carries its own reference rather than
letting a folder stand in, which would share whatever else happened to be in
that folder.

- **membership is the boundary.** A picture is reachable through an album link
  if it is in the album, and nothing else is: not its siblings on disk, not its
  folder, not the rest of the library. Removing a picture from the album
  removes it from everyone holding the link, immediately;
- the database enforces that a share points at exactly one thing. A share of
  both, or of neither, is not something the reader knows how to answer, and a
  corrupt row is treated as "not found" rather than unwrapped;
- **paths are rewritten to bare names.** A visitor was given an album, not a
  tour of somebody's folders, so nothing in the response says where the
  pictures live;
- locations are stripped, as everywhere else a share link produces output;
- expiry, passwords and revocation are the same code as file shares, because a
  link to an album must not outlive the rules a link to a file follows.

## 22. Private AI

Off by default, and off unless a library owner turns it on:

- the setting is per library and owner-only. Enabling it commits somebody
  else's machine to work, and for face grouping later it decides whether
  pictures of people are grouped at all — neither is a member's call;
- what was asked for and what the machine can do are reported separately, so a
  deployment without the recogniser says so instead of accepting a setting and
  silently doing nothing;
- nothing leaves the machine. The recogniser is a local tool found on `PATH`;
  there is no account, no key, and no request to anywhere;
- turning it off deletes everything it wrote, in the same request. All of it is
  derived — dropping it costs a rescan and nothing else — and leaving it behind
  after someone said no would be the wrong answer to the only question they
  asked;
- AI-derived text is marked as such, so it can be removed on its own without
  touching text read straight out of a file;
- recognition is bounded per pass and runs last in the scan pipeline, after
  reconciliation, extraction and hashing, so it can never starve an upload or a
  preview.

## 23. Photo Locations

Where a photo was taken is, for most people's libraries, where they live. It
is treated accordingly:

- read from EXIF and shown to members of the library, and **stripped from
  everything a share link produces** — both the shared item and its children.
  A link handed to a stranger must not carry someone's address, and the
  stripping happens in one place that every share response goes through. A
  paired television and someone sending files through an upload link are not
  told either, nor which folders a picture is in;
- **the original file is the exception.** Downloading a shared photo gives the
  file as it is, with whatever the camera wrote in it, which can include where
  it was taken. Pictures shown on the page are made fresh and carry nothing;
- a photo with only half a coordinate has no location at all. Half a
  coordinate is not a place, and inferring the other half would put a holiday
  in the wrong hemisphere;
- zeroes are what a camera writes when it never got a fix, so they are ignored
  rather than plotting every such photo in the Gulf of Guinea;
- the places view plots coordinates directly and asks no tile service for
  anything. Requesting map squares around a coordinate tells that service
  where the photos are, which defeats the point of self-hosting.

## 24. Version History

What a file used to be is data a person may be relying on, so the version store
is treated as data rather than as cache:

- it lives in a managed directory inside the library root, which scans walk
  straight past, so an old version can never turn up in someone's file list or
  be mistaken for library content;
- versions are **moved**, never copied. Replacing a file costs no extra space
  and cannot half-succeed on a full disk, and if the replacement fails the
  original is put straight back rather than leaving a gap where a file was;
- a replacement is on the disk before the old file is moved, and once that
  move has begun it is finished even if whoever asked has gone. A connection
  that drops costs the upload, never the file;
- a restore keeps what was current as a version of its own, so restoring is
  never a way to lose the file you had;
- a version belongs to its file. Asking for one through a different item is a
  "not found", not a shortcut, and the stored name is checked to resolve inside
  the version store even though the server chose it;
- history is bounded per file, oldest first, so a file edited every minute
  cannot fill a disk with its own past.

The limit worth stating plainly: HomeCloud can only keep a version of a change
it made itself. A file edited with another program has already changed by the
time a scan notices, and a history that quietly missed those changes would be
worse than one that never claimed to have them. The interface says so where
someone would otherwise assume.

## 25. Upload Request Links

The only capability in the product that lets an unauthenticated stranger
*write*, so it is the most tightly bounded thing here:

- a link names one folder and grants nothing else. It cannot read — not the
  folder's contents, not its path, not any other item — because the whole point
  is sending without seeing;
- the sender's file name is treated as a name and never as a path. Separators,
  parent references, and control characters are stripped rather than rejected,
  so a stranger sending a holiday photo does not have to debug a file name,
  and what cannot be salvaged is refused. `../../etc/passwd` becomes `passwd`
  in the link's own folder;
- every link carries its own ceiling on how many files and how many bytes it
  will ever accept, checked before the bytes are taken and again, conditionally,
  when they are counted — so two people sending at once cannot push a link past
  its limits. A file that arrives after the limit is reached is not kept;
- the never-overwrite rule applies as everywhere else: two people sending
  `IMG_0001.jpg` both keep their file;
- unknown, expired, and revoked links are answered identically, so a visitor
  cannot learn that one once existed, and revocation takes effect on the next
  request;
- links are listed to a library's members with what each has already received,
  because a link that lets someone write is a thing an owner should be able to
  see and switch off.

## 26. Resumable Uploads

An upload that spans many requests is a small amount of state a client can lie
about, so the rules are about not believing it:

- the offset is read from the staging file's own length, never from what a
  client sends. A client that claims to be further along is told the real
  offset rather than allowed to write there, because appending at a wrong
  offset is how a resumable upload silently corrupts a file;
- a session belongs to the person who opened it. Another member of the same
  library gets "not found": an upload in progress is not shared work, and its
  staging file is not something anyone else should be able to append to;
- the total size is declared up front and enforced, so a client that keeps
  sending cannot fill the disk, and one chunk is bounded well below it;
- an upload that is short of its declared size cannot be completed. A partial
  file placed in a library as though it were finished is worse than asking for
  the rest;
- the destination name is chosen at completion, not when the session opened:
  a long upload can outlive the name being free, and the same never-overwrite
  rule applies as to any other upload;
- one request writes at a time, and it is the newest. A phone that lost its
  connection starts again while the server is still waiting on the first
  request; the first is refused from then on, so the two cannot interleave;
- staging files live inside the library root, are named by the server, and are
  swept along with their sessions when one is abandoned. Those of ordinary
  uploads the server was stopped in the middle of go after two days.

## 27. Photo Metadata and Documents

A photo's own header is the least trustworthy part of a photo library —
arbitrary bytes from arbitrary cameras and arbitrary strangers — so reading it
is bounded in every direction:

- only the first few megabytes are read, never the whole file. A 60 MB raw
  photo keeps its date in the first few kilobytes;
- the parser is pure Rust with no `unsafe` in this workspace, and parsing runs
  off the request executor;
- every failure — not an image, no header, a truncated block, a date that is
  not a date — means the same thing: this photo has nothing to say. None of
  them is an error, because all of them are ordinary things to find;
- a date before 1900 is discarded as a camera clock that was never set, and an
  orientation outside the eight defined values is ignored rather than trusted;
- the camera name is truncated, and stripped of anything that is not printable
  ASCII, so a crafted file cannot store an essay or a control sequence in the
  catalog;
- a file that says nothing is recorded as having been read, so a library is not
  re-opened in full on every scan.

PDFs are read in a process of their own. The PDF library can be made to run out
of stack, which ends the process it is in and cannot be caught, or never to
finish, by a file of a few hundred bytes. The server starts itself again to
read one file, with no environment, 30 seconds and 1 GB of memory (the memory
limit on Linux only). If that dies, the file is recorded as unreadable and is
not tried again until it changes.

## 28. Television Pairing

A television cannot be asked for a password: entering one with a
four-direction remote is the kind of friction that makes people give up and
put their photos somewhere else instead. So a screen gets a credential of its
own, and the security work is in keeping that credential narrow.

- **Two secrets, not one.** The code on screen is short, because it is read
  across a room — but a short code is also a code anyone in the room, or in a
  photograph of the room, can see. So the code only lets somebody *approve*
  the screen; collecting the credential needs a second, full-entropy secret
  the television generated and never displayed. Photographing the television
  is not enough to become it.
- **A person approves it.** Pairing always passes through someone who is
  already signed in and who says which library the screen may show. Approval
  attempts are throttled through the same limiter that guards sign-in.
- **Handed over once.** The token is minted at collection, not at approval,
  and the pairing is marked spent in the same statement that hands it over, so
  a second collection — even with the right secret — gets nothing.
- **Codes expire in ten minutes** and are swept afterwards. A code left on a
  screen overnight is not an invitation.
- **Narrower than a session.** A paired screen reads one library's memories
  and can fetch an item only if it belongs in a photo timeline. A document in
  the same library answers "not found", exactly as an item from another
  library does: a screen in a shared room cannot be talked into displaying a
  tax return.
- **Visible and revocable.** Paired screens are listed to a library's members
  with when each was connected and last used, and disconnecting one takes
  effect on its next request. A disconnected screen goes back to showing a
  pairing code rather than an error, because there is nobody standing in front
  of it to read one.
- The credential travels as `?token=`, for the same reason a share unlock key
  does: an `<img>` on the photo wall cannot send a header. It is stored only
  as a hash, and the browser keeps it in that device's own storage.

## 29. Server Backup

- **Only the person whose server it is** can see or change it. Owning a library is
  not enough: a backup holds everybody's.
- **It holds everything, and is not encrypted.** That includes password hashes and
  private files. The folder is readable only by the account HomeCloud runs as, which
  protects nothing once the disk is in another computer.
- **Sessions are left out,** so a stolen or restored backup signs nobody in. Links,
  device passwords and paired screens come back as they were; one that was ended after
  the backup works again. The restore guide says so.
- **Names are never trusted.** A list on the backup disk may have been changed by
  someone else, so a restore refuses a path that leaves the library folder, and
  neither direction follows a symlink.
- **A restore replaces nothing.** It writes into an empty folder and a database
  without accounts, or not at all, and runs only from the command line.
- **The trial copy** of the database has a name of its own, and is dropped after each
  backup and before the next.
