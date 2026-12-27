//! What a check of the knowledge found: an error that fails it, or a warning.

use std::fmt::{
    self,
    Display,
    Formatter,
};

/// How much a finding weighs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    /// It fails the check.
    Error,
    /// It is printed, and the check passes.
    Warning,
}

/// Which check found it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Check {
    /// A record file that is no record.
    Schema,
    /// A link in the knowledge root.
    Link,
    /// A playbook's shape, quotes or citations.
    Playbook,
    /// A record's citation.
    Citations,
    /// A record citing no file line.
    Caps,
    /// A record superseding an unknown record, or a cycle.
    Supersedes,
    /// One fact in two repositories.
    Promotion,
    /// Two records on one key.
    KeyClash,
    /// A record or item saying what another says.
    Duplicate,
    /// Two records on one subject, one negated.
    Polarity,
    /// Two records sharing most words.
    Overlap,
    /// A playbook of a repository the check cannot clone.
    PrivateRepo,
    /// A merged record edited, deleted or moved.
    Immutable,
    /// No rule file read.
    Rules,
    /// A base the history lacks.
    Base,
}

impl Display for Check {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Check::Schema => "schema",
            Check::Link => "link",
            Check::Playbook => "playbook",
            Check::Citations => "citations",
            Check::Caps => "caps",
            Check::Supersedes => "supersedes",
            Check::Promotion => "promotion",
            Check::KeyClash => "key clash",
            Check::Duplicate => "duplicate",
            Check::Polarity => "polarity",
            Check::Overlap => "overlap",
            Check::PrivateRepo => "private repo",
            Check::Immutable => "immutable",
            Check::Rules => "rules",
            Check::Base => "base",
        })
    }
}

/// One finding: its weight, its check, what it is about and what is wrong.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finding {
    /// Its weight.
    pub level: Level,
    /// The check that found it.
    pub check: Check,
    /// The record, page, pair or line it is about.
    pub subject: String,
    /// What is wrong.
    pub message: String,
}

impl Finding {
    /// An error.
    pub fn error(check: Check, subject: &str, message: impl Into<String>) -> Finding {
        Finding::at(Level::Error, check, subject, message)
    }

    /// A warning.
    pub fn warning(check: Check, subject: &str, message: impl Into<String>) -> Finding {
        Finding::at(Level::Warning, check, subject, message)
    }

    /// A finding of weight `level`.
    pub fn at(
        level: Level,
        check: Check,
        subject: &str,
        message: impl Into<String>,
    ) -> Finding {
        Finding {
            level,
            check,
            subject: subject.to_owned(),
            message: message.into(),
        }
    }

    /// Whether it fails the check.
    pub fn fails(&self) -> bool {
        self.level == Level::Error
    }
}

impl Display for Finding {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        let level = match self.level {
            Level::Error => "error",
            Level::Warning => "warning",
        };
        write!(
            f,
            "{level} {} {}: {}",
            self.check, self.subject, self.message
        )
    }
}
