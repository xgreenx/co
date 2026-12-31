//! Who hears of a pull request an open task links, and since when.

use co_core::{
    At,
    MANAGER,
    PullRequestRef,
    StaffLimits,
};
use co_store::{
    roster::Roster,
    task::Task,
};
use std::iter;

/// The staff as one read found it, what its members never take, and whom a look at the machine finds a session for.
pub(crate) struct Present<'p> {
    pub(crate) roster: &'p Roster,
    pub(crate) limits: &'p StaffLimits,
    pub(crate) reached: &'p dyn Fn(&str) -> bool,
}

impl Present<'_> {
    /// The standing managers' sessions, those fired or off aside.
    pub(crate) fn managers(&self) -> Vec<String> {
        let gone = self.roster.gone(self.limits);
        let managers = self
            .roster
            .members()
            .iter()
            .filter(|member| member.role == MANAGER);
        managers
            .map(|member| member.session.clone())
            .filter(|session| !gone.has(session))
            .collect()
    }

    /// Whether a notice reaches `member`; one in another harness is its launcher's to run.
    fn reaches(&self, member: &str) -> bool {
        !self.roster.is_claude(member) || (self.reached)(member)
    }
}

/// The open task linking a PR, and the member its notices go to.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Linked {
    pub(crate) task: String,
    pub(crate) to: String,
}

impl Linked {
    /// The first of `tasks` linking `pr`, and the member who linked it.
    pub(crate) fn find<'i>(
        mut tasks: impl Iterator<Item = &'i Task>,
        pr: &PullRequestRef,
    ) -> Option<(&'i Task, &'i str)> {
        tasks.find_map(|task| Some((task, task.prs.get(pr)?.as_str())))
    }

    /// The team lead of `task`, as [`Linked::of`] finds it, else a manager.
    pub(crate) fn lead(task: &Task, present: &Present<'_>) -> Option<Linked> {
        Linked::of(task, "", present)
    }

    /// Who hears of a PR `by` linked in `task`, or of a release it approved there: the first a notice reaches of `by`
    /// while on the task, its team leads and its managers, those fired or off aside, and of the last two those at work, then
    /// the company's managers at work, before those at rest; the first of them when it reaches none.
    pub(crate) fn of(task: &Task, by: &str, present: &Present<'_>) -> Option<Linked> {
        let linker = task.members.get_key_value(by);
        let linker = linker.map(|(member, _)| member.as_str());
        let gone = present.roster.gone(present.limits);
        let at_work = task.heads().filter(|head| !gone.runs_nothing(head));
        let at_work = at_work.chain(present.roster.managers_at_work(&gone));
        let heirs = linker.into_iter().chain(at_work).chain(task.heads());
        let mut staffed = heirs.filter(|member| !gone.has(member));
        let first = staffed.next()?;
        let to = iter::once(first)
            .chain(staffed)
            .find(|member| present.reaches(member))
            .unwrap_or(first);
        Some(Linked {
            task: task.id.clone(),
            to: to.to_owned(),
        })
    }
}

/// A moment in words.
pub(crate) trait Since {
    /// The words of a notice that name when what it tells of came; none for a time GitHub gave none of.
    fn since(self) -> String;
}

impl Since for Option<At> {
    fn since(self) -> String {
        self.map(|at| format!(" since {at}")).unwrap_or_default()
    }
}
