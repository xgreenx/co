//! What the lint says of a request's change, and which author hears of it, over a repository whose Rust code lies in a
//! folder of its own.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fs,
    mem,
    ops::Range,
    path::PathBuf,
    slice,
    sync::{
        Arc,
        Mutex,
        atomic::{
            AtomicBool,
            AtomicUsize,
            Ordering,
        },
        mpsc::{
            self,
            Receiver,
            Sender,
        },
    },
    thread,
    time::{
        Duration,
        Instant,
    },
};

use co_callers::{
    Asked,
    Cut as _,
    FenceError,
    Index,
    NOT_KNOWN,
    NoIndex,
    Shelf,
    Why,
};
use co_core::{
    Build,
    ChangeId,
    ChangeName,
    ChangeOpened,
    Done,
    LintsPassed,
    PrState,
    PullRequestRef,
    Refusal,
    Repo,
    RunError,
    Sha,
    System,
    UnreadFiles,
    company::Place,
    daemon::Serves as _,
};
use co_fixtures::{
    github::{
        Batch,
        FakeGitHub,
        Repo as _,
        TRUNK,
    },
    tasks::{
        REPO,
        URL,
        commit_id,
        session,
    },
};
use co_github::{
    Copies,
    FetchLogin,
    Mirrors,
    PullRequest,
    Source,
};
use co_lints::{
    Answers,
    Gap,
    Kept,
    KeptRules,
    KeptSaid,
    Lint,
    LintRules,
    Linted,
    Origin,
    Reader,
    Sides,
};
use co_messages::{
    members::KeptStaff,
    msg::self_merge::Standing,
};
use co_sys::Used;
use co_watch::{
    callersindex::{
        ReviewBase,
        Reviewed,
        UnderReview,
    },
    duty::{
        Duty as _,
        Passed,
        Tell,
    },
    guests::{
        Guests,
        READ,
    },
    lints::{
        BelowServed,
        HeadBuild,
        HeadLooks,
        KeptRuns,
        KeptServed,
        LintAsk,
        Linter,
        Lints,
        LintsServed,
        LintsTold,
        OUTSIDE,
        PushedTo,
        StopsAsk,
        ToDraft,
        Written,
    },
    mergelooks::HearsLints,
    offers::OfferNews,
    openchanges::{
        Here as Computer,
        ReviewName,
    },
    turns::TurnServed,
};
use jiff::Timestamp;

use crate::{
    duties::Desk,
    selfmerge,
};

/// Reads the files in this process, as a process of a [`Reader`] does in its own.
struct Here;

impl Answers for Here {
    fn answer(&self, files: Vec<u8>) -> Result<Done, RunError> {
        let mut stdout = Vec::new();
        Sides::answer(files.as_slice(), &mut stdout).expect("the files read");
        Ok(Done {
            program: "here".to_owned(),
            code: Some(0),
            signal: None,
            stdout,
            stderr: Vec::new(),
        })
    }
}

/// Says that a reader has begun, and reads the files once it is let go, or after so long.
pub(crate) struct Held {
    pub(crate) began: Sender<()>,
    pub(crate) go: Mutex<Receiver<()>>,
    pub(crate) most: Duration,
}

impl Answers for Held {
    fn answer(&self, files: Vec<u8>) -> Result<Done, RunError> {
        self.began.send(()).ok();
        let go = self.go.lock().expect("the word");
        go.recv_timeout(self.most).ok();
        drop(go);
        Here.answer(files)
    }
}

/// Reads the change at once, then runs past its time on the comparison with the repository.
#[derive(Default)]
struct SlowOverTree(AtomicBool);

impl Answers for SlowOverTree {
    fn answer(&self, files: Vec<u8>) -> Result<Done, RunError> {
        if self.0.swap(true, Ordering::SeqCst) {
            return Err(RunError::Timeout {
                program: "slow".to_owned(),
                deadline: Duration::from_secs(30),
            });
        }
        Here.answer(files)
    }
}

/// Reads nothing: whoever asks it has the wrong reader.
struct Nobody;

impl Answers for Nobody {
    fn answer(&self, _: Vec<u8>) -> Result<Done, RunError> {
        Err(RunError::Timeout {
            program: "nobody".to_owned(),
            deadline: Duration::ZERO,
        })
    }
}

/// A repository of the company whose requests nobody has read yet.
const UNREAD: &str = "a/unread";

/// The requests under review in the repository, none while they are not known; and the repositories where they never are.
#[derive(Default)]
pub(crate) struct Open(pub(crate) Mutex<Option<Vec<UnderReview>>>, BTreeSet<Repo>);

impl Reviewed for Open {
    fn repositories(&self) -> BTreeSet<Repo> {
        let mut all = self.1.clone();
        all.insert(REPO.parse().expect("a repository"));
        all
    }

    fn under_review(&self, repo: &Repo) -> Option<Vec<UnderReview>> {
        if self.1.contains(repo) {
            return None;
        }
        self.0.lock().expect("the requests").clone()
    }
}

/// Another repository, without an open request.
struct Elsewhere;

impl Reviewed for Elsewhere {
    fn repositories(&self) -> BTreeSet<Repo> {
        ["a/elsewhere".parse().expect("a repository")].into()
    }

    fn under_review(&self, _: &Repo) -> Option<Vec<UnderReview>> {
        Some(Vec::new())
    }
}

/// The staffed task, whose developer wrote PR 9, and the repository of it as GitHub serves it.
pub(crate) struct Case {
    pub(crate) desk: Desk,
    pub(crate) base: Sha,
    pub(crate) open: Arc<Open>,
    told: LintsTold,
    pub(crate) looks: HeadLooks,
    merges: OfferNews,
    turned: Arc<Turned>,
    judged: Arc<Judged>,
    pub(crate) build: Build,
    now: Timestamp,
    /// Whether the system starts a fence.
    pub(crate) fences: bool,
    /// Whether nothing reads outside of it.
    pub(crate) is_closed: bool,
    /// How long a pass begins with heads from outside.
    outside: Duration,
}

/// The requests that were turned back into drafts, by their links.
#[derive(Default)]
pub(crate) struct Turned {
    links: Mutex<Vec<String>>,
    /// Whether GitHub refuses each.
    refuses: AtomicBool,
}

impl ToDraft for Turned {
    fn to_draft(&self, pr: &PullRequestRef) -> Result<(), Refusal> {
        if self.refuses.load(Ordering::Relaxed) {
            return Err(Refusal::new("GitHub does not answer"));
        }
        self.links
            .lock()
            .expect("the requests")
            .push(pr.to_string());
        Ok(())
    }
}

/// How often the lints let a request go or kept it, other than before.
#[derive(Default)]
pub(crate) struct Judged(AtomicUsize);

impl HearsLints for Judged {
    fn linted(&self, _: &PullRequestRef) {
        self.0.fetch_add(1, Ordering::Relaxed);
    }
}

/// What a lint finds in an index.
#[derive(Clone, Copy)]
pub(crate) struct Found {
    lint: &'static str,
    pub(crate) file: &'static str,
    line: u32,
    says: &'static str,
}

/// A new function that belongs on a type.
pub(crate) const NEXT: Found = Found {
    lint: "free-function",
    file: "onchain/program/src/next.rs",
    line: 1,
    says: "fn next belongs on Row",
};

impl Case {
    pub(crate) fn new() -> Case {
        let desk = Desk::planned(&[]);
        let unread = UNREAD.parse().expect("a repository");
        let mut case = Case {
            looks: HeadLooks::default(),
            turned: Arc::default(),
            judged: Arc::default(),
            merges: OfferNews::of(Arc::clone(&desk.room)),
            desk,
            base: commit_id("b"),
            open: Arc::new(Open(Mutex::default(), [unread].into())),
            told: LintsTold::default(),
            build: Build::compiled(),
            now: Timestamp::UNIX_EPOCH,
            fences: true,
            is_closed: false,
            outside: Duration::from_secs(60),
        };
        case.build = case.refuses();
        fs::create_dir_all(case.origin()).expect("the repository");
        case.origin().init(TRUNK);
        case.write("onchain/program/src/lib.rs", "pub fn old(row: &Row) {}\n");
        case.write("README.md", "one\n");
        case.base = commit_id(&case.origin().commit_all("start"));
        let base = Case::index(&case.base, &[]);
        case.shelf().keep(&base, None).expect("kept");
        case
    }

    fn root(&self) -> PathBuf {
        self.desk.tasks.root().join("lints")
    }

    pub(crate) fn origin(&self) -> PathBuf {
        self.root().join("origin").join(format!("{REPO}.git"))
    }

    pub(crate) fn write(&self, path: &str, text: &str) {
        let at = self.origin().join(path);
        fs::create_dir_all(at.parent().expect("a parent")).expect("a folder");
        fs::write(at, text).expect("a file");
    }

    /// A commit of `text` in the file at `path`, which is under review from now on.
    pub(crate) fn push(&self, path: &str, text: &str) -> Sha {
        self.write(path, text);
        let head = commit_id(&self.origin().commit_all("a change"));
        *self.open.0.lock().expect("the requests") = Some(vec![UnderReview {
            name: URL.parse().expect("a pull request"),
            head: head.clone(),
            base: ReviewBase::Branch(TRUNK.to_owned()),
            below: None,
            ours: true,
            branch: None,
            draft: false,
            pushed: None,
        }]);
        head
    }

    /// The change `C-0001`, which no request shows, at a commit of `text` in the new file, opened from the base.
    pub(crate) fn opens(&self, text: &str) -> Sha {
        let head = self.push(NEXT.file, text);
        let (repo, change): (Repo, _) =
            (REPO.parse().expect("a repository"), ChangeId::after(0));
        for one in self
            .open
            .0
            .lock()
            .expect("the changes")
            .iter_mut()
            .flatten()
        {
            one.name = ReviewName::Change(repo.clone(), change);
            one.base = ReviewBase::Commit(self.base.clone());
        }
        let opened = ChangeOpened {
            change,
            repo,
            branch: "next".to_owned(),
            base: self.base.clone(),
            head: head.clone(),
        };
        let author = session("local_developer");
        self.desk
            .tasks
            .append("T-0001", &author, opened.into(), None)
            .expect("the change");
        head
    }

    /// One pass, where GitHub does not tell where a request began, and whether it could not read one.
    pub(crate) fn pass_here(&mut self) -> (Vec<Tell>, bool) {
        let silent = FakeGitHub {
            failing: [Batch::Tips].into(),
            ..FakeGitHub::default()
        };
        self.passes_over(silent, Arc::clone(&self.open) as _)
    }

    /// Why the merge of `C-0001` at `head` does not go, which `member` asks for.
    fn merge(&self, head: &Sha, member: &str) -> Option<Gap> {
        let change = ChangeId::after(0).into();
        let member = member.parse().expect("a member");
        let by = (&member, self.now);
        let none = UnreadFiles::default();
        self.looks
            .awaited(&self.turns(), (&change, head), &none, by)
    }

    /// What keeps the ask of a refused merge.
    fn turns(&self) -> TurnServed {
        let place = Place {
            repo: REPO.parse().expect("a repository"),
            checkout: "next".to_owned(),
            main: TRUNK.to_owned(),
        };
        TurnServed {
            state: self.state(),
            reviewed: Arc::clone(&self.open) as _,
            here: Computer {
                places: vec![place],
            },
            writes: Mutex::default(),
        }
    }

    /// Why `C-0001` does not merge at `head`, where `passed` are the files let pass.
    pub(crate) fn stops_change(&self, head: &Sha, passed: &UnreadFiles) -> Option<Gap> {
        self.looks.stops(&ChangeId::after(0).into(), head, passed)
    }

    /// The same of a new function, beside a value that two scripts write, which a lint refuses from now on.
    fn push_twice(&mut self) -> Sha {
        self.build = self.asks().build;
        let refuse = ["value-written-twice", "free-function"]
            .map(|lint| format!("[lint.{lint}]\nmode = \"refuse\"\n"))
            .concat();
        fs::write(self.root().join("build/lints.toml"), refuse).expect("the settings");
        self.write("a.ts", "export const lamp = '#123ABC';\n");
        self.write("b.ts", "export const ink = '#123ABC';\n");
        self.push(NEXT.file, "pub fn next(row: &Row) {}\n")
    }

    fn state(&self) -> PathBuf {
        self.root().join("state")
    }

    pub(crate) fn shelf(&self) -> Shelf {
        Shelf::of(&self.state(), &REPO.parse().expect("a repository"))
    }

    /// The index of `commit`, in which the lints find `finds`.
    pub(crate) fn index(commit: &Sha, finds: &[Found]) -> Index {
        Index::read(Case::written(commit, finds, "null").as_bytes()).expect("an index")
    }

