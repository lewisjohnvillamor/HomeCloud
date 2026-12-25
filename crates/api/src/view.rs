//! Wire representations of catalog objects.
//!
//! Kept separate from the domain types so a change to the database or to
//! internal structure does not silently change the API contract.

use homecloud_catalog::Item;
use serde::Serialize;

#[derive(Debug, Serialize)]
pub struct ItemView {
    pub id: String,
    pub name: String,
    pub path: String,
    pub kind: &'static str,
    pub size_bytes: i64,
    pub content_type: Option<String>,
    /// RFC 3339, or absent when the filesystem did not report one.
    pub modified_at: Option<String>,
    /// When the picture was taken, as the camera recorded it. Absent for
    /// anything that is not a photo, and for photos that never said.
    pub taken_at: Option<String>,
    /// The camera, as one line: "Fujifilm X100V".
    pub camera: Option<String>,
    /// Where the picture was taken. Present for a library's own members
    /// and deliberately absent from anything a share link produces — a
    /// link handed to a stranger must not carry someone's address.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub latitude: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub longitude: Option<f64>,
    /// How large the picture is, turned the right way up. Absent until
    /// its header has been read, and for anything that is not a picture.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub width: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub height: Option<i32>,
    /// Whether the Photos view should show this item as a still.
    pub is_image: bool,
    /// Whether it is a video, which the UI marks and plays rather than
    /// showing as a picture.
    pub is_video: bool,
    pub trashed: bool,
}

impl ItemView {
    /// A stand-in for a shared album that has nothing in it.
    ///
    /// The response shape does not change for one kind of link, so an
    /// empty album answers with its own name rather than with nothing.
    pub fn empty_album(name: &str) -> Self {
        Self {
            id: String::new(),
            name: name.to_owned(),
            path: name.to_owned(),
            kind: "folder",
            size_bytes: 0,
            content_type: None,
            modified_at: None,
            taken_at: None,
            camera: None,
            latitude: None,
            longitude: None,
            width: None,
            height: None,
            is_image: false,
            is_video: false,
            trashed: false,
        }
    }

    /// What someone with no place in the library may know of an item: not
    /// where it was taken, and not which folders it is in.
    pub fn for_outsider(self) -> Self {
        let mut view = self.without_location();
        view.path = view.name.clone();
        view
    }

    /// The same item with its location removed.
    ///
    /// Everything a share link produces goes through this. Where a photo
    /// was taken is, for most libraries, where somebody lives, and a
    /// link handed to a stranger must not carry it.
    pub fn without_location(mut self) -> Self {
        self.latitude = None;
        self.longitude = None;
        self
    }
}

impl From<&Item> for ItemView {
    fn from(item: &Item) -> Self {
        Self {
            id: item.id.to_string(),
            name: item.name.clone(),
            path: item.path.to_string(),
            kind: item.kind.as_str(),
            size_bytes: item.size_bytes,
            content_type: item.content_type.clone(),
            modified_at: item.modified_at.and_then(rfc3339),
            taken_at: item.taken_at.and_then(rfc3339),
            camera: item.camera.clone(),
            latitude: item.latitude,
            longitude: item.longitude,
            width: item.picture_size.map(|(width, _)| width),
            height: item.picture_size.map(|(_, height)| height),
            is_image: item.is_image(),
            is_video: item.is_video(),
            trashed: item.trashed_at.is_some(),
        }
    }
}

fn rfc3339(value: time::OffsetDateTime) -> Option<String> {
    value
        .format(&time::format_description::well_known::Rfc3339)
        .ok()
}

pub fn items(items: &[Item]) -> Vec<ItemView> {
    items.iter().map(ItemView::from).collect()
}

/// A search result: the item, plus why it matched.
///
/// The snippet is server-highlighted with `<<` and `>>` markers rather
/// than HTML, so a client renders the emphasis itself and no markup from
/// a user's document can reach the page.
#[derive(Debug, Serialize)]
pub struct SearchResultView {
    #[serde(flatten)]
    pub item: ItemView,
    pub matched: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub snippet: Option<String>,
    /// What a model recognised in the picture, when that matched the
    /// search. Inferred, and labelled as such by the interface.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub objects: Vec<String>,
}
