//! What a remote model's answer is allowed to become.
//!
//! The model's reply is untrusted input like any other: it can be
//! malformed, overlong, or try to smuggle something in. It is turned into
//! a small closed set of search filters here, and anything that does not
//! fit is dropped rather than passed on. Nothing a model says reaches SQL
//! or the filesystem except through these fields.

use serde::Deserialize;
use time::{Date, Month};

/// Longest set of search words kept from an answer.
pub const MAX_WORDS_CHARS: usize = 100;

/// Longest question HomeCloud will send. A sentence, not a document: the
/// feature is for asking, and a cap keeps someone from pasting a file's
/// contents into a box that sends it elsewhere.
pub const MAX_QUESTION_CHARS: usize = 300;

/// What sort of file the question is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum KindFilter {
    #[default]
    Any,
    Photos,
    Videos,
    Documents,
}

impl KindFilter {
    fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "photos" | "photo" | "images" | "pictures" => Self::Photos,
            "videos" | "video" => Self::Videos,
            "documents" | "document" | "docs" => Self::Documents,
            _ => Self::Any,
        }
    }
}

/// A question turned into filters HomeCloud runs itself, on its own
/// catalogue. This is the only thing the remote model contributes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Interpretation {
    /// Words to match against names, document text and photo labels.
    /// Empty when the question is only about when or what kind.
    pub words: String,
    pub kind: KindFilter,
    /// First day included, by when a photo was taken or a file changed.
    pub from: Option<Date>,
    /// Last day included.
    pub to: Option<Date>,
}

impl Interpretation {
    /// The question itself as search words: what a search without the
    /// model would have done. Used when an answer carries nothing usable.
    pub fn plain(question: &str) -> Self {
        Self {
            words: clean_words(question),
            kind: KindFilter::Any,
            from: None,
            to: None,
        }
    }

    /// Whether this narrows anything at all.
    pub fn is_empty(&self) -> bool {
        self.words.is_empty()
            && self.kind == KindFilter::Any
            && self.from.is_none()
            && self.to.is_none()
    }
}

/// The JSON shape both providers are asked for. Every field is optional
/// here so a partial answer still yields what it got right.
#[derive(Debug, Deserialize)]
struct Answer {
    #[serde(default)]
    words: Option<String>,
    #[serde(default)]
    kind: Option<String>,
    #[serde(default)]
    from: Option<String>,
    #[serde(default)]
    to: Option<String>,
}

/// Reads a model's reply. `None` when it is not the JSON asked for.
///
/// Models sometimes wrap JSON in a code fence even when told not to, so
/// the outermost `{...}` is taken rather than the reply verbatim.
pub fn parse_answer(reply: &str, question: &str) -> Option<Interpretation> {
    let start = reply.find('{')?;
    let end = reply.rfind('}')?;
    if end < start {
        return None;
    }
    let answer: Answer = serde_json::from_str(&reply[start..=end]).ok()?;

    let mut from = answer.from.as_deref().and_then(parse_date);
    let mut to = answer.to.as_deref().and_then(parse_date);
    if let (Some(first), Some(last)) = (from, to) {
        if first > last {
            (from, to) = (Some(last), Some(first));
        }
    }

    let interpretation = Interpretation {
        words: answer.words.as_deref().map(clean_words).unwrap_or_default(),
        kind: answer
            .kind
            .as_deref()
            .map(KindFilter::parse)
            .unwrap_or_default(),
        from,
        to,
    };

    // An answer that narrows nothing would list the whole library, which
    // is not what anybody asked. Fall back to searching the words typed.
    Some(if interpretation.is_empty() {
        Interpretation::plain(question)
    } else {
        interpretation
    })
}

/// `YYYY-MM-DD`, and nothing looser.
fn parse_date(raw: &str) -> Option<Date> {
    let mut parts = raw.trim().splitn(3, '-');
    let year: i32 = parts.next()?.parse().ok()?;
    let month: u8 = parts.next()?.parse().ok()?;
    let day: u8 = parts.next()?.parse().ok()?;
    if !(1900..=2200).contains(&year) {
        return None;
    }
    Date::from_calendar_date(year, Month::try_from(month).ok()?, day).ok()
}

