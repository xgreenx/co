//! The duty that keeps the index of who calls whom at the newest state of main.

use std::collections::BTreeSet;
use std::fs;
use std::sync::Arc;

use co_callers::Shelf;
use co_core::{At, Repo, Sha};
use co_fixtures::github::FakeGitHub;
use co_github::{Conclusion, WorkflowRun};
use co_watch::callersindex::{CallersIndex, CallersIndexError, IndexNews, Reviewed};
use co_watch::duty::Duty as _;
use co_watch::event::GitHubEvent;
use co_watch::hook::Kind;
use co_watch::prs::Hears as _;
use co_watch::standings::OpenRequests;
use jiff::Timestamp;
use tempfile::TempDir;

use crate::moves::room;

/// The heads under review.
struct Heads(Vec<Sha>);

impl Reviewed for Heads {
    fn heads(&self, _: &Repo) -> Option<BTreeSet<Sha>> {
        Some(self.0.iter().cloned().collect())
    }
}

/// A folder of indexes, and the runs that GitHub lists.
struct Desk {
    state: TempDir,
    repo: Repo,
}

impl Desk {
    fn new() -> Desk {
        Desk {
            state: tempfile::tempdir().expect("a folder"),
            repo: "o/r".parse().expect("a repository"),
        }
    }

    fn commit(name: &str) -> Sha {
        name.repeat(40).parse().expect("a commit")
    }

    /// One pass, where GitHub lists `runs` on main, each with its commit, its end and the commit its index tells of.
    fn pass(&self, runs: &[(u64, &str, Conclusion, &str)]) -> Result<(), CallersIndexError> {
        self.pass_with("push", "main", runs, &[])
    }

