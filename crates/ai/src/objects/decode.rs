//! Turning a picture into the model's input, and the model's output into
//! labels.
//!
//! Two families of model are understood, because the cheapest and the
//! most accurate choice on a processor are different models (ADR 0006):
//! YOLOX, and DETR-style detectors such as D-FINE. They want their
//! pictures prepared differently and score differently, so each family
//! carries its own preparation, decoding and threshold.
//!
//! Pure functions, so every rule here is tested without a model or a
//! runtime installed.

use image::imageops::{self, FilterType};
use image::RgbImage;

use super::classes::CLASSES;

/// Side of the square the model was exported for.
pub const INPUT_SIZE: u32 = 640;

/// The grey YOLOX pads with during training. Padding with anything else
/// is a small distribution shift the model never saw.
const PAD_VALUE: f32 = 114.0;

/// Values per YOLOX output row: four box coordinates, objectness, then
/// one score per class.
const YOLOX_ROW: usize = 5 + CLASSES.len();

/// Values per DETR output row: one logit per class, nothing else.
const DETR_ROW: usize = CLASSES.len();

/// The least confidence a YOLOX label needs to be kept.
///
/// High on purpose. A missed label costs a search that finds a little
/// less; a wrong one puts a stranger's photograph of a sofa into a search
/// for "dog", and that is what erodes trust in the whole feature.
pub const YOLOX_MIN_CONFIDENCE: f32 = 0.5;

/// The same bar for a DETR-style model, whose scores run higher for the
/// same certainty. Chosen on 300 COCO validation photographs so its
/// precision matches or beats YOLOX at 0.5 (about 93% of labels right):
/// at 0.5, D-FINE was wrong three times as often.
pub const DETR_MIN_CONFIDENCE: f32 = 0.65;

/// Which kind of model a file holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Family {
    /// YOLOX: letterboxed BGR in, rows of objectness and class scores out.
    Yolox,
    /// DETR-style (D-FINE, RT-DETR): stretched RGB in, class logits per
    /// query out.
    Detr,
}

impl Family {
    /// Tells the families apart by the width of what the model returns,
    /// which is fixed by the architecture: 85 for YOLOX on COCO, 80 for a
    /// DETR head. Anything else is a model this code does not understand,
    /// and is refused rather than misread.
    pub fn from_output_shape(shape: &[i64]) -> Result<Self, UnexpectedOutput> {
        match shape.last().copied() {
            Some(width) if width == YOLOX_ROW as i64 => Ok(Self::Yolox),
            Some(width) if width == DETR_ROW as i64 => Ok(Self::Detr),
            _ => Err(UnexpectedOutput),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Yolox => "yolox",
            Self::Detr => "detr",
        }
    }

    /// The picture laid out as this family was trained to see it.
    pub fn prepare(self, image: &RgbImage) -> Vec<f32> {
        match self {
            Self::Yolox => letterbox(image),
            Self::Detr => stretch(image),
        }
    }

    /// The things in a picture, most confident first.
    pub fn labels(self, output: &[f32]) -> Result<Vec<Label>, UnexpectedOutput> {
        match self {
            Self::Yolox => yolox_labels(output),
            Self::Detr => detr_labels(output),
        }
    }

    pub fn min_confidence(self) -> f32 {
        match self {
            Self::Yolox => YOLOX_MIN_CONFIDENCE,
            Self::Detr => DETR_MIN_CONFIDENCE,
        }
    }
}

/// Most labels kept for one picture. A busy street scene can contain
/// dozens of things; past this many the rest are noise for search.
pub const MAX_LABELS: usize = 12;

/// Something recognised in a picture.
#[derive(Debug, Clone, PartialEq)]
pub struct Label {
    /// Index into [`CLASSES`].
    pub class: usize,
    /// The model's confidence, 0 to 1.
    pub confidence: f32,
}

impl Label {
    pub fn name(&self) -> &'static str {
        CLASSES[self.class].name
    }
}

/// Lays a picture out the way YOLOX was trained to see it.
///
/// Scaled to fit 640×640 without changing its shape, anchored top-left,
/// the rest filled with grey; then planar BGR as unnormalised floats —
/// the preprocessing the published YOLOX models expect, which is not the
/// ImageNet normalisation most vision models use.
pub fn letterbox(image: &RgbImage) -> Vec<f32> {
    let side = INPUT_SIZE as usize;
    let plane = side * side;
    let mut input = vec![PAD_VALUE; 3 * plane];

    let (width, height) = image.dimensions();
    if width == 0 || height == 0 {
        return input;
    }

    let scale = f64::from(INPUT_SIZE) / f64::from(width.max(height));
    // At least one pixel, so a 1×4000 strip does not vanish entirely.
    let scaled_width = ((f64::from(width) * scale).round() as u32).clamp(1, INPUT_SIZE);
    let scaled_height = ((f64::from(height) * scale).round() as u32).clamp(1, INPUT_SIZE);

    // Triangle is bilinear, matching the OpenCV resize the model was
    // trained behind. Lanczos would be sharper and slower for no gain.
    let resized = if (scaled_width, scaled_height) == (width, height) {
        image.clone()
    } else {
        imageops::resize(image, scaled_width, scaled_height, FilterType::Triangle)
    };

    for (x, y, pixel) in resized.enumerate_pixels() {
        let offset = y as usize * side + x as usize;
        let [red, green, blue] = pixel.0;
        input[offset] = f32::from(blue);
        input[plane + offset] = f32::from(green);
        input[2 * plane + offset] = f32::from(red);
    }

    input
}

