//! How many requests of a repository are open: when one more is refused, which it is to join, and which authors of those
//! beyond as many as may be hear of it.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fs,
    os::unix::fs::PermissionsExt as _,
    slice,
    sync::{
        Arc,
        Mutex,
        atomic::Ordering,
    },
};

use co_core::{
    At,
    Build,
    Conclusion,
    Decision,
    Live,
    PrJoined,
    PrRow,
    PullRequestRef,
    Refusal,
    RowCancelled,
    Sha,
    StaffLimits,
    Verdict,
    daemon::Serves as _,
};
use co_fixtures::{
    clock::Hands,
    github::{
        FakeGitHub,
        Repo as _,
        TRUNK,
        ci_at,
        open_state,
    },
    pr,
    settings::settings,
    tasks::{
        HEAD,
        REPO,
        TaskFolder,
        URL,
        commit_id,
        linked,
        pull,
        session,
        takes,
        verdict_of,
    },
};
use co_github::{
    Carry,
    CheckStands,
    Ci,
    GitHub as _,
    HeadCheck,
    KeptCarry,
    Known,
    MainRow,
    MergeStatus,
    OpenPull,
    Outcome,
    RollupState,
    RunEvent,
    WorkflowRun,
    crowd::Few,
};
use co_messages::{
    answer::{
        Answer,
        Asking,
    },
    doubles::Planted,
    members::KeptStaff,
    messages::record::Sent,
};
use co_run::{
    Runs,
    What,
};
use co_store::{
    order::Subtask,
    task::KeptFiles,
};
use co_watch::{
    calls::{
        CallBoard,
        Followed,
    },
    crowded::{
        ApartRoute,
        Crowd,
        CrowdAsk,
        CrowdRoute,
        Crowded,
        FirstRoute,
        FitsAsk,
        FitsRoute,
        Marks,
        NewDraft,
        OpenPulls,
        PlaceRoute,
        PutFirst,
        Stands,
        ThroughRoute,
    },
    duty::{
        Duty as _,
        Passed,
    },
    event::{
        GitHubEvent,
        PrChange,
    },
    headchecks::HeadChecks,
    hook::Kind,
    placeline::{
        Finished,
        First,
        PlaceLine,
        Tip,
        Together,
        Waited,
    },
    prs::Hears as _,
    standings::{
        OpenRequests,
        RequestSources,
    },
    together::Counted,
};
use jiff::{
    SignedDuration,
    Timestamp,
};

use crate::duties::Desk;
use tempfile::TempDir;

const TASK: &str = "T-0001";
const NOW: &str = "2026-12-17T10:05:00Z";
const LEAD: &str = "local_team-lead";
/// The team lead's requests.
const LEADS: &str = pr!(12);
const OLDEST: &str = pr!(5);

/// The text of one that neither helps an open request nor goes into one.
const LAST: &str = "Waits: each merges within minutes";

/// How one says that it mends a red run on the main branch.
const MENDS: &str = "Mends: https://github.com/ada/company/actions/runs/7";

/// The file of a workflow, which no join pushes.
const WORKFLOW: &str = ".github/workflows/ci.yml";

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
        base: "main".to_owned(),
        fork: false,
        ours: false,
        lines: 1,
        files: vec![file.to_owned()],
        commits: Vec::new(),
    }
}

/// `member`, who asks.
fn asking(member: &str) -> Asking {
    Asking {
        name: member.replace("local_", "dry-").parse().expect("a name"),
        member: member.parse().expect("a member"),
        session: member.parse().expect("a session"),
    }
}

/// What marks drafts ready: how each stands, what happens as that is asked, why none is marked, and those it marked.
struct Marking {
    meanwhile: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    stands: Mutex<Result<Stands, String>>,
    fails: Mutex<Option<String>>,
    marked: Mutex<Vec<PullRequestRef>>,
}

impl Default for Marking {
    fn default() -> Marking {
        Marking {
            meanwhile: Mutex::default(),
            stands: Mutex::new(Ok(Stands::Free)),
            fails: Mutex::default(),
            marked: Mutex::default(),
        }
    }
}

impl Marks for Marking {
    fn stands(&self, _: &PullRequestRef, _: &Sha) -> Result<Stands, Refusal> {
        let meanwhile = self.meanwhile.lock().expect("what happens").take();
        if let Some(happens) = meanwhile {
            happens();
        }
        let stands = self.stands.lock().expect("how they stand").clone();
        stands.map_err(Refusal::new)
    }

    fn ready(&self, pr: &PullRequestRef) -> Result<(), Refusal> {
        if let Some(why) = self.fails.lock().expect("why").clone() {
            return Err(Refusal::new(why));
        }
        self.marked.lock().expect("the marked").push(pr.clone());
        Ok(())
    }
}

/// What says whether a change gets a request of its own.
pub(crate) struct Judge(Arc<Crowd<FakeGitHub>>);

impl Judge {
    /// The judge over the members of `desk` and what `github` tells, where two may be ready.
    pub(crate) fn over(desk: &Desk, github: Arc<FakeGitHub>, board: CallBoard) -> Judge {
        Judge::marking(desk, github, board, Arc::default())
    }

    /// The same, whose drafts `marks` marks ready.
    fn marking(
        desk: &Desk,
        github: Arc<FakeGitHub>,
        board: CallBoard,
        marks: Arc<Marking>,
    ) -> Judge {
        let build = desk.tasks.root().join("build");
        fs::create_dir_all(&build).expect("the settings' folder");
        let row = |repo: &str| {
            format!(
                "[[main]]\nrepo = \"{repo}\"\nworkflows = {{ \"ci.yml\" = \"ci\" }}\nstops_merges = true\n\
                 repair = \"30m\"\nmost_ready = 2\n"
            )
        };
        fs::write(build.join("runs.toml"), row(HIDDEN) + &row(REPO)).expect("the rows");
        let routing = fs::read_to_string(Build::compiled().path().join("routing.toml"));
        let designs = format!(
            "[[review.path]]\nrepo = \"{REPO}\"\nglobs = [\"designs/**\"]\nimportance = \"design\"\n"
        );
        let routing = routing.expect("the sample") + "\n" + &designs;
        fs::write(build.join("routing.toml"), routing).expect("the routing");
        Judge(Arc::new(Crowd {
            build: Build::at(build),
            staff: Arc::new(KeptStaff::of(Arc::clone(desk.store.reading()))),
            store: Arc::clone(desk.store.reading()),
            pulls: Arc::new(OpenPulls::of(github.clone())),
            checks: Arc::new(HeadChecks::of(github, Arc::clone(&desk.room))),
            board,
            standings: Arc::new(OpenRequests::of(Arc::clone(&desk.room))),
            line: Arc::new(
                PlaceLine::open(
                    desk.tasks.root().join(PlaceLine::FILE),
                    Arc::clone(&desk.room),
                    Arc::new(desk.now.clone()),
                )
                .expect("a line"),
            ),
            secrets: Arc::new(Planted),
            clock: Arc::new(Hands::at(NOW.parse().expect("a time"))),
            runs: Some(Runs::at(desk.tasks.root().join("queue")).expect("a queue")),
            marks,
        }))
    }

    /// The duty that tells of it.
    pub(crate) fn duty(&self) -> Crowded<FakeGitHub> {
        Crowded(Arc::clone(&self.0))
    }

    /// Why it gives a change of `files` with `text`, whose draft is `own`, no request of its own.
    fn refused(&self, own: Option<&str>, files: &[&str], text: &str) -> Option<String> {
        self.refused_at(own, files, text, None)
    }

    /// The same for a change that stands on a branch.
    fn refused_at(
        &self,
        own: Option<&str>,
        files: &[&str],
        text: &str,
        tip: Option<Tip>,
    ) -> Option<String> {
        let ask = CrowdAsk {
            repo: REPO.parse().expect("a repository"),
            own: own.map(pull),
            files: files.iter().map(|&file| file.to_owned()).collect(),
            lines: None,
            text: text.to_owned(),
            tip,
            draft: false,
            unbuilt: false,
        };
        self.answers("local_developer", ask)
    }

    /// What `member`, who has no request yet, reads of the open ones with a change of `files`.
    pub(crate) fn open_ones(&self, member: &str, files: &[&str]) -> Vec<String> {
        let ask = CrowdAsk {
            repo: REPO.parse().expect("a repository"),
            own: None,
            files: files.iter().map(|&file| file.to_owned()).collect(),
            lines: None,
            text: String::new(),
            tip: None,
            draft: false,
            unbuilt: false,
        };
        let why = self.answers(member, ask).expect("no place");
        let lines = why.lines().filter_map(|line| line.strip_prefix("- "));
        lines.map(str::to_owned).collect()
    }

    fn answers(&self, member: &str, ask: CrowdAsk) -> Option<String> {
        Answer::<CrowdRoute>::answer(&self.0, &asking(member), ask).expect("an answer")
    }

    /// What it says that a join into the request `n` starts anew.
    pub(crate) fn through(&self, n: u64) -> Option<String> {
        let pr = open(n, "").pr;
        let by = asking("local_developer");
        Answer::<ThroughRoute>::answer(&self.0, &by, pr).expect("an answer")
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
    marks: Arc<Marking>,
}

impl Crowding {
    fn new(requests: Vec<OpenPull>) -> Crowding {
        let desk = Desk::planned(&[]);
        desk.at(NOW);
        for one in &requests {
            if one.pr != pull(URL) && !one.title.contains("Stranger") {
                let link = linked(&one.pr.to_string());
                desk.tasks
                    .append(TASK, &session(LEAD), link, None)
                    .expect("the link");
            }
        }
        let github = Arc::new(Crowding::github(requests));
        let marks = Arc::new(Marking::default());
        let board = CallBoard::of(Live::default());
        let judge = Judge::marking(&desk, github.clone(), board, marks.clone());
        let duty = judge.duty();
        Crowding {
            desk,
            judge,
            duty,
            github,
            marks,
        }
    }

    /// The GitHub that shows `requests`.
    fn github(requests: Vec<OpenPull>) -> FakeGitHub {
        let mut github = FakeGitHub::default();
        github.open_in.insert(REPO.to_owned(), requests);
        github.hidden.insert(HIDDEN.parse().expect("a repository"));
        github
    }

    /// The daemon starts anew, and GitHub shows `requests` in place of those before.
    fn has(&mut self, requests: Vec<OpenPull>) {
        self.shown(Crowding::github(requests));
    }

    /// The daemon starts anew over `github`.
    fn shown(&mut self, github: FakeGitHub) {
        self.github = Arc::new(github);
        let (github, marks) = (self.github.clone(), self.marks.clone());
        self.judge =
            Judge::marking(&self.desk, github, CallBoard::of(Live::default()), marks);
        self.duty = Crowded(self.judge.0.clone());
    }

    /// The daemon looks at the open requests.
    fn looks(&self) {
        let known = self.desk.tasks.root().join("known");
        let github = Arc::clone(&self.github);
        let looks = RequestSources {
            store: Arc::clone(self.desk.store.reading()),
            settings: settings(StaffLimits::default()),
            github: self.github.clone(),
            carry: Arc::new(KeptCarry::new(
                self.github.clone(),
                Known::new(&known),
                Carry::monotonic(),
            )),
            checks: Box::new(move |prs| github.checks(prs)),
        };
        let standings = &self.judge.0.standings;
        standings
            .look(&looks, &KeptFiles::default())
            .expect("a look");
    }

    /// Whom this turn told what.
    fn told(&mut self) -> Vec<(String, String)> {
        let sent = self.sent().into_iter();
        sent.map(|sent| (sent.to.join(" "), sent.text)).collect()
    }

    /// The messages of a pass.
    fn sent(&mut self) -> Vec<Sent> {
        let Passed::Told(ids) = self.desk.duties.turn(&mut self.duty) else {
            panic!("the turn did not run")
        };
        ids.into_iter()
            .map(|id| self.desk.room.logged(id))
            .collect()
    }

    /// Has the row of [`REPO`], the last of the settings, say `line` too.
    fn sets(&self, line: &str) {
        let runs = self.judge.0.build.path().join("runs.toml");
        let rows = fs::read_to_string(&runs).expect("the rows");
        fs::write(runs, format!("{rows}{line}\n")).expect("the row");
    }

    /// The main branch is red by the run at `url`.
    fn reddens(&self, url: &str) -> WorkflowRun {
        let runs = [REPO, "ci.yml", "push", TRUNK].map(str::to_owned);
        let red = WorkflowRun {
            id: 7,
            workflow: "ci.yml".to_owned(),
            event: RunEvent::Other,
            head: HEAD.parse().expect("a commit"),
            head_repo: REPO.to_owned(),
            url: url.to_owned(),
            started: Timestamp::UNIX_EPOCH.into(),
            changed: Timestamp::UNIX_EPOCH.into(),
            conclusion: Some(Conclusion::Failure),
            attempt: 1,
        };
        let kept = &self.github.workflow_runs;
        kept.lock()
            .expect("the runs")
            .insert(runs, vec![red.clone()]);
        red
    }
}

/// Breaks: count a draft, a fork's or a stranger's; refuse at one more than the setting; or let one in past the number for
/// a line of its text.
#[test]
fn a_further_request_waits_while_as_many_as_may_be_are_done() {
    let first = open(5, "a.rs");
    let refused = |second: OpenPull, text: &str| {
        let crowding = Crowding::new(vec![first.clone(), second]);
        crowding.judge.refused(None, &["c.rs"], text).is_some()
    };
    let second = open(12, "b.rs");
    assert!(refused(second.clone(), ""));
    let draft = OpenPull {
        draft: true,
        ..second.clone()
    };
    assert!(!refused(draft, ""), "a draft takes no place");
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
    assert!(
        refused(second, "Mends it.\nAlone: main is red"),
        "the number holds whatever its text says"
    );
}

/// Breaks: count a design that is ready; refuse one while as many changes as may be are done; or take a change
/// that holds a design beside its code for one.
#[test]
fn a_design_takes_no_place_among_the_changes() {
    const FILE: &str = "designs/T-0001-Menu/design.md";
    let (first, design) = (open(5, "a.rs"), open(12, FILE));
    let crowding = Crowding::new(vec![first.clone(), design.clone()]);
    assert_eq!(crowding.judge.refused(None, &["b.rs"], ""), None);

    let full = Crowding::new(vec![first, open(6, "b.rs"), design.clone()]);
    let own = design.pr.to_string();
    assert!(full.judge.refused(None, &["c.rs"], "").is_some());
    assert_eq!(full.judge.refused(None, &[FILE], ""), None);
    assert_eq!(full.judge.refused(Some(&own), &[], ""), None);
    assert!(full.judge.refused(None, &[FILE, "c.rs"], "").is_some());
}

/// The branch `name` at the commit of forty `letter`s.
fn tip(name: &str, letter: &str) -> Option<Tip> {
    Some(Tip {
        branch: name.to_owned(),
        head: letter.repeat(40).parse().expect("a commit"),
    })
}

/// An event of the repository.
pub(crate) fn event(kind: Kind, change: Option<PrChange>) -> GitHubEvent {
    GitHubEvent {
        delivery: None,
        kind,
        repo: REPO.parse().expect("a repository"),
        number: None,
        head: None,
        outside: None,
        going: false,
        change,
        branch: None,
        workflow: None,
        base: None,
    }
}

impl Crowding {
    /// The branches in line, the first one first.
    fn in_line(&self) -> Vec<String> {
        let waiting = self.judge.0.line.waiting();
        waiting.into_iter().map(|one| one.tip.branch).collect()
    }

    /// The team lead puts the change on `branch` first: how many stand before it still.
    fn puts_first(&self, branch: &str) -> Result<usize, String> {
        let put = PutFirst {
            branch: branch.to_owned(),
            repo: None,
            because: "each build waits for it.".to_owned(),
        };
        let said = Answer::<FirstRoute>::answer(&self.judge.0, &asking(LEAD), put);
        said.map_err(|why| why.to_string())
    }
}

/// Breaks: put one in line twice, or at its end when it asks again; keep one that was pushed to, or that may go in; or tell
/// nothing of the line.
#[test]
fn a_refused_change_waits_in_line_until_its_branch_moves() {
    let crowding = Crowding::new(vec![open(5, "a.rs"), open(12, "b.rs")]);
    let asks = |branch: &str, text: &str| {
        crowding
            .judge
            .refused_at(None, &["c.rs"], text, tip(branch, "a"))
    };
    assert!(
        asks("oven", LAST)
            .is_some_and(|why| why.contains("in line for a place, 0 before it"))
    );
    assert!(
        asks("door", LAST)
            .is_some_and(|why| why.contains("in line for a place, 1 before it"))
    );
    assert!(
        asks("oven", LAST)
            .is_some_and(|why| why.contains("in line for a place, 0 before it"))
    );
    assert_eq!(crowding.in_line(), ["oven", "door"]);

    let pushed = |head: &str| GitHubEvent {
        branch: Some("oven".to_owned()),
        head: Some(head.repeat(40).parse::<Sha>().expect("a commit")),
        ..event(Kind::Push, None)
    };
    let line = &crowding.judge.0.line;
    line.hear(&pushed("a"));
    assert_eq!(
        crowding.in_line(),
        ["oven", "door"],
        "the push that brought it"
    );
    line.hear(&pushed("b"));
    assert_eq!(crowding.in_line(), ["door"]);
    let mut crowding = crowding;
    crowding.has(vec![open(5, "a.rs")]);
    assert_eq!(
        crowding
            .judge
            .refused_at(None, &["c.rs"], LAST, tip("door", "a")),
        None
    );
    assert_eq!(crowding.in_line(), Vec::<String>::new());
}

/// Breaks: let it in where all places are taken; name one to join; or leave it out of the line, so that nobody tells its
/// author of a free place.
#[test]
fn one_that_goes_in_by_itself_waits_for_a_place_and_joins_no_other() {
    let mut crowding = Crowding::new(vec![open(5, "a.rs"), open(12, "b.rs")]);
    let asks = |crowding: &Crowding, text: &str| {
        crowding
            .judge
            .refused_at(None, &["a.rs"], text, tip("oven", "a"))
    };
    let why = asks(&crowding, "Alone: main is red").expect("both places are taken");
    assert!(why.contains(&format!("nearest is {OLDEST} ")), "{why}");
    assert_eq!(crowding.in_line(), [""; 0], "no line of the text says that");
    let why = asks(&crowding, MENDS).expect("both places are taken");
    assert!(
        why.contains("Yours goes in by itself, so it goes into none of them")
            && !why.contains("co pr join"),
        "{why}"
    );
    assert_eq!(crowding.in_line(), ["oven"]);

    crowding.has(vec![open(5, "a.rs")]);
    let told = crowding.told();
    assert!(
        told.len() == 1 && told[0].1.contains("is free for your branch `oven`"),
        "{told:?}"
    );
    assert_eq!(asks(&crowding, MENDS), None);
}

/// Breaks: put a finished change in line that says no reason, in place of its way to a draft; take an empty one; or ask for it
/// again once it waits.
#[test]
fn a_change_waits_in_line_only_with_a_reason() {
    let crowding = Crowding::new(vec![open(5, "a.rs"), open(12, "b.rs")]);
    let asks = |text: &str| {
        let judge = &crowding.judge;
        let why = judge.refused_at(None, &["c.rs"], text, tip("oven", "a"));
        why.expect("both places are taken")
    };
    for text in ["", "Waits: "] {
        let why = asks(text);
        assert!(
            why.contains("`gh pr create --draft`") && !why.contains("before it"),
            "{why}"
        );
        assert_eq!(crowding.in_line(), Vec::<String>::new());
    }
    assert!(asks(LAST).contains("in line for a place, 0 before it"));
    assert!(asks("").contains("in line for a place, 0 before it"));
    assert_eq!(crowding.in_line(), ["oven"]);
}

/// Break: take a draft for finished that its author has not approved at its last commit.
#[test]
fn a_draft_waits_in_line_once_its_author_approved_it() {
    waits_once_approved(|_| {});
}

/// Break: look for the author's approve under the link alone, which the record of a numbered change does not hold.
#[test]
fn a_draft_that_shows_a_change_waits_in_line_once_its_author_approved_it() {
    waits_once_approved(|tasks| tasks.numbers(TASK, "local_developer"));
}

/// A draft, on whose task `begins` wrote first, waits in line from its author's approve on, until its author takes that
/// back.
fn waits_once_approved(begins: impl Fn(&TaskFolder)) {
    let draft = OpenPull {
        draft: true,
        body: LAST.to_owned(),
        ..open(9, "c.rs")
    };
    let crowding = Crowding::new(vec![open(5, "a.rs"), open(12, "b.rs"), draft]);
    begins(&crowding.desk.tasks);
    let at = Some(Tip {
        branch: "change-9".to_owned(),
        head: HEAD.parse().expect("a commit"),
    });
    let asks = || crowding.judge.refused_at(Some(URL), &[], "", at.clone());
    assert!(asks().is_some_and(|why| why.contains("Once your own review of it")));
    assert_eq!(crowding.in_line(), Vec::<String>::new());

    let judges = |decision: Decision| {
        let own = verdict_of("developer", decision);
        let tasks = &crowding.desk.tasks;
        tasks
            .append(TASK, &session("local_developer"), own.into(), None)
            .expect("a verdict");
    };
    judges(Decision::Approve);
    assert!(asks().is_some_and(|why| why.contains("in line for a place, 0 before it")));
    assert_eq!(crowding.in_line(), ["change-9"]);

    judges(Decision::Changes);
    assert!(asks().is_some_and(|why| why.contains("Once your own review of it")));
}

/// Break: count the author's approve at its own commit alone, and a merge of main into the branch asks for it again.
#[test]
fn a_draft_whose_branch_merged_main_is_still_finished() {
    let merged = MergedMain::of(&[open(5, "a.rs"), open(12, "b.rs")], None);
    let asks = || merged.asks(&merged.head, false);
    assert!(asks().is_some_and(|why| why.contains("Once your own review of it")));
    merged.crowding.looks();
    let why = asks().unwrap_or_default();
    assert!(why.contains("in line for a place, 0 before it"), "{why}");
}

/// Break: tell the author of a draft that a merge of the base costs its place, or that of a branch without one that it does
/// not.
#[test]
fn a_change_in_line_is_told_which_push_takes_it_out() {
    let more = "A push to `change-9` that does more than take the base in takes yours out of the line";
    // It waits for its build at a free place, and for a place.
    let both = [open(5, "a.rs"), open(12, "b.rs")];
    for (ready, unbuilt) in [(&both[..1], true), (&both[..], false)] {
        let why = Crowding::drafted(ready).asks_ready(unbuilt);
        let why = why.unwrap_or_default();
        assert_eq!(
            why.contains("until its last commit is built"),
            unbuilt,
            "{why}"
        );
        assert!(why.ends_with(more), "{why}");
    }
    let crowding = Crowding::new(both.to_vec());
    let branch = crowding
        .judge
        .refused_at(None, &["c.rs"], LAST, tip("oven", "a"));
    let why = branch.unwrap_or_default();
    assert!(
        why.ends_with("A push to `oven` takes yours out of the line"),
        "{why}"
    );
}

/// A draft that its author approved before its branch merged main.
struct MergedMain {
    crowding: Crowding,
    /// The commit that its author approved.
    approved: Sha,
    /// The merge.
    head: Sha,
    /// The repository that holds them.
    _repo: TempDir,
}

impl MergedMain {
    /// The draft beside the `ready` requests, whose merge gave its own file the text `edit` too, where there is one.
    fn of(ready: &[OpenPull], edit: Option<&str>) -> MergedMain {
        let folder = TempDir::new().expect("a folder");
        let repo = folder.path();
        let commit = |file: &str, text: &str| {
            fs::write(repo.join(file), text).expect("a file");
            repo.commit_all(text)
        };
        repo.init(TRUNK);
        let start = commit("a.rs", "the start");
        repo.run(&["checkout", "-q", "-b", "change-9"]);
        let approved = commit("c.rs", "the change");
        repo.run(&["checkout", "-q", TRUNK]);
        commit("b.rs", "main moved");
        repo.run(&["checkout", "-q", "change-9"]);
        repo.run(&["merge", "-q", "--no-commit", "--no-ff", TRUNK]);
        if let Some(edit) = edit {
            fs::write(repo.join("c.rs"), edit).expect("a file");
        }
        let merged = repo.commit_all("a merge of main");

        let pushed = OpenPull {
            commits: vec![commit_id(&approved), commit_id(&merged)],
            ..draft()
        };
        let requests = [ready, &[pushed]].concat();
        let mut crowding = Crowding::new(requests.clone());
        let own = Verdict {
            sha: Some(commit_id(&approved)),
            base_sha: Some(commit_id(&start)),
            ..verdict_of("developer", Decision::Approve)
        };
        crowding
            .desk
            .tasks
            .append(TASK, &session("local_developer"), own.into(), None)
            .expect("a verdict");
        let mut ci = ci_at(&merged, Some(RollupState::Success), "oven", TRUNK);
        ci.draft = true;
        let mut github = FakeGitHub {
            clone: Some(repo.to_owned()),
            ci: [(URL.to_owned(), ci)].into(),
            ..Crowding::github(requests)
        };
        github.add(URL, &merged, &["c.rs"]);
        // Its base is the tip that the repository has.
        github.prs.get_mut(URL).expect("the PR").base_sha = None;
        crowding.shown(github);
        MergedMain {
            crowding,
            approved: commit_id(&approved),
            head: commit_id(&merged),
            _repo: folder,
        }
    }

