//! Library-scoped routes: listing, browsing, scanning, and search.

use axum::extract::{Path, Query, State};
use axum::Json;
use homecloud_catalog::reach;
use homecloud_catalog::repository::{self, CatalogError};
use homecloud_catalog::scan;
use homecloud_catalog::Item;
use homecloud_catalog::Reach;
use homecloud_domain::identity::{ItemId, LibraryId, UserId};
use homecloud_domain::library::LibraryRole;
use homecloud_storage::{FilesystemStorage, LibraryPath};
use serde::{Deserialize, Serialize};

use crate::app::AppState;
use crate::auth::CurrentUser;
use crate::error::ApiError;
use crate::view::{self, ItemView, SearchResultView};

/// Largest page a client may ask for. Bounds the work one request can
/// cause regardless of what the client sends.
const MAX_PAGE_SIZE: i64 = 500;

/// Duplicate groups returned at once. The list is for reclaiming space,
/// and nobody works through more than this in one sitting.
const MAX_DUPLICATE_GROUPS: i64 = 200;

/// Located photographs considered when looking for trips. Bounded so a
/// huge library does not turn the home screen into a long query.
const MAX_TRIP_SOURCE_ITEMS: i64 = 5_000;

/// Trips offered at once. More than a few and it stops being a memory
/// and becomes a list.
const MAX_TRIPS: usize = 4;

/// Longest memory key accepted, so one cannot become a payload.
const MAX_MEMORY_KEY: usize = 128;
const DEFAULT_PAGE_SIZE: i64 = 200;

#[derive(Debug, Serialize)]
pub struct LibraryView {
    pub id: String,
    pub name: String,
    pub role: String,
    /// Where it is on the server. Not told to someone who can see only
    /// some of it.
    pub root_path: Option<String>,
    /// False for someone who can see only some of its folders.
    pub whole: bool,
}

/// `GET /api/v1/libraries`
pub async fn list(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
) -> Result<Json<Vec<LibraryView>>, ApiError> {
    let libraries = repository::libraries_for_user(state.db(), user)
        .await
        .map_err(catalog_error)?;

    Ok(Json(
        libraries
            .into_iter()
            .map(|library| LibraryView {
                id: library.id.to_string(),
                name: library.name,
                role: library.role,
                root_path: library.root_path.filter(|_| library.whole),
                whole: library.whole,
            })
            .collect(),
    ))
}

#[derive(Debug, Deserialize)]
pub struct BrowseQuery {
    /// Library-relative folder path. Absent or empty means the root.
    #[serde(default)]
    pub path: String,
}

#[derive(Debug, Serialize)]
pub struct BrowseResponse {
    /// The folder being listed; absent for the library root.
    pub folder: Option<ItemView>,
    /// Ancestors from the root down to the folder, for a breadcrumb.
    pub breadcrumb: Vec<Breadcrumb>,
    pub items: Vec<ItemView>,
    /// Whether what is in this folder is the caller's to change. False in
    /// a folder they only pass through to reach one of theirs.
    pub can_change: bool,
}

#[derive(Debug, Serialize)]
pub struct Breadcrumb {
    pub name: String,
    pub path: String,
}

/// `GET /api/v1/libraries/{library}/browse?path=...`
///
/// Browsing by path is what a file UI actually needs; items are still
/// addressed by id everywhere else.
pub async fn browse(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Path(library): Path<String>,
    Query(query): Query<BrowseQuery>,
) -> Result<Json<BrowseResponse>, ApiError> {
    let library = parse_library(&library)?;
    let access = authorize(&state, user, library).await?;

    let path = LibraryPath::parse(&query.path)
        .map_err(|error| ApiError::bad_request(error.to_string()))?;
    if !access.reach.shows(&path) {
        return Err(ApiError::not_found());
    }

    let folder = if path.is_root() {
        None
    } else {
        Some(
            repository::item_at_path(state.db(), library, &path)
                .await
                .map_err(catalog_error)?,
        )
    };

    let mut children =
        repository::children(state.db(), library, folder.as_ref().map(|item| item.id))
            .await
            .map_err(catalog_error)?;
    // On the way to one of someone's folders, only the way there is shown.
    children.retain(|item| access.reach.shows(&item.path));

    Ok(Json(BrowseResponse {
        folder: folder.as_ref().map(ItemView::from),
        breadcrumb: breadcrumb_for(&path),
        items: view::items(&children),
        can_change: access.role.can_change() && access.reach.covers_all_in(&path),
    }))
}

