//! The checks on a watched main branch: who hears that they are red, of what, and that they pass again.

use std::{
    collections::BTreeMap,
    sync::{
        Arc,
        atomic::Ordering,
    },
    time::Duration,
};

use co_core::{
    Live,
    PrLinked,
    PullRequestRef,
    Sha,
    daemon::Reply,
};
use co_fixtures::{
    github::{
        FakeGitHub,
        TRUNK,
    },
    tasks::{
        REPO,
        TaskFolder,
        session,
    },
};
use co_github::{
    Conclusion,
    JobAttempt,
    Landed,
    MainRow,
    RunEvent,
    RunStatus,
    WorkflowRun,
};
use co_messages::messages::record::Wake;
use co_store::called::called;
use co_watch::watched::WatchedRows;
use jiff::SignedDuration;
use serde_json::value::RawValue;

use crate::notices::{
    FromSocket as _,
    Ground,
    Heard,
    NoParks,
    Staffs as _,
    Worker,
    managing,
    pushed,
    run_ended,
};

/// How long a red branch waits for its repair.
const REPAIR: SignedDuration = SignedDuration::from_mins(30);
/// What nextest prints of a failed test up to its name, after GitHub's timestamp.
const FAILED: &str =
    "2026-12-23T18:05:10.123Z         FAIL [   0.011s] (2788/2792) co-web::web ";

/// What Playwright prints of a page's test that failed in five runs of a real branch, after GitHub's timestamp.
const PAGE: &str = "2026-12-23T19:52:41.118Z   1) [android] › tests/map.spec.ts:26:1 › the first view shows what is \
                    on now, and the sun counts what waits\n";

/// How the jobs of a run ended.
#[derive(Clone, Copy)]
enum Jobs {
    /// Every one passed.
    Passed,
    /// The gate passed, though the run counts as failed: a job got its machine at the second try.
    SecondTry,
    /// These tests failed.
    Red(&'static [&'static str]),
    /// The page's test of [`PAGE`] failed.
    RedPage,
    /// A test of this file failed, as vitest names it.
    RedFile(&'static str),
    /// None got a machine.
    NoMachine,
    /// A newer push came before any started.
    Cancelled,
    /// A person stopped it while its tests ran.
    Stopped,
    /// One failed, and GitHub no longer has its log.
    OldRed,
}

impl Jobs {
    /// How GitHub counts the run.
    fn conclusion(self) -> Conclusion {
        match self {
            Jobs::Passed => Conclusion::Success,
            Jobs::SecondTry
            | Jobs::Red(_)
            | Jobs::RedPage
            | Jobs::RedFile(_)
            | Jobs::NoMachine
            | Jobs::OldRed => Conclusion::Failure,
            Jobs::Cancelled | Jobs::Stopped => Conclusion::Cancelled,
        }
    }

    /// The jobs of run `n`.
    fn attempts(self, n: u64) -> Vec<JobAttempt> {
        let job = |name: &str, machine, conclusion| JobAttempt {
            id: n,
            name: name.into(),
            attempt: 1,
            machine,
            status: RunStatus::Completed,
            conclusion: Some(conclusion),
            started: None,
            ended: None,
        };
        let given_up = || job("Tests", false, Conclusion::Cancelled);
        match self {
            Jobs::Passed | Jobs::Cancelled => Vec::new(),
            Jobs::SecondTry => vec![
                given_up(),
                job("Tests, second try", true, Conclusion::Success),
                job("ci", true, Conclusion::Success),
            ],
            Jobs::Red(_) | Jobs::RedPage | Jobs::RedFile(_) | Jobs::OldRed => vec![
                job("Tests", true, Conclusion::Failure),
                job("ci", true, Conclusion::Failure),
            ],
            Jobs::Stopped => vec![
                job("Tests", true, Conclusion::Cancelled),
                job("ci", true, Conclusion::Failure),
            ],
            Jobs::NoMachine => vec![given_up(), job("ci", false, Conclusion::Skipped)],
        }
    }
}

