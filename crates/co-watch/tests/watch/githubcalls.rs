//! What the daemon wrote down of its calls of GitHub, what `co github` prints of it, and when a developer hears.

use std::{
    path::Path,
    sync::Arc,
    time::Duration,
};

use co_core::DEVELOPER;
use co_fixtures::github::{
    Answer,
    ScriptedGh,
};
use co_github::{
    CountedCall,
    Counts,
    Gh,
    GitHub as _,
    Part,
    ReadTokens,
    Reason,
};
use co_watch::{
    duty::{
        Duty as _,
        Records,
        Tell,
    },
    githubcalls::{
        CallLog,
        GitHubCalls,
        RanOut,
        Report,
    },
};
use jiff::Timestamp;

/// 2026-12-26T01:00:00Z.
const START: i64 = 1_798_246_800;

/// GitHub's word on the limits, all of them anew an hour after [`START`]: what is used of 6000 of GraphQL.
fn limits(graphql: u64) -> Answer {
    limits_until(graphql, 60)
}

/// The same, all of them anew at `minute`.
fn limits_until(graphql: u64, minute: i64) -> Answer {
    let reset = at(minute).as_second();
    Answer::ok(format!(
        r#"{{"resources": {{"core": {{"limit": 5000, "used": 7, "remaining": 4993, "reset": {reset}}},
            "graphql": {{"limit": 6000, "used": {graphql}, "remaining": 0, "reset": {reset}}}}}}}"#
    ))
}

/// An empty answer whose head says that `graphql` of 6000 are used, all of them anew at `minute`.
fn spent_until(graphql: u64, minute: i64) -> Answer {
    let reset = at(minute).as_second();
    Answer::ok(format!(
        "HTTP/2.0 200 OK\nX-Ratelimit-Limit: 6000\r\nX-Ratelimit-Remaining: {}\r\nX-Ratelimit-Reset: {reset}\r\n\
         X-Ratelimit-Resource: graphql\r\nX-Ratelimit-Used: {graphql}\r\n\r\n{{\"data\": {{}}}}",
        6000 - graphql
    ))
}

/// The same, an hour after [`START`].
fn spent(graphql: u64) -> Answer {
    spent_until(graphql, 60)
}

fn log(folder: &Path) -> CallLog {
    CallLog::of(&Records {
        folder: folder.to_owned(),
    })
}

fn at(minute: i64) -> Timestamp {
    Timestamp::from_second(START + minute * 60).expect("a time")
}

/// The duty over a `gh`, and what it told so far.
struct Lab {
    folder: tempfile::TempDir,
    script: ScriptedGh,
    counts: Counts,
    github: Arc<Gh>,
    duty: GitHubCalls,
    told: RanOut,
}

impl Lab {
    /// A `gh` that gives `answers` in their order.
    fn new(answers: &[Answer]) -> Lab {
        let folder = tempfile::tempdir().expect("a folder");
        let script = ScriptedGh::new(answers);
        let counts = Counts::default();
        let github = Arc::new(script.gh().counted_in(counts.clone()).hearing_limits());
        let duty =
            GitHubCalls::new(counts.clone(), Arc::clone(&github), log(folder.path()));
        Lab {
            folder,
            script,
            counts,
            github,
            duty,
            told: RanOut::default(),
        }
    }

    /// Asks for the heads of a pull request once, by GraphQL, on the thread of the duty `duty`.
    fn heads(&self, duty: &str) {
        self.asks(duty, |github| {
            github
                .heads(&["https://github.com/o/r/pull/7".parse().expect("a PR link")])
                .is_ok()
        });
    }

    /// Asks once whether a branch holds a commit, by REST, on the thread of the duty `duty`.
    fn contains(&self, duty: &str) {
        self.asks(duty, |github| {
            let commit = "a".repeat(40).parse().expect("a commit");
            github
                .contains(&"o/r".parse().expect("a repository"), &commit, "main")
                .is_ok()
        });
    }

