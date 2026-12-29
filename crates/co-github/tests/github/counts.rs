//! The count of the calls that went to GitHub, and what GitHub says of the limits.

use co_core::PullRequestRef;
use co_fixtures::github::{
    Answer,
    ScriptedGh,
};
use co_github::{
    Answers,
    Counted,
    Counts,
    GitHub,
    Limit,
    Part,
    Payer,
    Quota,
    ReadTokens,
    Reason,
};

use crate::{
    repo,
    sha,
};

const LIMITED: &str = "gh: API rate limit already exceeded for installation ID 1.";
const LIMITS: &str = r#"{"resources": {"core": {"limit": 5000, "used": 7, "remaining": 4993, "reset": 1798250400},
    "graphql": {"limit": 6000, "used": 5990, "remaining": 10, "reset": 1798250400},
    "search": {"limit": 30, "used": 0, "remaining": 30, "reset": 1}}}"#;

/// An App that is installed on `acme` alone.
struct Installed;

impl ReadTokens for Installed {
    fn token(&self, account: &str) -> Option<String> {
        (account == "acme").then(|| "reads-acme".to_owned())
    }
}

/// The counts as lines.
trait TakenLines {
    /// What was counted, as lines of the payer, the route, the calls and those refused.
    fn taken_lines(&self) -> Vec<String>;
}

impl TakenLines for Counts {
    fn taken_lines(&self) -> Vec<String> {
        let lines = self.take().into_iter();
        let lines = lines.map(|(Counted { payer, route, .. }, times)| {
            format!("{payer}: {route} {} {}", times.calls, times.refused)
        });
        let mut lines: Vec<String> = lines.collect();
        lines.sort();
        lines
    }
}

/// Break: keep a number, a commit or a repository in the route, and each item is a line of its own.
#[test]
fn calls_of_one_kind_are_one_route_whatever_they_ask_for() {
    let script = ScriptedGh::new(&[Answer::failed("gh: Not Found (HTTP 404)")]);
    let counts = Counts::default();
    let gh = script.gh().counted_in(counts.clone());
    let commit = sha(&"a".repeat(40));
    for (name, number) in [("o/r", 7), ("o/other", 8)] {
        let repo = repo(name);
        let pr: PullRequestRef = format!("https://github.com/{repo}/pull/{number}")
            .parse()
            .expect("a PR link");
        gh.reviews(&pr).expect_err("no such PR");
        gh.contains(&repo, &commit, "main")
            .expect_err("no such commit");
        gh.job_log(&repo, number).expect_err("no such job");
        gh.branch_head(&repo, &format!("fix/{number}")).ok();
        gh.repo_default_branch(&repo)
            .expect_err("no such repository");
        gh.heads(&[pr]).expect_err("no answer");
        gh.file_text(&repo, "a.txt", "main").expect_err("no answer");
    }
    assert_eq!(
        counts.taken_lines(),
        [
            "the login gh holds: actions/jobs/N/logs 2 0",
            "the login gh holds: commits/heads 2 0",
            "the login gh holds: compare 2 0",
            "the login gh holds: graphql Files 2 0",
            "the login gh holds: graphql Head 2 0",
            "the login gh holds: pulls/N/reviews 2 0",
            "the login gh holds: repository 2 0",
        ]
    );
    assert_eq!(
        counts.taken_lines(),
        Vec::<String>::new(),
        "the count begins again"
    );
}

