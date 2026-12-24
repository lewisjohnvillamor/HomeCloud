# Search and Private AI

Search works with no AI at all. AI adds to it, is off until a library's owner
turns it on, and can be removed without losing anything of yours (ADR 0002).

## What search looks at

One query, ranked in this order:

1. **File names**, whole words and parts of words.
2. **Text in documents:** plain text and PDF. A file too large, damaged or of
   another kind is noted as such and not tried again until it changes.
3. **Text in pictures**, if turned on.
4. **Things in photos**, if turned on. These results are labelled "Recognised in
   the photo", because a model can be wrong.

## The levels

Set for each library in Settings → Private AI, by its owner.

| Level | Adds | Needs |
|---|---|---|
| Off | Nothing | — |
| Read text in pictures | OCR | Tesseract |
| Also recognise what is in photos | Labels from 80 everyday things | ONNX Runtime and a model file |

- Everything runs on the server's processor. Nothing leaves it.
- A server without the tools says so, rather than offering a switch that does
  nothing.
- It runs last in a scan and is limited per pass: 100 pictures for text, ten
  minutes for labels, using half the processor.
- Turning a level off deletes what it wrote, straight away. Files are not touched.
- Labels carry the name of the model that made them. Changing the model labels the
  library again.

**Limits worth knowing.** The model knows 80 things (person, dog, car, boat, cup…)
and not words that cover several of them: "dog" works, "animal" does not. It does
not read videos or HEIC photos, recognise who someone is, or understand a scene. It
sometimes gets things wrong; ADR 0006 has the measurements.

[`docs/photo-understanding.md`](docs/photo-understanding.md) covers choosing and
installing a model.

## Asking in plain language

With the operator's own key for Anthropic, or any OpenAI-compatible service, search
gains an **Ask** mode (ADR 0008). The model turns "photos of the dog last summer"
into words, a kind and dates, and the search runs on this server.

- **Sent:** the question and today's date. Never a file, a name, a photo, a label
  or any text from a document.
- The operator adds a key, *and* the owner turns it on, on a screen that names the
  provider, model and address.
- Nothing about a question is stored or logged.

## Rules for anything added here

- Off until the owner chooses it. Faces need their own switch, apart from the rest.
- Local unless someone chose otherwise on a screen that says what will be sent.
- A small model for one job before a large one for many.
- What a model wrote is stored apart from facts, names the model that wrote it,
  belongs to the same library as the file, and can be deleted alone.
- It must never slow down an upload or a preview.
- Code and weights need a licence that allows any use (ADR 0005).

## Not built

- **Search by meaning**, such as "sunset by the lake". This needs image and text
  embeddings.
- **Faces.** YuNet and SFace have suitable licences; the InsightFace weights do not.
- **Reading a question locally**, without a key.
- **Answers written from your files.** Ask finds files; it does not read them.