    /// Runs `ask`, which GitHub answers, on the thread of the duty `duty`.
    fn asks(&self, duty: &str, ask: impl FnOnce(&Gh) -> bool + Send + 'static) {
        let github = Arc::clone(&self.github);
        let thread = std::thread::Builder::new().name(format!("co duty {duty}"));
        let asked = thread.spawn(move || ask(&github)).expect("a thread");
        assert!(asked.join().expect("no panic"));
    }

    fn pass(&mut self, minute: i64) -> Vec<Tell> {
        self.duty.pass(&mut self.told, at(minute)).expect("a pass")
    }

    fn report(&self, day: bool, minute: i64) -> String {
        Report::of(&log(self.folder.path()), day, at(minute))
            .expect("the log")
            .to_string()
    }
}

fn nothing() -> Answer {
    Answer::ok(r#"{"data": {}}"#)
}

/// Break: lose the part's name on the threads that ask beside each other, or name a small part before a large one.
#[test]
fn the_hour_names_the_part_that_asked_most_first() {
    let mut lab = Lab::new(&[nothing(), nothing(), nothing(), limits(90)]);
    lab.heads("approved");
    lab.heads("calls");
    lab.heads("calls");
    assert_eq!(lab.pass(1), []);
    assert_eq!(
        lab.report(false, 2),
        "the login gh holds, the last hour: 3 calls, 0 refused; GitHub counts 90 of 6000 of GraphQL, 7 of 5000 of REST\n  \
         not in these calls: 87 of GraphQL, 7 of REST; queries that cost more than one, pages after a member's first, \
         and others on this login\n  \
         duty calls: 2; graphql Head 2\n  duty approved: 1; graphql Head 1\n"
    );
}

/// Breaks: drop why a part asks; count a part anew for each reason; or name first the reason of fewest calls.
#[test]
fn the_hour_says_why_a_part_asked() {
    let mut lab = Lab::new(&[nothing(), nothing(), nothing(), nothing(), limits(4)]);
    for why in ["words on it", "a check", "words on it"] {
        lab.asks("round", move |github| {
            let pull = "https://github.com/o/r/pull/7".parse().expect("a PR link");
            Reason::of(why).does(|| github.heads(&[pull]).is_ok())
        });
    }
    lab.heads("round");
    assert_eq!(lab.pass(1), []);
    let hour = lab.report(false, 2);
    let round = "  duty round: 4; graphql Head 4\n    graphql Head: 2 for words on it, 1 for a check\n";
    assert!(hour.ends_with(round), "{hour}");
}

/// Breaks: hear only the answers of the reader that the duty asks; or name calls as unnamed that the daemon made.
#[test]
fn the_duty_hears_the_limits_from_every_reader_that_shares_its_counts() {
    let mut lab = Lab::new(&[limits(1), limits(1)]);
    let script = ScriptedGh::new(&[spent(1), spent(2), spent(300)]);
    let other = script.gh().counted_in(lab.counts.clone()).hearing_limits();
    let pull = "https://github.com/o/r/pull/7".parse().expect("a PR link");
    for (minute, unnamed) in [(1, false), (2, false), (3, true)] {
        other.heads(std::slice::from_ref(&pull)).ok();
        lab.pass(minute);
        let said = lab.report(false, minute);
        assert_eq!(said.contains("297 of GraphQL"), unnamed, "{said}");
    }
    let said = lab.report(false, 3);
    assert!(
        said.contains("GitHub counts 300 of 6000 of GraphQL"),
        "{said}"
    );
}

/// Break: sum the whole file for the hour; read the present day's file alone; or order the hours by their names.
#[test]
fn an_hour_ends_after_an_hour_and_a_day_reaches_into_the_day_before() {
    let mut lab = Lab::new(&[nothing(), limits(1), nothing(), limits(2)]);
    lab.heads("calls");
    // 00:30 of the new year, and an hour before it.
    let night = (5 * 24 + 23) * 60 + 30;
    lab.pass(night - 60);
    lab.heads("calls");
    lab.pass(night);
    let day = lab.report(true, night + 10);
    assert!(day.contains("the last day: 2 calls"), "{day}");
    assert!(
        day.contains("by the hour, UTC: 31 Dec 23:00 1, 01 Jan 00:00 1"),
        "{day}"
    );
    let hour = lab.report(false, night + 10);
    assert!(hour.contains("the last hour: 1 calls"), "{hour}");
    assert_eq!(
        lab.report(false, night + 150),
        "The daemon asked GitHub nothing in the last hour.\n"
    );
}

/// Break: keep every day.
#[test]
fn a_day_older_than_a_week_goes() {
    let mut lab = Lab::new(&[
        nothing(),
        limits(1),
        nothing(),
        limits(1),
        nothing(),
        limits(1),
    ]);
    for day in [0, 7, 8] {
        lab.heads("calls");
        lab.pass(day * 24 * 60);
    }
    let folder = std::fs::read_dir(lab.folder.path().join("github-calls"))
        .expect("the log's folder");
    let mut days: Vec<_> = folder.map(|day| day.expect("a file").file_name()).collect();
    days.sort();
    assert_eq!(days, ["2027-01-02.jsonl", "2027-01-03.jsonl"]);
}

/// Break: tell at each pass; tell of a limit that begins anew before it is used up; or tell after one minute.
#[test]
fn a_developer_hears_once_of_a_limit_that_runs_out_before_it_begins_anew() {
    // 300 a minute: 6000 are used up at the 20th minute, long before the 60th.
    let answers = (2..=6).map(|minute| spent(minute * 300));
    let mut lab = Lab::new(
        &[spent(300), limits(300)]
            .into_iter()
            .chain(answers)
            .collect::<Vec<_>>(),
    );
    let tells: Vec<Vec<Tell>> = (1..=6)
        .map(|minute| {
            lab.heads("calls");
            lab.pass(minute)
        })
        .collect();
    let counts: Vec<usize> = tells.iter().map(Vec::len).collect();
    assert_eq!(counts, [0, 0, 0, 0, 1, 0]);
    let tell = &tells[4][0];
    assert_eq!((tell.address.as_str(), tell.notice), (DEVELOPER, false));
    for said in [
        "the login gh holds: GraphQL runs out in 15 minutes",
        "1500 of 6000 are used, and it begins anew at 02:00 UTC",
        "No counted call accounts for 1195 of them: they went to queries that cost more than one",
        "the largest caller is duty calls: 5; graphql Head 5.",
    ] {
        assert!(tell.text.contains(said), "{}", tell.text);
    }
}

/// Break: count the calls of the minutes before the limit began anew.
#[test]
fn a_developer_hears_of_the_calls_since_the_limit_began_anew() {
    let before = [
        spent_until(10, 2),
        limits_until(10, 2),
        spent(300),
        limits(300),
    ];
    let after = (2..=5).map(|minute| spent(minute * 300));
    let mut lab = Lab::new(&before.into_iter().chain(after).collect::<Vec<_>>());
    let mut tells = Vec::new();
    for minute in [1, 3, 4, 5, 6, 7] {
        lab.heads("calls");
        tells.extend(lab.pass(minute));
    }
    assert_eq!(tells.len(), 1);
    let said =
        "In the last 4 minutes 1200 went. No counted call accounts for 1195 of them";
    assert!(tells[0].text.contains(said), "{}", tells[0].text);
}

/// Breaks: ask for the limits each minute; or never again of one that no answer tells of.
#[test]
fn github_is_asked_for_a_limit_only_where_no_answer_told_it_for_ten_minutes() {
    let mut answers = vec![spent(1), limits(1)];
    answers.extend((2..=10).map(spent));
    answers.extend([spent(11), limits(11), spent(12)]);
    let mut lab = Lab::new(&answers);
    let asked = |lab: &Lab| {
        let calls = lab.script.calls();
        calls
            .iter()
            .filter(|call| call.iter().any(|word| word == "rate_limit"))
            .count()
    };
    let counts: Vec<usize> = (1..=12)
        .map(|minute| {
            lab.heads("calls");
            lab.pass(minute);
            asked(&lab)
        })
        .collect();
    // REST is told by no answer here.
    assert_eq!(counts, [1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 2, 2]);
    assert!(
        lab.report(false, 13)
            .contains("GitHub counts 12 of 6000 of GraphQL")
    );
}

/// Break: send the developer to look in the daemon for calls that others on its login made.
#[test]
fn a_developer_hears_that_others_used_a_limit_the_daemon_asked_nothing_of() {
    let compared = || Answer::ok(r#"{"status": "ahead"}"#);
    let mut answers = vec![compared(), limits(300)];
    answers.extend((2..=11).map(|_| compared()));
    answers.push(limits(3300));
    let mut lab = Lab::new(&answers);
    let mut tells = Vec::new();
    for minute in 1..=11 {
        lab.contains("calls");
        tells.extend(lab.pass(minute));
    }
    assert_eq!(tells.len(), 1);
    let text = &tells[0].text;
    assert!(
        text.contains(
            "3000 went. No counted call took from it: others on this login did"
        ),
        "{text}"
    );
    assert!(!text.contains("the largest"), "{text}");
}

/// The App, installed on every account.
struct Installed;

impl ReadTokens for Installed {
    fn token(&self, account: &str) -> Option<String> {
        Some(format!("reads-{account}"))
    }
}

/// Breaks: name the daemon's own largest reader where a member's gh asked more; leave that member without a word; or send them
/// to look where their calls are a small part of what went, and nobody after the rest; or send a developer after calls that
/// nothing counted, where all were.
#[test]
fn a_member_whose_gh_used_most_is_named_and_hears_of_it() {
    let most = "Of the 2222 counted calls the largest caller is member dev-3: 2200; graphql Mine 2200. What these";
    let least = "3000 went. No counted call accounts for 2648 of them: they went to queries that cost more than one, or to others \
                 on this login, whose calls `co github` does not show. Find who that is and mend it. Of the 352 counted calls \
                 the largest caller is member dev-3: 330; graphql Mine 330.";
    let all = "Of the 3300 counted calls the largest caller is member dev-3: 1210; graphql Mine 1210. What these";
    let both = &[("dev-3", false), (DEVELOPER, true)][..];
    for (times, others, hears, said) in [
        (200, [2, 0], both, most),
        (30, [2, 0], &[(DEVELOPER, false)], least),
        (110, [100, 90], both, all),
    ] {
        let mut lab = Lab::new(&[limits(300), limits(3300)]);
        let github = lab.script.gh().counted_in(lab.counts.clone());
        let github = Arc::new(github.reading_with(Installed).hearing_limits());
        lab.duty = GitHubCalls::new(lab.counts.clone(), github, log(lab.folder.path()));
        let asks = |part: Part, times: usize| {
            for _ in 0..times {
                let asked =
                    CountedCall::by(&["api", "graphql", "query=query Mine { viewer }"]);
                lab.counts.begins("o", part.clone(), asked);
            }
        };
        let mut told = RanOut::default();
        let mut tells = Vec::new();
        for minute in 1..=11 {
            for (route, times) in ["standings", "offers"].into_iter().zip(others) {
                asks(Part::route(route), times);
            }
            asks(Part::member("dev-3"), times);
            tells.extend(lab.duty.pass(&mut told, at(minute)).expect("a pass"));
        }
        let to: Vec<_> = tells
            .iter()
            .map(|tell| (tell.address.as_str(), tell.notice))
            .collect();
        assert_eq!(to, hears);
        for tell in &tells {
            assert!(
                tell.text.contains("the App on o: GraphQL runs out"),
                "{tell:?}"
            );
            assert!(tell.text.contains(said), "{tell:?}");
        }
    }
}

/// Break: leave out the time at which the limit begins anew.
#[test]
fn nobody_hears_of_a_limit_that_begins_anew_in_time() {
    let answers = (1..6).map(|minute| spent(3000 + minute * 100));
    let mut lab = Lab::new(
        &[spent(3000), limits(3000)]
            .into_iter()
            .chain(answers)
            .collect::<Vec<_>>(),
    );
    for minute in 50..56 {
        lab.heads("calls");
        assert_eq!(
            lab.pass(minute),
            [],
            "at {minute}, with 25 minutes left and 5 to go"
        );
    }
    assert_eq!(lab.duty.every(at(56)), Duration::from_secs(60));
}
