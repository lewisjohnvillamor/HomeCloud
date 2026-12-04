#!/usr/bin/env python3
"""Export a D-FINE object model to the ONNX file HomeCloud loads.

HomeCloud can label photographs with YOLOX-s, D-FINE-N or D-FINE-S
(ADR 0006). YOLOX-s is published as ONNX; D-FINE is published as PyTorch
weights, and this turns them into the single file `HOMECLOUD_OBJECT_MODEL`
points at. Only whoever produces that file needs it: the server itself
never runs Python.

    python3 -m venv .venv && . .venv/bin/activate
    pip install --index-url https://download.pytorch.org/whl/cpu torch==2.15.0
    pip install transformers==5.25.0 onnx onnxscript
    python3 scripts/export-object-model.py n    # writes dfine_n_coco.onnx
    python3 scripts/export-object-model.py s    # writes dfine_s_coco.onnx

The weights are pinned to a revision, and with the versions above the
export is byte-for-byte reproducible:

    dfine_n_coco.onnx  eba1cdfafb8a6c6d0d0dbca408f2602cb0f95b0575dc7d9f44b57fe9ec46434f
    dfine_s_coco.onnx  a0ce6d8746993dcaa7a32ce3a973ffaad5c8f06a9ec8777e35f927da2feca5ab

Do not use the onnx-community conversion of D-FINE-N: it was made before
the upstream weights were fixed and finds almost nothing.

Input:   pixel_values  float32 [1, 3, 640, 640], RGB, scaled to 0..1
Outputs: logits        float32 [1, 300, 80]   (sigmoid gives class scores)
         pred_boxes    float32 [1, 300, 4]    (unused by HomeCloud)
"""

import sys

import torch
from transformers import DFineForObjectDetection

# Pinned revisions, so an export is reproducible. The nano weights were
# replaced in August 2025 ("Fix weights"); exports made before that,
# including the onnx-community conversion, find almost nothing.
MODELS = {
    "n": ("ustc-community/dfine-nano-coco", "066438d"),
    "s": ("ustc-community/dfine-small-coco", "f79e65b"),
}
SIZE = 640


def main() -> None:
    variant = sys.argv[1] if len(sys.argv) > 1 else "s"
    output = sys.argv[2] if len(sys.argv) > 2 else f"dfine_{variant}_coco.onnx"
    repository, revision = MODELS[variant]

    model = DFineForObjectDetection.from_pretrained(repository, revision=revision)
    model.eval()

    class Wrapped(torch.nn.Module):
        def __init__(self, inner):
            super().__init__()
            self.inner = inner

        def forward(self, pixel_values):
            result = self.inner(pixel_values=pixel_values)
            return result.logits, result.pred_boxes

    torch.onnx.export(
        Wrapped(model),
        (torch.zeros(1, 3, SIZE, SIZE),),
        output,
        input_names=["pixel_values"],
        output_names=["logits", "pred_boxes"],
        opset_version=17,
        dynamo=False,
    )
    print(f"wrote {output}")


if __name__ == "__main__":
    main()