/// The commit of run `n`.
fn commit(n: u64) -> Sha {
    format!("{n:040x}").parse().expect("a sha")
}

/// The link of run `n`.
fn link(n: u64) -> String {
    format!("https://github.com/{REPO}/actions/runs/{n}")
}

/// The link of the pull request run `n` tested.
fn pr(n: u64) -> PullRequestRef {
    PullRequestRef {
        repo: REPO.parse().expect("a repo"),
        number: n,
    }
}

/// A watched main branch whose runs end one after another, each of the pull request of its number: the staffed task's
/// developer linked 9, its peer 10, 12, 14 and 16, and nobody any other.
struct Branch {
    folder: TaskFolder,
    task: String,
    ground: Ground,
}

impl Branch {
    /// The branch whose runs ended as `runs` say, oldest first.
    fn of(runs: &[(u64, Jobs)], repair: SignedDuration) -> Branch {
        let folder = TaskFolder::open();
        let task = folder.staffed().id;
        for n in [10, 12, 14, 16] {
            let linked = PrLinked {
                url: pr(n).into(),
                author: String::new(),
            };
            folder
                .append(&task, &session("local_peer"), linked.into(), None)
                .expect("a link");
        }
        let jobs = |(n, jobs): &(u64, Jobs)| ((REPO.to_owned(), *n), jobs.attempts(*n));
        let log = |(n, jobs): &(u64, Jobs)| match jobs {
            Jobs::Red(tests) => {
                let lines: Vec<String> = tests
                    .iter()
                    .map(|test| format!("{FAILED}{test}\n"))
                    .collect();
                Some(((REPO.to_owned(), *n), lines.concat()))
            }
            Jobs::RedPage => Some(((REPO.to_owned(), *n), PAGE.to_owned())),
            Jobs::RedFile(file) => {
                Some(((REPO.to_owned(), *n), format!(" FAIL  {file} > lamp\n")))
            }
            _ => None,
        };
        let landed = |(n, _): &(u64, Jobs)| Landed {
            commit: commit(*n),
            tree: commit(*n),
            parent: None,
            pr: Some(pr(*n)),
        };
        let github = FakeGitHub {
            attempts: runs.iter().map(jobs).collect(),
            logs: runs.iter().filter_map(log).collect(),
            merged_in: BTreeMap::from([(
                REPO.to_owned(),
                runs.iter().rev().map(landed).collect(),
            )]),
            ..FakeGitHub::default()
        };
        let mut ground = Ground::of(&folder, github);
        ground.mains = Branch::watched(repair, "");
        let branch = Branch {
            folder,
            task,
            ground,
        };
        branch.list(runs);
        branch
    }

    /// The row of the branch in `runs.toml`, with the lines `more`.
    fn watched(repair: SignedDuration, more: &str) -> Live<WatchedRows> {
        let rows = format!(
            "[[main]]\nrepo = {REPO:?}\nworkflows = {{ \"ci.yml\" = \"ci\" }}\nrepair = \"{repair:#}\"\n{more}"
        );
        Live::from(WatchedRows {
            mains: MainRow::read(&rows).expect("the row"),
            ..WatchedRows::default()
        })
    }

    /// Has the row of the branch name the way `back`.
    fn goes_back(&mut self, back: &str) {
        self.ground.mains = Branch::watched(REPAIR, &format!("back = {back:?}\n"));
    }

    /// Has the branch hold `commits`, newest first, each of the pull request of its number.
    fn holds(&mut self, commits: &[(Sha, u64)]) {
        let landed = |(commit, n): &(Sha, u64)| Landed {
            commit: commit.clone(),
            tree: commit.clone(),
            parent: None,
            pr: Some(pr(*n)),
        };
        let github =
            Arc::get_mut(&mut self.ground.github).expect("no daemon reads it yet");
        github
            .merged_in
            .insert(REPO.to_owned(), commits.iter().map(landed).collect());
    }

