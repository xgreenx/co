//! What a command reads of GitHub on the owner's login goes to the daemon, and comes back as the daemon read it.

use std::{
    collections::{
        BTreeMap,
        HashMap,
    },
    fmt::Debug,
    path::Path,
    slice,
    sync::atomic::{
        AtomicUsize,
        Ordering,
    },
    time::Duration,
};

use co_core::{
    At,
    PrState,
    PullRequestRef,
    daemon::{
        Daemon,
        Route as _,
        Unanswered,
    },
};
use co_fixtures::github::{
    Answer,
    FakeGitHub,
    ScriptedGh,
    ci_at,
    opened,
};
use co_github::{
    Activity,
    Association,
    BranchChecks,
    Cause,
    CheckStands,
    Ci,
    Committed,
    Compare,
    Cut,
    DaemonReads,
    FileDiff,
    Gh,
    GitHub,
    GitHubError,
    GitHubReadRoute,
    GitHubReview,
    Head,
    HeadCheck,
    IssueText,
    LastCheck,
    Login,
    MergeMethods,
    MergeState,
    MergeStatus,
    Merged,
    Note,
    OpenPull,
    Outcome,
    PostId,
    PullRequest,
    Read,
    ReadTokens,
    RefName,
    ReviewDecision,
    ReviewState,
    RollupState,
    Settlement,
    Size,
    Spoken,
    Title,
    Told,
    Touched,
};
use serde_json::value::{
    RawValue,
    to_raw_value,
};

use crate::{
    repo,
    sha,
};

const URL: &str = "https://github.com/acme/r/pull/7";
const HEAD: &str = "cccccccccccccccccccccccccccccccccccccccc";
const OLDER: &str = "dddddddddddddddddddddddddddddddddddddddd";

/// A daemon that reads from a GitHub of its own.
struct Reads(FakeGitHub);

impl Daemon for Reads {
    fn ask_line(
        &self,
        route: &str,
        ask: &RawValue,
        _: Duration,
    ) -> Result<Box<RawValue>, Unanswered> {
        assert_eq!(route, GitHubReadRoute::NAME);
        Ok(to_raw_value(&GitHubReadRoute::reply(ask, |read| {
            Ok::<_, String>(read.of(&self.0))
        }))?)
    }
}

/// A daemon with one answer.
struct Says(fn() -> Result<Told, String>);

impl Daemon for Says {
    fn ask_line(
        &self,
        _: &str,
        ask: &RawValue,
        _: Duration,
    ) -> Result<Box<RawValue>, Unanswered> {
        Ok(to_raw_value(&GitHubReadRoute::reply(ask, |_| (self.0)()))?)
    }
}

/// A daemon whose copy holds every file, and which says of some paths together that they are too long.
struct Short(fn(&[String]) -> bool);

impl Daemon for Short {
    fn ask_line(
        &self,
        _: &str,
        ask: &RawValue,
        _: Duration,
    ) -> Result<Box<RawValue>, Unanswered> {
        Ok(to_raw_value(&GitHubReadRoute::reply(ask, |read| {
            let Read::CopiedTexts { paths, .. } = read else {
                return Err("a read of texts alone");
            };
            if (self.0)(&paths) {
                return Ok(Told::TooLong {
                    what: "the files".to_owned(),
                    bytes: 2,
                    most: 1,
                });
            }
            let texts: HashMap<String, Option<String>> =
                paths.into_iter().map(|path| (path, None)).collect();
            Ok(Told::Read(to_raw_value(&texts).expect("the texts")))
        }))?)
    }
}

/// A daemon that ends each ask in the way it holds.
struct Ends(fn() -> Unanswered);

impl Daemon for Ends {
    fn ask_line(
        &self,
        _: &str,
        _: &RawValue,
        _: Duration,
    ) -> Result<Box<RawValue>, Unanswered> {
        Err((self.0)())
    }
}

/// An App on `acme`.
struct Installed;

impl ReadTokens for Installed {
    fn token(&self, account: &str) -> Option<String> {
        (account == "acme").then(|| "reads-acme".to_owned())
    }
}

/// The daemon as a command asks it.
trait Asked: Daemon + Sized {
    /// The reads of a command that the owner's login is closed to, where no App reads.
    fn closed(self, gh: &ScriptedGh) -> DaemonReads<Self, Gh> {
        DaemonReads {
            app: gh.gh().app_alone(),
            daemon: Some(self),
            open: None,
        }
    }
}