    /// Asks for a place at `head`, which waits for its build where it is `unbuilt`.
    fn asks(&self, head: &Sha, unbuilt: bool) -> Option<String> {
        let ask = CrowdAsk {
            repo: REPO.parse().expect("a repository"),
            own: Some(pull(URL)),
            files: Vec::new(),
            lines: None,
            text: String::new(),
            tip: Some(Tip {
                branch: "change-9".to_owned(),
                head: head.clone(),
            }),
            draft: false,
            unbuilt,
        };
        self.crowding.judge.answers("local_developer", ask)
    }
}

/// Breaks: mark it ready before its last commit is built; call the reviewers to a merge that its author changed and did not
/// review; or hold one back that nobody has looked at yet, or whose review carries over.
#[test]
fn a_draft_in_line_that_merged_main_is_marked_once_its_review_counts_there() {
    for edit in [None, Some("the change, and more")] {
        let mut merged = MergedMain::of(&[open(5, "a.rs")], edit);
        assert!(merged.asks(&merged.approved, true).is_some());
        let crowding = &mut merged.crowding;
        crowding.stand(Stands::Unbuilt);
        crowding.pushes_to("change-9", merged.head.clone());
        assert_eq!(crowding.told(), []);
        crowding.stand(Stands::Free);
        assert_eq!(crowding.told(), [], "nobody has looked at the merge");
        assert_eq!(crowding.marked(), []);

        crowding.looks();
        let told = crowding.told();
        let [(_, told)] = told.as_slice() else {
            panic!("its author hears once: {told:?}")
        };
        let is_clean = edit.is_none();
        let marked = if is_clean {
            vec![pull(URL)]
        } else {
            Vec::new()
        };
        assert_eq!(crowding.marked(), marked, "{told}");
        assert_eq!(
            told.contains("your own review does not approve"),
            !is_clean,
            "{told}"
        );
        assert_eq!(crowding.told(), []);
    }
}

impl Judge {
    /// Why a change of `files` with `text` is opened as no draft.
    fn drafted(&self, files: &[&str], text: &str) -> Option<String> {
        let ask = CrowdAsk {
            repo: REPO.parse().expect("a repository"),
            own: None,
            files: files.iter().map(|&file| file.to_owned()).collect(),
            lines: None,
            text: text.to_owned(),
            tip: tip("oven", "a"),
            draft: true,
            unbuilt: false,
        };
        self.answers("local_developer", ask)
    }
}

/// The request `n` as a draft.
fn drafts(n: u64, file: &str) -> OpenPull {
    OpenPull {
        draft: true,
        ..open(n, file)
    }
}

/// Breaks: open a request beside one that changes the same file, a draft too; send one into another that has nothing or little of it,
/// or that says why it needs its own; or say nothing of how the two become one.
#[test]
fn a_change_goes_into_the_open_request_that_fits_it() {
    for fits in [open(12, "a.rs"), drafts(12, "a.rs")] {
        let fits_draft = fits.draft;
        let crowding = Crowding::new(vec![fits]);
        let judge = &crowding.judge;
        let why = judge.refused(None, &["a.rs"], "").expect("one fits");
        assert!(
            why.contains("fits yours") && why.contains(&format!("`co pr join {LEADS}`")),
            "{why}"
        );
        assert_eq!(judge.drafted(&["a.rs"], ""), Some(why));
        assert_eq!(judge.drafted(&["b.rs"], ""), None, "it shares nothing");
        let large = Crowding::new(vec![OpenPull {
            files: ["a.rs", "x.rs", "y.rs"].map(str::to_owned).to_vec(),
            ..drafts(12, "")
        }]);
        let one_of_three = large.judge.drafted(&["a.rs", "b.rs", "c.rs"], "");
        assert_eq!(one_of_three, None, "it shares the least part");
        let wired = ["a.rs", "b.rs", "c.rs"];
        assert_eq!(judge.drafted(&wired, ""), None, "one file of many");
        let why = judge.drafted(&["a.rs"], LAST);
        assert_eq!(why.is_some(), fits_draft, "its author says why");
    }
}

/// Breaks: join two changes that share less than half of the files of the smaller one, or only those that share one file.
#[test]
fn a_change_that_shares_half_of_its_files_fits() {
    let crowding = Crowding::new(vec![OpenPull {
        files: ["a.rs", "b.rs", "c.rs", "d.rs", "e.rs"]
            .map(str::to_owned)
            .to_vec(),
        ..drafts(12, "")
    }]);
    let judge = &crowding.judge;
    let two_of_four = judge.drafted(&["a.rs", "b.rs", "x.rs", "y.rs"], "");
    let why = two_of_four.expect("half of it");
    assert!(why.contains(&format!("`co pr join {LEADS}`")), "{why}");
    let two_of_five = judge.drafted(&["a.rs", "b.rs", "x.rs", "y.rs", "z.rs"], "");
    assert_eq!(two_of_five, None, "less than half");
}

/// Breaks: go by the files alone, and two changes of one feature stand beside each other; or go by the task, and each one
/// fits all others.
#[test]
fn a_change_goes_into_the_open_request_of_its_feature() {
    let crowding = Crowding::new(vec![drafts(5, "e.rs"), drafts(12, "a.rs")]);
    let tasks = &crowding.desk.tasks;
    let plan = "| task | feature | owner | after | state |\n|---|---|---|---|---|\n\
                | Oven: it bakes | Bread | dry-developer (took; was free (developer)) | | open |\n\
                | Door: it opens | Bread, Shop | b | | open |\n\
                | Sign: it shines | Shop | b | | open |\n";
    fs::write(tasks.root().join(TASK).join("plan.md"), plan).expect("a plan");
    let is_for = |n: u64, row: &str| {
        let theirs = PrRow {
            url: open(n, "").pr.into(),
            row: row.to_owned(),
            beside: Vec::new(),
        };
        tasks
            .append(TASK, &session(LEAD), theirs.into(), None)
            .expect("their row");
    };
    is_for(5, "Sign");
    assert_eq!(crowding.judge.drafted(&["b.rs"], ""), None, "it has no row");
    crowding.takes("Oven");
    let other = crowding.judge.drafted(&["b.rs"], "");
    assert_eq!(other, None, "one of its task alone does not fit");
    is_for(12, "Door");
    let why = crowding.judge.drafted(&["b.rs"], "").expect("one fits");
    assert!(why.contains(&format!("`co pr join {LEADS}`")), "{why}");
}

impl Judge {
    /// Why no draft of `files` with `text` on `branch` opens for `member`.
    fn no_draft(
        &self,
        member: &str,
        branch: &str,
        files: &[&str],
        text: &str,
    ) -> Option<String> {
        let ask = CrowdAsk {
            repo: REPO.parse().expect("a repository"),
            own: None,
            files: files.iter().map(|&file| file.to_owned()).collect(),
            lines: None,
            text: text.to_owned(),
            tip: tip(branch, "a"),
            draft: true,
            unbuilt: false,
        };
        self.answers(member, ask)
    }
}

/// Breaks: open a fourth draft for a line of its text, for a team lead, for a version, for a mend of a red run, for a design,
/// for a workflow or for one that takes others of the line in; name none to go into; or say nothing of how a place comes free.
#[test]
fn nothing_opens_a_fourth_draft() {
    let three = [drafts(3, "a.rs"), drafts(4, "b.rs"), drafts(12, "net/c.rs")];
    let crowding = Crowding::new(three.to_vec());
    let judge = &crowding.judge;
    let file = &["net/d.rs"][..];
    for (member, branch, files, text, goes_into_one) in [
        ("local_developer", "oven", file, "", true),
        ("local_developer", "oven", file, LAST, true),
        ("local_developer", "oven", file, "Alone: a version", true),
        (LEAD, "oven", file, "Alone: a version", true),
        ("local_developer", "oven", file, MENDS, false),
        ("local_developer", "version-0.12.0", file, "", false),
        ("local_developer", "oven", &["designs/oven.md"], "", false),
        ("local_developer", "oven", &[WORKFLOW], "", false),
    ] {
        let why = judge.no_draft(member, branch, files, text);
        let why = why.unwrap_or_else(|| panic!("a fourth: {branch}, {files:?}, {text}"));
        assert!(
            why.contains("has 3 drafts, and at most 3 may be")
                && why.contains("once two of them are one"),
            "{why}"
        );
        assert_eq!(
            why.contains("Do it now: `co pr join "),
            goes_into_one,
            "{why}"
        );
    }

    let line = vec![
        changes("developer", "oven", &["c.rs"]),
        changes("peer", "door", &["d.rs"]),
    ];
    let mut crowding = Crowding::full(line);
    crowding.told();
    let opens = |crowding: &Crowding| {
        crowding
            .judge
            .no_draft("local_developer", "oven", &["c.rs"], "")
    };
    assert_eq!(opens(&crowding), None, "it takes `door` in");
    let ready = [open(5, "x.rs"), open(6, "y.rs")];
    let three = three.map(|one| OpenPull { ours: true, ..one });
    crowding.has([&ready[..], &three].concat());
    assert!(opens(&crowding).is_some_and(|why| why.contains("has 3 drafts")));
}

/// Breaks: leave a draft out of the count for its text, for its files, for its branch or as nobody linked it yet; or count one
/// of a fork, or of somebody else that no member goes on with.
#[test]
fn each_draft_of_ours_is_counted() {
    let third = drafts(12, "net/c.rs");
    let stranger = OpenPull {
        title: "Stranger's".to_owned(),
        ..third.clone()
    };
    let says = |text: &str| OpenPull {
        body: text.to_owned(),
        ..third.clone()
    };
    for (one, counts) in [
        (says("Alone: a version"), true),
        (says(MENDS), true),
        (
            OpenPull {
                branch: "version-0.12.0".to_owned(),
                ..third.clone()
            },
            true,
        ),
        (drafts(12, "designs/oven.md"), true),
        (
            OpenPull {
                ours: true,
                ..stranger.clone()
            },
            true,
        ),
        (stranger, false),
        (
            OpenPull {
                fork: true,
                ours: true,
                ..third.clone()
            },
            false,
        ),
    ] {
        let two = [drafts(3, "a.rs"), drafts(4, "b.rs")];
        let crowding = Crowding::new([&two[..], slice::from_ref(&one)].concat());
        let why = crowding.judge.drafted(&["net/d.rs"], "");
        assert_eq!(why.is_some(), counts, "{one:?}: {why:?}");
    }
}

/// Breaks: let a version in beside three; name none of them; or refuse it beside two.
#[test]
fn a_version_reads_which_three_drafts_are_open() {
    let two = [drafts(3, "a.rs"), drafts(4, "b.rs")];
    let asks = |requests: &[OpenPull]| {
        let crowding = Crowding::new(requests.to_vec());
        let repo = REPO.parse().expect("a repository");
        let version = NewDraft::Version(repo);
        crowding.judge.0.serve(version).expect("an answer")
    };
    assert_eq!(asks(&two), None);
    let three = [&two[..], &[drafts(12, "net/c.rs")]].concat();
    let why = asks(&three).expect("a fourth");
    assert!(why.contains("has 3 drafts"), "{why}");
    for one in &three {
        assert!(why.contains(&one.pr.to_string()), "{why}");
    }
}

/// Breaks: let a ready one become a fourth draft; say not that it stays ready; or refuse it beside two, or to one that is a draft.
#[test]
fn a_ready_request_becomes_no_fourth_draft() {
    let back = |beside: &[OpenPull], n: u64| {
        let crowding = Crowding::new([&[open(5, "x.rs")], beside].concat());
        let back = NewDraft::Back(open(n, "").pr);
        crowding.judge.0.serve(back).expect("an answer")
    };
    let three = [drafts(3, "a.rs"), drafts(4, "b.rs"), drafts(12, "c.rs")];
    let why = back(&three, 5).expect("a fourth");
    assert!(
        why.contains("has 3 drafts") && why.contains("stays ready: mend it"),
        "{why}"
    );
    assert_eq!(back(&three[..2], 5), None);
    assert_eq!(back(&three, 12), None, "it is one of the three");
}

/// Break: go by what GitHub told before, and a draft that was opened a moment ago counts for nobody, or for no version.
#[test]
fn a_draft_opened_a_moment_ago_counts() {
    let crowding = Crowding::new(vec![drafts(3, "a.rs"), drafts(4, "b.rs")]);
    for _ in 0..2 {
        assert_eq!(crowding.judge.drafted(&["d.rs"], ""), None);
        let calls = crowding.github.take_calls();
        assert!(calls.contains_key("open_pulls"), "{calls:?}");
        let version = NewDraft::Version(REPO.parse().expect("a repository"));
        assert_eq!(crowding.judge.0.serve(version).expect("an answer"), None);
        let calls = crowding.github.take_calls();
        assert!(calls.contains_key("open_pulls"), "a version: {calls:?}");
    }
}

impl Judge {
    /// The number of the draft that it sends the change of `files` on `branch` into, whose request is to be a `draft` or ready.
    fn sends(&self, branch: &str, files: &[&str], draft: bool) -> Option<u64> {
        let ask = CrowdAsk {
            repo: REPO.parse().expect("a repository"),
            own: None,
            files: files.iter().map(|&file| file.to_owned()).collect(),
            lines: Some(9000),
            text: String::new(),
            tip: tip(branch, "a"),
            draft,
            unbuilt: false,
        };
        let why = self.answers("local_developer", ask)?;
        let (_, link) = why.split_once("Do it now: `co pr join ")?;
        Some(pull(link.split_once('`')?.0).number)
    }
}

/// Breaks: go by the folders; name another draft at the next ask, or once one more is open; send every branch
/// into one; send one into a draft that waits in line while another does not; or ask its author first.
#[test]
fn a_change_goes_into_the_draft_of_its_files_or_into_any_one() {
    let three = [drafts(3, "a.rs"), drafts(4, "b.rs"), drafts(12, "net/c.rs")];
    let crowding = Crowding::new(three.to_vec());
    let judge = &crowding.judge;
    assert_eq!(
        judge.sends("oven", &["net/c.rs", "x.rs", "y.rs"], true),
        Some(12)
    );
    let branches: Vec<String> = (0..30).map(|n| format!("branch-{n}")).collect();
    let sent = || -> Vec<Option<u64>> {
        let sent = branches.iter();
        sent.map(|branch| judge.sends(branch, &["net/d.rs"], true))
            .collect()
    };
    let first = sent();
    assert_eq!(first, sent());
    let four = Crowding::new([&three[..], &[drafts(20, "e.rs")]].concat());
    for (branch, before) in branches.iter().zip(&first) {
        let now = four.judge.sends(branch, &["net/d.rs"], true);
        assert!(now == *before || now == Some(20), "{branch}: {now:?}");
    }
    let named: BTreeSet<Option<u64>> = first.into_iter().collect();
    assert_eq!(named, [Some(3), Some(4), Some(12)].into());

    let line = &judge.0.line;
    for (n, branch) in [(3, "change-3"), (12, "change-12")] {
        line.join(waits(Some(&open(n, "").pr.to_string()), branch));
    }
    let named: BTreeSet<Option<u64>> = sent().into_iter().collect();
    assert_eq!(named, [Some(4)].into());
}

/// Breaks: send a finished change into a ready request, whose reviews start anew, or into the line while a draft stands; or
/// send one that has a draft of its own, or stands in line already, into another.
#[test]
fn a_finished_change_without_a_place_goes_into_a_draft() {
    let ready = [open(5, "a.rs"), open(12, "b.rs")];
    let crowding = Crowding::new([&ready[..], &[drafts(3, "c.rs")]].concat());
    assert_eq!(
        crowding
            .judge
            .sends("oven", &["a.rs", "x.rs", "y.rs"], false),
        Some(3)
    );
    crowding.judge.0.line.join(waits(None, "door"));
    assert_eq!(crowding.judge.sends("door", &["d.rs"], false), None);
    let own = [&ready[..], &[drafts(3, "c.rs"), drafts(9, "d.rs")]].concat();
    let why = Crowding::new(own).judge.refused(Some(URL), &["d.rs"], "");
    let why = why.expect("two are ready");
    assert!(!why.contains("Do it now"), "{why}");
}

/// Breaks: hold a draft to the changes, points, lines or features of a ready request; or put a change beside a version, a workflow or a mend.
#[test]
fn a_draft_takes_in_what_a_ready_request_does_not() {
    let says = |text: &str, draft: bool| OpenPull {
        body: text.to_owned(),
        draft,
        ..open(9, "c.rs")
    };
    let long = FitsAsk {
        lines: Some(9000),
        ..into_nine("roof", "f.rs")
    };
    let of_three = "Why it is.\n\n**Joined**\n\n- One\n- Two\n- Three\n";
    let of_workflow = OpenPull {
        files: vec![WORKFLOW.to_owned()],
        ..says("", true)
    };
    let cases = [
        (says("", true), true),
        (says(of_three, true), true),
        (says("", false), false),
        (
            OpenPull {
                branch: "version-0.12.0".to_owned(),
                ..says("", true)
            },
            false,
        ),
        (
            says("Mends: https://github.com/ada/company/actions/runs/7", true),
            false,
        ),
        (of_workflow, false),
    ];
    for (into, takes) in cases {
        let why = Crowding::new(vec![into.clone()]).fits_by("local_peer", long.clone());
        assert_eq!(why.is_none(), takes, "{into:?}: {why:?}");
    }
}

/// Breaks: put a finished change in line for a sentence of its author while a draft takes it in; or let that sentence keep it
/// from a draft of the same files.
#[test]
fn no_sentence_keeps_a_change_from_a_draft() {
    let ready = [open(5, "a.rs"), open(12, "b.rs")];
    let crowding = Crowding::new([&ready[..], &[drafts(3, "c.rs")]].concat());
    let why = crowding
        .judge
        .refused_at(None, &["d.rs"], LAST, tip("oven", "a"));
    assert!(why.is_some_and(|why| why.contains("Do it now")));
    assert_eq!(crowding.in_line(), [""; 0]);
    let why = crowding.judge.drafted(&["c.rs"], LAST);
    assert!(why.is_some_and(|why| why.contains("fits yours")));
}

/// Breaks: take a branch that merely begins like one of a version for one; or leave out a form that a call opens one with.
#[test]
fn a_version_is_told_by_its_branch() {
    let brings = |branch: &str| {
        let one = OpenPull {
            branch: branch.to_owned(),
            ..open(9, "c.rs")
        };
        one.change().brings_version()
    };
    for branch in [
        "version-0.3.1",
        "co-0.12.0",
        "co-main-01aeabd0",
        "co-back-01aeabd0",
        "page-01aeabd",
    ] {
        assert!(brings(branch), "{branch}");
    }
    for branch in [
        "version-page",
        "version-0.3",
        "co-main",
        "co-main-thread",
        "co-joindraft",
        "page-faded-out",
        "page",
    ] {
        assert!(!brings(branch), "{branch}");
    }
}

/// Break: send a change into a small draft before a large one that changes more of its files.
#[test]
fn a_draft_is_picked_by_its_files_and_not_its_size() {
    let large = OpenPull {
        lines: 9000,
        files: vec!["a.rs".to_owned(), "b.rs".to_owned()],
        ..drafts(3, "a.rs")
    };
    let crowding = Crowding::new(vec![large, drafts(4, "a.rs")]);
    let into = crowding.judge.sends("oven", &["a.rs", "b.rs"], true);
    assert_eq!(into, Some(3));
}

/// Break: say of drafts that turn a change away nothing of why they do.
#[test]
fn a_change_that_no_draft_takes_in_hears_why() {
    let workflow = |n: u64| drafts(n, WORKFLOW);
    let crowding = Crowding::new(vec![workflow(3), workflow(4), workflow(12)]);
    let why = crowding.judge.drafted(&["d.rs"], "").expect("three are");
    let says = "None of them takes yours in: one of both changes a workflow, whose files no join pushes";
    assert!(why.contains(says), "{why}");
}

/// Break: let a change into a design, which has reviews of its own.
#[test]
fn a_design_takes_no_change_in() {
    let crowding = Crowding::new(vec![drafts(9, "designs/oven.md")]);
    let why = crowding.fits("roof", "f.rs").expect("a design");
    assert!(why.contains("is a design"), "{why}");
}

/// Break: put a version into one request with others in line.
#[test]
fn a_version_in_line_goes_in_by_itself() {
    let mut crowding = Crowding::full(vec![
        Finished {
            version: true,
            ..changes("developer", "oven", &["c.rs"])
        },
        changes("peer", "door", &["d.rs"]),
    ]);
    crowding.told();
    assert_eq!(crowding.groups(), [into("oven", None), into("door", None)]);
}

/// PR 9, a draft that says why it waits.
fn draft() -> OpenPull {
    OpenPull {
        draft: true,
        body: LAST.to_owned(),
        ..open(9, "c.rs")
    }
}

impl Crowding {
    /// One with `requests` and the draft of PR 9, which its author approved at its last commit.
    fn drafted(requests: &[OpenPull]) -> Crowding {
        let crowding = Crowding::new([requests, &[draft()]].concat());
        let own = verdict_of("developer", Decision::Approve);
        let tasks = &crowding.desk.tasks;
        tasks
            .append(TASK, &session("local_developer"), own.into(), None)
            .expect("a verdict");
        crowding
    }