    /// Has GitHub list `runs`, newest first, each at its first attempt.
    fn list(&self, runs: &[(u64, Jobs)]) {
        self.list_at(1, runs);
    }

    /// Has GitHub list `runs`, newest first, each at `attempt`.
    fn list_at(&self, attempt: u64, runs: &[(u64, Jobs)]) {
        let runs: Vec<_> = runs.iter().map(|(n, jobs)| (*n, *n, *jobs)).collect();
        self.list_of(("push", RunEvent::Other), attempt, &runs);
    }

    /// Has GitHub list `runs` of the event `named`, each by its number and that of its commit, at `attempt`.
    fn list_of(
        &self,
        (named, event): (&str, RunEvent),
        attempt: u64,
        runs: &[(u64, u64, Jobs)],
    ) {
        let run = |(n, of, jobs): &(u64, u64, Jobs)| WorkflowRun {
            id: *n,
            workflow: "ci.yml".into(),
            event,
            head: commit(*of),
            head_repo: REPO.to_owned(),
            url: link(*n),
            started: "2026-12-23T18:03:00+00:00".parse().expect("a time"),
            changed: "2026-12-23T18:03:00+00:00".parse().expect("a time"),
            conclusion: Some(jobs.conclusion()),
            attempt,
        };
        let listed = runs.iter().rev().map(run).collect();
        let mut listing = self
            .ground
            .github
            .workflow_runs
            .lock()
            .expect("unpoisoned runs");
        listing.insert([REPO, "ci.yml", named, TRUNK].map(str::to_owned), listed);
    }

    /// A daemon over it.
    fn daemon(&self) -> Worker {
        Worker::start(
            &self.ground,
            self.folder.routing(),
            false,
            Arc::new(NoParks),
        )
    }
}

impl Worker {
    /// Hands the route the end of a run on main.
    fn run_ends(&self) {
        assert_eq!(
            self.notices.asked(&run_ended(&commit(1).to_string())),
            Reply::Answer(())
        );
    }

    /// Hands the route the end of a run in a repository that nobody watches, at which the developer and the lead hear of red.
    fn tells_red_at_other_news(&self) {
        let elsewhere = run_ended(&commit(1).to_string())
            .get()
            .replace(REPO, "acme/elsewhere");
        let elsewhere = RawValue::from_string(elsewhere).expect("an event");
        assert_eq!(self.notices.asked(&elsewhere), Reply::Answer(()));
        let red = self.next_to(2);
        assert_eq!(
            red.keys().collect::<Vec<_>>(),
            ["local_developer", "local_team-lead"]
        );
    }

    /// Nothing is told for a while, which nothing announces.
    fn quiet(&self) {
        let told = self.told.recv_timeout(Duration::from_millis(500));
        assert!(told.is_err(), "{told:?}");
    }

    /// The next `n` notices, by member.
    fn next_to(&self, n: usize) -> BTreeMap<String, (String, Wake)> {
        let heard = (0..n).map(|_| self.next());
        heard
            .map(|(to, text, wake): Heard| (to, (text, wake)))
            .collect()
    }
}

/// `text` told to each of `members`.
fn told(members: &[&str], text: &str, wake: Wake) -> BTreeMap<String, (String, Wake)> {
    let member = |key: &&str| (format!("local_{key}"), (text.to_owned(), wake));
    members.iter().map(member).collect()
}