impl<D: Daemon> Asked for D {}

fn pr() -> PullRequestRef {
    URL.parse().expect("a link")
}

fn at() -> At {
    "2026-11-01T10:00:00+00:00".parse().expect("a time")
}

fn bo() -> Login {
    Login::from("bo")
}

fn note() -> Note {
    Note {
        author: bo(),
        at: at(),
        edited: Some(at()),
        url: format!("{URL}#issuecomment-1"),
        bot: false,
        says: true,
        agent: false,
        member: true,
        commit: false,
        text: "a \"word\"\n".to_owned(),
    }
}

/// A GitHub that holds one pull request, with something in each field that may be empty.
fn full() -> FakeGitHub {
    let mut github = FakeGitHub::new();
    let url = || URL.to_owned();
    let mut pull = opened(pr(), HEAD);
    pull.head_branch = "b/c".to_owned();
    pull.base_sha = Some(sha(OLDER));
    github.prs.insert(url(), pull);
    let mut ci = ci_at(HEAD, Some(RollupState::Failure), "b/c", "main");
    ci.failing = vec!["lints".to_owned()];
    ci.failed = Some(at());
    ci.checks = [
        CheckStands::Waits(None),
        CheckStands::Runs(Some(at())),
        CheckStands::Ended {
            outcome: Some(Outcome::Failed),
            started: Some(at()),
            ended: None,
        },
    ]
    .map(|stands| HeadCheck {
        name: "lints".to_owned(),
        stands,
    })
    .into();
    github.ci.insert(url(), ci);
    github.merge_state.insert(
        url(),
        MergeState {
            status: MergeStatus::Blocked,
            decision: Some(ReviewDecision::ReviewRequired),
            rebaseable: true,
            state: PrState::Open,
            stacked_on: Some("https://github.com/acme/r/pull/6".parse().expect("a link")),
            base: "main".to_owned(),
            default_branch: "main".to_owned(),
            methods: MergeMethods {
                rebase: false,
                merge: true,
                squash: true,
            },
            by_itself: false,
            landed: None,
            vetoers: Vec::new(),
        },
    );
    github.activities.insert(
        url(),
        Activity {
            pushed: Some(at()),
            notes: vec![note()],
            opener: bo(),
        },
    );
    github.head_states.insert(
        url(),
        Head {
            sha: sha(HEAD),
            title: "Keys that turn".to_owned(),
            ready_since: "2026-12-17T08:00:00+00:00".parse().unwrap(),
            additions: 3,
            deletions: 2,
            files: 1,
            state: PrState::Open,
            draft: false,
            fork: false,
            author: bo(),
            member: true,
            base: "main".to_owned(),
            branch: "feature".to_owned(),
            deleted_base: Some("gone".to_owned()),
            asked: vec![co_github::Asked {
                of: bo(),
                at: Some(at()),
            }],
        },
    );
    github.states.insert(url(), PrState::Open);
    github.settled.insert(
        url(),
        Settlement {
            state: PrState::Merged,
            title: Title {
                text: "a title".to_owned(),
                outside: true,
            },
            at: Some(at()),
            by: "bo".to_owned(),
            base: "main".to_owned(),
            branch: "b/c".to_owned(),
            fork: false,
            head: sha(HEAD),
            size: Some(Size {
                files: 1,
                added: 1,
                removed: 0,
            }),
            commit: Some(sha(OLDER)),
        },
    );
    github.touched.insert(
        url(),
        Touched {
            commits: vec![Committed {
                sha: sha(HEAD),
                at: at(),
                by: Some(bo()),
            }],
            notes: vec![note()],
        },
    );
    github.older.insert(url(), vec![sha(OLDER)]);
    github.landed = vec![Merged {
        number: 6,
        head: sha(OLDER),
        base: "main".to_owned(),
        landed: sha(HEAD),
    }];
    let review = |state, association| GitHubReview {
        commit: Some(sha(HEAD)),
        body: "fine".to_owned(),
        state,
        author: "bo".to_owned(),
        association,
        bot: false,
        id: 9,
        at: Some(at()),
    };
    github.posted.insert(
        url(),
        vec![
            review(ReviewState::Approved, Association::Owner),
            review(ReviewState::Commented, Association::Outside),
        ],
    );
    github
        .conversations
        .lock()
        .expect("no panic")
        .insert(url(), vec![note()]);
    let spoken = Spoken {
        review: Some(9),
        at_line: None,
        note: note(),
    };
    github.inline.insert(url(), vec![spoken]);
    github.by_insiders.insert(PostId::Review(9), true);
    github.guarded.insert("b/c".to_owned());
    github.branch_checks.insert(
        ["acme/r", "b/c"].map(str::to_owned),
        BranchChecks {
            last: vec![LastCheck {
                name: "tests".to_owned(),
                outcome: Outcome::Failed,
                commit: HEAD.parse().expect("a commit"),
            }],
            cut: Some(Cut::Commits(HEAD.parse().expect("a commit"))),
        },
    );
    github.files.insert(url(), vec!["src/a.rs".to_owned()]);
    github.compare_any = Some(Compare {
        files: vec![FileDiff {
            filename: "src/a.rs".to_owned(),
            status: "modified".to_owned(),
            previous_filename: None,
            blob: Some(HEAD.to_owned()),
            patch: Some("@@ -1 +1 @@\n-a\n+b".to_owned()),
            changes: 2,
        }],
        merge_base: OLDER.to_owned(),
    });
    github.open_in.insert(
        "acme/r".to_owned(),
        vec![OpenPull {
            pr: pr(),
            title: "a title".to_owned(),
            body: "why".to_owned(),
            draft: true,
            opened: at(),
            branch: "b/c".to_owned(),
            base: "main".to_owned(),
            fork: false,
            ours: true,
            lines: 5,
            files: vec!["src/a.rs".to_owned()],
            commits: Vec::new(),
        }],
    );
    let place = ("acme/r".to_owned(), "a.md".to_owned(), HEAD.to_owned());
    github.texts.insert(place, "text".to_owned());
    github.issue_texts.insert(
        url(),
        IssueText {
            opened: at(),
            body: Some("why".to_owned()),
        },
    );
    github
}

