//! The library as a drive, over WebDAV (ADR 0009).
//!
//! `/dav/` lists the libraries a person belongs to and `/dav/Home/…` is
//! the files in one. Listings and downloads are read from the disk, which
//! is the source of truth and always current. Every change goes through
//! the same functions the app uses, so nothing done through a drive is
//! done more dangerously than in a browser: deleting is moving to the
//! trash, and overwriting keeps the previous version.

use std::time::SystemTime;

use axum::body::{Body, Bytes};
use axum::extract::{Path, Request, State};
use axum::http::{header, HeaderMap, HeaderValue, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use homecloud_catalog::{guess_content_type, mutation, repository, Item, ItemKind};
use homecloud_domain::identity::{LibraryId, UserId};
use homecloud_storage::{Entry, FilesystemStorage, LibraryPath, ReadOnlyStorage, StorageError};

use crate::app::AppState;
use crate::auth::CurrentUser;
use crate::error::ApiError;
use crate::items::{self, parse_path, storage_error, MoveRequest};
use crate::library::{authorize, catalog_error, storage_for, Access, RESERVED_DIRECTORIES};

mod locks;
mod xml;

pub use locks::Locks;

/// Where the drive is mounted.
const MOUNT: &str = "/dav";

/// Largest file a drive may write. A file manager sends a file in one
/// request, however big, and has no other way to.
pub const MAX_FILE_BYTES: u64 = 512 * 1024 * 1024 * 1024;

/// Largest XML body read. Clients send a few hundred bytes.
const MAX_XML: usize = 64 * 1024;

const ALLOW: &str =
    "OPTIONS, GET, HEAD, PUT, DELETE, MKCOL, COPY, MOVE, PROPFIND, PROPPATCH, LOCK, UNLOCK";

/// Every method on every path under [`MOUNT`]. One entry point because
/// WebDAV's methods are not ones a router knows, and because every one
/// of them needs the same two things first: who, and which file.
pub async fn serve(State(state): State<AppState>, request: Request) -> Response {
    // Before credentials: Windows asks what a server can do first, and
    // gives up on one that answers with a challenge.
    if request.method() == Method::OPTIONS {
        return (
            StatusCode::NO_CONTENT,
            [("dav", "1, 2"), ("ms-author-via", "DAV"), ("allow", ALLOW)],
        )
            .into_response();
    }

    let user = match crate::devices::authenticate(&state, request.headers()).await {
        Ok(Some(user)) => user,
        Ok(None) => return challenge(),
        Err(error) => return error.into_response(),
    };

    handle(state, user, request)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

fn challenge() -> Response {
    let mut response = ApiError::unauthorized(
        "Sign in with your name and a device password from More in HomeCloud.",
    )
    .into_response();
    // Taken out so the request log does not render the error again: it
    // starts from a new response, without the header below, and without
    // that no file manager ever asks for a password.
    response.extensions_mut().remove::<ApiError>();
    response.headers_mut().insert(
        header::WWW_AUTHENTICATE,
        HeaderValue::from_static("Basic realm=\"HomeCloud\", charset=\"UTF-8\""),
    );
    response
}

/// Something in a library: which one, and where in it.
#[derive(Clone)]
struct Place {
    user: UserId,
    library: LibraryId,
    /// `/dav/Home`, already encoded, for building addresses.
    base: String,
    path: LibraryPath,
    storage: FilesystemStorage,
    access: Access,
}

impl Place {
    /// Refuses the library itself and HomeCloud's own folders.
    fn writable(&self) -> Result<(), ApiError> {
        if self.path.is_root() {
            return Err(ApiError::forbidden("A library cannot be changed this way."));
        }
        parse_path(&self.path.to_string()).map(|_| ())
    }

    /// The catalog's record of what is here, making one for a file that
    /// reached the disk some other way and has not been scanned yet.
    async fn item(&self, state: &AppState) -> Result<Item, ApiError> {
        match repository::item_at_path(state.db(), self.library, &self.path).await {
            Ok(item) if item.missing_since.is_none() => return Ok(item),
            Ok(_) | Err(repository::CatalogError::NotFound) => {}
            Err(error) => return Err(catalog_error(error)),
        }
        let entry = self.storage.stat(&self.path).await.map_err(storage_error)?;
        if entry.is_directory() {
            mutation::record_entry(
                state.db(),
                self.library,
                &self.path,
                ItemKind::Folder,
                0,
                None,
            )
            .await
            .map_err(catalog_error)?;
            repository::item_at_path(state.db(), self.library, &self.path)
                .await
                .map_err(catalog_error)
        } else {
            items::record_uploaded_file(state, self.library, &self.path).await
        }
    }

    async fn entry(&self) -> Result<Option<Entry>, ApiError> {
        match self.storage.stat(&self.path).await {
            Ok(entry) => Ok(Some(entry)),
            Err(StorageError::NotFound) => Ok(None),
            Err(error) => Err(storage_error(error)),
        }
    }

    /// WebDAV asks for 409 when the folder something would go in is not
    /// there, and clients make the folder and try again.
    async fn parent_exists(&self) -> Result<(), ApiError> {
        let text = self.path.to_string();
        let Some((parent, _)) = text.rsplit_once('/') else {
            return Ok(());
        };
        let parent = parse_path(parent)?;
        match self.storage.stat(&parent).await {
            Ok(entry) if entry.is_directory() => Ok(()),
            _ => Err(ApiError::conflict(
                "The folder this would go in does not exist.",
            )),
        }
    }

    fn key(&self) -> (LibraryId, String) {
        (self.library, self.path.to_string())
    }
}

/// What a request path names.
enum Target {
    /// `/dav/`: the list of libraries.
    Libraries,
    Place(Box<Place>),
}

async fn handle(state: AppState, user: UserId, request: Request) -> Result<Response, ApiError> {
    let (parts, body) = request.into_parts();
    let headers = parts.headers;
    let target = locate(&state, user, parts.uri.path()).await?;

    let Target::Place(place) = target else {
        return match parts.method.as_str() {
            "PROPFIND" => list_libraries(&state, user, &headers, body).await,
            "GET" | "HEAD" => Ok(explain()),
            _ => Err(ApiError::forbidden("Open a library first.")),
        };
    };
    let place = *place;

    // Anything that is not known to only look is a change. Refusing locks
    // is also what tells macOS to mount the drive read-only.
    if matches!(parts.method.as_str(), "PROPFIND" | "GET" | "HEAD") {
        if !place.access.reach.shows(&place.path) {
            return Err(ApiError::not_found());
        }
    } else {
        place.access.change_at(&place.path)?;
    }

    match parts.method.as_str() {
        "PROPFIND" => propfind(&state, &place, &headers, body).await,
        "PROPPATCH" => proppatch(&state, &place, &headers, body).await,
        "GET" | "HEAD" => get(&place, &headers).await,
        "PUT" => put(&state, &place, &headers, body).await,
        "DELETE" => delete(&state, &place, &headers).await,
        "MKCOL" => make_folder(&state, &place, &headers, body).await,
        "MOVE" | "COPY" => {
            relocate(&state, &place, &headers, parts.method.as_str() == "MOVE").await
        }
        "LOCK" => lock(&state, &place, &headers, body).await,
        "UNLOCK" => unlock(&state, &place, &headers),
        _ => {
            let mut response = StatusCode::METHOD_NOT_ALLOWED.into_response();
            response
                .headers_mut()
                .insert(header::ALLOW, HeaderValue::from_static(ALLOW));
            Ok(response)
        }
    }
}

/// Reads a request path. Split before decoding, so an encoded slash
/// inside a name stays part of the name and is then refused as one.
async fn locate(state: &AppState, user: UserId, raw: &str) -> Result<Target, ApiError> {
    let rest = raw
        .strip_prefix(MOUNT)
        .filter(|rest| rest.is_empty() || rest.starts_with('/'))
        .ok_or_else(ApiError::not_found)?;
    let segments = rest
        .split('/')
        .filter(|segment| !segment.is_empty())
        .map(|segment| {
            xml::decode(segment)
                .filter(|name| !name.contains('/') && name != "." && name != "..")
                .ok_or_else(|| ApiError::bad_request("That address is not valid."))
        })
        .collect::<Result<Vec<_>, _>>()?;

    let Some((name, inside)) = segments.split_first() else {
        return Ok(Target::Libraries);
    };

    // Membership is part of the lookup: a library someone is not in does
    // not exist, whatever it is called.
    let library = libraries(state, user)
        .await?
        .into_iter()
        .find(|(_, candidate)| candidate == name)
        .map(|(id, _)| id)
        .ok_or_else(ApiError::not_found)?;

    let path = LibraryPath::parse(&inside.join("/"))
        .map_err(|error| ApiError::bad_request(error.to_string()))?;
    if is_reserved(inside.first().map(String::as_str).unwrap_or_default()) {
        return Err(ApiError::not_found());
    }

    Ok(Target::Place(Box::new(Place {
        user,
        library,
        base: format!("{MOUNT}/{}", xml::encode(name)),
        path,
        storage: storage_for(state, library).await?,
        access: authorize(state, user, library).await?,
    })))
}

fn is_reserved(name: &str) -> bool {
    RESERVED_DIRECTORIES
        .iter()
        .any(|reserved| reserved.eq_ignore_ascii_case(name))
}

async fn libraries(state: &AppState, user: UserId) -> Result<Vec<(LibraryId, String)>, ApiError> {
    let rows: Vec<(uuid::Uuid, String)> = sqlx::query_as(
        "SELECT l.id, l.name FROM libraries l
         JOIN library_members m ON m.library_id = l.id
         WHERE m.user_id = $1 ORDER BY l.created_at, l.id",
    )
    .bind(user.as_uuid())
    .fetch_all(state.db())
    .await
    .map_err(|error| {
        tracing::warn!(error = %error, "library lookup failed");
        ApiError::dependency_unavailable("database")
    })?;
    Ok(rows
        .into_iter()
        .map(|(id, name)| (LibraryId::from_uuid(id), name))
        .collect())
}

fn explain() -> Response {
    "This address is for file managers. Add it as a network drive (WebDAV), and sign in with \
     your name and a device password from More in HomeCloud.\n"
        .into_response()
}

async fn read_xml(body: Body) -> Result<Bytes, ApiError> {
    axum::body::to_bytes(body, MAX_XML)
        .await
        .map_err(|_| ApiError::bad_request("The request could not be read."))
}

// --- Reading ---

async fn list_libraries(
    state: &AppState,
    user: UserId,
    headers: &HeaderMap,
    body: Body,
) -> Result<Response, ApiError> {
    let depth = depth(headers)?;
    let wanted = xml::wanted(&read_xml(body).await?)?;
    let mut out = xml::Multistatus::new(wanted);
    out.add(
        &format!("{MOUNT}/"),
        &xml::Resource::folder("HomeCloud", None),
    );
    if depth == 1 {
        for (_, name) in libraries(state, user).await? {
            out.add(
                &format!("{MOUNT}/{}/", xml::encode(&name)),
                &xml::Resource::folder(&name, None),
            );
        }
    }
    Ok(out.finish())
}

/// `infinity`, which is also what leaving the header out means, would be
/// the whole library in one reply. Refusing it is allowed, and expected.
fn depth(headers: &HeaderMap) -> Result<u8, ApiError> {
    match headers.get("depth").map(HeaderValue::as_bytes) {
        Some(b"0") => Ok(0),
        Some(b"1") => Ok(1),
        _ => Err(ApiError::forbidden(
            "Ask for one folder at a time (Depth: 0 or 1).",
        )),
    }
}

async fn propfind(
    state: &AppState,
    place: &Place,
    headers: &HeaderMap,
    body: Body,
) -> Result<Response, ApiError> {
    let depth = depth(headers)?;
    let wanted = xml::wanted(&read_xml(body).await?)?;
    let entry = place.entry().await?.ok_or_else(ApiError::not_found)?;
    let is_folder = entry.is_directory();

    let mut out = xml::Multistatus::new(wanted);
    let mut add = |entry: &Entry| {
        let mut resource = describe(entry);
        resource.locks = state
            .locks()
            .covering(&(place.library, entry.path.to_string()));
        out.add(
            &address(place, &entry.path, entry.is_directory()),
            &resource,
        );
    };
    add(&entry);
    if is_folder && depth == 1 {
        for child in place
            .storage
            .list(&place.path)
            .await
            .map_err(storage_error)?
        {
            if !(place.path.is_root() && is_reserved(&child.name))
                && place.access.reach.shows(&child.path)
            {
                add(&child);
            }
        }
    }
    Ok(out.finish())
}

fn describe(entry: &Entry) -> xml::Resource {
    let modified = entry.modified.and_then(homecloud_catalog::timestamp);
    if entry.is_directory() {
        xml::Resource::folder(&entry.name, modified)
    } else {
        xml::Resource::file(
            &entry.name,
            modified,
            entry.size_bytes,
            guess_content_type(&entry.name),
            etag(entry),
        )
    }
}

/// Changes whenever the file does: any write moves the time or the size.
fn etag(entry: &Entry) -> String {
    let modified = entry
        .modified
        .and_then(|time| time.duration_since(SystemTime::UNIX_EPOCH).ok())
        .map_or(0, |elapsed| elapsed.as_nanos());
    format!("\"{:x}-{modified:x}\"", entry.size_bytes)
}

fn address(place: &Place, path: &LibraryPath, is_folder: bool) -> String {
    let mut address = place.base.clone();
    for name in path.to_string().split('/').filter(|name| !name.is_empty()) {
        address.push('/');
        address.push_str(&xml::encode(name));
    }
    if is_folder {
        address.push('/');
    }
    address
}

async fn get(place: &Place, headers: &HeaderMap) -> Result<Response, ApiError> {
    let entry = place.entry().await?.ok_or_else(ApiError::not_found)?;
    if entry.is_directory() {
        return Ok(explain());
    }

    let etag = etag(&entry);
    let mut response = if matches(headers, header::IF_NONE_MATCH, &etag) == Some(true) {
        StatusCode::NOT_MODIFIED.into_response()
    } else {
        let (file, size) = place
            .storage
            .open_file(&place.path)
            .await
            .map_err(storage_error)?;
        crate::transfers::stream_reader(
            file,
            size,
            &entry.name,
            guess_content_type(&entry.name).as_deref(),
            headers,
        )
        .await?
    };
    let out = response.headers_mut();
    out.insert(header::ETAG, HeaderValue::from_str(&etag).expect("ascii"));
    if let Some(modified) = entry.modified.and_then(homecloud_catalog::timestamp) {
        if let Ok(value) = HeaderValue::from_str(&xml::http_date(modified)) {
            out.insert(header::LAST_MODIFIED, value);
        }
    }
    Ok(response)
}

/// Whether a conditional header names this version. `None` without one.
fn matches(headers: &HeaderMap, name: header::HeaderName, etag: &str) -> Option<bool> {
    let value = headers.get(name)?.to_str().ok()?;
    Some(
        value
            .split(',')
            .map(|one| one.trim().trim_start_matches("W/"))
            .any(|one| one == "*" || one == etag),
    )
}

// --- Writing ---

fn precondition_failed() -> Response {
    StatusCode::PRECONDITION_FAILED.into_response()
}

/// Refuses a change to something another program has locked, or has
/// locked something inside, and one whose own conditions do not hold.
/// `Some` is a refusal to send as it is.
async fn refused(
    state: &AppState,
    place: &Place,
    headers: &HeaderMap,
) -> Result<Option<Response>, ApiError> {
    let presented = headers
        .get("if")
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default();
    if headers.contains_key("if") {
        let current = place.entry().await?.as_ref().map(etag);
        if !state
            .locks()
            .condition(place.library, presented, current.as_deref())
        {
            return Ok(Some(precondition_failed()));
        }
    }
    if state.locks().allows(&place.key(), place.user, presented) {
        Ok(None)
    } else {
        Err(ApiError::locked(
            "Another program has this open. Close it there first.",
        ))
    }
}

/// Whether a file may be saved here now: what is there, or a refusal.
async fn may_save(
    state: &AppState,
    place: &Place,
    headers: &HeaderMap,
) -> Result<Result<Option<Entry>, Response>, ApiError> {
    if let Some(refusal) = refused(state, place, headers).await? {
        return Ok(Err(refusal));
    }
    let existing = place.entry().await?;
    if existing.as_ref().is_some_and(Entry::is_directory) {
        return Ok(Err(StatusCode::METHOD_NOT_ALLOWED.into_response()));
    }
    let current = existing.as_ref().map(etag);
    let current = current.as_deref().unwrap_or("none");
    if matches(headers, header::IF_MATCH, current) == Some(false)
        || (headers.contains_key(header::IF_MATCH) && existing.is_none())
        || (existing.is_some() && matches(headers, header::IF_NONE_MATCH, current) == Some(true))
    {
        return Ok(Err(precondition_failed()));
    }
    if existing.is_none() {
        place.parent_exists().await?;
    }
    Ok(Ok(existing))
}

async fn put(
    state: &AppState,
    place: &Place,
    headers: &HeaderMap,
    body: Body,
) -> Result<Response, ApiError> {
    place.writable()?;
    if headers.contains_key(header::CONTENT_RANGE) {
        return Err(ApiError::bad_request("Send the whole file."));
    }
    // Before taking the body, so a refusal does not cost the upload.
    if let Err(refusal) = may_save(state, place, headers).await? {
        return Ok(refusal);
    }
    let staged = crate::transfers::receive(
        state,
        &place.storage,
        place.user,
        place.library,
        body,
        MAX_FILE_BYTES,
    )
    .await?;

    let (state, place, headers) = (state.clone(), place.clone(), headers.clone());
    items::unbroken(async move { save(&state, &place, &headers, staged).await }).await
}

/// Puts a file that has arrived in its place.
async fn save(
    state: &AppState,
    place: &Place,
    headers: &HeaderMap,
    staged: homecloud_storage::filesystem::StagedUpload,
) -> Result<Response, ApiError> {
    let _turn = state.writers().at(place.library, &place.path).await;
    // Asked again. The body can take an hour, and someone else may have
    // saved, or opened the file, in that time.
    let existing = match may_save(state, place, headers).await? {
        Ok(existing) => existing,
        Err(refusal) => return Ok(refusal),
    };

    let status = if existing.is_some() {
        let item = place.item(state).await?;
        crate::versions::replace_contents(state, place.user, &item, staged).await?;
        StatusCode::NO_CONTENT
    } else {
        let put = crate::transfers::put_new(
            state,
            &place.storage,
            place.user,
            place.library,
            &place.path,
            staged,
        );
        put.await?;
        StatusCode::CREATED
    };

    // Sent by rclone and the Nextcloud clients, so a copied file keeps
    // the date it had instead of the date it was copied.
    let mut response = status.into_response();
    let sent = headers
        .get("x-oc-mtime")
        .and_then(|value| value.to_str().ok())
        .and_then(sent_time);
    if let Some(modified) = sent {
        set_modified(state, place, modified).await?;
        response
            .headers_mut()
            .insert("x-oc-mtime", HeaderValue::from_static("accepted"));
    }
    if let Some(entry) = place.entry().await? {
        response.headers_mut().insert(
            header::ETAG,
            HeaderValue::from_str(&etag(&entry)).expect("ascii"),
        );
    }
    Ok(response)
}

/// Seconds since 1970, with a fraction if the sender has one.
///
/// HomeCloud's own sync sends it to the nanosecond. A version is told
/// apart by its size and time, and two saves of one length within a second
/// were the same version with whole seconds: other computers never heard
/// of the second.
fn sent_time(value: &str) -> Option<SystemTime> {
    let (seconds, fraction) = value.split_once('.').unwrap_or((value, "0"));
    if fraction.is_empty() || fraction.len() > 9 || !fraction.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let nanos = format!("{fraction:0<9}").parse().ok()?;
    SystemTime::UNIX_EPOCH
        .checked_add(std::time::Duration::new(seconds.parse().ok()?, nanos))
        // Milliseconds sent as seconds, usually. Better no date than the
        // year 55000.
        .filter(|at| homecloud_catalog::timestamp(*at).is_some())
}

async fn set_modified(
    state: &AppState,
    place: &Place,
    modified: SystemTime,
) -> Result<(), ApiError> {
    place
        .storage
        .set_modified(&place.path, modified)
        .await
        .map_err(storage_error)?;
    items::record_uploaded_file(state, place.library, &place.path)
        .await
        .map(|_| ())
}

async fn trash(state: &AppState, place: &Place) -> Result<(), ApiError> {
    let item = place.item(state).await?;
    items::trash_item(
        State(state.clone()),
        CurrentUser(place.user),
        Path(item.id.to_string()),
    )
    .await
    .map(|_| ())
}

async fn delete(
    state: &AppState,
    place: &Place,
    headers: &HeaderMap,
) -> Result<Response, ApiError> {
    place.writable()?;
    if let Some(refusal) = refused(state, place, headers).await? {
        return Ok(refusal);
    }
    trash(state, place).await?;
    state.locks().forget(&place.key());
    Ok(StatusCode::NO_CONTENT.into_response())
}

async fn make_folder(
    state: &AppState,
    place: &Place,
    headers: &HeaderMap,
    body: Body,
) -> Result<Response, ApiError> {
    place.writable()?;
    if let Some(refusal) = refused(state, place, headers).await? {
        return Ok(refusal);
    }
    if !read_xml(body).await?.is_empty() {
        return Ok(StatusCode::UNSUPPORTED_MEDIA_TYPE.into_response());
    }
    if place.entry().await?.is_some() {
        return Ok(StatusCode::METHOD_NOT_ALLOWED.into_response());
    }
    place.parent_exists().await?;
    let _ = items::create_folder(
        State(state.clone()),
        CurrentUser(place.user),
        Path(place.library.to_string()),
        Json(items::CreateFolderRequest {
            path: place.path.to_string(),
        }),
    )
    .await?;
    Ok(StatusCode::CREATED.into_response())
}

async fn relocate(
    state: &AppState,
    from: &Place,
    headers: &HeaderMap,
    is_move: bool,
) -> Result<Response, ApiError> {
    let destination = headers
        .get("destination")
        .and_then(|value| value.to_str().ok())
        .ok_or_else(|| ApiError::bad_request("A destination is required."))?;
    // An address or just its path; the host is whatever the client calls
    // this server and need not be what the server calls itself.
    let path = match destination.split_once("://") {
        Some((_, rest)) => rest.find('/').map_or("/", |start| &rest[start..]),
        None => destination,
    };
    let Target::Place(to) = locate(state, from.user, path).await? else {
        return Err(ApiError::forbidden("Choose a folder inside a library."));
    };

    from.writable()?;
    to.writable()?;
    to.access.change_at(&to.path)?;
    if to.library != from.library {
        return Err(ApiError::forbidden(
            "Copy to this device first to move between libraries.",
        ));
    }
    if is_move {
        if let Some(refusal) = refused(state, from, headers).await? {
            return Ok(refusal);
        }
    }
    if let Some(refusal) = refused(state, &to, headers).await? {
        return Ok(refusal);
    }

    let source = from.entry().await?.ok_or_else(ApiError::not_found)?;
    let (old, new) = (from.path.to_string(), to.path.to_string());
    if old == new {
        return Err(ApiError::forbidden("That is where it already is."));
    }
    if new.starts_with(&format!("{old}/")) || old.starts_with(&format!("{new}/")) {
        return Err(ApiError::forbidden("A folder cannot go inside itself."));
    }
    if !is_move && source.is_directory() {
        return Err(ApiError::forbidden(
            "Copying a whole folder on the server is not supported. Copy the files in it.",
        ));
    }
    to.parent_exists().await?;

    let existing = to.entry().await?;
    let overwrite = headers.get("overwrite").map(HeaderValue::as_bytes) != Some(b"F");
    if existing.is_some() && !overwrite {
        return Ok(precondition_failed());
    }
    let status = if existing.is_some() {
        StatusCode::NO_CONTENT
    } else {
        StatusCode::CREATED
    };

    let item = from.item(state).await?;
    match &existing {
        // How many programs save: write a temporary file, then move it
        // over the real one. That is a new version of the document, and
        // the document keeps its links, albums and history.
        Some(target) if is_move && !source.is_directory() && !target.is_directory() => {
            let target = to.item(state).await?;
            let (state_, user) = (state.clone(), from.user);
            items::unbroken(async move {
                let _turn = state_.writers().at(target.library, &target.path).await;
                crate::versions::replace_by_moving(&state_, user, &target, &item).await
            })
            .await?;
            state.locks().forget(&from.key());
            return Ok(status.into_response());
        }
        Some(_) => trash(state, &to).await?,
        None => {}
    }

    let (state_, user) = (State(state.clone()), CurrentUser(from.user));
    let id = Path(item.id.to_string());
    let request = Json(MoveRequest { path: new });
    if is_move {
        let _ = items::move_item(state_, user, id, request).await?;
        state.locks().forget(&from.key());
    } else {
        let _ = items::copy_item(state_, user, id, request).await?;
    }
    Ok(status.into_response())
}

/// Clients set times and Windows its own attributes after every copy, and
/// Windows reports the copy as failed if that fails. The modified time is
/// kept; the rest is accepted, having nowhere to go.
async fn proppatch(
    state: &AppState,
    place: &Place,
    headers: &HeaderMap,
    body: Body,
) -> Result<Response, ApiError> {
    place.writable()?;
    if let Some(refusal) = refused(state, place, headers).await? {
        return Ok(refusal);
    }
    let entry = place.entry().await?.ok_or_else(ApiError::not_found)?;
    let changes = xml::changes(&read_xml(body).await?)?;

    for change in &changes {
        if change.is_modified_time() && !entry.is_directory() {
            if let Some(modified) = change.value.as_deref().and_then(xml::parse_http_date) {
                set_modified(state, place, modified.into()).await?;
            }
        }
    }
    Ok(xml::patched(
        &address(place, &place.path, entry.is_directory()),
        &changes,
    ))
}

async fn lock(
    state: &AppState,
    place: &Place,
    headers: &HeaderMap,
    body: Body,
) -> Result<Response, ApiError> {
    place.writable()?;
    let seconds = headers
        .get("timeout")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| {
            value
                .split(',')
                .find_map(|one| one.trim().strip_prefix("Second-")?.parse::<u64>().ok())
        });
    let body = read_xml(body).await?;
    let presented = headers
        .get("if")
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default();

    // No body: keep the lock already held for longer.
    if body.is_empty() {
        let Some(lock) = state
            .locks()
            .refresh(&place.key(), place.user, presented, seconds)
        else {
            return Ok(precondition_failed());
        };
        return Ok(xml::locked(StatusCode::OK, &lock));
    }

    if let Some(refusal) = refused(state, place, headers).await? {
        return Ok(refusal);
    }
    let owner = xml::lock_owner(&body)?;
    let whole_folder = headers.get("depth").map(HeaderValue::as_bytes) != Some(b"0");
    let existed = place.entry().await?.is_some();
    if !existed {
        place.parent_exists().await?;
    }
    let lock = state
        .locks()
        .take(place.key(), place.user, owner, whole_folder, seconds)
        .ok_or_else(|| ApiError::locked("Another program has this open."))?;

    // Locking a name nothing has yet reserves it with an empty file,
    // which is how macOS begins every copy.
    if !existed {
        let (state_, place_) = (state.clone(), place.clone());
        let empty = crate::transfers::receive(
            state,
            &place.storage,
            place.user,
            place.library,
            Body::empty(),
            0,
        );
        let reserved = match empty.await {
            Ok(empty) => {
                items::unbroken(async move {
                    let Place {
                        storage,
                        user,
                        library,
                        path,
                        ..
                    } = &place_;
                    crate::transfers::put_new(&state_, storage, *user, *library, path, empty).await
                })
                .await
            }
            Err(error) => Err(error),
        };
        // Something arriving there first is as good as an empty file.
        if let Err(error) = reserved {
            if place.entry().await?.is_none() {
                state.locks().forget(&place.key());
                return Err(error);
            }
        }
    }
    let status = if existed {
        StatusCode::OK
    } else {
        StatusCode::CREATED
    };
    Ok(xml::locked(status, &lock))
}

fn unlock(state: &AppState, place: &Place, headers: &HeaderMap) -> Result<Response, ApiError> {
    let token = headers
        .get("lock-token")
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default()
        .trim_matches(['<', '>', ' ']);
    if state.locks().release(&place.key(), place.user, token) {
        Ok(StatusCode::NO_CONTENT.into_response())
    } else {
        Err(ApiError::conflict("There is no such lock here."))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sent_time_keeps_its_fraction() {
        let after = |seconds, nanos| {
            Some(SystemTime::UNIX_EPOCH + std::time::Duration::new(seconds, nanos))
        };
        assert_eq!(sent_time("1000000000"), after(1_000_000_000, 0));
        assert_eq!(sent_time("5.000000001"), after(5, 1));
        assert_eq!(sent_time("5.5"), after(5, 500_000_000));
        for bad in [
            "",
            "-1",
            "x",
            "5.",
            "5.x",
            "5.1234567890",
            "99999999999999999999",
            "1700000000000",
        ] {
            assert_eq!(sent_time(bad), None, "{bad}");
        }
    }
}
