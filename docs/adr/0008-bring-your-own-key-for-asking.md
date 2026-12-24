# ADR 0008: Bring Your Own Key, for Reading Questions Only

- Status: Accepted; within the limits of ADR 0002 and `AI_AND_SEARCH.md` §8
- Date: 2026-12-06

## Context

The maintainer asked whether HomeCloud supports bring-your-own-key AI, and
then asked for it with both Anthropic Claude and OpenAI-compatible providers
(OpenAI, OpenRouter, Groq, and local servers such as Ollama or LM Studio).

ADR 0002 makes AI local-first, and `AI_AND_SEARCH.md` §8 sets the terms for
any remote provider: opt-in per provider; an explicit statement that content
leaves the server; never the whole library for convenience; redact what can be
redacted; one-click disable and deletion.

The product gap a remote model fills best today is reading a question.
"Photos of the dog at the beach last summer" needs the date resolved against
today, "photos" turned into a file type, and the filler words dropped. The
on-server search already finds dogs, beaches and dates. It just cannot read
the sentence.

## Decision

A remote model is used for **one job: turning a typed question into search
filters**. HomeCloud runs the search itself.

- **What is sent:** the question and today's date. Never a file, file name,
  path, label, OCR text, photo or any other catalogue data. The question is
  capped at 300 characters, so the box cannot be used to send a document.
- **What comes back:** words, a kind (photos, videos, documents or any) and an
  inclusive date range, validated in `crates/ai/src/remote/interpretation.rs`.
  Anything outside that shape is dropped. The model's text reaches SQL only as
  bound parameters, through those fields.
- **Results are the catalogue's.** Every result is a real file found by
  HomeCloud's own query. What the question was understood as is shown above
  the results ("Understood as: Photos · “dog” · 1 Jun – 31 Aug 2026"), so a
  wrong reading is visible, and a failure offers ordinary search.
- **Two separate yeses.** The operator configures a provider
  (`HOMECLOUD_REMOTE_AI_*`); each library owner then turns asking on in
  Settings → Private AI. The screen names the provider, model and host and says
  plainly that the question leaves the server. Turning private AI off turns
  asking off too. Once on, any member of that library can ask, rate-limited to
  30 questions per person per 10 minutes, because every question is paid for by
  the owner's key.
- **The key** is server configuration (`HOMECLOUD_REMOTE_AI_KEY` or a
  `_KEY_FILE` for Docker secrets). It is not stored in the database, so it is
  never in a `pg_dump` backup; it is never returned by the API and never
  logged. Redirects are not followed, so the key goes only to the configured
  host.
- **Nothing is kept.** Neither the question nor the answer is stored or logged
  (only provider, outcome and timing are), so turning it off leaves nothing to
  delete.
- **Two wire formats**, called with `reqwest` since Anthropic has no official
  Rust SDK:
  - *Anthropic Messages API*, version `2026-10-21`, with structured outputs
    holding the reply to the filter schema. Default model `claude-opus-5-5` at
    `low` effort, with server-side refusal fallbacks on the models that
    support them. Operators can name another model, such as
    `claude-haiku-5-5` for lower cost.
  - *Chat completions*, with `response_format: json_object`, the structured
    mode OpenAI, OpenRouter, Groq and Ollama all accept. A model must be
    named. A custom URL without a key is allowed, for a local server.

## Consequences

- With no provider configured, or the owner's switch off, nothing changes:
  Search is word search, exactly as before.
- A local OpenAI-compatible server gives the same feature with nothing leaving
  the network. Plain `http://` is allowed for that case, and logged as a
  warning at startup.
- Dates are whole days in UTC. A photo taken late in the evening far from UTC
  can fall a day outside a range; the dates shown let a person see that.
- The provider's own retention terms apply to questions. The settings screen
  says so; HomeCloud cannot change them.
- Sending file names or photos for richer answers ("summarise my tax
  documents") is out of scope. It would break the rule above, and would need
  its own ADR, its own consent, and a per-file policy as §8 describes.
