//! Who merges the pull requests of a task: a member has the owner asked, and the manager alone ends that, by a decision.

use std::slice;

use co_core::{
    DecisionId,
    StepTaken,
    TaskId,
};
use co_ledger::decisions::{
    Draft,
    Ends,
    Ledger,
    Level,
    Reach,
};
use co_review::company::Merges;
use co_store::task::Tasks;

use crate::fixture::{
    Desk,
    Outcome,
    Refused,
};

const TODAY: &str = "2026-12-17";
pub(crate) const DAY: &str = "2026-11-26T09:00:00+00:00";

impl Desk {
    /// The id of a decision for `level` until `ends`, said on `day` and written to the ledger.
    pub(crate) fn decision(
        &self,
        day: &str,
        level: Level,
        ends: Ends,
    ) -> Outcome<DecisionId> {
        self.decision_on(day, level, ends, "who merges")
    }

    /// The same of one that settles `settles`.
    pub(crate) fn decision_on(
        &self,
        day: &str,
        level: Level,
        ends: Ends,
        settles: &str,
    ) -> Outcome<DecisionId> {
        let draft = Draft {
            said: day.parse()?,
            words: "merge it yourselves".to_owned(),
            settles: settles.to_owned(),
            task: None,
            source: "chat:1".parse()?,
            supersedes: None,
            owes_word: false,
            reach: Some(Reach::of(level, ends)?),
            word: None,
            message: None,
            question: None,
            keeps: None,
            wanted: None,
        };
        let store = self.store();
        let draft = draft.checked(&self.config().approvals, store)?;
        let (decision, line) = Ledger::of(store)?.add(draft, DAY.parse()?)?;
        store.write(|write| write.add_rows(slice::from_ref(&line), "decision"))?;
        Ok(decision.id)
    }

    /// The id of one for the whole of `task`, said today.
    fn decision_for(&self, task: &TaskId, ends: Ends) -> Outcome<DecisionId> {
        self.decision_of(TODAY, task, ends)
    }

    /// The id of one for the whole of `task`, said on `day`.
    fn decision_of(&self, day: &str, task: &TaskId, ends: Ends) -> Outcome<DecisionId> {
        let level = Level::Task {
            task: task.clone(),
            rows: Vec::new(),
        };
        self.decision(day, level, ends)
    }
}

/// Breaks: ask for the manager in both directions, and the developer is refused; write the setting that stands, and the
/// log grows.
#[test]
fn any_member_has_the_owner_asked_and_the_manager_ends_it_by_a_decision() -> Outcome {
    let desk = Desk::open()?;
    let task: TaskId = desk.task.parse()?;
    let events = || -> Outcome<usize> { Ok(desk.store().load(&desk.task)?.events.len()) };
    for _ in 0..2 {
        let asks = desk.co("developer").set_merges(&task, Merges::AskOwner)?;
        assert_eq!(asks.without_owner, Some(false));
    }
    let before = events()?;
    desk.co("developer").set_merges(&task, Merges::AskOwner)?;
    assert_eq!(events()?, before);

    let id = desk.decision_for(&task, Ends::Task)?;
    let refused = desk
        .co("developer")
        .set_merges(&task, Merges::Company(id))
        .refused();
    assert!(refused.starts_with("this belongs to manager"), "{refused}");
    let merges = desk.co("manager").set_merges(&task, Merges::Company(id))?;
    assert_eq!(merges.without_owner, Some(true));
    Ok(())
}

/// Breaks: take any decision of the ledger; take one from before the owner was asked for, and it undoes their newer press.
#[test]
fn only_a_decision_that_holds_for_the_whole_task_ends_it() -> Outcome {
    let desk = Desk::open()?;
    let task: TaskId = desk.task.parse()?;
    let other: TaskId = desk.open_task("Another")?.parse()?;
    desk.co("developer").set_merges(&task, Merges::AskOwner)?;
    let past = Ends::On("2026-11-27".parse()?);
    let unfit = [
        (
            desk.decision_for(&other, Ends::Task)?,
            "is no decision for the whole of",
        ),
        (
            desk.decision(TODAY, Level::Company, Ends::Replaced)?,
            "is no decision for the whole of",
        ),
        (desk.decision_for(&task, past)?, "is over"),
        (
            desk.decision_of("2026-12-16", &task, Ends::Task)?,
            "is from before",
        ),
        ("P-9999".parse()?, "is no decision of the ledger"),
    ];
    for (id, says) in unfit {
        let refused = desk
            .co("manager")
            .set_merges(&task, Merges::Company(id))
            .refused();
        assert!(refused.contains(says), "{id}: {refused}");
    }
    assert_eq!(desk.store().load(&desk.task)?.without_owner, Some(false));
    Ok(())
}

/// Break: drop the check that the task is open.
#[test]
fn a_closed_task_keeps_its_setting() -> Outcome {
    let desk = Desk::open()?;
    desk.open_task("Another")?;
    let done = StepTaken {
        step: "done".into(),
        note: "stopped: test".into(),
    };
    desk.write_as("manager", done)?;
    let refused = desk
        .co("manager")
        .set_merges(&desk.task.parse()?, Merges::AskOwner)
        .refused();
    assert_eq!(
        refused,
        format!("{} is closed; it merges nothing more", desk.task)
    );
    Ok(())
}
