//! What keeps a merge line from merging by itself: a complete one is kept by nothing, and each reason alone keeps it.

use std::collections::BTreeMap;

use co_core::company::OWNER_LOGIN;
use co_core::{Conclusion, Decision, MergesWithoutOwner, PrState, PrTagged, PullRequestRef, Refusal, Verdict};
use co_fixtures::github::{FakeGitHub, TRUNK};
use co_fixtures::pr;
use co_fixtures::tasks::{HEAD, REPO, URL, verdict_of};
use co_github::{
    ActionsRun, Committed, IssueText, JobAttempt, Login, MergeStatus, Note, RollupState, RunEvent, RunStatus, Touched,
};
use co_messages::messages::record::{ByItself, MergeLine};
use co_review::by_itself::{Leaves, MergeLines};
use co_store::roster::Change;

use crate::fixture::{Desk, Outcome, RUN, Told};
use crate::merge::github;

/// When the head was made, and a moment on each side of it.
const MADE: &str = "2026-12-17T09:00:00+00:00";
const BEFORE: &str = "2026-12-17T08:00:00+00:00";
const SINCE: &str = "2026-12-17T09:30:00+00:00";
/// The commit under the head.
const OLDER: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const SECOND: &str = pr!(10);
const THIRD: &str = pr!(11);

/// The last lines on each request, by its link.
struct Lines(BTreeMap<String, Vec<MergeLine>>);

impl MergeLines for Lines {
    fn last(&self, pr: &PullRequestRef) -> Result<Vec<MergeLine>, Refusal> {
        Ok(self.0.get(&pr.to_string()).cloned().unwrap_or_default())
    }
}

/// The developer's line on `url` that it may merge by itself after `after`.
fn line(url: &str, after: &[&str]) -> Outcome<MergeLine> {
    Ok(MergeLine {
        id: "M-200000".parse()?,
        by: "local_developer".to_owned(),
        pr: url.parse()?,
        sha: HEAD.to_owned(),
        tested_on: None,
        joint: false,
        unnamed: None,
        by_itself: Some(ByItself {
            after: after.iter().map(|other| other.parse()).collect::<Result<_, _>>()?,
        }),
    })
}

/// A commit by `login`.
fn commit(sha: &str, at: &str, login: Option<Login>) -> Outcome<Committed> {
    Ok(Committed {
        sha: sha.parse()?,
        at: at.parse()?,
        by: login,
    })
}

/// A comment of `login`, one of the repository's people or not, written at `at` and edited at `edited`.
fn comment(login: &str, member: bool, at: &str, edited: Option<&str>) -> Outcome<Note> {
    Ok(Note {
        author: Login::from(login),
        at: at.parse()?,
        edited: edited.map(str::parse).transpose()?,
        url: format!("{URL}#issuecomment-1"),
        bot: false,
        says: true,
        agent: false,
        member,
        commit: false,
        text: "Wait for me".to_owned(),
    })
}

/// A request that merges by itself, its line and what stands against it.
struct Complete {
    pr: &'static str,
    desk: Desk,
    github: FakeGitHub,
    lines: Lines,
}

impl Complete {
    fn open() -> Outcome<Complete> {
        let mut github = github();
        github.ci.get_mut(URL).ok_or("PR 9's checks")?.required = vec!["tests".to_owned()];
        let touched = Touched {
            commits: vec![
                commit(OLDER, BEFORE, Some(Login::from(&*OWNER_LOGIN)))?,
                commit(HEAD, MADE, Some(Login::app()))?,
            ],
            notes: Vec::new(),
        };
        github.touched.insert(URL.to_owned(), touched);
        Ok(Complete {
            pr: URL,
            desk: Complete::on(Desk::open()?.approved(URL)?)?,
            github,
            lines: Lines(BTreeMap::from([(URL.to_owned(), vec![line(URL, &[])?])])),
        })
    }

    /// `desk`, where requests of the company's repo may merge by themselves.
    fn on(desk: Desk) -> Outcome<Desk> {
        desk.with_merge_table(&format!(
            "[gate.merge.self]\nrepos = [{REPO:?}]\nby_hand = [\"security\"]\nby_hand_paths = [\"**/Cargo.lock\"]\n\
             [[gate.merge.self.after_merge]]\nrepo = {REPO:?}\njobs = [\"The page\"]\npaths = [\"web/**\"]\n"
        ))
    }

    /// Has it change `path` alone.
    fn changes(&mut self, path: &str) {
        self.github.files.insert(URL.to_owned(), vec![path.to_owned()]);
    }

