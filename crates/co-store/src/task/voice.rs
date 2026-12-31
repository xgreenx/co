//! Whose word a verdict is.

use co_core::{
    Verdict,
    VerdictAct,
};

/// Who speaks in a verdict: a member by one act. The word of one act never takes the place of the other's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Voice<'t> {
    /// The member.
    pub member: &'t str,
    /// The act.
    pub act: VerdictAct,
}

impl<'t> Voice<'t> {
    /// The word of `member` in `verdict`: a review where that names no act.
    pub fn of(member: &'t str, verdict: &Verdict) -> Voice<'t> {
        Voice {
            member,
            act: verdict.act.unwrap_or(VerdictAct::Review),
        }
    }

    /// The word of `member` on what it wrote.
    pub fn work(member: &'t str) -> Voice<'t> {
        Voice {
            member,
            act: VerdictAct::Work,
        }
    }

    /// The review of `member`.
    pub fn review(member: &'t str) -> Voice<'t> {
        Voice {
            member,
            act: VerdictAct::Review,
        }
    }

    /// Whether it is the word of `author` on its own change.
    pub fn is_authors(self, author: Option<&str>) -> bool {
        self.act == VerdictAct::Work && author == Some(self.member)
    }
}
