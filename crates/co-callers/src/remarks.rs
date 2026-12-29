//! What clippy says of a commit, as it answers for a push: each warning is refused there, as each error is.

use std::collections::BTreeSet;

use serde::{
    Deserialize,
    Serialize,
};

/// How many bytes the texts of one commit may take together. What is beyond is counted.
const MOST: usize = 1024 * 1024;

/// What clippy says of the code of a commit. A commit is clean where it holds nothing.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Remarks {
    /// Each warning and each error, as the compiler shows it.
    pub said: BTreeSet<String>,
    /// How many more there are.
    pub more: usize,
    /// What it did not look at for a fault of the commit, a clause each with why. Behind a crate that does not compile stand
    /// those that need it.
    pub unread: BTreeSet<String>,
}

impl Remarks {
    /// Those of a commit of which nothing compiles, and `why`.
    pub(crate) fn nothing_read(why: String) -> Remarks {
        Remarks {
            unread: BTreeSet::from([why]),
            ..Remarks::default()
        }
    }

    /// Whether clippy looked at all of the commit and has nothing against it.
    pub fn is_clean(&self) -> bool {
        self.said.is_empty() && self.more == 0 && self.unread.is_empty()
    }

    /// Takes in `text`, which another crate may have given too: a library is compiled with its tests and without them.
    pub(crate) fn hear(&mut self, text: &str) {
        if self.said.contains(text) {
            return;
        }
        let held: usize = self.said.iter().map(String::len).sum();
        if held + text.len() > MOST {
            self.more += 1;
        } else {
            self.said.insert(text.to_owned());
        }
    }

    /// Takes in those of another workspace.
    pub(crate) fn join(&mut self, other: Remarks) {
        for text in &other.said {
            self.hear(text);
        }
        self.more += other.more;
        self.unread.extend(other.unread);
    }
}