    /// What the author of PR 9 reads as they ask to have it ready, with its last commit built or not.
    fn asks_ready(&self, unbuilt: bool) -> Option<String> {
        let ask = CrowdAsk {
            repo: REPO.parse().expect("a repository"),
            own: Some(pull(URL)),
            files: Vec::new(),
            lines: None,
            text: String::new(),
            tip: Some(Tip {
                branch: "change-9".to_owned(),
                head: HEAD.parse().expect("a commit"),
            }),
            draft: false,
            unbuilt,
        };
        self.judge.answers("local_developer", ask)
    }

    /// From now on each draft stands so.
    fn stand(&self, stands: Stands) {
        *self.marks.stands.lock().expect("how they stand") = Ok(stands);
    }

    /// The requests marked ready so far.
    fn marked(&self) -> Vec<PullRequestRef> {
        self.marks.marked.lock().expect("the marked").clone()
    }
}

/// Breaks: have its author ask again once the build is there; mark it before; mark it twice; count it among those that
/// hold a place while it is not built; look for its build by a timer; or leave its look to the next pass, though its end rings.
#[test]
fn a_draft_whose_build_comes_later_is_marked_ready_by_itself() {
    let mut crowding = Crowding::drafted(&[open(5, "a.rs")]);
    crowding.stand(Stands::Unbuilt);
    let why = crowding.asks_ready(true).expect("it is not built");
    assert!(why.contains("marks it ready by itself"), "{why}");
    assert_eq!(crowding.in_line(), ["change-9"]);
    let door = crowding
        .judge
        .refused_at(None, &["d.rs"], "", tip("door", "d"));
    assert_eq!(door, None, "it keeps nobody from the second place");
    let now: Timestamp = NOW.parse().expect("a time");
    assert_eq!(crowding.duty.next(now), None);
    assert_eq!(crowding.told(), []);
    assert_eq!(crowding.marked(), []);

    crowding.stand(Stands::Free);
    let mut news = crowding.duty.news().expect("news").expect("a bell");
    crowding.judge.0.line.bell().ring();
    news.wait().expect("it rings");
    let told = crowding.told();
    assert!(
        told.len() == 1 && told[0].0 == "local_developer",
        "{told:?}"
    );
    assert!(told[0].1.contains("is ready for its reviewers"), "{told:?}");
    assert_eq!(crowding.marked(), [pull(URL)]);
    assert_eq!(crowding.told(), []);
    assert_eq!(crowding.marked(), [pull(URL)]);
}

/// Break: put a draft in line whose author has not approved it, as its build is on its way.
#[test]
fn a_draft_that_is_not_built_waits_in_line_once_its_author_approved_it() {
    let crowding = Crowding::new(vec![open(5, "a.rs"), draft()]);
    let why = crowding.asks_ready(true).expect("it is not built");
    assert!(why.contains("your own review of it"), "{why}");
    assert_eq!(crowding.in_line(), Vec::<String>::new());
}

/// Breaks: call its author to a place, for them to ask a second time; or mark it while no place is free.
#[test]
fn a_draft_whose_place_comes_later_is_marked_ready_by_itself() {
    let mut crowding = Crowding::drafted(&[open(5, "a.rs"), open(12, "b.rs")]);
    let why = crowding.asks_ready(false).expect("both places are taken");
    assert!(
        why.contains("0 before it") && why.contains("marks it ready by itself"),
        "{why}"
    );
    assert_eq!(crowding.told(), []);
    assert_eq!(crowding.marked(), []);

    crowding.has(vec![open(5, "a.rs"), draft()]);
    let told = crowding.told();
    assert!(
        told.len() == 1 && told[0].1.contains("is ready for its reviewers"),
        "{told:?}"
    );
    assert_eq!(crowding.marked(), [pull(URL)]);
}

/// Breaks: mark a draft that something else holds back; tell its author nothing; tell them twice; or keep the place from
/// the next in line.
#[test]
fn an_author_hears_what_else_holds_the_draft_back_once_it_is_built() {
    let mut crowding = Crowding::drafted(&[open(5, "a.rs"), open(12, "b.rs")]);
    assert!(crowding.asks_ready(true).is_some());
    crowding.judge.0.line.join(waits(None, "oven"));
    crowding.stand(Stands::Held("a/b.rs:2: fn next belongs on Row".to_owned()));
    crowding.has(vec![open(5, "a.rs"), draft()]);
    let told = crowding.told();
    let [(_, held), (_, next)] = told.as_slice() else {
        panic!("both hear: {told:?}")
    };
    assert!(
        held.contains("stays a draft") && held.contains("fn next belongs on Row"),
        "{held}"
    );
    assert!(next.contains("is free for your branch `oven`"), "{next}");
    assert_eq!(crowding.marked(), []);
    assert_eq!(crowding.told(), []);
}

/// Break: leave the place with a draft that came to be held back as it waited for that place.
#[test]
fn a_draft_held_back_at_its_place_gives_it_to_the_next_in_line() {
    let mut crowding = Crowding::drafted(&[open(5, "a.rs"), open(12, "b.rs")]);
    assert!(crowding.asks_ready(false).is_some());
    assert_eq!(crowding.told(), []);
    crowding.judge.0.line.join(waits(None, "oven"));
    crowding.stand(Stands::Held("a/b.rs:2: fn next belongs on Row".to_owned()));
    crowding.has(vec![open(5, "a.rs"), draft()]);
    let told = crowding.told();
    let [(_, held)] = told.as_slice() else {
        panic!("its author alone hears: {told:?}")
    };
    assert!(
        held.contains("stays a draft") && held.contains("fn next belongs on Row"),
        "{held}"
    );
    assert_eq!(crowding.marked(), []);
    let told = crowding.told();
    let [(_, next)] = told.as_slice() else {
        panic!("the next in line hears: {told:?}")
    };
    assert!(next.contains("is free for your branch `oven`"), "{next}");
}

/// Breaks: have its author mark a draft themself whose branch gets a push as its place comes; mark it before that push is
/// over; or keep the place from the next in line meanwhile.
#[test]
fn a_draft_not_built_as_its_place_comes_is_marked_by_a_later_look() {
    let mut crowding = Crowding::drafted(&[open(5, "a.rs"), open(12, "b.rs")]);
    assert!(crowding.asks_ready(false).is_some());
    assert_eq!(crowding.told(), []);
    crowding.stand(Stands::Unbuilt);
    crowding.has(vec![open(5, "a.rs"), draft()]);
    assert_eq!(crowding.told(), []);
    assert_eq!(crowding.marked(), []);
    let oven = crowding
        .judge
        .refused_at(None, &["d.rs"], "", tip("oven", "d"));
    assert_eq!(oven, None, "it keeps nobody from the place");

    crowding.stand(Stands::Free);
    let told = crowding.told();
    assert!(
        told.len() == 1 && told[0].1.contains("is ready for its reviewers"),
        "{told:?}"
    );
    assert_eq!(crowding.marked(), [pull(URL)]);
}

/// Breaks: leave a draft its place without a word to its author, whose push is heard while it is asked how the draft stands; or
/// call them to the place of one that left the line then, ready by hand or with its branch deleted.
#[test]
fn an_author_hears_of_the_place_of_a_draft_that_moved_on_as_it_came() {
    let pushed = |letter: &str| GitHubEvent {
        branch: Some("change-9".to_owned()),
        head: Some(letter.repeat(40).parse().expect("a commit")),
        ..event(Kind::Push, None)
    };
    let ready = GitHubEvent {
        number: Some(9),
        ..event(Kind::PullRequest, Some(PrChange::Ready))
    };
    for (meanwhile, is_called) in
        [(pushed("c"), true), (pushed("0"), false), (ready, false)]
    {
        let mut crowding = Crowding::drafted(&[open(5, "a.rs"), open(12, "b.rs")]);
        assert!(crowding.asks_ready(false).is_some());
        crowding.stand(Stands::Unbuilt);
        crowding.has(vec![open(5, "a.rs"), draft()]);
        let crowd = crowding.judge.0.clone();
        let hears = move || crowd.line.hear(&meanwhile);
        *crowding.marks.meanwhile.lock().expect("what happens") = Some(Box::new(hears));
        let told = crowding.told();
        let called = told.iter().filter(|(who, what)| {
            who == "local_developer" && what.contains("is free for")
        });
        assert_eq!(called.count(), usize::from(is_called), "{told:?}");
        assert_eq!(told.len(), usize::from(is_called), "{told:?}");
        assert_eq!(crowding.marked(), []);
        assert_eq!(crowding.told(), []);
    }
}

/// Break: put a draft at the end of the line that gave its place back for a push, which then brought more than main.
#[test]
fn a_draft_that_waited_for_its_push_stands_first_once_its_author_asks_again() {
    let mut crowding = Crowding::drafted(&[open(5, "a.rs"), open(12, "b.rs")]);
    assert!(crowding.asks_ready(false).is_some());
    crowding.judge.0.line.join(waits(None, "door"));
    crowding.judge.0.line.join(waits(None, "sign"));
    crowding.stand(Stands::Unbuilt);
    crowding.has(vec![open(5, "a.rs"), draft()]);
    assert_eq!(crowding.told(), []);
    let told = crowding.told();
    assert!(told.len() == 1 && told[0].1.contains("`door`"), "{told:?}");
    crowding.pushes("change-9");
    let pushed = OpenPull {
        commits: vec!["c".repeat(40).parse().expect("a commit")],
        ..draft()
    };
    crowding.has(vec![open(5, "a.rs"), pushed]);
    assert_eq!(crowding.told(), []);
    assert_eq!(crowding.in_line(), ["sign"]);
    crowding.judge.0.line.join(waits(Some(URL), "change-9"));
    assert_eq!(crowding.in_line(), ["change-9", "sign"]);
}

/// Break: lose the line where the version before kept it, which knew no draft that waits for its build.
#[test]
fn a_line_of_the_version_before_is_read() {
    let mut crowding = Crowding::new(vec![open(5, "a.rs"), open(12, "b.rs")]);
    crowding.judge.0.line.join(waits(None, "oven"));
    let file = crowding.desk.tasks.root().join(PlaceLine::FILE);
    let text = fs::read_to_string(&file).expect("the line");
    let since = r#","asked":false,"unbuilt":false,"unread":false"#;
    let before = text.replace(since, "");
    assert_ne!(text, before, "{text}");
    fs::write(&file, before).expect("the line");
    crowding.has(vec![open(5, "a.rs"), open(12, "b.rs")]);
    assert_eq!(crowding.in_line(), ["oven"]);
}

/// Break: look after a push for the build of a commit that its author did not ask for.
#[test]
fn a_push_ends_the_wait_for_the_build_until_its_author_asks_again() {
    let mut crowding = Crowding::drafted(&[open(5, "a.rs")]);
    crowding.judge.0.line.join(Finished {
        ran_out: true,
        asked: true,
        unbuilt: true,
        ..waits(Some(URL), "change-9")
    });
    crowding.pushes("change-9");
    crowding.stand(Stands::Held("a/b.rs:2: fn next belongs on Row".to_owned()));
    assert_eq!(crowding.told(), []);
    crowding.stand(Stands::Free);
    assert_eq!(crowding.told(), []);
    assert_eq!(crowding.marked(), []);

    assert!(crowding.asks_ready(true).is_some());
    assert_eq!(crowding.told().len(), 1);
    assert_eq!(crowding.marked(), [pull(URL)]);
}

impl Crowding {
    /// Whether the line holds the change on `branch`, one too that waits for no place.
    fn keeps(&self, branch: &str) -> bool {
        let line = self.desk.tasks.root().join(PlaceLine::FILE);
        fs::read_to_string(line).expect("the line").contains(branch)
    }
}

/// Two requests are ready, and a finished draft and the change on `door` wait in line.
fn waits_with_a_draft() -> Crowding {
    let crowding = Crowding::drafted(&[open(5, "a.rs"), open(12, "b.rs")]);
    assert!(crowding.asks_ready(false).is_some());
    crowding.judge.0.line.join(waits(None, "door"));
    assert_eq!(crowding.in_line(), ["change-9", "door"]);
    crowding
}

/// GitHub shows `ready` and the draft, pushed to at `b`: its commits after the one that it waited with, and the parents of `b`.
fn after_a_push(ready: &[OpenPull], since: &[&str], parents: &[&str]) -> FakeGitHub {
    let commit = |letter: &&str| match *letter {
        "own" => HEAD.to_owned(),
        letter => letter.repeat(40),
    };
    let commits = ["own"].iter().chain(since).map(commit);
    let pushed = OpenPull {
        commits: commits.map(|one| one.parse().expect("a commit")).collect(),
        ..draft()
    };
    let mut github = Crowding::github([ready, &[pushed]].concat());
    let parents = parents.iter().map(commit).collect();
    github.parents_of.insert("b".repeat(40), parents);
    github
}

/// Breaks: send it to the end of the line; or have its author ask once more.
#[test]
fn a_push_that_only_takes_the_base_in_keeps_the_place_in_line() {
    let mut crowding = waits_with_a_draft();
    let ready = [open(5, "a.rs"), open(12, "b.rs")];
    crowding.shown(after_a_push(&ready, &["b"], &["own", "e"]));
    let mut bell = crowding.duty.news().expect("news").expect("a bell");
    crowding.pushes_commit("change-9", "b");
    bell.wait().expect("the look");
    assert_eq!(crowding.told(), []);
    assert_eq!(crowding.in_line(), ["change-9", "door"]);
}

/// Breaks: take a commit of its own, a merge of another branch or a rewritten branch for a merge of the base; or give
/// the place back to an author who asks before the look.
#[test]
fn a_push_that_brings_more_than_the_base_leaves_the_line() {
    let ready = [open(5, "a.rs"), open(12, "b.rs")];
    let pushes: [(&[&str], &[&str]); 3] = [
        (&["b"], &["own"]),
        (&["e", "b"], &["own", "e"]),
        // One merge of a commit on the base and of the base.
        (&["d", "b"], &["own", "d", "f"]),
    ];
    for (since, parents) in pushes {
        let mut crowding = waits_with_a_draft();
        let mut github = after_a_push(&ready, since, parents);
        github
            .parents_of
            .insert("e".repeat(40), vec!["d".repeat(40), "f".repeat(40)]);
        github
            .parents_of
            .insert("d".repeat(40), vec!["f".repeat(40)]);
        crowding.shown(github);
        crowding.pushes_commit("change-9", "b");
        crowding.told();
        assert_eq!(crowding.in_line(), ["door"], "{since:?}");
        assert!(!crowding.keeps("change-9"));
    }

    // Whoever asks again before the look gets no place back.
    let mut crowding = waits_with_a_draft();
    let mut github = after_a_push(&ready, &["b"], &["own", "e"]);
    let shown = github.open_in.get_mut(REPO).expect("the requests");
    shown.iter_mut().for_each(|one| {
        one.commits.retain(|commit| commit.as_str() != HEAD);
    });
    crowding.shown(github);
    crowding.pushes_commit("change-9", "b");
    let asks = |tip| crowding.judge.refused_at(Some(URL), &[], "", tip);
    assert!(asks(tip("change-9", "b")).is_some());
    assert!(!crowding.keeps("change-9"), "a rewritten branch");
}

/// Breaks: go by requests that GitHub showed before the push; or send it out of the line where GitHub does not answer.
#[test]
fn a_push_that_github_does_not_tell_of_yet_waits_for_the_next_look() {
    let ready = [open(5, "a.rs"), open(12, "b.rs")];
    let mut crowding = waits_with_a_draft();
    crowding.pushes_commit("change-9", "b");
    crowding.told();
    let mut github = after_a_push(&ready, &["b"], &["own", "e"]);
    github.parents_fail = true;
    crowding.shown(github);
    crowding.told();
    assert_eq!(
        crowding.in_line(),
        ["door"],
        "it waits for the answer first"
    );
    crowding.shown(after_a_push(&ready, &["b"], &["own", "e"]));
    crowding.told();
    assert_eq!(crowding.in_line(), ["change-9", "door"]);
}

/// Breaks: leave its author waiting without a word, or wake them for it; tell them at each look; take it out of the line, though a later look
/// may read it; or read it again no sooner than for a place, since nothing announces that it would.
#[test]
fn an_author_hears_once_that_the_draft_was_not_read() {
    let mut crowding = Crowding::drafted(&[open(5, "a.rs")]);
    assert!(crowding.asks_ready(true).is_some());
    let unread = Err("git fetched no commit".to_owned());
    *crowding.marks.stands.lock().expect("how they stand") = unread;
    let sent = crowding.sent();
    let [Sent { to, text, .. }] = sent.as_slice() else {
        panic!("its author hears: {sent:?}")
    };
    assert_eq!(to, &["local_developer"]);
    assert!(!sent[0].prompts(), "it is looked at again by itself");
    assert!(
        text.contains("git fetched no commit") && text.contains("gh pr ready"),
        "{text}"
    );
    assert_eq!(crowding.told(), []);
    assert_eq!(crowding.marked(), []);
    let now: Timestamp = NOW.parse().expect("a time");
    let again = now + SignedDuration::from_mins(1);
    assert_eq!(crowding.duty.next(now), Some(again));

    crowding.stand(Stands::Free);
    assert_eq!(crowding.told().len(), 1);
    assert_eq!(crowding.marked(), [pull(URL)]);
}

/// Break: say nothing, or that it is ready, where GitHub did not take the mark.
#[test]
fn an_author_marks_the_draft_themself_where_that_failed() {
    let mut crowding = Crowding::drafted(&[open(5, "a.rs")]);
    crowding.stand(Stands::Unbuilt);
    assert!(crowding.asks_ready(true).is_some());
    crowding.stand(Stands::Free);
    *crowding.marks.fails.lock().expect("why") = Some("GitHub is away".to_owned());
    let told = crowding.told();
    assert!(
        told.len() == 1 && told[0].1.contains("gh pr ready"),
        "{told:?}"
    );
    assert_eq!(crowding.marked(), []);
}

/// The line outlives the daemon. Breaks: tell each who waits; tell one twice; give the place to nobody else once its first
/// has let it go by; or tell of one that has its request by now.
#[test]
fn the_first_in_line_hears_of_a_free_place_and_then_the_next() {
    let mut crowding = Crowding::new(vec![open(5, "a.rs"), open(12, "b.rs")]);
    for branch in ["change-5", "oven", "door", "sign"] {
        let why = crowding
            .judge
            .refused_at(None, &["c.rs"], LAST, tip(branch, "a"));
        assert!(why.is_some());
    }
    assert_eq!(crowding.told(), []);

    crowding.has(vec![open(5, "a.rs")]);
    let told = crowding.told();
    let [(to, text)] = told.as_slice() else {
        panic!("one hears: {told:?}")
    };
    assert!(
        to == "local_developer" && text.contains("is free for your branch `oven`"),
        "{text}"
    );
    assert_eq!(crowding.told(), []);

    crowding.desk.at("2026-12-17T10:20:00Z");
    let told = crowding.told();
    assert!(told.len() == 1 && told[0].1.contains("`door`"), "{told:?}");
    assert_eq!(crowding.in_line(), ["sign"]);
}

/// `oven` hears of a place after fifteen minutes, and a request takes `door` in after thirty. Breaks: write down no wait
/// that a join ended, or one a second time once its author goes in; or lose them as the daemon starts anew.
#[test]
fn how_long_a_branch_waited_for_a_place_or_a_join_is_kept() {
    let mut crowding = Crowding::new(vec![open(5, "a.rs")]);
    for (branch, letter) in [("oven", "a"), ("door", "d")] {
        crowding.judge.0.line.join(Finished {
            tip: tip(branch, letter).expect("a branch"),
            ..waits(None, branch)
        });
    }
    crowding.desk.at("2026-12-17T10:20:00Z");
    assert_eq!(crowding.told().len(), 1);
    crowding.desk.at("2026-12-17T10:35:00Z");
    let takes = OpenPull {
        body: "Why.\n\n**Joined**\n\n- The door, from the branch `door`\n".to_owned(),
        commits: vec!["d".repeat(40).parse().expect("a commit")],
        ..open(5, "a.rs")
    };
    crowding.has(vec![takes, open(12, "b.rs")]);
    for _ in 0..2 {
        crowding.told();
    }

    let kept = Waited::kept(crowding.desk.tasks.root().join(Waited::FILE));
    let minutes = kept
        .expect("the waits")
        .iter()
        .map(|one| one.time().as_mins())
        .collect::<Vec<_>>();
    assert_eq!(minutes, [15, 30]);
}

/// Breaks: call a branch that another request took in; keep the place it was called for from that request; or let go one that
/// a request merely stands on.
#[test]
fn a_branch_that_another_request_holds_leaves_the_line() {
    let brings = OpenPull {
        draft: true,
        body: "Why.\n\n**Joined**\n\n- The oven, from the branch `oven`\n".to_owned(),
        commits: vec![
            "b".repeat(40).parse().expect("a commit"),
            "a".repeat(40).parse().expect("a commit"),
        ],
        ..open(9, "a.rs")
    };
    // It stands on the branch `door`.
    let own = OpenPull {
        commits: ["d", "c"]
            .map(|letter| letter.repeat(40).parse().expect("a commit"))
            .into(),
        draft: true,
        ..open(12, "c.rs")
    };
    let mut crowding = Crowding::new(Vec::new());
    let line = |crowding: &Crowding| {
        let own = own.pr.to_string();
        for (own, branch, letter) in [
            (None, "oven", "a"),
            (Some(own.as_str()), "change-12", "c"),
            (None, "door", "d"),
        ] {
            crowding.judge.0.line.join(Finished {
                tip: tip(branch, letter).expect("a branch"),
                ..waits(own, branch)
            });
        }
    };
    line(&crowding);
    // Both places are free, and the first two in line hear of them.
    assert_eq!(crowding.told().len(), 2);
    crowding.has(vec![brings.clone(), own.clone()]);
    let asks = |crowding: &Crowding| {
        crowding
            .judge
            .refused_at(Some(URL), &["a.rs"], LAST, tip("change-9", "a"))
    };
    assert_eq!(
        asks(&crowding),
        None,
        "one place is kept for `change-12` alone"
    );

    let mut crowding = Crowding::new(Vec::new());
    crowding.has(vec![brings, own.clone()]);
    line(&crowding);
    let told = crowding.told();
    assert!(
        told.len() == 2
            && told[0].1.contains(&own.pr.to_string())
            && told[1].1.contains("`door`"),
        "{told:?}"
    );
}

/// The row `name` alone, without points.
fn rows(name: &str) -> Vec<Counted> {
    let row: Subtask = format!("{TASK}/{name}").parse().expect("a row");
    vec![Counted::from(row)]
}

/// The row `name`, of five points.
fn of_five(name: &str) -> Vec<Counted> {
    let row = |one| Counted {
        points: Some(5),
        ..one
    };
    rows(name).into_iter().map(row).collect()
}

/// The change on `branch`, whose draft is `own`, as it waits in line.
fn waits(own: Option<&str>, branch: &str) -> Finished {
    Finished {
        member: "local_developer".to_owned(),
        name: "dry-developer".to_owned(),
        repo: REPO.parse().expect("a repository"),
        own: own.map(pull),
        rows: Vec::new(),
        tip: tip(branch, "a").expect("a branch"),
        since: "2026-12-17T10:05:00+00:00".parse().expect("a time"),
        told: None,
        mends: None,
        room: false,
        first: None,
        works: None,
        before: None,
        moved: None,
        warned: false,
        ran_out: false,
        files: Vec::new(),
        lines: None,
        alone: false,
        version: false,
        took: 0,
        together: None,
        apart: None,
        asked: false,
        unbuilt: false,
        unread: false,
    }
}

/// The change of `member` on `branch`, which changes `files`, as it waits in line.
fn changes(member: &str, branch: &str, files: &[&str]) -> Finished {
    Finished {
        member: format!("local_{member}"),
        name: format!("dry-{member}"),
        files: files.iter().map(|&file| file.to_owned()).collect(),
        ..waits(None, branch)
    }
}

impl Crowding {
    /// One whose two places are taken, with `line` in its line.
    fn full(line: Vec<Finished>) -> Crowding {
        let crowding = Crowding::new(vec![open(5, "a.rs"), open(12, "b.rs")]);
        for one in line {
            crowding.judge.0.line.join(one);
        }
        crowding
    }