    /// Its line.
    fn line(&mut self) -> Outcome<&mut MergeLine> {
        let lines = self.lines.0.get_mut(URL).ok_or("PR 9's lines")?;
        Ok(lines.last_mut().ok_or("PR 9's line")?)
    }

    fn touched(&mut self) -> Outcome<&mut Touched> {
        Ok(self.github.touched.get_mut(URL).ok_or("who touched PR 9")?)
    }

    /// What keeps it from merging by itself, each in words.
    fn leaves(&self) -> Outcome<Vec<String>> {
        let mut co = self.desk.co("manager");
        let found = co.by_itself(&self.github, &self.lines, &self.pr.parse()?)?;
        Ok(found.leaves.iter().map(Leaves::to_string).collect())
    }
}

/// A change to a complete request.
type Edit = fn(&mut Complete) -> Outcome;

/// Break: leave out any one reason, and its request merges by itself.
#[test]
fn each_reason_alone_keeps_a_complete_request_from_merging_by_itself() -> Outcome {
    assert_eq!(Complete::open()?.leaves()?, Vec::<String>::new());
    let cases: &[(&str, Edit)] = &[
        ("does not carry `--by-itself`", |request| {
            request.line()?.by_itself = None;
            Ok(())
        }),
        ("has no merge line open", |request| {
            request.line()?.by = "local_manager".to_owned();
            Ok(())
        }),
        ("names no full commit: aaaa", |request| {
            request.line()?.sha = "aaaa".to_owned();
            Ok(())
        }),
        ("read what changed first", |request| {
            request.line()?.sha = OLDER.to_owned();
            Ok(())
        }),
        ("a joint request", |request| {
            request.line()?.joint = true;
            let text = IssueText {
                opened: BEFORE.parse()?,
                body: None,
            };
            request.github.issue_texts.insert(URL.to_owned(), text);
            Ok(())
        }),
        ("all work is held by", |request| {
            request.desk.staff(Change::Held {
                at: SINCE.parse()?,
                entry: "P-1".to_owned(),
                words: "stop".to_owned(),
            })
        }),
        ("is a draft", |request| {
            request.github.ci.get_mut(URL).ok_or("PR 9's checks")?.draft = true;
            Ok(())
        }),
        ("working out whether it merges", |request| {
            let merge = request.github.merge_state.get_mut(URL).ok_or("PR 9's merge state")?;
            merge.status = MergeStatus::Unknown;
            Ok(())
        }),
        ("allows no squash", |request| {
            let merge = request.github.merge_state.get_mut(URL).ok_or("PR 9's merge state")?;
            merge.methods.squash = false;
            Ok(())
        }),
        ("checks still running", |request| {
            request.github.ci.get_mut(URL).ok_or("PR 9's checks")?.state = Some(RollupState::Pending);
            Ok(())
        }),
        ("no check is required", |request| {
            request.github.ci.get_mut(URL).ok_or("PR 9's checks")?.required.clear();
            Ok(())
        }),
        ("none ran at its head", |request| {
            request.github.ci.get_mut(URL).ok_or("PR 9's checks")?.state = None;
            Ok(())
        }),
        ("asked", |request| {
            let changes = Verdict {
                sha: Some(HEAD.to_owned()),
                ..verdict_of("team-lead", Decision::Changes)
            };
            request.desk.write_as("team-lead", changes)
        }),
        ("drops the old column", |request| {
            *request.desk.holds.0.borrow_mut() = Some(vec![Told::hold()?]);
            Ok(())
        }),
        ("a fork", |request| {
            request.github.ci.get_mut(URL).ok_or("PR 9's checks")?.cross = true;
            Ok(())
        }),
        ("is by bo", |request| {
            request.touched()?.commits[0].by = Some(Login::from("bo"));
            Ok(())
        }),
        ("is by no account GitHub knows", |request| {
            request.touched()?.commits[0].by = None;
            Ok(())
        }),
        ("does not list aaaa", |request| {
            request.touched()?.commits.pop();
            Ok(())
        }),
        ("bo wrote on it: ", |request| {
            let note = comment("bo", true, BEFORE, None)?;
            request.touched()?.notes.push(note);
            Ok(())
        }),
        ("eve wrote on it since its head", |request| {
            let note = comment("eve", false, SINCE, None)?;
            request.touched()?.notes.push(note);
            Ok(())
        }),
        ("eve wrote on it since its head", |request| {
            let note = comment("eve", false, BEFORE, Some(SINCE))?;
            request.touched()?.notes.push(note);
            Ok(())
        }),
        ("is one of by_hand_paths", |request| {
            request.changes("Cargo.lock");
            Ok(())
        }),
        ("(build/approvals.toml): ", |request| {
            request.changes(".github/workflows/ci.yaml");
            Ok(())
        }),
        (RUN, |request| {
            request.changes("build/checks.toml");
            Ok(())
        }),
        ("has no approve", |request| {
            request.desk = Complete::on(Desk::open()?)?;
            Ok(())
        }),
        ("about each merge (co task merges)", |request| {
            let asks = MergesWithoutOwner {
                on: false,
                decision: None,
                word: None,
            };
            request.desk.write_as("manager", asks)
        }),
        ("no task links it", |request| {
            request.pr = SECOND;
            Ok(())
        }),
        ("tagged security", |request| {
            let tag = PrTagged {
                url: URL.to_owned(),
                importance: "security".to_owned(),
                groups: Vec::new(),
            };
            request.desk.write_as("team-lead", tag)
        }),
    ];
    for (why, change) in cases {
        let mut request = Complete::open()?;
        change(&mut request)?;
        let leaves = request.leaves()?;
        assert!(leaves.iter().any(|told| told.contains(why)), "{why}: {leaves:?}");
    }
    let mut old = Complete::open()?;
    let note = comment("eve", false, BEFORE, None)?;
    old.touched()?.notes.push(note);
    assert_eq!(
        old.leaves()?,
        Vec::<String>::new(),
        "a stranger's word from before the head"
    );
    Ok(())
}

