# ADR 0006: A Choice of Object Model — YOLOX-s, D-FINE-N, D-FINE-S

- Status: Accepted; amends ADR 0005
- Date: 2026-12-02

## Context

ADR 0005 chose YOLOX-s (2021) for object labels. Newer detectors with
permissive licences have since been published, reporting higher COCO accuracy
for less compute: D-FINE (2024, Apache-2.0), DEIM and DEIMv2 (2025), and
RF-DETR (2025, Apache-2.0 up to Large). The maintainer asked whether one of
them would label photographs better, more cheaply.

COCO mAP, the number these papers compete on, mostly rewards drawing a tight
box. HomeCloud keeps no boxes. It asks one question per photograph — is there
a dog in it? — so the comparison that matters is how often a label is right
(precision) and how many of the clearly visible things get one (recall).

## Measurement

300 photographs drawn at random (seed 7) from COCO val2017. Recall counts
objects of at least 32×32 pixels; a label counts as wrong only when its class
is absent from the photograph at any size. Each model ran through HomeCloud's
own Rust pipeline (`crates/ai/examples/object_benchmark.rs`), decoding
included, on 2 threads of a 4-core cloud container, at the threshold that
gives each family about the same precision:

| Model | ms / photo | File | Precision | Recall | Wrong labels |
|---|---|---|---|---|---|
| YOLOX-s, threshold 0.50 | 114 | 35 MB | 0.922 | 0.792 | 54 |
| D-FINE-N, threshold 0.65 | **89** | **15 MB** | 0.931 | 0.760 | 44 |
| D-FINE-S, threshold 0.65 | 185 | 42 MB | **0.937** | **0.804** | 44 |

Also tried and rejected:

- **Static int8 quantisation** (calibrated on 64 other COCO photographs) cut
  YOLOX-s to 78 ms with recall falling to 0.76 at the same threshold, and hurt
  D-FINE more. It also needs a calibration step every operator would repeat.
- **The onnx-community conversion of D-FINE-N** finds almost nothing (no
  labels at all on a photograph of a dog beside a bicycle): it predates the
  August 2025 fix to the upstream weights.
- **RF-DETR Nano** reports 48 AP but carries a 30M-parameter DINOv2 backbone;
  it is not the cheaper option on a processor. **DEIMv2** was not measured:
  its small variants use DINOv3, whose licence is not Apache-2.0.

## Decision

No current model is both better and cheaper for this task on a processor.
HomeCloud therefore supports a choice, made by which file the operator points
`HOMECLOUD_OBJECT_MODEL` at:

- **YOLOX-s** — the balanced default, published as ONNX by its authors.
- **D-FINE-N** — the cheapest: about a fifth less time, less than half the
  download, a few points less recall. For a NAS or small board.
- **D-FINE-S** — the most accurate: better precision and recall than YOLOX-s,
  at about 1.6× the time. For a desktop-class processor with time to spare.

The family is read from the model, not configured: YOLOX returns rows of 85
values, a DETR head returns 80 logits per query. Anything else is refused at
startup. Each family has its own preparation (YOLOX letterboxed BGR 0–255,
D-FINE stretched RGB 0–1) and its own threshold (0.50 and 0.65), the latter
chosen so D-FINE's precision at least matches YOLOX's.

D-FINE is exported from pinned upstream weights by
`scripts/export-object-model.py`, which is byte-for-byte reproducible with the
pinned tool versions and documents the resulting checksums.

## Consequences

- The model stamp (file name and SHA-256 prefix) already differs between
  files, so switching model relabels the library rather than mixing labels.
- Producing a D-FINE file needs Python and PyTorch once, on any machine. The
  server never runs Python.
- Thresholds are per family, not per file. A future family adds its own.
- The next gain in search quality comes from open-vocabulary image
  embeddings, not a better 80-class detector: a detector cannot answer
  "sunset by the lake" at any size.
