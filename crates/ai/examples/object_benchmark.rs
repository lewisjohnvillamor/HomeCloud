//! Measures an object model the way HomeCloud uses it: which things are in
//! each photograph, not where.
//!
//! ```text
//! cargo run --release -p homecloud-ai --example object_benchmark -- \
//!     <model.onnx> <manifest.tsv> <image dir> [libonnxruntime.so]
//! ```
//!
//! The manifest has one photograph per line: file name, the classes clearly
//! visible in it (comma-separated indices into the 80 COCO classes, objects
//! of at least 32×32 pixels), and every class present at any size. A label
//! counts as right when its class is present at all, and recall is measured
//! against the clearly visible ones — a search for "cup" means a cup someone
//! can see. ADR 0006 has the numbers this produced and how the manifest was
//! drawn from COCO val2017.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use homecloud_ai::objects::ObjectDetector;

fn classes(field: &str) -> BTreeSet<usize> {
    field
        .split(',')
        .filter(|value| !value.is_empty())
        .filter_map(|value| value.parse().ok())
        .collect()
}

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let [model, manifest, images, rest @ ..] = arguments.as_slice() else {
        eprintln!(
            "usage: object_benchmark <model.onnx> <manifest.tsv> <image dir> [libonnxruntime.so]"
        );
        std::process::exit(2);
    };
    let runtime = rest.first().map(PathBuf::from);

    let detector = ObjectDetector::load(runtime.as_deref(), Path::new(model))
        .expect("the model and runtime load");
    let manifest = std::fs::read_to_string(manifest).expect("the manifest is readable");

    let (mut right, mut wrong, mut found, mut visible) = (0, 0, 0, 0);
    let mut spent = Duration::ZERO;
    let mut photos = 0;

    for line in manifest.lines().filter(|line| !line.trim().is_empty()) {
        let mut fields = line.split('\t');
        let (Some(file), Some(clear), Some(present)) =
            (fields.next(), fields.next(), fields.next())
        else {
            continue;
        };
        let (clear, present) = (classes(clear), classes(present));

        let bytes =
            std::fs::read(Path::new(images).join(file)).expect("the photograph is readable");
        let started = Instant::now();
        let pixels =
            homecloud_media::decode_for_analysis(&bytes, homecloud_ai::objects::INPUT_SIZE)
                .expect("the photograph decodes");
        let labels = detector.recognise(&pixels).expect("recognition runs");
        spent += started.elapsed();
        photos += 1;

        let predicted: BTreeSet<usize> = labels.iter().map(|label| label.class).collect();
        right += predicted.intersection(&present).count();
        wrong += predicted.difference(&present).count();
        found += predicted.intersection(&clear).count();
        visible += clear.len();
    }

    let precision = right as f64 / (right + wrong).max(1) as f64;
    let recall = found as f64 / visible.max(1) as f64;
    println!(
        "{} ({}): {photos} photographs, {:.0} ms each, precision {precision:.3}, recall {recall:.3}, {wrong} wrong labels",
        detector.model(),
        detector.family().name(),
        spent.as_secs_f64() * 1000.0 / photos.max(1) as f64,
    );
}
