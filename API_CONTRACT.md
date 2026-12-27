# HTTP API

Every route the server answers, as of the code in `crates/api/src/app.rs`.

## Conventions

- Metadata is JSON under `/api/v1`. File contents are streamed, never buffered.
- **Signing in:** an `HttpOnly`, `SameSite=Lax` session cookie from a password or
  a passkey (ADR 0004). Routes marked *open* need no session; the token in their
  address is the permission. The network drive takes device passwords instead.
- **Authorization** is checked by the server on every route. A library you are
  not in answers "not found", never "forbidden". A viewer may read and keep
  favourites, and is refused changes (ADR 0011). For someone with only some
  folders, anything outside them is "not found" or left out of a list, and
  changes that need the whole library are 403 (ADR 0013).
- **Changes from another website** are refused: a request that changes something
  and carries an `Origin` other than this server's gets 403.
- **Paging** uses `limit` and `offset`, 200 rows by default and 500 at most.
- Metadata request bodies are limited to 64 KiB.

### Errors

Served as `application/problem+json`:

```json
{ "code": "not_found", "detail": "A sentence that can be shown to a person.", "request_id": "…" }
```

The request id is also in the server's log. Clients may branch on `code`:

| Code | Status | Means |
|---|---|---|
| `bad_request` | 400 | The request does not make sense |
| `unauthenticated` | 401 | Sign in |
| `password_required` | 401 | This link has a password; the visitor has no account to sign in to |
| `forbidden` | 403 | You are in this library but may not do this |
| `not_found` | 404 | Not there, or not yours to know about |
| `conflict` | 409 | The name is taken, or it changed meanwhile |
| `payload_too_large` | 413 | Over the size limit |
| `locked` | 423 | Another program holds a lock on the file |
| `too_many_requests` | 429 | Too many attempts; see `Retry-After` |
| `internal` | 500 | A fault, described only in the log |
| `dependency_unavailable` | 503 | The database or storage is not answering |
| `storage_full` | 507 | Over the storage limit set for this person |

## Server and accounts

```text
GET    /health/live                              open   is the process running
GET    /health/ready                             open   is the database answering
GET    /api/v1/bootstrap                         open   does this server still need an owner
POST   /api/v1/setup                             open   create the owner and library, once
POST   /api/v1/auth/login                        open   sign in with a password
POST   /api/v1/auth/logout                              sign out
GET    /api/v1/session                                  who is signed in
GET    /api/v1/auth/recovery                            is there a recovery code
POST   /api/v1/auth/recovery                            issue a new one, replacing the old
POST   /api/v1/auth/recover                      open   set a new password with a code
GET    /api/v1/auth/passkeys                            this account's passkeys
POST   /api/v1/auth/passkeys/register/options           start adding a passkey
POST   /api/v1/auth/passkeys/register/verify            finish adding it
POST   /api/v1/auth/passkeys/login/options       open   start signing in with one
POST   /api/v1/auth/passkeys/login/verify        open   finish signing in
DELETE /api/v1/auth/passkeys/{credential}               remove a passkey
GET    /api/v1/auth/devices                             this person's device passwords
POST   /api/v1/auth/devices                             make one, shown once
DELETE /api/v1/auth/devices/{device}                    disconnect that device
```

## Libraries

```text
GET    /api/v1/libraries                                      libraries this person is in
GET    /api/v1/libraries/{library}/browse?path=               one folder, with its breadcrumb
GET    /api/v1/libraries/{library}/photos                     photos and videos, by date taken
GET    /api/v1/libraries/{library}/places                     photos that recorded where they were taken
GET    /api/v1/libraries/{library}/search?q=                  names, document text, recognised things
POST   /api/v1/libraries/{library}/ask                        a question, read into a search (ADR 0008)
GET    /api/v1/libraries/{library}/duplicates                 identical files, most wasteful first
GET    /api/v1/libraries/{library}/trash                      what is in the trash
GET    /api/v1/libraries/{library}/scan                       how the scan is going
POST   /api/v1/libraries/{library}/scan                       start one
POST   /api/v1/libraries/{library}/folders                    make a folder
GET    /api/v1/libraries/{library}/memories?today=            on this day, trips, recently added
GET    /api/v1/libraries/{library}/memories/hidden            memories this library dismissed
POST   /api/v1/libraries/{library}/memories/hidden            dismiss one, never the photos
DELETE /api/v1/libraries/{library}/memories/hidden/{key}      show it again
GET    /api/v1/libraries/{library}/ai                         the private AI level, and what the server can do
PUT    /api/v1/libraries/{library}/ai                         change it (owner)
```

`today` (`YYYY-MM-DD`) is the date where the person is, for "on this day". It is
ignored if it is not today anywhere. Asking a question takes it in the body.

A search result says why it matched. `matched: "objects"` comes with the labels
the model gave, so an interface can call it an inference rather than a fact.

## Files and folders

```text
GET    /api/v1/items/{item}                                   one file or folder
GET    /api/v1/items/{item}/children                          a folder's contents
GET    /api/v1/items/{item}/content                           download; one byte range
PUT    /api/v1/items/{item}/content                           replace, keeping the old version
GET    /api/v1/items/{item}/thumbnail?size=                   small, medium or large
POST   /api/v1/items/{item}/move                              rename or move
POST   /api/v1/items/{item}/copy                              copy a file
DELETE /api/v1/items/{item}                                   move to the trash
POST   /api/v1/items/{item}/restore                           take back out of the trash
DELETE /api/v1/items/{item}/forever                           delete for good, from the trash only
GET    /api/v1/items/{item}/versions                          what this file used to be
GET    /api/v1/items/{item}/versions/{version}/content        download an earlier version
POST   /api/v1/items/{item}/versions/{version}/restore        put it back
PUT    /api/v1/items/{item}/favorite                          star it, for this person
DELETE /api/v1/items/{item}/favorite                          take the star back
GET    /api/v1/libraries/{library}/favorites                  this person's stars
```

