//! How a run whose tests GitHub's Mac has hears of its end.

use std::{
    fs,
    path::PathBuf,
    sync::Arc,
    thread,
};

use co_core::{
    Build,
    Sha,
};
use co_github::{
    Conclusion,
    RunEvent,
};
use co_run::{
    Adder,
    Host,
    HostedEnd,
    Lane,
    Place,
    Runs,
    What,
};
use co_watch::{
    duty::Duty as _,
    event::GitHubEvent,
    hook::Kind,
    hostedends::{
        Awaited,
        HostedEnds,
        HostedNews,
        Unheard,
    },
    prs::Hears as _,
};
use jiff::{
    SignedDuration,
    Timestamp,
};
use tempfile::TempDir;

use crate::{
    places::Leaves as _,
    runqueue::{
        Case,
        FIRST,
        LOG,
        NAMED,
        REPO,
    },
};

const OTHER: &str = "89abcdef0123456789abcdef0123456789abcdef";

/// A queue, and a company whose sandbox tests GitHub's Mac runs.
struct Desk {
    folder: TempDir,
    runs: Runs,
}

impl Desk {
    fn new() -> Desk {
        let folder = tempfile::tempdir().expect("a folder");
        let lanes = format!(
            "programs = [\"cargo test\"]\n[leaves]\nprograms = [\"cargo test\"]\nunseen = []\nthreads = 4\n\
             [leaves.hosted.\"{REPO}\"]\nstarts = [\"BOX\"]\nbranch = \"macos/\"\njobs = [\"{FIRST}\"]\n\
             [leaves.whole.\"{REPO}\"]\nbranch = \"linux/\"\ntests = \"Tests\"\n"
        );
        fs::write(folder.path().join("lanes.toml"), lanes).expect("the settings");
        let runs = Runs::at(folder.path().join("runs")).expect("the queue");
        Desk { folder, runs }
    }

    /// A run that pushed `commit`, and the file by which it hears.
    fn pushed(&self, commit: &Sha) -> (Place, PathBuf) {
        self.added(commit, Desk::named())
    }

    /// `what`, which pushed `commit`, and the file by which it hears.
    fn added(&self, commit: &Sha, what: What) -> (Place, PathBuf) {
        let place = self.runs.add(what, Timestamp::now().into());
        let place = place.expect("a place");
        let news = self.runs.hears_of(commit, place.id());
        (place, news.expect("the file"))
    }

    /// A run of tests by their name.
    fn named() -> What {
        What {
            owner: "local_ada".to_owned(),
            task: None,
            row: None,
            repo: Some(REPO.parse().expect("a repository")),
            clone: PathBuf::from("/work/engine"),
            folder: PathBuf::new(),
            commit: None,
            of_commit: false,
            tree: None,
            command: NAMED.split(' ').map(str::to_owned).collect(),
            lane: Lane::Away,
            front: None,
            alone: false,
            mac: None,
            server: None,
            public: true,
            part: None,
            in_turn: None,
            carries: Vec::new(),
            carried_by: None,
            picked: None,
            push: None,
            trial: false,
            adder: Adder::default(),
            github: None,
        }
    }

    /// A pass of a daemon that has just started and reads `case`'s GitHub.
    fn pass(&self, case: Case) -> Result<(), String> {
        let (_, heard) = HostedNews::of(self.runs.clone());
        let mut duty = HostedEnds {
            github: Arc::new(case.github),
            build: Build::at(self.folder.path()),
            runs: self.runs.clone(),
            heard,
        };
        let told = duty.pass(&mut (), Timestamp::now());
        told.map(drop).map_err(|error| error.to_string())
    }
}

impl Case {
    /// GitHub's Mac ended the tests so.
    fn on_a_mac(conclusion: Option<Conclusion>) -> Case {
        let mut case = Case::new();
        case.run(7, RunEvent::Other, &[(FIRST, 1, conclusion)]);
        case.log(7, LOG);
        case
    }
}