    /// The same as it is written, by a compiler that read `files` alone; `null` where nobody asks.
    fn written(commit: &Sha, finds: &[Found], files: &str) -> String {
        let finds: Vec<String> = finds
            .iter()
            .map(|Found { lint, file, line, says }| {
                format!(r#"{{"file":"{file}","line":{line},"lint":"{lint}","key":"{says}","says":"{says}"}}"#)
            })
            .collect();
        format!(
            r#"{{"commit":"{commit}","items":[],"files":{files},
                "lints":{{"finds":[{}],"copies":[],"uncalled":[]}}}}"#,
            finds.join(",")
        )
    }

    /// Keeps the index of `commit`, whose compiler read the contract `file` and found `places` in it.
    fn keep_contract(&self, commit: &Sha, file: &str, places: &str) {
        let contracts = format!(
            r#""uncalled":[],"contracts":{{"read":["{file}"],"places":[{places}]}}"#
        );
        let index =
            Case::written(commit, &[], "null").replace(r#""uncalled":[]"#, &contracts);
        let index = Index::read(index.as_bytes()).expect("an index");
        let base = Some(&self.base).filter(|base| *base != commit);
        self.shelf().keep(&index, base).expect("kept");
    }

    /// Commits `text` as the contract `file` on the base, both built and nothing found in them.
    fn push_built(&self, file: &str, text: &str) -> Sha {
        let head = self.push(file, text);
        self.keep_contract(&self.base, file, "");
        self.keep_contract(&head, file, "");
        head
    }

    /// Keeps what the build of `head` finds.
    pub(crate) fn built(&self, head: &Sha, finds: &[Found]) {
        let index = Case::index(head, finds);
        let mut shelf = self.shelf();
        let open = self.open.0.lock().expect("the requests").clone();
        if let Some(stranger_s) = open.iter().flatten().find(|one| !one.ours) {
            shelf = shelf.stranger_s(stranger_s.name.number());
        }
        shelf.keep(&index, Some(&self.base)).expect("kept");
    }

    /// Keeps that loops of `head` call 25 packages that nobody knows.
    fn calls_strangers(&self, head: &Sha) {
        let packages = "a b c d e f g h i j k l m n o p q r s t u v w x y".split(' ');
        let calls = packages.map(|says| Found {
            lint: NOT_KNOWN,
            says,
            ..NEXT
        });
        self.built(head, &Vec::from_iter(calls));
    }

    /// Settings by which the lint of free functions refuses, and no other runs.
    fn refuses(&self) -> Build {
        let build = self.root().join("refuses");
        fs::create_dir_all(&build).expect("a folder");
        let modes = Lint::ALL.iter().map(|lint| {
            let mode = match lint.name {
                "free-function" => "refuse",
                _ => "off",
            };
            format!("[lint.{}]\nmode = \"{mode}\"\n", lint.name)
        });
        let modes: String = modes.collect();
        fs::write(build.join("lints.toml"), modes).expect("the settings");
        fs::write(build.join("projects.toml"), "").expect("no project");
        Build::at(build)
    }

    /// Keeps that the tool can't build `head`, nor the commit where its branch began, so the change is not why.
    pub(crate) fn never_builds(&self, head: &Sha) {
        let hindered = NoIndex::Never(Why::Hindered("error: no such crate".to_owned()));
        for commit in [&self.base, head] {
            self.shelf()
                .keep_none(commit, Some(&self.base), hindered.clone())
                .expect("kept");
        }
    }

    /// Has the compiler have read no code of `commit`: `why`. By a fault of that one, or for now, where `later` it may.
    pub(crate) fn lacks_its_code(&self, commit: &Sha, why: &str, later: bool) {
        let part = "The code of the top folder was not read";
        let lacks =
            format!(r#""items":[],"later":{later},"unread":{{"{part}":"{why}"}}"#);
        let index = Case::written(commit, &[], "[]").replacen(r#""items":[]"#, &lacks, 1);
        let index = Index::read(index.as_bytes()).expect("an index");
        self.shelf().keep(&index, None).expect("kept");
    }

    /// The files of its request that the tool keeps from a lint.
    pub(crate) fn unread(&self) -> UnreadFiles {
        let rules = LintRules::of(&self.build).expect("the settings");
        let open = self.looks.unread_by_tool(&rules).expect("a look");
        let [(_, _, files)] = open.as_slice() else {
            panic!("one request: {open:?}")
        };
        files.clone()
    }

    /// The linter with settings by which each lint of the change asks.
    pub(crate) fn asks(&self) -> Linter {
        let build = self.root().join("build");
        fs::create_dir_all(&build).expect("a folder");
        fs::write(build.join("lints.toml"), "").expect("the settings");
        Linter {
            build: Build::at(build),
            ..self.linter()
        }
    }

    /// The fence, where the system starts one.
    fn guests(&self) -> Arc<Guests> {
        let fences = self.fences;
        Arc::new(Guests::by(READ, move |_| match fences {
            true => Ok(Reader(Arc::new(Here))),
            false => Err(FenceError::NoSandbox("inside another".to_owned())),
        }))
    }

    /// Its request was opened by somebody outside the company, or from a fork.
    pub(crate) fn opened_outside(&self) {
        let mut open = self.open.0.lock().expect("the requests");
        for request in open.iter_mut().flatten() {
            request.ours = false;
        }
    }

    fn linter(&self) -> Linter {
        Linter {
            copies: Arc::new(Copies::of(Mirrors {
                folder: self.root().join("copies"),
                source: Source {
                    address: format!("file://{}/", self.root().join("origin").display()),
                    protocol: "file",
                    login: FetchLogin::Nobody,
                    checkouts: Default::default(),
                },
                forks: Arc::default(),
            })),
            reader: match self.is_closed {
                true => Reader(Arc::new(Nobody)),
                false => Reader(Arc::new(Here)),
            },
            guests: self.guests(),
            state: self.state(),
            build: self.build.clone(),
        }
    }

    fn says(&self, head: &Sha) -> Linted {
        self.said_by(&self.linter(), head)
    }

    fn said_by(&self, linter: &Linter, head: &Sha) -> Linted {
        self.said_of((linter, head), Some(URL.parse().expect("a pull request")))
    }

    fn ask(&self, head: &Sha, pr: Option<PullRequestRef>) -> LintAsk {
        LintAsk {
            repo: REPO.parse().expect("a repository"),
            base: self.base.clone(),
            head: head.clone(),
            pr,
        }
    }

    /// The same, asked of the request `pr`; without one the ask names none.
    fn said_of(
        &self,
        (linter, head): (&Linter, &Sha),
        pr: Option<PullRequestRef>,
    ) -> Linted {
        let ask = self.ask(head, pr);
        let served = LintsServed {
            linter: linter.clone(),
            reviewed: Arc::clone(&self.open) as Arc<dyn Reviewed>,
            looks: self.looks.clone(),
        };
        served.serve(ask).expect("the lint reads it")
    }

    /// What it refuses by the settings.
    fn refused(&self, linted: &Linted) -> Option<String> {
        let rules = LintRules::of(&self.build).expect("the settings");
        linted.refused(&rules)
    }

    /// Why its request does not merge by the same settings.
    fn stops(&self, linted: &Linted) -> Option<Gap> {
        let rules = LintRules::of(&self.build).expect("the settings");
        linted.stops(&rules, &UnreadFiles::default())
    }

    pub(crate) fn staff(&self) -> Arc<KeptStaff> {
        Arc::new(KeptStaff::of(Arc::clone(self.desk.store.reading())))
    }

    /// What is kept of the requests of [`REPO`] where another repository alone is watched: nothing keeps them.
    pub(crate) fn looks_elsewhere() -> HeadLooks {
        let mut case = Case::new();
        case.passes(&commit_id("c"), Arc::new(Elsewhere));
        case.looks
    }

    /// The links of those turned back so far.
    fn turned(&self) -> Vec<String> {
        self.turned.links.lock().expect("the requests").clone()
    }

    /// One pass, where GitHub tells the request at `head` and where it left its base; the duty starts anew for it.
    pub(crate) fn pass(&mut self, head: &Sha) -> (Vec<Tell>, bool) {
        let open = Arc::clone(&self.open);
        self.passes(head, open)
    }

    /// One that knows the open requests and comes to read none of them.
    pub(crate) fn pass_unread(&mut self) {
        let open = Arc::clone(&self.open);
        self.passes_over(FakeGitHub::default(), open);
    }

    /// Whether the request is a draft from now on.
    pub(crate) fn drafts(&self, draft: bool) {
        let mut open = self.open.0.lock().expect("the requests");
        for request in open.iter_mut().flatten() {
            request.draft = draft;
        }
    }

    fn passes(&mut self, head: &Sha, reviewed: Arc<dyn Reviewed>) -> (Vec<Tell>, bool) {
        let mut github = FakeGitHub::default();
        github.add(URL, head.as_str(), &[]);
        github.prs.get_mut(URL).expect("the request").base_sha = Some(self.base.clone());
        self.passes_over(github, reviewed)
    }

    fn passes_over(
        &mut self,
        github: FakeGitHub,
        reviewed: Arc<dyn Reviewed>,
    ) -> (Vec<Tell>, bool) {
        let mut duty = self.duty(github, reviewed);
        let tells = duty.pass(&mut self.told, self.now).expect("a pass");
        (tells, duty.again)
    }

    fn duty(&self, github: FakeGitHub, reviewed: Arc<dyn Reviewed>) -> Lints<FakeGitHub> {
        Lints {
            github: Arc::new(github),
            linter: self.linter(),
            reviewed,
            here: Computer { places: Vec::new() },
            room: Arc::clone(&self.desk.room),
            staff: self.staff(),
            looks: self.looks.clone(),
            drafts: Arc::clone(&self.turned) as Arc<dyn ToDraft>,
            merges: self.merges.clone(),
            judged: Arc::clone(&self.judged) as Arc<dyn HearsLints>,
            turns: Arc::new(self.turns()),
            again: false,
            outside: self.outside,
        }
    }
}

/// Breaks: tell what the base has too, or what stands in a file that the change leaves alone; or refuse without the lint's
/// name or the way on where it is wrong.
#[test]
fn a_change_is_told_what_the_build_of_its_head_finds() {
    let case = Case::new();
    let head = case.push(NEXT.file, "pub fn next(row: &Row) {}\n");
    let beside = Found {
        file: "onchain/program/src/lib.rs",
        ..NEXT
    };
    case.built(&head, &[NEXT, beside]);
    let linted = case.says(&head);
    let refused = case.refused(&linted).expect("it is refused");
    let lines: Vec<&str> = refused.lines().collect();
    let [found, wrong] = lines[..] else {
        panic!("one find and the way on: {refused}");
    };
    let named = "- free-function, onchain/program/src/next.rs:1: fn next belongs on Row";
    assert!(found.starts_with(named), "{found}");
    let gripe = "`co gripe \"<the lint>, <file>:<line>: <why>\"`";
    assert!(wrong.contains(gripe), "{wrong}");
    assert!(!linted.has_gaps(), "{linted:?}");
}

/// Breaks: take a head without its build for one that brings nothing; let it wait unheard for the next try of a build that
/// failed, its own or the one of the commit that its branch began from, or for one of that commit that never comes; keep why to itself; or let a head that never
/// compiles wait for ever, or one of a repository that nobody builds.
#[test]
fn a_head_waits_for_its_build_and_tells_why_it_has_none() {
    let case = Case::new();
    let head = case.push(NEXT.file, "pub fn next(row: &Row) {}\n");
    let tells = |said: &str, was_tried: bool| {
        let linted = case.says(&head);
        assert_eq!(linted.looked().next().is_some(), was_tried, "{linted:?}");
        let is_told = match case.stops(&linted) {
            Some(Gap::NotYet(_)) => !was_tried,
            Some(Gap::Tool(_)) => was_tried,
            _ => false,
        };
        assert!(is_told, "{linted:?}");
        let unread = linted.unread().expect("a line");
        assert!(unread.contains(said), "{unread}");
    };
    tells("the head waits for its build", false);
    let not_now = || NoIndex::NotNow {
        why: "the disk is full".to_owned(),
        again: Timestamp::UNIX_EPOCH,
    };
    let base = Some(&case.base);
    let shelf = case.shelf();
    shelf.keep_none(&head, base, not_now()).expect("kept");
    tells(
        "did not look: the disk is full; the next try is at 1970-01-01T00:00:00Z",
        true,
    );
    case.built(&head, &[NEXT]);
    shelf.keep_none(&case.base, None, not_now()).expect("kept");
    tells("the commit where the branch began: the disk is full", true);
    let never = NoIndex::Never(Why::Hindered("error: no `Rail`".to_owned()));
    shelf.keep_none(&case.base, None, never).expect("kept");
    tells("the commit where the branch began: error: no `Rail`", true);
    shelf
        .keep(&Case::index(&case.base, &[]), None)
        .expect("kept");

    let why = Why::Hindered("error: no `Row`, at next.rs:1:19".to_owned());
    shelf
        .keep_none(&head, base, NoIndex::Never(why))
        .expect("kept");
    let linted = case.says(&head);
    assert!(linted.looked().next().is_some(), "{linted:?}");
    assert!(
        matches!(case.stops(&linted), Some(Gap::Author(_))),
        "{linted:?}"
    );
    let unread = linted.unread().expect("a line");
    assert!(unread.contains("no `Row`, at next.rs:1:19"), "{unread}");
    assert_eq!(case.refused(&linted), None);
}

/// Breaks: have a lint that needs no types wait for a compiler that never finishes; or take one that does for having looked.
#[test]
fn a_file_that_was_only_parsed_holds_by_the_lints_that_need_types() {
    let case = Case::new();
    let head = case.push(NEXT.file, "pub fn next(row: &Row) {}\n");
    let deep = Found {
        lint: "nested-too-deep",
        ..NEXT
    };
    let (build, linter) = (case.root().join("build"), case.asks());
    let said = |refuses: &str, finds: &[Found]| {
        let modes = ["free-function", "nested-too-deep"].map(|lint| {
            let mode = if lint == refuses { "refuse" } else { "told" };
            format!("[lint.{lint}]\nmode = \"{mode}\"\n")
        });
        fs::write(build.join("lints.toml"), modes.concat()).expect("the settings");
        let parsed = format!(r#""uncalled":[],"parsed":["{}"]"#, NEXT.file);
        let broken = r#""items":[],"unread":{"The code was not read":"no `Row`, at next.rs:1:19"}"#;
        let index = Case::written(&head, finds, "[]")
            .replace(r#""uncalled":[]"#, &parsed)
            .replace(r#""items":[]"#, broken);
        let index = Index::read(index.as_bytes()).expect("an index");
        case.shelf().keep(&index, Some(&case.base)).expect("kept");
        let linted = case.said_by(&linter, &head);
        let rules = LintRules::of(&linter.build).expect("the settings");
        linted.stops(&rules, &UnreadFiles::default())
    };
    assert_eq!(said("nested-too-deep", &[]), None);
    let refused = said("nested-too-deep", &[deep]);
    let of_the_lint =
        matches!(&refused, Some(Gap::Author(why)) if why.starts_with("the lints refuse"));
    assert!(of_the_lint, "{refused:?}");
    let unread = said("free-function", &[]);
    let of_the_code = matches!(&unread, Some(Gap::Author(why)) if why.contains("no `Row`, at next.rs:1:19"));
    assert!(of_the_code, "{unread:?}");
}

/// Breaks: take a place for new in a file that the index of the base says nothing of, as one that an older version made.
#[test]
fn a_base_whose_files_were_not_parsed_hides_what_stood_there() {
    let mut case = Case::new();
    case.base = case.push(NEXT.file, "pub fn next(row: &Row) {}\n");
    let head = case.push(NEXT.file, "pub fn next(row: &Row) { }\n");
    let deep = Found {
        lint: "nested-too-deep",
        ..NEXT
    };
    let parsed = format!(r#""uncalled":[],"parsed":["{}"]"#, NEXT.file);
    let (shelf, linter) = (case.shelf(), case.asks());
    let is_told = |of_base: &str| {
        let written = [(&case.base, &[][..], of_base), (&head, &[deep], &parsed)];
        for (commit, finds, lints) in written {
            let text =
                Case::written(commit, finds, "[]").replace(r#""uncalled":[]"#, lints);
            let index = Index::read(text.as_bytes()).expect("an index");
            let base = Some(&case.base).filter(|base| *base != commit);
            shelf.keep(&index, base).expect("kept");
        }
        let linted = case.said_by(&linter, &head);
        linted
            .finds
            .iter()
            .any(|find| find.lint.as_str() == deep.lint)
    };
    assert!(!is_told(r#""uncalled":[]"#));
    assert!(is_told(&parsed));
}

/// Breaks: keep the package to itself; name it at each place; name the row of a crate for a script; or
/// name it where the lint is off.
#[test]
fn a_package_that_nobody_knows_is_looked_at_by_hand() {
    let case = Case::new();
    let head = case.push(NEXT.file, "pub fn next(row: &Row) {}\n");
    let calls = |line| Found {
        lint: NOT_KNOWN,
        line,
        says: "`ask` of `gull`",
        ..NEXT
    };
    case.built(&head, &[calls(1), calls(2)]);
    let told = case.said_by(&case.asks(), &head).by_hand();
    let line = format!(
        "- {}:1: a loop calls `ask` of `gull` for each item, and it is not known whether that asks a network or a database; \
         a `[[package]]` row in callers.toml says so\n",
        NEXT.file
    );
    assert_eq!(told, Some(line));
    let page = Found {
        file: "page/board.ts",
        ..calls(1)
    };
    let scripted = case.push(page.file, "export const board = 1;\n");
    case.built(&scripted, &[page]);
    let told = case.said_by(&case.asks(), &scripted).by_hand();
    let told = told.expect("a line");
    assert!(
        told.contains("a `[[module]]` row in callers.toml"),
        "{told}"
    );
    let mut off = case.asks();
    let build = case.root().join("off");
    fs::create_dir_all(&build).expect("a folder");
    let mode = "[lint.ask-in-loop]\nmode = \"off\"\n";
    fs::write(build.join("lints.toml"), mode).expect("the settings");
    off.build = Build::at(build);
    assert_eq!(case.said_by(&off, &head).by_hand(), None);
}

/// Breaks: let a request wait for a build that no pass makes, as one that no task links; or end the wait of a stranger's, or
/// while the requests are not known.
#[test]
fn a_head_that_nobody_builds_does_not_wait() {
    let case = Case::new();
    let head = case.push(NEXT.file, "pub fn next(row: &Row) {}\n");
    let open = || case.open.0.lock().expect("the requests");
    let known = open().clone().expect("the request");
    let stranger_s = UnderReview {
        ours: false,
        ..known[0].clone()
    };
    for (requests, waits) in [
        (Some(known), true),
        (None, true),
        (Some(vec![stranger_s]), true),
        (Some(Vec::new()), false),
    ] {
        *open() = requests.clone();
        let linted = case.says(&head);
        let not_yet = matches!(case.stops(&linted), Some(Gap::NotYet(_)));
        assert_eq!(not_yet, waits, "{requests:?}: {linted:?}");
        let unread = linted.unread().expect("a line");
        assert_eq!(unread.contains("no open task links"), !waits, "{unread}");
    }
}

/// Breaks: say nothing of a changed file that the compiler did not read; name one that is not there or was read; or refuse a
/// place for new in a file that nobody read before the change.
#[test]
fn a_changed_file_that_the_compiler_did_not_read_is_named() {
    let mut case = Case::new();
    let lib = "onchain/program/src/lib.rs";
    case.base = case.push(NEXT.file, "pub fn next(row: &Row) {}\n");
    case.write("onchain/new.rs", "fn new() {}\n");
    case.write(lib, "pub fn old(row: &Row) {}\n\n");
    let head = case.push(NEXT.file, "pub fn next(row: &Row) {}\n\n");
    let keep = |commit: &Sha, finds: &[Found], files: &str| {
        let index = Case::written(commit, finds, files);
        let index = Index::read(index.as_bytes()).expect("an index");
        let base = Some(&case.base);
        case.shelf().keep(&index, base).expect("kept");
    };
    let both = format!(r#"["{lib}","{}"]"#, NEXT.file);
    keep(&case.base, &[], &format!(r#"["{lib}"]"#));
    keep(&head, &[NEXT], &both);
    let linted = case.says(&head);
    assert_eq!(case.refused(&linted), None, "it may have stood there");
    let unread = linted.unread().expect("a line");
    for (file, is_named) in [("onchain/new.rs", true), (NEXT.file, true), (lib, false)] {
        assert_eq!(unread.contains(file), is_named, "{file}: {unread}");
    }
    keep(&case.base, &[], &both);
    let linted = case.says(&head);
    assert!(case.refused(&linted).is_some(), "it is new");
}

/// Breaks: leave a change of scripts alone unread by the compiler; or keep it a draft until its build, though none of its
/// lints refuses.
#[test]
fn a_change_of_scripts_alone_is_told_what_its_build_finds() {
    let case = Case::new();
    let index = |commit: &Sha, places: &str| {
        let scripts = format!(
            r#""uncalled":[],"scripts":{{"read":["page/open.ts"],"places":[{places}]}}"#
        );
        let index =
            Case::written(commit, &[], "null").replace(r#""uncalled":[]"#, &scripts);
        Index::read(index.as_bytes()).expect("an index")
    };
    let shelf = case.shelf();
    shelf.keep(&index(&case.base, ""), None).expect("kept");
    let head = case.push("page/open.ts", "const spare = 1\n");
    let linted = case.said_by(&case.asks(), &head);
    let unused =
        |linted: &Linted| linted.looked().any(|lint| lint.as_str() == "unused-code");
    assert!(!unused(&linted), "{linted:?}");
    let place = r#"{"file":"page/open.ts","line":1,"lint":"unused-code","of":["spare"],"says":"nobody uses `spare`"}"#;
    shelf
        .keep(&index(&head, place), Some(&case.base))
        .expect("kept");
    let linted = case.said_by(&case.asks(), &head);
    assert!(unused(&linted), "{linted:?}");
    let told = linted.to_string();
    assert!(
        told.contains("- page/open.ts:1: nobody uses `spare`"),
        "{told}"
    );
}

/// Breaks: ask about what the request below adds, by the route or by the duty; or ask nothing where that one is a stranger's,
/// is a draft below a ready one, is not held, stands at the same commit, or is an earlier commit of the request itself; read a
/// stranger's text for it outside of the fence; or start a program for each of the open requests.
#[test]
fn what_a_request_below_adds_is_asked_about_there_alone() {
    let text =
        |lines: usize| format!("function page() {{\n{}}}\n", "  go();\n".repeat(lines));
    let mut case = Case::new();
    let build = case.asks().build;
    let modes = Lint::ALL.iter().map(|lint| {
        let mode = match lint.name {
            "growing-function" => "refuse",
            _ => "off",
        };
        format!("[lint.{}]\nmode = \"{mode}\"\n", lint.name)
    });
    fs::write(build.path().join("lints.toml"), modes.collect::<String>())
        .expect("the settings");
    case.build = build;
    case.base = case.push("page.js", &text(195));
    let below = case.push("page.js", &text(215));
    let head = case.push("page.js", &text(218));
    let beyond = case.push("page.js", &text(230));
    // The copy holds a commit beyond the head too, so its text would count.
    assert_eq!(case.says(&beyond).finds.len(), 1, "it was read");
    let other = |number: u64, head: &Sha, ours: bool| {
        let link = URL.replace("/9", &format!("/{number}"));
        let request = UnderReview {
            name: link.parse().expect("a pull request"),
            head: head.clone(),
            base: ReviewBase::Branch(TRUNK.to_owned()),
            branch: None,
            below: None,
            ours,
            draft: false,
            pushed: None,
        };
        assert_eq!(request.name.number(), number);
        request
    };
    let own = other(9, &head, true);
    let draft = |of: UnderReview| UnderReview { draft: true, ..of };
    for (beside, asks) in [
        (vec![other(7, &below, true)], false),
        (vec![other(7, &beyond, true), other(8, &below, true)], false),
        (vec![], true),
        (vec![draft(other(7, &below, true))], true),
        (vec![other(7, &below, false)], true),
        (vec![other(7, &beyond, true)], true),
        (vec![other(7, &head, true)], true),
    ] {
        let open = [slice::from_ref(&own), beside.as_slice()].concat();
        *case.open.0.lock().expect("the requests") = Some(open);
        let finds = case.says(&head).finds;
        assert_eq!(!finds.is_empty(), asks, "{beside:?}: {finds:?}");
        case.looks = HeadLooks::default();
        case.pass(&head);
        let change = own.name.change();
        let stops = case.looks.stops(&change, &head, &UnreadFiles::default());
        assert_eq!(stops.is_some(), asks, "{beside:?}: {stops:?}");
    }
    let stranger_s = [other(9, &head, false), other(7, &below, true)];
    *case.open.0.lock().expect("the requests") = Some(stranger_s.to_vec());
    case.looks = HeadLooks::default();
    case.pass(&head);
    assert_eq!(case.says(&head).finds.len(), 1, "read in the fence alone");
    *case.open.0.lock().expect("the requests") = Some(vec![other(9, &below, true)]);
    assert_eq!(case.says(&head).finds.len(), 1, "it was pushed to since");
    let both = [own, other(7, &below, true)].map(draft);
    *case.open.0.lock().expect("the requests") = Some(both.to_vec());
    assert_eq!(case.says(&head).finds, [], "both are drafts");
    System::tell_ended(Used::ended);
    let programs = |beside: Range<u64>| {
        let mut open = vec![other(9, &head, true)];
        open.extend(beside.map(|number| {
            let lines = 230 + number as usize;
            other(number, &case.push("page.js", &text(lines)), true)
        }));
        *case.open.0.lock().expect("the requests") = Some(open);
        let before = Used::so_far().programs;
        assert_eq!(case.says(&head).finds.len(), 1, "it stands on none");
        Used::so_far().programs - before
    };
    let beside_one = programs(20..21);
    assert!(beside_one > 0, "git was asked on another thread");
    assert_eq!(programs(30..36), beside_one);
}

/// Breaks: ask git about each other open request by itself.
#[test]
fn many_open_requests_cost_a_look_no_more_than_one() {
    let text =
        |lines: usize| format!("function page() {{\n{}}}\n", "  go();\n".repeat(lines));
    let mut case = Case::new();
    case.build = case.asks().build;
    let refuse = "[lint.growing-function]\nmode = \"refuse\"\n";
    fs::write(case.root().join("build/lints.toml"), refuse).expect("the settings");
    case.base = case.push("a.ts", &text(195));
    let heads = [215, 216, 217].map(|lines| case.push("a.ts", &text(lines)));
    let later: Vec<Sha> = (0..20)
        .map(|n| case.push("b.ts", &format!("export const b = {n}\n")))
        .collect();
    let request = |number: usize, head: &Sha| UnderReview {
        name: URL
            .replace("/9", &format!("/{number}"))
            .parse()
            .expect("a pull request"),
        head: head.clone(),
        base: ReviewBase::Branch(TRUNK.to_owned()),
        branch: None,
        below: None,
        ours: true,
        draft: false,
        pushed: None,
    };
    let starts = |head: &Sha, others: &[Sha]| {
        let others = others.iter().enumerate();
        let others = others.map(|(n, other)| request(100 + n, other));
        let open = [request(9, head)].into_iter().chain(others).collect();
        *case.open.0.lock().expect("the requests") = Some(open);
        let before = Used::so_far().programs;
        let finds = case.says(head).finds;
        let spent = Used::so_far().programs - before;
        // Without one of a lint that reads one file at a time, no other request is asked about.
        assert!(
            finds
                .iter()
                .any(|find| find.lint.as_str() == "growing-function"),
            "{finds:?}"
        );
        spent
    };
    System::tell_ended(Used::ended);
    // The first look fetches the repository.
    starts(&heads[0], &later[..1]);
    let one = starts(&heads[1], &later[..1]);
    assert!(one > 0, "the starts are counted");
    assert_eq!(starts(&heads[2], &later), one);
}

/// Breaks: take the last push of the branch itself, or a stranger's request for one below; take a draft for
/// one where a ready request is pushed to; or say none while the open ones are not known.
#[test]
fn a_push_is_told_the_requests_that_its_branch_may_stand_on() {
    let request = |number: u64, branch: &str, ours: bool, draft: bool| UnderReview {
        name: format!("https://github.com/{REPO}/pull/{number}")
            .parse()
            .expect("a pull request"),
        head: commit_id(&number.to_string()),
        base: ReviewBase::Branch(TRUNK.to_owned()),
        below: None,
        ours,
        branch: ours.then(|| branch.to_owned()),
        draft,
        pushed: None,
    };
    let open = Arc::new(Open::default());
    let served = BelowServed(Arc::clone(&open) as Arc<dyn Reviewed>);
    let told = |branches: &[&str]| {
        let refs = branches.iter().map(|one| format!("refs/heads/{one}"));
        let pushed = PushedTo {
            repo: REPO.parse().expect("a repository"),
            refs: refs.collect(),
        };
        served.serve(pushed).expect("an answer")
    };
    assert_eq!(told(&["new"]), None);
    let all = vec![
        request(1, "ready", true, false),
        request(2, "draft", true, true),
        request(3, "strange", false, false),
    ];
    *open.0.lock().expect("the requests") = Some(all);
    let heads = |numbers: &[u64]| {
        let heads = numbers.iter().map(|one| commit_id(&one.to_string()));
        Some(heads.collect::<BTreeSet<Sha>>())
    };
    assert_eq!(told(&["new"]), heads(&[1, 2]));
    assert_eq!(told(&["draft"]), heads(&[1]));
    assert_eq!(told(&["ready"]), heads(&[]));
    assert_eq!(told(&["draft", "ready"]), heads(&[]));
}

/// Breaks: ask for a member's clone where the index of the head holds what the lints find in its contracts; or tell a find
/// of the base too.
#[test]
fn a_change_of_contracts_is_told_what_its_build_finds_without_a_clone() {
    let case = Case::new();
    let place = |line: usize, name: &str| {
        format!(
            r#"{{"file":"src/Gate.sol","line":{line},"lint":"unused-code","of":["{name}"],"says":"nobody uses `{name}`"}}"#
        )
    };
    case.keep_contract(&case.base, "src/Gate.sol", &place(2, "Gate::Old"));
    let text = "contract Gate {\n    error Old();\n    error Spare();\n}\n";
    let head = case.push("src/Gate.sol", text);
    assert!(case.said_by(&case.asks(), &head).has_gaps());
    let places = [place(2, "Gate::Old"), place(3, "Gate::Spare")].join(",");
    case.keep_contract(&head, "src/Gate.sol", &places);
    let linted = case.said_by(&case.asks(), &head);
    assert!(!linted.has_gaps(), "{linted:?}");
    let told = linted.to_string();
    assert!(
        told.contains("- src/Gate.sol:3: nobody uses `Gate::Spare`"),
        "{told}"
    );
    assert!(!told.contains("Gate::Old"), "{told}");
}

/// Break: have a change of a text alone wait for a build.
#[test]
fn a_change_without_code_says_nothing() {
    let case = Case::new();
    let linted = case.says(&case.push("README.md", "fn (\n"));
    assert!(linted.finds.is_empty() && !linted.has_gaps(), "{linted:?}");
}

/// A contract `name` with the lines that each other one has.
pub(crate) fn contract(name: &str) -> String {
    let lines = (0..9).map(|n| format!("    total += price(rows[{n}], {n}) * 2;\n"));
    format!(
        "abstract contract {name} {{ function f() {{\n{}}} }}\n",
        lines.collect::<String>()
    )
}

/// Breaks: hand the lints the changed files alone; run them where nobody is asked; or leave out that they looked, and an answer to them ends.
#[test]
fn a_change_is_compared_with_the_files_that_it_does_not_touch() {
    let mut case = Case::new();
    case.base = case.push("onchain/there.sol", &contract("THERE"));
    let head = case.push_built("onchain/here.sol", &contract("HERE"));
    assert_eq!(case.says(&head).finds, [], "nobody is asked");

    let asks = case.asks();
    let linted = case.said_by(&asks, &head);
    let finds: Vec<String> = linted.finds.iter().map(ToString::to_string).collect();
    let [find] = finds.as_slice() else {
        panic!("one place: {linted:?}")
    };
    assert!(
        find.starts_with("onchain/here.sol:") && find.contains("onchain/there.sol:"),
        "{find}"
    );
    assert!(
        linted.looked().any(|lint| lint.as_str() == "copied-block"),
        "{linted:?}"
    );
}

/// Breaks: ask by the usual number of words where the settings have another one, about what the files' texts show or what an
/// index holds.
#[test]
fn a_copy_shorter_than_the_settings_say_is_asked_of_nobody() {
    let files = ["onchain/here.sol", "src/here.rs"];
    let finds = |settings: &str| -> Vec<&str> {
        let mut case = Case::new();
        case.base = case.push("onchain/there.sol", &contract("THERE"));
        case.push("onchain/here.sol", &contract("HERE"));
        let head = case.push("src/here.rs", "fn here() {}\n");
        let copy = r#""copies":[{"mark":7,"words":90,
            "stands":[{"file":"src/here.rs","line":1},{"file":"src/there.rs","line":1}],
            "blocks":[{"file":"src/here.rs","first":1,"lines":12}]}]"#;
        for (commit, copies) in [(&case.base, r#""copies":[]"#), (&head, copy)] {
            let read = r#"["src/here.rs","src/there.rs"]"#;
            let index =
                Case::written(commit, &[], read).replace(r#""copies":[]"#, copies);
            let index = Index::read(index.as_bytes()).expect("an index");
            let base = Some(&case.base).filter(|base| *base != commit);
            case.shelf().keep(&index, base).expect("kept");
        }
        let linter = case.asks();
        fs::write(case.root().join("build/lints.toml"), settings).expect("the settings");
        let linted = case.said_by(&linter, &head);
        let told = |file: &&str| {
            let mut copies = linted.finds.iter();
            copies.any(|find| find.lint.as_str() == "copied-block" && find.file == **file)
        };
        files.into_iter().filter(told).collect()
    };
    assert_eq!(finds(""), files);
    assert_eq!(finds("[lint.copied-block]\nwords = 400\n"), [""; 0]);
}

/// Breaks: ask about a copy in a file that the default branch calls generated, in a request into another branch too; take the
/// word of the branch that such a one goes into, or of the request itself; leave out why its own word does not count; or have
/// git read what a stranger wrote there.
#[test]
fn a_copy_in_a_file_that_a_program_writes_is_asked_of_nobody() {
    let marks = "onchain/here.sol linguist-generated\n";
    let finds = |marked_by: &str, request: &str| -> Vec<String> {
        let into_default = request == "into the default branch";
        let mut case = Case::new();
        if marked_by == "the default branch" {
            case.write(".gitattributes", marks);
        }
        case.base = case.push("onchain/there.sol", &contract("THERE"));
        let main = case.base.clone();
        if marked_by == "the branch below" {
            case.write(".gitattributes", marks);
        }
        let below = case.push("README.md", "below\n");
        if !into_default {
            case.base = below;
        }
        case.write(".gitattributes", marks);
        let head = case.push_built("onchain/here.sol", &contract("HERE"));
        let git = |args: &[&str]| case.origin().git(args).expect("git");
        git(&["branch", "change", head.as_str()]);
        git(&["reset", "-q", "--hard", main.as_str()]);
        if let Some(open) = &mut *case.open.0.lock().expect("the requests") {
            for own in open {
                own.below = into_default.then(|| "change".to_owned());
            }
        }
        case.build = case.asks().build;
        if request == "from outside" {
            case.opened_outside();
            case.pass(&head);
        }
        let linted = case.says(&head);
        assert!(!linted.has_gaps(), "{linted:?}");
        linted.finds.iter().map(ToString::to_string).collect()
    };
    for request in ["into the default branch", "into another", "from outside"] {
        assert_eq!(finds("the default branch", request), [""; 0]);
        for marked_by in ["the branch below", "the request"] {
            let found = finds(marked_by, request);
            let [find] = found.as_slice() else {
                panic!("one place, marked by {marked_by}: {found:?}")
            };
            assert_eq!(
                find.ends_with("which counts once the default branch says so"),
                request != "from outside",
                "{find}"
            );
        }
    }
}

/// A block that stands in a file whose path has other than ASCII letters, which git quotes in a list of lines. Breaks: read
/// the paths of the repository one a line.
#[test]
fn a_file_whose_path_is_not_ascii_is_compared_with_the_change() {
    let mut case = Case::new();
    case.base = case.push("onchain/café menu.sol", &contract("THERE"));
    let head = case.push("onchain/here.sol", &contract("HERE"));
    let asks = case.asks();
    let linted = case.said_by(&asks, &head);
    let finds: Vec<String> = linted.finds.iter().map(ToString::to_string).collect();
    let [find] = finds.as_slice() else {
        panic!("one place: {linted:?}")
    };
    assert!(find.contains("onchain/café menu.sol:"), "{find}");
}

/// A comparison with the repository that runs past its time is said, and counts as one that looked, as it would at each
/// ask again. Breaks: leave its lints out of those that looked, so that an approve waits for them.
#[test]
fn a_comparison_past_its_time_is_said_and_holds_no_approve() {
    let mut case = Case::new();
    case.base = case.push("onchain/there.sol", "contract There {}\n");
    let head = case.push_built("onchain/here.sol", "contract Here {}\n");
    let slow = Linter {
        reader: Reader(Arc::new(SlowOverTree::default())),
        ..case.asks()
    };
    let linted = case.said_by(&slow, &head);
    let unread = linted.unread().expect("a line");
    assert_eq!(unread.lines().count(), 1, "{unread}");
    assert!(
        unread.contains("the repository was not compared with the change: ")
            && unread.contains("ran past"),
        "{unread}"
    );
    assert!(
        linted.looked().any(|lint| lint.as_str() == "copied-block"),
        "{linted:?}"
    );
}

/// Breaks: read a file of any length; read a whole repository of any size; or leave out without a word what was not read.
#[test]
fn what_is_too_large_is_not_read_and_said() {
    let mut case = Case::new();
    let asks = case.asks();
    let mebibyte = " ".repeat(1024 * 1024 - 1);
    let long = format!("contract Long {{}}\n{mebibyte}");
    let linted = case.said_by(&asks, &case.push("onchain/long.sol", &long));
    assert_eq!(linted.finds, []);
    let said = "- `onchain/long.sol`: it has over 1048576 bytes\n";
    let unread = linted.unread().expect("a line");
    assert!(unread.contains(said), "{unread}");

    for number in 0..64 {
        case.write(&format!("onchain/large/{number}.sol"), &mebibyte);
    }
    case.base = case.push("onchain/large/last.sol", &mebibyte);
    let linted = case.said_by(
        &asks,
        &case.push_built("onchain/Late.sol", "error Late();\n"),
    );
    assert_eq!(linted.finds, []);
    let unread = linted.unread().expect("a line");
    assert!(
        unread.contains("the repository was not compared"),
        "{unread}"
    );
    assert!(linted.looked().next().is_some(), "no approve waits for it");
}

/// Break: leave the old name of a renamed file out.
#[test]
fn a_file_that_is_renamed_adds_nothing() {
    let mut case = Case::new();
    let ink = "const ink = '#123ABC';\n";
    case.push("site/lamp.ts", &ink.replace("ink", "lamp"));
    case.base = case.push("site/old.ts", ink);
    fs::remove_file(case.origin().join("site/old.ts")).expect("it was there");
    let head = case.push("site/rows.ts", ink);
    let linter = case.asks();
    assert_eq!(case.said_by(&linter, &head).finds, []);
    let more = case.push("site/more.ts", &ink.replace("ink", "more"));
    assert_eq!(case.said_by(&linter, &more).finds.len(), 1);
}

/// Breaks: tell of a head at each pass; or tell somebody else than the author.
#[test]
fn the_author_hears_once_of_each_head_that_adds_one() {
    let mut case = Case::new();
    assert_eq!(
        case.pass(&commit_id("c")),
        (Vec::new(), false),
        "no request is known yet"
    );
    let head = case.push("onchain/program/src/next.rs", "pub fn next(row: &Row) {}\n");
    assert_eq!(
        case.pass(&head),
        (Vec::new(), false),
        "it waits for its build"
    );
    case.built(&head, &[NEXT]);
    let (tells, unread) = case.pass(&head);
    let [tell] = tells.as_slice() else {
        panic!("one message: {tells:?}")
    };
    assert!(!unread && !tell.notice);
    assert_eq!(tell.address, "local_developer");
    assert!(
        tell.text
            .contains("onchain/program/src/next.rs:1: fn next belongs on Row"),
        "{}",
        tell.text
    );
    assert_eq!(case.pass(&head), (Vec::new(), false), "the same head");
    assert_eq!(case.turned(), [URL], "it is a draft again");

    let broken = case.push("onchain/program/src/next.rs", "pub fn next(row: Row {}\n");
    let why = Why::Hindered("error: no `)`, at next.rs:1:16".to_owned());
    let shelf = case.shelf();
    shelf
        .keep_none(&broken, Some(&case.base), NoIndex::Never(why))
        .expect("kept");
    let (tells, _) = case.pass(&broken);
    assert!(
        matches!(&tells[..], [tell] if tell.text.contains("no `)`")),
        "{tells:?}"
    );
    assert_eq!(case.pass(&broken).0, [], "read again, and told once");
    let mended = case.push(
        "onchain/program/src/next.rs",
        "impl Row { pub fn next(&self) {} }\n",
    );
    case.built(&mended, &[]);
    assert_eq!(
        case.pass(&mended),
        (Vec::new(), false),
        "a head that adds none"
    );
}

/// Breaks: turn a request back at the pass whose message may still be lost, so that its author never hears of it; or try it
/// once alone where GitHub does not answer.
#[test]
fn a_request_goes_back_to_a_draft_once_its_author_was_told() {
    let mut case = Case::new();
    let head = case.push(NEXT.file, "pub fn next(row: &Row) {}\n");
    case.built(&head, &[NEXT]);
    assert_eq!(case.pass(&head).0.len(), 1);
    assert!(case.turned().is_empty(), "its message is not posted yet");

    // The daemon ended before the message went out.
    case.told = LintsTold::default();
    case.looks = HeadLooks::default();
    assert_eq!(case.pass(&head).0.len(), 1, "it is told again");
    assert!(case.turned().is_empty());

    case.turned.refuses.store(true, Ordering::Relaxed);
    assert_eq!(case.pass(&head).0, []);
    case.turned.refuses.store(false, Ordering::Relaxed);
    assert_eq!(case.pass(&head).0, []);
    assert_eq!(case.turned(), [URL]);
}

/// Break: turn a request back whose author nobody can name, so that it is a draft and nobody hears why.
#[test]
fn a_request_without_a_known_author_stays_ready() {
    let mut case = Case::new();
    let head = case.push(NEXT.file, "pub fn next(row: &Row) {}\n");
    let pr: PullRequestRef = URL
        .replace("/pull/9", "/pull/77")
        .parse()
        .expect("a pull request");
    for request in case
        .open
        .0
        .lock()
        .expect("the requests")
        .iter_mut()
        .flatten()
    {
        request.name = pr.clone().into();
    }
    case.built(&head, &[NEXT]);
    let link = pr.to_string();
    for _ in 0..3 {
        let mut github = FakeGitHub::default();
        github.add(&link, head.as_str(), &[]);
        github.prs.get_mut(&link).expect("the request").base_sha =
            Some(case.base.clone());
        let open = Arc::clone(&case.open);
        assert_eq!(case.passes_over(github, open).0, []);
    }
    assert!(case.turned().is_empty(), "nobody would hear why");
    let stop = case.looks.stops(&pr.into(), &head, &UnreadFiles::default());
    assert!(matches!(stop, Some(Gap::Author(_))), "{stop:?}");
}

/// Breaks: forget what an author heard while nobody read which requests are open, as after a start.
#[test]
fn the_author_hears_nothing_twice_across_a_start() {
    let mut case = Case::new();
    let head = case.push(NEXT.file, "pub fn next(row: &Row) {}\n");
    case.built(&head, &[NEXT]);
    assert_eq!(case.pass(&head).0.len(), 1);

    case.looks = HeadLooks::default();
    let open = case.open.0.lock().expect("the requests").take();
    case.pass_unread();
    *case.open.0.lock().expect("the requests") = open;
    assert_eq!(case.pass(&head).0, []);
}

/// Breaks: leave out what a team lead let pass where a merge asks by the route.
#[test]
fn the_route_counts_what_was_let_pass() {
    let mut case = Case::new();
    let head = case.push(NEXT.file, "pub fn next(row: &Row) {}\n");
    case.never_builds(&head);
    case.pass(&head);
    let stop = |passed| {
        let ask = StopsAsk {
            name: URL.parse().expect("a pull request"),
            sha: head.clone(),
            passed,
        };
        case.looks.serve(ask).expect("an answer")
    };
    let none = stop(UnreadFiles::default());
    assert!(matches!(none, Some(Gap::Tool(_))), "{none:?}");
    assert_eq!(stop(case.unread()), None);
}

/// Breaks: write the author of a draft, who hears it from `gh pr ready`, or turn it back; or take what the lints said of the
/// draft for told once it is ready.
#[test]
fn the_author_of_a_draft_hears_once_it_is_ready() {
    let mut case = Case::new();
    let head = case.push(NEXT.file, "pub fn next(row: &Row) {}\n");
    case.built(&head, &[NEXT]);
    case.drafts(true);
    assert_eq!(case.pass(&head).0, []);
    case.drafts(false);
    assert_eq!(case.pass(&head).0.len(), 1);
    case.pass(&head);
    case.drafts(true);
    case.pass(&head);
    assert_eq!(case.turned(), [URL], "a draft stays one");
    case.drafts(false);
    assert_eq!(
        case.pass(&head).0.len(),
        1,
        "it was made ready all the same"
    );
}

/// Breaks: tell of a head while its build is awaited, and so never of what the compiler's lints find in it; or turn its request
/// back before its author was told.
#[test]
fn the_author_hears_all_that_is_refused_at_a_head_in_one_message() {
    let mut case = Case::new();
    let head = case.push_twice();
    assert_eq!(
        case.pass(&head).0,
        Vec::new(),
        "the compiler's lints may find more"
    );
    let pr: PullRequestRef = URL.parse().expect("a pull request");
    assert!(
        matches!(
            case.looks.stops(&pr.into(), &head, &UnreadFiles::default()),
            Some(Gap::Author(_))
        ),
        "the text alone keeps it"
    );
    case.pass(&head);
    assert!(case.turned().is_empty(), "nobody told its author yet");
    case.built(&head, &[NEXT]);
    let (tells, _) = case.pass(&head);
    let [tell] = tells.as_slice() else {
        panic!("one message: {tells:?}")
    };
    for find in [NEXT.says, "is '#123ABC', and so is"] {
        assert!(tell.text.contains(find), "{find}: {}", tell.text);
    }
}

/// Breaks: keep what the texts show from the author while a build that failed, the head's or that of the commit where its
/// branch began, is tried again; or tell it at each try.
#[test]
fn the_author_hears_what_the_texts_show_where_a_build_fails() {
    for is_base in [false, true] {
        let mut case = Case::new();
        let head = case.push_twice();
        let failed = |minute: i64| NoIndex::NotNow {
            why: "the disk is full".to_owned(),
            again: Timestamp::from_second(minute * 60).expect("a time"),
        };
        for (minute, messages) in [(1, 1), (2, 0)] {
            let shelf = case.shelf();
            if is_base {
                case.built(&head, &[]);
                shelf.keep_none(&case.base, None, failed(minute))
            } else {
                shelf.keep_none(&head, Some(&case.base), failed(minute))
            }
            .expect("kept");
            let (tells, _) = case.pass(&head);
            assert_eq!(tells.len(), messages, "{is_base}, {minute}: {tells:?}");
        }
    }
}

/// Breaks, each a way for unread code or a refused place to merge: let a head through before the first pass, one that
/// opened since the last one or stands where nobody read which are open, before its build, at a later push, into another
/// branch, or with a place that a lint refuses; or keep one whose lints found nothing.
#[test]
fn a_merge_asks_what_the_lints_said_of_the_last_commit() {
    let mut case = Case::new();
    let pr: PullRequestRef = URL.parse().expect("a pull request");
    let head = case.push(NEXT.file, "pub fn next(row: &Row) {}\n");
    let not_yet = |stop: Option<Gap>| matches!(stop, Some(Gap::NotYet(_)));
    assert!(
        not_yet(
            case.looks
                .stops(&pr.clone().into(), &head, &UnreadFiles::default())
        ),
        "no pass was made"
    );
    case.pass(&head);
    assert!(
        not_yet(
            case.looks
                .stops(&pr.clone().into(), &head, &UnreadFiles::default())
        ),
        "it waits for its build"
    );

    case.built(&head, &[NEXT]);
    case.pass(&head);
    let Some(Gap::Author(why)) =
        case.looks
            .stops(&pr.clone().into(), &head, &UnreadFiles::default())
    else {
        panic!("it has a place that a lint refuses")
    };
    assert!(why.contains("fn next belongs on Row"), "{why}");

    let mended = case.push(NEXT.file, "impl Row { pub fn next(&self) {} }\n");
    case.built(&mended, &[]);
    assert!(
        not_yet(
            case.looks
                .stops(&pr.clone().into(), &mended, &UnreadFiles::default())
        ),
        "a push came"
    );
    case.pass(&mended);
    assert_eq!(
        case.looks
            .stops(&pr.clone().into(), &mended, &UnreadFiles::default()),
        None
    );
    assert!(
        not_yet(
            case.looks
                .stops(&pr.clone().into(), &head, &UnreadFiles::default())
        ),
        "it is another commit"
    );

    let elsewhere = "https://github.com/a/other/pull/7".parse();
    let elsewhere: PullRequestRef = elsewhere.expect("a pull request");
    assert_eq!(
        case.looks
            .stops(&elsewhere.into(), &head, &UnreadFiles::default()),
        None,
        "nobody watches it"
    );
    let new = PullRequestRef {
        number: 7,
        ..pr.clone()
    };
    assert!(
        not_yet(
            case.looks
                .stops(&new.into(), &head, &UnreadFiles::default())
        ),
        "it opened since the last pass"
    );

    let unread = format!("https://github.com/{UNREAD}/pull/7");
    let unread: PullRequestRef = unread.parse().expect("a pull request");
    assert!(
        not_yet(
            case.looks
                .stops(&unread.into(), &head, &UnreadFiles::default())
        ),
        "nobody read which are open there"
    );

    let mut open = case.open.0.lock().expect("the requests");
    open.iter_mut()
        .flatten()
        .for_each(|request| request.base = ReviewBase::Branch("release".to_owned()));
    drop(open);
    // No look at the other branch succeeds.
    case.base = commit_id("d");
    case.pass(&mended);
    assert!(
        not_yet(
            case.looks
                .stops(&pr.into(), &mended, &UnreadFiles::default())
        ),
        "it goes into another branch"
    );
}

/// A change to one file breaks another one, which it leaves alone. Breaks: blame the tool for it; let it merge, since the
/// compiler read each file that the change touches; or blame a stranger, for whom the fence may be why.
#[test]
fn what_a_change_breaks_elsewhere_keeps_its_merge() {
    let mut case = Case::new();
    let pr: PullRequestRef = URL.parse().expect("a pull request");
    let head = case.push(NEXT.file, "pub fn next(row: &Row) {}\n");
    for files in [format!(r#"["{}"]"#, NEXT.file), "[]".to_owned()] {
        let broken = r#""unread":{"the tests":"error: no `old`, at main.rs:2:1"}"#;
        let index = Case::written(&head, &[], &files).replacen(
            r#""items":[]"#,
            &format!(r#""items":[],{broken}"#),
            1,
        );
        let index = Index::read(index.as_bytes()).expect("an index");
        case.shelf().keep(&index, Some(&case.base)).expect("kept");
        case.looks = HeadLooks::default();
        case.pass(&head);
        let Some(Gap::Author(why)) =
            case.looks
                .stops(&pr.clone().into(), &head, &UnreadFiles::default())
        else {
            panic!("{files}: it does not compile")
        };
        assert!(why.contains("no `old`, at main.rs:2:1"), "{files}: {why}");
        case.opened_outside();
        case.looks = HeadLooks::default();
        case.pass(&head);
        let stop = case
            .looks
            .stops(&pr.clone().into(), &head, &UnreadFiles::default());
        assert!(matches!(stop, Some(Gap::Tool(_))), "{files}: {stop:?}");
        for request in case
            .open
            .0
            .lock()
            .expect("the requests")
            .iter_mut()
            .flatten()
        {
            request.ours = true;
        }
    }
}

/// Breaks: read a commit whole at each pass, since the tool could not read a part of it; or never again, though a build came,
/// the first five minutes went by, or an hour after that.
#[test]
fn a_commit_that_was_not_read_whole_is_read_again_once_that_may_change() {
    let mut case = Case::new();
    let head = case.push(NEXT.file, "pub fn next(row: &Row) {}\n");
    let not_now = || NoIndex::NotNow {
        why: "the disk is full".to_owned(),
        again: Timestamp::UNIX_EPOCH,
    };
    let shelf = case.shelf();
    let base = case.base.clone();
    shelf
        .keep_none(&head, Some(&base), not_now())
        .expect("kept");
    assert_eq!(case.pass(&head), (Vec::new(), false));
    // From here on a second read fails.
    case.base = commit_id("d");
    case.now += Duration::from_secs(4 * 60);
    assert_eq!(case.pass(&head), (Vec::new(), false), "nothing came");
    shelf.keep_none(&base, None, not_now()).expect("kept");
    assert_eq!(case.pass(&head), (Vec::new(), true), "its base was built");
    shelf.keep(&Case::index(&base, &[]), None).expect("kept");
    for (minutes, reads) in [(0, false), (1, true), (59, false), (1, true)] {
        case.now += Duration::from_secs(minutes * 60);
        case.base = commit_id("d");
        assert_eq!(case.pass(&head), (Vec::new(), reads), "{minutes}");
        case.base = base.clone();
        assert_eq!(case.pass(&head), (Vec::new(), false));
    }
}

/// Break: keep it to itself that the lints let a request go, whose merge then waits for another event.
#[test]
fn a_merge_line_is_read_again_once_the_lints_let_its_request_go() {
    let mut line = selfmerge::Desk::open();
    line.says(URL, Ok(Standing::Untold));
    line.passes(0);
    let mut case = Case::new();
    case.merges = line.news.clone();
    let head = case.push(NEXT.file, "impl Row { pub fn next(&self) {} }\n");
    case.pass(&head);
    line.passes(0);
    let before = line.judged();
    let first = case.judged.0.load(Ordering::Relaxed);
    case.pass(&head);
    line.passes(0);
    assert_eq!(line.judged(), before, "nothing changed");
    assert_eq!(case.judged.0.load(Ordering::Relaxed), first);
    case.built(&head, &[]);
    case.pass(&head);
    line.passes(0);
    assert_eq!(line.judged(), before + 1);
    let last = case.judged.0.load(Ordering::Relaxed);
    assert_eq!(last, first + 1, "the kept judgement is old");
}

/// Break: keep what the lints said of a commit after their settings changed.
#[test]
fn a_commit_is_read_again_once_the_settings_of_the_lints_change() {
    let mut case = Case::new();
    let pr: PullRequestRef = URL.parse().expect("a pull request");
    let head = case.push(NEXT.file, "pub fn next(row: &Row) {}\n");
    case.built(&head, &[NEXT]);
    case.pass(&head);
    assert!(matches!(
        case.looks
            .stops(&pr.clone().into(), &head, &UnreadFiles::default()),
        Some(Gap::Author(_))
    ));
    case.build = case.asks().build;
    let told = "[lint.free-function]\nmode = \"told\"\n";
    fs::write(case.root().join("build/lints.toml"), told).expect("the settings");
    case.pass(&head);
    assert_eq!(
        case.looks.stops(&pr.into(), &head, &UnreadFiles::default()),
        None,
        "it only tells"
    );
}

/// Breaks: take a head for read whose commit nobody could fetch; or keep its merge without a word of why.
#[test]
fn a_head_that_can_not_be_read_is_read_later() {
    let mut case = Case::new();
    let head = case.push("onchain/program/src/next.rs", "pub fn next(row: &Row) {}\n");
    case.built(&head, &[NEXT]);
    let origin = case.origin();
    let aside = case.root().join("aside");
    fs::rename(&origin, &aside).expect("it moves");
    assert_eq!(case.pass(&head), (Vec::new(), true));
    let pr: PullRequestRef = URL.parse().expect("a pull request");
    let Some(Gap::NotYet(why)) =
        case.looks.stops(&pr.into(), &head, &UnreadFiles::default())
    else {
        panic!("nobody read it")
    };
    assert!(why.contains("could not look"), "{why}");
    fs::rename(&aside, &origin).expect("it moves back");
    assert_eq!(case.pass(&head).0.len(), 1);
}

/// The text of a function `name` that is large.
pub(crate) fn large(name: &str) -> String {
    format!("function {name}() {{\n{}}}\n", "  go();\n".repeat(201))
}

/// Breaks: parse the text of a request outside the fence that is a stranger's or that no list has; parse ours in it; read while
/// nobody knows whose it is; or read a stranger's for each who asks, whose answer is then another than the one its merge has.
#[test]
fn only_a_request_known_to_be_ours_is_read_outside_the_fence() {
    let mut case = Case::new();
    case.build = case.asks().build;
    let head = case.push("a.ts", &large("f"));
    let ours = case.says(&head);
    assert!(!ours.finds.is_empty() && ours.origin.is_ours(), "{ours:?}");
    case.is_closed = true;
    let closed = case.says(&head);
    assert!(closed.has_gaps() && closed.finds.is_empty(), "{closed:?}");

    case.opened_outside();
    let early = case.says(&head);
    assert!(
        early.origin == Origin::Outside && early.finds.is_empty(),
        "{early:?}"
    );
    let unread = early.unread().expect("a line");
    assert!(
        unread.contains("`a.ts`: the lints have not looked"),
        "{unread}"
    );
    case.pass(&head);
    case.fences = false;
    let kept = case.says(&head);
    assert!(
        kept.origin == Origin::Outside && !kept.finds.is_empty(),
        "{kept:?}"
    );

    case.fences = true;
    let known = case.open.0.lock().expect("the requests").take();
    let unread = case.says(&head).unread().expect("a line");
    assert!(
        unread.contains("which requests are open in its repository"),
        "{unread}"
    );
    assert!(known.is_some());
    *case.open.0.lock().expect("the requests") = Some(Vec::new());
    let unlisted = case.says(&head);
    assert!(
        unlisted.origin == Origin::NotKnown && !unlisted.finds.is_empty(),
        "{unlisted:?}"
    );
}

/// Breaks: take a commit for ours because the ask names no request; or a change that a member opened on this computer for a
/// stranger's.
#[test]
fn an_ask_that_names_no_request_is_ours_only_at_the_head_of_an_open_change() {
    let case = Case::new();
    let head = case.push(NEXT.file, "pub fn next(row: &Row) {}\n");
    let unnamed = |case: &Case, head: &Sha| case.said_of((&case.linter(), head), None);
    assert_eq!(
        unnamed(&case, &head).origin,
        Origin::NotKnown,
        "a request's, left out"
    );
    case.opened_outside();
    assert_eq!(
        unnamed(&case, &head).origin,
        Origin::NotKnown,
        "a stranger's"
    );

    let case = Case::new();
    let before = case.push(NEXT.file, "pub fn next(row: Row) {}\n");
    let opened = case.opens("pub fn next(row: &Row) {}\n");
    assert_eq!(
        unnamed(&case, &opened).origin,
        Origin::Ours,
        "a member's change"
    );
    assert_eq!(
        unnamed(&case, &before).origin,
        Origin::NotKnown,
        "another commit"
    );
}

/// Breaks: parse a stranger's text without a fence; keep still about it; let its merge through unread; or keep it once a team
/// lead let the file pass.
#[test]
fn without_a_fence_a_stranger_s_text_is_unread_and_keeps_its_merge() {
    let mut case = Case::new();
    case.build = case.asks().build;
    let refuse = "[lint.growing-function]\nmode = \"refuse\"\n";
    fs::write(case.root().join("build/lints.toml"), refuse).expect("the settings");
    let head = case.push("a.ts", &large("f"));
    case.opened_outside();
    case.fences = false;
    assert_eq!(case.pass(&head).0, Vec::new(), "its author hears nothing");
    let pr = URL.parse().expect("a pull request");
    let Some(Gap::Tool(why)) = case.looks.stops(&pr, &head, &UnreadFiles::default())
    else {
        panic!("nobody read it")
    };
    assert!(
        why.contains("`a.ts`: ") && why.contains("in a sandbox alone"),
        "{why}"
    );
    let rules = LintRules::of(&case.build).expect("the settings");
    let named = case.says(&head).unread_by_tool(&rules);
    assert_eq!(named, case.unread(), "what a team lead lets pass by name");
    assert_eq!(case.looks.stops(&pr, &head, &case.unread()), None);
}

/// Breaks: let a stranger's request merge before the lints looked, or with a find of one that refuses; have it wait for a
/// build, which none makes; or make it a draft, or write to anybody of it, as is done of ours.
#[test]
fn a_find_keeps_the_merge_of_a_stranger_s_request_and_nobody_is_told() {
    let mut case = Case::new();
    let head = case.push(NEXT.file, "pub fn next(row: &Row) {}\n");
    case.opened_outside();
    let pr = URL.parse().expect("a pull request");
    case.pass(&head);
    let stop = case.looks.stops(&pr, &head, &UnreadFiles::default());
    let Some(Gap::Tool(why)) = stop else {
        panic!("no build: {stop:?}")
    };
    assert!(why.contains(OUTSIDE), "{why}");
    case.built(&head, &[NEXT]);
    for _ in 0..3 {
        assert_eq!(case.pass(&head).0, Vec::new());
    }
    let Some(Gap::Author(why)) = case.looks.stops(&pr, &head, &UnreadFiles::default())
    else {
        panic!("it has a place that a lint refuses")
    };
    assert!(why.contains("fn next belongs on Row"), "{why}");
    assert_eq!(case.turned(), Vec::<String>::new());
    assert_eq!(case.told, LintsTold::default());

    let mended = case.push(NEXT.file, "impl Row { pub fn next(&self) {} }\n");
    case.opened_outside();
    case.built(&mended, &[]);
    let early = case.says(&mended);
    assert!(
        early.finds.is_empty() && early.has_gaps(),
        "of the last one: {early:?}"
    );
    case.pass(&mended);
    let stop = case.looks.stops(&pr, &mended, &UnreadFiles::default());
    assert_eq!(stop, None);
}

/// Breaks: read more heads from outside than their time of a pass allows, which ours would wait for; let one that can't be read
/// keep the others from their turn; or let any of them go before ours.
#[test]
fn heads_from_outside_have_their_own_time_of_a_pass_and_take_turns() {
    let mut case = Case::new();
    case.outside = Duration::ZERO;
    let head = case.push(NEXT.file, "pub fn next(row: &Row) {}\n");
    case.built(&head, &[]);
    let of = |number: u64| PullRequestRef {
        number,
        ..URL.parse().expect("a pull request")
    };
    let gone = commit_id("d");
    let request = |number: u64, head: &Sha, ours: bool| UnderReview {
        name: of(number).into(),
        head: head.clone(),
        base: ReviewBase::Branch(TRUNK.to_owned()),
        below: None,
        ours,
        branch: None,
        draft: false,
        pushed: None,
    };
    let open = vec![
        request(1, &gone, false),
        request(2, &head, false),
        request(3, &head, true),
    ];
    let pass = |case: &mut Case| {
        let mut github = FakeGitHub::default();
        for one in &open {
            let link = one.name.to_string();
            github.add(&link, one.head.as_str(), &[]);
            let base = Some(case.base.clone());
            github.prs.get_mut(&link).expect("the request").base_sha = base;
        }
        *case.open.0.lock().expect("the requests") = Some(open.clone());
        let reviewed = Arc::clone(&case.open);
        case.passes_over(github, reviewed);
        [2, 3].map(|number| {
            case.looks
                .stops(&of(number).into(), &head, &UnreadFiles::default())
                .is_none()
        })
    };
    assert_eq!(pass(&mut case), [false, true], "ours, then the first");
    assert_eq!(pass(&mut case), [true, true], "the next one's turn");
}

/// Break: take what hinders the build of a stranger's head in the fence for their fault, which no team lead lets pass: the fence
/// may keep from it what it needs.
#[test]
fn a_team_lead_lets_a_stranger_s_head_pass_that_does_not_build() {
    let mut case = Case::new();
    let head = case.push(NEXT.file, "pub fn next(row: &Row) {}\n");
    case.opened_outside();
    let why = Why::Hindered("error: a crate needs a key".to_owned());
    let shelf = case.shelf().stranger_s(9);
    shelf
        .keep_none(&head, Some(&case.base), NoIndex::Never(why))
        .expect("kept");
    case.pass(&head);
    let pr = URL.parse().expect("a pull request");
    let stop = case.looks.stops(&pr, &head, &UnreadFiles::default());
    assert!(matches!(stop, Some(Gap::Tool(_))), "{stop:?}");
    assert_eq!(case.looks.stops(&pr, &head, &case.unread()), None);
}

/// Breaks: let two requests wait for each other longer than whoever asks does; count what had no turn as the tool's fault, which
/// is not tried again; or give the second reader the whole time, whatever its wait took.
#[test]
fn the_wait_for_another_s_texts_counts_into_the_time_of_a_request() {
    let short = Duration::from_millis(20);
    for (time, most, waits) in [(short, 500 * short, true), (READ, short, false)] {
        let mut case = Case::new();
        case.build = case.asks().build;
        let head = case.push("a.ts", &large("f"));
        let (began, begins) = mpsc::channel();
        let (lets_go, go) = mpsc::channel();
        let held = Arc::new(Held {
            began,
            go: Mutex::new(go),
            most,
        });
        let (gives, given) = mpsc::channel();
        let linter = Linter {
            guests: Arc::new(Guests::by(time, move |left| {
                gives.send(left).ok();
                Ok(Reader(Arc::clone(&held) as Arc<dyn Answers>))
            })),
            ..case.linter()
        };
        let ask = LintAsk {
            repo: REPO.parse().expect("a repository"),
            base: case.base,
            head,
            pr: None,
        };
        let read = || {
            linter
                .linted(&ask, &[], (Origin::NotKnown, HeadBuild::Never))
                .expect("it answers")
        };
        let second = thread::scope(|scope| {
            let first = scope.spawn(read);
            begins.recv().expect("the first reads");
            let asked = Instant::now();
            let second = read();
            assert!(asked.elapsed() < 500 * short, "no longer than its time");
            drop(lets_go);
            assert!(!first.join().expect("it ends").finds.is_empty());
            second
        });
        let not_yet = second.looks.values().flat_map(|gaps| gaps.values());
        let not_yet = not_yet.filter(|gap| matches!(gap, Gap::NotYet(_))).count();
        assert_eq!(not_yet > 0, waits, "{second:?}");
        assert_eq!(second.finds.is_empty(), waits, "{second:?}");
        let given: Vec<Duration> = given.try_iter().collect();
        assert_eq!(given.len(), if waits { 1 } else { 2 }, "{given:?}");
        assert!(given.iter().skip(1).all(|left| *left < time), "{given:?}");
    }
}

/// Break: show a stranger's file under the name of another, so that a pass for that one lets it through too.
#[test]
fn a_pass_for_a_file_lets_none_through_that_is_shown_by_its_name() {
    for hidden in ["src/li\\b.ts", "src/lib\u{2011}.ts"] {
        let mut case = Case::new();
        case.build = case.asks().build;
        let refuse = "[lint.growing-function]\nmode = \"refuse\"\n";
        fs::write(case.root().join("build/lints.toml"), refuse).expect("the settings");
        case.write(hidden, &large("f"));
        let head = case.push("src/lib.ts", &large("f"));
        case.opened_outside();
        case.fences = false;
        case.pass(&head);
        let lints = ["growing-function".to_owned()].into();
        let passed = UnreadFiles([("src/lib.ts".to_owned(), lints)].into());
        let pr = URL.parse().expect("a pull request");
        let stop = case.looks.stops(&pr, &head, &passed);
        assert!(matches!(stop, Some(Gap::Author(_))), "{hidden}: {stop:?}");
        let rules = LintRules::of(&case.build).expect("the settings");
        let lets_pass = case.looks.unread_by_tool(&rules).expect("a look");
        assert_eq!(lets_pass, [], "{hidden}");
    }
}

/// Break: hand on what a stranger wrote as it stands, so that a line of theirs stands in our answer as one of ours: the name of
/// a file, of a function, or why a file was not read.
#[test]
fn what_a_stranger_wrote_comes_out_cut() {
    let mut case = Case::new();
    case.build = case.asks().build;
    let name = "f".repeat(10_000);
    case.base = case.push("a\\b.ts", &format!("function {name}() {{}}\n"));
    case.write("onchain/lo\\ng.sol", &" ".repeat(1024 * 1024 + 1));
    case.write("onchain/ne\nw.sol", "contract New {}\n");
    case.write("ne\nw.go", "package main\n");
    let head = case.push("a\\b.ts", &large(&name));
    case.opened_outside();
    case.pass(&head);
    let linted = case.says(&head);
    let files: BTreeSet<&str> = linted
        .looks
        .values()
        .flat_map(|gaps| gaps.keys())
        .chain(linted.finds.iter().map(|found| &found.file))
        .map(String::as_str)
        .collect();
    assert_eq!(
        files,
        ["ab.ts", "onchain/long.sol", "onchain/new.sol"].into()
    );
    let whys = linted.looks.values().flat_map(|gaps| gaps.values());
    let mut said: Vec<&str> = whys.map(Gap::why).collect();
    let unread = linted.unread_code.as_deref().expect("the Go file");
    assert!(unread.contains("in Go (1 file)"), "{unread}");
    said.push(unread);
    for found in &linted.finds {
        said.extend([&*found.find.key, &*found.find.says]);
    }
    assert!(said.iter().any(|one| one.len() == 1000), "{said:?}");
    for one in said {
        assert!(one.len() <= 1000 && !one.contains('\n'), "{one}");
    }
}

/// Breaks: leave the backslashes out of the code that a sentence quotes; or put the last word of one line and the first of the
/// next together.
#[test]
fn a_stranger_s_sentence_keeps_its_signs_and_its_words_on_one_line() {
    let mut says = "`code` is /^[\\w-]{0,47}$/, uv_cwd.\nIt was\u{202e} built".to_owned();
    says.cut_says();
    assert_eq!(says, "`code` is /^[\\w-]{0,47}$/, uv_cwd. It was built");
}

/// Breaks: keep every find of a stranger's text, whose number they choose; say nothing of those left out; or let a request go
/// whose finds are more than are kept.
#[test]
fn a_stranger_s_finds_are_kept_up_to_a_number() {
    let mut case = Case::new();
    case.build = case.asks().build;
    let all = |text: &dyn Fn(&str) -> String| -> String {
        (0..25).map(|n| text(&format!("f{n}"))).collect()
    };
    case.base = case.push("a.ts", &all(&|name| format!("function {name}() {{}}\n")));
    let head = case.push("a.ts", &all(&|name| large(name)));
    case.opened_outside();
    case.pass(&head);
    let linted = case.says(&head);
    let lint = &linted.finds.first().expect("a find").lint;
    let of_it = linted.finds.iter().filter(|one| one.lint == *lint);
    assert_eq!(of_it.count(), 20);
    let more = format!("{lint} finds 5 more places, which are not shown");
    assert!(linted.by_hand.contains(&more), "{:?}", linted.by_hand);
    let refuses = format!("[lint.{lint}]\nmode = \"refuse\"\n");
    fs::write(case.root().join("build/lints.toml"), refuses).expect("the settings");
    assert!(case.stops(&linted).is_some(), "its merge waits");
}

/// Breaks: keep a line for each package that a stranger's text calls; or say nothing of those left out.
#[test]
fn a_stranger_s_packages_are_named_up_to_a_number() {
    let mut case = Case::new();
    case.build = case.asks().build;
    let head = case.push(NEXT.file, "pub fn next(row: &Row) {}\n");
    case.opened_outside();
    case.calls_strangers(&head);
    case.pass(&head);
    let by_hand = case.says(&head).by_hand;
    let named = by_hand.iter().filter(|line| line.contains("a loop calls"));
    assert_eq!(named.count(), 20);
    let more = "5 more lines like these are not shown".to_owned();
    assert!(by_hand.contains(&more), "{by_hand:?}");
}

/// Break: leave out, with the lines whose number a stranger chooses, the one of ours that nobody tried the guards.
#[test]
fn a_stranger_s_packages_hide_no_line_of_ours() {
    let mut case = Case::new();
    case.build = case.asks().build;
    case.write("onchain/here.sol", "contract Here {}\n");
    let head = case.push(NEXT.file, "pub fn next(row: &Row) {}\n");
    case.opened_outside();
    case.calls_strangers(&head);
    case.pass(&head);
    let by_hand = case.says(&head).by_hand;
    let ours = by_hand
        .iter()
        .any(|line| line.contains("the guards of the contracts: not checked"));
    assert!(ours, "{by_hand:?}");
}

/// Breaks: keep each file of a stranger's request that no lint read, whose number they choose; or let a request go, by a pass
/// for each file that is named, that has more of them.
#[test]
fn a_stranger_s_unread_files_are_kept_up_to_a_number() {
    let mut case = Case::new();
    case.build = case.asks().build;
    let refuse = "[lint.growing-function]\nmode = \"refuse\"\n";
    fs::write(case.root().join("build/lints.toml"), refuse).expect("the settings");
    for n in 0..1100 {
        case.write(&format!("many/f{n}.ts"), "(");
    }
    let head = case.push("a.ts", "(");
    case.opened_outside();
    case.fences = false;
    case.pass(&head);
    let linted = case.says(&head);
    let most = linted.looks.values().map(|gaps| gaps.len()).max();
    assert_eq!(most, Some(1001));
    let unread = linted.looks.values().flat_map(|gaps| gaps.keys());
    assert!(unread.into_iter().any(|name| name == "101 more files"));
    let rules = LintRules::of(&case.build).expect("the settings");
    let named = linted.unread_by_tool(&rules);
    let pr = URL.parse().expect("a pull request");
    let stop = case.looks.stops(&pr, &head, &named);
    assert!(stop.is_some(), "no pass lets the rest go");
}

/// Break: have a pass for the name that is left of a path once that is cut, where another file may stand, let a stranger's file
/// go that the commit before the change kept from the compiler.
#[test]
fn a_fault_before_a_stranger_s_change_lets_no_cut_name_pass() {
    let mut case = Case::new();
    let hidden = "onchain/program/src/ne\u{200b}xt.rs";
    case.base = case.push(hidden, "pub const SPEED: u8 = 1;\n");
    let head = case.push(hidden, "pub const SPEED: u8 = 2;\n");
    case.opened_outside();
    case.lacks_its_code(&case.base, "error: no `rail` beside it", false);
    case.built(&head, &[]);
    case.pass(&head);
    let pr = URL.parse().expect("a pull request");
    let stop = case.looks.stops(&pr, &head, &UnreadFiles::default());
    assert!(matches!(stop, Some(Gap::Author(_))), "{stop:?}");
}

/// Breaks: tell a find at the name that is left of its path once that is cut, where another file may stand, and say nothing of
/// it; or cut the path of what a build finds before anybody sees that it changed.
#[test]
fn a_find_in_a_file_that_is_shown_by_another_name_says_so() {
    let mut case = Case::new();
    case.build = case.asks().build;
    let hidden = Found {
        file: "onchain/program/src/ne\u{200b}xt.rs",
        ..NEXT
    };
    case.write(hidden.file, "pub fn next(row: &Row) {}\n");
    let head = case.push("a\\b.ts", &large("f"));
    case.opened_outside();
    case.built(&head, &[hidden]);
    case.pass(&head);
    let linted = case.says(&head);
    let finds = linted.finds.iter();
    let files: BTreeSet<&str> = finds.map(|found| found.file.as_str()).collect();
    assert_eq!(files, ["ab.ts", NEXT.file].into(), "{linted:?}");
    for found in &linted.finds {
        let says = &found.find.says;
        assert!(
            says.contains("another file may stand under this name"),
            "{says}"
        );
    }
}

/// Breaks: say nothing of the texts of a clone that no lint parsed, or of the guards of its contracts; hand on the name of a file
/// as it stands; or leave out what its build finds.
#[test]
fn the_change_of_a_clone_is_told_by_its_build_alone() {
    let mut case = Case::new();
    case.build = case.asks().build;
    let hidden = Found {
        file: "onchain/program/src/ne\u{200b}xt.rs",
        ..NEXT
    };
    let paths = ["a\\b.ts", "onchain/ne\nw.sol", "site/lamp.ts", hidden.file];
    case.write(hidden.file, "pub fn next(row: &Row) {}\n");
    case.write(paths[1], "contract New {}\n");
    case.write(paths[2], "const lamp = 1;\n");
    let head = case.push(paths[0], &large("f"));
    case.built(&head, &[hidden]);
    let rules = LintRules::of(&case.build).expect("the settings");
    let origin = case.origin();
    let asked = Asked {
        clone: &origin,
        base: case.base.clone(),
        head,
    };
    let of = (&case.shelf(), &rules, &HeadBuild::Never);
    let gap = Err(Gap::Tool("no daemon runs".to_owned()));
    let linted = Linter::in_clone(of, &asked, (&paths.into(), &Written::default()), gap);
    let [found] = linted.finds.as_slice() else {
        panic!("not one find: {linted:?}");
    };
    assert_eq!(found.file, NEXT.file);
    let unread = linted.unread().expect("a line");
    let another = "`ab.ts`, `onchain/new.sol`: its path has a sign that is left out here";
    let not_parsed = "`site/lamp.ts`: no daemon runs";
    for said in [another, not_parsed] {
        assert!(unread.contains(said), "{unread}");
    }
    let by_hand = linted.by_hand().expect("a line");
    assert!(by_hand.contains("the guards of the contracts"), "{by_hand}");
}

/// Break: pass over a file that git can't be asked for, so that code in it stands unread and nobody hears of it.
#[test]
fn a_file_whose_path_has_a_line_break_is_told_as_unread() {
    let case = Case::new();
    let head = case.push("a\nb.ts", &large("f"));
    let linted = case.said_by(&case.asks(), &head);
    let unread = linted.unread().expect("a line");
    assert!(
        unread.contains("its path has a line break in it"),
        "{unread}"
    );
}

/// Breaks: say nothing of the guards that nobody tries for a stranger's contracts; or count that as a file unread, which keeps
/// its merge and has it read again and again.
#[test]
fn the_guards_of_a_stranger_s_contracts_are_left_to_who_reads_them() {
    let mut case = Case::new();
    case.build = case.asks().build;
    let head = case.push_built("onchain/here.sol", "contract Here {}\n");
    assert_eq!(case.says(&head).by_hand(), None);
    case.opened_outside();
    case.pass(&head);
    let linted = case.says(&head);
    let by_hand = linted.by_hand().expect("a line");
    assert!(
        by_hand.contains("the guards of the contracts: not checked"),
        "{by_hand}"
    );
    assert!(!by_hand.contains("ask again"), "{by_hand}");
    assert!(!linted.has_gaps(), "{linted:?}");
}

/// Breaks: say nothing of the guards that nobody tried while the open requests are not known; or take the request for one from
/// outside then, so that its author is not told to ask again.
#[test]
fn whose_a_request_is_that_is_not_known_yet_is_said() {
    let mut case = Case::new();
    case.build = case.asks().build;
    let head = case.push_built("onchain/here.sol", "contract Here {}\n");
    let known = case.open.0.lock().expect("the requests").take();
    assert!(known.is_some());
    let linted = case.says(&head);
    assert_eq!(linted.origin, Origin::NotKnown);
    let by_hand = linted.by_hand().expect("a line");
    assert!(
        by_hand.contains("the guards of the contracts: not checked")
            && by_hand.contains("not known yet, so ask again"),
        "{by_hand}"
    );
}

/// Break: ask nothing of a request by somebody outside the company, so that no lint stands in the way of it.
#[test]
fn the_lints_are_asked_of_whoever_s_request() {
    for (login, bot) in [("stranger", false), ("the-app", true)] {
        let ask = LintAsk::of(&PullRequest {
            reference: URL.parse().expect("a pull request"),
            head_sha: commit_id("a"),
            base: TRUNK.to_owned(),
            author: login.into(),
            bot,
            changed_count: 1,
            lines: None,
            state: PrState::Open,
            head_branch: "topic".to_owned(),
            base_sha: Some(commit_id("b")),
            draft: true,
        });
        let ask = ask.expect("its base is known");
        assert_eq!((ask.head, ask.base), (commit_id("a"), commit_id("b")));
    }
}

/// Breaks: let the first change of a repository merge that no pass had named; ask GitHub where a change began; compare it
/// with something else than the commit it was opened from; name `gh pr ready` to its author, or make a draft of it; or tell
/// of a head at each pass.
#[test]
fn a_change_that_no_request_shows_waits_for_its_look_and_is_told_to_its_author() {
    let none = UnreadFiles::default();
    let mut case = Case::new();
    case.looks = Case::looks_elsewhere();
    let head = case.opens("pub fn next(row: &Row) {}\n");
    let stop = case.stops_change(&head, &none);
    assert!(matches!(stop, Some(Gap::NotYet(_))), "{stop:?}");

    case.built(&head, &[NEXT]);
    let (sent, _) = case.pass_here();
    let [tell] = sent.as_slice() else {
        panic!("one message: {sent:?}")
    };
    assert_eq!(tell.address, "local_developer");
    for part in ["C-0001 of ", "`co change open`", "fn next belongs on Row"] {
        assert!(tell.text.contains(part), "{part}: {}", tell.text);
    }
    assert!(!tell.text.contains("draft"), "{}", tell.text);
    let stop = case.stops_change(&head, &none);
    assert!(matches!(stop, Some(Gap::Author(_))), "{stop:?}");
    assert_eq!(case.pass_here().0, [], "the same head");
    assert_eq!(case.turned(), <[String; 0]>::default());

    let mended = case.opens("impl Row { pub fn next(&self) {} }\n");
    case.built(&mended, &[]);
    assert_eq!(case.pass_here().0, []);
    assert_eq!(case.stops_change(&mended, &none), None);
    let stop = case.stops_change(&head, &none);
    assert!(matches!(stop, Some(Gap::NotYet(_))), "{stop:?}");
}

/// Breaks: keep from the author of a change what a lint that refuses nothing found there; tell it before each lint has
/// looked, twice of one commit, in place of what a later look refuses there, without its question, as an ask that nobody waits for, or to the author of a request; or
/// leave out what is asked beside what is refused, or run the two together.
#[test]
fn what_the_lints_ask_of_a_change_that_no_request_shows_reaches_its_author_once() {
    let mode = |case: &mut Case, text: &str| {
        case.build = case.asks().build;
        fs::write(case.root().join("build/lints.toml"), text).expect("the settings");
    };
    let own = "mode = \"told\"\nquestion = \"Whose is it?\"\n";
    let mut case = Case::new();
    mode(&mut case, &format!("[lint.free-function]\n{own}"));
    case.write("a.ts", "export const lamp = '#123ABC';\n");
    case.write("b.ts", "export const ink = '#123ABC';\n");
    let head = case.opens("pub fn next(row: &Row) {}\n");
    assert_eq!(case.pass_here().0, [], "its build may find more");
    case.built(&head, &[NEXT]);
    let (sent, _) = case.pass_here();
    let [tell] = sent.as_slice() else {
        panic!("one message: {sent:?}")
    };
    assert_eq!(tell.address, "local_developer");
    assert!(tell.notice, "{tell:?}");
    let asked = "- free-function: Whose is it?\n  - onchain/program/src/next.rs:1: fn next belongs on Row\n";
    for part in ["C-0001 of ", "`co change open`", head.as_str(), asked] {
        assert!(tell.text.contains(part), "{part}: {}", tell.text);
    }
    assert_eq!(case.stops_change(&head, &UnreadFiles::default()), None);
    assert_eq!(case.pass_here().0, [], "the same commit");
    let kept = serde_json::to_string(&case.told).expect("the marks");
    let read: BTreeMap<String, Sha> =
        serde_json::from_str(&kept).expect("an earlier version reads them");
    assert_eq!(read.len(), 1, "{kept}");

    let ask = own.replace("told", "ask");
    mode(&mut case, &format!("[lint.free-function]\n{ask}"));
    let next = case.opens("pub fn next(row: &Row, by: u8) {}\n");
    case.built(&next, &[NEXT]);
    let (sent, _) = case.pass_here();
    assert!(
        matches!(sent.as_slice(), [tell] if !tell.notice && tell.text.contains(asked)),
        "{sent:?}"
    );

    mode(&mut case, "[lint.free-function]\nmode = \"refuse\"\n");
    let both = case.opens("pub fn next(row: &Row, at: u8) {}\n");
    case.built(&both, &[NEXT]);
    let (sent, _) = case.pass_here();
    let [tell] = sent.as_slice() else {
        panic!("one message: {sent:?}")
    };
    let refused = tell.text.find(NEXT.says).expect("what is refused");
    let beside = tell.text.find("is '#123ABC', and so is").expect("the rest");
    assert!(refused < beside, "{}", tell.text);

    let broken = case.opens("pub fn next(row: &Row, up: u8 {}\n");
    let why = Why::Hindered("error: no `)`, at next.rs:1:31".to_owned());
    case.shelf()
        .keep_none(&broken, Some(&case.base), NoIndex::Never(why))
        .expect("kept");
    let (sent, _) = case.pass_here();
    assert!(
        matches!(sent.as_slice(), [tell] if tell.text.contains("next.rs:1:31\n\nThey also ask:\n- ")),
        "{sent:?}"
    );

    let refuses = |tell: &Tell| !tell.notice && tell.text.contains(NEXT.says);
    let later: [(&str, &[Found]); 2] = [("on", &[]), ("or", &[NEXT])];
    for (name, finds) in later {
        let late = case.opens(&format!("pub fn next(row: &Row, {name}: u8) {{}}\n"));
        case.never_builds(&late);
        let (sent, _) = case.pass_here();
        assert!(matches!(sent.as_slice(), [tell] if tell.notice), "{sent:?}");
        let base = Case::index(&case.base, &[]);
        case.shelf().keep(&base, None).expect("kept");
        case.built(&late, finds);
        let (sent, _) = case.pass_here();
        assert_eq!(sent.len(), finds.len(), "a later look: {sent:?}");
        assert!(sent.iter().all(refuses), "{sent:?}");
    }

    mode(&mut case, &format!("[lint.free-function]\n{own}"));
    let shown = case.push(NEXT.file, "pub fn next(row: &Row, to: u8) {}\n");
    case.built(&shown, &[NEXT]);
    assert_eq!(case.pass(&shown).0, [], "`co pr link` tells of a request");
}

/// Breaks: say nothing once the refused merge goes, or to its author; say it twice, of a change that nobody asked for, or while
/// it still waits; take an ask for another commit; keep the first who asked alone; or refuse without a word of what comes.
#[test]
fn a_refused_merge_of_a_change_is_told_to_whoever_asked_once_it_goes() {
    let mut case = Case::new();
    let waits = |case: &Case, head: &Sha, member: &str| {
        let Some(Gap::NotYet(why)) = case.merge(head, member) else {
            panic!("the lints have not read it")
        };
        let told = "tells you once `co change merge C-0001` merges it";
        assert!(why.contains(told), "{why}");
        why.contains("its build is next")
    };
    let before = case.opens("impl Row { pub fn next(&self) {} }\n");
    assert!(waits(&case, &before, "local_boss"));
    assert_eq!(case.pass_here().0, [], "it waits for its build");

    let head = case.opens("impl Row { pub fn next(&self) -> u8 { 1 } }\n");
    case.built(&head, &[]);
    assert_eq!(case.pass_here().0, [], "nobody asked for this commit");

    case.looks = HeadLooks::default();
    for member in ["local_boss", "local_lead", "local_boss"] {
        assert!(!waits(&case, &head, member), "it is built");
    }
    let (sent, _) = case.pass_here();
    let heard: Vec<&str> = sent.iter().map(|tell| tell.address.as_str()).collect();
    assert_eq!(heard, ["local_boss", "local_lead"]);
    for tell in &sent {
        let goes = "merges now: run `co change merge C-0001`";
        assert!(tell.text.contains(goes), "{}", tell.text);
    }
    assert_eq!(case.merge(&head, "local_boss"), None);
    case.looks = HeadLooks::default();
    assert_eq!(case.pass_here().0, [], "it was answered");
}

/// Break: take the ask out while no word for a worker can go out, and nobody hears that the change merges.
#[test]
fn who_asked_for_a_merge_hears_that_it_goes_once_they_can() {
    let mut case = Case::new();
    let head = case.opens("impl Row { pub fn next(&self) {} }\n");
    case.built(&head, &[]);
    case.pass_here();
    case.looks = HeadLooks::default();
    let stop = case.merge(&head, "local_developer");
    assert!(matches!(stop, Some(Gap::NotYet(_))), "{stop:?}");
    let silent = FakeGitHub {
        failing: [Batch::Tips].into(),
        ..FakeGitHub::default()
    };
    let mut duty = case.duty(silent, Arc::clone(&case.open) as _);
    let duties = case.desk.exchanging(&["local_developer"]);
    assert_eq!(duties.turn(&mut duty), Passed::Unheard);
    case.desk.works(&[], &[]);
    let Passed::Told(ids) = duties.turn(&mut duty) else {
        panic!("the turn did not run")
    };
    let texts = ids.into_iter().map(|id| case.desk.room.logged(id).text);
    let texts: Vec<String> = texts.collect();
    let goes = "merges now: run `co change merge C-0001`";
    assert!(texts.iter().any(|text| text.contains(goes)), "{texts:?}");
}

/// The lints let the change go after its merge was refused, and it is merged before their next pass. Break: keep the look
/// of a change that is open no more.
#[test]
fn nobody_hears_that_a_closed_change_merges() {
    let mut case = Case::new();
    let head = case.opens("impl Row { pub fn next(&self) {} }\n");
    case.built(&head, &[]);
    case.pass_here();
    let read = mem::take(&mut case.looks);
    let stop = case.merge(&head, "local_boss");
    assert!(matches!(stop, Some(Gap::NotYet(_))), "{stop:?}");
    case.looks = read;
    let changes = Arc::clone(&case.open);
    let sees = |open| changes.0.lock().expect("the changes").replace(open);
    let change = sees(Vec::new()).expect("the change");
    assert_eq!(case.pass_here().0, [], "it is closed");
    sees(change);
    assert_eq!(case.pass_here().0.len(), 1, "it is open");
}

/// The team lead lets the file pass before the commit that is asked for, or after the lints looked at that. Breaks: count such
/// a file as a stop; or answer an ask at a new look alone.
#[test]
fn a_refused_merge_goes_past_a_file_let_pass() {
    for before in [true, false] {
        let mut case = Case::new();
        let first = case.opens("pub fn next(row: &Row) {}\n");
        case.never_builds(&first);
        case.pass_here();
        let files = case.unread();
        let passes = |case: &Case| {
            let passed = LintsPassed {
                url: ChangeName::from(ChangeId::after(0)).into(),
                sha: None,
                files: files.clone(),
                because: "the crate comes tomorrow".to_owned(),
            };
            let lead = session("local_team-lead");
            let tasks = &case.desk.tasks;
            tasks
                .append("T-0001", &lead, passed.into(), None)
                .expect("a pass");
        };
        if before {
            passes(&case);
        }
        let head = case.opens("pub fn next(row: &Row) -> u8 { 1 }\n");
        let stop = case.merge(&head, "local_boss");
        assert!(matches!(stop, Some(Gap::NotYet(_))), "{stop:?}");
        case.never_builds(&head);
        let (mut sent, _) = case.pass_here();
        if !before {
            assert_eq!(sent, [], "the file still stops it");
            passes(&case);
            (sent, _) = case.pass_here();
        }
        assert_eq!(case.stops_change(&head, &files), None);
        let heard: Vec<&str> = sent.iter().map(|tell| tell.address.as_str()).collect();
        assert_eq!(heard, ["local_boss"], "let pass before: {before}");
    }
}

/// Break: leave the changes of this computer unread while GitHub does not answer.
#[test]
fn a_change_is_read_while_github_does_not_tell_where_a_request_began() {
    let mut case = Case::new();
    let request = case.push(NEXT.file, "pub fn next(row: Row) {}\n");
    let waits = case.open.0.lock().expect("the requests").take();
    let head = case.opens("impl Row { pub fn next(&self) {} }\n");
    let mut open = case.open.0.lock().expect("the requests");
    open.iter_mut()
        .for_each(|open| open.extend(waits.clone().into_iter().flatten()));
    drop(open);
    case.built(&head, &[]);
    let (_, again) = case.pass_here();
    let none = UnreadFiles::default();
    assert_eq!(case.stops_change(&head, &none), None);
    let pr: PullRequestRef = URL.parse().expect("a pull request");
    let stop = case.looks.stops(&pr.into(), &request, &none);
    assert!(matches!(stop, Some(Gap::NotYet(_))), "{stop:?}");
    assert!(again, "the request is read later");
}

/// Breaks: run a kept check on a change from outside, or say nothing of it; say that the checks of a repository which keeps
/// none did not look; or take requests that are not read yet for none.
#[test]
fn a_kept_check_does_not_look_at_a_change_from_outside() {
    let case = Case::new();
    let head = case.push("onchain/program/src/next.rs", "pub fn next() {}\n");
    let linter = case.linter();
    let folder = linter.build.path().join("intents").join(REPO);
    fs::create_dir_all(&folder).expect("a folder");
    let check = "because a link\nsaid no at a place\ncheck it\nfind  call of old\nmust  in next\n";
    fs::write(folder.join("calls-old.txt"), check).expect("a check");
    let rules = KeptRules::of(&linter.build).expect("the checks");
    assert_eq!(rules.repos().count(), 1);

    let of_head = case.ask(&head, Some(URL.parse().expect("a pull request")));
    let ask = |repo: &str| LintAsk {
        repo: repo.parse().expect("a repository"),
        ..of_head.clone()
    };
    let served = KeptServed {
        linter,
        reviewed: Arc::clone(&case.open) as Arc<dyn Reviewed>,
        // Whoever starts the process gets its error for an answer.
        runs: Arc::new(KeptRuns::by(Arc::new(Nobody), KeptRuns::TIME)),
    };
    let says = |repo: &str| served.serve(ask(repo)).expect("an answer");
    let gap = |kept: &Kept| match kept.checks.as_slice() {
        [one] => match &one.said {
            KeptSaid::Not(gap) => gap.clone(),
            KeptSaid::Looked(places) => panic!("it looked: {places:?}"),
        },
        other => panic!("one check: {other:?}"),
    };

    let read = case.open.0.lock().expect("the requests").take();
    let unread = says(REPO);
    assert!(matches!(gap(&unread), Gap::NotYet(_)), "{unread:?}");
    assert_eq!(unread.origin, Origin::NotKnown);

    *case.open.0.lock().expect("the requests") = read;
    case.opened_outside();
    let outside = says(REPO);
    assert_eq!(outside.origin, Origin::Outside);
    assert_eq!(gap(&outside), Gap::Tool(OUTSIDE.to_owned()));
    assert!(says(UNREAD).checks.is_empty());
}
