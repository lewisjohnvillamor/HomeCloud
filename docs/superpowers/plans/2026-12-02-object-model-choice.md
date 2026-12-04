# Object Model Choice (YOLOX-s, D-FINE-N, D-FINE-S) Plan

**Goal:** answer "is there a newer model that labels photographs better and
more cheaply?" with measurements, and let the operator choose the model that
suits their hardware. Decision recorded in ADR 0006.

## Tasks

1. **Measure before deciding.** 300 random COCO val2017 photographs, labels per
   photograph (precision: labels whose class is present; recall: clearly
   visible classes found), YOLOX-s against D-FINE-N/S, fp32 and int8. Result:
   no model is both better and cheaper; D-FINE-N is cheaper, D-FINE-S better.
2. **Reproducible export.** `scripts/export-object-model.py` exports D-FINE from
   pinned upstream weights; verified against PyTorch (max difference 3e-4) and
   byte-for-byte reproducible.
3. **Second model family in the decoder.** `Family::{Yolox, Detr}`, read from
   the model's output width at load (85 / 80; anything else refused). Per
   family: preparation (letterbox BGR 0–255 / stretched RGB 0–1), decoding
   (objectness × class / sigmoid of logits) and threshold (0.50 / 0.65). Unit
   tests for detection, logits, thresholds, preparation, malformed output.
4. **Benchmark tool.** `crates/ai/examples/object_benchmark.rs` runs the real
   pipeline over a manifest, so the table can be reproduced on any machine.
5. **Operator visibility.** Startup log names model and family; the settings
   view shows the model's file name (never its path).
6. **Docs.** ADR 0006 (and 0005 marked amended), `AI_AND_SEARCH.md`,
   `.env.example`, and a README rewrite that matches what is built.

## Verification

`cargo fmt --check`, `clippy -D warnings`, `cargo test --workspace` with
PostgreSQL, the real-model tests against each of the three models, and the web
lint, typecheck and unit tests.
