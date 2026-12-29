//! The duties that have the tests of the fence run for each new commit, and the whole suite for each numbered version.

use std::{
    io,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{
            AtomicU32,
            Ordering,
        },
    },
};

use co_core::{
    Repo,
    Sha,
};
use co_watch::{
    duty::{
        Duty as _,
        Tell,
    },
    event::GitHubEvent,
    fencetests::{
        ChecksNews,
        End,
        Fenced,
        LastCall,
        RunsTests,
        SuiteTests,
        SuiteTestsTold,
        Tests,
        Whole,
    },
    hook::Kind,
    prs::Hears as _,
};
use jiff::{
    Timestamp,
    civil::time,
};
use tempfile::TempDir;

use crate::deploys::event;

/// How often the program was started.
#[derive(Clone, Default)]
struct Starts(Arc<AtomicU32>);

impl RunsTests for Starts {
    fn start(&self) -> io::Result<()> {
        self.0.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }
}

fn repo(name: &str) -> Repo {
    name.parse().expect("a repository")
}

fn commit(digit: char) -> Sha {
    digit.to_string().repeat(40).parse().expect("a commit")
}

fn ran(digit: char, red: &[&str]) -> End {
    ran_without(digit, red, &[])
}

/// The same on a machine that has no program for the tests `left`.
fn ran_without(digit: char, red: &[&str], left: &[&str]) -> End {
    let named = |tests: &[&str]| tests.iter().map(|test| (*test).to_owned()).collect();
    End::Ran {
        commit: commit(digit),
        red: named(red),
        left: named(left),
    }
}

fn not_run() -> End {
    End::NotRun {
        commit: Some(commit('e')),
        why: "the disk is full".to_owned(),
    }
}

/// The duty, and the file of the last call.
struct Case<T> {
    _folder: TempDir,
    file: PathBuf,
    starts: Starts,
    duty: SuiteTests<T, Starts>,
    told: SuiteTestsTold,
    ended: i64,
}

impl Case<Fenced> {
    fn open() -> Case<Fenced> {
        Case::rung().0
    }

    /// One with what it hears of commits by.
    fn rung() -> (Case<Fenced>, ChecksNews) {
        let (news, bell) = ChecksNews::of(repo("acme/co"), "ci.yml");
        (Case::of(Fenced(bell)), news)
    }
}

impl<T: Tests> Case<T> {
    fn of(tests: T) -> Case<T> {
        let folder = TempDir::new().expect("a folder");
        let file = folder.path().join("builds/tests.json");
        let starts = Starts::default();
        Case {
            duty: SuiteTests::of(tests, starts.clone(), file.clone()).expect("the duty"),
            _folder: folder,
            file,
            starts,
            told: SuiteTestsTold::default(),
            ended: 0,
        }
    }

    /// Whether a pass starts the program, and what it tells.
    fn pass(&mut self) -> (bool, Vec<Tell>) {
        self.pass_at(Timestamp::UNIX_EPOCH)
    }

    /// The same at `now`.
    fn pass_at(&mut self, now: Timestamp) -> (bool, Vec<Tell>) {
        let tells = self.duty.pass(&mut self.told, now).expect("a pass");
        (self.starts.0.swap(0, Ordering::Relaxed) == 1, tells)
    }

    /// The same once a call ended with `end`.
    fn after(&mut self, end: End) -> (bool, Vec<Tell>) {
        self.ended += 1;
        let at = Timestamp::from_second(self.ended).expect("a time");
        LastCall { at, end }.keep(&self.file).expect("the end");
        self.pass()
    }
}

/// Breaks: tell of the same tests at each commit, or of the first ones alone; say nothing once they pass again; or leave out
/// the last commit that passed.
#[test]
fn a_lead_hears_when_other_tests_fail_than_before() {
    let mut case = Case::open();
    assert_eq!(case.pass(), (true, vec![]));
    assert_eq!(case.after(ran('a', &[])).1, []);
    let [red] = <[Tell; 1]>::try_from(case.after(ran('b', &["one"])).1).expect("a word");
    assert!(!red.notice && red.text.contains("- `one`"), "{red:?}");
    assert!(red.text.contains(commit('a').as_str()), "{red:?}");
    assert!(red.text.contains(commit('b').as_str()), "{red:?}");
    assert_eq!(case.after(ran('c', &["one"])).1, []);
    let [other] =
        <[Tell; 1]>::try_from(case.after(ran('d', &["one", "two"])).1).expect("a word");
    assert!(other.text.contains("- `two`"), "{other:?}");
    let [passed] = <[Tell; 1]>::try_from(case.after(ran('f', &[])).1).expect("a word");
    assert!(
        passed.notice && passed.text.contains("all pass again"),
        "{passed:?}"
    );
    assert_eq!(case.after(ran('a', &[])).1, []);
}