## Uploads

A small file goes in one request. A large one opens a session and sends chunks of
at most 64 MiB. The server measures the offset itself: a client that is wrong is
told the real one. An upload never overwrites; the answer says what name it got.
Sessions not touched for 48 hours are removed with their bytes.

```text
POST   /api/v1/libraries/{library}/upload?path=               one request, streamed
POST   /api/v1/uploads                                        open a session
GET    /api/v1/uploads/{id}                                   how much has arrived
PATCH  /api/v1/uploads/{id}?offset=                           append one chunk
POST   /api/v1/uploads/{id}/complete                          put the finished file in place
DELETE /api/v1/uploads/{id}                                   give up
GET    /api/v1/libraries/{library}/uploads                    this person's unfinished uploads
```

## Albums

```text
GET    /api/v1/libraries/{library}/albums                     albums, with cover and count
POST   /api/v1/libraries/{library}/albums                     make one
GET    /api/v1/albums/{album}                                 its pictures, in order
PATCH  /api/v1/albums/{album}                                 rename it
DELETE /api/v1/albums/{album}                                 delete it, keeping the pictures
POST   /api/v1/albums/{album}/items                           add pictures at the end
DELETE /api/v1/albums/{album}/items/{item}                    take one out
```

## Sharing

`unlock` returns a key that travels as `?key=`, because an `<img>` or a download
link cannot send a header. `?item=` names something inside a shared folder or
album.

```text
POST   /api/v1/items/{item}/shares                            link to a file or folder
GET    /api/v1/items/{item}/shares                            its links
POST   /api/v1/albums/{album}/shares                          link to an album
GET    /api/v1/libraries/{library}/shares                     every live link
DELETE /api/v1/shares/{share}                                 revoke one
GET    /api/v1/public/{token}                          open   what a link shows
POST   /api/v1/public/{token}/unlock                   open   prove its password
GET    /api/v1/public/{token}/content                  open   download through it
GET    /api/v1/public/{token}/thumbnail                open   preview through it
POST   /api/v1/items/{item}/upload-requests                   ask for files in a folder
GET    /api/v1/libraries/{library}/upload-requests            every live request
DELETE /api/v1/upload-requests/{id}                           stop accepting
GET    /api/v1/public/upload-requests/{token}          open   what is being asked for
POST   /api/v1/public/upload-requests/{token}/files?name=  open   send one file
```

## People

```text
GET    /api/v1/libraries/{library}/members                    who is in this library
PUT    /api/v1/libraries/{library}/members/{member}           change role and storage limit (owner)
PUT    /api/v1/libraries/{library}/members/{member}/folders   the folders they see, or null for all (owner)
DELETE /api/v1/libraries/{library}/members/{member}           remove someone (owner)
GET    /api/v1/libraries/{library}/invitations                invitations not yet used (owner)
POST   /api/v1/libraries/{library}/invitations                invite someone (owner)
DELETE /api/v1/invitations/{invitation}                       withdraw one
GET    /api/v1/invitations/{token}/preview             open   what it is for
POST   /api/v1/invitations/{token}/accept              open   join
```

## Phone backup

```text
GET    /api/v1/libraries/{library}/backup/devices                     phones backed up here
POST   /api/v1/libraries/{library}/backup/devices                     add one
DELETE /api/v1/libraries/{library}/backup/devices/{device}            forget it, keeping its photos
POST   /api/v1/libraries/{library}/backup/devices/{device}/check      which of these are missing
POST   /api/v1/libraries/{library}/backup/devices/{device}/finish     record what was sent
```

A check answers with `missing_at`, the positions of the files to send, because
two photos can share a name.

## Server backup

For the person who set the server up; anyone else gets 403.

```text
GET    /api/v1/server/backup          where it goes, when, and how the last one went
PUT    /api/v1/server/backup          { enabled?, minute_utc?, keep_days? }
POST   /api/v1/server/backup/run      { accept_gone?, start_over? }; 409 if one is running
```

`place` is `unset`, `new`, `ready`, `missing` (the disk is not there) or `unusable`.
`last.state` is `running`, `done`, `problems`, `failed` or `interrupted`; only `done`
moves `last_good_at`, and only `last_good_at` may be shown as "backed up".
`accept_gone` answers `last.error_kind` `mostly_gone`. `start_over` answers `missing`.
`GET /api/v1/session` says in `server_owner` whether to offer this.

## Television

A paired screen has its own credential, which shows one library's photos and
nothing else. It travels as `?token=`, for the same reason a share key does.

```text
POST   /api/v1/tv/pairings                             open   a screen asks to be paired
GET    /api/v1/tv/pairings/{poll_token}                open   has anyone approved it
POST   /api/v1/tv/pairings/{code}/approve                     approve the code on a screen
GET    /api/v1/libraries/{library}/tv                         paired screens
DELETE /api/v1/tv/devices/{device}                            disconnect one
GET    /api/v1/tv/memories?token=&today=               open   what the screen shows
GET    /api/v1/tv/thumbnail?token=&item=               open   a preview
GET    /api/v1/tv/content?token=&item=                 open   the full picture
```

## Network drive

`/dav` speaks WebDAV (ADR 0009), with an account name and a device password over
HTTP Basic. The first folder level is the person's libraries. Deleting goes to
the trash and saving over a file keeps the earlier version, as in the app.

## Compatibility

HomeCloud is pre-1.0 and these routes can change between releases. Error codes
and the WebDAV address are the parts other programs rely on, and are treated as
stable.