    /// Each branch in line with the one whose request it goes into, itself for the one that opens that.
    fn groups(&self) -> Vec<(String, Option<String>)> {
        let waiting = self.judge.0.line.waiting().into_iter();
        let into =
            |one: Finished| (one.tip.branch, one.together.map(|together| together.into));
        waiting.map(into).collect()
    }

    /// Why the change of `file` on `branch` does not go into PR 9.
    fn fits(&self, branch: &str, file: &str) -> Option<String> {
        self.fits_by("local_peer", into_nine(branch, file))
    }

    /// The same for what `member` asks.
    fn fits_by(&self, member: &str, ask: FitsAsk) -> Option<String> {
        let answer = Answer::<FitsRoute>::answer(&self.judge.0, &asking(member), ask);
        answer.expect("an answer")
    }

    /// The developer takes `row`.
    fn takes(&self, row: &str) {
        let (tasks, by) = (&self.desk.tasks, session("local_developer"));
        tasks.append(TASK, &by, takes(row), None).expect("a take");
    }

    /// One whose branches `door` and `sign` are to go into PR 9, a draft.
    fn three_in_one() -> Crowding {
        let mut crowding = Crowding::full(vec![
            waits(None, "change-9"),
            changes("peer", "door", &["d.rs"]),
            changes("peer", "sign", &["e.rs"]),
        ]);
        crowding.has(vec![open(5, "a.rs"), open(12, "b.rs"), drafts(9, "c.rs")]);
        crowding.told();
        let one = Some("change-9");
        assert_eq!(
            crowding.groups(),
            [into("change-9", one), into("door", one), into("sign", one)]
        );
        crowding
    }

    /// The word of `key` that the change on `branch` goes in by itself.
    fn apart(&self, key: &str, branch: &str) -> Result<(), String> {
        self.apart_in(None, key, branch)
    }

    /// The same, with the repository named.
    fn apart_in(
        &self,
        repo: Option<&str>,
        key: &str,
        branch: &str,
    ) -> Result<(), String> {
        let put = PutFirst {
            branch: branch.to_owned(),
            repo: repo.map(|repo| repo.parse().expect("a repository")),
            because: "it changes how the store is written".to_owned(),
        };
        let by = asking(&format!("local_{key}"));
        let said = Answer::<ApartRoute>::answer(&self.judge.0, &by, put);
        said.map_err(|why| why.to_string())
    }
}

/// The ask to join the change of `file` on `branch` into PR 9.
fn into_nine(branch: &str, file: &str) -> FitsAsk {
    FitsAsk {
        into: pull(URL),
        branch: branch.to_owned(),
        own: None,
        files: vec![file.to_owned()],
        lines: Some(1),
        rows: Vec::new(),
        because: None,
    }
}

/// `branch` beside the branch whose request it goes into.
fn into(branch: &str, into: Option<&str>) -> (String, Option<String>) {
    (branch.to_owned(), into.map(str::to_owned))
}

/// Breaks: leave two that share no file to wait each for a place; tell one of them alone, or twice; let the second open a
/// request of its own; keep the first from the draft that the others need; or call both to a place.
#[test]
fn two_finished_changes_go_into_one_request_and_that_gets_the_place() {
    let line = vec![
        changes("developer", "oven", &["c.rs"]),
        changes("peer", "door", &["d.rs"]),
    ];
    let mut crowding = Crowding::full(line);
    let told = crowding.told();
    let [(first, opens), (second, joins)] = told.as_slice() else {
        panic!("both hear: {told:?}")
    };
    assert_eq!([first, second], ["local_developer", "local_peer"]);
    assert!(
        opens.contains("takes in `door`, dry-peer's") && opens.contains("as a draft now"),
        "{opens}"
    );
    assert!(
        joins.contains("with `oven`, dry-developer's") && !joins.contains("co pr join"),
        "{joins}"
    );
    assert_eq!(crowding.told(), []);

    let asks = |branch: &str, draft: bool| {
        let ask = CrowdAsk {
            repo: REPO.parse().expect("a repository"),
            own: None,
            files: vec!["c.rs".to_owned()],
            lines: None,
            text: String::new(),
            tip: tip(branch, "a"),
            draft,
            unbuilt: false,
        };
        crowding.judge.answers("local_developer", ask)
    };
    assert_eq!(asks("oven", true), None);
    assert!(asks("oven", false).is_some_and(|why| why.contains("0 before it")));
    let refused = asks("door", true).expect("it goes into the other");
    assert!(refused.contains("one request with `oven`"), "{refused}");

    let draft = OpenPull {
        draft: true,
        branch: "oven".to_owned(),
        ..open(9, "c.rs")
    };
    crowding.has(vec![open(5, "a.rs"), open(12, "b.rs"), draft.clone()]);
    let told = crowding.told();
    let command = format!("`co pr join {}`", draft.pr);
    assert!(
        told.len() == 1 && told[0].0 == "local_peer" && told[0].1.contains(&command),
        "{told:?}"
    );

    crowding.has(vec![draft]);
    let told = crowding.told();
    assert!(
        told.len() == 1
            && told[0].0 == "local_developer"
            && told[0].1.contains("is free for"),
        "{told:?}"
    );
}

/// Breaks: put two together that change one file, or of whose rows one waits for the other; take in a fourth; or have the
/// request opened by one that goes in by itself.
#[test]
fn a_group_has_three_at_most_that_share_no_file_and_have_no_order() {
    let mut crowding = Crowding::full(vec![
        Finished {
            rows: rows("Oven"),
            alone: true,
            ..changes("developer", "oven", &["c.rs"])
        },
        changes("peer", "same", &["c.rs", "x.rs"]),
        Finished {
            rows: rows("Door"),
            ..changes("peer", "door", &["d.rs"])
        },
        changes("peer", "sign", &["e.rs"]),
        changes("peer", "roof", &["f.rs"]),
        changes("peer", "wall", &["g.rs"]),
    ]);
    let plan = "| task | owner | after | state |\n|---|---|---|---|\n| Oven: it bakes | a | | open |\n\
                | Door: it opens | b | Oven | open |\n";
    fs::write(crowding.desk.tasks.root().join(TASK).join("plan.md"), plan)
        .expect("a plan");
    crowding.told();
    assert_eq!(
        crowding.groups(),
        [
            into("sign", Some("sign")),
            into("oven", Some("sign")),
            into("same", Some("same")),
            into("door", Some("same")),
            into("roof", Some("sign")),
            into("wall", Some("same")),
        ]
    );
}

impl Crowding {
    /// The draft of `change-9` has a place since 10:00, and `late`, which changes the same file, waits for the next one.
    fn with_a_place() -> Crowding {
        let mut crowding = Crowding::full(vec![
            waits(None, "change-9"),
            changes("peer", "late", &["c.rs"]),
        ]);
        let draft = OpenPull {
            draft: true,
            ..open(9, "c.rs")
        };
        crowding.has(vec![open(5, "a.rs"), draft]);
        assert_eq!(crowding.who_hears("10:00"), ["change-9 has one"]);
        crowding
    }

    /// What a look at `time` of the day tells: whose place is free, or runs out.
    fn who_hears(&mut self, time: &str) -> Vec<&'static str> {
        self.desk.at(&format!("2026-12-17T{time}:00Z"));
        let told = self.told();
        let said = told.iter().map(|(to, text)| {
            match (to.as_str(), text.contains("runs out within 5 minutes")) {
                ("local_peer", false) => "late has one",
                (_, true) => "change-9 runs out",
                (_, false) => "change-9 has one",
            }
        });
        said.collect()
    }

    /// GitHub shows `requests` from now on, and the same daemon hears that something moved.
    fn shows(&self, requests: Vec<OpenPull>) {
        let shown = &self.github.open_now;
        shown
            .lock()
            .expect("the requests")
            .insert(REPO.to_owned(), requests);
        let moved = event(Kind::PullRequest, Some(PrChange::Aside));
        self.judge.0.pulls.hear(&moved);
    }

    /// Somebody pushes to `branch`.
    fn pushes(&self, branch: &str) {
        self.pushes_commit(branch, "c");
    }

    /// The same with the commit of forty `letter`s.
    fn pushes_commit(&self, branch: &str, letter: &str) {
        let head = letter.repeat(40);
        self.pushes_to(branch, head.parse().expect("a commit"));
    }

    fn pushes_to(&self, branch: &str, head: Sha) {
        self.judge.0.line.hear(&GitHubEvent {
            branch: Some(branch.to_owned()),
            head: Some(head),
            ..event(Kind::Push, None)
        });
    }
}

/// `co pr join` pushes to the draft's branch. Breaks: count the time from the first word alone; end a place without a word
/// before; or say that word again at each look.
#[test]
fn a_place_is_kept_for_as_long_as_its_draft_is_pushed_to() {
    let mut crowding = Crowding::with_a_place();
    assert_eq!(crowding.who_hears("10:09"), [""; 0]);
    assert_eq!(crowding.who_hears("10:10"), ["change-9 runs out"]);
    assert_eq!(crowding.who_hears("10:11"), [""; 0]);
    crowding.desk.at("2026-12-17T10:12:00Z");
    crowding.pushes("change-9");
    assert_eq!(crowding.who_hears("10:16"), [""; 0]);
    assert_eq!(crowding.who_hears("10:22"), ["change-9 runs out"]);
    assert_eq!(crowding.who_hears("10:27"), ["late has one"]);
}

/// Breaks: keep a place without end for a draft that somebody pushes to in a loop; or say anew at each push that it ends at the
/// moment that its author heard of.
#[test]
fn a_place_ends_after_two_hours_whatever_moves_its_draft() {
    let mut crowding = Crowding::with_a_place();
    for (at, commit) in [
        ("10:14", "c"),
        ("10:28", "d"),
        ("10:42", "e"),
        ("10:56", "f"),
        ("11:10", "1"),
        ("11:24", "2"),
        ("11:38", "3"),
        ("11:52", "4"),
    ] {
        crowding.who_hears(at);
        crowding.pushes_commit("change-9", commit);
    }
    assert_eq!(crowding.who_hears("11:55"), ["change-9 runs out"]);
    crowding.pushes_commit("change-9", "5");
    assert_eq!(crowding.who_hears("11:56"), [""; 0]);
    assert_eq!(crowding.who_hears("12:00"), ["late has one"]);
}

/// Break: count the pushes to a branch that has no draft, and somebody who opens none keeps the place.
#[test]
fn a_place_without_a_draft_ends_though_its_branch_is_pushed_to() {
    let mut crowding = Crowding::full(vec![
        changes("developer", "oven", &["c.rs"]),
        changes("peer", "late", &["c.rs"]),
    ]);
    crowding.has(vec![open(5, "a.rs")]);
    crowding.told();
    crowding.desk.at("2026-12-17T10:12:00Z");
    crowding.pushes("oven");
    assert_eq!(crowding.who_hears("10:20"), ["late has one"]);
}

/// Break: leave those that were to go into a request whose place ran out to wait for its author.
#[test]
fn a_group_ends_with_the_place_of_its_opener() {
    let mut crowding = Crowding::full(vec![
        waits(None, "change-9"),
        changes("peer", "late", &["d.rs"]),
    ]);
    let draft = OpenPull {
        draft: true,
        ..open(9, "c.rs")
    };
    crowding.has(vec![open(5, "a.rs"), open(12, "b.rs"), draft.clone()]);
    crowding.told();
    assert_eq!(crowding.groups()[1], into("late", Some("change-9")));
    crowding.has(vec![open(5, "a.rs"), draft]);
    assert_eq!(crowding.who_hears("10:05"), ["change-9 has one"]);
    crowding.desk.at("2026-12-17T10:20:00Z");
    let told = crowding.told();
    assert!(told.iter().all(|(to, _)| to == "local_peer"), "{told:?}");
    for said in ["waits by itself again", "is free for your branch `late`"] {
        assert!(
            told.iter().any(|(_, text)| text.contains(said)),
            "{said}: {told:?}"
        );
    }
}

