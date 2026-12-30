//! Request 9 as its author lets it go: the take of its row A, the link to that row, and the let-go that hands both on.

use std::collections::BTreeMap;

use co_core::{
    ChangeName,
    Left,
    PrRow,
    TakeSaid,
    Taken,
};
use co_fixtures::tasks::{
    URL,
    pull,
};

const AUTHOR: &str = "dry-developer";
const ROW: &str = "A";

/// What the staffed task's log says of it, in this order.
pub(crate) struct LetGo {
    pub(crate) taken: Taken,
    pub(crate) row: PrRow,
    pub(crate) left: Left,
}

impl LetGo {
    pub(crate) fn new() -> LetGo {
        let handed: BTreeMap<ChangeName, String> =
            [(pull(URL).into(), AUTHOR.to_owned())].into();
        LetGo {
            taken: Taken {
                role: "developer".to_owned(),
                member: "local_developer".to_owned(),
                name: AUTHOR.to_owned(),
                row: ROW.to_owned(),
                repos: Vec::new(),
                word: None,
                goes_on: false,
                leaves: None,
                said: TakeSaid::default(),
            },
            row: PrRow {
                url: pull(URL).into(),
                row: ROW.to_owned(),
                beside: Vec::new(),
            },
            left: Left {
                name: AUTHOR.to_owned(),
                row: ROW.to_owned(),
                waits: Vec::new(),
                branch: None,
                done: String::new(),
                left: "answer the changes".to_owned(),
                tried: String::new(),
                known: String::new(),
                changes: String::new(),
                because: Some("is on the next piece".to_owned()),
                back: None,
                handed_on: handed.into(),
            },
        }
    }
}