/// Lays a picture out the way DETR-style models were trained to see it:
/// stretched to 640×640 regardless of its shape, planar RGB, scaled to
/// 0..1, with no mean or deviation applied (the published D-FINE
/// preprocessing; stretching costs it nothing it did not train on).
pub fn stretch(image: &RgbImage) -> Vec<f32> {
    let side = INPUT_SIZE as usize;
    let plane = side * side;
    let mut input = vec![0.0; 3 * plane];

    if image.width() == 0 || image.height() == 0 {
        return input;
    }

    let resized = if image.dimensions() == (INPUT_SIZE, INPUT_SIZE) {
        image.clone()
    } else {
        imageops::resize(image, INPUT_SIZE, INPUT_SIZE, FilterType::Triangle)
    };

    for (x, y, pixel) in resized.enumerate_pixels() {
        let offset = y as usize * side + x as usize;
        let [red, green, blue] = pixel.0;
        input[offset] = f32::from(red) / 255.0;
        input[plane + offset] = f32::from(green) / 255.0;
        input[2 * plane + offset] = f32::from(blue) / 255.0;
    }

    input
}

/// Why model output could not be read.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("the model returned output of an unexpected shape")]
pub struct UnexpectedOutput;

/// YOLOX: the things in a picture, most confident first.
///
/// For each class, the best score over every candidate the model
/// proposed. Where things are is never kept — search only needs what is
/// there — so there is no box decoding and no overlap suppression: two
/// overlapping boxes around one dog and two dogs both answer "dog".
///
/// `output` is the model's single output, flattened: rows of
/// `[x, y, w, h, objectness, class scores…]`, with objectness and class
/// scores already passed through a sigmoid by the exported model.
pub fn yolox_labels(output: &[f32]) -> Result<Vec<Label>, UnexpectedOutput> {
    if output.is_empty() || !output.len().is_multiple_of(YOLOX_ROW) {
        return Err(UnexpectedOutput);
    }

    let mut best = [0.0_f32; CLASSES.len()];

    for row in output.chunks_exact(YOLOX_ROW) {
        let objectness = row[4];
        // Most rows are background. Skipping them early is most of the
        // work this function does not do.
        if objectness.is_nan() || objectness < YOLOX_MIN_CONFIDENCE {
            continue;
        }

        for (class, score) in row[5..].iter().enumerate() {
            let confidence = objectness * score;
            if confidence > best[class] {
                best[class] = confidence;
            }
        }
    }

    Ok(strongest(&best, YOLOX_MIN_CONFIDENCE))
}

/// DETR-style: the things in a picture, most confident first.
///
/// Each of the model's queries is a candidate with one raw score (a
/// logit) per class; a sigmoid turns it into a confidence. As for YOLOX,
/// only the best confidence per class is kept. A DETR head already
/// answers one query per object, so there was never any overlap to
/// suppress.
pub fn detr_labels(output: &[f32]) -> Result<Vec<Label>, UnexpectedOutput> {
    if output.is_empty() || !output.len().is_multiple_of(DETR_ROW) {
        return Err(UnexpectedOutput);
    }

    let mut best = [0.0_f32; CLASSES.len()];

    for row in output.chunks_exact(DETR_ROW) {
        for (class, logit) in row.iter().enumerate() {
            // Not a number stays not a number through the sigmoid and
            // never compares greater, so it is ignored rather than kept.
            let confidence = 1.0 / (1.0 + (-logit).exp());
            if confidence > best[class] {
                best[class] = confidence;
            }
        }
    }

    Ok(strongest(&best, DETR_MIN_CONFIDENCE))
}

