//! How many requests of a repository are open: when one more is refused, which it is to join, and which authors of those
//! beyond as many as may be hear of it.

use std::collections::BTreeMap;
use std::fs;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use co_core::{At, Build, Decision, Verdict};
use co_fixtures::clock::Hands;
use co_fixtures::github::{FakeGitHub, ci_at};
use co_fixtures::pr;
use co_fixtures::tasks::{HEAD, REPO, URL, linked, pull, session, verdict_of};
use co_github::crowd::Few;
use co_github::{Ci, MainRow, OpenPull, RollupState};
use co_messages::answer::{Answer, Asking};
use co_messages::members::KeptStaff;
use co_watch::calls::CallBoard;
use co_watch::crowded::{Crowd, CrowdAsk, CrowdRoute, Crowded, OpenPulls};
use co_watch::duty::Passed;
use co_watch::event::GitHubEvent;
use co_watch::hook::Kind;
use co_watch::prs::Hears as _;

use crate::duties::Desk;

const TASK: &str = "T-0001";
const NOW: &str = "2026-12-17T10:05:00Z";
const LEAD: &str = "local_team-lead";
/// The team lead's requests.
const LEADS: &str = pr!(12);
const OLDEST: &str = pr!(5);

/// A repository that GitHub does not show.
const HIDDEN: &str = "acme/hidden";

/// The request `n`, which changes `file`, opened in the order of the numbers.
pub(crate) fn open(n: u64, file: &str) -> OpenPull {
    let opened = format!("2026-12-16T00:00:{n:02}+00:00");
    OpenPull {
        pr: pull(&format!("https://github.com/{REPO}/pull/{n}")),
        title: format!("Change {n}"),
        body: String::new(),
        draft: false,
        opened: opened.parse::<At>().expect("a time"),
        branch: format!("change-{n}"),
        fork: false,
        lines: 1,
        files: vec![file.to_owned()],
        passed: None,
    }
}

/// What says whether a change gets a request of its own.
pub(crate) struct Judge(Arc<Crowd<FakeGitHub>>);

impl Judge {
    /// The judge over the members of `desk` and what `github` tells, where two may be ready.
    pub(crate) fn over(desk: &Desk, github: Arc<FakeGitHub>, board: CallBoard) -> Judge {
        let build = desk.tasks.root().join("build");
        fs::create_dir_all(&build).expect("the settings' folder");
        let row = |repo: &str| {
            format!(
                "[[main]]\nrepo = \"{repo}\"\nbranch = \"main\"\nworkflows = {{}}\nrepair = \"30m\"\nmost_ready = 2\n"
            )
        };
        fs::write(build.join("runs.toml"), row(HIDDEN) + &row(REPO)).expect("the rows");
        Judge(Arc::new(Crowd {
            build: Build::at(build),
            staff: Arc::new(KeptStaff::of(Arc::clone(desk.store.reading()))),
            pulls: Arc::new(OpenPulls::of(github)),
            board,
            clock: Arc::new(Hands::at(NOW.parse().expect("a time"))),
        }))
    }

    /// The duty that tells of it.
    pub(crate) fn duty(&self) -> Crowded<FakeGitHub> {
        Crowded(Arc::clone(&self.0))
    }

    /// Why it gives a change of `files` with `text`, whose draft is `own`, no request of its own.
    fn refused(&self, own: Option<&str>, files: &[&str], text: &str) -> Option<String> {
        let asking = Asking {
            name: "dry-developer".parse().expect("a name"),
            member: "local_developer".parse().expect("a member"),
            session: "local_developer".parse().expect("a session"),
        };
        let ask = CrowdAsk {
            repo: REPO.parse().expect("a repository"),
            own: own.map(pull),
            files: files.iter().map(|&file| file.to_owned()).collect(),
            text: text.to_owned(),
        };
        Answer::<CrowdRoute>::answer(&self.0, &asking, ask).expect("an answer")
    }

    /// The number of the request that it has a change of `files` join.
    pub(crate) fn nearest(&self, files: &[&str]) -> Option<u64> {
        let why = self.refused(None, files, "")?;
        let (_, link) = why.split_once("nearest is ")?;
        let link = link.split(' ').next()?;
        Some(pull(link).number)
    }
}

