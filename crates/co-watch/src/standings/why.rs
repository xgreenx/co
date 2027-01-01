//! Why a look asks GitHub again.

use std::{
    collections::BTreeSet,
    fmt,
};

use co_github::Reason;

/// What has a look ask GitHub about a request, a task or a repository.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Why {
    /// Nothing is held of it.
    Unread,
    /// An event of the request itself, as a push or its close.
    Own,
    /// Somebody wrote on it, reviewed it or has it asked about by a button.
    Spoken,
    /// A check at its head began or ended.
    Check,
    /// The branch it goes into was pushed to.
    Base,
    /// Its own branch was pushed to.
    Branch,
    /// Another request of its repository came or went.
    Others,
    /// Its head is another than the one that was asked about.
    Head,
    /// The reviews are in at another head.
    Reviewed,
    /// Its task was written to.
    Written,
    /// It needs other reviews: by the settings, its tags or its files.
    Needs,
    /// GitHub was working out whether it merges.
    Working,
    /// The look before did not read what an event had moved.
    Owed,
    /// What is held came right after an event, so it may be older than that.
    Late,
    /// What is held is old, and may change without an event.
    Untold,
    /// What is held is old, and events may have been lost.
    Lost,
}

impl fmt::Display for Why {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Why::Unread => "not read yet",
            Why::Own => "its own event",
            Why::Spoken => "words on it",
            Why::Check => "a check",
            Why::Base => "a push to its base",
            Why::Branch => "a push to its branch",
            Why::Others => "another request",
            Why::Head => "a new head",
            Why::Reviewed => "reviews at another head",
            Why::Written => "its task",
            Why::Needs => "other reviews it needs",
            Why::Working => "GitHub works it out",
            Why::Owed => "a look that failed",
            Why::Late => "an answer right after its event",
            Why::Untold => "no event tells",
            Why::Lost => "events may be lost",
        })
    }
}

/// Each reason of what one look asks at once.
#[derive(Default)]
pub(crate) struct Whys(BTreeSet<Why>);

impl FromIterator<Why> for Whys {
    fn from_iter<I: IntoIterator<Item = Why>>(whys: I) -> Whys {
        Whys(whys.into_iter().collect())
    }
}

impl Extend<Why> for Whys {
    fn extend<I: IntoIterator<Item = Why>>(&mut self, whys: I) {
        self.0.extend(whys);
    }
}

impl fmt::Display for Whys {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (at, why) in self.0.iter().enumerate() {
            write!(f, "{}{why}", if at == 0 { "" } else { " and " })?;
        }
        Ok(())
    }
}

impl Whys {
    /// What `ask` answers, each of its calls counted with these reasons.
    pub(crate) fn ask<T>(&self, ask: impl FnOnce() -> T) -> T {
        Reason::of(self).does(ask)
    }
}
