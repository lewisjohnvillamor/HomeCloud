# Photo Understanding

Recognising what is in photos needs an object model file and ONNX Runtime. **The
Docker package includes both.** Read this if you run HomeCloud from source, or want
a different model.

## Choose a model

Measured on 300 COCO photos through HomeCloud's own pipeline, on 2 threads of a
4-core machine ([ADR 0006](adr/0006-object-model-choices.md) has the method):

| Model | Time per photo | Download | Labels right | Visible things found | Pick it when |
|---|---|---|---|---|---|
| **YOLOX-s** | 114 ms | 35 MB | 92.2% | 79.2% | You want the default |
| **D-FINE-N** | 89 ms | 15 MB | 93.1% | 76.0% | The server is a NAS or small board |
| **D-FINE-S** | 185 ms | 42 MB | 93.7% | 80.4% | You have a desktop CPU and want the best labels |

All three are Apache-2.0, run on the processor only, recognise the same 80
everyday things (people, pets, vehicles, food, furniture, and so on) and are
picked up automatically: HomeCloud reads which kind of model a file is.
Switching models relabels the library on the next scans.

**YOLOX-s** is published as ONNX by its authors:

```bash
mkdir -p ~/homecloud-models && cd ~/homecloud-models
curl -LO https://github.com/Megvii-BaseDetection/YOLOX/releases/download/0.1.1rc0/yolox_s.onnx
sha256sum yolox_s.onnx
# c5c2d13e59ae883e6af3b45daea64af4833a4951c92d116ec270d9ddbe998063
```

**D-FINE** is exported once from the official weights, on any machine with
Python. It's reproducible, so your file's checksum will match:

```bash
python3 -m venv .venv && . .venv/bin/activate
pip install --index-url https://download.pytorch.org/whl/cpu torch==2.15.0
pip install transformers==5.25.0 onnx onnxscript
python3 scripts/export-object-model.py n   # dfine_n_coco.onnx  eba1cdfa…46434f
python3 scripts/export-object-model.py s   # dfine_s_coco.onnx  a0ce6d87…feca5ab
```

Don't use the onnx-community conversion of D-FINE-N found online. It predates
a fix to the upstream weights and finds almost nothing.

## Install ONNX Runtime

Any release from 1.20 on works. Either take the release archive from
<https://github.com/microsoft/onnxruntime/releases> (`onnxruntime-linux-x64-<version>.tgz`,
library in `lib/`), or use the copy inside the Python package:

```bash
pip download onnxruntime --no-deps -d /tmp/ort && cd /tmp/ort && unzip -o onnxruntime-*.whl
ls onnxruntime/capi/libonnxruntime.so.*
```

To use an older NVIDIA card later, pin a release built against CUDA 12 (1.26 or
earlier). This release is processor-only.

## Turn it on

In `.env`, with absolute paths (`~` and `$HOME` are not expanded there):

```bash
HOMECLOUD_OBJECT_MODEL=/home/you/homecloud-models/yolox_s.onnx
HOMECLOUD_ONNXRUNTIME=/home/you/homecloud-models/libonnxruntime.so.1.26.0
```

With Docker, put the file in a `models` folder next to `compose.yml` and set
`HOMECLOUD_OBJECT_MODEL=/models/<file>` instead. ONNX Runtime is already there.

Restart the API. It logs `photo understanding enabled` with the model's name
and kind, or says why not. As owner, choose **Also recognise what is in
photos** in Settings, Private AI. That page shows which model is in use. Each scan
then labels photos newest first, for up to ten minutes, using half the
processor so uploads and previews stay quick.

To compare models on your own hardware, run:

```bash
cargo run --release -p homecloud-ai --example object_benchmark -- <model.onnx> <manifest.tsv> <images/> [libonnxruntime.so]
```