/// A nightly tested whatever merged since the last pass: one merge, several, or none where a push passed at that commit.
/// Breaks: blame the newest of several, or a merge where none came; or read the runs of pushes alone.
#[test]
fn a_red_run_by_the_clock_blames_a_merge_only_where_one_came() {
    let heard = |passed: u64, of: u64, told: usize| {
        let runs = [
            (8, Jobs::Passed),
            (9, Jobs::Passed),
            (20, Jobs::Red(&["tides"])),
        ];
        let mut branch = Branch::of(&runs, REPAIR);
        branch.holds(&[(commit(9), 9), (commit(8), 8), (commit(7), 7)]);
        branch.folder.log_staff(&[managing("local_manager")]);
        branch.list_of(("push", RunEvent::Other), 1, &[(8, passed, Jobs::Passed)]);
        let red = (20, of, Jobs::Red(&["tides"]));
        branch.list_of(("schedule", RunEvent::Schedule), 1, &[red]);
        branch.daemon().next_to(told)
    };
    let one = heard(8, 9, 2);
    let brought = format!("{} brought it.", pr(9));
    assert!(one["local_developer"].0.contains(&brought), "{one:?}");
    let several = heard(7, 9, 1);
    let text = &several["local_team-lead"].0;
    assert!(
        text.contains("It is not known which merge brought it")
            && text.contains(&format!("The newest is {}", pr(9)))
            && text.contains(&format!("Also merged since the last pass: {}", pr(8))),
        "{text}"
    );
    let none = heard(9, 9, 1);
    let text = &none["local_manager"].0;
    assert!(
        text.contains("Nothing was merged since the last pass"),
        "{text}"
    );
}

/// A queue's run ended before its commit came to the branch, and no other follows. Breaks: read the branch at the end of a
/// run alone; or at a push to any branch.
#[test]
fn a_push_to_the_main_branch_has_its_checks_read() {
    let branch = Branch::of(&[(8, Jobs::Passed), (9, Jobs::Red(&["tides"]))], REPAIR);
    branch.list(&[(8, Jobs::Passed)]);
    let daemon = branch.daemon();
    daemon.quiet();
    let red = (9, 9, Jobs::Red(&["tides"]));
    branch.list_of(("merge_group", RunEvent::Other), 1, &[red]);
    let pushed = |to: &str| {
        assert_eq!(daemon.notices.asked(&pushed(to)), Reply::Answer(()));
    };
    pushed("side");
    daemon.quiet();
    pushed(TRUNK);
    assert!(daemon.next_to(2)["local_developer"].0.contains(&link(9)));
}

/// Break: leave the way back out; or tell it of a test that is likely flaky, for which nothing goes back.
#[test]
fn who_brought_a_failure_reads_the_way_back() {
    const BACK: &str = "Where it serves already, revert the request that named it.";
    let heard = |last: &'static [&'static str], told: usize| {
        let runs = [
            (6, Jobs::Red(&["flaky"])),
            (8, Jobs::Passed),
            (9, Jobs::Red(last)),
        ];
        let mut branch = Branch::of(&runs, REPAIR);
        branch.goes_back(BACK);
        branch.daemon().next_to(told)
    };
    let brought = heard(&["second"], 2);
    for member in ["local_developer", "local_team-lead"] {
        let text = &brought[member].0;
        assert!(text.ends_with(&format!(" whose it is. {BACK}")), "{text}");
    }
    let flaky = heard(&["flaky"], 1);
    let text = &flaky["local_team-lead"].0;
    assert!(text.ends_with(" is not blamed."), "{text}");
}

