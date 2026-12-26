//! `co pr merge` onto a main branch that is red.

use std::{
    collections::BTreeMap,
    slice,
};

use co_fixtures::{
    github::{
        FakeGitHub,
        TRUNK,
    },
    tasks::{
        HEAD,
        REPO,
        URL,
    },
};
use co_github::{
    Conclusion,
    MainRow,
    MergeMethod,
    WorkflowRun,
};
use co_review::merge::{
    MergeRequest,
    Merged,
    Merging,
    Trunk,
};

use crate::{
    by_itself::{
        job,
        pushed,
    },
    fixture::{
        Desk,
        Outcome,
    },
    merge::{
        Merges as _,
        github,
    },
    press::merge,
};

/// The checks of [`REPO`]'s main branch: whether its red stops a merge, and its runs, the newest first.
struct Main {
    stops_merges: bool,
    runs: Vec<WorkflowRun>,
}

impl Main {
    /// One whose red stops a merge, with `runs`.
    fn stopping(runs: Vec<WorkflowRun>) -> Main {
        Main {
            stops_merges: true,
            runs,
        }
    }

    /// GitHub with these runs, whose red one is run 7.
    fn github(&self) -> FakeGitHub {
        let mut github = github();
        let asked = [REPO, "ci.yml", "push", TRUNK].map(str::to_owned);
        github.workflow_runs = BTreeMap::from([(asked, self.runs.clone())]).into();
        let failed = vec![job("ci", true, Conclusion::Failure)];
        github.attempts.insert((REPO.to_owned(), 7), failed);
        github
    }

    /// What becomes at `desk` of PR 9, which `mends` what is red.
    fn merges(
        &self,
        desk: &Desk,
        mends: Option<&str>,
    ) -> Outcome<Result<Merged, String>> {
        let mains = MainRow::read(&format!(
            "[[main]]\nrepo = {REPO:?}\nbranch = {TRUNK:?}\nrepair = \"30m\"\nworkflows = {{ \"ci.yml\" = \"ci\" }}\n\
             stops_merges = {}\n",
            self.stops_merges
        ))?;
        let request = MergeRequest {
            pr: URL.parse()?,
            sha: HEAD.parse()?,
            joint: false,
            unnamed: Some(Vec::new()),
            read: None,
            decision: None,
            reverts: None,
        };
        let github = self.github();
        let by = Merging {
            trunk: Trunk {
                mains: &mains,
                mends,
            },
            files: None,
            ..github.merging()
        };
        let mut co = desk.co("manager");
        let attempt = co.merge(by, slice::from_ref(&request), |_, _| ()).next();
        Ok(attempt
            .ok_or("the attempt")?
            .merged
            .map_err(|why| why.to_string()))
    }
}

/// The run `id` of a push that still goes on.
fn going(id: u64) -> Outcome<WorkflowRun> {
    Ok(WorkflowRun {
        conclusion: None,
        ..pushed(id, "ci.yml", Conclusion::Success)?
    })
}

/// A mend's own run stops the next merge until it passed. Breaks: merge whatever the branch says; read the newest run
/// alone, and the next merge goes on top of the mend.
#[test]
fn a_red_main_stops_the_next_merge_until_a_run_passes() -> Outcome {
    let desk = Desk::open()?.approved(URL)?;
    let red = || pushed(7, "ci.yml", Conclusion::Failure);
    for runs in [
        vec![red()?],
        vec![going(8)?, red()?],
        vec![pushed(8, "ci.yml", Conclusion::Cancelled)?, red()?],
    ] {
        let why = Main::stopping(runs)
            .merges(&desk, None)?
            .expect_err("it is red");
        assert!(
            why.contains("/actions/runs/7") && why.contains("--mends"),
            "{why}"
        );
    }
    let passed = pushed(8, "ci.yml", Conclusion::Success)?;
    let merged =
        Main::stopping(vec![going(9)?, passed, red()?]).merges(&desk, None)??;
    assert_eq!(merged.trunk, None);
    Ok(())
}

/// Break: ask the branch in `before_press` too, and the owner has no button.
#[test]
fn the_owners_press_merges_onto_a_main_that_stops_the_command() -> Outcome {
    let desk = Desk::open()?.approved(URL)?;
    let red = Main::stopping(vec![pushed(7, "ci.yml", Conclusion::Failure)?]);
    assert!(red.merges(&desk, None)?.is_err());
    desk.ready(&red.github(), &merge(MergeMethod::Squash, false)?)?;
    Ok(())
}

/// Breaks: stop the mend too, and the branch stays red; write nothing into its thread.
#[test]
fn what_mends_a_red_main_merges_and_its_thread_says_so() -> Outcome {
    let desk = Desk::open()?.approved(URL)?;
    let red = Main::stopping(vec![pushed(7, "ci.yml", Conclusion::Failure)?]);
    let told = red
        .merges(&desk, Some("the lints"))??
        .trunk
        .ok_or("nothing told")?;
    assert!(
        told.contains("/actions/runs/7") && told.ends_with("mends it: the lints"),
        "{told}"
    );
    let thread = desk.held(&format!("threads/{}-9.md", REPO.replace('/', "-")))?;
    assert!(thread.contains(&told), "{thread}");
    let passes = Main::stopping(vec![pushed(8, "ci.yml", Conclusion::Success)?]);
    let told = passes
        .merges(&desk, Some("the lints"))??
        .trunk
        .ok_or("nothing told")?;
    assert!(
        told.contains("passed") && told.ends_with("to mend: the lints"),
        "{told}"
    );
    Ok(())
}

/// A row that stops merges names a check. Breaks: stop where no run tells; stop at every watched branch.
#[test]
fn a_main_that_tells_nothing_or_stops_nothing_lets_a_merge_go() -> Outcome {
    let desk = Desk::open()?.approved(URL)?;
    let told = Main::stopping(vec![going(8)?]).merges(&desk, None)??.trunk;
    assert!(
        told.ok_or("nothing told")?
            .contains("none of the last runs")
    );
    let watched = Main {
        stops_merges: false,
        runs: vec![pushed(7, "ci.yml", Conclusion::Failure)?],
    };
    assert_eq!(watched.merges(&desk, None)??.trunk, None);
    let checkless = format!(
        "[[main]]\nrepo = {REPO:?}\nbranch = {TRUNK:?}\nrepair = \"30m\"\nworkflows = {{}}\n"
    );
    assert!(MainRow::read(&checkless).is_ok());
    assert!(MainRow::read(&format!("{checkless}stops_merges = true\n")).is_err());
    Ok(())
}
