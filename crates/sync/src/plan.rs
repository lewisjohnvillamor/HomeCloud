//! Deciding what to do, apart from doing it.
//!
//! Three things are compared for every path: what is here, what is on the
//! server, and what both were when they last agreed. Without the third, a
//! file on one side only could equally be new there or deleted here.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

/// A local file, cheaply. Any ordinary write changes one of these.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Local {
    pub size: u64,
    pub modified_ns: i128,
}

/// A file on the server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Remote {
    pub etag: String,
    pub size: u64,
    /// Nanoseconds since 1970, when the server says as much.
    pub modified_ns: Option<i128>,
}

/// Both sides of a file at the moment they were last the same.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Agreed {
    pub local: Local,
    pub etag: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// Send it. `replacing` is the version it goes over, and nothing else:
    /// if the server has moved on since, the server refuses.
    Upload {
        replacing: Option<String>,
    },
    Download,
    /// Gone here, and unchanged on the server since.
    DeleteRemote {
        etag: String,
    },
    /// Gone on the server, and unchanged here since.
    SetAsideLocal,
    /// Changed on both sides, or on both and never compared.
    Reconcile,
    /// Gone from both.
    Forget,
}

/// What each path needs. Paths already the same are left out.
pub fn plan(
    local: &BTreeMap<String, Local>,
    remote: &BTreeMap<String, Remote>,
    agreed: &BTreeMap<String, Agreed>,
) -> BTreeMap<String, Step> {
    let paths: BTreeSet<&String> = local
        .keys()
        .chain(remote.keys())
        .chain(agreed.keys())
        .collect();

    paths
        .into_iter()
        .filter_map(|path| {
            decide(local.get(path), remote.get(path), agreed.get(path))
                .map(|step| (path.clone(), step))
        })
        .collect()
}

fn decide(local: Option<&Local>, remote: Option<&Remote>, agreed: Option<&Agreed>) -> Option<Step> {
    match (local, remote, agreed) {
        (None, None, None) => None,
        (None, None, Some(_)) => Some(Step::Forget),

        // Never seen before, on one side or both.
        (Some(_), None, None) => Some(Step::Upload { replacing: None }),
        (None, Some(_), None) => Some(Step::Download),
        (Some(_), Some(_), None) => Some(Step::Reconcile),

        // Gone from one side. An edit outlives a deletion: the person who
        // changed it wanted it, and it can always be deleted again.
        (Some(here), None, Some(was)) if *here == was.local => Some(Step::SetAsideLocal),
        (Some(_), None, Some(_)) => Some(Step::Upload { replacing: None }),
        (None, Some(there), Some(was)) if there.etag == was.etag => Some(Step::DeleteRemote {
            etag: there.etag.clone(),
        }),
        (None, Some(_), Some(_)) => Some(Step::Download),

        (Some(here), Some(there), Some(was)) => {
            match (*here == was.local, there.etag == was.etag) {
                (true, true) => None,
                (false, true) => Some(Step::Upload {
                    replacing: Some(there.etag.clone()),
                }),
                (true, false) => Some(Step::Download),
                (false, false) => Some(Step::Reconcile),
            }
        }
    }
}

/// Fewest files going at once worth stopping for.
const MANY: usize = 20;

/// Whether so much would be removed that something is probably wrong: an
/// unplugged disk or an empty mount looks exactly like someone deleting
/// everything. Returns which side would lose how many.
pub fn alarming(steps: &BTreeMap<String, Step>, agreed: usize) -> Option<(&'static str, usize)> {
    let count = |wanted: fn(&Step) -> bool| steps.values().filter(|step| wanted(step)).count();
    let removals = [
        (
            "on the server",
            count(|step| matches!(step, Step::DeleteRemote { .. })),
        ),
        ("here", count(|step| matches!(step, Step::SetAsideLocal))),
    ];
    removals
        .into_iter()
        // All of them is alarming however few there were.
        .find(|(_, going)| {
            *going > 0 && (*going == agreed && agreed > 1 || *going >= MANY && going * 2 > agreed)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn here(size: u64) -> Local {
        Local {
            size,
            modified_ns: 1,
        }
    }
    fn there(etag: &str) -> Remote {
        Remote {
            etag: etag.to_owned(),
            size: 1,
            modified_ns: None,
        }
    }
    fn was(size: u64, etag: &str) -> Agreed {
        Agreed {
            local: here(size),
            etag: etag.to_owned(),
        }
    }

    #[test]
    fn every_combination_has_one_answer_and_no_edit_is_ever_dropped() {
        let upload = |replacing: Option<&str>| {
            Some(Step::Upload {
                replacing: replacing.map(str::to_owned),
            })
        };
        let cases = [
            (Some(here(1)), Some(there("a")), Some(was(1, "a")), None),
            (
                Some(here(2)),
                Some(there("a")),
                Some(was(1, "a")),
                upload(Some("a")),
            ),
            (
                Some(here(1)),
                Some(there("b")),
                Some(was(1, "a")),
                Some(Step::Download),
            ),
            (
                Some(here(2)),
                Some(there("b")),
                Some(was(1, "a")),
                Some(Step::Reconcile),
            ),
            (Some(here(1)), None, None, upload(None)),
            (None, Some(there("a")), None, Some(Step::Download)),
            (Some(here(1)), Some(there("a")), None, Some(Step::Reconcile)),
            // Deleted on one side, untouched on the other.
            (
                Some(here(1)),
                None,
                Some(was(1, "a")),
                Some(Step::SetAsideLocal),
            ),
            (
                None,
                Some(there("a")),
                Some(was(1, "a")),
                Some(Step::DeleteRemote {
                    etag: "a".to_owned(),
                }),
            ),
            // Deleted on one side, edited on the other: the edit stays.
            (Some(here(2)), None, Some(was(1, "a")), upload(None)),
            (
                None,
                Some(there("b")),
                Some(was(1, "a")),
                Some(Step::Download),
            ),
            (None, None, Some(was(1, "a")), Some(Step::Forget)),
        ];
        for (local, remote, agreed, expected) in cases {
            assert_eq!(
                decide(local.as_ref(), remote.as_ref(), agreed.as_ref()),
                expected,
                "{local:?} {remote:?} {agreed:?}"
            );
        }
    }

    #[test]
    fn losing_everything_at_once_is_questioned() {
        let steps = |n: usize| -> BTreeMap<String, Step> {
            (0..n)
                .map(|i| {
                    (
                        i.to_string(),
                        Step::DeleteRemote {
                            etag: "a".to_owned(),
                        },
                    )
                })
                .collect()
        };
        assert_eq!(
            alarming(&steps(3), 3),
            Some(("on the server", 3)),
            "a disk that is not there"
        );
        assert_eq!(
            alarming(&steps(1), 1),
            None,
            "deleting an only file is ordinary"
        );
        assert_eq!(
            alarming(&steps(30), 1_000),
            None,
            "clearing out a folder is ordinary"
        );
        assert_eq!(alarming(&steps(600), 1_000), Some(("on the server", 600)));
        assert_eq!(alarming(&steps(5), 8), None);
    }
}