/// Break: read the run's own conclusion and not its gate, and run 7 is blamed; count a cancelled run, and run 8 is;
/// forget what the log holds, and the restarted daemon tells it all again.
#[test]
fn a_red_main_is_told_once_to_who_broke_it_and_the_lead_and_so_is_its_repair() {
    let mut runs = vec![
        (6, Jobs::Passed),
        (7, Jobs::SecondTry),
        (8, Jobs::Cancelled),
        (9, Jobs::Red(&["every_file_is_served"])),
    ];
    let all = [
        runs.as_slice(),
        &[
            (10, Jobs::Red(&["every_file_is_served"])),
            (11, Jobs::Passed),
            (12, Jobs::Red(&["x"])),
        ],
    ]
    .concat();
    let branch = Branch::of(&all, REPAIR);
    branch.list(&runs);
    let daemon = branch.daemon();

    let red = format!(
        "`ci` is red on {TRUNK} of {REPO}, {}: co-web::web every_file_is_served. {} brought it. Also merged since the last \
         pass: {}. Repair it, or tell your {:#} whose it is.",
        link(9),
        pr(9),
        pr(8),
        called("team-lead")
    );
    assert_eq!(
        daemon.next_to(2),
        told(&["developer", "team-lead"], &red, Wake::Now)
    );

    runs.push(all[4]);
    branch.list(&runs);
    let daemon = branch.daemon();
    daemon.quiet();
    runs.push(all[5]);
    branch.list(&runs);
    daemon.run_ends();
    let passes = format!(
        "`ci` passes again on {TRUNK} of {REPO} after {}: {}",
        link(9),
        link(11)
    );
    assert_eq!(
        daemon.next_to(2),
        told(&["developer", "team-lead"], &passes, Wake::Ride)
    );

    runs.push(all[6]);
    branch.list(&runs);
    daemon.run_ends();
    let red = daemon.next_to(2);
    assert_eq!(
        red.keys().collect::<Vec<_>>(),
        ["local_peer", "local_team-lead"]
    );
    assert!(
        red.values().all(|(text, _)| text.contains(&link(12))),
        "{red:?}"
    );
}

/// A workflow that a row names as the daemon runs: it is red already, and the news is of another repository. Breaks: read a
/// branch without an event at the start alone; or take a repository that was watched already for read.
#[test]
fn a_check_named_as_the_daemon_runs_is_read_at_the_next_news() {
    let mut branch = Branch::of(&[(8, Jobs::Passed), (9, Jobs::Red(&["first"]))], REPAIR);
    let named = WatchedRows::clone(&branch.ground.mains.now());
    let mut other = named.clone();
    other.mains[0].workflows = [("pages.yml".to_owned(), "pages".to_owned())].into();
    let rows = Live::from(other);
    branch.ground.mains = rows.clone();
    let daemon = branch.daemon();
    daemon.quiet();

    assert!(rows.take(named));
    daemon.tells_red_at_other_news();
}

/// The default branch that GitHub does not name at the start is asked for again at the next news, of whatever repository.
/// Break: take a branch that was not named for one that was read, or take `main` for it.
#[test]
fn a_main_branch_that_github_does_not_name_is_read_at_the_next_news() {
    let branch = Branch::of(&[(8, Jobs::Passed), (9, Jobs::Red(&["first"]))], REPAIR);
    let github = Arc::clone(&branch.ground.github);
    github.unnamed.store(true, Ordering::Relaxed);
    let daemon = branch.daemon();
    daemon.quiet();

    github.unnamed.store(false, Ordering::Relaxed);
    daemon.tells_red_at_other_news();
}

/// Break: ask for the name at each piece of news.
#[test]
fn github_is_asked_once_an_hour_for_the_name_of_the_main_branch() {
    let branch = Branch::of(&[(9, Jobs::Passed)], REPAIR);
    let daemon = branch.daemon();
    daemon.quiet();
    daemon.run_ends();
    daemon.run_ends();
    daemon.quiet();
    let calls = branch.ground.github.take_calls();
    let asked = |read: &str| calls.get(read).map_or(0, |called| called.calls);
    assert_eq!(asked("repo_default_branch"), 1, "{calls:?}");
}

/// Break: tell the first red run's author alone, and what a later merge breaks beside it is told to nobody; tell each
/// red run whole, and the later author is asked for the first one's test too.
#[test]
fn a_failure_is_told_to_who_brought_it_though_main_was_red_already() {
    let runs = [
        (8, Jobs::Passed),
        (9, Jobs::Red(&["first"])),
        (10, Jobs::Red(&["first", "second"])),
    ];
    let branch = Branch::of(&runs, REPAIR);
    let daemon = branch.daemon();
    let heard: Vec<Heard> = (0..4).map(|_| daemon.next()).collect();
    for (member, run, test) in [
        ("local_developer", 9, "first"),
        ("local_peer", 10, "second"),
    ] {
        let texts: Vec<&String> = heard
            .iter()
            .filter(|(to, ..)| to == member)
            .map(|(_, text, _)| text)
            .collect();
        let [text] = texts.as_slice() else {
            panic!("{member}: {texts:?}");
        };
        assert!(
            text.contains(&format!("{}: co-web::web {test}. ", link(run))),
            "{text}"
        );
    }
    assert_eq!(
        heard
            .iter()
            .filter(|(to, ..)| to == "local_team-lead")
            .count(),
        2
    );
}

