//! The XML WebDAV speaks, and the encodings around it.
//!
//! Reading uses a parser that refuses document types, so an entity that
//! expands without end, or names a file on this server, cannot be
//! declared. Writing is a handful of fixed shapes with everything
//! variable escaped.

use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use time::{Month, OffsetDateTime};

use super::locks::Lock;
use crate::error::ApiError;

const DAV: &str = "DAV:";
const MULTI_STATUS: u16 = 207;

/// What a client asked to know.
pub enum Wanted {
    Everything,
    /// Namespace and name of each property.
    Named(Vec<(String, String)>),
}

/// One file or folder, as properties.
pub struct Resource {
    name: String,
    modified: Option<OffsetDateTime>,
    /// Absent for a folder.
    file: Option<File>,
    pub locks: Vec<Lock>,
}

struct File {
    size: u64,
    content_type: Option<String>,
    etag: String,
}

impl Resource {
    pub fn folder(name: &str, modified: Option<OffsetDateTime>) -> Self {
        Self {
            name: name.to_owned(),
            modified,
            file: None,
            locks: Vec::new(),
        }
    }

    pub fn file(
        name: &str,
        modified: Option<OffsetDateTime>,
        size: u64,
        content_type: Option<String>,
        etag: String,
    ) -> Self {
        Self {
            name: name.to_owned(),
            modified,
            file: Some(File {
                size,
                content_type,
                etag,
            }),
            locks: Vec::new(),
        }
    }

    /// The inside of one property, or `None` when this does not have it.
    fn property(&self, name: &str) -> Option<String> {
        match name {
            "displayname" => Some(escape(&self.name)),
            "resourcetype" => Some(match self.file {
                None => "<D:collection/>".to_owned(),
                Some(_) => String::new(),
            }),
            "getlastmodified" => self.modified.map(http_date),
            "getcontentlength" => self.file.as_ref().map(|file| file.size.to_string()),
            "getcontenttype" => self.file.as_ref().map(|file| {
                escape(
                    file.content_type
                        .as_deref()
                        .unwrap_or("application/octet-stream"),
                )
            }),
            "getetag" => self.file.as_ref().map(|file| escape(&file.etag)),
            "supportedlock" => Some(
                "<D:lockentry><D:lockscope><D:exclusive/></D:lockscope>\
                 <D:locktype><D:write/></D:locktype></D:lockentry>"
                    .to_owned(),
            ),
            "lockdiscovery" => Some(self.locks.iter().map(active_lock).collect()),
            _ => None,
        }
    }
}

const PROPERTIES: [&str; 8] = [
    "displayname",
    "resourcetype",
    "getlastmodified",
    "getcontentlength",
    "getcontenttype",
    "getetag",
    "supportedlock",
    "lockdiscovery",
];

/// A reply about several things, each with its own outcome.
pub struct Multistatus {
    wanted: Wanted,
    out: String,
}

impl Multistatus {
    pub fn new(wanted: Wanted) -> Self {
        Self {
            wanted,
            out: "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<D:multistatus xmlns:D=\"DAV:\">"
                .to_owned(),
        }
    }

    pub fn add(&mut self, address: &str, resource: &Resource) {
        let mut found = String::new();
        let mut absent = String::new();
        match &self.wanted {
            Wanted::Everything => {
                for name in PROPERTIES {
                    if let Some(value) = resource.property(name) {
                        found.push_str(&format!("<D:{name}>{value}</D:{name}>"));
                    }
                }
            }
            Wanted::Named(names) => {
                for (namespace, name) in names {
                    let value = (namespace == DAV)
                        .then(|| resource.property(name))
                        .flatten();
                    match value {
                        Some(value) => found.push_str(&format!("<D:{name}>{value}</D:{name}>")),
                        None => absent.push_str(&empty(namespace, name)),
                    }
                }
            }
        }

        self.out
            .push_str(&format!("<D:response><D:href>{address}</D:href>"));
        // A reply with nothing found still needs one outcome in it.
        if !found.is_empty() || absent.is_empty() {
            self.out.push_str(&outcome(&found, "200 OK"));
        }
        if !absent.is_empty() {
            self.out.push_str(&outcome(&absent, "404 Not Found"));
        }
        self.out.push_str("</D:response>");
    }

    pub fn finish(mut self) -> Response {
        self.out.push_str("</D:multistatus>");
        xml(
            StatusCode::from_u16(MULTI_STATUS).expect("a valid status"),
            self.out,
        )
    }
}