#[derive(Debug, Deserialize)]
pub struct PageQuery {
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

impl PageQuery {
    fn limit(&self) -> i64 {
        self.limit
            .unwrap_or(DEFAULT_PAGE_SIZE)
            .clamp(1, MAX_PAGE_SIZE)
    }

    fn offset(&self) -> i64 {
        self.offset.unwrap_or(0).max(0)
    }
}

/// `GET /api/v1/libraries/{library}/photos`
pub async fn photos(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Path(library): Path<String>,
    Query(page): Query<PageQuery>,
) -> Result<Json<Vec<ItemView>>, ApiError> {
    let library = parse_library(&library)?;
    let access = authorize(&state, user, library).await?;

    let items = repository::visual_media(
        state.db(),
        library,
        &access.reach,
        page.limit(),
        page.offset(),
    )
    .await
    .map_err(catalog_error)?;

    Ok(Json(view::items(&items)))
}

#[derive(Debug, Deserialize)]
pub struct SearchQuery {
    pub q: String,
    pub limit: Option<i64>,
}

#[derive(Debug, Deserialize)]
pub struct TodayQuery {
    /// The date where the person is, as `YYYY-MM-DD`.
    pub today: Option<String>,
}

/// The day it is for whoever is asking.
///
/// Cameras write the date on their own clock, so "on this day" means the
/// person's day. The server's was used before: in Auckland it showed
/// yesterday until noon. Anything that is not today somewhere in the
/// world is ignored.
pub(crate) fn today(claimed: Option<&str>) -> time::OffsetDateTime {
    let now = time::OffsetDateTime::now_utc();
    let format = time::macros::format_description!("[year]-[month]-[day]");

    claimed
        .and_then(|text| time::Date::parse(text, format).ok())
        .filter(|date| (*date - now.date()).whole_days().abs() <= 1)
        .map_or(now, |date| now.replace_date(date))
}

#[derive(Debug, Serialize)]
pub struct MemoryGroup {
    /// Stable across requests, so hiding one keeps it hidden.
    pub key: String,
    pub title: String,
    pub subtitle: String,
    pub items: Vec<ItemView>,
}

/// `GET /api/v1/libraries/{library}/memories`
///
/// Deterministic collections for the TV and the home screen: what was
/// photographed on this day in earlier years, and what arrived recently.
/// No model is involved, so this works with AI disabled — which is the
/// point.
pub async fn memories(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Path(library): Path<String>,
    Query(query): Query<TodayQuery>,
) -> Result<Json<Vec<MemoryGroup>>, ApiError> {
    let library = parse_library(&library)?;
    let access = authorize(&state, user, library).await?;

    Ok(Json(
        memory_groups(
            &state,
            library,
            &access.reach,
            today(query.today.as_deref()),
        )
        .await?,
    ))
}

/// The memory groups themselves, without an opinion about who is asking.
///
/// A television reaches these through its own capability rather than a
/// session, so the collection logic lives here and each caller proves
/// its own right to the library first.
pub async fn memory_groups(
    state: &AppState,
    library: LibraryId,
    reach: &Reach,
    today: time::OffsetDateTime,
) -> Result<Vec<MemoryGroup>, ApiError> {
    let mut groups = Vec::new();
    let hidden = hidden_keys(state, library).await;

    let on_this_day = repository::on_this_day(state.db(), library, reach, today, DEFAULT_PAGE_SIZE)
        .await
        .map_err(catalog_error)?;
    if !on_this_day.is_empty() {
        let years: Vec<String> = {
            let mut years: Vec<i32> = on_this_day
                .iter()
                // The year it was taken, which is what selected it. The
                // file's own date said "2024" for a 2019 photo copied
                // onto this disk in 2024.
                .filter_map(|item| item.happened_at().map(|value| value.year()))
                .collect();
            years.sort_unstable();
            years.dedup();
            years.iter().rev().map(|year| year.to_string()).collect()
        };

        groups.push(MemoryGroup {
            key: format!("on-this-day-{:02}-{:02}", today.month() as u8, today.day()),
            title: "On this day".to_owned(),
            subtitle: years.join(" · "),
            items: view::items(&on_this_day),
        });
    }

    // Trips: runs of photographs taken away from home, close together in
    // time and place. Deterministic arithmetic over dates and
    // coordinates, so this works with AI switched off — which the
    // memories engine is required to.
    let located = repository::located_media(state.db(), library, reach, MAX_TRIP_SOURCE_ITEMS, 0)
        .await
        .map_err(catalog_error)?;

    for trip in homecloud_catalog::trips::find(&located)
        .into_iter()
        .take(MAX_TRIPS)
    {
        groups.push(MemoryGroup {
            key: trip.key.clone(),
            title: "A trip".to_owned(),
            subtitle: trip_subtitle(&trip),
            items: view::items(&trip.items),
        });
    }

    let recent = repository::visual_media(state.db(), library, reach, DEFAULT_PAGE_SIZE, 0)
        .await
        .map_err(catalog_error)?;
    if !recent.is_empty() {
        groups.push(MemoryGroup {
            key: "recently-added".to_owned(),
            title: "Recently added".to_owned(),
            subtitle: format!("{} photos", recent.len()),
            items: view::items(&recent),
        });
    }

    // Filtered at the end so hiding one memory never changes which
    // others are produced.
    groups.retain(|group| !hidden.contains(&group.key));

    Ok(groups)
}

/// When a trip was, in words: "3–9 June 2026", or one date if it was a day.
fn trip_subtitle(trip: &homecloud_catalog::trips::Trip) -> String {
    let started = trip.started.date();
    let ended = trip.ended.date();

    if started == ended {
        format!("{} {}", started.day(), started.month())
    } else if started.month() == ended.month() && started.year() == ended.year() {
        format!(
            "{}–{} {} {}",
            started.day(),
            ended.day(),
            started.month(),
            started.year()
        )
    } else {
        format!(
            "{} {} – {} {} {}",
            started.day(),
            started.month(),
            ended.day(),
            ended.month(),
            ended.year()
        )
    }
}

/// Memories this library has asked not to see.
async fn hidden_keys(state: &AppState, library: LibraryId) -> std::collections::HashSet<String> {
    sqlx::query_scalar::<_, String>("SELECT memory_key FROM hidden_memories WHERE library_id = $1")
        .bind(library.as_uuid())
        .fetch_all(state.db())
        .await
        .unwrap_or_default()
        .into_iter()
        .collect()
}

#[derive(Debug, Deserialize)]
pub struct HideMemoryRequest {
    pub key: String,
}

/// `POST /api/v1/libraries/{library}/memories/hidden`
///
/// Hides a memory, not the photographs in it. Nothing here touches an
/// item: the pictures stay exactly where they were, and unhiding brings
/// the memory straight back.
pub async fn hide_memory(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Path(library): Path<String>,
    Json(request): Json<HideMemoryRequest>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let library = parse_library(&library)?;
    authorize_change(&state, user, library).await?;

    let key = request.key.trim();
    if key.is_empty() || key.chars().count() > MAX_MEMORY_KEY {
        return Err(ApiError::bad_request("That is not a memory."));
    }

    sqlx::query(
        "INSERT INTO hidden_memories (library_id, memory_key, hidden_by)
         VALUES ($1, $2, $3) ON CONFLICT DO NOTHING",
    )
    .bind(library.as_uuid())
    .bind(key)
    .bind(user.as_uuid())
    .execute(state.db())
    .await
    .map_err(|error| {
        tracing::error!(error = %error, "could not hide a memory");
        ApiError::internal()
    })?;

    Ok(Json(serde_json::json!({ "hidden": true })))
}

/// `DELETE /api/v1/libraries/{library}/memories/hidden/{key}`
pub async fn unhide_memory(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Path((library, key)): Path<(String, String)>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let library = parse_library(&library)?;
    authorize_change(&state, user, library).await?;

    sqlx::query("DELETE FROM hidden_memories WHERE library_id = $1 AND memory_key = $2")
        .bind(library.as_uuid())
        .bind(key)
        .execute(state.db())
        .await
        .map_err(|error| {
            tracing::error!(error = %error, "could not unhide a memory");
            ApiError::internal()
        })?;

    Ok(Json(serde_json::json!({ "hidden": false })))
}

/// `GET /api/v1/libraries/{library}/memories/hidden`
pub async fn hidden_memories(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Path(library): Path<String>,
) -> Result<Json<Vec<String>>, ApiError> {
    let library = parse_library(&library)?;
    authorize(&state, user, library).await?.whole()?;

    let mut keys: Vec<String> = hidden_keys(&state, library).await.into_iter().collect();
    keys.sort();

    Ok(Json(keys))
}

/// `GET /api/v1/libraries/{library}/search?q=...`
///
/// Matches file names and the text inside documents, ranked together: a
/// person looking for "invoice" does not care which one it was found in.
pub async fn search(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Path(library): Path<String>,
    Query(query): Query<SearchQuery>,
) -> Result<Json<Vec<SearchResultView>>, ApiError> {
    let library = parse_library(&library)?;
    let access = authorize(&state, user, library).await?;

    let term = query.q.trim();
    if term.is_empty() {
        return Ok(Json(Vec::new()));
    }

    let limit = query
        .limit
        .unwrap_or(DEFAULT_PAGE_SIZE)
        .clamp(1, MAX_PAGE_SIZE);
    let hits = homecloud_search::query::search(state.db(), library, &access.reach, term, limit)
        .await
        .map_err(|error| {
            tracing::warn!(error = %error, "search failed");
            ApiError::dependency_unavailable("database")
        })?;

    Ok(Json(result_views(&state, library, &hits).await?))
}

/// Search hits as the interface shows them, in the order they ranked.
pub(crate) async fn result_views(
    state: &AppState,
    library: LibraryId,
    hits: &[homecloud_search::Hit],
) -> Result<Vec<SearchResultView>, ApiError> {
    // The ranking happened in the query that produced these ids; loading
    // the items must not reorder them.
    let ids: Vec<_> = hits.iter().map(|hit| hit.item).collect();
    let items = repository::items_by_ids(state.db(), library, &ids)
        .await
        .map_err(catalog_error)?;

    Ok(pair_hits(&items, hits)
        .map(|(item, hit)| SearchResultView {
            item: ItemView::from(item),
            matched: match hit.kind {
                homecloud_search::MatchKind::Name => "name",
                homecloud_search::MatchKind::Content => "content",
                homecloud_search::MatchKind::NameAndContent => "name_and_content",
                homecloud_search::MatchKind::Objects => "objects",
                homecloud_search::MatchKind::Filters => "filters",
            },
            snippet: hit.snippet.clone(),
            objects: hit.objects.clone(),
        })
        .collect())
}

/// Each hit with its own item, in the hits' order.
///
/// Matched by id, not zipped: loading leaves out an item deleted since
/// the search ran, and zipping then gave every later result the next
/// result's snippet, so one document's text appeared under another's name.
fn pair_hits<'a>(
    items: &'a [homecloud_catalog::Item],
    hits: &'a [homecloud_search::Hit],
) -> impl Iterator<Item = (&'a homecloud_catalog::Item, &'a homecloud_search::Hit)> {
    let by_id: std::collections::HashMap<_, _> = items.iter().map(|item| (item.id, item)).collect();
    hits.iter()
        .filter_map(move |hit| by_id.get(&hit.item).map(|item| (*item, hit)))
}

