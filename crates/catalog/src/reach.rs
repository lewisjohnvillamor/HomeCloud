//! How much of a library someone can see: all of it, or some folders.
//!
//! Every query that lists things takes a [`Reach`], so that one written
//! later cannot forget to ask (ADR 0013).

use homecloud_domain::identity::{ItemId, LibraryId, UserId};
use homecloud_storage::LibraryPath;
use sqlx::PgPool;

/// What part of a library a list may be drawn from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reach {
    Whole,
    /// Where the folders are now, each ending in `/`. Empty is nothing.
    Folders(Vec<String>),
}

impl Reach {
    /// The folders, as the query parameter [`within`] expects.
    pub fn bind(&self) -> Option<&[String]> {
        match self {
            Self::Whole => None,
            Self::Folders(folders) => Some(folders),
        }
    }

    pub fn is_whole(&self) -> bool {
        matches!(self, Self::Whole)
    }

    /// Whether this is one of the folders, or anywhere in one.
    pub fn covers(&self, path: &LibraryPath) -> bool {
        self.any(|folder| format!("{path}/").starts_with(folder))
    }

    /// Whether this is in one of the folders, and not a folder itself:
    /// what is in it is theirs to change, the folder is not.
    pub fn is_inside(&self, path: &LibraryPath) -> bool {
        self.any(|folder| path.to_string().starts_with(folder))
    }

    /// Whether anything put directly in this folder would be covered.
    pub fn covers_all_in(&self, folder: &LibraryPath) -> bool {
        self.is_whole() || (!folder.is_root() && self.covers(folder))
    }

    /// Whether this may be shown on the way to something: covered, or a
    /// folder that one of theirs is in.
    pub fn shows(&self, path: &LibraryPath) -> bool {
        path.is_root()
            || self.covers(path)
            || self.any(|folder| folder.starts_with(&format!("{path}/")))
    }

    fn any(&self, test: impl Fn(&str) -> bool) -> bool {
        match self {
            Self::Whole => true,
            Self::Folders(folders) => folders.iter().any(|folder| test(folder)),
        }
    }
}

/// The condition that a row is within the reach bound to `parameter`.
///
/// Only for rows that are not in the trash. A path names one live item,
/// but what is in the trash keeps the path it had, which may since have
/// been given to someone's new folder.
pub fn within(table: &str, parameter: u8) -> String {
    format!("(${parameter}::text[] IS NULL OR ({table}.relative_path || '/') ^@ ANY(${parameter}))")
}

/// Reads what part of a library someone can see. For a member only; it
/// answers "nothing" for anyone else.
pub async fn of(pool: &PgPool, user: UserId, library: LibraryId) -> Result<Reach, sqlx::Error> {
    let (whole, folders): (bool, Vec<String>) = sqlx::query_as(
        "SELECT COALESCE((SELECT whole_library FROM library_members
                           WHERE library_id = $1 AND user_id = $2), FALSE),
                ARRAY(SELECT f.relative_path || '/'
                        FROM member_folders g JOIN items f ON f.id = g.folder_id
                       WHERE g.library_id = $1 AND g.user_id = $2
                         AND f.library_id = $1 AND f.trashed_at IS NULL
                       ORDER BY f.relative_path)",
    )
    .bind(library.as_uuid())
    .bind(user.as_uuid())
    .fetch_one(pool)
    .await?;
    Ok(if whole {
        Reach::Whole
    } else {
        Reach::Folders(folders)
    })
}

/// Those of `items` that are in one of someone's folders, by the folders
/// they are really in. For the trash, where paths cannot be relied on.
pub async fn among(
    pool: &PgPool,
    user: UserId,
    library: LibraryId,
    items: &[ItemId],
) -> Result<std::collections::HashSet<ItemId>, sqlx::Error> {
    let ids: Vec<uuid::Uuid> = items.iter().map(|id| id.as_uuid()).collect();
    let rows: Vec<uuid::Uuid> = sqlx::query_scalar(
        "WITH RECURSIVE up AS (
             SELECT id AS item, id, parent_id FROM items WHERE id = ANY($3) AND library_id = $1
             UNION
             SELECT up.item, p.id, p.parent_id FROM items p JOIN up ON p.id = up.parent_id
         )
         SELECT DISTINCT up.item
           FROM up
           JOIN member_folders g ON g.folder_id = up.id
           JOIN items f ON f.id = g.folder_id
          WHERE g.library_id = $1 AND g.user_id = $2 AND f.trashed_at IS NULL",
    )
    .bind(library.as_uuid())
    .bind(user.as_uuid())
    .bind(&ids)
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().map(ItemId::from_uuid).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(path: &str) -> LibraryPath {
        LibraryPath::parse(path).expect("path")
    }

    #[test]
    fn a_folder_reaches_what_is_in_it_and_nothing_beside_it() {
        let reach = Reach::Folders(vec!["Family/2024/".into()]);
        for (path, covers, inside, shows) in [
            ("Family/2024/a.jpg", true, true, true),
            ("Family/2024/x/y", true, true, true),
            ("Family/2024", true, false, true),
            ("Family", false, false, true),
            ("Family/2024 private", false, false, false),
            ("Family/2023", false, false, false),
            ("Fam", false, false, false),
            ("family/2024/a.jpg", false, false, false),
        ] {
            let path = at(path);
            assert_eq!(reach.covers(&path), covers, "covers {path}");
            assert_eq!(reach.is_inside(&path), inside, "inside {path}");
            assert_eq!(reach.shows(&path), shows, "shows {path}");
        }
    }

    #[test]
    fn no_folders_is_nothing_and_not_everything() {
        let reach = Reach::Folders(Vec::new());
        assert!(!reach.covers(&at("a")));
        assert!(!reach.shows(&at("a")));
        assert!(reach.bind().is_some(), "an empty list is still a limit");
    }
}