/// Break: count what a pause held back, or one login's calls for the other.
#[test]
fn a_refusal_is_counted_and_what_its_pause_holds_back_is_not() {
    let script = ScriptedGh::new(&[
        Answer::failed(LIMITED),
        Answer::ok(r#"{"default_branch": "main"}"#),
    ]);
    let counts = Counts::default();
    let gh = script
        .gh()
        .reading_with(Installed)
        .counted_in(counts.clone());
    gh.repo_default_branch(&repo("Acme/r")).ok();
    gh.repo_default_branch(&repo("acme/r"))
        .expect_err("a refusal or its pause");
    gh.repo_default_branch(&repo("else/r"))
        .expect("the other login's answer");
    assert_eq!(
        counts.taken_lines(),
        [
            "the App on acme: repository 1 1",
            "the login gh holds: repository 1 0"
        ]
    );
}

/// Breaks: read the head as a part of the answer; pass over what it says; or need one.
#[test]
fn the_head_of_an_answer_that_gh_carries_tells_the_limit() {
    const MAIN: &str = r#"{"default_branch": "main"}"#;
    let head = "HTTP/2.0 200 OK\nContent-Type: application/json\r\nX-Ratelimit-Limit: 5000\r\nX-Ratelimit-Remaining: \
                4991\r\nX-Ratelimit-Reset: 1798250400\r\nX-Ratelimit-Resource: core\r\nX-Ratelimit-Used: 9\r\n\r\n";
    let script =
        ScriptedGh::new(&[Answer::ok(format!("{head}{MAIN}")), Answer::ok(MAIN)]);
    let counts = Counts::default();
    let gh = script.gh().counted_in(counts.clone()).hearing_limits();

    assert_eq!(
        gh.repo_default_branch(&repo("acme/r")).expect("an answer"),
        "main"
    );
    let limit = Limit {
        limit: 5000,
        used: 9,
        reset: 1_798_250_400,
    };
    assert_eq!(
        counts.told(&Payer::Holder),
        [(Quota::Rest, vec![limit])].into()
    );
    assert_eq!(
        gh.repo_default_branch(&repo("acme/r")).expect("an answer"),
        "main"
    );
    assert_eq!(counts.told(&Payer::Holder), [].into());

    assert_eq!(script.calls()[0], ["api", "repos/acme/r", "--include"]);
    assert_eq!(counts.taken_lines(), ["the login gh holds: repository 2 0"]);
}

/// Break: let the pause hold the question of the limits, or count it.
#[test]
fn the_limits_are_read_while_a_pause_holds_every_other_call() {
    let script = ScriptedGh::new(&[Answer::failed(LIMITED), Answer::ok(LIMITS)]);
    let counts = Counts::default();
    let gh = script
        .gh()
        .reading_with(Installed)
        .counted_in(counts.clone());
    gh.repo_default_branch(&repo("acme/r"))
        .expect_err("a refusal");
    counts.take();

    let limits = gh
        .limits(&Payer::App("acme".to_owned()))
        .expect("an answer")
        .expect("limits");

    let graphql = Limit {
        limit: 6000,
        used: 5990,
        reset: 1_798_250_400,
    };
    assert_eq!((limits.graphql, limits.rest.used), (graphql, 7));
    assert_eq!(
        gh.limits(&Payer::App("else".to_owned())).expect("no fault"),
        None
    );
    assert_eq!(script.tokens(), ["reads-acme", "reads-acme"]);
    assert_eq!(counts.taken_lines(), Vec::<String>::new());
}

/// Breaks: start the threads that ask beside each other without their part or its reason; or keep the part once its work is
/// done.
#[test]
fn calls_on_helper_threads_count_for_the_part_that_starts_them() {
    let script = ScriptedGh::new(&[Answer::ok(r#"{"data": {}}"#)]);
    let counts = Counts::default();
    let gh = script.gh().counted_in(counts.clone());
    let links = (1..=200).map(|number| format!("https://github.com/o/r/pull/{number}"));
    let prs: Vec<PullRequestRef> =
        links.map(|link| link.parse().expect("a PR link")).collect();
    let part = Part::route("next");
    let why = Reason::of("a check");
    part.clone()
        .does(|| why.clone().does(|| gh.heads(&prs)))
        .expect("an answer");
    let asked: Vec<(Part, Option<Reason>, u64)> = counts
        .take()
        .into_iter()
        .map(|(asked, times)| (asked.part, asked.why, times.calls))
        .collect();
    assert!(
        matches!(asked.as_slice(), [(one, Some(of), 2..)] if (one, of) == (&part, &why)),
        "{asked:?}"
    );

    gh.heads(&prs[..1])
        .and_then(Answers::whole)
        .expect("an answer");
    assert!(counts.take().keys().all(|asked| asked.part != part));
}

/// Breaks: take a reason for that of another part that works inside; or keep it once its work is done.
#[test]
fn a_reason_is_that_of_its_own_part_for_its_own_work() {
    let here = || Reason::here().map(|why| why.to_string());
    let (before, inside, after) = Reason::of("a check").does(|| {
        let before = here();
        let inside = Part::route("next").does(here);
        (before, inside, here())
    });
    let check = Some("a check".to_owned());
    assert_eq!((before, inside, after), (check.clone(), None, check));
    assert_eq!(here(), None);
}