/// The run waits while one daemon goes and another comes, whose first pass finds an end that nobody heard of.
/// Breaks: ask for the runs of which a word came alone; tell of tests that go on; or leave the count out of the log.
#[test]
fn a_run_that_waits_hears_its_end_from_a_daemon_that_came_later() {
    let desk = Desk::new();
    let commit = Case::new().commit;
    let (place, news) = desk.pushed(&commit);
    let within = SignedDuration::from_secs(30);
    let end = thread::scope(|both| {
        let waits = both.spawn(|| {
            let awaited = Awaited::of(&news).map_err(|why| why.to_string())?;
            let end = awaited.end(Timestamp::now() + within, within);
            end.map_err(|why| why.to_string())
        });
        desk.pass(Case::on_a_mac(None)).expect("a pass");
        assert_eq!(HostedEnd::told(&news).expect("its text"), None);
        desk.pass(Case::on_a_mac(Some(Conclusion::Failure)))
            .expect("a pass of the next daemon");
        waits.join().expect("no panic")
    });
    let end = end.expect("an end");
    assert!(!end.passed);
    assert!(
        end.says.starts_with("on GitHub's Mac, these failed: ")
            && end
                .says
                .ends_with("test result: FAILED. 1 passed; 1 failed;"),
        "{}",
        end.says
    );
    desk.runs.leaves(place);
}

/// Each of the two is unreadable once, as the runs come in no order of their own.
/// Break: end the pass at the first run whose answer does not read.
#[test]
fn a_run_whose_answer_does_not_read_keeps_no_other_waiting() {
    let commits = [Case::new().commit, OTHER.parse().expect("a commit")];
    for readable in 0..commits.len() {
        let desk = Desk::new();
        let pushed = commits.each_ref().map(|commit| desk.pushed(commit));
        let mut case = Case::new();
        for (id, commit) in (7..).zip(&commits) {
            case.commit = commit.clone();
            case.run(
                id,
                RunEvent::Other,
                &[(FIRST, 1, Some(Conclusion::Failure))],
            );
            if *commit == commits[readable] {
                case.log(id, LOG);
            }
        }
        let error = desk.pass(case).expect_err("a log is missing");
        assert!(error.contains("no log of job"), "{error}");
        for (at, (place, news)) in pushed.into_iter().enumerate() {
            let end = HostedEnd::told(&news).expect("its text");
            assert_eq!(end.is_some(), at == readable);
            desk.runs.leaves(place);
        }
    }
}

/// Break: take a run of tests that nobody can list for one that goes on, and it waits till its time is over.
#[test]
fn tests_that_gave_no_result_end_their_run() {
    let desk = Desk::new();
    let (place, news) = desk.pushed(&Case::new().commit);
    desk.pass(Case::on_a_mac(Some(Conclusion::Cancelled)))
        .expect("a pass");
    let end = HostedEnd::told(&news).expect("its text").expect("an end");
    assert!(
        !end.passed && end.says.contains("gave no result"),
        "{end:?}"
    );
    desk.runs.leaves(place);
}

/// Breaks: ask of a run that is over, or of one that heard its end already.
#[test]
fn github_is_asked_only_for_runs_that_still_wait() {
    let desk = Desk::new();
    let commit = Case::new().commit;
    let (place, news) = desk.pushed(&commit);
    let waiting = || desk.runs.on_github().expect("the folder").len();
    assert_eq!(waiting(), 1);
    let end = HostedEnd {
        passed: true,
        says: "they passed".to_owned(),
    };
    desk.runs.ended_on_github(&commit, &end).expect("the file");
    assert_eq!(waiting(), 0);
    assert_eq!(HostedEnd::told(&news).expect("its text"), Some(end));

    let other = OTHER.parse().expect("a commit");
    let (later, _) = desk.pushed(&other);
    assert_eq!(waiting(), 1);
    desk.runs.leaves(later);
    assert_eq!(waiting(), 0);
    desk.runs.leaves(place);
}

/// Breaks: read a line that is still being written, or refuse one of a later version for a field that this one does not know.
#[test]
fn an_end_is_read_once_its_line_is_whole() {
    let desk = Desk::new();
    let (place, news) = desk.pushed(&Case::new().commit);
    let number = fs::read_to_string(&news).expect("its text");
    let line = r#"{"passed":true,"says":"they passed","later":1}"#;
    fs::write(&news, format!("{number}{line}")).expect("the file");
    assert_eq!(HostedEnd::told(&news).expect("its text"), None);
    fs::write(&news, format!("{number}{line}\n")).expect("the file");
    let end = HostedEnd::told(&news).expect("its text").expect("an end");
    assert!(end.passed);
    desk.runs.leaves(place);
}