/// Letters, digits, spaces and a little punctuation, capped. Search
/// binds these as a parameter regardless; this keeps the interface from
/// showing anything strange as "what we understood".
fn clean_words(raw: &str) -> String {
    let kept: String = raw
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, '\'' | '-' | '.' | '_') {
                c
            } else {
                ' '
            }
        })
        .collect();
    let mut words = kept.split_whitespace().collect::<Vec<_>>().join(" ");
    if words.chars().count() > MAX_WORDS_CHARS {
        words = words.chars().take(MAX_WORDS_CHARS).collect();
        words = words.trim_end().to_owned();
    }
    words
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::date;

    const Q: &str = "photos of the dog at the beach last summer";

    #[test]
    fn a_full_answer_becomes_filters() {
        let parsed = parse_answer(
            r#"{"words":"dog beach","kind":"photos","from":"2026-06-01","to":"2026-08-31"}"#,
            Q,
        )
        .expect("valid");
        assert_eq!(parsed.words, "dog beach");
        assert_eq!(parsed.kind, KindFilter::Photos);
        assert_eq!(parsed.from, Some(date!(2026 - 06 - 01)));
        assert_eq!(parsed.to, Some(date!(2026 - 08 - 31)));
    }

    #[test]
    fn a_fenced_answer_is_still_read() {
        let parsed = parse_answer(
            "```json\n{\"words\":\"tax\",\"kind\":\"documents\"}\n```",
            Q,
        )
        .expect("valid");
        assert_eq!(parsed.words, "tax");
        assert_eq!(parsed.kind, KindFilter::Documents);
    }

    #[test]
    fn something_that_is_not_json_is_refused() {
        assert_eq!(parse_answer("I can't help with that.", Q), None);
        assert_eq!(parse_answer("} nope {", Q), None);
    }

    #[test]
    fn unknown_kinds_and_bad_dates_are_dropped_not_trusted() {
        let parsed = parse_answer(
            r#"{"words":"cat","kind":"executables","from":"last week","to":"2026-02-30"}"#,
            Q,
        )
        .expect("valid json");
        assert_eq!(parsed.kind, KindFilter::Any);
        assert_eq!(parsed.from, None);
        assert_eq!(parsed.to, None);
    }

    #[test]
    fn dates_the_wrong_way_round_are_swapped() {
        let parsed = parse_answer(
            r#"{"kind":"photos","from":"2025-12-31","to":"2025-01-01"}"#,
            Q,
        )
        .unwrap();
        assert_eq!(parsed.from, Some(date!(2025 - 01 - 01)));
        assert_eq!(parsed.to, Some(date!(2025 - 12 - 31)));
    }

    #[test]
    fn words_are_cleaned_and_capped() {
        let long = "x".repeat(500);
        let parsed = parse_answer(
            &format!(r#"{{"words":"dog'; DROP TABLE items; -- <b>{long}</b>"}}"#),
            Q,
        )
        .unwrap();
        assert!(
            parsed.words.starts_with("dog' DROP TABLE items -- b x"),
            "{}",
            parsed.words
        );
        assert!(!parsed.words.contains(';') && !parsed.words.contains('<'));
        assert!(parsed.words.chars().count() <= MAX_WORDS_CHARS);
    }

    #[test]
    fn an_answer_that_narrows_nothing_searches_the_question() {
        let parsed = parse_answer(r#"{"words":"","kind":"any","from":null,"to":null}"#, Q).unwrap();
        assert_eq!(parsed, Interpretation::plain(Q));
        assert_eq!(parsed.words, "photos of the dog at the beach last summer");
    }

    #[test]
    fn a_question_only_about_time_keeps_no_words() {
        let parsed = parse_answer(
            r#"{"words":"","kind":"videos","from":"2024-12-24","to":"2024-12-26"}"#,
            Q,
        )
        .unwrap();
        assert_eq!(parsed.words, "");
        assert_eq!(parsed.kind, KindFilter::Videos);
    }
}
