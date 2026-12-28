//! The manager adds repos to a running task, or takes them off, and a refusal writes nothing.

use co_core::{
    PrSettled,
    PrState,
    StepTaken,
};
use co_fixtures::tasks::{
    REPO,
    URL,
    pull,
    repositories,
};
use co_store::task::{
    Step,
    Tasks,
};

use crate::fixture::{
    Desk,
    Outcome,
    Refused,
    SECOND_REPO,
};

/// `names` as the command takes them.
pub(crate) fn repos(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

/// An added repo joins the task's repos, lowercase, and a removed one leaves them. Break: drop the `ReposRemoved`
/// append, and the repo stays on the task.
#[test]
fn the_manager_adds_a_repo_and_takes_it_off_again() -> Outcome {
    let desk = Desk::open()?;
    let added = desk
        .co("manager")
        .add_repos(&desk.task, &repos(&["Acme/Infra"]))?;
    assert_eq!(added.repos, repositories(&[REPO, SECOND_REPO]));
    let removed = desk
        .co("manager")
        .remove_repos(&desk.task, &repos(&[SECOND_REPO]))?;
    assert_eq!(removed.repos, repositories(&[REPO]));
    assert_eq!(desk.store().load(&desk.task)?.repos, repositories(&[REPO]));
    Ok(())
}

/// Only the manager changes a task's repos. Break: drop the manager check, and a developer adds one.
#[test]
fn a_member_who_is_not_the_manager_changes_no_repo() -> Outcome {
    let desk = Desk::open()?;
    assert_eq!(
        desk.co("developer")
            .add_repos(&desk.task, &repos(&[SECOND_REPO]))
            .refused(),
        format!(
            "this belongs to manager; this session is developer in {}.",
            desk.task
        )
    );
    assert_eq!(desk.store().load(&desk.task)?.repos, repositories(&[REPO]));
    Ok(())
}

/// A name that is not `owner/name`, or one named twice, is refused before anything is read. Break: skip the
/// `Repo` parse, and a URL joins the task.
#[test]
fn a_name_that_is_not_owner_name_or_is_named_twice_is_refused() -> Outcome {
    let desk = Desk::open()?;
    assert_eq!(
        desk.co("manager")
            .add_repos(&desk.task, &repos(&["https://github.com/acme/infra"]))
            .refused(),
        "not a repo: \"https://github.com/acme/infra\"; name it as <owner>/<repo>, with no host or .git"
    );
    assert_eq!(
        desk.co("manager")
            .add_repos(&desk.task, &repos(&[SECOND_REPO, "ACME/infra"]))
            .refused(),
        format!("{SECOND_REPO} is named twice")
    );
    assert_eq!(desk.store().load(&desk.task)?.repos, repositories(&[REPO]));
    Ok(())
}

/// A repo the task already holds is refused. Break: drop the held check, and the repo is listed twice.
#[test]
fn a_repo_the_task_holds_is_not_added_again() -> Outcome {
    let desk = Desk::open()?;
    assert_eq!(
        desk.co("manager")
            .add_repos(&desk.task, &repos(&[REPO]))
            .refused(),
        format!("{REPO} is already a repo of {} ({REPO}).", desk.task)
    );
    Ok(())
}

/// A repo the task does not hold is not taken off. Break: drop the missing check, and the remove writes an event
/// that changes nothing.
#[test]
fn a_repo_the_task_does_not_hold_is_not_taken_off() -> Outcome {
    let desk = Desk::open()?;
    let before = desk.store().load(&desk.task)?.events.len();
    assert_eq!(
        desk.co("manager")
            .remove_repos(&desk.task, &repos(&[SECOND_REPO]))
            .refused(),
        format!("{SECOND_REPO} is not a repo of {} ({REPO}).", desk.task)
    );
    assert_eq!(desk.store().load(&desk.task)?.events.len(), before);
    Ok(())
}

/// A task keeps at least one repo. Break: drop the last-repo check, and a task is left with none.
#[test]
fn a_task_s_last_repo_is_not_taken_off() -> Outcome {
    let desk = Desk::open()?.with_second_repo()?;
    assert_eq!(
        desk.co("manager")
            .remove_repos(&desk.task, &repos(&[REPO, SECOND_REPO]))
            .refused(),
        format!(
            "{} keeps at least one repo; a task done with all of them is closed instead.",
            desk.task
        )
    );
    Ok(())
}

/// A repo where the task links an open PR stays until that PR settles. Break: drop the linked check, and the open
/// PR's members lose their gh there.
#[test]
fn a_repo_with_an_open_linked_pr_comes_off_once_it_settles() -> Outcome {
    let desk = Desk::open()?.with_second_repo()?;
    assert_eq!(
        desk.co("manager")
            .remove_repos(&desk.task, &repos(&[REPO]))
            .refused(),
        format!(
            "{} links the open {URL}; its repo comes off once that settles.",
            desk.task
        )
    );
    desk.write_as(
        "manager",
        PrSettled {
            url: pull(URL).into(),
            state: PrState::Merged,
        },
    )?;
    let after = desk
        .co("manager")
        .remove_repos(&desk.task, &repos(&[REPO]))?;
    assert_eq!(after.repos, repositories(&[SECOND_REPO]));
    Ok(())
}

/// A closed task's repos stay as they were, both ways. Break: drop either closed check, and a closed task changes.
#[test]
fn a_closed_task_changes_no_repo() -> Outcome {
    let desk = Desk::open()?.with_second_repo()?;
    desk.write_as(
        "manager",
        StepTaken {
            step: Step::Done.name().into(),
            note: "done".into(),
        },
    )?;
    assert_eq!(
        desk.co("manager")
            .add_repos(&desk.task, &repos(&["acme-labs/engine"]))
            .refused(),
        format!(
            "{} is closed; a new task names its repos at intake.",
            desk.task
        )
    );
    assert_eq!(
        desk.co("manager")
            .remove_repos(&desk.task, &repos(&[SECOND_REPO]))
            .refused(),
        format!("{} is closed; its repos stay as they were.", desk.task)
    );
    Ok(())
}