/// The staffed task, whose developer wrote PR 9 and whose team lead wrote every other request, and the judge and the duty
/// over its repository, where two may be ready.
struct Crowding {
    desk: Desk,
    judge: Judge,
    duty: Crowded<FakeGitHub>,
    github: Arc<FakeGitHub>,
}

impl Crowding {
    fn new(requests: Vec<OpenPull>) -> Crowding {
        let desk = Desk::planned(&[]);
        desk.at(NOW);
        let mut github = FakeGitHub::default();
        for one in &requests {
            if one.pr != pull(URL) && !one.title.contains("Stranger") {
                let link = linked(&one.pr.to_string());
                desk.tasks.append(TASK, &session(LEAD), link, None).expect("the link");
            }
            if one.passed.is_some() {
                let ci = ci_at(HEAD, Some(RollupState::Success), &one.branch, "main");
                github.ci.insert(one.pr.to_string(), ci);
            }
        }
        github.open_in.insert(REPO.to_owned(), requests);
        github.hidden.insert(HIDDEN.parse().expect("a repository"));
        let github = Arc::new(github);
        let judge = Judge::over(&desk, github.clone(), CallBoard::default());
        let duty = judge.duty();
        Crowding {
            desk,
            judge,
            duty,
            github,
        }
    }

    /// Whom this turn told what.
    fn told(&mut self) -> Vec<(String, String)> {
        let Passed::Told(ids) = self.desk.duties.turn(&mut self.duty) else {
            panic!("the turn did not run")
        };
        let sent = ids.into_iter().map(|id| self.desk.room.logged(id));
        sent.map(|sent| (sent.to.join(" "), sent.text)).collect()
    }
}

/// Breaks: count a draft whose tests did not pass, or just now, a fork's or a stranger's; pass over one that is finished;
/// refuse at one more than the setting; or take an empty reason for one.
#[test]
fn a_further_request_waits_while_as_many_as_may_be_are_done() {
    let first = open(5, "a.rs");
    let refused = |second: OpenPull, text: &str| {
        let crowding = Crowding::new(vec![first.clone(), second]);
        crowding.judge.refused(None, &["b.rs"], text).is_some()
    };
    let second = open(12, "b.rs");
    let draft = |passed: Option<&str>| OpenPull {
        draft: true,
        passed: passed.map(|at| at.parse().expect("a time")),
        ..second.clone()
    };
    assert!(refused(second.clone(), ""));
    assert!(
        refused(draft(Some("2026-12-17T09:54:00+00:00")), ""),
        "nobody pushed for eleven minutes"
    );
    assert!(
        !refused(draft(Some("2026-12-17T09:56:00+00:00")), ""),
        "pushed nine minutes ago"
    );
    assert!(!refused(draft(None), ""));
    let fork = OpenPull {
        fork: true,
        ..second.clone()
    };
    assert!(!refused(fork, ""));
    let stranger = OpenPull {
        title: "Stranger's".to_owned(),
        ..second.clone()
    };
    assert!(!refused(stranger, ""), "no open task links it");
    assert!(!refused(second.clone(), "Mends it.\nAlone: main is red"));
    assert!(refused(second, "Alone: "), "no reason is given");
}

/// Breaks: leave a request itself in the count, or name it as the one to join.
#[test]
fn a_draft_is_held_against_the_others_alone() {
    let draft = OpenPull {
        draft: true,
        ..open(12, "a.rs")
    };
    let crowding = Crowding::new(vec![open(5, "b.rs"), open(9, "c.rs"), draft]);
    let why = crowding
        .judge
        .refused(Some(LEADS), &[], "")
        .expect("two others are ready");
    assert!(why.contains(&format!("nearest is {OLDEST} ")), "{why}");
    assert_eq!(crowding.judge.refused(Some(URL), &[], ""), None, "one other is ready");
}