fn outcome(properties: &str, status: &str) -> String {
    format!(
        "<D:propstat><D:prop>{properties}</D:prop><D:status>HTTP/1.1 {status}</D:status></D:propstat>"
    )
}

/// A property by name alone, in whatever namespace it was asked for in.
fn empty(namespace: &str, name: &str) -> String {
    // A prefix cannot stand for "no namespace"; leaving it off does.
    if namespace.is_empty() {
        return format!("<{name} xmlns=\"\"/>");
    }
    format!("<x:{name} xmlns:x=\"{}\"/>", escape(namespace))
}

fn xml(status: StatusCode, body: String) -> Response {
    let mut response = (status, body).into_response();
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/xml; charset=utf-8"),
    );
    response
}

fn active_lock(lock: &Lock) -> String {
    let depth = if lock.whole_folder { "infinity" } else { "0" };
    let owner = lock
        .owner
        .as_deref()
        .map(|owner| format!("<D:owner>{}</D:owner>", escape(owner)))
        .unwrap_or_default();
    format!(
        "<D:activelock><D:locktype><D:write/></D:locktype><D:lockscope><D:exclusive/></D:lockscope>\
         <D:depth>{depth}</D:depth>{owner}<D:timeout>Second-{}</D:timeout>\
         <D:locktoken><D:href>{}</D:href></D:locktoken></D:activelock>",
        lock.seconds, lock.token
    )
}

pub fn locked(status: StatusCode, lock: &Lock) -> Response {
    let mut response = xml(
        status,
        format!(
            "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<D:prop xmlns:D=\"DAV:\">\
             <D:lockdiscovery>{}</D:lockdiscovery></D:prop>",
            active_lock(lock)
        ),
    );
    if let Ok(token) = HeaderValue::from_str(&format!("<{}>", lock.token)) {
        response.headers_mut().insert("lock-token", token);
    }
    response
}

/// One property a client wants to set or remove.
pub struct Change {
    namespace: String,
    name: String,
    pub value: Option<String>,
}

impl Change {
    pub fn is_modified_time(&self) -> bool {
        self.name == "getlastmodified" || self.name == "Win32LastModifiedTime"
    }
}

pub fn patched(address: &str, changes: &[Change]) -> Response {
    let named: String = changes
        .iter()
        .map(|change| empty(&change.namespace, &change.name))
        .collect();
    xml(
        StatusCode::from_u16(MULTI_STATUS).expect("a valid status"),
        format!(
            "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<D:multistatus xmlns:D=\"DAV:\">\
             <D:response><D:href>{address}</D:href>{}</D:response></D:multistatus>",
            outcome(&named, "200 OK")
        ),
    )
}

// --- Reading ---

fn malformed() -> ApiError {
    ApiError::bad_request("The request is not valid WebDAV.")
}

fn parse(body: &[u8]) -> Result<roxmltree::Document<'_>, ApiError> {
    let text = std::str::from_utf8(body).map_err(|_| malformed())?;
    // Document types are refused by default, and entities with them.
    roxmltree::Document::parse(text.trim_start_matches('\u{feff}')).map_err(|_| malformed())
}

pub fn wanted(body: &[u8]) -> Result<Wanted, ApiError> {
    if body.is_empty() {
        return Ok(Wanted::Everything);
    }
    let document = parse(body)?;
    let root = document.root_element();
    if !root.has_tag_name((DAV, "propfind")) {
        return Err(malformed());
    }
    let Some(properties) = root
        .children()
        .find(|node| node.has_tag_name((DAV, "prop")))
    else {
        return Ok(Wanted::Everything);
    };
    Ok(Wanted::Named(
        properties.children().filter_map(name_of).collect(),
    ))
}

fn name_of(node: roxmltree::Node<'_, '_>) -> Option<(String, String)> {
    node.is_element().then(|| {
        (
            node.tag_name().namespace().unwrap_or_default().to_owned(),
            node.tag_name().name().to_owned(),
        )
    })
}

pub fn changes(body: &[u8]) -> Result<Vec<Change>, ApiError> {
    let document = parse(body)?;
    let root = document.root_element();
    if !root.has_tag_name((DAV, "propertyupdate")) {
        return Err(malformed());
    }
    Ok(root
        .children()
        .flat_map(|step| step.children())
        .filter(|node| node.has_tag_name((DAV, "prop")))
        .flat_map(|properties| properties.children())
        .filter_map(|node| {
            let (namespace, name) = name_of(node)?;
            Some(Change {
                namespace,
                name,
                value: node.text().map(str::to_owned),
            })
        })
        .collect())
}

