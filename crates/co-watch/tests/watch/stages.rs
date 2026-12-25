//! `stages.read`: how far each open row is, on a store whose requests a GitHub in memory tells.

use std::sync::{Arc, Mutex};

use co_core::company::PROGRAM_REPOSITORY;
use co_core::daemon::Serves as _;
use co_core::{Build, Config, Decision, PrRow, PrSettled, PrState, StaffLimits};
use co_fixtures::clock::Hands;
use co_fixtures::github::{Asked, Batch, FakeGitHub, ci_at};
use co_fixtures::tasks::{AT, HEAD, REPO, TaskFolder, URL, commit_id, linked, pull, session, verdict_of};
use co_github::{Carry, KeptCarry, Known, RollupState, Settlement, Title};
use co_messages::members::KeptStaff;
use co_store::Stage;
use co_store::steps::StepRow;
use co_store::task::TaskFile;
use co_watch::event::GitHubEvent;
use co_watch::headchecks::HeadChecks;
use co_watch::hook::Kind;
use co_watch::prs::Hears as _;
use co_watch::stages::{Ask, StageReads, Stages};
use tempfile::TempDir;

use crate::moves::room;

const AUTHOR: &str = "local_developer";
const MERGE: &str = "cccccccccccccccccccccccccccccccccccccccc";
/// The commit this program was built at, as a release build names it.
const BUILT: &str = "bbbbbbbb";

/// The staffed task with a plan, and the route over it.
struct Epic {
    folder: TaskFolder,
    task: String,
    _kept: TempDir,
}

impl Epic {
    /// A task whose rows are `Oven`, taken by the member who linked [`URL`] for it; `Door`, which nobody began; and
    /// `Sign`, which waits for `Door`.
    fn open() -> Epic {
        let folder = TaskFolder::open();
        let task = folder.staffed().id;
        let plan = "| task | owner | after | state |\n|---|---|---|---|\n\
                    | Oven: it bakes | dry-developer (took; was free (developer)) | | open |\n\
                    | Door: it opens | free (developer) | | open |\n\
                    | Sign: it hangs | free (developer) | Door | open |\n";
        std::fs::write(folder.root().join(&task).join(TaskFile::Plan.to_string()), plan).expect("a plan");
        let list = "Write the type\nPrint it\nLook at it live".parse().expect("steps");
        let at = AT.parse().expect("a moment");
        let steps = [
            StepRow::written(at, AUTHOR, "Oven", list),
            StepRow::done(at, AUTHOR, "Oven", &"Write the type".parse().expect("a step")),
        ];
        let steps = steps
            .map(|row| serde_json::to_string(&row).expect("a line") + "\n")
            .concat();
        std::fs::write(folder.root().join(&task).join(TaskFile::Steps.to_string()), steps).expect("the steps");
        let epic = Epic {
            folder,
            task,
            _kept: tempfile::tempdir().expect("a folder"),
        };
        epic.links(URL);
        epic
    }

    /// The author links the request at `url` for `Oven`.
    fn links(&self, url: &str) {
        let row = PrRow {
            url: pull(url),
            row: "Oven".to_owned(),
            beside: Vec::new(),
        };
        for body in [linked(url), row.into()] {
            self.folder
                .append(&self.task, &session(AUTHOR), body, None)
                .expect("a link");
        }
    }

    /// The task records the request at `url` as merged.
    fn merges(&self, url: &str) {
        let merged = PrSettled {
            url: pull(url),
            state: PrState::Merged,
        };
        self.folder
            .append(&self.task, &session("co-watch"), merged.into(), None)
            .expect("a settle");
    }

    /// The route, with `github` in GitHub's place.
    fn reads(&self, github: FakeGitHub) -> StageReads<FakeGitHub> {
        let (github, room) = (Arc::new(github), room(self._kept.path()));
        StageReads {
            staff: Arc::new(KeptStaff::of(Arc::clone(self.folder.shared().reading()))),
            store: Arc::clone(self.folder.shared().reading()),
            checks: Arc::new(HeadChecks::of(Arc::clone(&github), Arc::clone(&room))),
            carry: Arc::new(KeptCarry::new(
                github,
                Known::new(self._kept.path()),
                Carry::monotonic(),
            )),
            config: Config::load(&Build::compiled()).expect("the build's tables"),
            limits: Arc::new(StaffLimits::default()),
            questions: room,
            built: Some(BUILT.to_owned()),
            held: Mutex::default(),
            lacks: Mutex::default(),
            reading: Mutex::default(),
            clock: Arc::new(Hands::at(AT.parse().expect("a moment"))),
        }
    }
}

/// A GitHub on which [`URL`] is open with checks that passed.
fn github() -> FakeGitHub {
    let ci = ci_at(HEAD, Some(RollupState::Success), "oven", "main");
    FakeGitHub {
        ci: [(URL.to_owned(), ci)].into(),
        ..FakeGitHub::default()
    }
}