/// Breaks: let a place run out while its draft is tested; keep it for a run of another commit; or keep it without end for a
/// run that stands as going on.
#[test]
fn a_place_is_kept_for_as_long_as_its_draft_is_tested() {
    let mut crowding = Crowding::with_a_place();
    let tested = |commit: &str| What {
        repo: Some(REPO.parse().expect("a repository")),
        commit: Some(commit.repeat(40).parse().expect("a commit")),
        ..What::of("local_developer", "/work/oven", ["cargo", "test"])
    };
    let add = |crowding: &Crowding, commit: &str, at: &str| {
        let at = format!("2026-12-17T{at}:00+00:00").parse().expect("a time");
        let runs = crowding.judge.0.runs.as_ref().expect("the queue");
        runs.add(tested(commit), at).expect("a run")
    };
    let goes = add(&crowding, "a", "10:05");
    assert_eq!(crowding.who_hears("10:14"), [""; 0]);
    assert_eq!(crowding.who_hears("10:30"), [""; 0]);
    let mut held = Crowding::with_a_place();
    let _stays = add(&held, "a", "10:01");
    assert_eq!(held.who_hears("10:50"), [""; 0]);
    assert_eq!(held.who_hears("10:56"), ["change-9 runs out"]);
    assert_eq!(held.who_hears("11:01"), ["late has one"]);

    drop(goes);
    let _other = add(&crowding, "b", "10:31");
    assert_eq!(crowding.who_hears("10:40"), ["change-9 runs out"]);
    assert_eq!(crowding.who_hears("10:45"), ["late has one"]);
}

/// Breaks: put a branch whose place ran out at the end of the line; call it again before its author asks; or let a push take
/// it out.
#[test]
fn a_branch_whose_place_ran_out_stands_first_once_its_author_asks_again() {
    let mut crowding = Crowding::full(vec![
        changes("developer", "oven", &["c.rs"]),
        changes("peer", "door", &["c.rs"]),
        changes("peer", "sign", &["c.rs"]),
    ]);
    crowding.has(vec![open(5, "a.rs")]);
    crowding.told();
    crowding.desk.at("2026-12-17T10:20:00Z");
    let told = crowding.told();
    assert!(told.len() == 1 && told[0].1.contains("`door`"), "{told:?}");
    assert_eq!(crowding.in_line(), ["sign"]);
    crowding.pushes("oven");
    crowding
        .judge
        .0
        .line
        .join(changes("developer", "oven", &["c.rs"]));
    assert_eq!(crowding.in_line(), ["oven", "sign"]);
}

/// Breaks: say two numbers of the changes before it, or not whose place it waits behind.
#[test]
fn a_change_put_first_reads_whose_place_it_waits_behind() {
    let mut crowding = Crowding::full(vec![changes("peer", "door", &["c.rs"])]);
    crowding.has(vec![open(5, "a.rs")]);
    assert_eq!(crowding.told().len(), 1);
    let first = First {
        by: "dry-team-lead".to_owned(),
        because: "each build waits for it".to_owned(),
    };
    crowding.judge.0.line.join(Finished {
        first: Some(first),
        ..changes("developer", "oven", &["c.rs"])
    });
    let judge = &crowding.judge;
    let why = judge.refused_at(None, &["c.rs"], LAST, tip("oven", "a"));
    let why = why.expect("no place");
    assert!(
        why.contains("1 before it. `door`, dry-peer's, has a place until 10:20 UTC. ")
            && !why.contains("in line before yours"),
        "{why}"
    );
}

/// Breaks: count the changes alone, not their points; leave out those that a group has already; take one of more points, or
/// a long one without any, with others; or read a change whose length nobody knows as a long one.
#[test]
fn what_goes_together_has_eight_points_at_most() {
    let sized = |name: &str, lines: Option<u64>| Finished {
        rows: rows(name),
        lines,
        ..changes("peer", &name.to_lowercase(), &[&format!("{name}.rs")])
    };
    let cases = [
        // Eight together, and nine.
        (["Five", "Three", "One"], [Some("five"), Some("five"), None]),
        (
            ["Eight", "One", "None"],
            [Some("eight"), None, Some("eight")],
        ),
        (
            ["Thirteen", "Three", "Five"],
            [None, Some("three"), Some("three")],
        ),
        (["Long", "One", "Three"], [None, Some("one"), Some("one")]),
    ];
    let plan: String = [
        "Five 5",
        "Three 3",
        "One 1",
        "Eight 8",
        "Thirteen 13",
        "None ",
        "Long ",
    ]
    .iter()
    .filter_map(|row| row.split_once(' '))
    .map(|(name, points)| format!("| {name}: it bakes | a | {points} | open |\n"))
    .collect();
    let plan = format!("| task | owner | points | state |\n|---|---|---|---|\n{plan}");
    for (names, groups) in cases {
        let line = names.map(|name| {
            sized(
                name,
                (name == "Long")
                    .then_some(1501)
                    .or((name == "None").then_some(1500)),
            )
        });
        let mut crowding = Crowding::full(line.to_vec());
        let path = crowding.desk.tasks.root().join(TASK).join("plan.md");
        fs::write(path, &plan).expect("a plan");
        crowding.told();
        let got = crowding.groups().into_iter().collect::<BTreeMap<_, _>>();
        let expected = names.iter().zip(groups);
        let expected = expected.map(|(name, group)| into(&name.to_lowercase(), group));
        assert_eq!(got, expected.collect::<BTreeMap<_, _>>(), "{names:?}");
    }
}

/// Breaks: count the changes or the points of one feature's parts; join one that serves another feature or none, or that
/// names no row; read the features of a request's rows alone; or forget the feature that a part had before the plan dropped it.
#[test]
fn the_parts_of_one_feature_go_together_however_many_they_are() {
    let part = |name: &str| Finished {
        rows: rows(name),
        ..changes("peer", &name.to_lowercase(), &[&format!("{name}.rs")])
    };
    let names = ["Oven", "Door", "Sale", "Sign", "Roof"];
    let mut crowding = Crowding::full(names.map(part).to_vec());
    let of_three = OpenPull {
        body: "Why it is.\n\n**Joined**\n\n- One\n- Two\n".to_owned(),
        ..open(12, "b.rs")
    };
    crowding.has(vec![open(5, "a.rs"), of_three]);
    let tasks = &crowding.desk.tasks;
    let plan = "| task | feature | owner | points | state |\n|---|---|---|---|---|\n\
                | Oven: it bakes | Bread | a | 5 | open |\n\
                | Door: it opens | Bread, Shop | a | 5 | open |\n\
                | Sale: it sells | Shop | a | 5 | open |\n\
                | Sign: it shines | Bread | a | 5 | open |\n\
                | Roof: it holds | Bread | a | 5 | open |\n\
                | Loft: it stores | Bread | a | 5 | open |\n\
                | Till: it counts | – | a | 5 | open |\n";
    let path = tasks.root().join(TASK).join("plan.md");
    let theirs = PrRow {
        url: open(12, "").pr.into(),
        row: "Oven".to_owned(),
        beside: Vec::new(),
    };
    tasks
        .append(TASK, &session(LEAD), theirs.into(), None)
        .expect("their row");
    let one = Some("oven");
    let expected = [
        ("oven", one),
        ("door", one),
        ("sale", None),
        ("sign", one),
        ("roof", one),
    ];
    let mut expected = BTreeMap::from(expected.map(|(name, group)| into(name, group)));
    let groups = |crowding: &Crowding| -> BTreeMap<_, _> {
        crowding.groups().into_iter().collect()
    };
    fs::write(&path, plan).expect("a plan");
    crowding.told();
    assert_eq!(groups(&crowding), expected);

    // One more comes after the plan dropped the feature of a part that is in.
    let dropped = plan.replace("it shines | Bread", "it shines | –");
    fs::write(&path, dropped).expect("a plan");
    crowding.judge.0.line.join(part("Loft"));
    crowding.told();
    expected.extend([into("loft", one)]);
    assert_eq!(groups(&crowding), expected);

    let fits = |row: Option<&str>| {
        let ask = FitsAsk {
            into: open(12, "").pr,
            rows: row.into_iter().flat_map(rows).map(|one| one.row).collect(),
            ..into_nine("wall", "wall.rs")
        };
        crowding.fits_by("local_developer", ask)
    };
    assert_eq!(fits(Some("Roof")), None);
    for other in [Some("Sale"), Some("Till"), None] {
        let why = fits(other).expect("no part of it");
        assert!(why.contains("more than 3 changes"), "{other:?}: {why}");
    }
    crowding.sets("most_joined = 4");
    let why = fits(Some("Sale")).expect("too many points");
    assert!(why.contains("more than 8 points"), "{why}");
}

/// Breaks: leave out the length of a draft as it waits in line; or as it asks for its place.
#[test]
fn a_long_draft_without_points_goes_in_by_itself() {
    let large = "with it one request would have more than 8 points";
    for (lines, group) in [(1500, Some("change-9")), (1501, None)] {
        let mut crowding = Crowding::full(vec![
            waits(None, "change-9"),
            changes("peer", "door", &["d.rs"]),
        ]);
        let draft = OpenPull {
            draft: true,
            lines,
            ..open(9, "c.rs")
        };
        crowding.has(vec![open(5, "a.rs"), open(12, "b.rs"), draft.clone()]);
        crowding.told();
        assert_eq!(
            crowding.groups(),
            [into("change-9", group), into("door", group)],
            "{lines}"
        );
        let own = draft.pr.to_string();
        let asks = crowding.judge.refused(Some(&own), &["c.rs"], "");
        let why = asks.expect("both places are taken");
        assert_eq!(why.contains(large), lines == 1501, "{lines}: {why}");
        crowding.sets("most_lines = 1499");
        let why = crowding.judge.refused(Some(&own), &["c.rs"], "");
        assert!(why.is_some_and(|why| why.contains(large)), "{lines}");
    }
}

/// Break: leave out the length that its author names as a branch without a request comes into the line.
#[test]
fn a_long_branch_without_points_waits_by_itself() {
    for (lines, group) in [(1500, Some("oven")), (1501, None)] {
        let mut crowding = Crowding::full(Vec::new());
        let ask = CrowdAsk {
            repo: REPO.parse().expect("a repository"),
            own: None,
            files: vec!["c.rs".to_owned()],
            lines: Some(lines),
            text: LAST.to_owned(),
            tip: tip("oven", "a"),
            draft: false,
            unbuilt: false,
        };
        let why = crowding.judge.answers("local_developer", ask);
        assert!(
            why.is_some_and(|why| why.contains("0 before it")),
            "{lines}"
        );
        crowding
            .judge
            .0
            .line
            .join(changes("peer", "door", &["d.rs"]));
        crowding.told();
        assert_eq!(
            crowding.groups(),
            [into("oven", group), into("door", group)],
            "{lines}"
        );
    }
}

/// Break: leave out the length of an open request without points.
#[test]
fn no_change_is_sent_into_a_long_request() {
    for (lines, nearest) in [(1500, Some(5)), (1501, None)] {
        let long = |n: u64, file: &str| OpenPull {
            lines,
            ..open(n, file)
        };
        let crowding = Crowding::new(vec![long(5, "a.rs"), long(12, "b.rs")]);
        assert_eq!(crowding.judge.nearest(&["a.rs"]), nearest, "{lines}");
    }
}

/// Break: put a change of a workflow into another's request, where its author can't push it.
#[test]
fn a_change_of_a_workflow_goes_in_by_itself() {
    let mut crowding = Crowding::full(vec![
        changes("developer", "oven", &["c.rs", ".github/workflows/ci.yml"]),
        changes("peer", "door", &["d.rs"]),
    ]);
    crowding.told();
    assert_eq!(crowding.groups(), [into("oven", None), into("door", None)]);
}

/// Breaks: send a small change into a request of more points; or say that each merges within minutes where one is large.
#[test]
fn no_change_is_sent_into_a_large_request() {
    let crowding = Crowding::new(vec![open(5, "a.rs"), open(12, "b.rs")]);
    let is_for = |n: u64, row: &str| {
        let row = PrRow {
            url: open(n, "").pr.into(),
            row: row.to_owned(),
            beside: Vec::new(),
        };
        crowding
            .desk
            .tasks
            .append(TASK, &session(LEAD), row.into(), None)
            .expect("the row");
    };
    let plan = "| task | owner | points | state |\n|---|---|---|---|\n| Door: it opens | a | 13 | open |\n\
                | Oven: it bakes | b | 5 | open |\n";
    fs::write(crowding.desk.tasks.root().join(TASK).join("plan.md"), plan)
        .expect("a plan");
    is_for(5, "Door");
    assert_eq!(crowding.judge.nearest(&["a.rs"]), Some(12));
    is_for(12, "Door");
    let why = crowding
        .judge
        .refused(None, &["a.rs"], "")
        .expect("no place");
    assert!(
        why.contains("with it one request would have more than 8 points"),
        "{why}"
    );
}

/// Breaks: send a change of a workflow into another request, or one more into a request that has three.
#[test]
fn no_change_is_sent_into_a_request_that_it_does_not_go_with() {
    let of_two = |n: u64, file: &str| OpenPull {
        body: "Why it is.\n\n**Joined**\n\n- One\n- Two\n".to_owned(),
        ..open(n, file)
    };
    let why = |crowding: &Crowding, files: &[&str]| {
        let why = crowding.judge.refused(None, files, "");
        why.expect("both places are taken")
    };
    let crowding = Crowding::new(vec![open(5, "a.rs"), open(12, "b.rs")]);
    let of_workflow = why(&crowding, &["a.rs", ".github/workflows/ci.yml"]);
    assert!(
        of_workflow.contains("Yours changes a workflow")
            && !of_workflow.contains("nearest is"),
        "{of_workflow}"
    );
    let crowding = Crowding::new(vec![of_two(5, "a.rs"), open(12, "b.rs")]);
    assert_eq!(crowding.judge.nearest(&["a.rs"]), Some(12));
    let crowding = Crowding::new(vec![of_two(5, "a.rs"), of_two(12, "b.rs")]);
    let full = why(&crowding, &["a.rs"]);
    assert!(full.contains("more than 3 changes"), "{full}");
}

/// Breaks: read the points of a row anew at each look; or forget them once the row left the plan.
#[test]
fn a_change_in_line_keeps_the_points_of_its_rows() {
    let of = |row: &str, file: &str| Finished {
        rows: rows(row),
        ..changes("peer", &row.to_lowercase(), &[file])
    };
    let mut crowding = Crowding::full(vec![of("Oven", "c.rs"), of("Door", "d.rs")]);
    let path = crowding.desk.tasks.root().join(TASK).join("plan.md");
    let oven = |points: u8| format!("| Oven: it bakes | a | {points} | open |\n");
    for now in [oven(5), oven(1), String::new()] {
        let plan = format!(
            "| task | owner | points | state |\n|---|---|---|---|\n{now}| Door: it opens | b | 5 | open |\n"
        );
        fs::write(&path, plan).expect("a plan");
        crowding.told();
        assert_eq!(
            crowding.groups(),
            [into("oven", None), into("door", None)],
            "{now}"
        );
    }
}

