//! Locks a program holds on a file while it has it open.
//!
//! In process, like the sign-in throttle: a lock says that something is
//! being edited now, and a restart ends every connection that could have
//! been editing it. macOS mounts a drive read-only without locks, and
//! Office will not edit a file it cannot lock.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use homecloud_domain::identity::{LibraryId, UserId};

/// A library, and a path in it.
pub type Key = (LibraryId, String);

const DEFAULT_SECONDS: u64 = 10 * 60;
/// Clients renew while a file is open, so a program that crashed holds
/// others up for no longer than this.
const MAX_SECONDS: u64 = 60 * 60;
/// Bounded, so asking for locks cannot fill memory.
const MAX_LOCKS: usize = 10_000;

#[derive(Debug, Clone)]
pub struct Lock {
    pub token: String,
    /// Whatever the client called itself, given back to clients.
    pub owner: Option<String>,
    pub whole_folder: bool,
    pub seconds: u64,
    user: UserId,
    until: Instant,
}

#[derive(Debug, Default)]
pub struct Locks {
    held: Mutex<HashMap<Key, Lock>>,
}

/// Whether an `If` header carries exactly this token. With its brackets:
/// one that only begins the same is a different token.
fn presents(header: &str, token: &str) -> bool {
    header.contains(&format!("<{token}>"))
}

/// Whether `path` is somewhere inside `folder`.
fn inside(path: &str, folder: &str) -> bool {
    folder.is_empty()
        || path
            .strip_prefix(folder)
            .is_some_and(|rest| rest.starts_with('/'))
}

/// One parenthesised list: `Not <token> ["etag"]`, all of which must be
/// true. Anything that cannot be read is false, so an `If` this does not
/// understand refuses the change rather than waving it through.
fn list_holds(list: &str, is_held: &impl Fn(&str) -> bool, etag: Option<&str>) -> bool {
    let mut rest = list.trim();
    if rest.is_empty() {
        return false;
    }
    while !rest.is_empty() {
        let negated = rest.starts_with("Not");
        rest = rest.strip_prefix("Not").unwrap_or(rest).trim_start();
        let (close, is_token) = match rest.chars().next() {
            Some('<') => ('>', true),
            Some('[') => (']', false),
            _ => return false,
        };
        let Some((value, after)) = rest[1..].split_once(close) else {
            return false;
        };
        let holds = if is_token {
            is_held(value)
        } else {
            etag == Some(value.trim_start_matches("W/"))
        };
        if holds == negated {
            return false;
        }
        rest = after.trim_start();
    }
    true
}