/// Break: wait on once the time is over.
#[test]
fn a_run_that_hears_nothing_in_its_time_says_so() {
    let desk = Desk::new();
    let (place, news) = desk.pushed(&Case::new().commit);
    let awaited = Awaited::of(&news).expect("the file is followed");
    let within = SignedDuration::from_millis(50);
    let end = awaited.end(Timestamp::now() + within, within);
    assert!(matches!(end, Err(Unheard::Late(_))));
    desk.runs.leaves(place);
}

/// Breaks: ring for a commit that no run waits for, or for a workflow run that goes on; or keep the file of a run whose
/// process died for good.
#[test]
fn the_end_of_a_workflow_run_has_the_duty_look() {
    let desk = Desk::new();
    let commit = Case::new().commit;
    let event = |going, head: &Sha| GitHubEvent {
        delivery: None,
        kind: Kind::WorkflowRun,
        repo: REPO.parse().expect("a repository"),
        number: None,
        head: Some(head.clone()),
        outside: None,
        going,
        change: None,
        branch: None,
        workflow: Some("macos.yml".to_owned()),
        base: None,
    };
    let rings = |events: &[GitHubEvent]| {
        let (hears, heard) = HostedNews::of(desk.runs.clone());
        for event in events {
            hears.hear(event);
        }
        // With nobody left to ring, a wait ends at once: by a ring that came, else by an error.
        drop(hears);
        heard.taken().expect("the news").wait().is_ok()
    };
    assert!(!rings(&[event(false, &commit)]));
    let (place, news) = desk.pushed(&commit);
    let other = OTHER.parse().expect("a commit");
    assert!(!rings(&[event(true, &commit), event(false, &other)]));
    assert!(rings(&[event(false, &commit)]));

    let in_days = |days: i64| {
        let now = Timestamp::now() + SignedDuration::from_hours(24 * days);
        desk.runs.drop_unheard(now.into()).expect("the folder");
        news.exists()
    };
    assert!(in_days(6) && !in_days(8));
    desk.runs.leaves(place);
}

/// Breaks: end the run with the first job; tell an end for each job; or say that all is well where a job failed beside its
/// tests.
#[test]
fn a_whole_run_has_one_end_once_all_that_share_it_ended() {
    let passed = || Some(Conclusion::Success);
    let red = || Some(Conclusion::Failure);
    let end = |ends: [Option<Conclusion>; 2], second: &str| {
        let desk = Desk::new();
        let mut case = Case::new();
        let what = What {
            command: ["cargo", "test", "--workspace"].map(str::to_owned).to_vec(),
            github: Some(Host::Linux),
            ..Desk::named()
        };
        let (place, news) = desk.added(&case.commit, what);
        let [one, two] = ends;
        let jobs = [("Tests, 1 of 2", 1, one), ("Tests, 2 of 2", 1, two)];
        case.run(7, RunEvent::Other, &jobs);
        case.log(7, "    PASS [   0.003s] (1/1) engine::suite turns::first\n");
        case.log(8, second);
        desk.pass(case).expect("a pass");
        let end = HostedEnd::told(&news).expect("its text");
        desk.runs.leaves(place);
        end
    };
    let second = "    PASS [   0.003s] (1/1) engine::suite brakes::first\n";
    assert_eq!(end([passed(), None], second), None);
    assert_eq!(end([red(), None], second), None);
    let all = end([passed(), passed()], second).expect("an end");
    assert!(
        all.passed
            && all.says.starts_with("on GitHub's Linux machines, ")
            && all.says.ends_with("test result: ok. 2 passed; 0 failed;"),
        "{}",
        all.says
    );
    let beside = end([red(), passed()], second).expect("an end");
    assert!(
        !beside.passed && beside.says.contains("but Tests, 1 of 2: "),
        "{}",
        beside.says
    );
    let failed = second.replace("PASS", "FAIL");
    let one = end([passed(), red()], &failed).expect("an end");
    assert!(
        !one.passed && one.says.contains("test brakes::first ... FAILED"),
        "{}",
        one.says
    );
}
