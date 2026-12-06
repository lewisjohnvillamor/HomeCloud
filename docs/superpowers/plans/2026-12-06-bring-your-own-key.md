# Bring Your Own Key: Ask Your Library Plan

**Goal:** let a library owner use their own Anthropic or OpenAI-compatible key
to ask the library questions in plain language, without anything from the
library leaving the server. Decision recorded in ADR 0008.

## Tasks

1. **Filter shape and validation** (`crates/ai/src/remote/interpretation.rs`).
   The model's reply becomes words, kind and dates, or nothing. Unit tests for
   fenced JSON, bad kinds and dates, swapped ranges, cleaning and capping, and
   the empty-answer fallback.
2. **Two providers** (`crates/ai/src/remote/mod.rs`). Anthropic Messages API
   (structured outputs, low effort, refusal fallbacks where supported) and chat
   completions (`json_object`). Unit tests: the request carries only the
   question and date; refusals are reported; the key never prints.
3. **Filtered local search** (`homecloud_search::query::search_filtered`).
   Kind and date filters, an empty-words listing by capture date, and a
   `filters` match kind.
4. **Configuration** (`HOMECLOUD_REMOTE_AI_PROVIDER`, `_KEY`, `_KEY_FILE`,
   `_MODEL`, `_URL`), validated at startup. Ten tests in
   `crates/api/tests/config.rs`.
5. **The owner's switch.** Migration 0024 (`ai_settings.ask_remote`). The
   settings view names provider, model and host. Profile off turns asking off.
6. **`POST /api/v1/libraries/{library}/ask`.** Members, once the owner has
   turned it on; 300-character cap; per-person rate limit; failures offer
   ordinary search. Nine tests against a fake provider in
   `crates/api/tests/ask.rs`, including one checking that no file name, folder
   or document text reaches it.
7. **Interface.** A disclosure and toggle in More → Private AI. An Ask mode in
   Search showing "Understood as". Component tests, plus a full-stack journey
   against `e2e-full/fake-remote-ai.mjs` that checks what the provider
   received.
8. **Docs.** ADR 0008, `AI_AND_SEARCH.md`, `.env.example`, `deploy/`, README.

## Verification

`cargo fmt --check`, `clippy -D warnings`, `cargo test --workspace` with
PostgreSQL; web lint, typecheck, unit tests and the full-stack journeys.