/// Break: read a line that an older co kept, with one row or none for each change, as one that does not read.
#[test]
fn a_line_that_names_one_row_reads() {
    let mut crowding = Crowding::full(vec![
        Finished {
            rows: rows("Oven"),
            ..changes("developer", "oven", &["c.rs"])
        },
        changes("peer", "door", &["d.rs"]),
    ]);
    let path = crowding.desk.tasks.root().join(PlaceLine::FILE);
    let kept = fs::read_to_string(&path).expect("the line");
    let before: String = kept.split_whitespace().collect();
    let one = format!(r#""rows":[{{"row":"{TASK}/Oven","points":null,"features":[]}}]"#);
    let before = before
        .replace(&one, &format!(r#""row":"{TASK}/Oven""#))
        .replace(r#""rows":[]"#, r#""row":null"#);
    assert!(!before.contains("rows"), "{before}");
    fs::write(&path, before).expect("an older line");
    crowding.has(vec![open(5, "a.rs"), open(12, "b.rs")]);
    let waiting = crowding.judge.0.line.waiting().into_iter();
    let kept: Vec<Vec<Counted>> = waiting.map(|one| one.rows).collect();
    assert_eq!(kept, [rows("Oven"), Vec::new()]);
}

/// Breaks: let a branch into a request that the line lets it not go into; leave out those that are to go in by the line, or
/// count the branch itself among them; or take anybody's word for one of more.
#[test]
fn a_join_asks_what_the_line_asks() {
    let crowding = Crowding::three_in_one();
    let member = "local_developer";
    for (branch, file) in [("door", "d.rs"), ("sign", "e.rs")] {
        assert_eq!(crowding.fits(branch, file), None, "{branch}");
    }
    assert_eq!(
        crowding.fits("roof", "f.rs"),
        None,
        "a draft takes a fourth"
    );
    let said = |member: &str| {
        let ask = FitsAsk {
            because: Some("each build waits for it".to_owned()),
            into: open(12, "").pr,
            lines: Some(1501),
            ..into_nine("roof", "f.rs")
        };
        crowding.fits_by(member, ask)
    };
    assert!(said(member).is_some_and(|why| why.contains("team-lead's word")));
    assert_eq!(said(LEAD), None);

    let into_other = |file: &str, lines: u64| FitsAsk {
        into: open(12, "").pr,
        lines: Some(lines),
        ..into_nine("roof", file)
    };
    assert_eq!(crowding.fits_by(member, into_other("f.rs", 1500)), None);
    let long = crowding
        .fits_by(member, into_other("f.rs", 1501))
        .expect("a long one");
    assert!(long.contains("more than 8 points"), "{long}");
    let workflow = crowding.fits_by(member, into_other(".github/workflows/ci.yml", 1));
    assert!(workflow.is_some_and(|why| why.contains("a workflow")));
}

/// Break: count a change that the request took in a second time, as one that is still to come by the line.
#[test]
fn the_second_of_two_joins_goes_in_after_the_first() {
    let mut crowding = Crowding::three_in_one();
    let took = OpenPull {
        body: "Why it is.\n\n**Joined**\n\n- It opens, from the branch `door`\n"
            .to_owned(),
        commits: ["c", "a"]
            .map(|letter| letter.repeat(40).parse().expect("a commit"))
            .into(),
        files: vec!["c.rs".to_owned(), "d.rs".to_owned()],
        ..drafts(9, "c.rs")
    };
    crowding.has(vec![open(5, "a.rs"), open(12, "b.rs"), took]);
    // The first once more: its request, full with the second, goes on with it.
    for (branch, file) in [("sign", "e.rs"), ("door", "d.rs")] {
        assert_eq!(crowding.fits(branch, file), None, "{branch}");
    }
}

/// Break: let a draft that a team lead has go in by itself take others in.
#[test]
fn a_draft_set_apart_takes_no_other_in() {
    let mut crowding = Crowding::full(vec![waits(Some(URL), "change-9")]);
    crowding.has(vec![open(5, "a.rs"), open(12, "b.rs"), drafts(9, "c.rs")]);
    assert_eq!(crowding.fits("door", "d.rs"), None);
    assert_eq!(crowding.apart("team-lead", "change-9"), Ok(()));
    let why = crowding.fits("door", "d.rs").expect("one set apart");
    assert!(why.contains("goes in by itself"), "{why}");
}

/// Break: leave a request in line with the rows that it named before.
#[test]
fn a_request_in_line_has_the_rows_that_it_names_now() {
    let crowding = Crowding::full(Vec::new());
    let of = |own: Option<&str>, branch: &str, row: &str| {
        crowding.judge.0.line.join(Finished {
            rows: rows(row),
            ..waits(own, branch)
        });
    };
    for row in ["Oven", "Door"] {
        of(Some(URL), "change-9", row);
        of(None, "sign", row);
    }
    let waiting = crowding.judge.0.line.waiting().into_iter();
    let named: Vec<_> = waiting.map(|one| (one.tip.branch, one.rows)).collect();
    assert_eq!(
        named,
        [
            ("change-9".to_owned(), rows("Door")),
            ("sign".to_owned(), rows("Oven"))
        ]
    );
}

/// Breaks: have the refusal, a join of the change or a join into its request read its points anew, so that one says no where
/// another lets it in.
#[test]
fn a_change_in_line_is_asked_about_with_the_points_that_it_kept() {
    let mut crowding = Crowding::full(vec![Finished {
        rows: of_five("Oven"),
        ..waits(Some(URL), "change-9")
    }]);
    crowding.has(vec![open(5, "a.rs"), open(12, "b.rs"), drafts(9, "c.rs")]);
    let is_for = PrRow {
        url: pull(URL).into(),
        row: "Oven".to_owned(),
        beside: Vec::new(),
    };
    let tasks = &crowding.desk.tasks;
    tasks
        .append(TASK, &session(LEAD), is_for.into(), None)
        .expect("the row");
    let plan = "| task | owner | points | state |\n|---|---|---|---|\n| Oven: it bakes | a | 13 | open |\n";
    fs::write(tasks.root().join(TASK).join("plan.md"), plan).expect("a plan");

    assert_eq!(crowding.fits("door", "d.rs"), None, "into its request");
    let ask = FitsAsk {
        into: open(5, "").pr,
        own: Some(pull(URL)),
        rows: vec![rows("Oven").remove(0).row],
        ..into_nine("change-9", "c.rs")
    };
    let own = crowding.fits_by("local_developer", ask);
    assert_eq!(own, None, "its own join");
    let (judge, tip) = (&crowding.judge, tip("change-9", "a"));
    let why = judge.refused_at(Some(URL), &["c.rs"], "", tip);
    let why = why.expect("no place");
    assert!(why.contains("nearest is"), "{why}");
}

/// Break: read the points of a change in line anew where it has no request yet, so that none of the drafts takes in what a
/// join lets in.
#[test]
fn a_fourth_draft_from_the_line_goes_by_the_points_that_it_kept() {
    let crowding = Crowding::new(vec![
        drafts(3, "a.rs"),
        drafts(4, "b.rs"),
        drafts(12, "c.rs"),
    ]);
    crowding.judge.0.line.join(Finished {
        rows: of_five("Oven"),
        ..changes("developer", "oven", &["d.rs"])
    });
    crowding.takes("Oven");
    let plan = "| task | owner | points | state |\n|---|---|---|---|\n\
                | Oven: it bakes | dry-developer (took; was free (developer)) | 13 | open |\n";
    let folder = crowding.desk.tasks.root().join(TASK);
    fs::write(folder.join("plan.md"), plan).expect("a plan");
    let why = crowding.judge.drafted(&["d.rs"], "").expect("a fourth");
    assert!(why.contains("`co pr join "), "{why}");
}

/// Breaks: count a request that its author made a draft again as open; let it take the next place before its author asks; or
/// forget it at a push.
#[test]
fn a_request_made_a_draft_again_gives_its_place_to_the_next() {
    let ready = OpenPull {
        commits: vec!["b".repeat(40).parse().expect("a commit")],
        ..open(12, "b.rs")
    };
    let mut crowding = Crowding::new(vec![open(5, "a.rs"), ready.clone()]);
    crowding
        .judge
        .0
        .line
        .join(changes("peer", "door", &["d.rs"]));
    assert_eq!(crowding.told(), []);
    let draft = OpenPull {
        draft: true,
        ..ready
    };
    crowding.shows(vec![open(5, "a.rs"), draft]);
    let told = crowding.told();
    assert!(
        told.len() == 1 && told[0].0 == "local_peer" && told[0].1.contains("is free"),
        "{told:?}"
    );
    crowding.pushes("change-12");
    crowding
        .judge
        .0
        .line
        .join(changes("peer", "sign", &["b.rs"]));
    crowding.judge.0.line.join(waits(None, "change-12"));
    assert_eq!(crowding.in_line(), ["change-12", "sign"]);
}

/// Break: take each draft that GitHub shows again for one made a draft again, and it goes to the end of the line, or loses
/// its place, at every look.
#[test]
fn a_draft_that_github_shows_again_stands_where_it_stood() {
    let draft = OpenPull {
        draft: true,
        commits: vec!["b".repeat(40).parse().expect("a commit")],
        ..open(9, "c.rs")
    };
    let full = || vec![open(5, "a.rs"), open(12, "b.rs"), draft.clone()];
    let mut crowding = Crowding::new(full());
    let line = &crowding.judge.0.line;
    line.join(waits(Some(URL), "change-9"));
    // It changes a file of the draft's, so the two never go into one request.
    line.join(changes("peer", "sign", &["c.rs"]));
    for _ in 0..2 {
        crowding.shows(full());
        assert_eq!(crowding.told(), [], "no place is free");
        assert_eq!(crowding.in_line(), ["change-9", "sign"]);
    }

    let free = || vec![open(5, "a.rs"), draft.clone()];
    crowding.shows(free());
    let told = crowding.told();
    assert!(
        told.len() == 1 && told[0].1.contains(&format!("`gh pr ready {URL}`")),
        "{told:?}"
    );
    for _ in 0..2 {
        crowding.shows(free());
        assert_eq!(crowding.told(), [], "the place is still that draft's");
        assert_eq!(crowding.in_line(), ["sign"], "the other waits still");
    }
}
/// Break: leave the drafts that waited before their files were kept to go in one by one.
#[test]
fn a_draft_in_line_goes_with_others_by_the_files_that_github_shows() {
    let mut crowding = Crowding::full(vec![
        waits(None, "change-9"),
        changes("peer", "door", &["d.rs"]),
    ]);
    let draft = OpenPull {
        draft: true,
        ..open(9, "c.rs")
    };
    crowding.has(vec![open(5, "a.rs"), open(12, "b.rs"), draft.clone()]);
    let told = crowding.told();
    let command = format!("`co pr join {}`", draft.pr);
    assert!(
        told.iter().any(|(_, text)| text.contains(&command)),
        "{told:?}"
    );
    assert_eq!(
        crowding.groups(),
        [
            into("change-9", Some("change-9")),
            into("door", Some("change-9"))
        ]
    );
}

/// Break: count a draft that waits for its build among those before a change that is put first.
#[test]
fn a_change_put_first_counts_no_draft_that_waits_for_its_build() {
    let crowding = Crowding::drafted(&[open(5, "a.rs"), open(12, "b.rs")]);
    assert!(crowding.asks_ready(true).is_some());
    crowding.judge.0.line.join(waits(None, "door"));
    assert_eq!(crowding.puts_first("change-9"), Ok(0));
    assert_eq!(crowding.puts_first("door"), Ok(0));
    assert_eq!(crowding.in_line(), ["change-9", "door"]);
}

/// Break: put a change first that goes in by the request of another, and leave that request where it stands.
#[test]
fn a_change_put_first_brings_the_request_that_it_goes_into() {
    let mut crowding = Crowding::full(vec![
        changes("peer", "late", &["c.rs", "d.rs"]),
        changes("developer", "oven", &["c.rs"]),
        changes("peer", "door", &["d.rs"]),
    ]);
    crowding.told();
    assert_eq!(crowding.puts_first("door"), Ok(0));
    assert_eq!(crowding.in_line(), ["oven", "late", "door"]);
}

/// Breaks: let any member keep a change apart; let the group stand once a team lead ends it, or once its opener is gone; or
/// say nothing of that to whoever went with it.
#[test]
fn a_change_goes_in_by_itself_by_a_team_lead_s_word_alone() {
    let mut crowding = Crowding::full(vec![
        changes("developer", "oven", &["c.rs"]),
        changes("peer", "door", &["d.rs"]),
    ]);
    crowding.told();
    let refused = crowding.apart("developer", "oven").expect_err("no lead");
    assert!(refused.contains("team-lead's word"), "{refused}");
    assert_eq!(crowding.apart("team-lead", "oven"), Ok(()));
    let told = crowding.told();
    assert!(
        told.len() == 1
            && told[0].0 == "local_peer"
            && told[0].1.contains("waits by itself again"),
        "{told:?}"
    );
    assert_eq!(crowding.groups(), [into("oven", None), into("door", None)]);
    // It holds through a push, and when its author asks again.
    let pushed = |branch: &str| GitHubEvent {
        branch: Some(branch.to_owned()),
        head: Some("c".repeat(40).parse::<Sha>().expect("a commit")),
        ..event(Kind::Push, None)
    };
    crowding.judge.0.line.hear(&pushed("oven"));
    crowding
        .judge
        .0
        .line
        .join(changes("developer", "oven", &["c.rs"]));
    crowding
        .judge
        .0
        .line
        .join(changes("peer", "sign", &["e.rs"]));
    crowding.told();
    assert_eq!(
        crowding.groups(),
        [
            into("oven", None),
            into("door", Some("door")),
            into("sign", Some("door"))
        ]
    );
    crowding.judge.0.line.hear(&pushed("door"));
    crowding.told();
    assert_eq!(crowding.groups(), [into("oven", None), into("sign", None)]);
}

/// Breaks: take the word of any member; hear no manager; take a branch that no line holds without its repository; let the word go
/// for every branch, or with a restart of the daemon; or name nobody who says it.
#[test]
fn a_branch_kept_apart_opens_its_request_beside_one_of_its_files() {
    for lead in ["team-lead", "manager"] {
        let mut crowding = Crowding::new(vec![drafts(12, "a.rs")]);
        let opens = |crowding: &Crowding| crowding.judge.drafted(&["a.rs"], "");
        let why = opens(&crowding).expect("a draft has its file");
        let how = format!("`co pr apart <your branch> --repo {REPO} --because");
        assert!(why.contains(&how), "{why}");

        let refused = crowding.apart_in(Some(REPO), "developer", "oven");
        assert!(refused.is_err_and(|why| why.contains("team-lead's word")));
        let refused = crowding.apart(lead, "oven");
        assert!(refused.is_err_and(|why| why.contains("name its repository")));
        assert_eq!(opens(&crowding), Some(why.clone()));

        assert_eq!(crowding.apart_in(Some(REPO), lead, "door"), Ok(()));
        assert_eq!(opens(&crowding), Some(why), "the word is of another branch");
        assert_eq!(crowding.apart_in(Some(REPO), lead, "oven"), Ok(()));
        assert_eq!(opens(&crowding), None);
        let ready = |crowding: &Crowding| {
            crowding
                .judge
                .refused_at(None, &["a.rs"], "", tip("oven", "a"))
        };
        assert_eq!(ready(&crowding), None);
        crowding.has(vec![drafts(12, "a.rs")]);
        assert_eq!(opens(&crowding), None, "the daemon started anew");
    }
}

/// Breaks: keep the word once the request is closed, once GitHub tells that it closed, or once the branch is deleted; or end it as
/// the request opens, at a push, or with another one.
#[test]
fn the_word_that_keeps_a_branch_apart_ends_with_its_request_or_branch() {
    let own = OpenPull {
        branch: "oven".to_owned(),
        ..drafts(9, "a.rs")
    };
    let kept = || {
        let crowding = Crowding::new(vec![drafts(12, "a.rs"), own.clone()]);
        assert_eq!(crowding.apart_in(Some(REPO), "team-lead", "oven"), Ok(()));
        crowding
    };
    let opens = |crowding: &Crowding| crowding.judge.drafted(&["a.rs"], "").is_none();

    let mut closed = kept();
    assert!(opens(&closed), "its request is open");
    closed.has(vec![drafts(12, "a.rs")]);
    assert!(!opens(&closed));

    let state = |number| GitHubEvent {
        number: Some(number),
        ..event(Kind::PullRequest, Some(PrChange::State))
    };
    let told = kept();
    assert!(opens(&told));
    told.judge.0.line.hear(&state(12));
    assert!(opens(&told), "another one closed");
    told.judge.0.line.hear(&state(9));
    assert!(!opens(&told));

    let push = |letter: &str| GitHubEvent {
        branch: Some("oven".to_owned()),
        head: Some(letter.repeat(40).parse().expect("a commit")),
        ..event(Kind::Push, None)
    };
    let deleted = kept();
    deleted.judge.0.line.hear(&push("b"));
    assert!(opens(&deleted), "a push");
    deleted.judge.0.line.hear(&push("0"));
    assert!(!opens(&deleted));
}

/// Breaks: ask a branch that is kept apart for a reason of its own before it waits in line, or send it into a draft; put it into one
/// request with others there; or send another change into its request.
#[test]
fn a_branch_kept_apart_waits_by_itself_and_takes_no_other_in() {
    let mut crowding = Crowding::full(vec![changes("peer", "door", &["d.rs"])]);
    crowding.has(vec![open(5, "a.rs"), open(12, "b.rs"), drafts(9, "c.rs")]);
    let asks = |crowding: &Crowding| {
        crowding
            .judge
            .refused_at(None, &["c.rs"], "", tip("oven", "a"))
    };
    let why = asks(&crowding).expect("no place");
    assert!(why.contains("Yours goes into the draft"), "{why}");
    assert_eq!(crowding.in_line(), ["door"]);

    assert_eq!(crowding.apart_in(Some(REPO), "team-lead", "oven"), Ok(()));
    let why = asks(&crowding).expect("no place");
    assert!(
        why.contains("Yours goes in by itself") && why.contains("1 before it"),
        "{why}"
    );
    crowding.told();
    assert_eq!(crowding.groups(), [into("door", None), into("oven", None)]);

    let beside = Crowding::new(vec![drafts(12, "a.rs")]);
    assert!(beside.judge.drafted(&["a.rs"], "").is_some());
    let own = beside.apart_in(Some(REPO), "team-lead", "change-12");
    assert_eq!(own, Ok(()));
    assert_eq!(beside.judge.drafted(&["a.rs"], ""), None);
}

/// Breaks: take a fourth change into a request that took two in; or have it lose its place at the push that brought them.
#[test]
fn a_request_that_took_two_in_takes_no_more() {
    let mut crowding = Crowding::full(vec![changes("developer", "oven", &["c.rs"])]);
    let joined = OpenPull {
        draft: true,
        branch: "oven".to_owned(),
        body: format!(
            "**Joined**\n\n- The door, from the branch `door`\n\n- The sign, from {}\n",
            pr!(15)
        ),
        commits: vec!["a".repeat(40).parse().expect("a commit")],
        ..open(9, "c.rs")
    };
    crowding.has(vec![open(5, "a.rs"), open(12, "b.rs"), joined]);
    crowding
        .judge
        .0
        .line
        .join(changes("peer", "roof", &["f.rs"]));
    crowding.told();
    assert_eq!(crowding.groups(), [into("oven", None), into("roof", None)]);
}

/// Break: count a change that goes into another's request as one that takes a place, and call nobody to the second.
#[test]
fn a_change_that_goes_into_another_takes_no_place() {
    let mut crowding = Crowding::full(vec![
        changes("developer", "oven", &["c.rs"]),
        changes("peer", "door", &["d.rs"]),
        changes("peer", "late", &["c.rs", "d.rs"]),
    ]);
    crowding.told();
    crowding.has(Vec::new());
    let told = crowding.told();
    let called = told.iter().filter(|(_, text)| text.contains("is free for"));
    let called: Vec<&str> = called.map(|(to, _)| to.as_str()).collect();
    assert_eq!(called, ["local_developer", "local_peer"], "{told:?}");
    assert!(
        told.iter().any(|(_, text)| text.contains("`late`")),
        "{told:?}"
    );
}

/// Break: put two together though the plan that may name an order between them does not read.
#[test]
fn two_changes_whose_plan_does_not_read_stay_apart() {
    let mut crowding = Crowding::full(vec![
        Finished {
            rows: rows("Oven"),
            ..changes("developer", "oven", &["c.rs"])
        },
        Finished {
            rows: rows("Door"),
            ..changes("peer", "door", &["d.rs"])
        },
    ]);
    let plan = crowding.desk.tasks.root().join(TASK).join("plan.md");
    fs::write(&plan, "").expect("a plan");
    fs::set_permissions(&plan, fs::Permissions::from_mode(0o000)).expect("it closes");
    crowding.told();
    assert_eq!(crowding.groups(), [into("oven", None), into("door", None)]);
}

/// Break: say nothing to the opener once a change that left its group comes back.
#[test]
fn an_opener_hears_again_of_a_change_that_comes_back() {
    let line = |branch: &str, files: &[&str]| changes("peer", branch, files);
    let mut crowding = Crowding::full(vec![
        changes("developer", "oven", &["c.rs"]),
        line("door", &["d.rs"]),
        line("sign", &["e.rs"]),
    ]);
    let hears = |crowding: &mut Crowding| {
        let told = crowding.told();
        let opens = |(to, text): &(String, String)| {
            to == "local_developer" && text.contains("`door`")
        };
        told.iter().filter(|one| opens(one)).count()
    };
    assert_eq!(hears(&mut crowding), 1);
    crowding.judge.0.line.hear(&GitHubEvent {
        branch: Some("door".to_owned()),
        head: Some("b".repeat(40).parse::<Sha>().expect("a commit")),
        ..event(Kind::Push, None)
    });
    assert_eq!(hears(&mut crowding), 0);
    let back = Finished {
        tip: tip("door", "b").expect("a branch"),
        ..line("door", &["d.rs"])
    };
    crowding.judge.0.line.join(back);
    assert_eq!(hears(&mut crowding), 1);
}

/// Break: hold what mends the red main branch back for the request that it was to go into.
#[test]
fn a_grouped_change_that_mends_the_red_main_branch_goes_by_itself() {
    let mut crowding = Crowding::full(vec![
        changes("peer", "oven", &["c.rs"]),
        changes("developer", "door", &["d.rs"]),
    ]);
    crowding.told();
    let run = "https://github.com/ada/company/actions/runs/7";
    let mends = format!("Mends: {run}");
    let asks = |crowding: &Crowding| {
        let judge = &crowding.judge;
        let why = judge.refused_at(None, &["d.rs"], &mends, tip("door", "a"));
        why.expect("no place")
    };
    let grouped = asks(&crowding);
    assert!(grouped.contains("one request with `oven`"), "{grouped}");
    crowding.reddens(run);
    let why = asks(&crowding);
    assert!(why.contains("makes room"), "{why}");
    crowding.told();
    assert_eq!(crowding.groups(), [into("door", None), into("oven", None)]);
}

/// Breaks: hold the others back for an opener that works on its branch again and has no request; or send the request that
/// others go into to the end of the line.
#[test]
fn an_opener_that_pushes_keeps_its_place_with_its_draft_alone() {
    let line = || {
        vec![
            changes("developer", "oven", &["c.rs"]),
            changes("peer", "door", &["d.rs"]),
            changes("peer", "late", &["c.rs", "d.rs"]),
        ]
    };
    let pushed = GitHubEvent {
        branch: Some("oven".to_owned()),
        head: Some("b".repeat(40).parse::<Sha>().expect("a commit")),
        ..event(Kind::Push, None)
    };
    let mut crowding = Crowding::full(line());
    crowding.told();
    crowding.judge.0.line.hear(&pushed);
    crowding.has(vec![open(5, "a.rs")]);
    let told = crowding.told();
    let is_called = |(to, text): &(String, String)| {
        to == "local_peer" && text.contains("is free for your branch `door`")
    };
    assert!(told.iter().any(is_called), "{told:?}");

    let mut crowding = Crowding::full(line());
    let draft = OpenPull {
        draft: true,
        branch: "oven".to_owned(),
        ..open(9, "c.rs")
    };
    crowding.has(vec![open(5, "a.rs"), open(12, "b.rs"), draft]);
    crowding.told();
    let line = Arc::clone(&crowding.judge.0.line);
    line.hear(&pushed);
    let again = Finished {
        tip: tip("oven", "b").expect("a branch"),
        ..changes("developer", "oven", &["c.rs", "d.rs"])
    };
    assert_eq!(line.join(again), 0);
    assert_eq!(crowding.in_line(), ["oven", "door", "late"]);
}

/// Break: put two drafts together of whose rows, as their links name them, one waits for the other.
#[test]
fn two_drafts_whose_rows_have_an_order_stay_apart() {
    let mut crowding = Crowding::new(vec![open(5, "a.rs"), open(12, "b.rs")]);
    let plan = "| task | owner | after | state |\n|---|---|---|---|\n| Oven: it bakes | a | | open |\n\
                | Door: it opens | b | Oven | open |\n";
    fs::write(crowding.desk.tasks.root().join(TASK).join("plan.md"), plan)
        .expect("a plan");
    let draft = |n: u64, file: &str| OpenPull {
        draft: true,
        ..open(n, file)
    };
    let drafts = [draft(20, "c.rs"), draft(21, "d.rs")];
    for (one, row) in drafts.iter().zip(["Oven", "Door"]) {
        let joined = PrJoined {
            url: one.pr.clone().into(),
            rows: vec![row.to_owned()],
        };
        let tasks = &crowding.desk.tasks;
        tasks
            .append(TASK, &session(LEAD), joined.into(), None)
            .expect("the rows");
    }
    let [oven, door] = drafts;
    crowding.has(vec![open(5, "a.rs"), open(12, "b.rs"), oven, door]);
    for branch in ["change-20", "change-21"] {
        crowding.judge.0.line.join(waits(None, branch));
    }
    crowding.told();
    assert_eq!(
        crowding.groups(),
        [into("change-20", None), into("change-21", None)]
    );
}

/// Breaks: leave a mend of the red main branch at the end of the line; ask nobody to make room, or twice; ask for a change
/// that names no run or another one, or once the branch passes; or count the request that went back to a draft against the mend.
#[test]
fn a_team_lead_makes_room_for_what_mends_the_red_main_branch() {
    let full = || vec![open(5, "a.rs"), open(12, "b.rs")];
    let mut crowding = Crowding::new(full());
    let asks = |crowding: &Crowding, branch: &str, text: &str| {
        crowding
            .judge
            .refused_at(None, &["c.rs"], text, tip(branch, "a"))
    };
    let run = "https://github.com/ada/company/actions/runs/7";
    let mends = format!("Mends: {run}/job/3");
    let passes = asks(&crowding, "sign", &mends).expect("no place");
    assert!(!passes.contains("makes room"), "{passes}");

    let red = crowding.reddens(run);
    let other = format!("Mends: {run}1");
    for (branch, text) in [("door", LAST), ("bell", LAST), ("lamp", &other)] {
        let why = asks(&crowding, branch, text).expect("no place");
        assert!(!why.contains("makes room"), "{text}: {why}");
    }
    let why = asks(&crowding, "oven", &mends).expect("no place");
    assert!(
        why.contains(&red.url)
            && why.contains("makes room")
            && why.contains("0 before it"),
        "{why}"
    );
    assert_eq!(crowding.in_line(), ["oven", "sign", "door", "bell", "lamp"]);

    let told = crowding.told();
    let [(to, text)] = told.as_slice() else {
        panic!("one hears: {told:?}")
    };
    assert!(
        to == LEAD
            && text.contains("`oven`")
            && text.contains(&red.url)
            && text.contains("tell its author"),
        "{to}: {text}"
    );
    assert!(asks(&crowding, "oven", &mends).is_some());
    assert_eq!(crowding.told(), [], "it was asked already");

    let aside = OpenPull {
        draft: true,
        ..open(12, "b.rs")
    };
    crowding.has(vec![open(5, "a.rs"), aside]);
    crowding.reddens(run);
    let told = crowding.told();
    assert!(
        told.len() == 1 && told[0].1.contains("is free for your branch `oven`"),
        "{told:?}"
    );
    assert!(
        asks(&crowding, "sign", LAST).is_some(),
        "the free place is kept for `oven`"
    );
}

/// Break: count a draft whose author heard of a place as one of those that are done and as one that was called.
#[test]
fn a_draft_that_was_called_takes_one_place() {
    let mut crowding = Crowding::new(Vec::new());
    crowding.judge.0.line.join(waits(Some(URL), "change-9"));
    crowding.has(vec![OpenPull {
        draft: true,
        ..open(9, "a.rs")
    }]);
    assert!(
        crowding.told()[0]
            .1
            .contains(&format!("`gh pr ready {URL}`"))
    );
    crowding.judge.0.line.join(waits(None, "oven"));
    let told = crowding.told();
    assert!(told.len() == 1 && told[0].1.contains("`oven`"), "{told:?}");
}

/// Break: count a request that is ready among the open ones and once more in line, where the event of that was lost as the
/// daemon started anew.
#[test]
fn a_ready_request_that_stands_in_line_still_takes_one_place() {
    let draft = OpenPull {
        draft: true,
        ..open(9, "a.rs")
    };
    let mut crowding = Crowding::new(vec![draft, open(5, "c.rs")]);
    let judge = &crowding.judge;
    assert_eq!(
        judge.refused_at(Some(URL), &[], "", tip("change-9", "a")),
        None
    );
    crowding.has(vec![open(9, "a.rs")]);
    assert_eq!(
        crowding.judge.refused(None, &["b.rs"], ""),
        None,
        "one of the two places is free"
    );
    crowding.has(vec![open(9, "a.rs"), open(5, "c.rs")]);
    assert!(crowding.judge.refused(None, &["b.rs"], "").is_some());
}

/// Breaks: count a draft that waits in line as one that has a place, and the one that was called is refused and called again;
/// or tell the author of the other to join another request while it waits.
#[test]
fn a_draft_that_was_called_goes_in_past_another_in_line() {
    let draft = |n, file: &str| OpenPull {
        draft: true,
        ..open(n, file)
    };
    let mut crowding =
        Crowding::new(vec![open(5, "a.rs"), draft(9, "b.rs"), draft(12, "c.rs")]);
    for (own, branch) in [
        (URL, "change-9"),
        (&open(12, "").pr.to_string(), "change-12"),
    ] {
        crowding.judge.0.line.join(waits(Some(own), branch));
    }
    let told = crowding.told();
    assert!(
        told.len() == 1 && told[0].1.contains(&format!("`gh pr ready {URL}`")),
        "{told:?}"
    );

    let asks = |own: Option<&str>, branch: &str| {
        crowding
            .judge
            .refused_at(own, &["d.rs"], LAST, tip(branch, "a"))
    };
    assert_eq!(asks(Some(URL), "change-9"), None);
}

/// Breaks: let a newcomer take the place that is kept for whoever was called, or one that is free before the next look while
/// another waits.
#[test]
fn a_newcomer_goes_behind_those_in_line() {
    let mut crowding = Crowding::new(vec![open(5, "a.rs"), open(12, "b.rs")]);
    let refused = |crowding: &Crowding, branch| {
        crowding
            .judge
            .refused_at(None, &["c.rs"], LAST, tip(branch, "a"))
    };
    assert!(refused(&crowding, "oven").is_some());
    crowding.has(vec![open(5, "a.rs")]);
    let why = refused(&crowding, "door").expect("oven waits longer");
    assert!(why.contains("in line for a place, 1 before it. "), "{why}");

    assert!(crowding.told()[0].1.contains("`oven`"));
    assert!(refused(&crowding, "sign").is_some(), "the place is kept");
    assert_eq!(refused(&crowding, "oven"), None);
}

/// Breaks: take the place from whoever pushes after the call; keep it past its time; or keep the place in line of one that
/// was not called.
#[test]
fn a_push_after_the_call_keeps_the_place_for_its_time() {
    let mut crowding = Crowding::new(vec![open(5, "a.rs"), open(12, "b.rs")]);
    let refused = |crowding: &Crowding, branch, letter| {
        crowding
            .judge
            .refused_at(None, &["c.rs"], LAST, tip(branch, letter))
    };
    for branch in ["oven", "door"] {
        assert!(refused(&crowding, branch, "a").is_some());
    }
    crowding.has(vec![open(5, "a.rs")]);
    assert!(crowding.told()[0].1.contains("`oven`"));

    let pushed = |branch: &str| GitHubEvent {
        branch: Some(branch.to_owned()),
        head: Some("b".repeat(40).parse().expect("a commit")),
        ..event(Kind::Push, None)
    };
    crowding.judge.0.line.hear(&pushed("oven"));
    assert!(
        refused(&crowding, "door", "a").is_some(),
        "the place is kept"
    );
    assert_eq!(refused(&crowding, "oven", "b"), None);

    crowding.judge.0.line.hear(&pushed("door"));
    assert_eq!(
        crowding.in_line(),
        Vec::<String>::new(),
        "it was not called"
    );
    crowding.desk.at("2026-12-17T10:20:00Z");
    assert_eq!(crowding.told(), []);
    assert_eq!(refused(&crowding, "sign", "a"), None, "its time is over");
}

/// Breaks: let the place go once its draft is open, which does not count yet, or once that may be made ready, which GitHub
/// shows a moment later; keep it for a draft past its time; or for a request that is ready, which counts itself.
#[test]
fn a_place_stays_with_its_change_until_the_draft_is_ready() {
    let mut crowding = Crowding::new(vec![open(5, "a.rs"), open(12, "b.rs")]);
    let refused = |crowding: &Crowding, own, branch| {
        crowding
            .judge
            .refused_at(own, &["c.rs"], LAST, tip(branch, "a"))
            .is_some()
    };
    assert!(refused(&crowding, None, "change-9") && refused(&crowding, None, "door"));
    crowding.has(vec![open(5, "a.rs")]);
    assert_eq!(crowding.told().len(), 1);
    assert!(!refused(&crowding, None, "change-9"), "its draft opens");

    let draft = OpenPull {
        draft: true,
        ..open(9, "c.rs")
    };
    crowding.has(vec![open(5, "a.rs"), draft]);
    assert_eq!(crowding.told(), [], "the place is not free");
    assert!(refused(&crowding, None, "door"));
    assert!(
        !refused(&crowding, Some(URL), "change-9"),
        "it is made ready"
    );
    assert_eq!(crowding.told(), [], "GitHub shows a draft still");
    assert!(refused(&crowding, None, "door"));

    crowding.has(vec![open(9, "c.rs")]);
    assert!(
        crowding.told()[0].1.contains("`door`"),
        "one place for one request"
    );
}

/// Breaks: let a second change in while GitHub shows the first, which never waited, as a draft still; or keep the place of
/// a request that was ready and then merged.
#[test]
fn one_that_goes_in_at_once_has_its_place_before_github_shows_it() {
    let draft = OpenPull {
        draft: true,
        ..open(9, "c.rs")
    };
    let mut crowding = Crowding::new(vec![open(5, "a.rs"), draft]);
    let refused = |crowding: &Crowding, own, branch| {
        crowding
            .judge
            .refused_at(own, &["c.rs"], LAST, tip(branch, "a"))
            .is_some()
    };
    assert!(!refused(&crowding, Some(URL), "change-9"));
    assert!(refused(&crowding, None, "door"), "both places are taken");

    let ready = GitHubEvent {
        number: Some(9),
        ..event(Kind::PullRequest, Some(PrChange::Ready))
    };
    crowding.judge.0.line.hear(&ready);
    crowding.has(vec![open(5, "a.rs")]);
    assert!(!refused(&crowding, None, "door"), "it merged");
}

/// Break: leave a branch that waited before it had a request without the one that it goes in by: the event that this is
/// ready does not find it, and it counts twice.
#[test]
fn a_branch_that_waited_without_a_request_counts_once_when_that_is_ready() {
    let draft = OpenPull {
        draft: true,
        ..open(9, "c.rs")
    };
    let mut crowding = Crowding::new(vec![open(5, "a.rs"), draft]);
    crowding.judge.0.line.join(waits(None, "change-9"));
    let refused = |crowding: &Crowding, own, branch| {
        crowding
            .judge
            .refused_at(own, &["c.rs"], LAST, tip(branch, "a"))
    };
    assert_eq!(refused(&crowding, Some(URL), "change-9"), None);

    crowding.judge.0.line.hear(&GitHubEvent {
        number: Some(9),
        ..event(Kind::PullRequest, Some(PrChange::Ready))
    });
    crowding.has(vec![open(9, "c.rs")]);
    assert_eq!(
        refused(&crowding, None, "door"),
        None,
        "one of two places is taken"
    );
}

/// Break: keep a row where its author has two that it may be.
#[test]
fn a_change_in_line_keeps_the_one_row_that_it_is_for() {
    let crowding = Crowding::new(vec![open(5, "a.rs"), open(12, "b.rs")]);
    let owner = "dry-developer (took; was free (developer))";
    let plan = format!(
        "| task | owner | after | state |\n|---|---|---|---|\n| Oven: it bakes | {owner} | | open |\n\
         | Door: it opens | {owner} | | open |\n"
    );
    fs::write(crowding.desk.tasks.root().join(TASK).join("plan.md"), plan)
        .expect("a plan");
    let mut kept = Vec::new();
    for (row, branch) in [("Oven", "oven"), ("Door", "door")] {
        crowding.takes(row);
        assert!(
            crowding
                .judge
                .refused_at(None, &["c.rs"], LAST, tip(branch, "a"))
                .is_some()
        );
        let waiting = crowding.judge.0.line.waiting();
        kept.push(waiting.last().expect("one that waits").rows.clone());
    }
    assert_eq!(kept, [rows("Oven"), Vec::new()]);
}

/// Breaks: go on calling a branch whose row the owner cancelled; or let go one of which a row goes on.
#[test]
fn a_branch_of_a_cancelled_row_leaves_the_line() {
    let both = [rows("Oven"), rows("Door")].concat();
    let changes = [
        ("oven", rows("Oven")),
        ("door", rows("Door")),
        ("both", both),
    ];
    let changes = changes.map(|(branch, rows)| Finished {
        rows,
        ..waits(None, branch)
    });
    let mut crowding = Crowding::full(changes.into());
    let cancelled = RowCancelled {
        row: "Oven".to_owned(),
        state: Some("open".to_owned()),
        word: "W-0001".parse().expect("a word"),
    };
    crowding
        .desk
        .tasks
        .append(TASK, &session(LEAD), cancelled.into(), None)
        .expect("the word");
    crowding.told();
    assert_eq!(crowding.in_line(), ["door", "both"]);
}

/// Breaks: let any member put a change first; put it before what mends the red main branch, or before one that was called;
/// lose its place where its author asks again; keep the reason from those it goes past; or take one that nobody can read or
/// keep.
#[test]
fn a_team_lead_puts_a_change_first_in_line() {
    let mut crowding = Crowding::new(vec![open(5, "a.rs"), open(12, "b.rs")]);
    let other = |branch: &str| Finished {
        member: "local_peer".to_owned(),
        name: "dry-peer".to_owned(),
        ..waits(None, branch)
    };
    for one in [waits(None, "oven"), other("door"), waits(None, "sign")] {
        crowding.judge.0.line.join(one);
    }
    let says = |crowding: &Crowding, key: &str, branch: &str, because: &str| {
        let member = format!("local_{key}");
        let asking = Asking {
            name: format!("dry-{key}").parse().expect("a name"),
            member: member.parse().expect("a member"),
            session: member.parse().expect("a session"),
        };
        let put = PutFirst {
            branch: branch.to_owned(),
            repo: None,
            because: because.to_owned(),
        };
        Answer::<FirstRoute>::answer(&crowding.judge.0, &asking, put)
            .map_err(|why| why.to_string())
    };
    let first = |crowding: &Crowding, key: &str, branch: &str| {
        says(crowding, key, branch, "each build waits for it.")
    };
    let refused = first(&crowding, "developer", "sign").expect_err("no lead");
    assert!(refused.contains("team-lead's word"), "{refused}");
    let unknown = first(&crowding, "team-lead", "roof").expect_err("not in line");
    assert!(
        unknown.contains("Those that wait: oven, door, sign"),
        "{unknown}"
    );
    for (because, why) in [
        (" ", "says why"),
        ("each build\nwaits", "one line"),
        ("ghp_planted opens it", "a credential"),
    ] {
        let refused =
            says(&crowding, "team-lead", "sign", because).expect_err("no reason to keep");
        assert!(refused.contains(why), "{refused}");
    }
    assert_eq!(crowding.in_line(), ["oven", "door", "sign"]);
    assert_eq!(first(&crowding, "team-lead", "sign"), Ok(0));
    assert_eq!(crowding.in_line(), ["sign", "oven", "door"]);

    assert_eq!(crowding.told(), []);
    let why = crowding
        .judge
        .refused_at(None, &["c.rs"], LAST, tip("roof", "a"));
    let why = why.expect("both places are taken");
    assert!(
        why.contains(
            "3 before it (`sign` goes first, by dry-team-lead: each build waits for it.)"
        ),
        "{why}"
    );
    crowding.judge.0.line.join(waits(None, "sign"));
    crowding.judge.0.line.join(Finished {
        mends: Some("https://github.com/acme/r/actions/runs/1".to_owned()),
        ..waits(None, "mend")
    });
    assert_eq!(crowding.in_line(), ["mend", "sign", "oven", "door", "roof"]);

    crowding.judge.0.line.join(Finished {
        repo: HIDDEN.parse().expect("a repository"),
        ..waits(None, "door")
    });
    let several = first(&crowding, "team-lead", "door").expect_err("in two lines");
    assert!(
        several.contains(&format!("{REPO} and {HIDDEN}: name one")),
        "{several}"
    );
}

/// Breaks: count what waits behind it, what waits elsewhere, what is not built, or what goes into another's request; do not
/// say whose word goes first; or say a place of a request that waits in no line.
#[test]
fn a_request_reads_where_it_waits_in_line() {
    let crowding = Crowding::new(vec![open(5, "a.rs"), open(12, "b.rs")]);
    let place = |number: u32| {
        let pr = pull(&format!("https://github.com/{REPO}/pull/{number}"));
        Answer::<PlaceRoute>::answer(&crowding.judge.0, &asking("local_peer"), pr)
            .expect("an answer")
    };
    crowding.judge.0.line.join(waits(None, "oven"));
    crowding.judge.0.line.join(Finished {
        repo: HIDDEN.parse().expect("a repository"),
        ..waits(None, "roof")
    });
    crowding.judge.0.line.join(Finished {
        together: Some(Together {
            into: "oven".to_owned(),
            heard: Vec::new(),
        }),
        ..waits(None, "tile")
    });
    crowding.judge.0.line.join(Finished {
        unbuilt: true,
        ..waits(None, "wall")
    });
    crowding.judge.0.line.join(waits(Some(URL), "door"));
    crowding.judge.0.line.join(waits(None, "sign"));
    let number = pull(URL).number.try_into().expect("a number");
    assert_eq!(
        place(number).as_deref(),
        Some("it waits in line for a place, 1 before it")
    );
    assert_eq!(place(5), None);
    let put = PutFirst {
        branch: "sign".to_owned(),
        repo: None,
        because: "each build waits for it.".to_owned(),
    };
    let first =
        Answer::<FirstRoute>::answer(&crowding.judge.0, &asking("local_team-lead"), put);
    assert_eq!(first.ok(), Some(0));
    assert_eq!(
        place(number).as_deref(),
        Some(
            "it waits in line for a place, 2 before it (`sign` goes first, by dry-team-lead: each build waits for it.)"
        )
    );
}

/// Breaks: let the word of a team lead go at a push; let the branch hold a place while its author works on it; or keep the
/// word past its time.
#[test]
fn a_push_keeps_the_word_that_put_a_branch_first() {
    let mut crowding = Crowding::new(vec![open(5, "a.rs"), open(12, "b.rs")]);
    for (own, branch) in [(Some(URL), "oven"), (None, "door"), (None, "sign")] {
        crowding.judge.0.line.join(waits(own, branch));
    }
    let first = First {
        by: "dry-team-lead".to_owned(),
        because: "each build waits for it.".to_owned(),
    };
    crowding.judge.0.line.join(Finished {
        first: Some(first),
        ..waits(None, "roof")
    });
    let push = |letter: &str| GitHubEvent {
        branch: Some("roof".to_owned()),
        head: Some(letter.repeat(40).parse().expect("a commit")),
        ..event(Kind::Push, None)
    };
    assert_eq!(crowding.in_line(), ["roof", "oven", "door", "sign"]);
    crowding.judge.0.line.hear(&push("b"));
    assert_eq!(crowding.in_line(), ["oven", "door", "sign"]);
    let draft = OpenPull {
        draft: true,
        ..open(9, "c.rs")
    };
    crowding.has(vec![open(5, "a.rs"), draft]);
    let told = crowding.told();
    assert!(told.len() == 1 && told[0].1.contains(URL), "{told:?}");

    crowding.has(vec![open(5, "a.rs"), open(9, "c.rs")]);
    crowding.judge.0.line.hear(&GitHubEvent {
        number: Some(9),
        ..event(Kind::PullRequest, Some(PrChange::Ready))
    });
    let asks = |crowding: &Crowding, letter| {
        crowding
            .judge
            .refused_at(None, &["c.rs"], LAST, tip("roof", letter))
    };
    let why = asks(&crowding, "b").expect("both places are taken");
    assert!(why.contains("0 before it"), "{why}");
    assert_eq!(crowding.in_line(), ["roof", "door", "sign"]);

    crowding.judge.0.line.hear(&push("c"));
    crowding.desk.at("2026-12-18T10:20:00Z");
    assert_eq!(crowding.told(), []);
    let why = asks(&crowding, "c").expect("both places are taken");
    assert!(why.contains("2 before it"), "{why}");
}

/// Breaks: keep the place of a branch that is deleted; or wait with the next one until the duty looks by itself.
#[test]
fn a_deleted_branch_gives_its_place_to_the_next() {
    let mut crowding = Crowding::new(vec![open(5, "a.rs"), open(12, "b.rs")]);
    crowding.judge.0.line.join(waits(None, "oven"));
    crowding.judge.0.line.join(waits(None, "door"));
    crowding.has(vec![open(5, "a.rs")]);
    assert!(crowding.told()[0].1.contains("`oven`"));
    let mut bell = crowding.duty.news().expect("news").expect("a bell");

    crowding.judge.0.line.hear(&GitHubEvent {
        branch: Some("oven".to_owned()),
        head: Some("0".repeat(40).parse().expect("no commit")),
        ..event(Kind::Push, None)
    });

    bell.wait().expect("the look");
    let told = crowding.told();
    assert!(told.len() == 1 && told[0].1.contains("`door`"), "{told:?}");
}

/// Break: leave the mark of the push on a branch whose author has a place, and the next who asks gets it too.
#[test]
fn a_push_before_the_draft_opens_keeps_its_place() {
    let mut crowding = Crowding::new(vec![open(5, "a.rs"), open(12, "b.rs")]);
    crowding.judge.0.line.join(waits(None, "door"));
    crowding.judge.0.line.join(Finished {
        first: Some(First {
            by: "dry-team-lead".to_owned(),
            because: "each build waits for it.".to_owned(),
        }),
        ..waits(None, "sign")
    });
    crowding.judge.0.line.hear(&GitHubEvent {
        branch: Some("sign".to_owned()),
        head: Some("b".repeat(40).parse().expect("a commit")),
        ..event(Kind::Push, None)
    });

    crowding.has(vec![open(5, "a.rs")]);
    let refused = |branch, letter| {
        crowding
            .judge
            .refused_at(None, &["c.rs"], LAST, tip(branch, letter))
    };
    assert_eq!(refused("sign", "b"), None);
    assert!(
        refused("door", "a").is_some(),
        "the place is kept for the draft"
    );
}

/// Break: ring for each event, though nobody waits there; or for a check that ended.
#[test]
fn a_request_that_closes_brings_a_look_where_somebody_waits() {
    let crowding = Crowding::new(vec![open(5, "a.rs"), open(12, "b.rs")]);
    let mut bell = crowding.duty.news().expect("news").expect("a bell");
    let line = Arc::clone(&crowding.judge.0.line);
    let closed = event(Kind::PullRequest, Some(PrChange::State));
    line.hear(&closed);
    assert!(
        crowding
            .judge
            .refused_at(None, &["c.rs"], LAST, tip("oven", "a"))
            .is_some()
    );
    line.hear(&event(Kind::CheckRun, None));
    line.hear(&closed);
    bell.wait().expect("the look");
    drop((crowding, line));
    assert!(bell.wait().is_err(), "it rang once");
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
    assert_eq!(
        crowding.judge.refused(Some(URL), &[], ""),
        None,
        "one other is ready"
    );
}

/// Breaks, one for each line: go by folders before files; pass over the folders; name one that is ready before a draft; or
/// name one that goes in by itself.
#[test]
fn the_nearest_shares_files_then_folders_and_takes_others_in() {
    let mine = ["net/a.rs", "disk/b.rs"];
    let nearest =
        |requests: &[OpenPull]| Crowding::new(requests.to_vec()).judge.nearest(&mine);
    let folders = OpenPull {
        files: vec!["net/x.rs".to_owned(), "disk/x.rs".to_owned()],
        ..open(5, "")
    };
    let (file, none) = (open(12, "net/a.rs"), open(4, "elsewhere.rs"));
    assert_eq!(
        nearest(&[folders.clone(), file.clone(), none.clone()]),
        Some(12)
    );
    assert_eq!(nearest(&[none.clone(), folders]), Some(5));
    let draft = OpenPull {
        draft: true,
        ..open(3, "net/a.rs")
    };
    let all = Crowding::new(vec![draft, file.clone(), none.clone()]);
    assert_eq!(
        all.judge.sends("oven", &mine, false),
        Some(3),
        "a draft first"
    );
    let alone = OpenPull {
        branch: "version-0.12.0".to_owned(),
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

/// The checks of a head whose one test `stands`.
fn tests(state: RollupState, stands: CheckStands) -> Ci {
    let check = HeadCheck {
        name: "tests".to_owned(),
        stands,
    };
    Ci {
        checks: vec![check],
        ..ci_at(HEAD, Some(state), "", "main")
    }
}

/// Tests take eight minutes here, as those of request 4 did, which goes in by itself. Breaks: name the one whose tests are more
/// than half done, or not the one of the others whose tests are the least done; hold one back whose tests failed, which its
/// author pushes to; send a change to one that merges within minutes where no other is open; or say nothing of the place.
#[test]
fn a_request_whose_tests_are_half_done_takes_no_other_in() {
    let at = |time: &str| -> Option<At> {
        Some(format!("2026-12-17T{time}+00:00").parse().expect("a time"))
    };
    let since = |time| tests(RollupState::Pending, CheckStands::Runs(at(time)));
    let ended = |state, outcome| {
        let stands = CheckStands::Ended {
            outcome: Some(outcome),
            started: at("09:00:00"),
            ended: at("09:08:00"),
        };
        tests(state, stands)
    };
    let alone = OpenPull {
        branch: "version-0.12.0".to_owned(),
        ..open(4, "a.rs")
    };
    let requests = [alone, open(5, "a.rs"), open(12, "elsewhere.rs")];
    let judge = |fifth: Ci, twelfth: Ci| {
        let mut crowding = Crowding::new(requests.to_vec());
        let mut github = Crowding::github(requests.to_vec());
        let passed = ended(RollupState::Success, Outcome::Passed);
        for (n, ci) in [(4, passed), (5, fifth), (12, twelfth)] {
            github.ci.insert(open(n, "").pr.to_string(), ci);
        }
        crowding.judge = Judge::over(
            &crowding.desk,
            Arc::new(github),
            CallBoard::of(Live::default()),
        );
        crowding
    };
    let waits = || tests(RollupState::Pending, CheckStands::Waits(at("09:59:00")));

    let half = judge(since("10:00:00"), since("10:04:00"));
    assert_eq!(half.judge.nearest(&["a.rs"]), Some(12), "five of eight");
    let through = half.judge.through(5).expect("it merges within minutes");
    assert!(through.contains("60 % done"), "{through}");
    assert_eq!(half.judge.through(12), None);

    let less = judge(since("10:02:00"), since("10:04:00"));
    assert_eq!(less.judge.nearest(&["a.rs"]), Some(12), "one of eight");
    let begun = judge(waits(), since("10:02:00"));
    assert_eq!(begun.judge.nearest(&["elsewhere.rs"]), Some(5), "none yet");
    let ahead = judge(since("10:06:00"), since("10:02:00"));
    let named = ahead.judge.nearest(&["elsewhere.rs"]);
    assert_eq!(
        named,
        Some(5),
        "GitHub's clock is ahead: they have only begun"
    );
    let red = judge(
        ended(RollupState::Failure, Outcome::Failed),
        since("10:00:00"),
    );
    assert_eq!(red.judge.nearest(&["a.rs"]), Some(5), "its tests failed");

    let both = judge(since("10:00:00"), since("09:59:00"));
    let why = both
        .judge
        .refused(None, &["a.rs"], "")
        .expect("both are taken");
    assert!(why.contains("a place comes free soon"), "{why}");
    assert!(!why.contains("co pr join"), "{why}");
}

/// Breaks: ask GitHub for the checks though a place is free; or name a request without them where none is.
#[test]
fn the_checks_are_read_only_where_no_place_is_free() {
    for (requests, refused) in [
        (vec![open(5, "a.rs")], false),
        (vec![open(5, "a.rs"), open(12, "b.rs")], true),
    ] {
        let crowding = Crowding::new(requests);
        crowding.github.take_calls();
        let why = crowding.judge.refused(None, &["c.rs"], "");
        assert_eq!(why.is_some(), refused, "{why:?}");
        let calls = crowding.github.take_calls();
        assert_eq!(calls.contains_key("checks"), refused, "{calls:?}");
    }
}

/// Break: tell the author of a request too many to join one whose tests are nearly done, which `co pr join` then refuses.
#[test]
fn the_duty_names_no_request_that_a_join_refuses() {
    let requests = vec![open(12, "a.rs"), open(9, "a.rs"), open(5, "b.rs")];
    let mut crowding = Crowding::new(requests.clone());
    let mut github = Crowding::github(requests);
    let passed = ci_at(HEAD, Some(RollupState::Success), "", "main");
    github.ci.insert(URL.to_owned(), passed);
    crowding.judge = Judge::over(
        &crowding.desk,
        Arc::new(github),
        CallBoard::of(Live::default()),
    );
    crowding.duty = crowding.judge.duty();
    assert!(crowding.judge.through(9).is_some(), "a join is refused");
    let told = crowding.told();
    let [(_, text)] = told.as_slice() else {
        panic!("one author hears: {told:?}")
    };
    assert!(text.contains(&format!("co pr join {OLDEST}")), "{text}");
}

/// Breaks: open one more where none takes another in; name none of what the refusal has to name; or have a member ask
/// themself.
#[test]
fn the_refusal_names_the_request_its_author_and_the_command() {
    let two = OpenPull {
        files: vec!["a.rs".to_owned(), "b.rs".to_owned()],
        ..open(9, "")
    };
    let why = Crowding::new(vec![two.clone(), open(5, "c.rs")])
        .judge
        .refused(None, &["a.rs", "b.rs"], "");
    let says = format!(
        "Refused: {REPO} has 2 open requests, and at most 2 may be. Work with their authors: help one of them to its merge, \
         or put your change into one together with its author.\n\
         - {URL}, yours, is held, or its reviews are not read yet: `co pr state {URL}`. It takes your change in, and changes a.rs and 1 more of \
         your files.\n\
         - {OLDEST}, dry-team-lead's, is held, or its reviews are not read yet: `co pr state {OLDEST}`. It takes your change in, and changes no \
         file of yours.\n\
         To put yours into one, the nearest is {URL} (Change 9), dry-developer's, which changes a.rs and 1 more of your \
         files: `co pr join {URL}`, from the folder of your branch, puts your commits onto its branch.\n\
         What is not finished stays on your branch, without a request. Once it waits in line, it stays by itself only by a team lead's word, `co pr apart <branch> --because \"<why>\"`. One \
         that mends the red main branch names the run, `Mends: <its link>`, and goes first"
    );
    assert_eq!(why, Some(says));
    let others = Crowding::new(vec![open(5, "a.rs"), open(12, "b.rs")]);
    let why = others.judge.refused(None, &["a.rs"], "");
    let first = "ask dry-team-lead first, by `co msg send dry-team-lead --ask --body-file -`: a yes, or why not, comes within \
                 minutes. Then `co pr join";
    assert!(
        why.as_ref().is_some_and(|why| why.contains(first)),
        "{why:?}"
    );
    let alone = |one: OpenPull| OpenPull {
        branch: "version-0.12.0".to_owned(),
        ..one
    };
    let none = Crowding::new(vec![alone(two), alone(open(5, "c.rs"))]);
    let why = none
        .judge
        .refused(None, &["a.rs"], "")
        .expect("two are ready");
    assert!(
        why.contains("None of them takes yours in: each goes in by itself"),
        "{why}"
    );
}

/// Breaks, one for each line: say of one that conflicts, whose reviewer asks for changes or whose check failed that it waits
/// for its checks; ask for the checks of one that is ready at its author's word; send a change into one that has all its
/// reviews; list a draft; or say of one that no duty follows, as one that is held, that it merges next.
#[test]
fn each_open_request_says_what_it_needs() {
    let head: Sha = HEAD.parse().expect("a commit");
    let ready = |n: u64, file: &str| OpenPull {
        commits: vec!["b".repeat(40).parse().expect("a commit"), head.clone()],
        ..open(n, file)
    };
    let requests = vec![
        ready(3, "a.rs"),
        ready(4, "b.rs"),
        ready(5, "c.rs"),
        ready(6, "d.rs"),
        OpenPull {
            draft: true,
            ..ready(12, "e.rs")
        },
        ready(13, "f.rs"),
        ready(14, "g.rs"),
    ];
    let link = |n: u64| open(n, "").pr.to_string();
    let mut crowding = Crowding::new(requests.clone());
    let mut github = Crowding::github(requests);
    for (n, state) in [
        (3, RollupState::Success),
        (4, RollupState::Pending),
        (5, RollupState::Failure),
        (6, RollupState::Success),
        (13, RollupState::Pending),
        (14, RollupState::Success),
    ] {
        let ci = ci_at(HEAD, Some(state), &format!("change-{n}"), "main");
        github.ci.insert(link(n), ci);
        let status = if n == 3 {
            MergeStatus::Dirty
        } else {
            MergeStatus::Blocked
        };
        github.merge_state.insert(link(n), open_state(status));
    }
    crowding.github = Arc::new(github);
    let board = CallBoard::of(Live::default());
    let followed = [
        (4, vec!["dry-peer".to_owned()]),
        (6, Vec::new()),
        (13, Vec::new()),
    ]
    .map(|(n, changes)| {
        let followed = Followed {
            changes,
            ..Followed::default()
        };
        (open(n, "").pr.into(), followed)
    });
    board.show(followed.into(), BTreeMap::new());
    crowding.judge = Judge::over(&crowding.desk, crowding.github.clone(), board);
    crowding.looks();

    let offer =
        "`co msg send dry-team-lead --ask --body-file -`, and push it on the yes.";
    let into = "It takes your change in, and changes";
    let one = |n: u64, says: &str| format!("{}, dry-team-lead's, {says}", link(n));
    assert_eq!(
        crowding.judge.open_ones("local_developer", &["b.rs"]),
        [
            one(
                3,
                &format!("conflicts with `main`. Offer to take `main` in: {offer}")
            ),
            one(
                4,
                &format!(
                    "needs the changes that dry-peer asked for: `co pr state {}`. Offer to make one of them: {offer} {into} b.rs too.",
                    link(4)
                )
            ),
            one(
                5,
                &format!(
                    "has a failed check: `co pr state {}`. Offer to mend it: {offer} {into} no file of yours.",
                    link(5)
                )
            ),
            one(6, "has all it needs and merges next."),
            one(
                13,
                &format!("waits for its checks: `co pr state {}`.", link(13))
            ),
            one(
                14,
                &format!(
                    "is held, or its reviews are not read yet: `co pr state {}`.",
                    link(14)
                )
            ),
        ]
    );
}

/// Breaks: ask GitHub at each question; go on with what it told before once an event came; or judge a draft that is to be
/// ready by it, whose text its author has just changed.
#[test]
fn github_tells_the_open_requests_once_until_an_event_comes() {
    let crowding = Crowding::new(vec![open(5, "a.rs"), open(12, "b.rs")]);
    let told = || crowding.github.open_told.load(Ordering::Relaxed);
    for _ in 0..3 {
        crowding
            .judge
            .refused(None, &["a.rs"], "")
            .expect("two are ready");
    }
    assert_eq!(told(), 1);
    let event = |repo: &str| GitHubEvent {
        repo: repo.parse().expect("a repository"),
        ..event(Kind::PullRequest, None)
    };
    crowding.duty.0.pulls.hear(&event("acme/elsewhere"));
    crowding
        .judge
        .refused(None, &["a.rs"], "")
        .expect("two are ready");
    assert_eq!(told(), 1);
    crowding.duty.0.pulls.hear(&event(REPO));
    crowding
        .judge
        .refused(None, &["a.rs"], "")
        .expect("two are ready");
    assert_eq!(told(), 2);
    crowding
        .judge
        .refused(Some(pr!(77)), &[], "")
        .expect("two are ready");
    assert_eq!(told(), 3);
}

/// Break: read the number of another repository's row, or none where the settings name none.
#[test]
fn a_repository_s_row_says_how_many_may_be_ready() {
    let row = |repo: &str, most: &str| {
        format!(
            "[[main]]\nrepo = \"{repo}\"\nworkflows = {{}}\nrepair = \"30m\"\n{most}\n"
        )
    };
    let rows = MainRow::read(
        &[
            row(
                "acme/shop",
                "most_ready = 9\nmost_drafts = 2\nmost_points = 13\nmost_joined = 5\nmost_lines = 700",
            ),
            row("acme/bank", ""),
        ]
        .concat(),
    )
    .expect("the rows");
    let few = |repo: &str| {
        let Few {
            most,
            most_drafts,
            limits,
        } = Few::of(&rows, &repo.parse().expect("a repository"));
        (
            most,
            most_drafts,
            limits.points,
            limits.changes,
            limits.lines,
        )
    };
    assert_eq!(few("Acme/shop"), (9, 2, 13, 5, 700));
    assert_eq!(few("acme/bank"), (5, 3, 8, 3, 1500));
    assert_eq!(few("acme/elsewhere"), (5, 3, 8, 3, 1500));
}

/// Breaks: tell the author of the oldest; name a younger one to join; leave its author out; tell at each pass; or end the
/// pass at a repository that does not read.
#[test]
fn the_author_of_the_youngest_hears_once_which_older_one_to_join() {
    let mut crowding =
        Crowding::new(vec![open(12, "a.rs"), open(9, "a.rs"), open(5, "b.rs")]);
    let text = format!(
        "**{LEADS} goes into another request:** {REPO} has 3 that are ready, and at most 2 may be.\n- **Nearest:** \
         {URL} (Change 9), dry-developer's, which changes a.rs too.\n- **Join it:** `co pr join {URL}`, from the folder of \
         your branch, puts your commits there, tells its author and closes yours.\n- Does yours merge within minutes, or that \
         one? Then leave it. This comes once."
    );
    assert_eq!(crowding.told(), [(LEAD.to_owned(), text)]);
    assert_eq!(crowding.told(), []);
}

/// Breaks: count a draft; leave one that goes in by itself out of the count, or tell its author to join
/// another.
#[test]
fn only_what_is_done_counts_and_only_what_may_be_joined_is_told() {
    let draft = OpenPull {
        draft: true,
        ..open(12, "a.rs")
    };
    let with = |last: OpenPull| vec![open(5, "b.rs"), open(9, "a.rs"), last];
    let told = |last: OpenPull| Crowding::new(with(last)).told().len();
    assert_eq!(told(draft), 0, "a draft takes no place");
    let alone = OpenPull {
        branch: "version-0.12.0".to_owned(),
        ..open(12, "a.rs")
    };
    assert_eq!(told(alone.clone()), 0, "it goes in by itself");
    let older = OpenPull {
        opened: open(1, "").opened,
        ..alone
    };
    assert_eq!(told(older), 1, "it takes a place");
}

/// Breaks: leave a second mend before all others once the main branch passes; or ask a team lead to make room for it then.
#[test]
fn a_mend_waits_like_any_other_once_the_main_branch_passes() {
    let mut crowding = Crowding::new(vec![open(5, "a.rs"), open(12, "b.rs")]);
    let asks = |crowding: &Crowding, branch: &str, text: &str| {
        crowding
            .judge
            .refused_at(None, &["c.rs"], text, tip(branch, "a"))
    };
    assert!(asks(&crowding, "door", LAST).is_some());
    let run = "https://github.com/ada/company/actions/runs/7";
    let red = crowding.reddens(run);
    let mends = format!("Mends: {run}");
    assert!(
        asks(&crowding, "oven", &mends).is_some_and(|why| why.contains("0 before it"))
    );
    assert_eq!(crowding.in_line(), ["oven", "door"]);

    let passed = WorkflowRun {
        id: 8,
        conclusion: Some(Conclusion::Success),
        ..red
    };
    let runs = &crowding.github.workflow_runs;
    runs.lock()
        .expect("the runs")
        .values_mut()
        .for_each(|runs| runs.push(passed.clone()));
    assert_eq!(crowding.told(), []);
    assert_eq!(crowding.in_line(), ["door", "oven"]);
    crowding.has(vec![open(5, "a.rs")]);
    let told = crowding.told();
    assert!(told.len() == 1 && told[0].1.contains("`door`"), "{told:?}");
}

/// Break: let a mend of the red main branch take the place that another was called for.
#[test]
fn whoever_was_called_keeps_the_place_when_a_mend_comes() {
    let mut crowding = Crowding::new(vec![open(5, "a.rs"), open(12, "b.rs")]);
    let asks = |crowding: &Crowding, branch: &str, text: &str| {
        crowding
            .judge
            .refused_at(None, &["c.rs"], text, tip(branch, "a"))
    };
    assert!(asks(&crowding, "door", LAST).is_some());
    crowding.has(vec![open(5, "a.rs")]);
    let told = crowding.told();
    assert!(
        told.len() == 1 && told[0].1.contains("is free for your branch `door`"),
        "{told:?}"
    );
    let run = "https://github.com/ada/company/actions/runs/7";
    crowding.reddens(run);
    assert!(asks(&crowding, "oven", &format!("Mends: {run}")).is_some());
    assert_eq!(asks(&crowding, "door", LAST), None);
}

/// Break: take each request that was a draft for a while for one still, and its place is given away.
#[test]
fn a_request_that_is_ready_again_counts_as_open() {
    let ready = OpenPull {
        commits: vec!["b".repeat(40).parse().expect("a commit")],
        ..open(12, "b.rs")
    };
    let mut crowding = Crowding::new(vec![open(5, "a.rs"), ready.clone()]);
    assert_eq!(crowding.told(), []);
    let draft = OpenPull {
        draft: true,
        ..ready.clone()
    };
    for shown in [draft, ready] {
        crowding.shows(vec![open(5, "a.rs"), shown]);
        assert_eq!(crowding.told(), []);
    }
    assert!(crowding.judge.refused(None, &["c.rs"], "").is_some());
    assert_eq!(crowding.in_line(), [""; 0]);
}
