//! What a plan lacks before a round may start.

use std::{
    fmt,
    path::PathBuf,
};

use crate::plan::Name;

/// One thing that a plan lacks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Lack {
    /// What one wants to know.
    Question,
    /// When an arm is better than today's.
    Bar,
    /// A bar that every arm passes.
    LowBar,
    /// The one arm that asks what `co` asks today; how many there are.
    Today(usize),
    /// An arm beside today's.
    OtherWay,
    /// A case that says what counts as a hit, beside those kept back.
    Hit,
    /// A case whose design is right as it is, beside those kept back.
    Good,
    /// Two arms or two cases of one name.
    Twice(Name),
    /// A role of the company for an arm.
    Role {
        /// The arm.
        arm: Name,
        /// The role it names.
        role: String,
    },
    /// The files of an arm's steps.
    Steps(Name),
    /// Whether a case has a key or a design that is right: it says both, or neither.
    KeyOrGood(Name),
    /// The text of a file that is missing or empty.
    Text {
        /// Whose it is, and what it says.
        of: String,
        /// The file.
        file: PathBuf,
    },
    /// The code of a case: its folder is missing or empty.
    Code {
        /// The case.
        case: Name,
        /// The folder.
        folder: PathBuf,
    },
    /// A path inside the research's folder.
    Outside {
        /// Whose it is, and what it says.
        of: String,
        /// The path it names.
        path: PathBuf,
    },
}

impl fmt::Display for Lack {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Lack::Question => f.write_str("`question`: what do you want to know?"),
            Lack::Bar => f.write_str(
                "`[bar]`: how many points above today's must an arm's share of hits be, and how many may its share of \
                 false alarms be, for it to be better?",
            ),
            Lack::LowBar => f.write_str(
                "`hits_percent` under `[bar]` is 0, so every arm would be better than today's",
            ),
            Lack::Today(0) => f.write_str(
                "an `[[arm]]` with `asks = \"today\"`: without what co asks today no number has a meaning",
            ),
            Lack::Today(arms) => write!(
                f,
                "{arms} arms have `asks = \"today\"`: the others are held against one"
            ),
            Lack::OtherWay => {
                f.write_str("a second `[[arm]]`: which way is compared with today's?")
            }
            Lack::Hit => f.write_str(
                "a `[[case]]` with a `key` and without `decides`: what counts as a hit?",
            ),
            Lack::Good => f.write_str(
                "a `[[case]]` with `good = true` and without `decides`: only a design that is right as it is shows a \
                 false alarm",
            ),
            Lack::Twice(name) => write!(f, "`{name}` names two arms or two cases"),
            Lack::Role { arm, role } => {
                write!(f, "arm {arm}: the company has no role `{role}`")
            }
            Lack::Steps(arm) => write!(
                f,
                "arm {arm}: `asks` names no file: which question does it get?"
            ),
            Lack::KeyOrGood(case) => write!(
                f,
                "case {case}: either a `key`, which says what counts as a hit, or `good = true`"
            ),
            Lack::Text { of, file } => {
                write!(f, "{of}: {} is missing or empty", file.display())
            }
            Lack::Code { case, folder } => write!(
                f,
                "case {case}, the code that the agent reads: {} is missing or empty",
                folder.display()
            ),
            Lack::Outside { of, path } => write!(
                f,
                "{of}: {} does not lead into the research's folder",
                path.display()
            ),
        }
    }
}

/// All that a plan lacks, at least one thing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lacks(pub(crate) Vec<Lack>);

impl Lacks {
    /// Each of them.
    pub fn all(&self) -> &[Lack] {
        &self.0
    }
}

impl fmt::Display for Lacks {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().try_for_each(|lack| write!(f, "\n- {lack}"))
    }
}