#[derive(Debug, serde::Serialize)]
pub struct DuplicateGroupView {
    /// Size of one copy. Multiply by the extras to see what removing
    /// them reclaims.
    pub size_bytes: i64,
    /// What deleting every copy but one would free.
    pub reclaimable_bytes: i64,
    pub items: Vec<crate::view::ItemView>,
}

/// `GET /api/v1/libraries/{library}/places`
///
/// Photos that recorded where they were taken. Members only, and never
/// through a share link: for most libraries this is where somebody
/// lives.
pub async fn places(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Path(library): Path<String>,
    Query(page): Query<PageQuery>,
) -> Result<Json<Vec<ItemView>>, ApiError> {
    let library = parse_library(&library)?;
    let access = authorize(&state, user, library).await?;

    let items = repository::located_media(
        state.db(),
        library,
        &access.reach,
        page.limit(),
        page.offset(),
    )
    .await
    .map_err(catalog_error)?;

    Ok(Json(view::items(&items)))
}

/// `GET /api/v1/libraries/{library}/duplicates`
///
/// Exact duplicates only: same bytes, same hash. Files that merely look
/// alike are a job for the AI half of the product, and saying "duplicate"
/// about anything less than identical would invite someone to delete
/// something they wanted.
pub async fn duplicates(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Path(library): Path<String>,
) -> Result<Json<Vec<DuplicateGroupView>>, ApiError> {
    let library = parse_library(&library)?;
    let access = authorize(&state, user, library).await?;

    let groups = homecloud_catalog::hashing::duplicates(
        state.db(),
        library,
        &access.reach,
        MAX_DUPLICATE_GROUPS,
    )
    .await
    .map_err(catalog_error)?;

    Ok(Json(
        groups
            .into_iter()
            .map(|group| DuplicateGroupView {
                size_bytes: group.size_bytes,
                reclaimable_bytes: group.size_bytes * (group.items.len() as i64 - 1),
                items: crate::view::items(&group.items),
            })
            .collect(),
    ))
}

