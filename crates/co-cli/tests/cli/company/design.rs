//! The request that holds the design of a row.

use std::{
    fs,
    path::Path,
    sync::Mutex,
    time::Duration,
};

use co_cli::cmd::{
    company::design::Opener,
    update::live::{
        Offer,
        Offered,
        Requests,
    },
};
use co_core::{
    Env,
    PrState,
    PullRequestRef,
    Refusal,
    Repo,
    Sha,
    Whole as _,
};
use co_fixtures::{
    github::{
        FakeGitHub,
        Repo as _,
        TRUNK,
        opened,
    },
    tasks::{
        HEAD,
        pull,
    },
};
use co_review::design::Design;
use co_store::order::Subtask;

const BRANCH: &str = "design-T-0001-Menu";
const LINK: &str = "https://github.com/acme/designs/pull/7";
const CLOSED: &str = "https://github.com/acme/designs/pull/6";

/// GitHub's side of a request; the first call of a [`Page::down`] one fails.
#[derive(Default)]
struct Opening {
    down: bool,
    /// How long the push may take; a minute without it.
    within: Option<Duration>,
    seen_by: Option<&'static str>,
    opened: Mutex<Vec<String>>,
}

impl Requests for Opening {
    fn visibility(&self, _: &Repo) -> Result<String, Refusal> {
        Ok(self.seen_by.unwrap_or("private").to_owned())
    }

    fn open(&self, offer: &Offer<'_>) -> Result<PullRequestRef, Refusal> {
        if self.down {
            return Err(Refusal::new("GitHub is down"));
        }
        self.opened.lock().whole().push(offer.call().join(" "));
        Ok(pull(LINK))
    }

    fn link(&self, _: &Offered<'_>, _: &Subtask) -> Result<String, Refusal> {
        unreachable!("the command links it itself")
    }

    fn merge(&self, _: &PullRequestRef, _: &Sha) -> Result<(), Refusal> {
        unreachable!("nobody merges it here")
    }

    fn close(&self, _: &PullRequestRef, _: &str) -> Result<(), Refusal> {
        unreachable!("nobody closes it here")
    }
}

/// What a call from a fresh folder answers.
fn opens(
    origin: &Path,
    github: &FakeGitHub,
    requests: &Opening,
) -> Result<PullRequestRef, Refusal> {
    let design = Design {
        row: "T-0001/Menu".parse().expect("a row"),
        readers: vec!["architect".to_owned(), "developer".to_owned()],
        without: Vec::new(),
        repository: "acme/designs".parse().expect("a repository"),
        goal: "# The goal\n".to_owned(),
    };
    let folder = tempfile::tempdir().expect("a folder");
    let mut env = Env::current().real();
    for (name, value) in [("NAME", "t"), ("EMAIL", "t@example.com")] {
        env.0
            .insert(format!("GIT_COMMITTER_{name}").into(), value.into());
        env.0
            .insert(format!("GIT_AUTHOR_{name}").into(), value.into());
    }
    let opener = Opener {
        design: &design,
        folder: folder.path(),
        env: &env,
        address: origin.display().to_string(),
        github,
        requests,
        within: requests.within.unwrap_or(Duration::from_secs(60)),
    };
    opener.opened()
}

/// Break: push a design where strangers read it, or where GitHub says a word that nobody knows.
#[test]
fn a_design_goes_to_no_repository_that_strangers_see() {
    let root = tempfile::tempdir().expect("a folder");
    let origin = root.path().join("origin");
    origin.init(TRUNK);
    fs::write(origin.join("README.md"), "kept\n").expect("a file");
    origin.commit_all("first");
    for (seen_by, may) in [
        ("public", false),
        ("", false),
        ("private", true),
        ("internal", true),
    ] {
        let requests = Opening {
            seen_by: Some(seen_by),
            ..Opening::default()
        };
        let opened = opens(&origin, &FakeGitHub::new(), &requests);
        assert_eq!(opened.is_ok(), may, "{seen_by}: {opened:?}");
        let pushed = origin.run(&["branch", "--list", BRANCH]);
        assert_eq!(!pushed.is_empty(), may, "{seen_by}: {pushed}");
    }
}

