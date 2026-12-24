//! A member is busy, and hears no row offer, while it authors an open PR that is no draft or holds an open row by its
//! take.

use co_fixtures::tasks::pull;
use std::collections::BTreeSet;
use std::fs;

use co_core::{PrLinked, PrState};
use co_fixtures::github::{Batch, FakeGitHub};
use co_fixtures::{name, pr};
use co_github::GitHub;
use co_store::roster::Roster;

use crate::fixture::{Desk, Outcome};

/// A PR GitHub marks a draft.
const DRAFT: &str = pr!(1);

/// A PR GitHub holds open and ready.
const READY: &str = pr!(2);

/// Row A free for a developer, which dev-row takes; row B free for one.
const PLAN: &str = concat!(
    "| row | owner | files | state |\n|---|---|---|---|\n\
| A. the docs | free (developer) | ",
    name!(),
    ": docs/flow.md | open |\n\
| B. the board | free (developer) | ",
    name!(),
    ": build/board.md | open |\n"
);

/// dev-draft linked [`DRAFT`], dev-ready linked [`READY`], dev-row took row A and dev-idle did nothing; the staffed
/// task's developer linked its PR, which GitHub does not answer for here.
fn desk() -> Outcome<Desk> {
    let desk = Desk::open()?;
    for key in ["dev-draft", "dev-ready", "dev-row", "dev-idle"] {
        desk.hire(key, "developer", "claude")?;
    }
    for (key, url) in [("dev-draft", DRAFT), ("dev-ready", READY)] {
        let linked = PrLinked {
            url: pull(url),
            author: String::new(),
        };
        desk.write_as(key, linked)?;
    }
    fs::write(desk.path("plan.md"), PLAN)?;
    desk.co("dev-row").take(&desk.task, "A")?;
    Ok(desk)
}

/// Each linked PR open, [`DRAFT`] a draft.
fn github() -> FakeGitHub {
    FakeGitHub {
        states: [(DRAFT.into(), PrState::Open), (READY.into(), PrState::Open)].into(),
        drafts: [DRAFT.into()].into(),
        ..FakeGitHub::default()
    }
}

/// The sessions of `keys`.
fn sessions(keys: &[&str]) -> BTreeSet<String> {
    keys.iter().map(|key| format!("local_{key}")).collect()
}

/// Breaks: count a draft, and dev-draft is busy; read the owner cell's name rather than the take, or drop the rows,
/// and dev-row is idle.
#[test]
fn an_open_ready_pr_and_a_taken_open_row_keep_their_members_busy_and_a_draft_does_not() -> Outcome {
    let desk = desk()?;
    let roster = Roster::of(desk.store())?;
    let github = github();
    let busy = desk.co("manager").busy(&roster, Some(&github as &dyn GitHub))?;
    assert_eq!(busy, sessions(&["developer", "dev-ready", "dev-row"]));
    Ok(())
}

/// With no GitHub to ask, every unsettled PR keeps its author busy. Break: skip the PRs GitHub was not asked about,
/// and no author is busy.
#[test]
fn with_no_github_every_unsettled_pr_keeps_its_author_busy() -> Outcome {
    let desk = desk()?;
    let roster = Roster::of(desk.store())?;
    let busy = desk.co("manager").busy(&roster, None)?;
    assert_eq!(busy, sessions(&["developer", "dev-draft", "dev-ready", "dev-row"]));
    Ok(())
}

/// A merged or closed PR GitHub reports frees its author before the task records it settled. Break: count every
/// unsettled PR whatever GitHub says, and dev-ready stays busy.
#[test]
fn a_pr_github_reports_merged_frees_its_author() -> Outcome {
    let desk = desk()?;
    let roster = Roster::of(desk.store())?;
    let mut github = github();
    github.states.insert(READY.into(), PrState::Merged);
    let busy = desk.co("manager").busy(&roster, Some(&github as &dyn GitHub))?;
    assert_eq!(busy, sessions(&["developer", "dev-row"]));
    Ok(())
}

/// GitHub answers by each link lowercased, and a PR linked with other letters is found there. Break: look the link up
/// as it was linked, and dev-case stays busy behind its draft.
#[test]
fn a_draft_linked_with_capitals_frees_its_author() -> Outcome {
    let desk = desk()?;
    let capitals = pr!(3).replace(name!(), &name!().to_uppercase());
    desk.hire("dev-case", "developer", "claude")?;
    let linked = PrLinked {
        url: pull(&capitals),
        author: String::new(),
    };
    desk.write_as("dev-case", linked)?;
    let roster = Roster::of(desk.store())?;
    let mut github = github();
    github.states.insert(capitals.clone(), PrState::Open);
    github.drafts.insert(capitals);
    let busy = desk.co("manager").busy(&roster, Some(&github as &dyn GitHub))?;
    assert_eq!(busy, sessions(&["developer", "dev-ready", "dev-row"]));
    Ok(())
}

/// When GitHub refuses the read, every unsettled PR keeps its author busy, as with no GitHub. Breaks: return GitHub's
/// error, and the check fails; count no PR without an answer, and dev-draft and dev-ready are idle.
#[test]
fn a_github_error_keeps_every_unsettled_pr_s_author_busy() -> Outcome {
    let desk = desk()?;
    let roster = Roster::of(desk.store())?;
    let github = FakeGitHub {
        failing: [Batch::PrStates].into(),
        ..github()
    };
    let busy = desk.co("manager").busy(&roster, Some(&github as &dyn GitHub))?;
    assert_eq!(busy, sessions(&["developer", "dev-draft", "dev-ready", "dev-row"]));
    Ok(())
}