/// A run of `workflow` that a push to the default branch started, which ended as `conclusion`.
fn pushed(id: u64, workflow: &str, conclusion: Conclusion) -> Outcome<ActionsRun> {
    Ok(ActionsRun {
        path: workflow.to_owned(),
        head_repo: REPO.to_owned(),
        head_branch: TRUNK.to_owned(),
        head_sha: OLDER.parse()?,
        status: RunStatus::Completed,
        conclusion: Some(conclusion),
        event: RunEvent::Other,
        id,
        attempt: 1,
    })
}

/// How the job `name` of a run ended, on a `machine` or without one.
fn job(name: &str, machine: bool, conclusion: Conclusion) -> JobAttempt {
    JobAttempt {
        id: 1,
        name: name.to_owned(),
        attempt: 1,
        machine,
        status: RunStatus::Completed,
        conclusion: Some(conclusion),
        started: None,
        ended: None,
    }
}

/// Breaks: read the newest run alone, and one that was dropped hides the red one under it; read past a pass, and a
/// repaired branch stays red; count a run no machine took, and GitHub's trouble stops every merge.
#[test]
fn a_red_default_branch_keeps_every_request_until_the_same_workflow_passes() -> Outcome {
    let failed = || vec![job("Tests on macOS", true, Conclusion::Failure)];
    let given_up = || {
        vec![
            job("Tests on Linux", false, Conclusion::Cancelled),
            job("tests", true, Conclusion::Failure),
        ]
    };
    let told = |runs: Vec<ActionsRun>, jobs: Vec<(u64, Vec<JobAttempt>)>| -> Outcome<Vec<String>> {
        let mut request = Complete::open()?;
        let trunk = (REPO.to_owned(), TRUNK.to_owned());
        request.github.pushed_runs.insert(trunk, runs);
        let jobs = jobs.into_iter().map(|(run, jobs)| ((REPO.to_owned(), run), jobs));
        request.github.attempts.extend(jobs);
        request.leaves()
    };
    let red = [format!(
        "{TRUNK} is red: the job \"Tests on macOS\" failed, https://github.com/{REPO}/actions/runs/7"
    )];
    let run = |id, conclusion| pushed(id, "macos.yml", conclusion);

    assert_eq!(told(vec![run(7, Conclusion::Failure)?], vec![(7, failed())])?, red);
    let dropped = vec![
        run(9, Conclusion::Cancelled)?,
        pushed(8, "ci.yml", Conclusion::Success)?,
        run(7, Conclusion::Failure)?,
    ];
    assert_eq!(told(dropped, vec![(7, failed())])?, red);
    let repaired = vec![run(8, Conclusion::Success)?, run(7, Conclusion::Failure)?];
    assert_eq!(told(repaired, vec![(7, failed())])?, Vec::<String>::new());
    let unserved = vec![run(7, Conclusion::Failure)?];
    assert_eq!(told(unserved, vec![(7, given_up())])?, Vec::<String>::new());
    Ok(())
}