    /// One pass, where `event` started the runs, with the `heads` under review.
    fn pass_with(
        &self,
        event: &str,
        branch: &str,
        runs: &[(u64, &str, Conclusion, &str)],
        heads: &[&str],
    ) -> Result<(), CallersIndexError> {
        let mut github = FakeGitHub::new();
        let mut listed = Vec::new();
        for (id, head, conclusion, told) in runs {
            let (head, told) = (Desk::commit(head), Desk::commit(told));
            let index = format!(r#"{{"commit":"{told}","items":[],"traits":[],"test_modules":[]}}"#);
            github.run_files.insert((*id, format!("callers-{head}")), index);
            listed.push(WorkflowRun {
                id: *id,
                workflow: "callers.yml".to_owned(),
                head,
                url: format!("https://github.com/o/r/actions/runs/{id}"),
                started: At::from(Timestamp::UNIX_EPOCH),
                changed: At::from(Timestamp::UNIX_EPOCH),
                conclusion: Some(conclusion.clone()),
                attempt: 1,
            });
        }
        let asked = ["o/r", "callers.yml", event, branch].map(str::to_owned);
        github.workflow_runs.lock().expect("the runs").insert(asked, listed);
        assert_eq!(self.duty(github, heads).pass(&mut (), Timestamp::UNIX_EPOCH)?, []);
        Ok(())
    }

    fn duty(&self, github: FakeGitHub, heads: &[&str]) -> CallersIndex<FakeGitHub> {
        CallersIndex {
            github: Arc::new(github),
            repo: self.repo.clone(),
            shelf: Shelf::of(self.state.path(), &self.repo),
            reviewed: Arc::new(Heads(heads.iter().map(|head| Desk::commit(head)).collect())),
            heard: IndexNews::of().1,
        }
    }

    /// The commits whose index is kept.
    fn kept(&self) -> Vec<String> {
        self.kept_in("callers/o/r")
    }

    fn kept_in(&self, folder: &str) -> Vec<String> {
        let Ok(files) = fs::read_dir(self.state.path().join(folder)) else {
            return Vec::new();
        };
        let name = |file: fs::DirEntry| file.file_name().to_string_lossy().chars().take(1).collect();
        let mut kept: Vec<String> = files.map(|file| name(file.expect("a file"))).collect();
        kept.sort_unstable();
        kept
    }
}

/// Break: take the newest run whatever its end.
#[test]
fn the_index_of_the_newest_run_that_passed_is_kept() {
    let desk = Desk::new();
    let runs = [
        (1, "a", Conclusion::Success, "a"),
        (2, "b", Conclusion::Success, "b"),
        (3, "c", Conclusion::Failure, "c"),
    ];
    desk.pass(&runs).expect("a pass");
    assert_eq!(desk.kept(), ["b"]);
}

/// Break: keep the file under the run's commit without a look at its own.
#[test]
fn an_index_of_another_commit_is_not_kept() {
    let desk = Desk::new();
    let failed = desk
        .pass(&[(1, "a", Conclusion::Success, "b")])
        .expect_err("it is another's");
    assert!(failed.to_string().contains("it is that of bbbb"), "{failed}");
    assert_eq!(desk.kept(), Vec::<String>::new());
}

/// Break: fetch the file again though its index is kept: here it would tell of another commit.
#[test]
fn an_index_that_is_kept_is_not_fetched_again() {
    let desk = Desk::new();
    desk.pass(&[(1, "a", Conclusion::Success, "a")]).expect("a pass");
    desk.pass(&[(1, "a", Conclusion::Success, "b")])
        .expect("nothing is fetched");
    assert_eq!(desk.kept(), ["a"]);
}

/// Break: fetch whatever run passed, or leave the index of a head that is under review no more.
#[test]
fn a_head_under_review_has_an_index_until_it_moves() {
    let desk = Desk::new();
    let branches = "callers/o/r/branches";
    let runs = [(1, "a", Conclusion::Success, "a"), (2, "b", Conclusion::Success, "b")];

    desk.pass_with("pull_request", "", &runs, &["a"]).expect("a pass");
    assert_eq!(desk.kept_in(branches), ["a"]);
    desk.pass_with("pull_request", "", &runs, &["b"]).expect("a pass");
    assert_eq!(desk.kept_in(branches), ["b"]);
}

/// Break: take requests that are not read yet for none, as at each start of the daemon.
#[test]
fn the_indexes_of_branches_stay_while_the_requests_are_not_known() {
    let desk = Desk::new();
    let runs = [(1, "a", Conclusion::Success, "a")];
    desk.pass_with("pull_request", "", &runs, &["a"]).expect("a pass");
    let mut starting = CallersIndex {
        reviewed: Arc::new(OpenRequests::of(room(desk.state.path()))),
        ..desk.duty(FakeGitHub::new(), &[])
    };
    assert_eq!(starting.pass(&mut (), Timestamp::UNIX_EPOCH).expect("a pass"), []);
    assert_eq!(desk.kept_in("callers/o/r/branches"), ["a"]);
}

/// Break: end the pass at the first index that does not come.
#[test]
fn an_index_that_does_not_come_keeps_no_other_back() {
    let desk = Desk::new();
    let runs = [(2, "b", Conclusion::Success, "c"), (1, "a", Conclusion::Success, "a")];
    desk.pass_with("pull_request", "", &runs, &["a", "b"])
        .expect_err("one is another commit's");
    assert_eq!(desk.kept_in("callers/o/r/branches"), ["a"]);
}

/// Break: take GitHub's word that there is no such workflow for a failure, which a lead would hear of.
#[test]
fn a_repository_without_the_workflow_has_no_index_and_no_failure() {
    let desk = Desk::new();
    let github = FakeGitHub::new();
    github
        .gone_workflows
        .lock()
        .expect("them")
        .insert("callers.yml".to_owned());
    let mut duty = desk.duty(github, &["a"]);
    assert_eq!(duty.pass(&mut (), Timestamp::UNIX_EPOCH).expect("a pass"), []);
    assert_eq!(desk.kept(), Vec::<String>::new());
}

/// Break: ring for a run that goes on, or for another workflow's.
#[test]
fn the_end_of_the_workflow_s_run_brings_the_next_pass() {
    let desk = Desk::new();
    let (news, heard) = IndexNews::of();
    let duty = CallersIndex {
        github: Arc::new(FakeGitHub::new()),
        repo: desk.repo.clone(),
        shelf: Shelf::of(desk.state.path(), &desk.repo),
        reviewed: Arc::new(Heads(Vec::new())),
        heard,
    };
    let mut bell = duty.news().expect("news").expect("a bell");
    let event = |workflow: &str, going| GitHubEvent {
        delivery: None,
        kind: Kind::WorkflowRun,
        repo: desk.repo.clone(),
        number: None,
        head: None,
        outside: None,
        going,
        change: None,
        branch: None,
        workflow: Some(workflow.to_owned()),
        base: None,
    };
    news.hear(&event("callers.yml", true));
    news.hear(&event("ci.yml", false));
    news.hear(&event("callers.yml", false));
    bell.wait().expect("the end of the run");
    drop(news);
    assert!(bell.wait().is_err(), "it rang once");
}