/// `GET /api/v1/libraries/{library}/trash`
pub async fn trash(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Path(library): Path<String>,
) -> Result<Json<Vec<ItemView>>, ApiError> {
    let library = parse_library(&library)?;
    let access = authorize(&state, user, library).await?;

    let mut items = repository::trashed(state.db(), library)
        .await
        .map_err(catalog_error)?;
    if !access.reach.is_whole() {
        let ids: Vec<_> = items.iter().map(|item| item.id).collect();
        let theirs = reach::among(state.db(), user, library, &ids)
            .await
            .map_err(|error| catalog_error(error.into()))?;
        items.retain(|item| theirs.contains(&item.id));
    }

    Ok(Json(view::items(&items)))
}

/// `POST /api/v1/libraries/{library}/scan`
///
/// Scanning walks the whole library, so it runs as a background task:
/// holding an HTTP request open for it would tie a user's browser to the
/// size of their disk.
pub async fn start_scan(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Path(library): Path<String>,
) -> Result<Json<crate::scanjob::ScanStatusView>, ApiError> {
    let library = parse_library(&library)?;
    authorize_change(&state, user, library).await?;

    let storage = storage_for(&state, library).await?;
    let status = state.scans().start(library, state.db().clone(), storage);

    Ok(Json(status))
}