/// Break: blame the change that a test's second failure ran on, though the branch passed between, and three authors
/// repair a page none of them touched.
#[test]
fn a_test_that_failed_before_and_passed_since_is_told_to_the_lead_alone() {
    let runs = [
        (9, Jobs::RedPage),
        (10, Jobs::Passed),
        (12, Jobs::RedPage),
        (13, Jobs::Passed),
        (14, Jobs::RedPage),
        (15, Jobs::Passed),
        (16, Jobs::RedPage),
    ];
    let branch = Branch::of(&runs, REPAIR);
    branch.list(&runs[..1]);
    let daemon = branch.daemon();
    let first = daemon.next_to(2);
    assert_eq!(
        first.keys().collect::<Vec<_>>(),
        ["local_developer", "local_team-lead"]
    );
    for (listed, n, before, repaired) in [(3, 12, 9, 2), (5, 14, 12, 1), (7, 16, 14, 1)] {
        branch.list(&runs[..listed]);
        daemon.run_ends();
        let passes = daemon.next_to(repaired);
        assert!(
            passes
                .values()
                .all(|(text, _)| text.contains("passes again")),
            "{passes:?}"
        );
        let flaky = format!(
            "`ci` is red on {TRUNK} of {REPO}, {}: tests/map.spec.ts in android (red in {} too). {TRUNK} passed between, so \
             likely flaky. {} is not blamed.",
            link(n),
            link(before),
            pr(n)
        );
        assert_eq!(
            daemon.next(),
            ("local_team-lead".to_owned(), flaky, Wake::Now)
        );
    }
    daemon.quiet();
    branch.daemon().quiet();
}

/// Break: take two failures in one file for the same test, and whoever broke the second is not called.
#[test]
fn a_file_that_failed_before_and_passed_since_asks_its_author() {
    const FILE: &str = "src/lamp.test.ts";
    let runs = [
        (6, Jobs::RedFile(FILE)),
        (8, Jobs::Passed),
        (9, Jobs::RedFile(FILE)),
    ];
    let branch = Branch::of(&runs, REPAIR);
    let red = format!(
        "`ci` is red on {TRUNK} of {REPO}, {}: {FILE}. {} brought it. Repair it, or tell your {:#} whose it is.",
        link(9),
        pr(9),
        called("team-lead")
    );
    assert_eq!(
        branch.daemon().next_to(2),
        told(&["developer", "team-lead"], &red, Wake::Now)
    );
}

/// Break: keep a whole red run from its author for one flaky test in it, and what the change did break stays; or ask for
/// both.
#[test]
fn a_red_run_with_a_flaky_test_asks_its_author_for_the_other_alone() {
    let runs = [
        (6, Jobs::Red(&["flaky"])),
        (8, Jobs::Passed),
        (9, Jobs::Red(&["flaky", "second"])),
    ];
    let branch = Branch::of(&runs, REPAIR);
    let red = format!(
        "`ci` is red on {TRUNK} of {REPO}, {}: co-web::web second. {} brought it. Likely flaky, for {TRUNK} passed between: \
         co-web::web flaky (red in {} too). Repair it, or tell your {:#} whose it is.",
        link(9),
        pr(9),
        link(6),
        called("team-lead")
    );
    assert_eq!(
        branch.daemon().next_to(2),
        told(&["developer", "team-lead"], &red, Wake::Now)
    );
}