/// Breaks: take a commit for passed whose tests did not all run; say that all pass again; say nothing of those left out, or say
/// it at each commit; or name them as failed.
#[test]
fn a_lead_hears_when_other_tests_are_left_out_than_before() {
    let mut case = Case::open();
    case.pass();
    assert_eq!(case.after(ran('a', &[])).1, []);
    let mut told = |end| <[Tell; 1]>::try_from(case.after(end).1);
    let [left] = told(ran_without('b', &[], &["node"])).expect("a word");
    assert!(!left.notice && left.text.contains("- `node`"), "{left:?}");
    assert!(left.text.contains("no program for them"), "{left:?}");
    assert!(!left.text.contains("fail"), "{left:?}");
    assert_eq!(told(ran_without('c', &[], &["node"])), Err(vec![]));
    let [red] = told(ran_without('d', &["one"], &["node"])).expect("a word");
    assert!(red.text.contains("- `one`"), "{red:?}");
    assert!(red.text.contains("- `node`"), "{red:?}");
    let [left] = told(ran_without('e', &[], &["node"])).expect("a word");
    assert!(!left.text.contains("all pass again"), "{left:?}");
    // None of those since ran them all.
    assert!(left.text.contains(commit('a').as_str()), "{left:?}");
    let [passed] = told(ran('f', &[])).expect("a word");
    assert!(passed.text.contains("all pass again"), "{passed:?}");
}

/// Breaks: try again at once, and a full disk has one build follow the other; tell of the first, or of each; or take it for
/// tests that passed.
#[test]
fn a_call_that_ran_no_tests_is_tried_later_and_told_at_the_second() {
    let mut case = Case::open();
    case.pass();
    case.after(ran('b', &["one"]));
    assert_eq!(case.after(not_run()), (false, vec![]));
    // The next news, or the hour.
    assert_eq!(case.pass(), (true, vec![]));
    let (started, told) = case.after(not_run());
    assert!(!started);
    let [told] = <[Tell; 1]>::try_from(told).expect("a word");
    assert!(told.text.contains("the disk is full"), "{told:?}");
    assert_eq!(case.after(not_run()).1, []);
    // The same test still fails.
    assert_eq!(case.after(ran('c', &["one"])).1, []);
    assert_eq!(case.after(not_run()).1, []);
    assert_eq!(case.after(not_run()).1.len(), 1);
}

/// A commit may have landed while the last one's tests ran. Break: wait an hour for it.
#[test]
fn a_run_is_followed_by_a_look_for_the_next_commit() {
    let mut case = Case::open();
    case.pass();
    assert!(case.after(ran('a', &[])).0);
}

/// Breaks: start the whole suite at the daemon's start, or at each pass of its window; start it long after its time; or leave
/// out the day after, or a window that goes on past midnight.
#[test]
fn the_whole_suite_is_tried_once_a_day_from_its_time_on() {
    let at = |text: &str| text.parse::<Timestamp>().expect("a time");
    for (from, passes) in [
        (
            time(2, 0, 0, 0),
            [
                ("2026-12-27T23:30:00Z", false),
                ("2026-12-28T01:59:00Z", false),
                ("2026-12-28T02:40:00Z", true),
                ("2026-12-28T03:40:00Z", false),
                ("2026-12-28T12:00:00Z", false),
                ("2026-12-29T02:10:00Z", true),
            ],
        ),
        (
            time(23, 30, 0, 0),
            [
                ("2026-12-27T01:31:00Z", false),
                ("2026-12-27T23:29:00Z", false),
                ("2026-12-28T00:20:00Z", true),
                ("2026-12-28T01:20:00Z", false),
                ("2026-12-28T23:29:00Z", false),
                ("2026-12-28T23:31:00Z", true),
            ],
        ),
    ] {
        let mut case = Case::of(Whole(from));
        for (now, starts) in passes {
            assert_eq!(case.pass_at(at(now)), (starts, vec![]), "{from} {now}");
        }
    }
}

/// Break: name the tests of the sandbox where the whole suite failed.
#[test]
fn a_lead_hears_which_tests_of_a_numbered_version_fail() {
    let mut case = Case::of(Whole(time(2, 0, 0, 0)));
    let (started, told) = case.after(ran('a', &["one"]));
    assert!(!started, "its end starts no other");
    let [told] = <[Tell; 1]>::try_from(told).expect("a word");
    let says = format!(
        "**Tests of a numbered version fail on this Mac, at {}:**",
        commit('a')
    );
    assert!(
        told.text.starts_with(&says) && told.text.contains("- `one`"),
        "{told:?}"
    );
}

/// Breaks: hear of a run that goes on, of a member's branch, or of another workflow or repository.
#[test]
fn the_checks_of_a_commit_on_main_ring() {
    let checks = || GitHubEvent {
        workflow: Some("ci.yml".to_owned()),
        branch: Some("main".to_owned()),
        going: false,
        ..event(Kind::WorkflowRun, "acme/co", "a")
    };
    let other = [
        GitHubEvent {
            going: true,
            ..checks()
        },
        GitHubEvent {
            branch: Some("mine".to_owned()),
            ..checks()
        },
        GitHubEvent {
            workflow: Some("release.yml".to_owned()),
            ..checks()
        },
        GitHubEvent {
            repo: repo("acme/other"),
            ..checks()
        },
        GitHubEvent {
            kind: Kind::Push,
            ..checks()
        },
    ];
    for (heard, rings) in [(checks(), true)]
        .into_iter()
        .chain(other.into_iter().map(|event| (event, false)))
    {
        let (Case { duty, .. }, news) = Case::rung();
        let mut bell = duty.news().expect("the news").expect("a bell");
        news.hear(&heard);
        // Nobody rings from here on, so a wait ends.
        drop(news);
        assert_eq!(bell.wait().is_ok(), rings, "{heard:?}");
    }
}