/// A command's reads, beside the GitHub that its daemon reads.
struct Beside {
    reads: DaemonReads<Reads, Gh>,
    held: FakeGitHub,
}

impl Beside {
    /// `read` gives the same of both, and something.
    fn same<T: Debug>(&self, read: impl Fn(&dyn GitHub) -> Result<T, GitHubError>) {
        let (told, held) = (read(&self.reads), read(&self.held));
        assert!(held.is_ok(), "{held:?}");
        assert_eq!(format!("{told:?}"), format!("{held:?}"));
    }
}

/// Break: leave a field out of an answer, or take one of these reads on the owner's login.
#[test]
fn each_read_comes_back_whole_and_starts_no_gh() {
    let gh = ScriptedGh::new(&[Answer::failed("asked")]);
    let both = Beside {
        reads: Reads(full()).closed(&gh),
        held: full(),
    };
    let (pr, r) = (pr(), repo("acme/r"));
    let prs = slice::from_ref(&pr);
    let anywhere = Path::new("/");

    both.same(|github| github.pull_request(Some(URL), None, anywhere));
    both.same(|github| github.touched(&pr));
    both.same(|github| github.checks(prs));
    both.same(|github| github.merge_states(prs));
    both.same(|github| github.activity(prs));
    both.same(|github| github.heads(prs));
    both.same(|github| github.pr_states(prs));
    both.same(|github| github.looks(prs));
    both.same(|github| github.settlements(prs));
    let pull = both
        .held
        .pull_request(Some(URL), None, anywhere)
        .expect("the request");
    both.same(|github| github.changed_files(&pull));
    both.same(|github| github.pr_files(&pr));
    both.same(|github| github.compare(&r, "main", HEAD));
    both.same(|github| github.pr_commits(&pr));
    both.same(|github| github.merged_below(&pr));
    both.same(|github| github.reviews(&pr));
    both.same(|github| github.conversation(&pr));
    both.same(|github| github.inline(&pr));
    both.same(|github| github.spoken(&pr));
    both.same(|github| github.by_insider(&pr, PostId::Review(9)));
    both.same(|github| github.pr_text(&pr));
    both.same(|github| github.repo_default_branch(&r));
    both.same(|github| github.guarded(&r, "b/c"));
    both.same(|github| github.branch_checks(&r, "b/c"));
    both.same(|github| github.open_pr(&r, "b/c"));
    both.same(|github| github.open_pulls(&r));
    both.same(|github| github.annotations(&r, 3));
    both.same(|github| {
        let texts = github.file_texts(&r, &["a.md", "none.md"], HEAD)?;
        Ok(texts.into_iter().collect::<BTreeMap<_, _>>())
    });
    both.same(|github| github.issue_text(&pr));
    assert_eq!(gh.tokens(), Vec::<String>::new());
}

