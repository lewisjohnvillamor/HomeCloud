# Docker Compose Package Plan

**Goal:** install HomeCloud on a Linux home server with one
`docker compose up -d`, nothing built by hand. Decision recorded in ADR 0007.

## Tasks

1. **Sign-in over plain HTTP.** The session cookie follows the public
   origin's scheme (Secure for https, not for http) instead of the
   environment. Unit tests for the three cases.
2. **API image** (`docker/api.Dockerfile`): Rust release build; runtime with
   FFmpeg, Tesseract, ONNX Runtime 1.32 (from the official wheel, checksum
   pinned) and YOLOX-s (checksum pinned); non-root; health check.
3. **Web image** (`docker/web.Dockerfile`): Next standalone build, switched on
   only for the image (`HOMECLOUD_STANDALONE=1`) so `next start` elsewhere is
   untouched; API address baked as `http://api:8080`.
4. **`deploy/`**: production `compose.yml` (only the web port published, API
   as the library owner's uid, health-gated start order), `.env.example` with
   three required values, and an install/update/backup/HTTPS guide.
5. **Release workflow** publishing both images to ghcr.io on `v*` tags.
6. **Smoke test** (`scripts/smoke-test-package.sh`) of the compose file from
   freshly built images, run in a new CI job on every pull request.
7. **Docs**: README install section, layout and stack; `.env.example`; ADR 0007.

## Verification

Both images built locally; the smoke test passed as uid 1000 (page, API
health through the web app, owner setup, non-Secure cookie over http, scan,
search, OCR and object model available, non-root). `cargo fmt`, clippy, API
unit tests, web lint and typecheck clean.
