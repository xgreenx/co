//! The line of the daemon's log that says what it asked of GitHub.

use std::sync::Arc;

use co_fixtures::github::{Answer, ScriptedGh};
use co_fixtures::logs::Warnings;
use co_github::{Counts, GitHub as _};
use co_watch::duty::Duty as _;
use co_watch::githubcalls::GitHubCalls;
use jiff::Timestamp;

/// Break: name the routes in another order than the most asked first, leave out GitHub's own number, or write a line
/// though nothing was asked.
#[test]
fn a_minute_with_calls_writes_one_line_with_the_most_asked_route_first() {
    let repository = Answer::ok(r#"{"default_branch": "main"}"#);
    let job = Answer::ok("a log");
    let limits = r#"{"resources": {"core": {"limit": 5000, "used": 7}, "graphql": {"limit": 6000, "used": 90},
        "search": {"limit": 30, "used": 0}}}"#;
    let script = ScriptedGh::new(&[job, repository.clone(), repository, Answer::ok(limits)]);
    let counts = Counts::default();
    let github = Arc::new(script.gh().counted_in(counts.clone()));
    let mut duty = GitHubCalls {
        counts,
        github: Arc::clone(&github),
    };
    let mut minute = || Warnings::during(|| duty.pass(&mut (), Timestamp::UNIX_EPOCH).expect("a pass")).1;
    let repo = "o/r".parse().expect("a repo");
    github.job_log(&repo, 5).expect("a log");
    github.repo_default_branch(&repo).expect("a branch");
    github.repo_default_branch(&repo).expect("a branch");

    let line = minute();

    let said = "GitHub calls of the login gh holds: 3, 0 refused; repository 2, actions/jobs/N/logs 1; \
                used this hour: graphql 90 of 6000, rest 7 of 5000";
    assert!(line.contains(said), "{line}");
    assert_eq!(minute(), "", "nothing was asked since");
}