impl Locks {
    fn live(&self) -> MutexGuard<'_, HashMap<Key, Lock>> {
        let mut held = self
            .held
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let now = Instant::now();
        held.retain(|_, lock| lock.until > now);
        held
    }

    /// The locks that apply to one path: its own, or a folder's above it.
    pub fn covering(&self, key: &Key) -> Vec<Lock> {
        self.live()
            .iter()
            .filter(|((library, path), lock)| {
                *library == key.0 && (*path == key.1 || (lock.whole_folder && inside(&key.1, path)))
            })
            .map(|(_, lock)| lock.clone())
            .collect()
    }

    /// Whether this person may change what is at `key`: everything locked
    /// there, above it or inside it is theirs, and they said so.
    pub fn allows(&self, key: &Key, user: UserId, presented: &str) -> bool {
        self.live()
            .iter()
            .filter(|((library, path), lock)| {
                *library == key.0
                    && (*path == key.1
                        || inside(path, &key.1)
                        || (lock.whole_folder && inside(&key.1, path)))
            })
            .all(|(_, lock)| lock.user == user && presents(presented, &lock.token))
    }

    /// Whether an `If` header holds: some list in it, all of whose
    /// conditions are true. A lock's token is true while it is held, and
    /// an etag while the file is still that version.
    ///
    /// This is what stops a program saving over changes it has not seen:
    /// its lock ran out, or the file is not the one it opened.
    pub fn condition(&self, library: LibraryId, header: &str, etag: Option<&str>) -> bool {
        let held = self.live();
        let is_held = |token: &str| {
            held.iter()
                .any(|((of, _), lock)| *of == library && lock.token == token)
        };
        header
            .split('(')
            .skip(1)
            .filter_map(|rest| rest.split_once(')').map(|(list, _)| list))
            .any(|list| list_holds(list, &is_held, etag))
    }

    pub fn take(
        &self,
        key: Key,
        user: UserId,
        owner: Option<String>,
        whole_folder: bool,
        seconds: Option<u64>,
    ) -> Option<Lock> {
        let mut held = self.live();
        if held.len() >= MAX_LOCKS || held.contains_key(&key) {
            return None;
        }
        let seconds = seconds.unwrap_or(DEFAULT_SECONDS).clamp(1, MAX_SECONDS);
        let lock = Lock {
            token: format!("urn:uuid:{}", uuid::Uuid::new_v4()),
            owner,
            whole_folder,
            seconds,
            user,
            until: Instant::now() + Duration::from_secs(seconds),
        };
        held.insert(key, lock.clone());
        Some(lock)
    }

    pub fn refresh(
        &self,
        key: &Key,
        user: UserId,
        presented: &str,
        seconds: Option<u64>,
    ) -> Option<Lock> {
        let mut held = self.live();
        let lock = held
            .iter_mut()
            .find(|((library, path), lock)| {
                *library == key.0
                    && (*path == key.1 || (lock.whole_folder && inside(&key.1, path)))
                    && lock.user == user
                    && presents(presented, &lock.token)
            })
            .map(|(_, lock)| lock)?;
        lock.seconds = seconds.unwrap_or(DEFAULT_SECONDS).clamp(1, MAX_SECONDS);
        lock.until = Instant::now() + Duration::from_secs(lock.seconds);
        Some(lock.clone())
    }

    pub fn release(&self, key: &Key, user: UserId, token: &str) -> bool {
        let mut held = self.live();
        let found = held
            .iter()
            .find(|((library, _), lock)| {
                *library == key.0 && lock.user == user && lock.token == token
            })
            .map(|(key, _)| key.clone());
        found.is_some_and(|key| held.remove(&key).is_some())
    }

    /// Drops the locks on something that is no longer there.
    pub fn forget(&self, key: &Key) {
        self.live().retain(|(library, path), _| {
            *library != key.0 || (*path != key.1 && !inside(path, &key.1))
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_condition_holds_only_when_all_of_one_list_does() {
        let locks = Locks::default();
        let library = LibraryId::from_uuid(uuid::Uuid::new_v4());
        let user = UserId::from_uuid(uuid::Uuid::new_v4());
        let token = locks
            .take((library, "a".to_owned()), user, None, false, None)
            .expect("lock")
            .token;
        let holds = |header: &str| locks.condition(library, header, Some("\"v1\""));

        assert!(holds(&format!("(<{token}>)")));
        assert!(holds(&format!("(<{token}> [\"v1\"])")));
        assert!(holds(&format!("</dav/Home/a> (<{token}>)")));
        assert!(holds("(<urn:uuid:other>) (Not <DAV:no-lock> [\"v1\"])"));
        assert!(
            !holds(&format!("(<{token}> [\"v2\"])")),
            "not the version it opened"
        );
        assert!(!holds("(<urn:uuid:other>)"), "a lock that ran out");
        assert!(!holds(&format!("(Not <{token}>)")));
        assert!(!holds("nonsense") && !holds("()") && !holds("(<unclosed"));
    }

    #[test]
    fn a_lock_covers_its_file_its_folder_and_nothing_beside_it() {
        let locks = Locks::default();
        let library = LibraryId::from_uuid(uuid::Uuid::new_v4());
        let [ada, grace] = [(); 2].map(|()| UserId::from_uuid(uuid::Uuid::new_v4()));
        let key = |path: &str| (library, path.to_owned());

        let lock = locks
            .take(key("work/plan.docx"), ada, None, false, None)
            .expect("lock");
        let hers = format!("(<{}>)", lock.token);

        assert!(!locks.allows(&key("work/plan.docx"), grace, ""));
        assert!(
            !locks.allows(&key("work/plan.docx"), ada, ""),
            "another of her own programs"
        );
        let longer = format!("(<{}x>) (Not <DAV:no-lock>)", lock.token);
        assert!(!locks.allows(&key("work/plan.docx"), ada, &longer));
        assert!(locks.allows(&key("work/plan.docx"), ada, &hers));
        assert!(
            !locks.allows(&key("work/plan.docx"), grace, &hers),
            "a token is not a password"
        );
        assert!(
            !locks.allows(&key("work"), grace, ""),
            "deleting the folder would delete the file"
        );
        assert!(locks.allows(&key("work/plan.docx.bak"), grace, ""));
        assert!(locks.allows(&key("working"), grace, ""));

        assert!(!locks.release(&key("work/plan.docx"), grace, &lock.token));
        assert!(locks.release(&key("work/plan.docx"), ada, &lock.token));
        assert!(locks.allows(&key("work/plan.docx"), grace, ""));
    }
}