/// `GET /api/v1/libraries/{library}/scan`
pub async fn scan_status(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Path(library): Path<String>,
) -> Result<Json<crate::scanjob::ScanStatusView>, ApiError> {
    let library = parse_library(&library)?;
    let access = authorize(&state, user, library).await?;

    let status = state.scans().status(library);
    // How many files there are is not told to someone who sees some.
    Ok(Json(if access.reach.is_whole() {
        status
    } else {
        status.without_counts()
    }))
}

/// Opens the filesystem backend for a library.
///
/// The root comes from the library row when it has one, so a deployment
/// that later gains a second library does not have to share one root.
pub async fn storage_for(
    state: &AppState,
    library: LibraryId,
) -> Result<FilesystemStorage, ApiError> {
    let root: Option<Option<String>> =
        sqlx::query_scalar("SELECT root_path FROM libraries WHERE id = $1")
            .bind(library.as_uuid())
            .fetch_optional(state.db())
            .await
            .map_err(|error| {
                tracing::warn!(error = %error, "library lookup failed");
                ApiError::dependency_unavailable("database")
            })?;

    let root = root
        .flatten()
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| state.storage_root().to_path_buf());

    FilesystemStorage::open(&root).await.map_err(|error| {
        tracing::error!(error = %error, "library root is not usable");
        ApiError::dependency_unavailable("library storage")
    })
}