/// What a client calls itself when it takes a lock. A lock to be shared
/// with others is refused: this server offers only exclusive ones, and
/// giving that instead would lock out the others it was meant to include.
pub fn lock_owner(body: &[u8]) -> Result<Option<String>, ApiError> {
    let document = parse(body)?;
    let root = document.root_element();
    if !root.has_tag_name((DAV, "lockinfo")) {
        return Err(malformed());
    }
    if root
        .descendants()
        .any(|node| node.has_tag_name((DAV, "shared")))
    {
        return Err(ApiError::forbidden("Only exclusive locks are offered."));
    }
    Ok(root
        .children()
        .find(|node| node.has_tag_name((DAV, "owner")))
        .map(|node| {
            node.descendants()
                .filter(|node| node.is_text())
                .filter_map(|node| node.text())
                .collect::<String>()
                .trim()
                .chars()
                .take(200)
                .collect()
        }))
}

// --- Encodings ---

/// For the inside of an element. A control character has no way to be
/// written in XML at all, and one in a file's name would otherwise make
/// the listing of its whole folder unreadable.
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\t' | '\n' | '\r' => out.push(character),
            other if other.is_control() || matches!(other, '\u{fffe}' | '\u{ffff}') => {
                out.push('\u{fffd}');
            }
            other => out.push(other),
        }
    }
    out
}

/// One name, for an address.
pub fn encode(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for byte in name.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

pub fn decode(raw: &str) -> Option<String> {
    let mut out = Vec::with_capacity(raw.len());
    let mut bytes = raw.bytes();
    while let Some(byte) = bytes.next() {
        if byte != b'%' {
            out.push(byte);
            continue;
        }
        let digit = |byte: Option<u8>| (byte? as char).to_digit(16);
        let (high, low) = (digit(bytes.next())?, digit(bytes.next())?);
        out.push((high * 16 + low) as u8);
    }
    String::from_utf8(out).ok()
}

const DAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// `Thu, 24 Dec 2026 06:12:49 GMT`, the only date format HTTP allows.
pub fn http_date(at: OffsetDateTime) -> String {
    let at = at.to_offset(time::UtcOffset::UTC);
    format!(
        "{}, {:02} {} {:04} {:02}:{:02}:{:02} GMT",
        DAYS[at.weekday().number_days_from_monday() as usize],
        at.day(),
        MONTHS[at.month() as usize - 1],
        at.year(),
        at.hour(),
        at.minute(),
        at.second()
    )
}

pub fn parse_http_date(raw: &str) -> Option<OffsetDateTime> {
    let mut parts = raw.trim().split_once(", ")?.1.split(' ');
    let day = parts.next()?.parse().ok()?;
    let month = parts.next()?;
    let month = MONTHS.iter().position(|name| *name == month)? as u8 + 1;
    let year = parts.next()?.parse().ok()?;
    let mut clock = parts.next()?.split(':').map(|part| part.parse::<u8>().ok());
    if parts.next()? != "GMT" {
        return None;
    }
    let date = time::Date::from_calendar_date(year, Month::try_from(month).ok()?, day).ok()?;
    let time = time::Time::from_hms(clock.next()??, clock.next()??, clock.next()??).ok()?;
    Some(date.with_time(time).assume_utc())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_survive_an_address_and_back() {
        for name in ["plain.txt", "a b&c?.txt", "100%.txt", "École/ü", "日本.jpg"] {
            let encoded = encode(name);
            assert!(encoded.is_ascii() && !encoded.contains('/'), "{encoded}");
            assert_eq!(decode(&encoded).as_deref(), Some(name));
        }
        assert_eq!(decode("%zz"), None);
        assert_eq!(decode("%ff"), None, "not text");
        assert_eq!(decode("%4"), None);
    }

    #[test]
    fn dates_survive_the_wire_and_back() {
        let at = OffsetDateTime::from_unix_timestamp(1_798_092_769).expect("time");
        assert_eq!(http_date(at), "Thu, 24 Dec 2026 06:12:49 GMT");
        assert_eq!(parse_http_date(&http_date(at)), Some(at));
        assert_eq!(parse_http_date("yesterday"), None);
    }

    #[test]
    fn a_document_cannot_declare_entities() {
        let bomb = br#"<!DOCTYPE x [<!ENTITY a SYSTEM "file:///etc/passwd">]>
            <propfind xmlns="DAV:"><prop><displayname>&a;</displayname></prop></propfind>"#;
        assert!(wanted(bomb).is_err());
    }
}
