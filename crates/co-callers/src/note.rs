//! The first line of a commit's file: what the commit gave, or why it has no index. Two programs of one [`MAKER`] read each
//! other's files, so this form stands with what makes an index.
//!
//! [`MAKER`]: crate::MAKER

use crate::{
    Index,
    Limits,
    flows::FlowName,
    reader::Taken as _,
};
use co_core::Sha;
use jiff::Timestamp;
use serde::{
    Deserialize,
    Serialize,
};
use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt::{
        self,
        Display,
        Formatter,
    },
    ops::Not,
    path::PathBuf,
};

/// Why a commit gives no index, whenever this program reads it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Why {
    /// The repository holds no code that an index is made of: nobody has to do anything.
    NoCode,
    /// The commit is the head of a request that changes none of it: nobody has to do anything.
    Untouched,
    /// What stands in the way, in one sentence.
    Hindered(String),
}

impl Display for Why {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Why::NoCode => {
                f.write_str("this repository holds no code that can be read here")
            }
            Why::Untouched => {
                f.write_str("the change touches no code that can be read here")
            }
            Why::Hindered(why) => f.write_str(why),
        }
    }
}

/// Why a commit has no index.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum NoIndex {
    /// By the commit itself: no other try gives one.
    Never(Why),
    /// By something else, which may pass.
    NotNow {
        /// What, in one sentence.
        why: String,
        /// When it is tried again.
        again: Timestamp,
    },
}

impl NoIndex {
    /// Whether it is that a change touches no code.
    pub fn is_untouched(&self) -> bool {
        matches!(self, NoIndex::Never(Why::Untouched))
    }

    pub(crate) fn into_why(self) -> Why {
        match self {
            NoIndex::Never(why) => why,
            NoIndex::NotNow { why, again } => {
                Why::Hindered(format!("{why}; the next try is at {again:.0}"))
            }
        }
    }
}

/// What a commit gave.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Reading {
    /// An index, which stands behind this.
    Index {
        /// What the commit itself keeps the compiler from reading, a clause each, with why.
        unread: BTreeMap<String, String>,
        /// The same of what needs a folder that the commit's own `.gitignore` keeps out of it.
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
        ignored: BTreeMap<String, String>,
        /// When it is made again, where something that may pass kept a part out of it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        again: Option<Timestamp>,
        /// Where a program would stand that reads more of it. It is made again once one does.
        #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
        absent: BTreeSet<PathBuf>,
        /// What is missing from it, a sentence each, where it is made again.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        lacks: Vec<String>,
        /// Whether it names nothing that anybody calls, since the code was not read.
        #[serde(default, skip_serializing_if = "Not::not")]
        bare: bool,
    },
    /// None.
    None(NoIndex),
}

/// How many tries a good reading, or changed settings, bring a lost commit before its time. After that it waits for its time.
pub(crate) const EARLY: u32 = 5;

/// By what a commit that waits is due.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Conditions {
    /// How much a build may take.
    pub limits: Limits,
    /// When the cause of a lost reading was last seen gone; none where it never was.
    pub mended: Option<Timestamp>,
}

/// That the last try was lost, for a cause that is not the commit's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lost {
    /// When.
    pub at: Timestamp,
    /// How many of the tries that were lost came before their time: [`Note::tries`] leaves them out.
    #[serde(default)]
    pub early: u32,
}

/// The first line of a commit's file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Note {
    /// For the head of a request, the commit where its branch began, which it is compared with.
    pub base: Option<Sha>,
    /// For the head of a request that touches no code, what the request went into as that was found: a branch, or the commit
    /// that a change was opened from. An older version kept none.
    pub into: Option<String>,
    /// What else requests with that head went into as the same was found.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub also_into: BTreeSet<String>,
    /// How many tries, one after the other, something ended that may pass.
    #[serde(default)]
    pub tries: u32,
    /// Where the last try was lost. An older version kept none, and passes this over.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lost: Option<Lost>,
    /// How much the last build of it might take.
    #[serde(default, skip_serializing_if = "Limits::is_usual")]
    pub limits: Limits,
    /// The files that hold the code of its crates: as long as this names one, it stays.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub(crate) flows: BTreeSet<FlowName>,
    /// What the commit gave.
    pub reading: Reading,
}

impl Reading {
    /// What stands before `index` in its file, where it is made again at `again`, if that is given.
    pub(crate) fn of(index: &Index, again: Option<Timestamp>) -> Reading {
        Reading::Index {
            unread: index.unread.clone(),
            ignored: index.ignored.clone(),
            again,
            absent: index.absent.clone(),
            lacks: index.lacks_now(),
            bare: index.items.is_empty()
                && !(index.unread.is_empty() && index.ignored.is_empty()),
        }
    }