pub fn parse_library(raw: &str) -> Result<LibraryId, ApiError> {
    uuid::Uuid::parse_str(raw)
        .map(LibraryId::from_uuid)
        .map_err(|_| ApiError::not_found())
}

pub fn parse_item(raw: &str) -> Result<ItemId, ApiError> {
    uuid::Uuid::parse_str(raw)
        .map(ItemId::from_uuid)
        // A malformed id is indistinguishable from an id that does not
        // exist, which is also what a caller probing for items should see.
        .map_err(|_| ApiError::not_found())
}

/// What one person may do in one library.
///
/// The compiler refuses to let this go unused: a handler either passes
/// `reach` to what it reads, or says that it is only for people who can
/// see the whole library, or that it tells nothing about what is in it.
#[must_use = "say how much of the library this handler may use"]
#[derive(Debug, Clone)]
pub struct Access {
    pub role: LibraryRole,
    pub reach: Reach,
}

impl Access {
    /// For what belongs to the library and not to a folder in it.
    pub fn whole(self) -> Result<(), ApiError> {
        if self.reach.is_whole() {
            Ok(())
        } else {
            Err(ApiError::forbidden(
                "This is for people who can see the whole library, and you can see some folders.",
            ))
        }
    }

    /// For handlers whose answer says nothing about what is in a library.
    pub fn any(self) {}

    /// Refuses someone who may only look.
    pub fn change(&self) -> Result<(), ApiError> {
        if self.role.can_change() {
            Ok(())
        } else {
            Err(ApiError::forbidden(
                "You can look at this library but not change it. Its owner can let you.",
            ))
        }
    }

    /// Refuses a change to `path`, or making it, anywhere but inside the
    /// folders the caller has.
    pub fn change_at(&self, path: &LibraryPath) -> Result<(), ApiError> {
        self.change()?;
        if self.reach.is_inside(path) {
            Ok(())
        } else {
            Err(outside())
        }
    }
}

fn outside() -> ApiError {
    ApiError::forbidden("You can only change what is inside the folders you were given.")
}

/// Confirms membership before any library-scoped work happens, and says
/// how far it goes.
pub async fn authorize(
    state: &AppState,
    user: UserId,
    library: LibraryId,
) -> Result<Access, ApiError> {
    // Not "forbidden": whether a library exists is itself something a
    // non-member should not learn.
    let role = crate::members::role_of(state, user, library)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let reach = reach::of(state.db(), user, library)
        .await
        .map_err(|error| catalog_error(error.into()))?;
    Ok(Access { role, reach })
}

/// Confirms the caller may change what belongs to a whole library: its
/// albums, screens and scans. Every handler that changes something asks
/// this or one of the two narrower questions, and `tests/view_only.rs` and
/// `tests/folder_access.rs` try each of them as someone who may not.
pub async fn authorize_change(
    state: &AppState,
    user: UserId,
    library: LibraryId,
) -> Result<(), ApiError> {
    let access = authorize(state, user, library).await?;
    access.change()?;
    access.whole()
}

/// Confirms the caller may let someone else into an item they can see.
pub async fn authorize_sharing(
    state: &AppState,
    user: UserId,
    item: &Item,
) -> Result<(), ApiError> {
    // They have been shown the item, so it is within reach already.
    authorize(state, user, item.library).await?.change()
}

