# ADR 0007: Package as Docker Compose First

- Status: Accepted
- Date: 2026-12-02

## Context

HomeCloud could only be run from a source checkout: Rust, Node.js, pnpm and
PostgreSQL installed by hand. The maintainer runs it on a Linux home server
and asked for a package. ADR 0003 already names Docker Compose as the first
deployment shape.

## Decision

- **Two images** on GitHub's container registry, `homecloud-api` and
  `homecloud-web`, published on each `v*` tag (`.github/workflows/release.yml`),
  plus PostgreSQL's official image, wired together by `deploy/compose.yml`.
  One process per container; only the web app's port is published.
- **The API image carries the optional tools**: FFmpeg, Tesseract (English),
  ONNX Runtime 1.32 and the YOLOX-s model, each pinned and checksum-verified.
  They cost disk space only: every AI feature stays off until the owner turns
  it on. A D-FINE model (ADR 0006) can be mounted in its place.
- **Not root.** The API runs as the uid that owns the library folder, so files
  it writes on the host are that person's.
- **Plain HTTP on a LAN works.** The session cookie is marked `Secure` when the
  public origin is `https://`, rather than whenever the environment is
  production; a `Secure` cookie is never sent over HTTP, which made signing in
  at a LAN address silently fail.
- **Tested as shipped.** `scripts/smoke-test-package.sh` starts the compose
  file from freshly built images and checks setup, scanning, search, AI
  availability and the non-root user; CI runs it on every pull request.

## Consequences

- amd64 only for now. ARM images (Raspberry Pi, some NAS) need either a slow
  emulated Rust build or cross-compilation, and are left for when someone
  needs them.
- The web image's API address is fixed at build time (`http://api:8080`), as
  Next compiles its proxy rules; the compose service must keep that name.
- GitHub creates new container packages as private. After the first release
  the maintainer makes `homecloud-api` and `homecloud-web` public, or people
  pulling them must sign in to ghcr.io.
- Native packages (.deb, systemd) remain possible later from the same release
  workflow.