/// Breaks, one for each line: go by folders before files; pass over the folders; name a draft before one that is ready; or
/// name one that stands alone.
#[test]
fn the_nearest_shares_files_then_folders_and_takes_others_in() {
    let mine = ["net/a.rs", "disk/b.rs"];
    let nearest = |requests: &[OpenPull]| Crowding::new(requests.to_vec()).judge.nearest(&mine);
    let folders = OpenPull {
        files: vec!["net/x.rs".to_owned(), "disk/x.rs".to_owned()],
        ..open(5, "")
    };
    let (file, none) = (open(12, "net/a.rs"), open(4, "elsewhere.rs"));
    assert_eq!(nearest(&[folders.clone(), file.clone(), none.clone()]), Some(12));
    assert_eq!(nearest(&[none.clone(), folders]), Some(5));
    let draft = OpenPull {
        draft: true,
        passed: Some("2026-12-17T09:00:00+00:00".parse().expect("a time")),
        ..open(3, "net/a.rs")
    };
    assert_eq!(nearest(&[draft, file.clone(), none.clone()]), Some(12));
    let alone = OpenPull {
        body: "Alone: a version".to_owned(),
        ..file
    };
    assert_eq!(nearest(&[alone, none]), Some(4));
}

/// Breaks: leave out one that is large or that somebody read; or go by the files before the size, the readers or how many of
/// them there are.
#[test]
fn a_small_unread_request_comes_before_a_large_one_and_that_before_the_least_read() {
    let large = OpenPull {
        lines: 500,
        ..open(5, "a.rs")
    };
    let crowding = Crowding::new(vec![open(12, "a.rs"), open(4, "elsewhere.rs"), large]);
    let nearest = || crowding.judge.nearest(&["a.rs"]);
    let judged = |n: u64, by: &str| {
        let verdict = Verdict {
            subject: (&open(n, "").pr).into(),
            ..verdict_of("developer", Decision::Changes)
        };
        let tasks = &crowding.desk.tasks;
        tasks
            .append(TASK, &session(by), verdict.into(), None)
            .expect("a verdict");
    };
    assert_eq!(nearest(), Some(12));
    judged(12, "local_developer");
    assert_eq!(nearest(), Some(4), "a join sends the reader of 12 back");
    judged(4, "local_developer");
    assert_eq!(nearest(), Some(5), "nobody reads the large one");
    judged(5, "local_developer");
    assert_eq!(nearest(), Some(5), "one reader each");
    judged(5, "local_peer");
    judged(12, "local_peer");
    assert_eq!(nearest(), Some(4), "the others have two");
}

/// Breaks: open one more where none takes another in; or name none of what the refusal has to name.
#[test]
fn the_refusal_names_the_request_its_author_and_the_command() {
    let two = OpenPull {
        files: vec!["a.rs".to_owned(), "b.rs".to_owned()],
        ..open(9, "")
    };
    let why = Crowding::new(vec![two.clone(), open(5, "c.rs")])
        .judge
        .refused(None, &["a.rs", "b.rs"], "");
    let rest = "What is not finished stays on your branch, without a request. One that mends a gap or a standstill, a \
                version, or a file that the manager alone pushes stands alone: say why in a line of its text, `Alone: <why>`";
    let says = format!(
        "{REPO} has 2 open requests that are ready or finished, and at most 2 may be. Yours goes into another: nearest is \
         {URL} (Change 9), dry-developer's, which changes a.rs and 1 more of your files. `co pr join {URL}`, from the folder \
         of your branch, puts your commits onto its branch and tells its author. {rest}"
    );
    assert_eq!(why, Some(says));
    let alone = |one: OpenPull| OpenPull {
        body: "Alone: main is red".to_owned(),
        ..one
    };
    let none = Crowding::new(vec![alone(two), alone(open(5, "c.rs"))]);
    let why = none.judge.refused(None, &["a.rs"], "").expect("two are ready");
    assert!(
        why.contains("None of them takes another in, as each says why it stands alone"),
        "{why}"
    );
}

/// Breaks: ask GitHub at each question; go on with what it told before once an event came; or judge a draft that is to be
/// ready by it, whose text its author has just changed.
#[test]
fn github_tells_the_open_requests_once_until_an_event_comes() {
    let crowding = Crowding::new(vec![open(5, "a.rs"), open(12, "b.rs")]);
    let told = || crowding.github.open_told.load(Ordering::Relaxed);
    for _ in 0..3 {
        crowding.judge.refused(None, &["a.rs"], "").expect("two are ready");
    }
    assert_eq!(told(), 1);
    let event = |repo: &str| GitHubEvent {
        delivery: None,
        kind: Kind::PullRequest,
        repo: repo.parse().expect("a repository"),
        number: Some(5),
        head: None,
        outside: None,
        going: false,
        change: None,
        branch: None,
        workflow: None,
        base: None,
    };
    crowding.duty.0.pulls.hear(&event("acme/elsewhere"));
    crowding.judge.refused(None, &["a.rs"], "").expect("two are ready");
    assert_eq!(told(), 1);
    crowding.duty.0.pulls.hear(&event(REPO));
    crowding.judge.refused(None, &["a.rs"], "").expect("two are ready");
    assert_eq!(told(), 2);
    crowding.judge.refused(Some(pr!(77)), &[], "").expect("two are ready");
    assert_eq!(told(), 3);
}