/// A pull request merged without a squash lands as many commits. Break: name each commit's pull request, and one stands
/// there five times, or beside itself as what brought the failure.
#[test]
fn a_pull_request_that_landed_as_many_commits_is_named_once() {
    let mut branch = Branch::of(&[(8, Jobs::Passed), (9, Jobs::Red(&["first"]))], REPAIR);
    let landed = [(9, 9), (90, 9), (91, 10), (92, 10), (93, 12), (8, 8)];
    branch.holds(&landed.map(|(n, pr)| (commit(n), pr)));
    let heard = branch.daemon().next_to(2);
    let also = format!(
        "{} brought it. Also merged since the last pass: {}, {}. ",
        pr(9),
        pr(10),
        pr(12)
    );
    assert!(heard["local_developer"].0.contains(&also), "{heard:?}");
}

/// Break: count a run without a machine as red, and its author hunts a failure that is none; as passed, and what was red
/// before it is told as repaired.
#[test]
fn a_run_without_a_machine_is_told_to_the_lead_as_that() {
    let runs = [(8, Jobs::Passed), (9, Jobs::NoMachine)];
    let branch = Branch::of(&runs, REPAIR);
    let daemon = branch.daemon();
    let none = format!(
        "`ci` on {TRUNK} of {REPO} got no machine from GitHub: {}. No test failed.",
        link(9)
    );
    assert_eq!(
        daemon.next(),
        ("local_team-lead".to_owned(), none, Wake::Ride)
    );
}

/// Breaks: count a run cancelled before any job started as red, and each merge that follows another closely is blamed; or
/// one that a person stopped, and whoever merged last is.
#[test]
fn a_cancelled_run_is_told_to_nobody() {
    for cancelled in [Jobs::Cancelled, Jobs::Stopped] {
        let branch = Branch::of(&[(8, Jobs::Passed), (9, cancelled)], REPAIR);
        branch.daemon().quiet();
    }
}

/// Break: wait for news alone, and a red main nobody repairs is told to nobody on a quiet evening.
#[test]
fn a_red_main_nobody_repairs_is_told_to_the_lead_without_news() {
    let repair = SignedDuration::from_millis(200);
    let branch = Branch::of(&[(9, Jobs::Red(&["first"]))], repair);
    let daemon = branch.daemon();
    daemon.next_to(2);
    daemon.quiet();
    branch.ground.clock.pass(repair);
    let still = format!(
        "`ci` is still red on {TRUNK} of {REPO}, {}: nobody repaired it in 200ms. dry-developer was told.",
        link(9)
    );
    assert_eq!(
        daemon.next(),
        ("local_team-lead".to_owned(), still, Wake::Now)
    );
}

/// The row goes as the daemon runs, and the branch may have passed since. Break: tell of what no row names any more.
#[test]
fn a_red_main_that_nobody_watches_any_more_is_not_told_as_standing() {
    let branch = Branch::of(&[(9, Jobs::Red(&["first"]))], REPAIR);
    let daemon = branch.daemon();
    daemon.next_to(2);
    assert!(branch.ground.mains.take(WatchedRows::default()));
    branch.ground.clock.pass(REPAIR);
    daemon.run_ends();
    daemon.quiet();
}

/// Break: tell whoever heard of the red run though they left the staff since, and that failure keeps the next red run from all.
#[test]
fn who_left_since_a_red_run_keeps_no_word_from_the_others() {
    let runs = [
        (9, Jobs::Red(&["first"])),
        (10, Jobs::Passed),
        (12, Jobs::Red(&["second"])),
    ];
    let branch = Branch::of(&runs, REPAIR);
    branch.list(&runs[..1]);
    let daemon = branch.daemon();
    let lead = "local_team-lead";
    let heard = daemon.next_to(2);
    let left = heard.keys().filter(|member| *member != lead).cloned();
    branch.ground.gone.lock().expect("who left").extend(left);
    branch.list(&runs);
    daemon.run_ends();
    let (to, text, _) = daemon.next();
    assert!(to == lead && text.contains("passes again"), "{to}: {text}");
    let red = daemon.next_to(2);
    assert!(red[lead].0.contains(&link(12)), "{red:?}");
    daemon.quiet();
}