fn stage(stages: &Stages, row: &str) -> Option<Stage> {
    let found = stages.rows.iter().find(|(key, _)| key.row == row);
    found.map(|(_, standing)| standing.stage)
}

/// The rows of a task with their steps, and their sum. Breaks: ask the requests of no row; leave the steps out.
#[test]
fn each_open_row_has_its_stage() {
    let epic = Epic::open();
    let stages = epic.reads(github()).serve(Ask::default()).expect("the store reads");
    let found = ["Oven", "Door", "Sign"].map(|row| stage(&stages, row));
    let expected = [Stage::InReview, Stage::NotStarted, Stage::Waiting].map(Some);
    assert_eq!(found, expected, "{stages:#?}");
    assert_eq!(stages.failed, None);

    let id = epic.task.parse().expect("a task");
    let sum = "1 in review; 1 not started; 1 waiting";
    assert_eq!(stages.counted(&id).to_string(), sum);
    let oven = stages.rows.values().find(|row| row.stage == Stage::InReview);
    let oven = oven.expect("the row in review").to_string();
    assert!(oven.starts_with("in review, 1 of 3 steps done: "), "{oven}");
    assert!(
        oven.contains(URL) && oven.contains("last change 2026-12-17T10:00:00"),
        "{oven}"
    );
}

/// A merged change of the program itself is live once the program that runs holds it, and GitHub is asked that once.
/// Breaks: take each merge for live; ask at each read.
#[test]
fn a_merge_of_the_program_waits_for_its_version() {
    let program = format!("https://github.com/{PROGRAM_REPOSITORY}/pull/7");
    for (holds, expected) in [(true, Stage::Live), (false, Stage::Merged)] {
        let epic = Epic::open();
        epic.merges(URL);
        epic.links(&program);
        epic.merges(&program);
        let mut github = github();
        let settlement = Settlement {
            state: PrState::Merged,
            title: Title {
                text: "An oven".to_owned(),
                outside: false,
            },
            at: None,
            by: String::new(),
            branch: "oven".to_owned(),
            fork: false,
            head: commit_id(HEAD),
            commit: Some(commit_id(MERGE)),
        };
        github.settled.insert(program.clone(), settlement);
        let of = (PROGRAM_REPOSITORY.to_string(), MERGE.to_owned(), BUILT.to_owned());
        match holds {
            true => github.holds.insert(of.clone()),
            false => github.lacks.insert(of.clone()),
        };
        let reads = epic.reads(github);
        for _ in 0..2 {
            let stages = reads.serve(Ask::default()).expect("the store reads");
            assert_eq!(stage(&stages, "Oven"), Some(expected), "{stages:#?}");
        }
        let github = reads.checks.github();
        assert_eq!(github.count(&Asked::Contains(of.0, of.1, of.2)), 1);
    }
}

/// Where GitHub does not answer, or names no request at that link, a row with it is left out and the answer says why; the
/// others stand. Breaks: call such a row's stage by what the store knows; leave it out without a word.
#[test]
fn a_row_nobody_told_of_is_left_out() {
    let mut silent = github();
    silent.failing.insert(Batch::Checks);
    for github in [silent, FakeGitHub::default()] {
        let epic = Epic::open();
        let stages = epic.reads(github).serve(Ask::default()).expect("the store reads");
        assert_eq!(stage(&stages, "Oven"), None);
        assert_eq!(stage(&stages, "Door"), Some(Stage::NotStarted));
        assert!(stages.failed.is_some());
    }
}

/// What a request lacks is kept until something moves it: a verdict in its thread, or an event of its repository. Breaks:
/// leave what was said out of `KeptLacks::stands`; hear no push; forget it at another repository's push.
#[test]
fn what_a_request_lacks_stands_until_it_moves() {
    let epic = Epic::open();
    let reads = epic.reads(github());
    let next = || {
        let stages = reads.serve(Ask::default()).expect("the store reads");
        let oven = stages.rows.values().find(|row| row.requests == [pull(URL)]);
        oven.unwrap_or_else(|| panic!("{stages:#?}")).next.clone()
    };
    let kept = || reads.lacks.lock().expect("an unpoisoned lock").len();
    assert!(next().contains("approves"), "{}", next());
    assert_eq!(kept(), 1);

    let changes = verdict_of("team-lead", Decision::Changes);
    epic.folder
        .append(
            &epic.task,
            &session("local_team-lead"),
            changes.into(),
            Some("Mend it."),
        )
        .expect("a verdict");
    assert_eq!(next(), "its member answers the changes asked for");

    let push = |repo: &str| GitHubEvent {
        delivery: None,
        kind: Kind::Push,
        repo: repo.parse().expect("a repo"),
        number: None,
        head: None,
        outside: None,
        going: false,
        change: None,
        branch: Some("main".to_owned()),
        workflow: None,
        base: None,
    };
    reads.hear(&push("ada/elsewhere"));
    assert_eq!(kept(), 1);
    reads.hear(&push(REPO));
    assert_eq!(kept(), 0);
}