/// Break: read the state of a draft's checks alone, and a workflow that leaves drafts out makes each one finished.
#[test]
fn a_draft_whose_tests_did_not_run_is_not_finished() {
    let draft = OpenPull {
        draft: true,
        passed: Some("2026-12-17T08:00:00+00:00".parse().expect("a time or a repository")),
        ..open(1, "a.rs")
    };
    let read = |tested: &[&str]| -> bool {
        let ci = Ci {
            tests: vec!["ci".to_owned()],
            passed: tested.iter().map(|&name| name.to_owned()).collect(),
            ..ci_at("a".repeat(40), Some(RollupState::Success), "change-1", "main")
        };
        let github = FakeGitHub {
            open_in: BTreeMap::from([(REPO.to_owned(), vec![draft.clone()])]),
            ci: BTreeMap::from([(draft.pr.to_string(), ci)]),
            ..FakeGitHub::default()
        };
        let read = OpenPull::of(&github, &REPO.parse().expect("a repository")).expect("the requests");
        read.iter().all(|one| one.passed.is_some())
    };
    assert!(!read(&["a draft is not tested"]));
    assert!(read(&["ci"]));
}

/// Break: read the number of another repository's row, or none where the settings name none.
#[test]
fn a_repository_s_row_says_how_many_may_be_ready() {
    let row = |repo: &str, most: &str| {
        format!("[[main]]\nrepo = \"{repo}\"\nbranch = \"trunk\"\nworkflows = {{}}\nrepair = \"30m\"\n{most}\n")
    };
    let rows = MainRow::read(&[row("acme/shop", "most_ready = 9"), row("acme/bank", "")].concat()).expect("the rows");
    let few = |repo: &str| {
        let Few { base, most } = Few::of(&rows, repo);
        (base, most)
    };
    assert_eq!(few("Acme/shop"), ("trunk".to_owned(), 9));
    assert_eq!(few("acme/bank"), ("trunk".to_owned(), 5));
    assert_eq!(few("acme/elsewhere"), ("main".to_owned(), 5));
}

/// Breaks: tell the author of the oldest; name a younger one to join; leave its author out; tell at each pass; or end the
/// pass at a repository that does not read.
#[test]
fn the_author_of_the_youngest_hears_once_which_older_one_to_join() {
    let mut crowding = Crowding::new(vec![open(12, "a.rs"), open(9, "a.rs"), open(5, "b.rs")]);
    let text = format!(
        "**{LEADS} goes into another request:** {REPO} has 3 that are ready or finished, and at most 2 may be.\n- **Nearest:** \
         {URL} (Change 9), dry-developer's, which changes a.rs too.\n- **Join it:** `co pr join {URL}`, from the folder of \
         your branch, puts your commits there, tells its author and closes yours.\n- Does yours merge within minutes, or that \
         one? Then leave it. This comes once."
    );
    assert_eq!(crowding.told(), [(LEAD.to_owned(), text)]);
    assert_eq!(crowding.told(), []);
}

/// Breaks: count a draft somebody still works on, or one that stands alone; or pass over a finished draft.
#[test]
fn only_what_is_done_and_may_be_joined_counts() {
    let draft = OpenPull {
        draft: true,
        ..open(12, "a.rs")
    };
    let with = |last: OpenPull| vec![open(5, "b.rs"), open(9, "a.rs"), last];
    let told = |last: OpenPull| Crowding::new(with(last)).told().len();
    assert_eq!(told(draft.clone()), 0, "its checks did not pass yet");
    let alone = OpenPull {
        body: "Alone: main is red".to_owned(),
        ..open(12, "a.rs")
    };
    assert_eq!(told(alone), 0, "it says why it stands alone");
    let passed = Some("2026-12-17T09:54:00+00:00".parse().expect("a time"));
    assert_eq!(
        told(OpenPull { passed, ..draft }),
        1,
        "nobody pushed for eleven minutes"
    );
}
