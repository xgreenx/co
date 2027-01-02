//! The duty that has the tests of the fence run for each new commit.

use std::{
    fs,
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
        Asked,
        ChecksNews,
        End,
        FenceTests,
        FenceTestsTold,
        LastCall,
        RunsTests,
    },
    hook::Kind,
    prs::Hears as _,
};
use jiff::Timestamp;
use serde::Deserialize;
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
struct Case {
    _folder: TempDir,
    file: PathBuf,
    starts: Starts,
    news: ChecksNews,
    duty: FenceTests<Starts>,
    told: FenceTestsTold,
    ended: i64,
}

impl Case {
    fn open() -> Case {
        let folder = TempDir::new().expect("a folder");
        let file = folder.path().join("builds/fence-tests.json");
        let (news, bell) = ChecksNews::of(repo("acme/co"), "ci.yml");
        let starts = Starts::default();
        Case {
            duty: FenceTests::of(starts.clone(), file.clone(), bell).expect("the duty"),
            _folder: folder,
            file,
            starts,
            news,
            told: FenceTestsTold::default(),
            ended: 0,
        }
    }

    /// Whether a pass starts the program, and what it tells.
    fn pass(&mut self) -> (bool, Vec<Tell>) {
        let tells = self
            .duty
            .pass(&mut self.told, Timestamp::UNIX_EPOCH)
            .expect("a pass");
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

/// Breaks: try again at once, or only at the next news or hour; tell of the first call that gave way, or of each after three
/// hours; or say nothing.
#[test]
fn tests_that_give_way_for_hours_are_tried_again_and_told_once() {
    let mut case = Case::open();
    case.pass();
    let since = Timestamp::from_second(1).expect("a time");
    let hour = 60 * 60;
    for (ended, tells) in [(1, 0), (hour, 0), (4 * hour, 1), (5 * hour, 0)] {
        case.ended = ended;
        let (started, told) = case.after(End::GaveWay { since });
        assert!(!started, "{ended}");
        assert_eq!(told.len(), tells, "{ended}: {told:?}");
        let next = case.duty.every(Timestamp::UNIX_EPOCH);
        assert_eq!(next.as_secs(), 10 * 60, "{ended}");
        // News between them, or the ten minutes.
        assert_eq!(case.pass(), (true, vec![]));
        assert_eq!(case.duty.every(Timestamp::UNIX_EPOCH).as_secs(), 60 * 60);
    }
    // The next that give way are counted anew.
    case.after(ran('a', &[]));
    let since = Timestamp::from_second(case.ended).expect("a time");
    assert_eq!(case.after(End::GaveWay { since }).1, []);
}

/// Breaks: hear of an ask at the next news or hour alone; take one that was met for open; or take one for met that came while the
/// tests ran for another.
#[test]
fn an_ask_is_heard_at_once_and_stands_until_it_is_met() {
    let case = Case::open();
    let asked = |at| Asked {
        at: Timestamp::from_second(at).expect("a time"),
    };
    let open = || Asked::open(&case.file).expect("an ask");
    assert_eq!(open(), None);
    let before = case.duty.follows();
    let texts = || -> Vec<Vec<u8>> {
        let read = |file| fs::read(file).expect("a file that is there from the start");
        before.iter().map(read).collect()
    };
    let laid = texts();
    asked(1).keep(&case.file).expect("the ask");
    assert_ne!(texts(), laid, "the duty follows the file of who asks");
    assert_eq!(open(), Some(asked(1)));
    asked(2).keep(&case.file).expect("the ask");
    asked(1).meet(&case.file).expect("its end");
    assert_eq!(open(), Some(asked(2)));
    asked(2).meet(&case.file).expect("its end");
    assert_eq!(open(), None);
}

/// How far a call came, as a version reads it that knows of no tests that gave way.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
enum EndBefore {
    Ran {},
    NotRun { commit: Option<Sha>, why: String },
}

/// The same of the whole file.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct LastCallBefore {
    at: Timestamp,
    end: EndBefore,
}

/// Breaks: write a kind of end that the version before does not know, and after a step back to it each call refuses; read
/// tests that gave way as ones that did not run; or take what an earlier call left for the last one's end.
#[test]
fn tests_that_gave_way_read_in_the_version_before_too() {
    let case = Case::open();
    let file = &case.file;
    let [first, second] =
        [1, 2].map(|second| Timestamp::from_second(second).expect("a time"));
    let gave_way = LastCall {
        at: second,
        end: End::GaveWay { since: first },
    };
    gave_way.keep(file).expect("the end");
    assert_eq!(LastCall::read(file).expect("the end"), Some(gave_way));
    let text = fs::read(file).expect("the file");
    let before: LastCallBefore = serde_json::from_slice(&text).expect("it reads");
    assert_eq!(before.at, second);
    assert!(
        matches!(&before.end, EndBefore::NotRun { commit: None, why } if !why.is_empty()),
        "{before:?}"
    );

    let later = LastCall {
        at: Timestamp::from_second(3).expect("a time"),
        end: not_run(),
    };
    later.keep(file).expect("the end");
    assert_eq!(LastCall::read(file).expect("the end"), Some(later));
}

/// A commit may have landed while the last one's tests ran. Break: wait an hour for it.
#[test]
fn a_run_is_followed_by_a_look_for_the_next_commit() {
    let mut case = Case::open();
    case.pass();
    assert!(case.after(ran('a', &[])).0);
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
        let Case { duty, news, .. } = Case::open();
        let mut bell = duty.news().expect("the news").expect("a bell");
        news.hear(&heard);
        // Nobody rings from here on, so a wait ends.
        drop(news);
        assert_eq!(bell.wait().is_ok(), rings, "{heard:?}");
    }
}