/// The classes at or above `threshold`, most confident first, bounded.
fn strongest(best: &[f32; CLASSES.len()], threshold: f32) -> Vec<Label> {
    let mut found: Vec<Label> = best
        .iter()
        .enumerate()
        .filter(|(_, confidence)| **confidence >= threshold)
        .map(|(class, confidence)| Label {
            class,
            confidence: confidence.min(1.0),
        })
        .collect();

    found.sort_by(|a, b| b.confidence.total_cmp(&a.confidence));
    found.truncate(MAX_LABELS);

    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgb;

    fn row(objectness: f32, class: usize, score: f32) -> Vec<f32> {
        let mut row = vec![0.0; YOLOX_ROW];
        row[4] = objectness;
        row[5 + class] = score;
        row
    }

    fn output(rows: &[Vec<f32>]) -> Vec<f32> {
        rows.concat()
    }

    const DOG: usize = 16;
    const PERSON: usize = 0;

    #[test]
    fn a_confident_detection_becomes_a_label() {
        let found = yolox_labels(&output(&[row(0.9, DOG, 0.95)])).unwrap();

        assert_eq!(found.len(), 1);
        assert_eq!(found[0].name(), "dog");
        assert!((found[0].confidence - 0.855).abs() < 1e-4);
    }

    #[test]
    fn a_doubtful_detection_is_not_a_label() {
        // Confident something is there, unsure what: 0.9 × 0.5 = 0.45.
        assert!(yolox_labels(&output(&[row(0.9, DOG, 0.5)]))
            .unwrap()
            .is_empty());
        // Sure what it would be, unsure anything is there.
        assert!(yolox_labels(&output(&[row(0.3, DOG, 1.0)]))
            .unwrap()
            .is_empty());
    }

    #[test]
    fn many_boxes_around_one_thing_are_one_label_with_the_best_score() {
        let found = yolox_labels(&output(&[
            row(0.8, DOG, 0.8),
            row(0.95, DOG, 0.9),
            row(0.7, DOG, 0.9),
        ]))
        .unwrap();

        assert_eq!(found.len(), 1);
        assert!((found[0].confidence - 0.855).abs() < 1e-4);
    }

    #[test]
    fn labels_come_most_confident_first() {
        let found = yolox_labels(&output(&[row(0.7, DOG, 0.8), row(0.99, PERSON, 0.99)])).unwrap();

        let names: Vec<_> = found.iter().map(Label::name).collect();
        assert_eq!(names, ["person", "dog"]);
    }

    #[test]
    fn a_crowded_scene_is_bounded() {
        let rows: Vec<_> = (0..CLASSES.len())
            .map(|class| row(1.0, class, 0.9))
            .collect();
        assert_eq!(yolox_labels(&output(&rows)).unwrap().len(), MAX_LABELS);
    }

    #[test]
    fn an_empty_scene_is_an_answer_not_an_error() {
        let background = output(&[row(0.01, DOG, 0.1), row(0.0, PERSON, 0.0)]);
        assert_eq!(yolox_labels(&background), Ok(Vec::new()));
    }

    #[test]
    fn output_of_the_wrong_shape_is_refused_rather_than_misread() {
        // A different model file — say one trained on other classes —
        // must not be read as if its columns meant these.
        assert_eq!(yolox_labels(&[]), Err(UnexpectedOutput));
        assert_eq!(
            yolox_labels(&vec![0.5; YOLOX_ROW + 1]),
            Err(UnexpectedOutput)
        );
    }

    #[test]
    fn not_a_number_is_ignored_rather_than_trusted() {
        let mut broken = row(f32::NAN, DOG, f32::NAN);
        broken.extend(row(0.9, PERSON, f32::NAN));
        assert_eq!(yolox_labels(&broken), Ok(Vec::new()));
    }

    #[test]
    fn the_input_is_three_square_planes() {
        let input = letterbox(&RgbImage::new(32, 32));
        assert_eq!(input.len(), 3 * 640 * 640);
    }

    #[test]
    fn channels_are_blue_green_red_and_unnormalised() {
        let input = letterbox(&RgbImage::from_pixel(8, 8, Rgb([10, 20, 30])));
        let plane = 640 * 640;

        assert_eq!(input[0], 30.0, "blue first");
        assert_eq!(input[plane], 20.0, "then green");
        assert_eq!(input[2 * plane], 10.0, "then red");
    }

    #[test]
    fn a_wide_picture_is_padded_below_not_stretched() {
        // 2:1, so it fills the width and half the height.
        let input = letterbox(&RgbImage::from_pixel(200, 100, Rgb([0, 0, 0])));

        let at = |x: usize, y: usize| input[y * 640 + x];
        assert_eq!(at(639, 0), 0.0, "the picture reaches the right edge");
        assert_eq!(at(0, 319), 0.0, "and half way down");
        assert_eq!(at(0, 321), 114.0, "below it is padding");
        assert_eq!(at(639, 639), 114.0);
    }

    #[test]
    fn a_tall_picture_is_padded_to_the_right() {
        let input = letterbox(&RgbImage::from_pixel(100, 200, Rgb([0, 0, 0])));

        let at = |x: usize, y: usize| input[y * 640 + x];
        assert_eq!(at(0, 639), 0.0);
        assert_eq!(at(321, 0), 114.0);
    }

    #[test]
    fn a_sliver_survives_scaling() {
        let input = letterbox(&RgbImage::from_pixel(1, 4000, Rgb([0, 0, 0])));
        assert_eq!(input[0], 0.0, "at least one column of picture remains");
    }

    #[test]
    fn an_empty_picture_is_all_padding() {
        let input = letterbox(&RgbImage::new(0, 0));
        assert!(input.iter().all(|value| *value == 114.0));
    }

    /// A DETR query: a logit per class, every class far below zero except
    /// the one given.
    fn query(class: usize, logit: f32) -> Vec<f32> {
        let mut row = vec![-10.0; DETR_ROW];
        row[class] = logit;
        row
    }

    /// The logit whose sigmoid is `confidence`.
    fn logit(confidence: f32) -> f32 {
        (confidence / (1.0 - confidence)).ln()
    }

    #[test]
    fn the_family_is_told_by_the_shape_of_what_the_model_returns() {
        assert_eq!(Family::from_output_shape(&[1, 8400, 85]), Ok(Family::Yolox));
        assert_eq!(Family::from_output_shape(&[1, 300, 80]), Ok(Family::Detr));
        // Another dataset's classes, or a box-only output, is refused
        // rather than read as if its columns meant these.
        assert_eq!(
            Family::from_output_shape(&[1, 300, 91]),
            Err(UnexpectedOutput)
        );
        assert_eq!(
            Family::from_output_shape(&[1, 300, 4]),
            Err(UnexpectedOutput)
        );
        assert_eq!(Family::from_output_shape(&[]), Err(UnexpectedOutput));
    }

    #[test]
    fn a_detr_logit_is_turned_into_a_confidence() {
        let found = detr_labels(&output(&[query(DOG, logit(0.9))])).unwrap();

        assert_eq!(found.len(), 1);
        assert_eq!(found[0].name(), "dog");
        assert!((found[0].confidence - 0.9).abs() < 1e-4);
    }

    #[test]
    fn a_detr_model_must_be_surer_than_yolox_to_be_believed() {
        // 0.6 would pass for YOLOX; a DETR score that high was wrong one
        // time in ten on COCO.
        assert!(detr_labels(&query(DOG, logit(0.6))).unwrap().is_empty());
        assert_eq!(detr_labels(&query(DOG, logit(0.7))).unwrap().len(), 1);
        assert_eq!(Family::Detr.min_confidence(), DETR_MIN_CONFIDENCE);
        assert_eq!(Family::Yolox.min_confidence(), YOLOX_MIN_CONFIDENCE);
    }

    #[test]
    fn many_queries_for_one_thing_are_one_detr_label() {
        let found = detr_labels(&output(&[
            query(DOG, logit(0.7)),
            query(DOG, logit(0.95)),
            query(PERSON, logit(0.8)),
        ]))
        .unwrap();

        let names: Vec<_> = found.iter().map(Label::name).collect();
        assert_eq!(names, ["dog", "person"]);
        assert!((found[0].confidence - 0.95).abs() < 1e-4);
    }

    #[test]
    fn detr_output_of_the_wrong_shape_or_value_is_not_trusted() {
        assert_eq!(detr_labels(&[]), Err(UnexpectedOutput));
        assert_eq!(detr_labels(&vec![0.0; DETR_ROW + 1]), Err(UnexpectedOutput));
        assert_eq!(detr_labels(&query(DOG, f32::NAN)), Ok(Vec::new()));
        // A huge logit saturates at certainty rather than overflowing.
        assert_eq!(detr_labels(&query(DOG, 1e6)).unwrap()[0].confidence, 1.0);
    }

    #[test]
    fn a_detr_picture_is_stretched_rgb_scaled_to_one() {
        let input = stretch(&RgbImage::from_pixel(200, 100, Rgb([255, 0, 51])));
        let plane = 640 * 640;

        assert_eq!(input.len(), 3 * plane);
        // Stretched, so the bottom-right corner is picture, not padding.
        assert_eq!(input[plane - 1], 1.0, "red first, scaled to 1");
        assert_eq!(input[2 * plane - 1], 0.0, "then green");
        assert!((input[3 * plane - 1] - 0.2).abs() < 1e-6, "then blue");
    }

    #[test]
    fn each_family_prepares_its_own_way() {
        let image = RgbImage::from_pixel(8, 8, Rgb([10, 20, 30]));
        assert_eq!(Family::Yolox.prepare(&image)[0], 30.0);
        assert!((Family::Detr.prepare(&image)[0] - 10.0 / 255.0).abs() < 1e-6);
        assert!(stretch(&RgbImage::new(0, 0))
            .iter()
            .all(|value| *value == 0.0));
    }
}
