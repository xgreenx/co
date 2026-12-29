//! What clippy says of a commit, as it answers for a push: each warning is refused there, as each error is.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt,
    path::{
        Path,
        PathBuf,
    },
};

use serde::{
    Deserialize,
    Serialize,
};

/// How many bytes the texts of one commit may take together, and as many the remarks that offer a rewrite. A text beyond is
/// counted, such a remark is left out.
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
    /// The same of what the check of a push does not look at: a warning, an error or a gap in another workspace of the commit.
    #[serde(default)]
    pub beside: BTreeSet<String>,
    /// The compiler's remarks, as data, that offer a rewrite which is right as it is, by the folder of their workspace in the
    /// repository: from there they name each file.
    #[serde(default)]
    pub offers: BTreeMap<PathBuf, BTreeSet<String>>,
}

impl Remarks {
    /// Those of a commit of which nothing compiles, and `why`.
    pub fn nothing_read(why: String) -> Remarks {
        Remarks {
            unread: BTreeSet::from([why]),
            ..Remarks::default()
        }
    }

    /// Whether clippy looked at all that the check of a push does, and has nothing against it.
    pub fn is_clean(&self) -> bool {
        self.said.is_empty() && self.more == 0 && self.unread.is_empty()
    }

    /// These, and beside them what `all`, of which they are a part, has more.
    pub(crate) fn with_beside(mut self, all: Remarks) -> Remarks {
        let texts = all.said.into_iter().chain(all.unread);
        self.beside = texts
            .filter(|text| !self.said.contains(text) && !self.unread.contains(text))
            .collect();
        self
    }

    /// Its lines in the log of a check that refuses each warning.
    pub fn refused(&self) -> impl fmt::Display {
        fmt::from_fn(|f| {
            for text in &self.said {
                match text.strip_prefix("warning") {
                    Some(rest) => writeln!(f, "error{rest}")?,
                    None => writeln!(f, "{text}")?,
                }
            }
            for text in &self.unread {
                writeln!(f, "error: not looked at: {text}")?;
            }
            match self.more {
                0 => {}
                more => writeln!(f, "error: {more} more are not shown")?,
            }
            for text in &self.beside {
                writeln!(
                    f,
                    "note: in another workspace, which refuses nothing: {text}"
                )?;
            }
            Ok(())
        })
    }

    /// Takes in `text`, which another crate may have given too: a library is compiled with its tests and without them.
    /// Whether it is one more of those that are kept.
    pub(crate) fn hear(&mut self, text: &str) -> bool {
        if self.said.contains(text) {
            return false;
        }
        let held: usize = self.said.iter().map(String::len).sum();
        if held + text.len() > MOST {
            self.more += 1;
            return false;
        }
        self.said.insert(text.to_owned())
    }

    /// Takes in `remark`, by which the compiler offers a rewrite in the workspace at `folder`.
    pub(crate) fn offer(&mut self, folder: &Path, remark: &str) {
        let held: usize = self.offers.values().flatten().map(String::len).sum();
        if held + remark.len() <= MOST {
            let remarks = self.offers.entry(folder.to_owned()).or_default();
            remarks.insert(remark.to_owned());
        }
    }

    /// Takes in those of another workspace.
    pub(crate) fn join(&mut self, other: Remarks) {
        for text in &other.said {
            self.hear(text);
        }
        self.more += other.more;
        self.unread.extend(other.unread);
        for (folder, remarks) in &other.offers {
            for remark in remarks {
                self.offer(folder, remark);
            }
        }
    }
}