/// Break: keep a red run's time though a later run no longer has its failure, and the lead hears that nobody repaired what
/// its author did.
#[test]
fn a_repaired_failure_is_not_told_as_standing_while_another_keeps_main_red() {
    let runs = [(9, Jobs::Red(&["first"])), (10, Jobs::Red(&["second"]))];
    let branch = Branch::of(&runs, REPAIR);
    branch.list(&runs[..1]);
    let daemon = branch.daemon();
    daemon.next_to(2);
    branch.list(&runs);
    daemon.run_ends();
    daemon.next_to(2);
    branch.ground.clock.pass(REPAIR);
    daemon.run_ends();
    let (to, text, _) = daemon.next();
    assert_eq!(to, "local_team-lead", "{text}");
    assert!(
        text.contains("still red") && text.contains(&link(10)),
        "{text}"
    );
    daemon.quiet();
}

/// Break: look for what a pass settles among the runs before it alone, and a run repaired by its own second attempt is
/// told to the lead as red, and as passing to nobody.
#[test]
fn a_red_run_whose_second_attempt_passes_is_told_as_passing_and_never_as_standing() {
    let branch = Branch::of(&[(9, Jobs::Red(&["first"]))], REPAIR);
    let daemon = branch.daemon();
    daemon.next_to(2);
    branch.list_at(2, &[(9, Jobs::Passed)]);
    daemon.run_ends();
    let passes = format!(
        "`ci` passes again on {TRUNK} of {REPO} after {0}: {0}",
        link(9)
    );
    assert_eq!(
        daemon.next_to(2),
        told(&["developer", "team-lead"], &passes, Wake::Ride)
    );
    branch.ground.clock.pass(REPAIR);
    daemon.run_ends();
    daemon.quiet();
}

/// Break: read each red run's log, and one GitHub no longer has keeps every later red run from its author; or drop such
/// a run, and the branch it leaves red is told to nobody; or take a job red twice for flaky, and no author hears.
#[test]
fn a_red_run_without_a_log_is_named_by_its_job_and_stops_no_other() {
    let runs = [
        (8, Jobs::OldRed),
        (9, Jobs::Passed),
        (10, Jobs::Red(&["first"])),
    ];
    let branch = Branch::of(&runs, REPAIR);
    let daemon = branch.daemon();
    let heard = daemon.next_to(2);
    assert!(heard["local_peer"].0.contains("web first. "), "{heard:?}");

    let branch = Branch::of(&[(8, Jobs::Passed), (9, Jobs::OldRed)], REPAIR);
    let heard = branch.daemon().next_to(2);
    assert!(
        heard["local_developer"].0.contains(": Tests. "),
        "{heard:?}"
    );

    let runs = [(8, Jobs::OldRed), (9, Jobs::Passed), (10, Jobs::OldRed)];
    let heard = Branch::of(&runs, REPAIR).daemon().next_to(2);
    assert!(
        heard["local_peer"].0.contains(": Tests. "),
        "a job is no test that fails now and then: {heard:?}"
    );
}

/// Break: look for the pull request in the open tasks alone, and one whose merge closed its task has no author; tell
/// nobody of one no task links, and a red main stays unheard.
#[test]
fn a_red_run_of_a_pull_request_no_task_links_goes_to_the_managers() {
    let branch = Branch::of(&[(6, Jobs::Passed), (7, Jobs::Red(&["first"]))], REPAIR);
    branch.folder.log_staff(&[managing("local_manager")]);
    let (to, text, wake) = branch.daemon().next();
    assert_eq!((to.as_str(), wake), ("local_manager", Wake::Now), "{text}");
    assert!(
        !branch.task.is_empty() && text.contains(&pr(7).to_string()),
        "{text}"
    );
}