/// A command reads on while the daemon is of a version that told no size. Break: require the size.
#[test]
fn checks_and_settlements_read_without_a_size() {
    let github = full();
    let (mut ci, mut settled) = (github.ci[URL].clone(), github.settled[URL].clone());
    let checks = serde_json::to_string(&ci).expect("the checks");
    let settlement = serde_json::to_string(&settled).expect("the settlement");
    let older = [
        checks.replace(r#""size":{"files":0,"added":0,"removed":0},"#, ""),
        settlement.replace(r#""size":{"files":1,"added":1,"removed":0},"#, ""),
    ];
    assert!(older.iter().all(|answer| !answer.contains("size")));
    (ci.size, settled.size) = (None, None);
    let [checks, settlement] = &older;
    assert_eq!(serde_json::from_str::<Ci>(checks).expect("checks"), ci);
    assert_eq!(
        serde_json::from_str::<Settlement>(settlement).expect("a settlement"),
        settled
    );
}

/// Break: send a branch's name as a number, or without its repository.
#[test]
fn a_request_is_found_by_its_number_and_by_its_branch() {
    let gh = ScriptedGh::new(&[Answer::failed("asked")]);
    let reads = Reads(full()).closed(&gh);
    let r = repo("acme/r");
    for named in ["7", "b/c"] {
        let found = reads.pull_request(Some(named), Some(&r), Path::new("/"));
        assert_eq!(found.expect("the request").reference, pr(), "{named}");
    }
    let other = reads.pull_request(Some("b/d"), Some(&r), Path::new("/"));
    let why = other.expect_err("no such branch").to_string();
    assert!(why.contains("open pull request of b/d"), "{why}");
}

/// Break: ask gh once more, on whatever login it finds.
#[test]
fn a_closed_login_and_no_daemon_refuse_in_one_line() {
    let gh = ScriptedGh::new(&[Answer::ok("[]")]);
    let refused = Ends(|| Unanswered::NotRunning)
        .closed(&gh)
        .reviews(&pr())
        .expect_err("nobody reads");
    let why = refused.to_string();
    assert!(
        why.contains("co daemon not answering") && why.lines().count() == 1,
        "{why}"
    );
    let search = Ends(|| Unanswered::NotRunning).closed(&gh).search(
        co_github::SearchKind::Prs,
        &["acme"],
        &[],
    );
    assert!(
        matches!(search, Err(GitHubError::OwnersLogin)),
        "{search:?}"
    );
    assert_eq!(gh.tokens(), Vec::<String>::new());
}

/// Who asks takes an answered no for GitHub's own word, such as that a verdict does not count. Break: say so of a read
/// that nobody made.
#[test]
fn a_read_that_nobody_made_is_no_answer_of_githubs() {
    let gh = ScriptedGh::new(&[Answer::failed("asked")]);
    let reads = Ends(|| Unanswered::NotRunning).closed(&gh);
    let alone = reads
        .contains(&repo("acme/r"), &sha(OLDER), HEAD)
        .expect_err("a closed login");
    let asked = reads.reviews(&pr()).expect_err("no daemon");
    for error in [alone, asked, GitHubError::OwnersLogin, GitHubError::Unasked] {
        assert!(!error.answered(), "{error:?}");
        assert!(!Cause::from(&error).answered, "{error:?}");
    }
    assert_eq!(gh.tokens(), Vec::<String>::new());
}

/// Break: go to the daemon first, or stop at what the App is not shown.
#[test]
fn the_app_reads_what_it_sees_and_the_daemon_the_rest() {
    let gh = ScriptedGh::new(&[
        Answer::ok(r#"{"default_branch": "of-the-app"}"#),
        Answer::failed("gh: Not Found (HTTP 404)"),
    ]);
    let reads = DaemonReads {
        app: gh.gh().reading_with(Installed).app_alone(),
        daemon: Some(Reads(full())),
        open: None,
    };
    let r = repo("acme/r");
    assert_eq!(
        reads.repo_default_branch(&r).expect("the App's"),
        "of-the-app"
    );
    assert_ne!(
        reads.repo_default_branch(&r).expect("the daemon's"),
        "of-the-app"
    );
    assert_eq!(gh.tokens(), ["reads-acme", "reads-acme"]);
}

/// Breaks: ask GitHub, whose compare is cut, before the daemon's copy; or give up where no daemon answers.
#[test]
fn a_whole_compare_is_the_daemons_and_else_githubs() {
    let answer = format!(r#"{{"files": [], "merge_base_commit": {{"sha": "{HEAD}"}}}}"#);
    let gh = ScriptedGh::new(&[Answer::ok(&answer)]);
    let mut held = full();
    let ends = (sha(OLDER).to_string(), HEAD.to_owned());
    let compare = Compare {
        files: Vec::new(),
        merge_base: "of-the-copy".to_owned(),
    };
    held.compares.insert(ends, compare);
    let read = |daemon: Option<Reads>| {
        let app = gh.gh().reading_with(Installed).app_alone();
        let open = None;
        let reads = DaemonReads { app, daemon, open };
        let compare = reads.whole_compare(&repo("acme/r"), &sha(OLDER), &sha(HEAD));
        compare.expect("a compare").merge_base
    };
    assert_eq!(read(Some(Reads(held))), "of-the-copy");
    assert_eq!(gh.tokens(), Vec::<String>::new());
    assert_eq!(read(None), HEAD);
}

/// Breaks: ask GitHub for files at a commit before the daemon's copy; ask the copy for a branch's, which moves; ask for all
/// of many files at once, whose answer is too long; or give up where no daemon answers.
#[test]
fn files_at_a_commit_come_from_the_daemons_copy_and_else_from_github() {
    let gh = ScriptedGh::new(&[Answer::ok(format!(
        r#"{{"data": {{"repository": {{"commit": {{"oid": "{HEAD}"}}, "file": {{"text": "of-github"}}}}}}}}"#
    ))]);
    let daemon = || {
        let mut held = full();
        let of = |at: &str| ("acme/r".to_owned(), "a.md".to_owned(), at.to_owned());
        held.texts.insert(of(HEAD), "of-the-copy".to_owned());
        Some(Reads(held))
    };
    let reads = |daemon| DaemonReads {
        app: gh.gh().reading_with(Installed).app_alone(),
        daemon,
        open: None,
    };
    let r = repo("acme/r");
    let by_copy = reads(daemon());
    let texts = by_copy.file_texts(&r, &["a.md", "none.md"], HEAD);
    let texts = texts.expect("the texts");
    assert_eq!(texts["a.md"].as_deref(), Some("of-the-copy"));
    assert_eq!(texts["none.md"], None);
    let many: Vec<String> = (0..600).map(|n| format!("{n}.md")).collect();
    let many: Vec<&str> = many.iter().map(String::as_str).collect();
    let Some(Reads(held)) = &by_copy.daemon else {
        panic!("a daemon")
    };
    held.take_calls();
    let all = by_copy.file_texts(&r, &many, HEAD).expect("the texts");
    assert_eq!(all.len(), 600);
    assert_eq!(held.take_calls()["file_texts"].calls, 3);
    assert_eq!(gh.tokens(), Vec::<String>::new());

    for (daemon, at) in [(daemon(), "main"), (None, HEAD)] {
        let texts = reads(daemon).file_texts(&r, &["a.md"], at);
        let texts = texts.expect("the texts");
        assert_eq!(texts["a.md"].as_deref(), Some("of-github"), "{at}");
    }
}

/// Files whose texts are too long for one answer are asked for by halves. Breaks: read all of them from GitHub, a query for
/// each few; or halve one file without end.
#[test]
fn texts_too_long_together_are_asked_for_by_halves() {
    let long =
        |paths: &[String]| paths.len() > 2 || paths.contains(&"long.md".to_owned());
    let gh = ScriptedGh::new(&[Answer::ok(format!(
        r#"{{"data": {{"repository": {{"commit": {{"oid": "{HEAD}"}}, "file": {{"text": "of-github"}}}}}}}}"#
    ))]);
    let reads = DaemonReads {
        app: gh.gh().reading_with(Installed).app_alone(),
        daemon: Some(Short(long)),
        open: None,
    };
    let r = repo("acme/r");
    let paths = ["a.md", "b.md", "c.md", "d.md", "e.md"];
    let texts = reads.file_texts(&r, &paths, HEAD).expect("the texts");
    let mut read: Vec<&str> = texts.keys().map(String::as_str).collect();
    read.sort_unstable();
    assert_eq!(read, paths);
    assert_eq!(gh.tokens(), Vec::<String>::new());
    let one = reads.file_texts(&r, &["long.md"], HEAD).expect("GitHub's");
    assert_eq!(one["long.md"].as_deref(), Some("of-github"));
}

/// Break: ask the daemon for all of them again, or leave out what it could not read, and why.
#[test]
fn of_many_requests_the_daemon_is_asked_for_those_the_app_may_not_read() {
    let gh = ScriptedGh::new(&[Answer::ok(
        r#"{"data": {"p0": {"pullRequest": {"state": "MERGED", "isDraft": false}}}}"#,
    )]);
    let theirs = |number| PullRequestRef {
        repo: repo("other/r"),
        number,
    };
    let (told, unread) = (theirs(1), theirs(2));
    let mut held = FakeGitHub::new();
    held.states.insert(told.to_string(), PrState::Open);
    held.paused.insert("late".to_owned());
    let reads = DaemonReads {
        app: gh.gh().reading_with(Installed).app_alone(),
        daemon: Some(Reads(held)),
        open: None,
    };
    let late = PullRequestRef {
        repo: repo("late/r"),
        number: 3,
    };
    let answers = reads
        .pr_states(&[pr(), told.clone(), unread.clone(), late.clone()])
        .expect("answers");
    let (states, missing) = answers.apart();
    let states: Vec<_> = states.into_iter().collect();
    assert_eq!(states, [(pr(), PrState::Merged), (told, PrState::Open)]);
    assert!(missing.why(&unread).is_none(), "GitHub does not show it");
    assert!(
        missing.why(&late).is_some_and(|why| why.limited()),
        "{missing:?}"
    );
    assert_eq!(gh.tokens(), ["reads-acme"]);
}

/// Break: refuse with the daemon's no what the open login could read.
#[test]
fn an_open_login_reads_on_where_the_daemon_does_not() {
    let gh = ScriptedGh::new(&[Answer::ok("[]")]);
    let open = |daemon| DaemonReads {
        app: gh.gh().app_alone(),
        daemon: Some(daemon),
        open: Some(gh.gh()),
    };
    let refused = open(Says(|| Err("not for you".to_owned())));
    assert_eq!(refused.reviews(&pr()).expect("its own"), Vec::new());
    assert_eq!(gh.tokens().len(), 1);
}

/// A daemon that has no place for the first ask.
struct Crowded {
    asked: AtomicUsize,
    then: Reads,
}

impl Daemon for Crowded {
    fn ask_line(
        &self,
        route: &str,
        ask: &RawValue,
        wait: Duration,
    ) -> Result<Box<RawValue>, Unanswered> {
        match self.asked.fetch_add(1, Ordering::Relaxed) {
            0 => Says(|| Ok(Told::Full)).ask_line(route, ask, wait),
            _ => self.then.ask_line(route, ask, wait),
        }
    }
}

/// Break: refuse a read that has to wait for a place.
#[test]
fn a_read_asks_again_until_it_has_a_place() {
    let gh = ScriptedGh::new(&[Answer::failed("asked")]);
    let reads = Crowded {
        asked: AtomicUsize::new(0),
        then: Reads(full()),
    }
    .closed(&gh);
    reads
        .repo_default_branch(&repo("acme/r"))
        .expect("an answer");
}

/// Break: send a list that GitHub cut short as any other failure.
#[test]
fn a_failure_keeps_what_its_caller_goes_by() {
    let gh = ScriptedGh::new(&[Answer::failed("asked")]);
    let cut = Says(|| {
        Ok(Told::Capped {
            what: "a list".to_owned(),
            listed: 3000,
            cap: 3000,
        })
    });
    assert_eq!(
        cut.closed(&gh).whole_files(&pr()).expect("no failure"),
        None
    );
    let reads = Reads(FakeGitHub::new()).closed(&gh);
    let gone = reads
        .by_insider(&pr(), PostId::Comment(1))
        .expect_err("no such comment");
    assert!(
        gone.answered() && gone.to_string().contains("HTTP 404"),
        "{gone}"
    );
}

/// Break: ask GitHub in place of the daemon, and its first 250 commits read as all there are.
#[test]
fn too_many_commits_for_a_list_is_the_daemons_last_word() {
    let gh = ScriptedGh::new(&[Answer::ok("[]")]);
    let many = Says(|| {
        Ok(Told::from(GitHubError::TooMany {
            what: "a range".to_owned(),
            most: 250,
        }))
    });
    let reads = DaemonReads {
        app: gh.gh().reading_with(Installed).app_alone(),
        daemon: Some(many),
        open: None,
    };
    let told = reads.pr_commits(&pr());
    assert!(
        matches!(told, Err(GitHubError::TooMany { most: 250, .. })),
        "{told:?}"
    );
    assert_eq!(gh.calls(), Vec::<Vec<String>>::new());
}

/// A name that goes into a route or a query leads nowhere else. Break: take one git would not.
#[test]
fn a_ref_is_a_name_that_git_takes() {
    for name in [
        "main",
        "refs/heads/main",
        "b/c-d_e.f",
        "añb",
        HEAD,
        "1.2.3",
        "a+b",
    ] {
        assert!(name.parse::<RefName>().is_ok(), "{name}");
    }
    let strange = [
        "",
        "@",
        "a b",
        "a..b",
        "a...other:b",
        "other:b",
        "-a",
        "a/",
        "/a",
        "a//b",
        ".a",
        "a/.b",
        "a.lock",
        "a.",
        "a~1",
        "a^",
        "a?b",
        "a*",
        "a[b",
        "a\\b",
        "a@{1}",
        "a\nb",
        "b repo:other/x OR",
    ];
    for name in strange {
        assert!(name.parse::<RefName>().is_err(), "{name}");
    }
    let ask = r#"{"open_pr": {"repo": "acme/r", "branch": "b repo:other/x OR"}}"#;
    assert!(serde_json::from_str::<Read>(ask).is_err());
    let ask = r#"{"open_pr": {"repo": "acme/r/../../other/x", "branch": "b"}}"#;
    assert!(serde_json::from_str::<Read>(ask).is_err());
}

/// Break: list the files of the request as its caller gives it.
#[test]
fn a_caller_names_neither_the_base_of_a_request_nor_a_head_it_left() {
    let gh = ScriptedGh::new(&[Answer::failed("asked")]);
    let daemon = Reads(full());
    let read = |pull: &PullRequest| {
        let ask = Read::ChangedFiles {
            pr: pull.reference.clone(),
            head: pull.head_sha.clone(),
        };
        ask.of(&daemon.0)
    };
    assert!(matches!(read(&opened(pr(), HEAD)), Told::Read(_)));
    let moved = read(&opened(pr(), OLDER));
    assert!(
        matches!(&moved, Told::Unread(Cause { why, answered: true, .. }) if why.contains("moved from")),
        "{moved:?}"
    );
    let mut pull = opened(pr(), HEAD);
    pull.base = "main...other:main".to_owned();
    let files = Reads(full()).closed(&gh).changed_files(&pull);
    assert_eq!(files.expect("the files on its own base"), ["src/a.rs"]);
}

/// Break: leave a repository out.
#[test]
fn a_read_names_all_it_shows() {
    let link = |n: usize| {
        format!("https://github.com/acme/r{n}/pull/1")
            .parse()
            .expect("a link")
    };
    let prs: Vec<PullRequestRef> = (0..21).map(link).collect();
    assert_eq!(Read::Checks { prs }.repos().len(), 21);
}

/// Breaks: tell a daemon that takes too long as one that refuses or is down, or the other way round.
#[test]
fn a_daemon_that_takes_too_long_is_late_and_no_other_is() {
    let gh = ScriptedGh::new(&[Answer::failed("asked")]);
    let late = |ends: fn() -> Unanswered| {
        let read = Ends(ends).closed(&gh).repo_default_branch(&repo("acme/r"));
        read.expect_err("no answer").late()
    };
    assert!(late(|| Unanswered::Late(Duration::from_secs(1))));
    assert!(late(|| Unanswered::Deadline(Duration::from_secs(1))));
    assert!(!late(|| Unanswered::NotRunning));
    assert!(!late(|| Unanswered::Refused("no".to_owned())));
}