/// Breaks: let a red job of the page keep every request; let it keep none; count the check that fails with it; look at
/// the first failed job alone; let a run whose lints still go on hide the red one before it.
#[test]
fn a_job_that_runs_after_a_merge_keeps_the_requests_whose_files_it_tests() -> Outcome {
    let told = |changes: &str, failed: &[&str]| -> Outcome<Vec<String>> {
        let mut request = Complete::open()?;
        request.changes(changes);
        // The page failed in the run that goes on, and its lints are not done.
        let going = ActionsRun {
            conclusion: None,
            ..pushed(8, "ci.yml", Conclusion::Failure)?
        };
        let lints = JobAttempt {
            conclusion: None,
            ..job("Lints", true, Conclusion::Failure)
        };
        let page = job("The page", true, Conclusion::Failure);
        request.github.attempts.insert((REPO.to_owned(), 8), vec![page, lints]);
        let runs = vec![going, pushed(7, "ci.yml", Conclusion::Failure)?];
        let trunk = (REPO.to_owned(), TRUNK.to_owned());
        request.github.pushed_runs.insert(trunk, runs);
        // `tests` is the check that a merge requires, which fails with any other.
        let failed = failed.iter().chain(&["tests"]);
        let jobs = failed.map(|name| job(name, true, Conclusion::Failure)).collect();
        request.github.attempts.insert((REPO.to_owned(), 7), jobs);
        request.leaves()
    };
    let red = |job: &str, run: u32| {
        [format!(
            "{TRUNK} is red: the job \"{job}\" failed, https://github.com/{REPO}/actions/runs/{run}"
        )]
    };
    assert_eq!(told("web/main.js", &["The page"])?, red("The page", 8));
    assert_eq!(told("src/lib.rs", &["The page"])?, Vec::<String>::new());
    assert_eq!(told("src/lib.rs", &["The page", "Lints"])?, red("Lints", 7));
    assert_eq!(told("src/lib.rs", &[])?, red("tests", 7));
    Ok(())
}

/// Break: count the jobs of each attempt.
#[test]
fn a_job_that_passed_when_run_again_ends_what_was_red_before() -> Outcome {
    let mut request = Complete::open()?;
    request.changes("src/lib.rs");
    let again = ActionsRun {
        attempt: 2,
        ..pushed(8, "ci.yml", Conclusion::Failure)?
    };
    let second = |job: JobAttempt| JobAttempt { attempt: 2, ..job };
    let page = || job("The page", true, Conclusion::Failure);
    let jobs = vec![
        page(),
        job("Lints", true, Conclusion::Failure),
        second(page()),
        second(job("Lints", true, Conclusion::Success)),
    ];
    let before = vec![job("Lints", true, Conclusion::Failure)];
    let attempts = [((REPO.to_owned(), 8), jobs), ((REPO.to_owned(), 7), before)];
    request.github.attempts.extend(attempts);
    let runs = vec![again, pushed(7, "ci.yml", Conclusion::Failure)?];
    let trunk = (REPO.to_owned(), TRUNK.to_owned());
    request.github.pushed_runs.insert(trunk, runs);
    assert_eq!(request.leaves()?, Vec::<String>::new());
    Ok(())
}

/// Breaks: take a closed request for a merged one; look one step far, and the circle over the third is not seen.
#[test]
fn a_line_waits_until_each_request_it_names_is_merged() -> Outcome {
    let told = |state: PrState, others: &[(&str, &[&str])]| -> Outcome<Vec<String>> {
        let mut request = Complete::open()?;
        request.line()?.by_itself = line(URL, &[SECOND])?.by_itself;
        for (url, after) in others {
            request.lines.0.insert((*url).to_owned(), vec![line(url, after)?]);
        }
        request.github.states.insert(SECOND.to_owned(), state);
        request.leaves()
    };
    assert_eq!(told(PrState::Merged, &[])?, Vec::<String>::new());
    assert_eq!(
        told(PrState::Open, &[])?,
        [format!("it merges after {SECOND}, which is open")]
    );
    assert_eq!(
        told(PrState::Closed, &[])?,
        [format!("it merges after {SECOND}, which was closed unmerged")]
    );
    let circle = [format!("it merges after {SECOND}, which waits for it")];
    assert_eq!(told(PrState::Open, &[(SECOND, &[URL])])?, circle);
    assert_eq!(told(PrState::Open, &[(SECOND, &[THIRD]), (THIRD, &[URL])])?, circle);
    let beside = told(PrState::Open, &[(SECOND, &[THIRD]), (THIRD, &[SECOND])])?;
    assert_eq!(beside, [format!("it merges after {SECOND}, which is open")]);
    Ok(())
}

/// A read that fails is no yes. Break: take it for an empty list.
#[test]
fn a_read_that_fails_merges_nothing_by_itself() -> Outcome {
    let mut request = Complete::open()?;
    request.github.touched.clear();
    assert!(request.leaves().is_err());
    Ok(())
}