/// Confirms the caller may change an item they can see. The folders
/// someone was given are not theirs to rename, move or delete; what is in
/// them is.
pub async fn authorize_item_change(
    state: &AppState,
    user: UserId,
    item: &Item,
) -> Result<(), ApiError> {
    let access = authorize(state, user, item.library).await?;
    access.change()?;
    if access.reach.is_whole() {
        return Ok(());
    }
    let parent = item.parent.ok_or_else(outside)?;
    match repository::item_for_user(state.db(), user, parent).await {
        Ok(_) => Ok(()),
        Err(CatalogError::NotFound) => Err(outside()),
        Err(error) => Err(catalog_error(error)),
    }
}

/// Maps catalog failures to the API's vocabulary without leaking SQL.
pub fn catalog_error(error: CatalogError) -> ApiError {
    match error {
        CatalogError::NotFound => ApiError::not_found(),
        CatalogError::InvalidPath(error) => ApiError::bad_request(error.to_string()),
        CatalogError::Database(error) => {
            tracing::warn!(error = %error, "catalog query failed");
            ApiError::dependency_unavailable("database")
        }
    }
}

fn breadcrumb_for(path: &LibraryPath) -> Vec<Breadcrumb> {
    let mut crumbs = Vec::new();
    let mut so_far = String::new();

    for segment in path.as_path().iter().filter_map(|value| value.to_str()) {
        if so_far.is_empty() {
            so_far.push_str(segment);
        } else {
            so_far.push('/');
            so_far.push_str(segment);
        }

        crumbs.push(Breadcrumb {
            name: segment.to_owned(),
            path: so_far.clone(),
        });
    }

    crumbs
}

/// Re-exported so route handlers elsewhere can reuse the same scan
/// directory names the catalog skips.
pub const RESERVED_DIRECTORIES: [&str; 4] = [
    scan::TRASH_DIRECTORY,
    scan::UPLOAD_DIRECTORY,
    scan::DERIVATIVES_DIRECTORY,
    // Left out, a member could upload or move files into the version
    // store, where a scan never looks, so they were marked missing.
    scan::VERSIONS_DIRECTORY,
];

#[cfg(test)]
mod pairing_tests {
    use super::*;
    use homecloud_catalog::{Item, ItemKind};
    use homecloud_domain::identity::{ItemId, LibraryId};
    use homecloud_search::{Hit, MatchKind};

    fn item(id: ItemId, name: &str) -> Item {
        Item {
            id,
            library: LibraryId::from_uuid(uuid::Uuid::nil()),
            parent: None,
            path: LibraryPath::parse(name).expect("path"),
            name: name.to_owned(),
            kind: ItemKind::File,
            size_bytes: 1,
            content_type: None,
            modified_at: None,
            taken_at: None,
            camera: None,
            latitude: None,
            longitude: None,
            picture_size: None,
            trashed_at: None,
            missing_since: None,
        }
    }

    fn hit(id: ItemId, snippet: &str) -> Hit {
        Hit {
            item: id,
            kind: MatchKind::Content,
            snippet: Some(snippet.to_owned()),
            objects: Vec::new(),
        }
    }

    #[test]
    fn a_result_deleted_since_the_search_does_not_shift_the_rest() {
        let [first, gone, last] = [(); 3].map(|()| ItemId::from_uuid(uuid::Uuid::new_v4()));
        // Loading the items left out the one deleted in between.
        let items = [item(first, "a.txt"), item(last, "c.txt")];
        let hits = [
            hit(first, "from a"),
            hit(gone, "from b"),
            hit(last, "from c"),
        ];

        let paired: Vec<_> = pair_hits(&items, &hits)
            .map(|(item, hit)| (item.name.as_str(), hit.snippet.as_deref()))
            .collect();

        assert_eq!(
            paired,
            [("a.txt", Some("from a")), ("c.txt", Some("from c"))]
        );
    }
}