    /// Whether a build that may take more could give more.
    pub(crate) fn is_short(&self) -> bool {
        match self {
            Reading::None(NoIndex::Never(why)) => matches!(why, Why::Hindered(_)),
            Reading::None(NoIndex::NotNow { .. }) => true,
            Reading::Index { unread, lacks, .. } => {
                !unread.is_empty() || !lacks.is_empty()
            }
        }
    }

    /// When another try comes, where one does.
    pub(crate) fn again(&self) -> Option<Timestamp> {
        match self {
            Reading::None(NoIndex::NotNow { again, .. }) => Some(*again),
            Reading::None(NoIndex::Never(_)) => None,
            Reading::Index { again, .. } => *again,
        }
    }

    /// Whether another try is to come.
    pub(crate) fn waits(&self) -> bool {
        self.again().is_some()
    }
}

impl Note {
    /// Whether the commit is to be read again at `now`, by the `conditions` of its shelf.
    pub fn is_due(&self, now: Timestamp, conditions: Conditions) -> bool {
        let Conditions { limits, mended } = conditions;
        if limits.allow_more_than(self.limits) && self.reading.is_short()
            || self.is_freed(mended)
        {
            return true;
        }
        match &self.reading {
            Reading::None(NoIndex::NotNow { again, .. }) => *again <= now,
            Reading::None(NoIndex::Never(_)) => false,
            Reading::Index { again, absent, .. } => {
                again.is_some_and(|again| again <= now)
                    || absent.iter().any(|place| place.is_taken())
            }
        }
    }

    /// Whether the next try comes before its time: the last one was lost before the cause was `mended`, and early tries are left. One
    /// that was given up after a loss is freed too.
    pub(crate) fn is_freed(&self, mended: Option<Timestamp>) -> bool {
        self.lost
            .zip(mended)
            .is_some_and(|(lost, mended)| lost.early < EARLY && lost.at < mended)
    }

    /// Whether its index stays as it is at `now`, until another try.
    pub(crate) fn is_put_off(&self, now: Timestamp) -> bool {
        matches!(&self.reading, Reading::Index { again: Some(again), .. } if *again > now)
    }

    /// Whether it was not read for something that may pass, and another try comes.
    pub(crate) fn is_tried_again(&self) -> bool {
        matches!(self.reading, Reading::None(NoIndex::NotNow { .. }))
    }

    /// Whether it was not read, as the head of a request that touches no code.
    pub fn is_untouched(&self) -> bool {
        matches!(&self.reading, Reading::None(why) if why.is_untouched())
    }

    /// Whether that was found, and never as a request of it went into `into`.
    pub fn is_untouched_elsewhere(&self, into: &str) -> bool {
        self.is_untouched()
            && self.into.as_deref() != Some(into)
            && !self.also_into.contains(into)
    }

    /// Whether that was found by another commit than `base`, which it is asked about now: it tells nothing then. A commit
    /// that a change starts from is compared with none.
    pub(crate) fn is_untouched_since_another(&self, base: Option<&Sha>) -> bool {
        // An older version kept no commit beside it.
        self.is_untouched()
            && base.is_none_or(|base| self.base.as_ref().is_some_and(|by| by != base))
    }

    /// Whether the commit itself keeps a part out of its index, so that a change of a setting alone may bring that.
    pub(crate) fn lacks_part(&self) -> bool {
        matches!(
            &self.reading,
            Reading::Index { unread, ignored, .. } if !unread.is_empty() || !ignored.is_empty()
        )
    }

    /// Whether an index stands behind it that names what somebody may call.
    pub(crate) fn names_callers(&self) -> bool {
        matches!(self.reading, Reading::Index { bare: false, .. })
    }

    /// Whether an index stands behind it.
    pub fn has_index(&self) -> bool {
        matches!(self.reading, Reading::Index { .. })
    }
}

impl Note {
    /// The note as the first line of its file, with what ends that.
    pub fn written(self) -> serde_json::Result<Vec<u8>> {
        let mut line = serde_json::to_vec(&Written::V1(self))?;
        line.push(b'\n');
        Ok(line)
    }

    /// The note that the first line of a file holds.
    pub fn read(line: &[u8]) -> serde_json::Result<Note> {
        let Written::V1(note) = serde_json::from_slice(line)?;
        Ok(note)
    }
}

/// The form of a commit's file.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum Written {
    /// The note as JSON on the first line, and the index behind it.
    V1(Note),
}