/// Break: give the push, which waits for its checks, the time of any other call of git.
#[test]
fn the_push_of_a_design_has_a_time_of_its_own() {
    let root = tempfile::tempdir().expect("a folder");
    let origin = root.path().join("origin");
    origin.init(TRUNK);
    fs::write(origin.join("README.md"), "kept\n").expect("a file");
    origin.commit_all("first");
    let requests = Opening {
        within: Some(Duration::from_nanos(1)),
        ..Opening::default()
    };
    let late = opens(&origin, &FakeGitHub::new(), &requests);
    let why = late.expect_err("the push is given up on").to_string();
    assert!(why.contains("ran past 1ns"), "{why}");
}

/// Breaks: put another file into the commit or lose one; open the request as no draft; push a second commit where the call
/// before died after the first; take a closed request for the design's, or its dropped text for the goal; or open a second
/// one beside an open one.
#[test]
fn a_design_is_one_commit_on_the_default_branch_and_one_draft_whatever_call_died_before()
{
    let root = tempfile::tempdir().expect("a folder");
    let origin = root.path().join("origin");
    origin.init(TRUNK);
    fs::write(origin.join("README.md"), "kept\n").expect("a file");
    let main = origin.commit_all("first");
    let mut github = FakeGitHub::new();
    let died = Opening {
        down: true,
        ..Opening::default()
    };
    opens(&origin, &github, &died).expect_err("GitHub is down");
    let pushed = origin.run(&["rev-parse", BRANCH]);

    let requests = Opening::default();
    let link = opens(&origin, &github, &requests).expect("it opens");
    assert_eq!(link, pull(LINK));
    assert_eq!(origin.run(&["rev-parse", BRANCH]), pushed, "one commit");
    assert_eq!(origin.run(&["rev-parse", &format!("{BRANCH}^")]), main);
    let changed = origin.run(&["diff", "--name-status", &main, &pushed]);
    assert_eq!(changed, "A\tdesigns/T-0001-Menu/design.md");
    let goal = origin.run(&["show", &format!("{pushed}:designs/T-0001-Menu/design.md")]);
    assert_eq!(goal, "# The goal");
    let said = origin.run(&["log", "-1", "--format=%B", &pushed]);
    assert_eq!(
        said,
        "The design of T-0001/Menu\n\nSigned-off-by: t <t@example.com>"
    );
    let calls = requests.opened.lock().whole().clone();
    let [call] = calls.as_slice() else {
        panic!("one request: {calls:?}")
    };
    assert!(call.contains("--draft --repo acme/designs"), "{call}");
    assert!(call.contains(&format!("--head {BRANCH}")), "{call}");

    let mut closed = opened(pull(CLOSED), HEAD);
    closed.state = PrState::Closed;
    github.prs.insert(BRANCH.to_owned(), closed);
    let anew = Opening::default();
    assert_eq!(opens(&origin, &github, &anew), Ok(pull(LINK)));
    assert_eq!(anew.opened.lock().whole().len(), 1, "a new one");

    origin.run(&["checkout", "--quiet", BRANCH]);
    let file = origin.join("designs/T-0001-Menu/design.md");
    fs::write(&file, "# The goal\n\nIts dropped design.\n").expect("a file");
    origin.commit_all("a design");
    origin.run(&["checkout", "--quiet", TRUNK]);
    let old = Opening::default();
    let why = opens(&origin, &github, &old).expect_err("it holds a design");
    assert!(why.to_string().contains("delete the branch"), "{why}");
    assert!(old.opened.lock().whole().is_empty(), "the old text");

    github
        .prs
        .insert(BRANCH.to_owned(), opened(pull(LINK), HEAD));
    let again = Opening::default();
    assert_eq!(opens(&origin, &github, &again), Ok(pull(LINK)));
    assert!(again.opened.lock().whole().is_empty(), "it is open");
}
