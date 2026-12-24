# Roadmap

What works is listed in the [README](README.md#what-works-today). This is what does
not exist yet.

## Next

- **A first published release**, so installing needs no build.
- **Scheduled backup with a tested restore.** HomeCloud backs up nothing itself
  today. It may only say "backed up" once a restore has been checked.
- **Access to single folders.** Today a person can see a whole library or none of
  it.
- **Search by meaning, and faces.** Both local, both off until chosen; faces with a
  switch of their own. See `AI_AND_SEARCH.md`.
- **Two-step sign-in, and a record of who did what.**
- **Editing office documents**, through Collabora or OnlyOffice.

## Later, or if someone needs it

- Converting videos that a browser cannot play.
- Uploading several files from the browser at once, and dropping whole folders.
- A list of changes for `homecloud-sync`, so it need not look at every folder.
- Signed downloads of `homecloud-sync` for Windows and macOS.
- A phone app. Until then, WebDAV photo apps back up in the background.
- ARM images (Raspberry Pi), and packages without Docker.
- Signing in through another service (OIDC).
- Files kept in S3-compatible storage. This gives up "ordinary files in ordinary
  folders", so it would never be the default (ADR 0001).

## Before 1.0

- Upgrades tested from the previous release.
- A backup and restore format that stays the same.
- A security review, and no known serious problem left open.
- Accessibility checked on the main tasks, including with a screen reader.
- Checked on real iPhones, Android phones, Safari and Firefox.
- A published licence.
