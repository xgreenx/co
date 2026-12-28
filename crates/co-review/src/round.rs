//! One member of a role reads a change at a time: a second one's review is not recorded while the first reads, or once the
//! first judged the same commit. After a push another may read in their place, and speaks for the role then.

use co_core::{
    ChangeName,
    Group,
    MANAGER,
    Refusal,
    RoleKey,
    Sha,
    ShortSha as _,
};
use co_store::{
    called::called,
    task::Task,
};

use crate::lifts::Lifter;

/// Who has a seat of a change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HasSeat {
    /// The positions that fill the seat.
    pub group: Group,
    /// Their name.
    pub name: String,
}

/// A review by `member` in `role` of the change `pr` at `sha`, which is to be recorded.
pub(crate) struct Second<'a> {
    pub(crate) task: &'a Task,
    pub(crate) pr: &'a ChangeName,
    pub(crate) member: &'a str,
    pub(crate) role: &'a RoleKey,
    pub(crate) sha: &'a Sha,
    /// Who else has a seat of it now.
    pub(crate) reading: &'a [HasSeat],
}

impl Second<'_> {
    /// Why it is not recorded: another member of the role reads the change, or judged this commit. None for the author's
    /// own verdict and for a manager's, which are no review of a role.
    pub(crate) fn refusal(&self) -> Option<Refusal> {
        let Second {
            task,
            pr,
            member,
            role,
            sha,
            reading,
        } = *self;
        if self.is_no_review() {
            return None;
        }
        let position = called(role.as_str());
        let after = "After the next push another may read in their place. What you found goes to them by message.";
        let judged = task.reader_at(pr, role, sha);
        if let Some((by, verdict)) = judged.filter(|(by, _)| *by != member) {
            return Some(Refusal::new(format!(
                "no verdict is recorded: one {position} reads {pr} at a time, and {} judged it at `{}`. {after}",
                task.reviewer(by, verdict),
                sha.short_sha()
            )));
        }
        let reads = reading.iter().find(|one| role.is_in(&one.group))?;
        Some(Refusal::new(format!(
            "no verdict is recorded: one {position} reads {pr} at a time, and {} reads it now. {after}",
            reads.name
        )))
    }

    /// Why it is not recorded though its member may read: it takes the place of another's `changes`, and leaves findings
    /// there unjudged. `lifts` tells the members whose `changes` it judges.
    pub(crate) fn unjudged(&self, lifts: impl Fn(&str) -> bool) -> Option<Refusal> {
        if self.is_no_review() {
            return None;
        }
        let others = Lifter::others(self.task, self.pr, self.member, self.role);
        let left = others
            .iter()
            .find(|one| !one.verdict.findings.is_empty() && !lifts(one.member))?;
        Some(Refusal::new(format!(
            "no verdict is recorded: it takes the place of the changes that {} asked for at {}, and judges none of the \
             findings there. `co pr diff {}` shows them: read the whole change, and judge each under `lifts` in your \
             --findings file",
            self.task.reviewer(left.member, left.verdict),
            left.at,
            self.pr
        )))
    }

    fn is_no_review(&self) -> bool {
        *self.role == *MANAGER || self.task.self_reviewer(self.pr) == Some(self.member)
    }
}
