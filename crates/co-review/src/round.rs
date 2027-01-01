//! One member of a role reads a change at a time: a second one's review is not recorded while the first reads, or once the
//! first judged the same commit. After a push another may read in their place, and speaks for the role then.

use co_core::{
    ChangeName,
    Decision,
    Group,
    MANAGER,
    Refusal,
    RoleKey,
    Sha,
    ShortSha as _,
    Verdict,
};
use co_store::{
    called::called,
    roster::Roster,
    task::{
        Task,
        Voice,
    },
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
    pub(crate) voice: Voice<'a>,
    pub(crate) role: &'a RoleKey,
    pub(crate) sha: &'a Sha,
    /// Whether that is the newest commit of the change.
    pub(crate) newest: bool,
    /// The staff.
    pub(crate) staff: &'a Roster,
    /// Who has a seat of it now.
    pub(crate) reading: &'a [HasSeat],
}

impl Second<'_> {
    /// Why it is not recorded: another member of the role reads the change, or judged this commit. None for the author's
    /// own verdict and for a manager's, which are no review of a role.
    pub(crate) fn refusal(&self) -> Option<Refusal> {
        let Second {
            task,
            pr,
            voice: Voice { member, .. },
            role,
            sha,
            newest,
            staff,
            reading,
        } = *self;
        if self.is_no_review() {
            return None;
        }
        let position = called(role.as_str());
        let after = "After the next push another may read in their place. What you found goes to them by message.";
        let judged = task.reader_at(pr, role, Some(sha));
        // Who approved and left the staff since reads no more; a `changes` waits for its push all the same.
        let holds = |by: &str, given: &Verdict| {
            by != member
                && (given.decision == Decision::Changes || staff.left(by).is_none())
        };
        if let Some((by, verdict)) = judged.filter(|(by, given)| holds(by, given)) {
            return Some(Refusal::new(format!(
                "no verdict is recorded: one {position} reads {pr} at a time, and {} judged it at `{}`. {after}",
                task.reviewer(by, verdict),
                sha.short_sha()
            )));
        }
        // Whoever judged an older commit last would speak for the role in place of who read a newer one.
        let last = task.reader_at(pr, role, None).filter(|(by, given)| {
            !newest && *by != member && given.sha.as_ref() != Some(sha)
        });
        if let Some((by, verdict)) = last {
            return Some(Refusal::new(format!(
                "no verdict is recorded: {} judged {pr} last, and only a review of its newest commit takes their place: \
                 `{}` is not known to be that",
                task.reviewer(by, verdict),
                sha.short_sha()
            )));
        }
        let own = staff.by_session(member).map(|own| own.name.as_str());
        let own = own.or_else(|| task.names.get(member).map(String::as_str));
        let mut others = reading.iter().filter(|one| Some(one.name.as_str()) != own);
        let reads = others.find(|one| role.is_in(&one.group))?;
        Some(Refusal::new(format!(
            "no verdict is recorded: one {position} reads {pr} at a time, and {} reads it now. {after}",
            reads.name
        )))
    }

    /// Why it is not recorded though its member may read: it takes the place of another's `changes`, and leaves findings
    /// there unjudged. `lifts` tells the members whose `changes` it judges. One without typed findings can be judged by
    /// nobody, so its giver alone ends it while they are on the staff.
    pub(crate) fn unjudged(&self, lifts: impl Fn(&str) -> bool) -> Option<Refusal> {
        if self.is_no_review() {
            return None;
        }
        let others = Lifter::others(self.task, self.pr, self.voice.member, self.role);
        let left = others.iter().find(|one| {
            let typed = !one.verdict.findings.is_empty();
            !lifts(one.member) && (typed || self.staff.left(one.member).is_none())
        })?;
        if left.verdict.findings.is_empty() {
            return Some(Refusal::new(format!(
                "no verdict is recorded: {by} asked for changes of {} at {} without typed findings that you could judge: \
                 {by} alone ends it",
                self.pr,
                left.at,
                by = self.task.reviewer(left.member, left.verdict),
            )));
        }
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
        *self.role == *MANAGER || self.voice.is_authors(self.task.self_reviewer(self.pr))
    }
}
