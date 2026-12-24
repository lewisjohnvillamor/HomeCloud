//! Searching.
//!
//! One query ranks name matches, content matches and recognised objects
//! together, because a person looking for "invoice" does not care whether
//! the word is in the file name or on page two — and a person looking for
//! "dog" does not care whether anyone typed the word at all.

use homecloud_domain::identity::{ItemId, LibraryId};
use sqlx::{PgPool, Row};

use crate::index::IndexError;

/// Where a result matched.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MatchKind {
    Name,
    Content,
    /// Both, which is a strong signal and ranks first.
    NameAndContent,
    /// Only something a model recognised in the picture. Reported apart
    /// so the interface can present it as an inference, not a fact.
    Objects,
    /// No words were given; the item is here because it fits the kind
    /// and dates asked for.
    Filters,
}

/// One search result: the item, plus why it matched.
#[derive(Debug, Clone)]
pub struct Hit {
    pub item: ItemId,
    pub kind: MatchKind,
    /// A short passage around the match, for content hits.
    pub snippet: Option<String>,
    /// What was recognised in the picture, when that is why it matched.
    pub objects: Vec<String>,
}

/// Longest result set a caller can ask for.
pub const MAX_RESULTS: i64 = 200;

/// Searches names, document text, and what was recognised in photographs.
///
/// The query is a user-supplied string, bound as a parameter and handed
/// to `websearch_to_tsquery`, which accepts anything a person might type
/// — including quotes, `or`, and punctuation — without failing.
pub async fn search(
    pool: &PgPool,
    library: LibraryId,
    query: &str,
    limit: i64,
) -> Result<Vec<Hit>, IndexError> {
    search_filtered(pool, library, query, &Filters::default(), limit).await
}

/// What sort of file a filtered search is limited to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KindFilter {
    Photos,
    Videos,
    /// Files that are neither pictures, video nor audio.
    Documents,
}

impl KindFilter {
    fn as_str(self) -> &'static str {
        match self {
            Self::Photos => "photos",
            Self::Videos => "videos",
            Self::Documents => "documents",
        }
    }
}

/// Narrowing beyond the words, for a question such as "videos from last
/// Christmas". Dates compare against when a photo was taken, falling back
/// to when the file last changed, like the Photos timeline.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Filters {
    pub kind: Option<KindFilter>,
    /// Included.
    pub from: Option<time::OffsetDateTime>,
    /// Excluded.
    pub until: Option<time::OffsetDateTime>,
}

impl Filters {
    fn is_empty(&self) -> bool {
        self.kind.is_none() && self.from.is_none() && self.until.is_none()
    }
}

/// [`search`], narrowed by kind and date.
///
/// With filters, the words may be empty: "photos from June" has none, and
/// lists what matches the filters, newest first. With neither words nor
/// filters there is nothing to search for and nothing is returned, rather
/// than the whole library.
pub async fn search_filtered(
    pool: &PgPool,
    library: LibraryId,
    query: &str,
    filters: &Filters,
    limit: i64,
) -> Result<Vec<Hit>, IndexError> {
    let limit = limit.clamp(1, MAX_RESULTS);
    let query = query.trim();
    if query.is_empty() && filters.is_empty() {
        return Ok(Vec::new());
    }

    // A name matches when it contains the words as typed: `strpos`, not
    // `ILIKE '%' || $2 || '%'`, under which "_" matched every name and
    // "100%" anything containing "100".
    let rows = sqlx::query(
        "WITH q AS (SELECT websearch_to_tsquery('simple', $2) AS tsquery)
         SELECT
             i.id,
             ($2 <> '' AND (strpos(lower(i.name), lower($2)) > 0
                 OR to_tsvector('simple', replace(i.name, '.', ' ')) @@ q.tsquery)) AS name_match,
             (t.search_vector @@ q.tsquery) AS content_match,
             CASE
                 WHEN t.search_vector @@ q.tsquery
                 THEN ts_headline('simple', t.content, q.tsquery,
                                  'MaxWords=28, MinWords=10, MaxFragments=1, StartSel=<<, StopSel=>>')
                 ELSE NULL
             END AS snippet,
             ts_rank(coalesce(t.search_vector, ''::tsvector), q.tsquery) AS content_rank,
             CASE WHEN o.search_vector @@ q.tsquery THEN o.labels END AS objects
         FROM items i
         CROSS JOIN q
         LEFT JOIN item_text t ON t.item_id = i.id
         LEFT JOIN item_objects o ON o.item_id = i.id
         WHERE i.library_id = $1
           AND i.trashed_at IS NULL
           AND i.missing_since IS NULL
           AND (
             $2 = ''
             OR strpos(lower(i.name), lower($2)) > 0
             OR to_tsvector('simple', replace(i.name, '.', ' ')) @@ q.tsquery
             OR t.search_vector @@ q.tsquery
             OR o.search_vector @@ q.tsquery
           )
           AND ($4::text IS NULL OR i.kind = 'file')
           AND ($4::text IS NULL
                OR ($4 = 'photos' AND i.content_type LIKE 'image/%')
                OR ($4 = 'videos' AND i.content_type LIKE 'video/%')
                OR ($4 = 'documents'
                    AND i.content_type IS NOT NULL
                    AND i.content_type NOT LIKE 'image/%'
                    AND i.content_type NOT LIKE 'video/%'
                    AND i.content_type NOT LIKE 'audio/%'))
           AND ($5::timestamptz IS NULL OR COALESCE(i.taken_at, i.modified_at) >= $5)
           AND ($6::timestamptz IS NULL OR COALESCE(i.taken_at, i.modified_at) < $6)
         ORDER BY
             -- With no words to rank by, newest first, like the timeline.
             CASE WHEN $2 = '' THEN COALESCE(i.taken_at, i.modified_at) END DESC NULLS LAST,
             (strpos(lower(i.name), lower($2)) > 0) DESC,
             content_rank DESC,
             -- Something in the picture ranks below words in the file:
             -- a document that mentions a dog was written about one; a
             -- recognised dog is the model's opinion.
             (o.search_vector @@ q.tsquery) DESC NULLS LAST,
             (i.kind = 'folder') DESC,
             lower(i.name)
         LIMIT $3",
    )
    .bind(library.as_uuid())
    .bind(query)
    .bind(limit)
    .bind(filters.kind.map(KindFilter::as_str))
    .bind(filters.from)
    .bind(filters.until)
    .fetch_all(pool)
    .await?;

    rows.iter()
        .map(|row| {
            let name_match: bool = row
                .try_get::<Option<bool>, _>("name_match")?
                .unwrap_or(false);
            let content_match: bool = row
                .try_get::<Option<bool>, _>("content_match")?
                .unwrap_or(false);

            let objects: Option<Vec<String>> = row.try_get("objects")?;

            Ok(Hit {
                item: ItemId::from_uuid(row.try_get("id")?),
                kind: match (name_match, content_match, objects.is_some()) {
                    _ if query.is_empty() => MatchKind::Filters,
                    (true, true, _) => MatchKind::NameAndContent,
                    (false, true, _) => MatchKind::Content,
                    (false, false, true) => MatchKind::Objects,
                    _ => MatchKind::Name,
                },
                snippet: row.try_get("snippet")?,
                objects: objects.unwrap_or_default(),
            })
        })
        .collect()
}
