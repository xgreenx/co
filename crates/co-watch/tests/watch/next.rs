//! `co next`: a member's moves on open tasks as the owner watch reads them, the asks of its queue, its move PRs red at
//! their head, and the PRs GitHub did not tell, on co-fixtures' staffed task, whose developer linked PR 9.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    convert::Infallible,
    fs,
    mem,
    path::Path,
    slice,
    sync::{
        Arc,
        Mutex,
        atomic::{
            AtomicUsize,
            Ordering,
        },
        mpsc,
    },
    time::{
        Duration,
        Instant,
    },
};

use co_core::{
    At,
    Body,
    Build,
    ChangeId,
    ChangeOpened,
    Clock as _,
    Config,
    Decision,
    DifferenceId,
    Instead,
    MergesWithoutOwner,
    Message,
    PointAnswered,
    PrLinked,
    PrRow,
    PrSettled,
    PrState,
    PullRequestRef,
    Refusal,
    Repo,
    ReviewOwed,
    Ruling,
    Sha,
    StaffLimits,
    Subject,
    TakeSaid,
    Taken as RowTake,
    TaskId,
    Verdict,
    company::OWNER,
    daemon::Serves as _,
};
use co_fixtures::{
    github::{
        Asked,
        Batch,
        FakeGitHub,
        TRUNK,
        app,
        ci_at,
        open_state,
    },
    logs::Warnings,
    member_name,
    movers::FoundLast,
    pr,
    settings::{
        configured,
        off,
        settings,
    },
    staff::{
        fired,
        hired,
    },
    tasks::{
        AT,
        HEAD,
        Stopped,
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
    Act,
    Activity,
    Answers,
    Base,
    ByPr,
    Carry,
    CheckStands,
    Ci,
    Compare,
    GitHub,
    GitHubError,
    HeadCheck,
    KeptCarry,
    Known,
    MergeMethods,
    MergeState,
    MergeStatus,
    OpenPull,
    Outcome,
    Reason,
    RollupState,
    Tips,
    Unread as LeftOut,
    carry::FRESH,
};
use co_ledger::decisions::{
    Because,
    Difference,
    Fits,
    KeptLedger,
    Ledger,
    Mark,
    On,
    Place,
    Placed,
    WordGiven,
};
use co_messages::{
    answer::{
        Answer,
        Asking,
    },
    envelope::MessageId,
    members::KeptStaff,
    messages::record::{
        Awaited,
        AwaitedDone,
        Ending,
        Record,
        Wake,
    },
    msg::taken::{
        TakenBy,
        Takers,
    },
    question::{
        RaisedRoute,
        Waiting,
        Waits,
    },
    queue::{
        HeldPr,
        HoldsRoute,
        Item,
        OpenRoute,
    },
};
use co_store::{
    action::Action,
    difference::DifferenceStates,
    log::LogRow as _,
    order::Subtask,
    raised::TaskQuestions,
    roster::{
        Change,
        Except,
        FOLDER,
    },
    settings::{
        Settings,
        SettingsSet,
    },
    task::{
        Carries,
        Judge,
        KeptFiles,
        NoCarry,
        NoReviews,
        Said,
        Tasks as _,
    },
};
use co_sys::Used;
use co_watch::{
    callersindex::{
        ReviewBase,
        Reviewed as _,
        UnderReview,
    },
    conflicts::{
        Conflict,
        ConflictsTold,
        Request,
    },
    duty::{
        Duty as _,
        Records,
    },
    event::{
        GitHubEvent,
        PrChange,
    },
    hook::Kind,
    next::{
        Behind,
        Halted,
        LateNote,
        Marked,
        Move,
        Next,
        NextError,
        NextRoute,
        Nexts,
        Reads,
        Resting,
        RowTaken,
        Unbuilt,
        Unconfirmed,
        Undecided,
        Unknown,
        Unplaced,
        Unread,
        Unsaid,
        WaitingQuestions,
    },
    openchanges::ReviewName,
    prs::Hears,
    queues::{
        Queued,
        Queues,
    },
    standings::{
        MovedRepos,
        OpenRequests,
        Outside,
        RequestSources,
        Told,
        reads::RequestReads,
    },
    tried::Tried,
};
use jiff::{
    SignedDuration,
    Timestamp,
    tz::TimeZone,
};
use tempfile::TempDir;

use crate::{
    letgo::LetGo,
    moves::room,
    unjudged::KeepsNote as _,
};

/// The head a merge of main made on top of [`HEAD`].
const MERGED: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
/// The review groups the developer's self-review requires.
const REQUIRED: [&str; 2] = ["security-auditor", "team-lead"];

/// co-fixtures' staffed task and the build's config, whose merge table has the company merge its repo.
struct Desk {
    folder: TaskFolder,
    task: String,
    config: Config,
    /// What the members never take.
    limits: StaffLimits,
    /// The duty's record; none where it does not read.
    conflicts: Option<ConflictsTold>,
    /// What the daemon answers of the holds.
    holds: Result<Vec<HeldPr>, Refusal>,
    /// The moment of a look.
    now: Timestamp,
    /// The requests a look reads beside those of the open tasks.
    named: BTreeSet<PullRequestRef>,
    /// Whether each change at GitHub comes here as an event.
    follows: bool,
}

impl Desk {
    fn open() -> Desk {
        let folder = TaskFolder::open();
        let task = folder.staffed().id;
        let config = Config::load(folder.build()).expect("the build's config");
        Desk {
            folder,
            task,
            config,
            limits: StaffLimits::default(),
            conflicts: Some(ConflictsTold::default()),
            holds: Ok(Vec::new()),
            now: Stopped.now(),
            named: BTreeSet::new(),
            follows: false,
        }
    }

    /// `body` written to the task by `local_<key>`.
    fn write(&self, key: &str, body: impl Into<Body>) {
        self.folder
            .append(
                &self.task,
                &session(&format!("local_{key}")),
                body.into(),
                None,
            )
            .expect("a write");
    }

    /// The staff log knows the developer by name.
    fn hires_the_developer(&self) {
        let hired = Change::Hired {
            at: "2026-12-17T10:00:00+00:00".parse().expect("a moment"),
            session: "local_developer".to_owned(),
            name: "dry-developer".to_owned(),
            role: "developer".to_owned(),
            harness: "claude".to_owned(),
        };
        let store = self.folder.store();
        store
            .write(|write| write.add_rows(slice::from_ref(&hired), "staff"))
            .expect("the staff log");
    }

    /// The developer's self-review at `sha`, requiring the auditor and the team lead.
    fn self_review(&self, sha: &str) {
        let own = Verdict {
            sha: Some(commit_id(sha)),
            required: REQUIRED
                .iter()
                .map(|group| vec![(*group).to_owned()])
                .collect(),
            ..verdict_of("developer", Decision::Approve)
        };
        self.write("developer", own);
    }

    /// `role`'s `decision` at HEAD, by the member of that key.
    fn verdict(&self, role: &str, decision: Decision) {
        self.write(role, verdict_of(role, decision));
    }

    /// The PR at its merge turn: self-reviewed and approved at HEAD.
    fn at_merge(&self) {
        self.self_review(HEAD);
        self.verdict("security-auditor", Decision::Approve);
        self.verdict("team-lead", Decision::Approve);
    }

    /// What waits on `local_<key>` once a look at `github` ended, counting what `carry` carries.
    fn next(
        &self,
        key: &str,
        github: Option<&dyn GitHub>,
        carry: &mut impl Carries,
    ) -> Result<Next, NextError> {
        let told = github.map(|github| {
            self.look(github, carry, &Told::default(), &MovedRepos::default())
        });
        self.answer(key, told.as_ref())
    }

    /// A look at `github` after `last`, with the events of `moved` since.
    fn look(
        &self,
        github: &dyn GitHub,
        carry: &mut impl Carries,
        last: &Told,
        moved: &MovedRepos,
    ) -> Told {
        let outside = Outside {
            store: self.folder.store(),
            config: &self.config,
            github,
            files: &KeptFiles::default(),
            checks: &|prs| github.checks(prs),
            follows: &|_, _| self.follows,
            named: self.named.clone(),
            now: self.now,
        };
        Told::read(&outside, carry, last, moved).expect("a look")
    }

    /// The sources a look of [`OpenRequests`] reads from `github`, with this task's store and a fresh carry whose
    /// known commits lie in `cache`.
    fn request_sources(&self, github: &Arc<FakeGitHub>, cache: &Path) -> RequestSources {
        let github = Arc::clone(github);
        let reading = github.clone();
        RequestSources {
            store: Arc::clone(self.folder.shared().reading()),
            settings: configured(self.config.clone(), StaffLimits::default()),
            github: github.clone(),
            carry: Arc::new(KeptCarry::new(
                github,
                Known::new(cache),
                Carry::monotonic(),
            )),
            checks: Box::new(move |prs| reading.checks(prs)),
        }
    }

    /// What waits on `local_<key>` by what GitHub `told`.
    fn answer(&self, key: &str, told: Option<&Told>) -> Result<Next, NextError> {
        let ledger = Ledger::of(self.folder.store()).expect("the decisions");
        let reads = Reads {
            ledger: Some(&ledger),
            store: self.folder.store(),
            staff: None,
            limits: &self.limits,
            build: self.folder.build(),
            asks_word: true,
            told: told.map(|told| told.by(&self.config)),
            movers: None,
            conflicts: self.conflicts.as_ref(),
            holds: &|_| self.holds.clone(),
            questions: &|_| {
                let states = DifferenceStates::default();
                Ok(TaskQuestions::default().with_differences(states))
            },
        };
        Next::of(&format!("local_{key}"), &reads, Vec::new())
    }

    /// What waits on `local_<key>` with no GitHub and no carry.
    fn moves(&self, key: &str) -> Vec<Move> {
        self.next(key, None, &mut NoCarry).expect("the moves").moves
    }

    /// The move `local_<key>` owes on PR 9, as the owner watch words it.
    fn on_pr(&self, why: &str) -> Move {
        Move {
            task: self.task.clone(),
            pr: Some(pull(URL).into()),
            why: vec![why.to_owned()],
        }
    }
}

/// An event of PR 9 of this kind.
fn event(kind: Kind) -> GitHubEvent {
    GitHubEvent {
        delivery: None,
        kind,
        repo: pull(URL).repo,
        number: Some(pull(URL).number),
        head: None,
        outside: None,
        going: false,
        change: None,
        branch: None,
        workflow: None,
        base: None,
        draft: None,
    }
}

/// `event` as GitHub delivers it.
fn delivered(event: GitHubEvent) -> GitHubEvent {
    let delivery = "72d3162e-cc78-11e3-81ab-4c9367dc0958";
    GitHubEvent {
        delivery: Some(delivery.parse().expect("a delivery")),
        ..event
    }
}

/// What an event of this kind moved.
fn moved(kind: Kind) -> MovedRepos {
    let mut moved = MovedRepos::default();
    moved.hear(&event(kind));
    moved
}

/// A PR that no task links.
const ASIDE: &str = "https://github.com/ada/company/pull/12";

/// [`github`] with [`ASIDE`] as PR 9 is, but for `status` as its merge state.
fn github_aside(status: MergeStatus) -> FakeGitHub {
    let ci = ci(HEAD, RollupState::Success, &[]);
    let mut github = github(ci.clone());
    let state = MergeState {
        status,
        ..github.merge_state[URL].clone()
    };
    github.merge_state.insert(ASIDE.to_owned(), state);
    github.ci.insert(ASIDE.to_owned(), ci);
    github.activities.insert(ASIDE.to_owned(), quiet());
    github
}

/// GitHub with PR 9 open and clean to merge, and its CI as `ci`.
fn github(ci: Ci) -> FakeGitHub {
    let state = open_state(MergeStatus::Clean);
    FakeGitHub {
        merge_state: [(URL.to_owned(), state)].into(),
        files: [(URL.to_owned(), vec!["src/lib.rs".to_owned()])].into(),
        ci: [(URL.to_owned(), ci)].into(),
        activities: [(URL.to_owned(), quiet())].into(),
        ..FakeGitHub::default()
    }
}

/// CI at `head` of PR 9 as `state`, with `failing` named.
fn ci(head: &str, state: RollupState, failing: &[&str]) -> Ci {
    Ci {
        failing: failing.iter().map(|name| (*name).to_owned()).collect(),
        ..ci_at(head, Some(state), "t9", "main")
    }
}

/// One question waits, whoever asks.
struct OneQuestion;

impl Waits for OneQuestion {
    fn waiting(&self, _: &str) -> Vec<Waiting> {
        vec![Waiting {
            mine: true,
            ..question("Q-0001", "M-0008")
        }]
    }
}

impl Answer<RaisedRoute> for OneQuestion {
    fn answer(&self, _: &Asking, _: Vec<TaskId>) -> Result<TaskQuestions, Refusal> {
        Ok(TaskQuestions::default())
    }
}

/// A carry that counts the verdicts at HEAD at MERGED, a merge of main on top of it.
struct MainMerged;

impl Carries for MainMerged {
    type Error = Infallible;

    fn heads(
        &mut self,
        _url: &PullRequestRef,
        sha: &Sha,
    ) -> Result<Vec<Sha>, Infallible> {
        Ok(if sha.as_str() == MERGED {
            vec![commit_id(HEAD)]
        } else {
            Vec::new()
        })
    }

    fn kept(
        &mut self,
        _url: &PullRequestRef,
        sha: &Sha,
        _verdict: &Verdict,
    ) -> Result<bool, Infallible> {
        Ok(sha.as_str() == MERGED)
    }

    fn on_base(
        &mut self,
        _url: &PullRequestRef,
        _verdict: &Verdict,
    ) -> Result<bool, Infallible> {
        Ok(true)
    }

    fn reads_on(
        &mut self,
        _url: &PullRequestRef,
        _before: &Verdict,
        _after: &Verdict,
    ) -> Result<bool, Infallible> {
        Ok(true)
    }

    fn hold(&mut self, _held: bool) {}

    fn expect(&mut self, _: &[&PullRequestRef]) {}

    fn told(&mut self, _: &PullRequestRef, _: &Tips, _: Duration) {}
}

/// An ask, or an unread message, from dev-4, `id`.
fn item(id: &str, ask: bool) -> Item {
    let (id, from): (MessageId, _) = (id.parse().expect("an id"), member_name("dev-4"));
    let at: At = "2026-12-18T10:00:00+00:00".parse().expect("a moment");
    if ask {
        Item::Ask {
            id,
            from,
            at,
            review: None,
            left: Vec::new(),
        }
    } else {
        Item::Unread {
            id,
            from,
            at,
            wake: Wake::Now,
            quiet: false,
            landed: None,
        }
    }
}

/// A task id, `id`.
fn task(id: &str) -> TaskId {
    id.parse().expect("a task id")
}

/// Question `id` in time, carried by the ask `ask`: the member's to answer.
fn question(id: &str, ask: &str) -> Waiting {
    Waiting {
        id: id.parse().expect("a question"),
        about: "T-0071/Menu".parse().expect("a row"),
        what: "Does it go live?".to_owned(),
        to: "team-lead".to_owned(),
        since: "2026-12-18T10:00:00+00:00".parse().expect("a moment"),
        ask: ask.parse().expect("an id"),
        mine: false,
        late: false,
    }
}

/// dev-4's hold on `pr`.
fn hold(pr: &str) -> HeldPr {
    HeldPr {
        pr: pr.parse().expect("a PR link"),
        by: "dev-4".to_owned(),
        at: AT.parse().expect("a moment"),
        reason: "it drops a store".to_owned(),
        finder: None,
    }
}

/// Line `line` of the intake of T-0071, said by ada to hold no decision.
fn marked(line: usize, words: &str, because: &str, beside: Option<&str>) -> Marked {
    Marked {
        task: "T-0071".to_owned(),
        source: format!(".tasks/T-0071/intake.md:{line}"),
        words: words.to_owned(),
        mark: Mark {
            because: because.parse().expect("a reason"),
            by: "ada".to_owned(),
        },
        beside: beside.map(str::to_owned),
    }
}

fn every() -> Next {
    Next {
        unworded: Vec::new(),
        unplaced: Vec::new(),
        older: Vec::new(),
        unseconded: Vec::new(),
        findings: Vec::new(),
        lone_findings: Vec::new(),
        questions: Vec::new(),
        moves: vec![
            Move {
                task: "T-0071".to_owned(),
                pr: Some(pull("https://github.com/o/r/pull/5").into()),
                why: vec!["review it".to_owned(), "merge it; plain".to_owned()],
            },
            Move {
                task: "T-0001".to_owned(),
                pr: None,
                why: vec!["answer the question".to_owned(), "other".to_owned()],
            },
        ],
        asks: vec![item("M-0001", true), item("M-0002", true)],
        learned: vec![task("T-0073")],
        held: vec![Halted {
            task: "T-0071".to_owned(),
            hold: hold("https://github.com/o/r/pull/6"),
        }],
        red: vec![pull("https://github.com/o/r/pull/9")],
        unbuilt: vec![Unbuilt {
            task: "T-0071".to_owned(),
            features: vec!["Talk".to_owned(), "Files".to_owned()],
        }],
        unsaid: vec![Unsaid {
            task: "T-0071".to_owned(),
            id: "P-0007".parse().expect("a decision"),
            settles: "Pictures open in place".to_owned(),
        }],
        unconfirmed: vec![Unconfirmed {
            task: "T-0071".to_owned(),
            id: "P-0008".parse().expect("a decision"),
            settles: "Be brief".to_owned(),
            by: Some("lead-1".to_owned()),
        }],
        undecided: vec![
            Undecided {
                task: "T-0071".to_owned(),
                source: ".tasks/T-0071/intake.md:4".to_owned(),
                words: "Can the menu wait?".to_owned(),
                mark: Some(Mark {
                    because: Because::Question,
                    by: "ada".to_owned(),
                }),
            },
            Undecided {
                task: "T-0071".to_owned(),
                source: ".tasks/T-0071/intake.md:9".to_owned(),
                words: "The menu opens at once, the pictures load after it, and nobody waits for the list of files before \
                        the first page shows"
                    .to_owned(),
                mark: None,
            },
        ],
        marked: vec![
            marked(3, "Yes, in place.", "confirms P-0007", Some("Open them in place.")),
            marked(5, "Do that.", "confirms P-0009", None),
        ],
        unread: vec![
            Unread {
                task: "T-0071".to_owned(),
                pr: pull("https://github.com/o/r/pull/7"),
                unknown: Unknown::Merge,
            },
            Unread {
                task: "T-0071".to_owned(),
                pr: pull("https://github.com/o/r/pull/8"),
                unknown: Unknown::Ci,
            },
        ],
        taken: vec![
            taken("M-0009", "dev-9"),
            taken("M-0010", "dev-4"),
            taken("M-0011", "dev-9"),
        ],
        own: vec!["T-0001/Menu".parse().expect("a row")],
        resting: vec![Resting {
            row: "T-0001/Roof".parse().expect("a row"),
            wait: "is held until you ask".to_owned(),
        }],
        unanswered: vec![RESEARCH.parse().expect("a research")],
        unjudged: vec![
            late("N-0003", false),
            late("N-0004", true),
            LateNote {
                message: Some("M-0009".to_owned()),
                ..late("N-0005", false)
            },
        ],
        rows: vec![
            row_taken("T-0001/Talk", "dev-9"),
            row_taken("T-0001/Files", "dev-4"),
        ],
        conflicts: Vec::new(),
        conflicts_unread: false,
        behind: Some(Behind::Minutes(7)),
        hold: None,
    }
}

/// The mark `by` left on the message `id`.
fn taken(id: &str, by: &str) -> TakenBy {
    TakenBy {
        id: id.parse().expect("an id"),
        by: by.to_owned(),
        at: "2026-12-17T16:00:00+00:00".parse().expect("a moment"),
        acts: Vec::new(),
        missed: Vec::new(),
    }
}

/// The note `id`, which waits for its reader.
fn late(id: &str, spent: bool) -> LateNote {
    LateNote {
        id: id.parse().expect("a note"),
        since: "2026-12-17T10:00:00+00:00".parse().expect("a moment"),
        spent,
        message: None,
    }
}

/// The take of `row` by `by`.
fn row_taken(row: &str, by: &str) -> RowTaken {
    RowTaken {
        row: row.parse().expect("a row"),
        by: by.to_owned(),
    }
}

/// The queue says how old it is, in both forms. Break: print the queue alone.
#[test]
fn an_old_queue_tells_its_age() {
    let queued = Queued {
        behind: Some(Behind::Minutes(7)),
        ..Queued::default()
    };
    assert_eq!(
        queued.to_string(),
        "no PR waits on a review seat\nwhat GitHub told of the open requests is 7 minutes old\n"
    );
    let json = serde_json::to_string(&queued).expect("JSON");
    assert_eq!(json, r#"{"lines":[],"unread":[],"behind":{"minutes":7}}"#);
}

/// Each move prints on one line, its PR once before its reasons, and the owner's undecided lines come last, cut, with
/// their commands once. Breaks: print the reasons as the wire holds them, and the PR's link stands before each; or print
/// an undecided line whole, with its commands.
#[test]
fn the_report_prints_a_line_each() {
    assert_eq!(
        every().to_string(),
        "move: T-0071 https://github.com/o/r/pull/5: review it; merge it; plain\n\
         move: T-0001: answer the question; other\n\
         ask: M-0001 from dev-4, unanswered\n\
         ask: M-0002 from dev-4, unanswered\n\
         yours: T-0001/Menu: `co take T-0001 Menu` goes on with it\n\
         yours: T-0001/Roof is held until you ask\n\
         a question waits: manager/research/T-0001/Menu: `co take manager/research/T-0001/Menu` takes it on\n\
         learned: T-0073: say what you learned (co memory learned T-0073 <N-… or nothing>)\n\
         what to build: T-0071: P-0007: Pictures open in place: co decision work P-0007 --feature <none or names>, \
         or --features <file>\n\
         confirm: T-0071: P-0008: Be brief: said to ask for nothing by lead-1; co decision confirm P-0008, or co \
         decision work P-0008 --features <file>\n\
         nobody builds: T-0071: Talk, Files: give each a row that names it\n\
         note: N-0003 waits for its reader since 2026-12-17T10:00:00+00:00: `co memory read N-0003` reads it by hand\n\
         note: N-0004 waits for its reader since 2026-12-17T10:00:00+00:00: the readings of today cost all that they \
         may, so it is read tomorrow\n\
         note: N-0005 waits for its reader since 2026-12-17T10:00:00+00:00: whoever may open M-0009 reads it by hand, \
         by `co memory read N-0005`\n\
         held: T-0071: dev-4 holds https://github.com/o/r/pull/6 since 2026-12-17T10:00:00+00:00: it drops a store\n\
         CI red: https://github.com/o/r/pull/9\n\
         what GitHub told of the open requests is 7 minutes old\n\
         unread: T-0071 https://github.com/o/r/pull/7: GitHub did not tell its merge state, so its move may be \
         another's\n\
         unread: T-0071 https://github.com/o/r/pull/8: GitHub did not tell how CI stands at its head\n\
         taken: dev-9 M-0009, M-0011; dev-4 M-0010\n\
         rows taken: T-0001/Talk by dev-9, T-0001/Files by dev-4\n\
         confirm: T-0071: .tasks/T-0071/intake.md:3: \"Yes, in place.\": said by ada to hold no decision: confirms \
         P-0007, \"Open them in place.\"; co decision confirm .tasks/T-0071/intake.md:3, or tell ada what it decides\n\
         confirm: T-0071: .tasks/T-0071/intake.md:5: \"Do that.\": said by ada to hold no decision: confirms P-0009, \
         co decision show P-0009; co decision confirm .tasks/T-0071/intake.md:5, or tell ada what it decides\n\
         undecided: T-0071: .tasks/T-0071/intake.md:4: \"Can the menu wait?\": said by ada to hold no decision: \
         question; it waits for a second person\n\
         undecided: T-0071: .tasks/T-0071/intake.md:9: \"The menu opens at once, the pictures load after it, and \
         nobody waits for the list of files before…\"\n\
         undecided, each: co decision add … --source <line>, or co decision none <line> --because <question, confirms \
         P-… or rule <where>>\n"
    );
    assert_eq!(
        Next::default().to_string(),
        "nothing waits on you; the watcher wakes you when something does\n"
    );
}

/// A move goes over the wire as one text of its reasons, the PR's link before each, and with an empty link where it is
/// on the task itself: a client and a daemon of two versions read each other.
///
/// Break: split a PR's reasons at every `; `, or a task's at all, and the reasons read back are others.
#[test]
fn a_move_reads_and_writes_the_wire_as_one_text() {
    let line = r#"[{"task":"T-0071","pr":"https://github.com/o/r/pull/5","why":"https://github.com/o/r/pull/5: review it; https://github.com/o/r/pull/5: merge it; plain"},{"task":"T-0001","pr":"","why":"answer the question; other"}]"#;
    let moves: Vec<Move> = serde_json::from_str(line).expect("the moves read");
    let [on_pr, on_task] = every().moves.try_into().expect("two moves");
    let whole = vec!["answer the question; other".to_owned()];
    assert_eq!(
        moves,
        [
            on_pr,
            Move {
                why: whole,
                ..on_task
            }
        ]
    );
    assert_eq!(
        serde_json::to_string(&moves).expect("the moves write"),
        line
    );
}

/// Break: print a question that waits too long under the moves; or print the ask that carries one as a second line.
#[test]
fn a_late_question_stands_on_top_and_the_ask_that_carries_one_stands_there_once() {
    let next = Next {
        learned: Vec::new(),
        held: Vec::new(),
        unbuilt: Vec::new(),
        unsaid: Vec::new(),
        unconfirmed: Vec::new(),
        undecided: Vec::new(),
        marked: Vec::new(),
        red: Vec::new(),
        unread: Vec::new(),
        taken: Vec::new(),
        own: Vec::new(),
        resting: Vec::new(),
        unanswered: Vec::new(),
        unjudged: Vec::new(),
        rows: Vec::new(),
        behind: None,
        ..every()
    };
    let next = next.asked(vec![
        Waiting {
            mine: true,
            ..question("Q-0001", "M-0001")
        },
        Waiting {
            late: true,
            ..question("Q-0002", "M-0009")
        },
    ]);
    assert_eq!(
        next.to_string(),
        "question: Q-0002 of T-0071/Menu, yours, with the team-lead since 2026-12-18T10:00:00+00:00: Does it go live?\n\
         move: T-0071 https://github.com/o/r/pull/5: review it; merge it; plain\n\
         move: T-0001: answer the question; other\n\
         question: Q-0001 of T-0071/Menu, with you since 2026-12-18T10:00:00+00:00: Does it go live? (co answer \
         Q-0001 <answer>, or --up \"<advice>\")\n\
         ask: M-0002 from dev-4, unanswered\n"
    );
}

/// The author owes a fix once the team lead asked changes and every seat at the head answered. Break: read
/// moves from `turn.notify` alone, and the lead's changes ring nobody.
#[test]
fn an_author_owes_a_fix_after_changes() {
    let desk = Desk::open();
    desk.self_review(HEAD);
    desk.verdict("team-lead", Decision::Changes);
    desk.verdict("security-auditor", Decision::Approve);
    assert_eq!(
        desk.moves("developer"),
        [desk.on_pr("make the changes that are asked for")]
    );
    assert_eq!(desk.moves("team-lead"), []);
}

/// Breaks: name a request to its author that went with its row to whoever is free, and two members mend it; or leave it out
/// once its author took it again, and nobody does.
#[test]
fn an_author_owes_no_fix_of_a_request_that_was_handed_on() {
    let desk = Desk::open();
    let LetGo { taken, row, left } = LetGo::new();
    desk.write("developer", taken.clone());
    desk.write("developer", row);
    desk.self_review(HEAD);
    desk.verdict("team-lead", Decision::Changes);
    desk.verdict("security-auditor", Decision::Approve);
    assert_eq!(
        desk.moves("developer"),
        [desk.on_pr("make the changes that are asked for")]
    );
    desk.write("manager", left);
    assert_eq!(desk.moves("developer"), []);
    desk.write("developer", taken);
    assert_eq!(
        desk.moves("developer"),
        [desk.on_pr("make the changes that are asked for")]
    );
}

/// A branch that no request shows is named by its number: to who judges it, to its author after changes, and to the
/// lead once it may merge. Breaks: name the requests alone; or ask GitHub who merges it, and nobody hears of it.
#[test]
fn a_change_without_a_request_waits_on_its_next_reader() {
    let desk = Desk::open();
    let change: ChangeId = "C-0001".parse().expect("a number");
    let opened = ChangeOpened {
        change,
        repo: pull(URL).repo,
        branch: "brakes".to_owned(),
        base: commit_id("b"),
        head: commit_id(HEAD),
    };
    desk.write("developer", opened);
    let said = Message {
        subject: Subject::Change(change).into(),
        sha: commit_id(HEAD),
        role: "developer".into(),
        required: vec![vec!["security-auditor".to_owned()]].into(),
        name: "dry-developer".to_owned(),
    };
    desk.write("developer", said);
    let owes = |key: &str| -> Vec<String> {
        let moves = desk.moves(key).into_iter();
        let on = moves.filter(|one| one.pr == Some(change.into()));
        on.flat_map(|one| one.why).collect()
    };
    assert_eq!(
        owes("security-auditor"),
        ["your verdict (security-auditor missing)"]
    );
    assert!(owes("team-lead").is_empty());
    let judge = |role: &str, decision| {
        let judged = Verdict {
            subject: Subject::Change(change).into(),
            ..verdict_of(role, decision)
        };
        desk.write(role, judged);
    };
    judge("security-auditor", Decision::Approve);
    judge("team-lead", Decision::Changes);
    assert_eq!(owes("developer"), ["make the changes that are asked for"]);
    judge("team-lead", Decision::Approve);
    assert_eq!(owes("team-lead"), ["your merge"]);
}

/// A seat bound to a required group owes its verdict while the review waits on it.
#[test]
fn a_seat_holder_sees_the_review_waiting_on_it() {
    let desk = Desk::open();
    desk.self_review(HEAD);
    let why = "your verdict (security-auditor, team-lead missing)";
    assert_eq!(desk.moves("security-auditor"), [desk.on_pr(why)]);
    assert_eq!(desk.moves("developer"), []);
}

/// A head that only merged main keeps the approves its base carried: the review moves no seat, and the
/// company repo's merge is the manager's. Break: read the turns with no carry, and the auditor and the lead are asked
/// again.
#[test]
fn a_head_that_only_merged_main_shows_no_review_move() {
    let desk = Desk::open();
    desk.at_merge();
    desk.self_review(MERGED);
    let github = github(ci(MERGED, RollupState::Success, &[]));
    let carried = desk
        .next("security-auditor", Some(&github), &mut MainMerged)
        .expect("the moves");
    assert_eq!(carried, Next::default());
    let merge = desk
        .next("manager", Some(&github), &mut MainMerged)
        .expect("the moves");
    assert_eq!(
        merge.moves,
        [desk.on_pr(&format!("your merge, under {OWNER}'s window"))]
    );
    let uncarried = desk
        .next("security-auditor", Some(&github), &mut NoCarry)
        .expect("the moves");
    assert_eq!(uncarried.moves.len(), 1, "{uncarried}");
}

/// Breaks: show them to every member, count a feature that an open row names or a decision that says what it asks, or
/// leave out the manager's "nothing" that waits for the lead to confirm it.
#[test]
fn the_lead_sees_what_nobody_builds_and_what_nobody_said() {
    let desk = Desk::open();
    let own = desk.folder.root().join(&desk.task);
    let spec = "## Chat\n\n| name | feature | state |\n|---|---|---|\n| Talk | A task has a chat. |  |\n\
                | Files | Pictures open in it. |  |\n";
    fs::write(own.join("spec.md"), spec).expect("the features");
    let plan = "| task | owner | feature | state |\n|---|---|---|---|\n| Room | dev-1 | Talk | open |\n";
    fs::write(own.join("plan.md"), plan).expect("the plan");
    let decision = |id: &str, wanted: &str| {
        format!(
            "{{\"v\":1,\"kind\":\"added\",\"id\":\"{id}\",\"at\":\"{AT}\",\"said\":\"2026-12-17\",\"words\":\"Open them.\",\
             \"settles\":\"Pictures open\",\"task\":\"{}\",\"source\":\"chat:1\",\"supersedes\":\"\",\"wanted\":\"{wanted}\"}}\n",
            desk.task
        )
    };
    let log = desk.folder.root().join("decisions");
    fs::create_dir_all(&log).expect("the ledger's folder");
    let lines = decision("P-0001", "unsaid") + &decision("P-0002", "nothing");
    fs::write(log.join("events.jsonl"), lines).expect("the ledger");

    let lead = desk
        .next("team-lead", None, &mut NoCarry)
        .expect("the moves");
    let other = desk
        .next("developer", None, &mut NoCarry)
        .expect("the moves");

    let unbuilt = Unbuilt {
        task: desk.task.clone(),
        features: vec!["Files".to_owned()],
    };
    let unsaid = Unsaid {
        task: desk.task.clone(),
        id: "P-0001".parse().expect("a decision"),
        settles: "Pictures open".to_owned(),
    };
    let unconfirmed = Unconfirmed {
        task: desk.task.clone(),
        id: "P-0002".parse().expect("a decision"),
        settles: "Pictures open".to_owned(),
        by: None,
    };
    assert_eq!((lead.unbuilt, lead.unsaid), (vec![unbuilt], vec![unsaid]));
    assert_eq!(lead.unconfirmed, [unconfirmed]);
    assert_eq!((other.unbuilt, other.unsaid), (Vec::new(), Vec::new()));
    assert_eq!(other.unconfirmed, []);
}

/// Breaks: name a row that its member took to nobody, and it waits unseen once their chat goes on with another one; name it to
/// another member, once a request is for it, or while it waits for another row or is held; or say that nothing waits.
#[test]
fn a_member_sees_the_rows_that_they_took_and_did_not_begin() {
    let desk = Desk::open();
    desk.hires_the_developer();
    let owner = "dry-developer (took; was free (developer))";
    let plan = format!(
        "| row | owner | after | state |\n|---|---|---|---|\n| **Talk. one** | {owner} | | open |\n\
         | **Files. two** | {owner} | | open |\n| **Roof. three** | {owner} | Files | open |\n\
         | **Door. four** | {owner} | | held (until the wood is dry) |\n"
    );
    fs::write(desk.folder.root().join(&desk.task).join("plan.md"), plan)
        .expect("the plan");
    for row in ["Talk", "Files", "Roof", "Door"] {
        desk.write("developer", takes(row));
    }
    let of = PrRow {
        url: pull(URL).into(),
        row: "Talk".to_owned(),
        beside: Vec::new(),
    };
    desk.write("developer", of);
    let next = |key: &str| desk.next(key, None, &mut NoCarry).expect("the moves");
    let own = next("developer");
    let line = format!(
        "yours: {0}/Files: `co take {0} Files` goes on with it\n",
        desk.task
    );
    assert!(own.to_string().contains(&line), "{own}");
    assert!(!own.to_string().contains("nothing waits"), "{own}");
    let files: Subtask = format!("{}/Files", desk.task).parse().expect("a row");
    assert_eq!(own.own, [files]);
    assert_eq!(next("team-lead").own, []);
}

/// Breaks: leave out a row that waits for its member's own question to the owner, also one with a request, or say that nothing
/// waits; name it to another member; or name it so while it is held for something else too.
#[test]
fn a_member_sees_the_rows_whose_question_they_did_not_put() {
    let desk = Desk::open();
    desk.hires_the_developer();
    let owner = "dry-developer (took; was free (developer))";
    let plan = format!(
        "| row | owner | after | state |\n|---|---|---|---|\n| **Files. one** | {owner} | | open |\n\
         | **Door. two** | {owner} | | held (until the wood is dry) |\n"
    );
    fs::write(desk.folder.root().join(&desk.task).join("plan.md"), plan)
        .expect("the plan");
    for row in ["Files", "Door"] {
        desk.write("developer", takes(row));
        let said = PointAnswered {
            row: row.to_owned(),
            answered: "P-0001.1=changed: a count; why: a list is long"
                .parse()
                .expect("an answer"),
            asked: None,
            difference: None,
        };
        desk.write("developer", said);
    }
    let next = |key: &str| desk.next(key, None, &mut NoCarry).expect("the moves");
    let own = next("developer");
    desk.write(
        "developer",
        PrRow {
            url: pull(URL).into(),
            row: "Files".to_owned(),
            beside: Vec::new(),
        },
    );
    assert_eq!(next("developer").resting, own.resting);
    let line = format!(
        "yours: {0}/Files is held until the owner is asked about P-0001.1: `co point {0} Files \"P-0001.1=<answer>\"`\n",
        desk.task
    );
    assert!(own.to_string().contains(&line), "{own}");
    assert!(!own.to_string().contains("nothing waits"), "{own}");
    assert_eq!((own.own.len(), own.resting.len()), (0, 1), "{own}");
    assert_eq!(next("team-lead").resting, []);
}

/// Breaks: show a take to everybody on the task; show the lead its own, and the manager none; or show each take there ever
/// was.
#[test]
fn a_lead_sees_the_rows_taken_in_the_last_hour() {
    let desk = Desk::open();
    let take = |key: &str, row: &str| {
        let taken = RowTake {
            role: key.to_owned(),
            member: format!("local_{key}"),
            name: format!("dry-{key}"),
            row: row.to_owned(),
            leaves: None,
            repos: Vec::new(),
            word: None,
            said: TakeSaid::default(),
        };
        desk.write(key, taken);
    };
    take("developer", "Talk");
    take("team-lead", "Files");
    let rows = |key: &str| {
        let next = desk.next(key, None, &mut NoCarry);
        next.expect("the moves").rows
    };
    let row = |row: &str| format!("{}/{row}", desk.task);
    assert_eq!(
        rows("team-lead"),
        [row_taken(&row("Talk"), "dry-developer")]
    );
    assert_eq!(rows("manager"), [row_taken(&row("Files"), "dry-team-lead")]);
    assert_eq!(rows("developer"), []);
    desk.folder.clock().pass(Duration::from_secs(60 * 60 + 1));
    assert_eq!(rows("team-lead"), []);
}

/// Breaks: keep an order with a sentence that has no place from the manager, or a row that rests for it from its lead; or show
/// either to another.
#[test]
fn an_order_without_its_word_is_the_managers_and_its_row_the_leads() {
    let desk = Desk::open();
    let plan = "| task | owner | feature | state |\n|---|---|---|---|\n| Room | free (developer) | Talk | open |\n";
    fs::write(desk.folder.root().join(&desk.task).join("plan.md"), plan)
        .expect("the plan");
    let log = desk.folder.root().join("decisions");
    fs::create_dir_all(&log).expect("the ledger's folder");
    let order = format!(
        "{{\"v\":1,\"kind\":\"added\",\"id\":\"P-0001\",\"at\":\"{AT}\",\"said\":\"2026-12-17\",\
         \"words\":\"Open them. Be kind.\",\"settles\":\"Pictures open\",\"task\":\"{}\",\"source\":\"chat:1\",\
         \"supersedes\":\"\",\"owes_word\":true,\"wanted\":{{\"features\":[\"{0}/Talk\"]}}}}\n",
        desk.task
    );
    fs::write(log.join("events.jsonl"), order).expect("the ledger");

    let [manager, lead, other] = ["manager", "team-lead", "developer"]
        .map(|key| desk.next(key, None, &mut NoCarry).expect("the moves"));

    let unplaced = Unplaced {
        order: "P-0001".parse().expect("a decision"),
        sentences: vec![1, 2],
        unconfirmed: Vec::new(),
    };
    assert_eq!(manager.unplaced, [unplaced]);
    assert!(
        manager
            .to_string()
            .contains("no place: P-0001, sentences 1, 2")
    );
    assert_eq!(lead.unplaced, []);
    let [resting] = &lead.unworded[..] else {
        panic!("one row: {:?}", lead.unworded)
    };
    assert_eq!(resting.row.to_string(), format!("{}/Room", desk.task));
    assert!(
        lead.to_string()
            .contains("no work yet: T-0001/Room rests: a sentence of P-0001"),
        "{lead}"
    );
    assert_eq!((other.unworded, other.unplaced), (Vec::new(), Vec::new()));
}

/// Breaks: leave out a difference that waits for a second person, or ask for another place for its sentence meanwhile; name it to whoever gave it or to another; keep it once that one
/// spoke; say to nobody that none is left for it; or refuse everything for a difference whose order names a task that does not read.
#[test]
fn a_second_person_sees_the_older_decision_that_waits_for_them() {
    let desk = Desk::open();
    let log = desk.folder.root().join("decisions");
    fs::create_dir_all(&log).expect("the ledger's folder");
    let added = |id: &str, said: &str, words: &str, reach: &str| {
        format!(
            "{{\"v\":1,\"kind\":\"added\",\"id\":\"{id}\",\"at\":\"{AT}\",\"said\":\"{said}\",\"words\":\"{words}\",\
             \"settles\":\"s\",\"task\":\"{0}\",\"source\":\".tasks/{0}/intake.md:1\",\"supersedes\":\"\",\
             \"reach\":{{\"level\":\"company\",\"ends\":\"replaced\"}}{reach}}}\n",
            desk.task
        )
    };
    let wanted = format!(",\"wanted\":{{\"features\":[\"{}/Talk\"]}}", desk.task);
    let id: DifferenceId = "P-0002/d1".parse().expect("a difference");
    let word = WordGiven {
        order: id.order,
        places: Vec::new(),
        otherwise: vec![Difference {
            id,
            on: On::Sentence("Open them.".to_owned()),
            instead: Instead {
                proposed: "a list".to_owned(),
                why: "they are many".to_owned(),
            },
            rows: Vec::new(),
            not_built: false,
            finding: None,
            by: Some("P-0001=Lists will do; fits: the same".parse().expect("one")),
        }],
        again: Vec::new(),
        same: Vec::new(),
        met: Vec::new(),
        dropped: Vec::new(),
        rows: Vec::new(),
        by: "dry-team-lead".to_owned(),
        at: AT.parse().expect("a time"),
    };
    let unplaced = |log_text: String| {
        fs::write(log.join("events.jsonl"), log_text).expect("the ledger");
        let next = desk.next("manager", None, &mut NoCarry);
        next.expect("the moves").unplaced
    };
    let mut wish = word.clone();
    wish.places = vec![Placed {
        sentence: "Open them.".to_owned(),
        place: Place::NotBuilt(id),
        left: vec!["Open them.".to_owned()],
    }];
    wish.otherwise[0].not_built = true;
    let owing = format!("{wanted},\"owes_word\":true");
    let of_wish = [
        added("P-0001", "2026-11-01", "Lists will do.", ""),
        added("P-0002", "2026-12-17", "Open them. Be kind.", &owing),
        wish.line().line().expect("a line") + "\n",
    ];
    let [open] = &unplaced(of_wish.concat())[..] else {
        panic!("one order")
    };
    assert_eq!(
        (&open.sentences[..], &open.unconfirmed[..]),
        (&[2][..], &[id][..])
    );
    assert!(
        open.to_string()
            .contains("; P-0002/d1 waits for a second person"),
        "{open}"
    );
    let lines = [
        added("P-0001", "2026-11-01", "Lists will do.", ""),
        added("P-0002", "2026-12-17", "Open them.", &wanted),
        word.line().line().expect("a line") + "\n",
    ];
    fs::write(log.join("events.jsonl"), lines.concat()).expect("the ledger");
    let next = |key: &str| desk.next(key, None, &mut NoCarry).expect("the moves");
    assert_eq!(next("manager").older, [id]);
    assert!(
        next("manager")
            .to_string()
            .contains("`co decision confirm P-0002/d1`")
    );
    for key in ["team-lead", "developer"] {
        assert_eq!(next(key).older, [], "{key}");
    }
    let fits = Fits {
        difference: id,
        decision: "P-0001".parse().expect("a decision"),
        doubt: None,
        by: "dry-manager".to_owned(),
        at: AT.parse().expect("a time"),
    };
    let said = fits.line().line().expect("a line") + "\n";
    fs::write(log.join("events.jsonl"), lines.concat() + &said).expect("the ledger");
    assert_eq!(next("manager").older, []);

    // A manager gave it, and its order is of a task that nobody leads, or of none that reads.
    let by_manager = lines.concat().replace("dry-team-lead", "manager");
    let of = |task: &str| {
        let own = format!("\"task\":\"{}\"", desk.task);
        let talk = format!("{}/Talk", desk.task);
        let log_text = by_manager
            .replace(&own, &format!("\"task\":\"{task}\""))
            .replace(&talk, &format!("{task}/Talk"));
        fs::write(log.join("events.jsonl"), log_text).expect("the ledger");
    };
    desk.folder
        .create_up_to("T-0008", "Alone", &session("local_manager"));
    of("T-0008");
    let alone = next("manager");
    assert_eq!(
        (alone.older.len(), alone.unseconded.as_slice()),
        (0, &[id][..])
    );
    assert!(
        alone.to_string().contains("`co decision word P-0002` asks"),
        "{alone}"
    );
    assert_eq!(next("developer").unseconded, []);
    of("T-0099");
    let unread = next("manager");
    assert_eq!((unread.older, unread.unseconded), (Vec::new(), Vec::new()));
}

/// Break: leave out a row with a request whose difference from an order nobody has put to the owner yet.
#[test]
fn a_member_sees_the_row_that_rests_for_a_difference_nobody_asked_about() {
    let desk = Desk::open();
    desk.hires_the_developer();
    let plan = "| row | owner | feature | state |\n|---|---|---|---|\n\
                | Room | dry-developer (took; was free (developer)) | Talk | open |\n";
    fs::write(desk.folder.root().join(&desk.task).join("plan.md"), plan)
        .expect("the plan");
    desk.write("developer", takes("Room"));
    let of = PrRow {
        url: pull(URL).into(),
        row: "Room".to_owned(),
        beside: Vec::new(),
    };
    desk.write("developer", of);
    let order = format!(
        "{{\"v\":1,\"kind\":\"added\",\"id\":\"P-0001\",\"at\":\"{AT}\",\"said\":\"2026-12-17\",\
         \"words\":\"Open them.\",\"settles\":\"Pictures open\",\"task\":\"{}\",\"source\":\"chat:1\",\
         \"supersedes\":\"\",\"wanted\":{{\"features\":[\"{0}/Talk\"]}}}}\n",
        desk.task
    );
    let room: Subtask = format!("{}/Room", desk.task).parse().expect("a row");
    let word = WordGiven {
        order: "P-0001".parse().expect("a decision"),
        places: Vec::new(),
        otherwise: vec![Difference {
            id: "P-0001/d1".parse().expect("a difference"),
            on: On::Sentence("Open them.".to_owned()),
            instead: Instead {
                proposed: "a list".to_owned(),
                why: "they are many".to_owned(),
            },
            rows: vec![room.clone()],
            not_built: false,
            finding: None,
            by: None,
        }],
        again: Vec::new(),
        same: Vec::new(),
        met: Vec::new(),
        dropped: Vec::new(),
        rows: Vec::new(),
        by: "dry-lead".to_owned(),
        at: AT.parse().expect("a time"),
    };
    let word = word.line().line().expect("a line");
    let log = desk.folder.root().join("decisions");
    fs::create_dir_all(&log).expect("the ledger's folder");
    fs::write(log.join("events.jsonl"), format!("{order}{word}\n")).expect("the ledger");

    let next = desk
        .next("developer", None, &mut NoCarry)
        .expect("the moves");
    let [resting] = &next.resting[..] else {
        panic!("one row: {next}")
    };
    assert_eq!(resting.row, room);
    assert!(
        resting.wait.contains("is not asked about P-0001/d1 yet"),
        "{next}"
    );
}

/// The manager sees each of the owner's lines in the intake that no decision holds. Breaks: show them to the lead, or
/// leave out a line because a decision of another task cites the same line number.
#[test]
fn the_manager_sees_the_owners_lines_no_decision_holds() {
    let desk = Desk::open();
    let own = desk.folder.root().join(&desk.task);
    let intake = format!(
        "- **{OWNER}, 2026-12-17T10:00Z, chat:** \"Open them.\"\n- **{OWNER}, 2026-12-17T10:05Z, chat:** \"Build \
         each branch.\"\n"
    );
    fs::write(own.join("intake.md"), intake).expect("the intake");
    let decision = |id: &str, task: &str, words: &str| {
        format!(
            "{{\"v\":1,\"kind\":\"added\",\"id\":\"{id}\",\"at\":\"{AT}\",\"said\":\"2026-12-17T10:00Z\",\
             \"words\":\"{words}\",\"settles\":\"Pictures open\",\"task\":\"{task}\",\
             \"source\":\".tasks/{task}/intake.md:1\",\"supersedes\":\"\"}}\n"
        )
    };
    let log = desk.folder.root().join("decisions");
    fs::create_dir_all(&log).expect("the ledger's folder");
    let lines = decision("P-0001", &desk.task, "Open them.")
        + &decision("P-0002", "T-0999", "Other words.");
    fs::write(log.join("events.jsonl"), lines).expect("the ledger");

    let manager = desk.next("manager", None, &mut NoCarry).expect("the moves");
    let lead = desk
        .next("team-lead", None, &mut NoCarry)
        .expect("the moves");

    let undecided = Undecided {
        task: desk.task.clone(),
        source: format!(".tasks/{}/intake.md:2", desk.task),
        words: "Build each branch.".to_owned(),
        mark: None,
    };
    assert_eq!(manager.undecided, [undecided]);
    assert_eq!(lead.undecided, []);
}

/// A line said to hold no decision waits for the task's lead, with its words beside those of the decision it is said to
/// confirm, and stays with the manager until the lead confirms it. Breaks: take it off the manager's list at the first
/// word; show it to a developer; or leave out the words of the decision.
#[test]
fn a_line_said_to_hold_no_decision_waits_for_the_lead() {
    let desk = Desk::open();
    let intake = format!("- **{OWNER}, 2026-12-17T10:00Z, chat:** \"Yes, do it.\"\n");
    let own = desk.folder.root().join(&desk.task);
    fs::write(own.join("intake.md"), intake).expect("the intake");
    let source = format!(".tasks/{}/intake.md:1", desk.task);
    let rows = [
        format!(
            r#"{{"v":1,"kind":"added","id":"P-0001","at":"{AT}","said":"2026-12-16","words":"Open them in place.","settles":"Pictures open","task":"{}","source":"chat:1","supersedes":""}}"#,
            desk.task
        ),
        format!(
            r#"{{"v":1,"kind":"plain","source":"{source}","because":"confirms P-0001","by":"ada","at":"{AT}"}}"#
        ),
        format!(
            r#"{{"v":1,"kind":"agreed","source":"{source}","by":"bea","at":"{AT}"}}"#
        ),
    ];
    let log = desk.folder.root().join("decisions");
    fs::create_dir_all(&log).expect("the ledger's folder");
    let seen = |rows: &[String]| {
        fs::write(log.join("events.jsonl"), rows.join("\n") + "\n").expect("the ledger");
        ["team-lead", "manager", "developer"].map(|key| {
            let next = desk.next(key, None, &mut NoCarry).expect("the moves");
            (next.marked, next.undecided)
        })
    };

    let mark = Mark {
        because: "confirms P-0001".parse().expect("a reason"),
        by: "ada".to_owned(),
    };
    let marked = Marked {
        task: desk.task.clone(),
        source: source.clone(),
        words: "Yes, do it.".to_owned(),
        mark: mark.clone(),
        beside: Some("Open them in place.".to_owned()),
    };
    let waits = Undecided {
        task: desk.task.clone(),
        source,
        words: "Yes, do it.".to_owned(),
        mark: Some(mark),
    };
    let none = || (Vec::new(), Vec::new());
    assert_eq!(
        seen(&rows[..2]),
        [
            (vec![marked], Vec::new()),
            (Vec::new(), vec![waits]),
            none()
        ]
    );
    assert_eq!(seen(&rows), [none(), none(), none()]);
}

/// A line that the manager of a task without a team lead said to hold no decision waits for each other manager, off
/// the task too, who sees none of its lines that nobody spoke of. Breaks: show it to the task's own managers alone;
/// or show a manager off the task every line that no decision holds.
#[test]
fn a_line_marked_in_a_task_without_a_lead_waits_for_a_manager_off_it() {
    let desk = Desk::open();
    let task = desk.folder.create("No lead", &session("local_manager")).id;
    desk.folder.create("Another", &session("local_second"));
    let intake = format!(
        "- **{OWNER}, 2026-12-17T10:00Z, chat:** \"Can it wait?\"\n\
         - **{OWNER}, 2026-12-17T10:05Z, chat:** \"Build it.\"\n"
    );
    fs::write(desk.folder.root().join(&task).join("intake.md"), intake)
        .expect("the intake");
    let source = format!(".tasks/{task}/intake.md:1");
    let row = format!(
        r#"{{"v":1,"kind":"plain","source":"{source}","because":"question","by":"local_manager","at":"{AT}"}}"#
    );
    let log = desk.folder.root().join("decisions");
    fs::create_dir_all(&log).expect("the ledger's folder");
    fs::write(log.join("events.jsonl"), row + "\n").expect("the ledger");

    let next = desk.next("second", None, &mut NoCarry).expect("the moves");
    let marked = Marked {
        task,
        source,
        words: "Can it wait?".to_owned(),
        mark: Mark {
            because: Because::Question,
            by: "local_manager".to_owned(),
        },
        beside: None,
    };
    assert_eq!((next.marked, next.undecided), (vec![marked], Vec::new()));
}

/// CI red at the head of a move's PR shows; passed at the head, and a red of jobs GitHub never started for the
/// account's billing, do not. Break: call any FAILURE red, and every PR reads red under a billing stop.
#[test]
fn red_at_the_head_shows_and_a_billing_refusal_does_not() {
    let desk = Desk::open();
    let red = github(ci(HEAD, RollupState::Failure, &["Tests"]));
    let next = desk
        .next("developer", Some(&red), &mut NoCarry)
        .expect("the moves");
    assert_eq!(next.red, [pull(URL)]);
    let passed = github(ci(HEAD, RollupState::Success, &[]));
    let next = desk
        .next("developer", Some(&passed), &mut NoCarry)
        .expect("the moves");
    assert_eq!((next.red, next.unread), (Vec::new(), Vec::new()));
    let refused = github(Ci {
        refused: vec!["Tests".into()],
        ..ci(HEAD, RollupState::Failure, &["Tests"])
    });
    let next = desk
        .next("developer", Some(&refused), &mut NoCarry)
        .expect("the moves");
    assert_eq!(next.red, []);
    let unstarted = github(Ci {
        unstarted: vec!["Tests".into()],
        ..ci(HEAD, RollupState::Failure, &["Tests"])
    });
    let next = desk
        .next("developer", Some(&unstarted), &mut NoCarry)
        .expect("the moves");
    assert_eq!(next.red, [pull(URL)]);
}

/// A PR whose CI or merge state GitHub did not tell prints as unread, never as passed or as nobody's move. Break: fold
/// a failed read into an empty answer, and the author's red PR reads passed.
#[test]
fn a_pr_github_did_not_tell_is_unread() {
    let desk = Desk::open();
    let failing = FakeGitHub {
        failing: [Batch::Checks].into(),
        ..github(ci(HEAD, RollupState::Failure, &["Tests"]))
    };
    let next = desk
        .next("developer", Some(&failing), &mut NoCarry)
        .expect("the moves");
    let unread = Unread {
        task: desk.task.clone(),
        pr: pull(URL),
        unknown: Unknown::Ci,
    };
    assert_eq!((next.red, next.unread), (Vec::new(), vec![unread.clone()]));
    let unlisted = FakeGitHub {
        ci: [].into(),
        ..github(ci(HEAD, RollupState::Success, &[]))
    };
    let next = desk
        .next("developer", Some(&unlisted), &mut NoCarry)
        .expect("the moves");
    assert_eq!(next.unread, [unread]);

    desk.at_merge();
    let untold = FakeGitHub {
        failing: [Batch::MergeStates].into(),
        ..github(ci(HEAD, RollupState::Success, &[]))
    };
    let next = desk
        .next("developer", Some(&untold), &mut NoCarry)
        .expect("the moves");
    let unread = Unread {
        task: desk.task,
        pr: pull(URL),
        unknown: Unknown::Merge,
    };
    assert_eq!((next.moves, next.unread), (Vec::new(), vec![unread]));
}

/// Break: judge by the repo alone, and the manager is told to merge what the owner merges; take files GitHub did not
/// list for the company's, or for the owner's, and the report guesses; read them for a member who merges nothing; or
/// judge without the checks its approves say, and nobody merges what the auditor cleared; or without its task, and the
/// manager is told to merge what the task asks the owner about.
#[test]
fn a_pr_at_merge_is_the_managers_by_its_files_and_unread_without_them() {
    let desk = Desk::open();
    desk.at_merge();
    let next = |files: Option<&str>, key: &str| {
        let mut github = github(ci(HEAD, RollupState::Success, &[]));
        github.files = files
            .map(|path| (URL.to_owned(), vec![path.to_owned()]))
            .into_iter()
            .collect();
        desk.next(key, Some(&github), &mut NoCarry)
            .expect("the moves")
    };
    let merge = desk.on_pr(&format!("your merge, under {OWNER}'s window"));
    assert_eq!(
        next(Some("src/lib.rs"), "manager").moves,
        slice::from_ref(&merge)
    );
    assert_eq!(next(Some("build/routing.toml"), "manager"), Next::default());
    let unlisted = next(None, "manager");
    let unread = Unread {
        task: desk.task.clone(),
        pr: pull(URL),
        unknown: Unknown::Files,
    };
    assert_eq!(
        (unlisted.moves, unlisted.unread),
        (Vec::new(), vec![unread])
    );
    assert_eq!(next(None, "developer"), Next::default());
    let cleared = Verdict {
        checks: vec!["not-critical".to_owned()],
        ..verdict_of("security-auditor", Decision::Approve)
    };
    desk.write("security-auditor", cleared);
    assert_eq!(next(Some("build/routing.toml"), "manager").moves, [merge]);
    let asks = MergesWithoutOwner {
        on: false,
        decision: None,
        word: None,
    };
    desk.write("developer", asks);
    assert_eq!(next(Some("src/lib.rs"), "manager"), Next::default());
}

/// Whether a PR merges moves its author and its manager alone. Break: tell every member whose move is open; or take an
/// author who left for the one who mends it, and the lead hears of none.
#[test]
fn an_untold_merge_is_unread_for_its_author_and_its_manager_alone() {
    let desk = Desk::open();
    desk.at_merge();
    let untold = FakeGitHub {
        failing: [Batch::MergeStates].into(),
        ..github(ci(HEAD, RollupState::Success, &[]))
    };
    let unread = |key: &str| {
        let next = desk
            .next(key, Some(&untold), &mut NoCarry)
            .expect("the moves");
        next.unread
            .iter()
            .any(|unread| unread.unknown == Unknown::Merge)
    };
    for key in ["developer", "manager"] {
        assert!(unread(key), "{key}");
    }
    for key in ["security-auditor", "team-lead"] {
        assert!(!unread(key), "{key}");
    }
    let staff = [
        hired(AT, "local_developer", "dev-1", "developer"),
        fired(AT, "dev-1"),
    ];
    let store = desk.folder.store();
    store
        .write(|write| write.add_lines(FOLDER, &staff, "staff"))
        .expect("a roster");
    assert!(unread("team-lead"), "its author left");
}

/// A PR whose carry GitHub does not tell prints as unread to its author and is nobody's move. Break: take the failed
/// read for nothing carried, and the auditor is asked for a verdict it gave.
#[test]
fn a_pr_whose_carry_github_did_not_tell_is_unread() {
    let desk = Desk::open();
    desk.at_merge();
    desk.self_review(MERGED);
    let github = FakeGitHub {
        parents_fail: true,
        activities: Default::default(),
        ..github(ci(MERGED, RollupState::Success, &[]))
    };
    let cache = TempDir::new().expect("a folder");
    let mut carry = Carry::new(&github, Known::new(cache.path()), Carry::monotonic());
    let unread = Unread {
        task: desk.task.clone(),
        pr: pull(URL),
        unknown: Unknown::Carry,
    };
    let next = desk
        .next("developer", Some(&github), &mut carry)
        .expect("the moves");
    assert_eq!((next.moves, next.unread), (Vec::new(), vec![unread]));
    let next = desk
        .next("security-auditor", Some(&github), &mut carry)
        .expect("the moves");
    assert_eq!(next.moves, []);
}

/// A member's open items, the same for each member.
struct Items(Vec<Item>);

impl Answer<OpenRoute> for Items {
    fn answer(&self, _: &Asking, (): ()) -> Result<Vec<Item>, Refusal> {
        Ok(self.0.clone())
    }
}

impl Answer<HoldsRoute> for Items {
    fn answer(&self, _: &Asking, _: Vec<PullRequestRef>) -> Result<Vec<HeldPr>, Refusal> {
        Ok(Vec::new())
    }
}

/// Breaks, each in turn: ask no hold, and the manager is told to merge it; tell its author nothing; tell every member;
/// or take holds that were not read for none.
#[test]
fn a_held_pr_is_nobodys_merge_and_its_manager_and_author_hear_who_holds_it() {
    let mut desk = Desk::open();
    desk.at_merge();
    let next = |desk: &Desk, key: &str| {
        let github = github(ci(HEAD, RollupState::Success, &[]));
        desk.next(key, Some(&github), &mut NoCarry)
            .expect("the moves")
    };
    desk.holds = Ok(vec![hold(URL)]);
    let held = Next {
        held: vec![Halted {
            task: desk.task.clone(),
            hold: hold(URL),
        }],
        ..Next::default()
    };
    for key in ["manager", "developer"] {
        assert_eq!(next(&desk, key), held, "{key}");
    }
    assert_eq!(next(&desk, "team-lead"), Next::default());
    desk.holds = Err(Refusal::new("the daemon did not answer"));
    let unread = next(&desk, "manager");
    assert_eq!(
        (unread.moves, unread.unread[0].unknown),
        (Vec::new(), Unknown::Holds)
    );
    desk.holds = Ok(Vec::new());
    let merge = desk.on_pr(&format!("your merge, under {OWNER}'s window"));
    assert_eq!(next(&desk, "manager").moves, [merge]);
}

/// What the daemon reads of the marks on a member's messages.
struct Taken(Vec<TakenBy>);

impl Takers for Taken {
    fn taken(&self, _: &str) -> Result<Vec<TakenBy>, Refusal> {
        Ok(self.0.clone())
    }
}

const RESEARCH: &str = "manager/research/T-0001/Menu";

/// A question waits at [`RESEARCH`].
struct OneResearch;

impl WaitingQuestions for OneResearch {
    fn unanswered(&self, _: &str) -> Result<Vec<Action>, Refusal> {
        Ok(vec![RESEARCH.parse().map_err(Refusal::of)?])
    }
}

/// The questions that wait do not read.
struct UnreadResearch;

impl WaitingQuestions for UnreadResearch {
    fn unanswered(&self, _: &str) -> Result<Vec<Action>, Refusal> {
        Err(Refusal::new("a move does not read"))
    }
}

impl Desk {
    /// What answers `co next`, with its records below `cache`.
    fn nexts(&self, cache: &Path, standings: &Arc<OpenRequests>) -> Nexts {
        Nexts {
            store: Arc::clone(self.folder.shared().reading()),
            staff: Arc::new(KeptStaff::of(Arc::clone(self.folder.shared().reading()))),
            settings: settings(StaffLimits::default()),
            standings: Arc::clone(standings),
            movers: Arc::new(FoundLast::of(None)),
            holds: Arc::new(Items(Vec::new())),
            items: Arc::new(Items(vec![item("M-0008", true)])),
            questions: Arc::new(OneQuestion),
            raised: Arc::new(OneQuestion),
            ledger: KeptLedger::of(Arc::clone(self.folder.shared().reading())),
            taken: Arc::new(Taken(vec![taken("M-0009", "dev-9")])),
            unanswered: Arc::new(OneResearch),
            records: Records {
                folder: cache.join("none"),
            },
        }
    }
}

/// The daemon answers `co next` from its last look, as a process with a carry of its own reads it, and asks GitHub
/// nothing, however long ago the look was: neither a `co next` nor a `co queue` after it compares two commits again.
/// Break: read the checks, a merge state or a carry at the ask, leave out that nothing is
/// read yet, or refuse the whole answer where the questions of others do not read.
#[test]
fn an_ask_after_a_look_asks_github_nothing() {
    let desk = Desk::open();
    for role in REQUIRED {
        desk.verdict(role, Decision::Approve);
    }
    desk.self_review(MERGED);
    let mut github = FakeGitHub {
        compare_any: Some(Compare {
            files: Vec::new(),
            merge_base: String::new(),
        }),
        ..github(ci(MERGED, RollupState::Success, &[]))
    };
    github.add(URL, MERGED, &["src/lib.rs"]);
    let github = Arc::new(github);
    let cache = TempDir::new().expect("a folder");
    let mut own = Carry::new(&*github, Known::new(cache.path()), Carry::monotonic());
    let alone = desk
        .next("manager", Some(&*github), &mut own)
        .expect("the moves");
    assert_eq!(
        alone.moves,
        [desk.on_pr(&format!("your merge, under {OWNER}'s window"))]
    );

    let compares = || {
        let asked = github.asked.lock().expect("the reads");
        asked
            .iter()
            .filter(|one| matches!(one, Asked::Compare(..)))
            .count()
    };
    let clock = Arc::new(Mutex::new(Duration::ZERO));
    let time = Arc::clone(&clock);
    let carry = Arc::new(KeptCarry::new(
        github.clone(),
        Known::new(cache.path()),
        Box::new(move || *time.lock().expect("no panic")),
    ));
    let standings = Arc::new(OpenRequests::of(room(cache.path())));
    let nexts = desk.nexts(cache.path(), &standings);
    let queues = Queues {
        store: Arc::clone(desk.folder.shared().reading()),
        standings: standings.clone(),
        settings: settings(StaffLimits::default()),
    };
    let manager = Asking {
        name: member_name("manager"),
        member: "local_manager".parse().expect("a session"),
        session: "local_manager".parse().expect("a session"),
    };
    let next = |nexts: &Nexts| {
        Answer::<NextRoute>::answer(nexts, &manager, ()).expect("the moves")
    };
    let unlooked = next(&nexts);
    assert_eq!(
        (unlooked.behind, unlooked.unread),
        (Some(Behind::Starting), Vec::new())
    );
    assert_eq!(
        queues.serve(()).expect("the queue").behind,
        Some(Behind::Starting)
    );

    let before = compares();
    let reading = github.clone();
    let looks = RequestSources {
        store: Arc::clone(desk.folder.shared().reading()),
        settings: configured(desk.config.clone(), StaffLimits::default()),
        github: github.clone(),
        carry,
        checks: Box::new(move |prs| reading.checks(prs)),
    };
    standings
        .look(&looks, &KeptFiles::default())
        .expect("a look");
    assert!(compares() > before, "the look compares");
    // What the look read of GitHub is no longer fresh.
    *clock.lock().expect("no panic") = FRESH;
    github.asked.lock().expect("the reads").clear();
    github.batched.lock().expect("the reads").clear();
    let first = next(&nexts);
    let looks_before = Used::so_far().looks;
    let again = next(&nexts);
    assert_eq!(
        Used::so_far().looks,
        looks_before,
        "unchanged store needs no stamp look"
    );
    assert_eq!(again, first);
    assert_eq!(
        (&first.moves, first.questions.len(), first.asks.len()),
        (&alone.moves, 1, 0)
    );
    assert_eq!(
        (&first.taken, first.behind),
        (&vec![taken("M-0009", "dev-9")], None)
    );
    assert!(
        first.to_string().contains(&format!("`co take {RESEARCH}`")),
        "{first}"
    );
    assert_eq!(next(&nexts), first);
    assert!(github.asked.lock().expect("the reads").is_empty());
    assert!(github.batched.lock().expect("the reads").is_empty());
    let queue = queues.serve(()).expect("the queue");
    assert_eq!(
        queue,
        Queued::default(),
        "nothing waits, and nothing is untold or old"
    );
    assert!(github.asked.lock().expect("the reads").is_empty());
    let unread = Nexts {
        unanswered: Arc::new(UnreadResearch),
        ..nexts
    };
    let without = Next {
        unanswered: Vec::new(),
        ..first
    };
    assert_eq!(next(&unread), without);
}

/// Before the first look one line says how many requests are untold. Each that GitHub does not tell of then has a line of
/// its own, once, and one line says that all are told.
///
/// Breaks: log a request at each ask for a member's moves; or at each look; or leave out one that a look leaves untold.
#[test]
fn a_request_that_github_did_not_tell_of_is_logged_once() {
    let desk = Desk::open();
    desk.at_merge();
    desk.self_review(MERGED);
    let cache = TempDir::new().expect("a folder");
    let standings = Arc::new(OpenRequests::of(room(cache.path())));
    let look = |parents_fail: bool| {
        // The parents come with the ends of all requests, and by a question of their own where those fail.
        let failing = parents_fail.then_some(Batch::Tips).into_iter().collect();
        let mut github = FakeGitHub {
            failing,
            parents_fail,
            parents_of: BTreeMap::from([(MERGED.to_owned(), vec![HEAD.to_owned()])]),
            compare_any: Some(Compare {
                files: Vec::new(),
                merge_base: String::new(),
            }),
            ..github(ci(MERGED, RollupState::Success, &[]))
        };
        github.add(URL, MERGED, &["src/lib.rs"]);
        let github = Arc::new(github);
        let reading = github.clone();
        let known = TempDir::new().expect("a folder");
        let looks = RequestSources {
            store: Arc::clone(desk.folder.shared().reading()),
            settings: configured(desk.config.clone(), StaffLimits::default()),
            github: github.clone(),
            carry: Arc::new(KeptCarry::new(
                github,
                Known::new(known.path()),
                Carry::monotonic(),
            )),
            checks: Box::new(move |prs| reading.checks(prs)),
        };
        let ((), said) = Warnings::during(|| {
            standings
                .look(&looks, &KeptFiles::default())
                .expect("a look")
        });
        let said = said
            .lines()
            .filter(|line| line.contains("co_watch::standings: "));
        said.map(str::to_owned).collect::<Vec<_>>()
    };
    let first = look(true);
    let [starting, untold] = &first[..] else {
        panic!("{first:?}")
    };
    assert!(
        starting.contains("INFO")
            && starting.ends_with("until GitHub told it requests=1"),
        "{starting}"
    );
    assert!(
        untold.contains("WARN") && untold.ends_with(&format!("pr={URL}")),
        "{untold}"
    );
    let told = standings.told();
    let (next, said) =
        Warnings::during(|| desk.answer("developer", Some(&told)).expect("the moves"));
    assert_eq!(next.unread[0].unknown, Unknown::Carry);
    assert_eq!(said, "");
    assert_eq!(look(true), Vec::<String>::new());
    let all = look(false);
    assert!(
        all.len() == 1 && all[0].ends_with("GitHub told of each open request requests=1"),
        "{all:?}"
    );
    assert_eq!(look(false), Vec::<String>::new());
}

/// Break: list a draft among what waits for a role.
#[test]
fn a_draft_waits_for_no_role() {
    let desk = Desk::open();
    desk.self_review(HEAD);
    let waiting = |draft: bool| {
        let running = Ci {
            draft,
            ..ci(HEAD, RollupState::Pending, &[])
        };
        let mut github = github(running);
        github.add(URL, HEAD, &["src/lib.rs"]);
        let github = Arc::new(github);
        let cache = TempDir::new().expect("a folder");
        let standings = Arc::new(OpenRequests::of(room(cache.path())));
        let looks = desk.request_sources(&github, cache.path());
        standings
            .look(&looks, &KeptFiles::default())
            .expect("a look");
        let queues = Queues {
            store: Arc::clone(desk.folder.shared().reading()),
            standings,
            settings: settings(StaffLimits::default()),
        };
        let queue = queues.serve(()).expect("the queue").queue;
        queue
            .lines
            .iter()
            .map(|line| line.waiting.len())
            .sum::<usize>()
    };
    assert_eq!([waiting(false) > 0, waiting(true) > 0], [true, false]);
}

/// Breaks, each in turn: keep no list; keep it at another head, or past the hour; keep a list that was not read.
#[test]
fn a_prs_files_are_read_once_for_a_head_and_an_hour() {
    let table = Desk::open().config.approvals.merge;
    let pr = URL.parse().expect("a PR link");
    let kept = KeptFiles::default();
    let company = |files: Option<&str>, head: &str, minute: u64| {
        let mut github = github(ci(HEAD, RollupState::Success, &[]));
        github.files = files
            .map(|path| (URL.to_owned(), vec![path.to_owned()]))
            .into_iter()
            .collect();
        let judge = Judge {
            table: &table,
            github: &github,
        };
        let now = Stopped.now() + Duration::from_secs(60 * minute);
        let ruling = kept.ruling(
            &judge,
            (&pr, Some(&commit_id(head))),
            (&Said::default(), &NoReviews),
            now,
        );
        ruling.ok().map(|ruling| ruling == Ruling::Company)
    };
    let (ours, owners) = (Some("src/lib.rs"), Some("build/routing.toml"));
    assert_eq!(company(None, HEAD, 0), None);
    assert_eq!(company(ours, HEAD, 0), Some(true));
    assert_eq!(company(owners, HEAD, 59), Some(true));
    assert_eq!(company(owners, HEAD, 60), Some(false));
    assert_eq!(company(ours, MERGED, 60), Some(true));
}

/// A PR GitHub reports merged waits on co's sync, and one the task records settled is nobody's: neither is a move.
#[test]
fn a_merged_pr_drops() {
    let desk = Desk::open();
    desk.at_merge();
    let merged = FakeGitHub {
        merge_state: [(
            URL.to_owned(),
            MergeState {
                state: PrState::Merged,
                ..open_state(MergeStatus::Unknown)
            },
        )]
        .into(),
        ..github(ci(HEAD, RollupState::Success, &[]))
    };
    let next = desk
        .next("manager", Some(&merged), &mut NoCarry)
        .expect("the moves");
    assert_eq!(next.moves, []);
    let settled = PrSettled {
        url: pull(URL).into(),
        state: PrState::Merged,
    };
    desk.write("developer", settled);
    let next = desk.next(
        "manager",
        Some(&github(ci(HEAD, RollupState::Success, &[]))),
        &mut NoCarry,
    );
    assert_eq!(next.expect("the moves").moves, []);
}

/// A PR GitHub cannot rebase is its author's to open again only where the repo merges by rebase alone.
#[test]
fn an_unrebaseable_pr_is_its_authors_only_where_the_repo_rebases_alone() {
    let desk = Desk::open();
    desk.at_merge();
    let unrebaseable = |rebase_alone: bool| {
        let mut github = github(ci(HEAD, RollupState::Success, &[]));
        if let Some(state) = github.merge_state.get_mut(URL) {
            state.rebaseable = false;
            state.methods = MergeMethods {
                rebase: true,
                merge: !rebase_alone,
                squash: false,
            };
        }
        github
    };
    let rebased = unrebaseable(true);
    let next = desk
        .next("developer", Some(&rebased), &mut NoCarry)
        .expect("the moves");
    let why = "open it again from main with its own commits: GitHub cannot rebase it";
    assert_eq!(next.moves, [desk.on_pr(why)]);
    let merged = unrebaseable(false);
    let next = desk
        .next("manager", Some(&merged), &mut NoCarry)
        .expect("the moves");
    assert_eq!(
        next.moves,
        [desk.on_pr(&format!("your merge, under {OWNER}'s window"))]
    );
}

/// The asks of the queue and the closed tasks it holds the member to print; its unread messages do not, since
/// `co msg inbox` lists those. Break: drop the queue's closed tasks, and a member whose Stop hook holds on an owed answer
/// reads "nothing waits on you".
#[test]
fn only_the_queues_asks_and_owed_answers_print() {
    let desk = Desk::open();
    let reads = Reads {
        store: desk.folder.store(),
        staff: None,
        limits: &StaffLimits::default(),
        build: desk.folder.build(),
        asks_word: false,
        told: None,
        movers: None,
        conflicts: Some(&ConflictsTold::default()),
        ledger: None,
        holds: &|_| Ok(Vec::new()),
        questions: &|_| Ok(TaskQuestions::default()),
    };
    let learned = Item::Learned {
        task: task("T-0073"),
    };
    let queue = vec![item("M-0007", false), item("M-0008", true), learned];
    let next = Next::of("local_architect", &reads, queue).expect("the moves");
    assert_eq!(
        (&next.asks, &next.learned),
        (&vec![item("M-0008", true)], &vec![task("T-0073")])
    );
    assert_eq!(
        next.to_string(),
        "ask: M-0008 from dev-4, unanswered\n\
         learned: T-0073: say what you learned (co memory learned T-0073 <N-… or nothing>)\n"
    );
}

/// Break: count only who left as gone, and what the lead and the author owe waits on members who are off.
#[test]
fn what_a_member_who_is_off_owes_waits_on_who_runs_the_task() {
    let mut desk = Desk::open();
    desk.self_review(HEAD);
    desk.verdict("team-lead", Decision::Changes);
    desk.verdict("security-auditor", Decision::Approve);
    let staff = [
        hired(AT, "local_developer", "dry-developer", "developer"),
        hired(AT, "local_team-lead", "dry-team-lead", "team-lead"),
    ];
    let store = desk.folder.store();
    store
        .write(|write| write.add_lines(FOLDER, &staff, "staff"))
        .expect("a roster");
    let owed = |desk: &Desk| {
        ["developer", "team-lead", "manager"].map(|key| desk.moves(key).len())
    };
    assert_eq!(owed(&desk), [1, 0, 0]);

    desk.limits = off("dry-developer");
    assert_eq!(owed(&desk), [0, 1, 0]);
    desk.limits.limits.extend(off("dry-team-lead").limits);
    assert_eq!(owed(&desk), [0, 0, 1]);
}

/// Breaks: show them to the author alone, or to every member of the task; or take a record that does not read for one
/// without a conflict; or list one its author has not heard of.
#[test]
fn a_conflict_waits_on_the_author_and_on_the_team_lead() {
    let conflict = Conflict {
        files: vec!["src/lib.rs".to_owned()],
        more: 0,
        cause: None,
        since: "2026-12-17T10:00:00Z".parse().expect("a moment"),
        noticed: false,
        untold: false,
    };
    let told = |untold| {
        let request = Request {
            base: "main".to_owned(),
            branch: None,
            head: HEAD.parse().expect("a commit"),
            draft: false,
            clean: None,
            tried: None,
            conflict: Some(Conflict {
                untold,
                ..conflict.clone()
            }),
            meets: BTreeMap::new(),
        };
        Some(ConflictsTold(
            [(URL.parse().expect("a link"), request)].into(),
        ))
    };
    let mut desk = Desk {
        conflicts: told(false),
        ..Desk::open()
    };
    let shown = |desk: &Desk, key: &str| {
        let next = desk.next(key, None, &mut NoCarry).expect("the moves");
        assert!(!next.conflicts_unread);
        next.conflicts
    };
    let lines: Vec<String> = shown(&desk, "developer")
        .iter()
        .map(ToString::to_string)
        .collect();
    assert_eq!(
        lines,
        [format!(
            "{}: {URL}, local_developer mends it, since 2026-12-17 10:00 UTC",
            desk.task
        )]
    );
    assert_eq!(shown(&desk, "team-lead"), shown(&desk, "developer"));
    assert_eq!(shown(&desk, "security-auditor"), []);
    let LetGo { taken, row, left } = LetGo::new();
    desk.write("developer", taken.clone());
    desk.write("developer", row);
    desk.write("developer", left);
    assert_eq!(shown(&desk, "developer"), [], "it was let go");
    desk.write("developer", taken);
    assert_eq!(shown(&desk, "developer"), shown(&desk, "team-lead"));
    desk.conflicts = told(true);
    assert_eq!(
        (shown(&desk, "developer"), shown(&desk, "team-lead")),
        (Vec::new(), Vec::new())
    );
    desk.conflicts = None;
    let unread = desk
        .next("developer", None, &mut NoCarry)
        .expect("the moves");
    assert_eq!((unread.conflicts.len(), unread.conflicts_unread), (0, true));
    assert!(
        unread
            .to_string()
            .ends_with("unread: the conflicts of the open requests\n"),
        "{unread}"
    );
}

/// A session on no task and not on the staff has nothing that can wait on it.
#[test]
fn a_stranger_is_refused() {
    let desk = Desk::open();
    let found = desk.next("stranger", None, &mut NoCarry);
    assert!(
        matches!(&found, Err(NextError::Stranger(who)) if who == "local_stranger"),
        "{found:?}"
    );
    assert_eq!(
        NextError::Stranger("local_stranger".to_owned()).to_string(),
        "session local_stranger is neither on the staff nor a member of an open task, so nothing waits on it"
    );
    assert_eq!(
        desk.next("architect", None, &mut NoCarry)
            .expect("the moves"),
        Next::default()
    );
}

/// A read that fails leaves what was told before with its age, never an empty answer. Break: take the failed read for
/// nothing told, and the author's red request reads as unread; date it by the failed look, and it reads as fresh; ask
/// again at once; or forget the event that came with it.
#[test]
fn a_failed_look_keeps_what_was_told_and_its_time() {
    let mut desk = Desk::open();
    desk.at_merge();
    let red = github(ci(HEAD, RollupState::Failure, &["Tests"]));
    let first = desk.look(&red, &mut NoCarry, &Told::default(), &MovedRepos::default());
    assert_eq!(first.at(), Some(Stopped.now()));
    let failing = FakeGitHub {
        failing: [Batch::Checks, Batch::MergeStates].into(),
        ..github(ci(HEAD, RollupState::Success, &[]))
    };
    let moved = moved(Kind::CheckSuite);
    let later = Stopped.now() + Duration::from_secs(180);
    desk.now = later;
    let second = desk.look(&failing, &mut NoCarry, &first, &moved);
    assert_eq!(second.at(), first.at());
    let standing = second.of(&pull(URL)).expect("the request");
    assert!(standing.ci.as_ref().is_some_and(Ci::red));
    let state = standing.merge.as_ref().map(|merge| merge.state.status);
    assert_eq!(state, Some(MergeStatus::Clean));
    // What failed is left alone for a moment, then asked with the event it owes.
    let none = MovedRepos::default();
    let back = github(ci(HEAD, RollupState::Failure, &["Tests"]));
    let paused = desk.look(&back, &mut NoCarry, &second, &none);
    assert_eq!(paused.at(), first.at());
    assert!(back.batched(Batch::MergeStates).is_empty(), "too soon");
    desk.now = later + Duration::from_secs(15);
    let whole = desk.look(&back, &mut NoCarry, &paused, &none);
    assert_eq!(whole.at(), Some(desk.now));
    assert_eq!(back.batched(Batch::MergeStates), [URL]);
}

/// A merge state is asked again once an event may have moved it, its head moved or GitHub was working it out. Breaks,
/// each in turn: ask at each look; ask at each event of the repository; pass over a push to its base, a review of it, or
/// another request that merged; never ask again; keep the state of another head, of `Unknown`, or of a
/// request that GitHub's answer leaves out.
#[test]
fn a_merge_state_is_asked_again_only_where_it_may_have_moved() {
    let mut desk = Desk::open();
    desk.at_merge();
    let clean = || github(ci(HEAD, RollupState::Success, &[]));
    let asked = |desk: &Desk, github: &FakeGitHub, last: &Told, moved: &MovedRepos| {
        let told = desk.look(github, &mut NoCarry, last, moved);
        (github.batched(Batch::MergeStates).len(), told)
    };
    let (none, here) = (MovedRepos::default(), moved(Kind::CheckSuite));
    let (times, told) = asked(&desk, &clean(), &Told::default(), &none);
    assert_eq!(times, 1);
    assert_eq!(asked(&desk, &clean(), &told, &none).0, 0, "nothing moved");
    assert_eq!(
        asked(&desk, &clean(), &told, &here).0,
        0,
        "it stands the same"
    );
    let suite = |head: &str| GitHubEvent {
        number: None,
        head: Some(commit_id(head)),
        ..event(Kind::CheckSuite)
    };
    let other = |change: PrChange| GitHubEvent {
        number: Some(12),
        change: Some(change),
        ..event(Kind::PullRequest)
    };
    let push = |branch: Option<&str>| GitHubEvent {
        number: None,
        branch: branch.map(str::to_owned),
        ..event(Kind::Push)
    };
    for (event, times) in [
        (suite(HEAD), 0),
        (suite(MERGED), 0),
        (event(Kind::PullRequestReview), 1),
        (other(PrChange::State), 1),
        (other(PrChange::Pushed), 0),
        (other(PrChange::Aside), 0),
        (push(Some("main")), 1),
        (push(Some("t12")), 0),
        (push(None), 0),
    ] {
        let mut moved = MovedRepos::default();
        moved.hear(&event);
        assert_eq!(asked(&desk, &clean(), &told, &moved).0, times, "{event:?}");
    }
    let hidden = FakeGitHub {
        merge_state: [].into(),
        ..clean()
    };
    let left_out = asked(&desk, &hidden, &told, &moved(Kind::PullRequest)).1;
    assert!(
        left_out
            .of(&pull(URL))
            .expect("the request")
            .merge
            .is_none(),
        "GitHub left it out"
    );
    let mut working = clean();
    if let Some(state) = working.merge_state.get_mut(URL) {
        state.status = MergeStatus::Unknown;
    }
    let (_, unknown) = asked(&desk, &working, &Told::default(), &none);
    assert_eq!(
        asked(&desk, &clean(), &unknown, &none).0,
        0,
        "it still works"
    );
    desk.now += Duration::from_secs(15);
    assert_eq!(
        asked(&desk, &clean(), &unknown, &none).0,
        1,
        "GitHub was working it out"
    );
    assert_eq!(asked(&desk, &clean(), &told, &none).0, 0, "it was told");
    desk.self_review(MERGED);
    for role in REQUIRED {
        let there = Verdict {
            sha: Some(commit_id(MERGED)),
            ..verdict_of(role, Decision::Approve)
        };
        desk.write(role, there);
    }
    assert_eq!(asked(&desk, &clean(), &told, &none).0, 1, "another head");
}

/// GitHub's word on a merge rests on the required checks, and on how all of them ended. Breaks: ask at the end of each
/// check; wait for the checks that no rule asks for; or pass over a required one that ended or runs again.
#[test]
fn a_merge_state_is_asked_again_once_the_checks_it_rests_on_stand_otherwise() {
    let desk = Desk::open();
    desk.at_merge();
    let names = |names: &[&str]| -> Vec<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    };
    let stands = |state: RollupState, running: &[&str], passed: &[&str]| Ci {
        required: names(&["ci"]),
        running: names(running),
        passed: names(passed),
        ..ci(HEAD, state, &[])
    };
    let (runs, ends) = (RollupState::Pending, RollupState::Success);
    let begun = stands(runs, &["ci", "docs", "macOS"], &[]);
    let aside = stands(runs, &["ci", "macOS"], &["docs"]);
    let tested = stands(runs, &["macOS"], &["ci", "docs"]);
    let whole = stands(ends, &[], &["ci", "docs", "macOS"]);
    let free = |ci: &Ci| Ci {
        required: Vec::new(),
        ..ci.clone()
    };
    let check = moved(Kind::CheckRun);
    for (case, before, after, times) in [
        ("a check that no rule asks for", &begun, &aside, 0),
        ("the required one, while another runs", &aside, &tested, 1),
        ("the last one", &tested, &whole, 1),
        ("the required one runs again", &whole, &aside, 1),
        (
            "where no rule asks for any",
            &free(&begun),
            &free(&aside),
            1,
        ),
    ] {
        let last = desk.look(
            &github(before.clone()),
            &mut NoCarry,
            &Told::default(),
            &MovedRepos::default(),
        );
        let github = github(after.clone());
        desk.look(&github, &mut NoCarry, &last, &check);
        assert_eq!(github.batched(Batch::MergeStates).len(), times, "{case}");
    }
}

/// Checks are asked again only once an event may have moved the request or its head, a verdict names another head, or
/// five minutes elapsed. Breaks, each in turn: ask for every request at each event; pass over a merge, a push to the
/// request's branch or base, a check on its commit, or a verdict at a newer head.
#[test]
fn checks_are_asked_again_only_where_an_event_may_have_moved_them() {
    let mut desk = Desk::open();
    desk.at_merge();
    let clean = || github(ci(HEAD, RollupState::Success, &[]));
    let asked = |desk: &Desk, github: &FakeGitHub, last: &Told, moved: &MovedRepos| {
        let told = desk.look(github, &mut NoCarry, last, moved);
        (github.batched(Batch::Checks).len(), told)
    };
    let none = MovedRepos::default();
    let (times, told) = asked(&desk, &clean(), &Told::default(), &none);
    assert_eq!(times, 1);
    assert_eq!(asked(&desk, &clean(), &told, &none).0, 0, "nothing moved");
    let suite = |head: &str| GitHubEvent {
        number: None,
        head: Some(commit_id(head)),
        ..event(Kind::CheckRun)
    };
    let other = |change: PrChange| GitHubEvent {
        number: Some(12),
        change: Some(change),
        ..event(Kind::PullRequest)
    };
    let own = |change: PrChange| GitHubEvent {
        change: Some(change),
        ..event(Kind::PullRequest)
    };
    let push = |branch: Option<&str>| GitHubEvent {
        number: None,
        branch: branch.map(str::to_owned),
        ..event(Kind::Push)
    };
    for (event, times) in [
        (suite(HEAD), 1),
        (suite(MERGED), 0),
        (other(PrChange::State), 1),
        (other(PrChange::Pushed), 0),
        (own(PrChange::Pushed), 1),
        (push(Some("main")), 1),
        (push(Some("t9")), 1),
        (push(Some("t12")), 0),
        (push(None), 0),
    ] {
        let mut moved = MovedRepos::default();
        moved.hear(&event);
        assert_eq!(asked(&desk, &clean(), &told, &moved).0, times, "{event:?}");
    }
    desk.now += Duration::from_secs(5 * 60);
    assert_eq!(
        asked(&desk, &clean(), &told, &none).0,
        1,
        "an event may be lost"
    );
    desk.now = Stopped.now();
    desk.self_review(MERGED);
    assert_eq!(
        asked(&desk, &clean(), &told, &none).0,
        1,
        "verdict at another head"
    );
}

/// What people wrote on a request is asked again once an event names it, or five minutes later, and is told no longer than
/// that. Breaks, each in turn: ask at each look; pass over a comment; ask after the end of a run too; tell it when it is
/// too old, or date it by the newer of its parts; rest longer than the oldest part lasts.
#[test]
fn what_was_written_on_a_request_is_told_for_five_minutes() {
    let mut desk = Desk::open();
    let spoken = || FakeGitHub {
        activities: [(URL.to_owned(), quiet())].into(),
        ..github(ci(HEAD, RollupState::Success, &[]))
    };
    let asked = |desk: &Desk, last: &Told, moved: &MovedRepos| {
        let github = spoken();
        let told = desk.look(&github, &mut NoCarry, last, moved);
        (github.batched(Batch::Activity).len(), told)
    };
    let (none, minute) = (MovedRepos::default(), Duration::from_secs(60));
    let since = |told: &Told, now| told.fresh(&pull(URL), now).map(|(_, since)| since);
    let began = desk.now;
    let (times, first) = asked(&desk, &Told::default(), &none);
    assert_eq!((times, since(&first, began)), (1, Some(began)));
    assert_eq!(asked(&desk, &first, &none).0, 0, "nothing moved");

    desk.now = began + minute;
    let (times, ran) = asked(&desk, &first, &moved(Kind::CheckSuite));
    assert_eq!(
        (times, since(&ran, desk.now)),
        (0, Some(began)),
        "a run ended"
    );
    assert_eq!(ran.rest(), 4 * minute);
    let (times, written) = asked(&desk, &ran, &moved(Kind::IssueComment));
    assert_eq!(
        (times, since(&written, desk.now)),
        (1, Some(desk.now)),
        "a comment came"
    );

    assert_eq!(since(&ran, began + 5 * minute), None, "it is too old");
    desk.now = began + 5 * minute;
    assert_eq!(asked(&desk, &ran, &none).0, 1, "an event may be lost");
}

/// Nobody wrote on the request.
fn quiet() -> Activity {
    Activity {
        pushed: None,
        notes: Vec::new(),
        opener: app(),
    }
}

/// The looks of a daemon at one request, on a clock moved by hand.
struct Round {
    desk: Desk,
    github: Arc<FakeGitHub>,
    looks: RequestSources,
    standings: Arc<OpenRequests>,
    /// The time of the carry, which the store's clock goes along with.
    elapsed: Arc<Mutex<Duration>>,
    _known: TempDir,
}

impl Round {
    /// Of a request with `ci` at its head.
    fn of(ci: Ci) -> Round {
        let desk = Desk::open();
        let known = TempDir::new().expect("a folder");
        let github = Arc::new(FakeGitHub {
            activities: [(URL.to_owned(), quiet())].into(),
            ..github(ci)
        });
        let elapsed = Arc::new(Mutex::new(Duration::ZERO));
        let (time, reading) = (Arc::clone(&elapsed), Arc::clone(&github));
        let looks = RequestSources {
            store: Arc::clone(desk.folder.shared().reading()),
            settings: configured(desk.config.clone(), StaffLimits::default()),
            github: Arc::clone(&github) as _,
            carry: Arc::new(KeptCarry::new(
                Arc::clone(&github) as _,
                Known::new(known.path()),
                Box::new(move || *time.lock().expect("no panic")),
            )),
            checks: Box::new(move |prs| reading.checks(prs)),
        };
        Round {
            standings: Arc::new(OpenRequests::of(room(known.path()))),
            desk,
            github,
            looks,
            elapsed,
            _known: known,
        }
    }

    /// GitHub delivers an event of this kind about another request of the repository.
    fn hears_elsewhere(&self, kind: Kind) {
        self.hears(GitHubEvent {
            number: Some(12),
            ..event(kind)
        });
    }

    /// GitHub delivers `event`.
    fn hears(&self, event: GitHubEvent) {
        let event = delivered(event);
        Hears::hear(&*self.looks.carry, &event);
        self.standings.hear(&event);
    }

    /// How often a look at `minute` asks how the request merges alone, and that with what was written on it.
    fn asks_at(&self, minute: u64) -> [usize; 2] {
        self.asks(Duration::from_secs(minute * 60), ["merge_states", "looks"])
    }

    /// How often a look at the time `then` asks each of `reads`.
    fn asks<const N: usize>(&self, then: Duration, reads: [&str; N]) -> [usize; N] {
        let mut elapsed = self.elapsed.lock().expect("no panic");
        let passed = then.checked_sub(*elapsed).expect("a later minute");
        *elapsed = then;
        drop(elapsed);
        let passed = SignedDuration::try_from(passed).expect("a time");
        self.desk.folder.clock().pass(passed);
        self.standings
            .look(&self.looks, &KeptFiles::default())
            .expect("a look");
        let calls = self.github.take_calls();
        reads.map(|read| calls.get(read).map_or(0, |called| called.calls))
    }

    /// What came of the last look, as the duty tells it: nothing before one, then why it failed, where it did.
    fn reads(&self) -> Vec<Option<String>> {
        let mut duty = RequestReads {
            requests: Arc::clone(&self.standings),
            tried: Vec::new(),
        };
        let Ok(tells) = duty.pass(&mut (), self.looks.store.now());
        assert_eq!(tells, Vec::new());
        let tried = duty.tried().iter();
        let failed = |one: &Tried| {
            assert_eq!(one.key.to_string(), "requests");
            one.failed.clone()
        };
        tried.map(failed).collect()
    }

    /// Whether the request is told as of now.
    fn is_told_now(&self) -> bool {
        let now = self.looks.store.now();
        let told = self.standings.told();
        told.fresh(&pull(URL), now)
            .is_some_and(|(_, since)| since == now)
    }
}

/// How a request merges and what was written on it are asked again after an hour where the repository's events come, and
/// are told as of the last look until then; after five minutes else, and a merge state also while a check runs.
/// Breaks: ask each five minutes though each change comes as an event; never ask again; take a repository for one whose
/// events come before one did; or keep a merge state that a check under way may move.
#[test]
fn an_unmoved_request_is_asked_about_after_an_hour_where_events_come() {
    let passed = ci(HEAD, RollupState::Success, &[]);
    let runs = ci(HEAD, RollupState::Pending, &[]);
    let (both, merges, none) = ([0, 1], [1, 0], [0, 0]);
    for (what, ci, heard, asks) in [
        ("events come", &passed, true, [both, none, none, none, both]),
        ("no event", &passed, false, [both; 5]),
        (
            "one runs",
            &runs,
            true,
            [both, merges, merges, merges, both],
        ),
    ] {
        let round = Round::of(ci.clone());
        if heard {
            round.hears_elsewhere(Kind::IssueComment);
        }
        let asked = [0, 6, 12, 59, 66].map(|minute| {
            let asked = round.asks_at(minute);
            assert!(round.is_told_now(), "{what}, minute {minute}");
            asked
        });
        assert_eq!(asked, asks, "{what}");
    }
}

/// A request that a push moved is asked about once: whether it merges, what was written on it and where its two ends
/// stand. Breaks: ask for one of them in a question of its own; or keep the ends that were read a moment before the push.
#[test]
fn a_push_has_github_asked_one_question_for_all_that_it_moved() {
    let round = Round::of(ci(MERGED, RollupState::Success, &[]));
    round.desk.at_merge();
    let asks = |second: u64| {
        let reads = ["looks", "merge_states", "activity", "tips"];
        round.asks(Duration::from_secs(second), reads)
    };
    let once = [1, 0, 0, 0];
    asks(0);
    round.hears(event(Kind::PullRequest));
    assert_eq!(asks(20), once);
    round.hears(event(Kind::IssueComment));
    assert_eq!(asks(40), once);
    assert_eq!(asks(50), [0; 4]);
}

/// Break: take the moment of the answer for that of the question, and the base that a push moved in between stands.
#[test]
fn a_push_while_github_is_asked_has_the_two_ends_asked_for_again() {
    let mut round = Round::of(ci(MERGED, RollupState::Success, &[]));
    round.desk.at_merge();
    let known = TempDir::new().expect("a folder");
    let carry = Arc::new(KeptCarry::new(
        Arc::clone(&round.github) as _,
        Known::new(known.path()),
        Carry::monotonic(),
    ));
    round.looks.carry = Arc::clone(&carry);
    let reads = ["looks", "tips"];
    round.asks(Duration::ZERO, reads);
    round.hears(event(Kind::PullRequest));
    let push = move || Hears::hear(&*carry, &delivered(event(Kind::PullRequest)));
    *round.github.while_looking.lock().expect("no panic") = Some(Box::new(push));
    assert_eq!(round.asks(Duration::from_secs(20), reads), [1, 1]);
}

/// Breaks: log the failed read alone; or take a look that asked nothing, a moment after a failed one, for one that was
/// told all.
#[test]
fn merge_times_that_do_not_read_fail_the_duty_until_they_do() {
    let round = Round::of(ci(HEAD, RollupState::Success, &[]));
    assert_eq!(round.reads(), []);
    let mut failing = round.github.failing_once.lock().expect("no panic");
    failing.insert(Batch::MergeStates);
    drop(failing);
    let failed = "`gh api graphql (MergeStates)` failed: HTTP 502".to_owned();
    round.asks_at(0);
    assert_eq!(round.reads(), [Some(failed.clone())]);
    assert_eq!(round.asks_at(0), [0, 0], "too soon");
    assert_eq!(round.reads(), [Some(failed)]);
    round.asks_at(1);
    assert_eq!(round.reads(), [None]);
}

/// Breaks: log alone that a list does not read; take a used-up limit for a failure, or have it end one; have the first list
/// that reads end the failure of another; or wake nobody when one fails.
#[test]
fn a_list_of_open_requests_that_does_not_read_fails_the_duty_until_it_does() {
    let mut round = Round::of(ci(HEAD, RollupState::Success, &[]));
    let build = TempDir::new().expect("a folder");
    let projects = "yard = [\"acme-yard/*\"]\n";
    fs::write(build.path().join("projects.toml"), projects).expect("written");
    round.looks.settings = Settings::from(SettingsSet {
        build: Build::at(build.path()),
        config: round.desk.config.clone(),
        limits: StaffLimits::default(),
    });
    let repo = pull(URL).repo;
    round.standings.work_goes_on_in([repo.clone()].into());
    // Whether the lists of the account and of the repository fail once GitHub answers so, and whether that wakes the duty.
    let mut after = |hides: bool, owned: bool, paused: bool| {
        let mut github = github(ci(HEAD, RollupState::Success, &[]));
        github.hidden.extend(hides.then(|| repo.clone()));
        let yard = owned.then(|| ("acme-yard".to_owned(), Vec::new()));
        github.repositories_of.extend(yard);
        if paused {
            let owners = [repo.owner(), "acme-yard"].map(str::to_owned);
            github.paused.extend(owners);
        }
        round.looks.github = Arc::new(github);
        round.desk.folder.clock().pass(Duration::from_secs(5 * 60));
        let looks = round.standings.looked();
        round.standings.list_open(&round.looks);
        let mut duty = RequestReads {
            requests: Arc::clone(&round.standings),
            tried: Vec::new(),
        };
        let Ok(_) = duty.pass(&mut (), round.looks.store.now());
        let lists = duty.tried().iter().filter(|one| one.key.name == "list");
        let failed: BTreeMap<String, bool> = lists
            .filter_map(|one| Some((one.key.of.clone()?, one.failed.is_some())))
            .collect();
        assert_eq!(failed.len(), 2, "{failed:?}");
        let fails = [failed["acme-yard"], failed[&repo.to_string()]];
        (fails, round.standings.looked() > looks)
    };
    // An account whose list read once is not asked for it again.
    assert_eq!(after(false, false, true), ([false; 2], true), "a limit");
    assert_eq!(after(true, false, false), ([true; 2], true));
    assert_eq!(after(false, false, true), ([true; 2], false), "a limit");
    assert_eq!(after(true, true, false), ([false, true], true));
    assert_eq!(after(false, true, false), ([false; 2], true));
    assert_eq!(after(false, true, false), ([false; 2], false));
}

/// Breaks: say nothing more of a list that is asked for no longer, and its failure stands for good; or say it once alone,
/// and a turn that does not save it loses it.
#[test]
fn a_list_that_is_asked_for_no_longer_fails_no_more() {
    let mut round = Round::of(ci(HEAD, RollupState::Success, &[]));
    let build = TempDir::new().expect("a folder");
    let projects = build.path().join("projects.toml");
    fs::write(&projects, "yard = [\"acme-yard/*\"]\n").expect("written");
    let config = round.desk.config.clone();
    let settings = || {
        Settings::from(SettingsSet {
            build: Build::at(build.path()),
            config: config.clone(),
            limits: StaffLimits::default(),
        })
    };
    round.looks.settings = settings();
    let repo = pull(URL).repo;
    round.standings.work_goes_on_in([repo.clone()].into());
    let mut github = github(ci(HEAD, RollupState::Success, &[]));
    github.hidden.insert(repo.clone());
    round.looks.github = Arc::new(github);
    let mut duty = RequestReads {
        requests: Arc::clone(&round.standings),
        tried: Vec::new(),
    };
    let mut fails = |round: &Round| {
        round.desk.folder.clock().pass(Duration::from_secs(5 * 60));
        round.standings.list_open(&round.looks);
        let Ok(_) = duty.pass(&mut (), round.looks.store.now());
        let lists = duty.tried().iter().filter(|one| one.key.name == "list");
        lists
            .filter_map(|one| Some((one.key.of.clone()?, one.failed.is_some())))
            .collect::<BTreeMap<String, bool>>()
    };
    let both =
        |fail| BTreeMap::from([("acme-yard".to_owned(), fail), (repo.to_string(), fail)]);
    assert_eq!(fails(&round), both(true));

    fs::write(&projects, "").expect("written");
    round.standings.work_goes_on_in(BTreeSet::new());
    round.looks.settings = settings();
    assert_eq!(fails(&round), both(false), "no list is asked for");
    assert_eq!(fails(&round), both(false), "the next turn");

    round.standings.work_goes_on_in([repo.clone()].into());
    let again =
        BTreeMap::from([("acme-yard".to_owned(), false), (repo.to_string(), true)]);
    assert_eq!(fails(&round), again, "one is asked for again");
}

/// A read may tell of some requests and leave others out, each for its own reason. Breaks: pass over those left out; take
/// a used-up limit, or a request that is asked about later, for a failure; or have one of these end a failure.
#[test]
fn a_request_left_out_for_its_answer_fails_the_duty_and_one_for_a_limit_does_not() {
    let mut round = Round::of(ci(HEAD, RollupState::Success, &[]));
    let left_out: Arc<Mutex<Option<GitHubError>>> = Arc::default();
    let (leaves, github) = (Arc::clone(&left_out), Arc::clone(&round.github));
    round.looks.checks =
        Box::new(move |prs| match leaves.lock().expect("no panic").take() {
            Some(error) => Ok(Answers::new(ByPr::new(), LeftOut::all(prs, error))),
            None => github.checks(prs),
        });
    let mut minute = 0;
    let mut after = |error: Option<GitHubError>| {
        *left_out.lock().expect("no panic") = error;
        minute += 6;
        round.asks_at(minute);
        assert!(left_out.lock().expect("no panic").is_none(), "it was asked");
        round.reads()
    };
    let limit = || GitHubError::Paused {
        left: Duration::from_secs(60),
    };
    let broken = GitHubError::Shape {
        what: "a time".to_owned(),
        answer: "soon".to_owned(),
    };
    let failed = [Some(broken.to_string())];
    assert_eq!(after(Some(limit())), [None]);
    assert_eq!(after(Some(GitHubError::Unasked)), [None]);
    assert_eq!(after(Some(broken)), failed);
    assert_eq!(after(Some(limit())), failed);
    assert_eq!(after(Some(GitHubError::Unasked)), failed);
    assert_eq!(after(None), [None]);
}

/// Break: let what was told stand on though an event may not have come.
#[test]
fn an_unmoved_request_is_asked_about_soon_once_an_event_was_missed() {
    let round = Round::of(ci(HEAD, RollupState::Success, &[]));
    round.hears_elsewhere(Kind::IssueComment);
    assert_eq!([0, 6].map(|at| round.asks_at(at)), [[0, 1], [0, 0]]);
    round.looks.carry.missed();
    assert_eq!([12, 18].map(|at| round.asks_at(at)), [[0, 1]; 2]);
    round.hears_elsewhere(Kind::IssueComment);
    assert_eq!([24, 30].map(|at| round.asks_at(at)), [[0, 0]; 2]);
}

/// Breaks: give a time of what was read just now; or none of what is five minutes old, or of which no look has read all.
#[test]
fn an_old_part_of_what_was_told_has_the_time_of_its_read() {
    let desk = Desk::open();
    let github = FakeGitHub {
        activities: [(URL.to_owned(), quiet())].into(),
        ..github(ci(HEAD, RollupState::Success, &[]))
    };
    let none = MovedRepos::default();
    let told = desk.look(&github, &mut NoCarry, &Told::default(), &none);
    let after = |minutes| {
        told.old_reads(&pull(URL), desk.now + SignedDuration::from_mins(minutes))
    };
    assert_eq!(after(4), (None, None));
    assert_eq!(after(5), (Some(desk.now), Some(desk.now)));
}

/// Break: answer who acts on a request now by a commit status that was read a while ago; or leave a request without one
/// unanswered.
#[test]
fn a_request_with_a_commit_status_is_left_to_whoever_asks() {
    let desk = Desk::open();
    let check = |started| HeadCheck {
        name: "preview".to_owned(),
        stands: CheckStands::Ended {
            outcome: Some(Outcome::Passed),
            started,
            ended: Some(desk.now.into()),
        },
    };
    let (run, status) = (check(Some(desk.now.into())), check(None));
    for (checks, answers) in [(vec![run.clone()], true), (vec![run, status], false)] {
        let ci = Ci {
            checks,
            ..ci(HEAD, RollupState::Success, &[])
        };
        let none = MovedRepos::default();
        let told = desk.look(&github(ci), &mut NoCarry, &Told::default(), &none);
        assert!(told.fresh(&pull(URL), desk.now).is_some());
        assert_eq!(told.answers(&pull(URL), desk.now).is_some(), answers);
    }
}

/// Breaks: ask about every request of an account each five minutes because a check of one runs; or leave out one of those
/// that no event tells of; or keep for an hour an answer that was read again with another soon after its event.
#[test]
fn a_request_whose_check_runs_has_no_unmoved_one_asked_about() {
    let other = "https://github.com/ada/company/pull/77";
    let mut desk = Desk::open();
    desk.follows = true;
    desk.named.insert(pull(other));
    let began = desk.now;
    let mut both = github(ci(HEAD, RollupState::Success, &[]));
    let state = both.merge_state[URL].clone();
    both.merge_state.insert(other.to_owned(), state);
    let runs = ci("cc", RollupState::Pending, &[]);
    both.ci.insert(other.to_owned(), runs);
    both.activities.insert(other.to_owned(), quiet());
    let none = MovedRepos::default();
    let mut told = desk.look(&both, &mut NoCarry, &Told::default(), &none);
    let mut asks = |follows: bool, minute: u64, moved: &MovedRepos| {
        desk.follows = follows;
        desk.now = began + Duration::from_secs(minute * 60);
        both.take_calls();
        told = desk.look(&both, &mut NoCarry, &told, moved);
        let calls = both.take_calls();
        let asked = ["merge_states", "looks"].map(|read| calls.get(read));
        asked
            .into_iter()
            .flatten()
            .map(|called| called.items)
            .sum::<usize>()
    };
    assert_eq!([6, 12, 18].map(|minute| asks(true, minute, &none)), [1; 3]);
    assert_eq!(asks(false, 24, &none), 2);

    // Read again with the other one four minutes after its event, its answer may still be the one before it.
    assert_eq!(asks(true, 25, &moved(Kind::PullRequestReview)), 1);
    assert_eq!(
        [29, 34, 39].map(|minute| asks(true, minute, &none)),
        [2, 2, 1]
    );
}

/// Breaks: name no reason, or another one than what had the look ask; or keep the reason of a look for the next.
#[test]
fn a_look_says_why_it_asks() {
    let mut desk = Desk::open();
    desk.follows = true;
    let began = desk.now;
    let told_by = |ci: Ci, failing: BTreeSet<Batch>| FakeGitHub {
        activities: [(URL.to_owned(), quiet())].into(),
        failing,
        ..github(ci)
    };
    let ended = ci(HEAD, RollupState::Success, &[]);
    let base = ended.base.clone();
    let runs = told_by(ci(HEAD, RollupState::Pending, &[]), BTreeSet::new());
    let refuses = told_by(ended.clone(), [Batch::Activity].into());
    let github = told_by(ended, BTreeSet::new());
    let pushed = |branch: &str| {
        let mut moved = MovedRepos::default();
        moved.hear(&GitHubEvent {
            number: None,
            branch: Some(branch.to_owned()),
            ..event(Kind::Push)
        });
        moved
    };
    let none = MovedRepos::default();
    let mut told = Told::default();
    let mut whys = |github: &FakeGitHub, minute: u64, moved: &MovedRepos| {
        desk.now = began + Duration::from_secs(minute * 60);
        github.take_calls();
        told = desk.look(github, &mut NoCarry, &told, moved);
        let mut calls = github.take_calls();
        ["merge_states", "looks"].map(|read| {
            let called = calls.remove(read).unwrap_or_default();
            called.whys.into_iter().collect::<Vec<_>>().join("; ")
        })
    };
    let unread = "not read yet";
    assert_eq!(whys(&github, 0, &none), ["", unread]);
    assert_eq!(whys(&github, 1, &none), ["", ""]);
    assert_eq!(whys(&github, 2, &moved(Kind::CheckRun)), ["", ""]);
    let words = "words on it";
    assert_eq!(whys(&github, 3, &moved(Kind::IssueComment)), ["", words]);
    let late = "an answer right after its event";
    assert_eq!(whys(&github, 8, &none), ["", late]);
    let base = pushed(&base);
    assert_eq!(whys(&github, 9, &base), ["a push to its base", ""]);
    let own = "its own event";
    assert_eq!(whys(&github, 10, &moved(Kind::PullRequest)), ["", own]);
    assert_eq!(whys(&github, 15, &none), ["", late]);
    // A look that GitHub refuses leaves what it was asked for to the next.
    assert_eq!(
        whys(&refuses, 16, &moved(Kind::IssueComment)),
        [words, words]
    );
    let owed = "a look that failed";
    assert_eq!(whys(&github, 17, &none), ["", owed]);
    assert_eq!(whys(&github, 22, &none), ["", late]);
    assert_eq!(whys(&runs, 23, &moved(Kind::CheckRun)), ["a check", ""]);
    assert_eq!(whys(&runs, 28, &none), [late, ""]);
    assert_eq!(whys(&runs, 33, &none), ["no event tells", ""]);
}

/// Breaks: take another request's event, a push to the request's branch, a new head, reviews at another head, an old answer
/// or a merge state that GitHub works out for one another, or for nothing.
#[test]
fn a_look_says_what_moved_at_github() {
    let mut desk = Desk::open();
    desk.at_merge();
    let began = desk.now;
    let at = |head: &str, status: MergeStatus| FakeGitHub {
        merge_state: [(URL.to_owned(), open_state(status))].into(),
        ..github(ci(head, RollupState::Success, &[]))
    };
    let clean = at(HEAD, MergeStatus::Clean);
    let none = MovedRepos::default();
    let whys = |desk: &Desk, github: &FakeGitHub, last: &Told, moved: &MovedRepos| {
        github.take_calls();
        desk.look(github, &mut NoCarry, last, moved);
        let mut calls = github.take_calls();
        [&["checks"][..], &["merge_states", "looks"]].map(|reads| {
            let called = reads.iter().filter_map(|read| calls.remove(read));
            let whys = called.flat_map(|called| called.whys);
            whys.collect::<Vec<_>>().join("; ")
        })
    };
    let told = desk.look(&clean, &mut NoCarry, &Told::default(), &none);
    let mut another = MovedRepos::default();
    another.hear(&GitHubEvent {
        number: Some(12),
        ..event(Kind::PullRequest)
    });
    let others = "another request";
    assert_eq!(whys(&desk, &clean, &told, &another), [others, others]);
    let mut pushed = MovedRepos::default();
    pushed.hear(&GitHubEvent {
        number: None,
        branch: Some("t9".to_owned()),
        ..event(Kind::Push)
    });
    let branch = "a push to its branch";
    assert_eq!(whys(&desk, &clean, &told, &pushed), [branch, ""]);
    let ahead = at(MERGED, MergeStatus::Clean);
    assert_eq!(whys(&desk, &ahead, &told, &pushed), [branch, "a new head"]);

    desk.now = began + Duration::from_secs(5 * 60);
    let old = ["no event tells", "events may be lost"];
    assert_eq!(whys(&desk, &clean, &told, &none), old);
    desk.now = began;

    let working = at(HEAD, MergeStatus::Unknown);
    let unsure = desk.look(&working, &mut NoCarry, &Told::default(), &none);
    desk.now = began + Duration::from_secs(20);
    let works = "GitHub works it out";
    assert_eq!(whys(&desk, &clean, &unsure, &none), ["", works]);

    desk.self_review(MERGED);
    for role in ["security-auditor", "team-lead"] {
        let there = Verdict {
            sha: Some(commit_id(MERGED)),
            ..verdict_of(role, Decision::Approve)
        };
        desk.write(role, there);
    }
    let reviews = "reviews at another head";
    assert_eq!(whys(&desk, &clean, &told, &none), [reviews, reviews]);
}

/// Break: keep for an hour what GitHub answered right after an event, which may be older than it.
#[test]
fn an_answer_right_after_its_event_is_asked_for_again_after_five_minutes() {
    let mut desk = Desk::open();
    desk.follows = true;
    let began = desk.now;
    let mut github = github(ci(HEAD, RollupState::Success, &[]));
    github.activities.insert(URL.to_owned(), quiet());
    let none = MovedRepos::default();
    let mut told = desk.look(&github, &mut NoCarry, &Told::default(), &none);
    let mut moved = moved(Kind::PullRequestReview);
    moved.hear(&event(Kind::IssueComment));
    let mut asks = |minute: u64, moved: &MovedRepos| {
        desk.now = began + Duration::from_secs(minute * 60);
        github.take_calls();
        told = desk.look(&github, &mut NoCarry, &told, moved);
        let calls = github.take_calls();
        ["merge_states", "looks"]
            .map(|read| calls.get(read).map_or(0, |called| called.calls))
    };
    assert_eq!(asks(1, &moved), [0, 1]);
    assert_eq!(
        [5, 7, 13, 55].map(|minute| asks(minute, &none)),
        [[0, 0], [0, 1], [0, 0], [0, 0]]
    );
}

/// Breaks: date what an event moved by a look that could not read it again; or have looks in quick succession put off the
/// next ask for a merge state that GitHub is working out.
#[test]
fn what_an_event_moved_or_github_works_out_is_no_newer_for_a_look() {
    let mut desk = Desk::open();
    desk.follows = true;
    let began = desk.now;
    let spoken = |status: MergeStatus| {
        let mut github = FakeGitHub {
            activities: [(URL.to_owned(), quiet())].into(),
            ..github(ci(HEAD, RollupState::Success, &[]))
        };
        if let Some(state) = github.merge_state.get_mut(URL) {
            state.status = status;
        }
        github
    };
    let none = MovedRepos::default();
    let first = desk.look(
        &spoken(MergeStatus::Clean),
        &mut NoCarry,
        &Told::default(),
        &none,
    );
    desk.now = began + Duration::from_secs(60);
    let mut refusing = spoken(MergeStatus::Clean);
    refusing.failing.insert(Batch::Activity);
    let comment = moved(Kind::IssueComment);
    let unread = desk.look(&refusing, &mut NoCarry, &first, &comment);
    let read = unread.of(&pull(URL)).expect("the request").read();
    assert_eq!(read, Some(began));

    let working = spoken(MergeStatus::Unknown);
    desk.now = began;
    let mut told = desk.look(&working, &mut NoCarry, &Told::default(), &none);
    let asks = [10, 20].map(|second| {
        desk.now = began + Duration::from_secs(second);
        working.take_calls();
        told = desk.look(&working, &mut NoCarry, &told, &none);
        working.take_calls().contains_key("merge_states")
    });
    assert_eq!(asks, [false, true]);
}

/// A carry that keeps why it was asked last; nothing where nobody asked it.
#[derive(Default)]
struct AskedFor(Option<String>);

impl Carries for AskedFor {
    type Error = Infallible;

    fn heads(&mut self, _: &PullRequestRef, _: &Sha) -> Result<Vec<Sha>, Infallible> {
        self.0 =
            Some(Reason::here().map_or("no reason".to_owned(), |why| why.to_string()));
        Ok(Vec::new())
    }

    fn kept(
        &mut self,
        _: &PullRequestRef,
        _: &Sha,
        _: &Verdict,
    ) -> Result<bool, Infallible> {
        Ok(false)
    }

    fn on_base(&mut self, _: &PullRequestRef, _: &Verdict) -> Result<bool, Infallible> {
        Ok(true)
    }

    fn reads_on(
        &mut self,
        _: &PullRequestRef,
        _: &Verdict,
        _: &Verdict,
    ) -> Result<bool, Infallible> {
        Ok(true)
    }

    fn hold(&mut self, _: bool) {}

    fn expect(&mut self, _: &[&PullRequestRef]) {}

    fn told(&mut self, _: &PullRequestRef, _: &Tips, _: Duration) {}
}

/// A task is read anew once its log, its request, the branch of its merge or the head moved, or an event may be lost;
/// what was read of it before stands else, and each read says which of them it was. Breaks, each in turn: name another reason; read each task at each look; read none again; take a
/// check's end for a commit; read all of a repository at a push or a request's event; never read again without an event.
#[test]
fn a_task_is_read_anew_only_once_it_moved() {
    let mut desk = Desk::open();
    desk.at_merge();
    let read = |desk: &Desk, head: &str, last: &Told, moved: &MovedRepos| {
        let mut carry = AskedFor::default();
        let told = desk.look(
            &github(ci(head, RollupState::Success, &[])),
            &mut carry,
            last,
            moved,
        );
        (carry.0, told)
    };
    let none = MovedRepos::default();
    let (first, told) = read(&desk, HEAD, &Told::default(), &none);
    assert_eq!(first.as_deref(), Some("not read yet"));
    let (again, same) = read(&desk, HEAD, &told, &none);
    assert_eq!(again, None, "nothing moved");
    assert_eq!(
        desk.answer("manager", Some(&same)).expect("the moves"),
        desk.answer("manager", Some(&told)).expect("the moves")
    );
    assert_eq!(
        read(&desk, HEAD, &told, &moved(Kind::CheckSuite)).0,
        None,
        "checks ended"
    );
    let push = |branch: &str| GitHubEvent {
        number: None,
        branch: Some(branch.to_owned()),
        ..event(Kind::Push)
    };
    let another = GitHubEvent {
        number: Some(12),
        ..event(Kind::PullRequest)
    };
    for (event, why) in [
        (push("main"), Some("a push to its base")),
        (push("a-topic"), None),
        (event(Kind::PullRequest), Some("its own event")),
        (another, None),
        (event(Kind::IssueComment), None),
    ] {
        let mut moved = MovedRepos::default();
        moved.hear(&event);
        let anew = read(&desk, HEAD, &told, &moved).0;
        assert_eq!(anew.as_deref(), why, "{event:?}");
    }
    let pushed = read(&desk, MERGED, &told, &moved(Kind::CheckSuite)).0;
    assert_eq!(pushed.as_deref(), Some("a new head"));
    desk.now += Duration::from_secs(5 * 60);
    let old = read(&desk, HEAD, &told, &none).0;
    assert_eq!(old.as_deref(), Some("no event tells"));
    desk.now = Stopped.now();
    desk.verdict("team-lead", Decision::Approve);
    let written = read(&desk, HEAD, &told, &none).0;
    assert_eq!(written.as_deref(), Some("its task"), "a verdict came");
}

/// Breaks: say that it stands anew at each read, and a button is read for nothing; keep the first moment for ever, and
/// none is read once it moved.
#[test]
fn a_request_stands_since_github_first_told_it_so() {
    let mut desk = Desk::open();
    desk.named = [pull(ASIDE)].into();
    let stood = |told: &Told| {
        told.of(&pull(ASIDE))
            .expect("the request")
            .stood()
            .expect("all of it")
    };
    let none = MovedRepos::default();
    let clean = github_aside(MergeStatus::Clean);
    let first = desk.look(&clean, &mut NoCarry, &Told::default(), &none);
    let began = desk.now;
    assert_eq!((stood(&first).since, stood(&first).read), (began, began));
    assert!(!first.links(&pull(ASIDE)) && first.links(&pull(URL)));

    desk.now = began + Duration::from_secs(300);
    let same = desk.look(&clean, &mut NoCarry, &first, &none);
    assert_eq!((stood(&same).since, stood(&same).read), (began, desk.now));

    desk.now = began + Duration::from_secs(310);
    let behind = github_aside(MergeStatus::Behind);
    let mut pushed = MovedRepos::default();
    pushed.hear(&GitHubEvent {
        branch: Some("main".to_owned()),
        number: None,
        ..event(Kind::Push)
    });
    let moved = desk.look(&behind, &mut NoCarry, &same, &pushed);
    assert_eq!(stood(&moved).since, desk.now);
}

/// Breaks: read the open tasks' requests alone; list no files of a draft that has a button; keep one whose item is
/// gone; let an ask wait for an event; or take it for one.
#[test]
fn a_request_of_the_owners_list_is_read_until_its_item_is_gone_and_again_when_asked() {
    let desk = Desk::open();
    let cache = TempDir::new().expect("a folder");
    let room = room(cache.path());
    let standings = OpenRequests::of(room.clone());
    let mut github = github_aside(MergeStatus::Clean);
    github
        .ci
        .entry(ASIDE.to_owned())
        .and_modify(|ci| ci.draft = true);
    github
        .files
        .insert(ASIDE.to_owned(), vec!["src/lib.rs".to_owned()]);
    let github = Arc::new(github);
    let reading = github.clone();
    let looks = RequestSources {
        store: Arc::clone(desk.folder.shared().reading()),
        settings: configured(desk.config.clone(), StaffLimits::default()),
        github: github.clone(),
        carry: Arc::new(KeptCarry::new(
            github.clone(),
            Known::new(cache.path()),
            Carry::monotonic(),
        )),
        checks: Box::new(move |prs| reading.checks(prs)),
    };
    let look = || {
        standings
            .look(&looks, &KeptFiles::default())
            .expect("a look");
        standings.told().of(&pull(ASIDE)).is_some()
    };
    assert!(!look());
    let before = standings.changes();
    let item = Awaited {
        n: 1,
        by: "local_manager".to_owned(),
        at: Stopped.now().into(),
        what: "Approve the shop".to_owned(),
        recommend: "yes".parse().expect("an answer"),
        link: None,
        run: None,
        details: None,
        button: Some(Act::Approve {
            pr: pull(ASIDE),
            head: commit_id(HEAD),
        }),
    };
    room.add(vec![Record::Awaited(item)]).expect("the item");
    assert_ne!(standings.changes(), before);
    assert!(look());
    standings.list(&looks, &KeptFiles::default(), standings.changes());
    let told = standings.told();
    let files = told.of(&pull(ASIDE)).expect("the request").files();
    assert_eq!(
        files,
        Some(vec!["src/lib.rs".to_owned()]),
        "a draft with a button"
    );

    let before = standings.changes();
    standings.ask(&pull(ASIDE));
    assert!(standings.changes() != before && !standings.hears());
    let merged = GitHubEvent {
        change: Some(PrChange::State),
        ..event(Kind::PullRequest)
    };
    standings.hear(&merged);
    // How many requests each look asks about.
    let asks = || {
        github.take_calls();
        assert!(look());
        let calls = github.take_calls();
        let asked = ["merge_states", "looks"].map(|read| calls.get(read));
        asked
            .into_iter()
            .flatten()
            .map(|called| called.items)
            .sum::<usize>()
    };
    assert_eq!(asks(), 2, "the repository moved");
    standings.ask(&pull(ASIDE));
    assert_eq!([asks(), asks()], [1, 0], "that one alone, once");

    let gone = AwaitedDone {
        n: 1,
        at: Stopped.now().into(),
        ending: Ending::Closed,
    };
    room.add(vec![Record::AwaitedDone(gone)]).expect("its end");
    assert!(!look());
}

/// Breaks: read no request that an item only links, and the page has no size of it; take one for a request in work, and one that
/// GitHub does not know leaves all of its repository untold, or another's repository is built; ask for it at each look; or not
/// again once it moved.
#[test]
fn a_request_that_an_item_only_links_is_read_and_is_none_in_work() {
    let desk = Desk::open();
    let cache = TempDir::new().expect("a folder");
    let room = room(cache.path());
    let standings = OpenRequests::of(room.clone());
    let github = Arc::new(github_aside(MergeStatus::Clean));
    let reading = github.clone();
    let mentioned = Arc::new(Mutex::new(Vec::new()));
    let asked = mentioned.clone();
    let looks = RequestSources {
        store: Arc::clone(desk.folder.shared().reading()),
        settings: configured(desk.config.clone(), StaffLimits::default()),
        github: github.clone(),
        carry: Arc::new(KeptCarry::new(
            github,
            Known::new(cache.path()),
            Carry::monotonic(),
        )),
        checks: Box::new(move |prs| {
            let others = prs.iter().filter(|pr| **pr != pull(URL)).cloned();
            asked.lock().expect("no panic").extend(others);
            reading.checks(prs)
        }),
    };
    // Those beside the task's own whose checks a look reads.
    let look = || {
        standings
            .look(&looks, &KeptFiles::default())
            .expect("a look");
        standings.list_open(&looks);
        mem::take(&mut *mentioned.lock().expect("no panic"))
    };
    let in_work = || {
        (
            standings.under_review(&pull(URL).repo),
            standings.repositories(),
        )
    };
    assert_eq!(look(), []);
    let before = in_work();
    assert!(before.0.is_some());

    let unknown = "https://github.com/ada/company/pull/99999";
    let elsewhere = "https://github.com/grace/engine/pull/5";
    let item = Awaited {
        n: 1,
        by: "local_manager".to_owned(),
        at: Stopped.now().into(),
        what: format!("Merge {ASIDE} after {unknown} and {elsewhere}"),
        recommend: "yes".parse().expect("an answer"),
        link: None,
        run: None,
        details: None,
        button: None,
    };
    room.add(vec![Record::Awaited(item)]).expect("the item");
    let linked = [ASIDE, unknown, elsewhere].map(pull);
    assert_eq!(look(), linked);
    assert_eq!(in_work(), before);
    assert!(standings.told().of(&pull(ASIDE)).is_none());

    assert_eq!(look(), [], "nothing moved");
    standings.hear(&GitHubEvent {
        number: Some(pull(ASIDE).number),
        ..event(Kind::PullRequest)
    });
    assert_eq!(look(), linked);
    desk.folder.clock().pass(Duration::from_secs(5 * 60));
    assert_eq!(look(), linked, "an event may be lost");
}

/// Breaks: tell of the linked ones alone as if they were all; take one that no task links for ours; tell a linked one twice; ask for the requests of a
/// repository that no project names; pass over one that a glob alone names, or that GitHub told of since; ask for an account's
/// repositories at each look, or never again once it did not answer; let go of what was told while the projects do not read; ask at each look; hear of no change; let go what GitHub told once it does not
/// answer; or ask at each look for what it does not show.
#[test]
fn an_open_request_that_no_task_links_is_told_as_not_known_to_be_ours() {
    let site: Repo = "acme/site".parse().expect("a repository");
    let unlinked = pull("https://github.com/acme/site/pull/7");
    let here = pull(URL).repo;
    let desk = Desk::open();
    let build = TempDir::new().expect("a folder");
    let projects = format!(
        "site = [\"{site}\", \"{here}\"]\nlabs = [\"acme-labs/in*\", \"acme-labs/la*\"]\n"
    );
    fs::write(build.path().join("projects.toml"), projects).expect("the projects");
    let labs = |name: &str| -> Repo {
        format!("acme-labs/{name}").parse().expect("a repository")
    };
    let cache = TempDir::new().expect("a folder");
    let standings = OpenRequests::of(room(cache.path()));
    let open_at = |pr: &PullRequestRef, head: &str| OpenPull {
        pr: pr.clone(),
        title: String::new(),
        body: String::new(),
        draft: head == HEAD,
        opened: Stopped.now().into(),
        branch: "patch".to_owned(),
        base: TRUNK.to_owned(),
        fork: true,
        ours: false,
        lines: 1,
        files: Vec::new(),
        commits: vec![commit_id(MERGED), commit_id(head)],
    };
    // A look at GitHub, which shows the request at `head` or not the repository, and the `owned` ones of the account; how
    // many lists of requests and of repositories it was asked for.
    let whys = Mutex::new(Vec::new());
    let with_a_request = Mutex::new(vec!["indexer", "other"]);
    let asked = |head: Option<&str>, owned: Option<Vec<Repo>>| {
        let mut github = github(ci(HEAD, RollupState::Success, &[]));
        let here = [ASIDE, URL].map(|url| open_at(&pull(url), HEAD));
        github
            .open_in
            .insert(pull(URL).repo.to_string(), here.into());
        for name in with_a_request.lock().expect("no panic").iter() {
            let one = pull(&format!("https://github.com/{}/pull/1", labs(name)));
            let open = vec![open_at(&one, HEAD)];
            github.open_in.insert(one.repo.to_string(), open);
        }
        github.repositories_of = owned
            .map(|repos| ("acme-labs".to_owned(), repos))
            .into_iter()
            .collect();
        match head {
            Some(head) => {
                let open = vec![open_at(&unlinked, head)];
                github.open_in.insert(site.to_string(), open);
            }
            None => {
                github.hidden.insert(site.clone());
            }
        }
        let github = Arc::new(github);
        let reading = github.clone();
        let looks = RequestSources {
            store: Arc::clone(desk.folder.shared().reading()),
            settings: Settings::from(SettingsSet {
                build: Build::at(build.path()),
                config: desk.config.clone(),
                limits: StaffLimits::default(),
            }),
            github: github.clone(),
            carry: Arc::new(KeptCarry::new(
                github.clone(),
                Known::new(cache.path()),
                Carry::monotonic(),
            )),
            checks: Box::new(move |prs| reading.checks(prs)),
        };
        let first = standings.repositories().is_empty();
        standings
            .look(&looks, &KeptFiles::default())
            .expect("a look");
        if first {
            assert_eq!(standings.repositories(), BTreeSet::new());
            assert_eq!(standings.under_review(&pull(URL).repo), None);
        }
        standings.list_open(&looks);
        let calls = github.take_calls();
        if let Some(lists) = calls.get("open_heads") {
            assert_eq!(lists.calls, 1, "one question for all of them");
            whys.lock().expect("no panic").push(lists.whys.clone());
        }
        ["open_heads", "repositories"]
            .map(|name| calls.get(name).map_or(0, |called| called.items))
    };
    let is_told = |head: &str| {
        let told = UnderReview {
            name: unlinked.clone().into(),
            head: commit_id(head),
            base: ReviewBase::Branch(TRUNK.to_owned()),
            ours: false,
            branch: None,
            below: None,
            draft: head == HEAD,
            pushed: None,
        };
        assert_eq!(standings.under_review(&site), Some(vec![told]));
    };

    assert_eq!(asked(Some(HEAD), None), [2, 1], "each named in full");
    is_told(HEAD);
    let told = standings.under_review(&here).expect("they are known");
    let told: Vec<(&ReviewName, bool)> =
        told.iter().map(|one| (&one.name, one.ours)).collect();
    let (linked, beside) = (pull(URL).into(), pull(ASIDE).into());
    assert_eq!(told, [(&linked, true), (&beside, false)], "each once");
    assert_eq!(
        standings.repositories(),
        [site.clone(), here.clone()].into()
    );

    let owned = || Some(vec![labs("indexer"), labs("other")]);
    assert_eq!(asked(Some(MERGED), owned()), [0, 0], "nothing moved");
    is_told(HEAD);
    let pushed = GitHubEvent {
        repo: site.clone(),
        number: Some(unlinked.number),
        change: Some(PrChange::Pushed),
        ..event(Kind::PullRequest)
    };
    standings.hear(&pushed);
    assert_eq!(asked(None, None), [1, 0], "that repository alone");
    is_told(HEAD);
    assert_eq!(asked(Some(MERGED), None), [0, 0], "it just did not answer");
    standings.hear(&pushed);
    assert_eq!(asked(Some(MERGED), None), [1, 0]);
    is_told(MERGED);
    standings.hear(&GitHubEvent {
        head: Some(commit_id(MERGED)),
        change: Some(PrChange::Aside),
        ..pushed.clone()
    });
    assert_eq!(asked(Some(MERGED), None), [0, 0], "it is listed so");

    desk.folder.clock().pass(Duration::from_secs(5 * 60));
    let [_, accounts] = asked(Some(MERGED), owned());
    assert_eq!(accounts, 1, "it did not answer before");
    let found = [labs("indexer"), site.clone(), here];
    assert_eq!(
        standings.repositories(),
        found.into(),
        "none that no glob holds"
    );
    let later = GitHubEvent {
        repo: labs("later"),
        number: Some(1),
        change: Some(PrChange::State),
        ..event(Kind::PullRequest)
    };
    for what in ["that one alone", "it is known to have none"] {
        standings.hear(&later);
        assert_eq!(asked(Some(MERGED), owned()), [1, 0], "{what}");
    }
    standings.hear(&pushed);
    assert_eq!(asked(None, owned()), [1, 0]);
    desk.folder.clock().pass(Duration::from_secs(5 * 60));
    with_a_request.lock().expect("no panic").push("later");
    let [lists, _] = asked(Some(MERGED), owned());
    assert_eq!(lists, 4, "each is old");
    let all = standings.repositories();
    assert!(all.contains(&labs("later")), "{all:?}");
    fs::write(build.path().join("projects.toml"), "site =").expect("a cut file");
    assert_eq!(asked(Some(MERGED), owned()), [0, 0]);
    assert_eq!(standings.repositories(), all, "what was told stays");
    let whys = whys.into_inner().expect("no panic");
    let whys: Vec<Vec<&str>> = whys
        .iter()
        .map(|whys| whys.iter().map(String::as_str).collect())
        .collect();
    let (unread, moved) = ("not read yet", "another request");
    let asked_again = [
        vec![unread],
        vec![moved],
        vec![moved],
        vec!["not read yet and events may be lost"],
        vec![unread],
        vec![moved],
        vec![moved],
        vec!["a look that failed and events may be lost"],
    ];
    assert_eq!(whys, asked_again);
}

/// The files of a request are told after a look, at its head alone, and read once while they stand. Breaks, each in
/// turn: list them at each look; tell the ones of an older head; list a draft's.
#[test]
fn a_requests_files_are_listed_after_a_look_and_told_at_their_head() {
    let desk = Desk::open();
    let cache = TempDir::new().expect("a folder");
    let looks = |ci: Ci, files: &[&str]| {
        let mut github = github(ci);
        github.files = [(
            URL.to_owned(),
            files.iter().map(|path| (*path).to_owned()).collect(),
        )]
        .into();
        let github = Arc::new(github);
        let reading = github.clone();
        RequestSources {
            store: Arc::clone(desk.folder.shared().reading()),
            settings: configured(desk.config.clone(), StaffLimits::default()),
            github: github.clone(),
            carry: Arc::new(KeptCarry::new(
                github,
                Known::new(cache.path()),
                Carry::monotonic(),
            )),
            checks: Box::new(move |prs| reading.checks(prs)),
        }
    };
    let standings = OpenRequests::of(room(cache.path()));
    let kept = KeptFiles::default();
    let look = |looks: &RequestSources| standings.look(looks, &kept).expect("a look");
    let files = || {
        let told = standings.told();
        told.of(&pull(URL)).expect("the request").files()
    };
    let draft = Ci {
        draft: true,
        ..ci(HEAD, RollupState::Success, &[])
    };
    let drafted = looks(draft, &["a.rs"]);
    look(&drafted);
    standings.list(&drafted, &kept, standings.changes());
    assert_eq!(files(), None, "a draft");

    let first = looks(ci(HEAD, RollupState::Success, &[]), &["a.rs"]);
    standings.hear(&event(Kind::PullRequest));
    look(&first);
    assert_eq!(files(), None, "not listed yet");
    standings.list(&first, &kept, standings.changes());
    assert_eq!(files(), Some(vec!["a.rs".to_owned()]));
    let same = looks(ci(HEAD, RollupState::Failure, &["Tests"]), &["b.rs"]);
    standings.hear(&event(Kind::CheckSuite));
    look(&same);
    standings.list(&same, &kept, standings.changes());
    assert_eq!(files(), Some(vec!["a.rs".to_owned()]), "the list stands");

    let pushed = looks(ci(MERGED, RollupState::Success, &[]), &["b.rs"]);
    standings.hear(&event(Kind::PullRequest));
    look(&pushed);
    assert_eq!(files(), None, "another head");
    standings.list(&pushed, &kept, standings.changes());
    assert_eq!(files(), Some(vec!["b.rs".to_owned()]));
}

/// The daemon counts the file diffs it keeps for the open requests: for each request whose files are listed, their
/// owned bytes, the largest, and how many are open; none before the first list. Breaks, each in turn: count before the
/// files are listed; leave a file's patch out of the bytes; count the separate paths twice or not at all; give the sum for
/// the largest; or count a request that is merged for an open one.
#[test]
fn the_daemon_counts_the_file_diffs_it_keeps() {
    use co_core::daemon::{
        CountsMemory,
        MemoryKind,
        MemoryTable,
    };
    let desk = Desk::open();
    let cache = TempDir::new().expect("a folder");
    let merged = pr!(10);
    let linked = PrLinked {
        url: pull(merged).into(),
        author: String::new(),
    };
    desk.write("developer", linked);
    let mut github = github(ci(HEAD, RollupState::Success, &[]));
    let state = MergeState {
        state: PrState::Merged,
        ..open_state(MergeStatus::Unknown)
    };
    github.merge_state.insert(merged.to_owned(), state);
    let passed = ci(HEAD, RollupState::Success, &[]);
    github.ci.insert(merged.to_owned(), passed);
    github.activities.insert(merged.to_owned(), quiet());
    github.files = [
        (URL.to_owned(), vec!["a.rs".to_owned(), "b.rs".to_owned()]),
        (merged.to_owned(), vec!["a.rs".to_owned()]),
    ]
    .into();
    github.patches = [
        ("a.rs".to_owned(), "aaa".to_owned()),
        ("b.rs".to_owned(), "bbbbbb".to_owned()),
    ]
    .into();
    let github = Arc::new(github);
    let looks = desk.request_sources(&github, cache.path());
    let standings = OpenRequests::of(room(cache.path()));
    let kept = KeptFiles::default();
    standings.hear(&event(Kind::PullRequest));
    standings.look(&looks, &kept).expect("a look");
    assert_eq!(standings.held(), vec![], "none before the files are listed");
    standings.list(&looks, &kept, standings.changes());
    // a.rs: 4 (filename) + 8 ("modified") + 3 (patch); b.rs: 4 + 8 + 6; and the paths "a.rs" + "b.rs" = 8.
    let largest = (4 + 8 + 3) + (4 + 8 + 6) + 8;
    let bytes = largest + (4 + 8 + 3) + 4;
    assert_eq!(
        standings.held(),
        vec![MemoryTable {
            kind: MemoryKind::GitHubFiles,
            entries: 2,
            open: Some(1),
            bytes,
            largest: Some(largest),
        }]
    );
}

/// Something done beside a request, as a label or another text, moves nothing that is held of it as the event names it.
/// Breaks: ask at each label; or pass over one that names another head, another base or a draft, as the event before it may
/// be lost, or a changed title, base or merge by itself.
#[test]
fn what_is_done_beside_a_request_asks_nothing_of_it() {
    let round = Round::of(ci(HEAD, RollupState::Success, &[]));
    let mut second = 0;
    let mut asks = || {
        second += 1;
        round.asks(Duration::from_secs(second), ["merge_states", "looks"])
    };
    assert_eq!(asks(), [0, 1], "the first look");
    for (head, base, draft, change, asked) in [
        (HEAD, "main", false, PrChange::Aside, [0, 0]),
        (MERGED, "main", false, PrChange::Aside, [0, 1]),
        (HEAD, "next", false, PrChange::Aside, [0, 1]),
        (HEAD, "main", true, PrChange::Aside, [0, 1]),
        (HEAD, "main", false, PrChange::Edited, [0, 1]),
    ] {
        round.hears(GitHubEvent {
            head: Some(commit_id(head)),
            change: Some(change),
            base: Some(Base {
                branch: base.to_owned(),
                tip: commit_id(MERGED),
            }),
            draft: Some(draft),
            ..event(Kind::PullRequest)
        });
        assert_eq!(asks(), asked, "{change:?} at {head}, {base}, {draft}");
    }
}

/// The event of a push was lost, and the list of its repository, read for another request, shows the new head while the
/// request itself is held at the old one. Break: take the request for known at a head that the list alone has.
#[test]
fn a_label_at_a_head_that_the_list_alone_has_mends_a_lost_push() {
    let mut round = Round::of(ci(HEAD, RollupState::Success, &[]));
    let pr = pull(URL);
    let asks = |round: &Round, second| round.asks(Duration::from_secs(second), ["looks"]);
    assert_eq!(asks(&round, 1), [1], "the first look");
    let mut lists = github(ci(HEAD, RollupState::Success, &[]));
    let pushed = OpenPull {
        pr: pr.clone(),
        title: String::new(),
        body: String::new(),
        draft: false,
        opened: Stopped.now().into(),
        branch: "t9".to_owned(),
        base: "main".to_owned(),
        fork: false,
        ours: true,
        lines: 1,
        files: Vec::new(),
        commits: vec![commit_id(MERGED)],
    };
    lists.open_in.insert(pr.repo.to_string(), vec![pushed]);
    let own = mem::replace(&mut round.looks.github, Arc::new(lists));
    round.standings.work_goes_on_in([pr.repo].into());
    round.standings.list_open(&round.looks);
    round.looks.github = own;

    round.hears(GitHubEvent {
        head: Some(commit_id(MERGED)),
        change: Some(PrChange::Aside),
        ..event(Kind::PullRequest)
    });
    assert_eq!(asks(&round, 2), [1]);
}

/// GitHub tells of one act by several events, and one look answers them all. Break: begin it at the first of them.
#[test]
fn the_events_of_one_act_are_answered_by_one_look() {
    let Round {
        standings,
        github,
        looks,
        desk,
        _known: known,
        ..
    } = Round::of(ci(HEAD, RollupState::Success, &[]));
    let (looked, ended) = mpsc::channel();
    let follows = Arc::clone(&standings).follow(looks, move || {
        let _ = looked.send(());
    });
    follows.expect("a thread");
    let long = Duration::from_secs(30);
    ended.recv_timeout(long).expect("the first look");
    github.take_calls();
    for change in [PrChange::Pushed, PrChange::Edited, PrChange::Edited] {
        standings.hear(&GitHubEvent {
            head: Some(commit_id(HEAD)),
            change: Some(change),
            ..event(Kind::PullRequest)
        });
        let early = ended.recv_timeout(Duration::from_secs(1));
        assert!(early.is_err(), "a look between two events");
    }
    ended.recv_timeout(long).expect("the look they call for");
    assert_eq!(github.take_calls()["looks"].calls, 1);
    drop((desk, known));
}

/// The requests under review are told once a look has read them, a draft's left out, and whether the company opened each.
/// The heads of the linked ones are told with a draft's.
/// Breaks: leave the draft out of the linked heads; tell none before the first look as if no request were open; take a stranger's for ours;
/// leave out one from a fork; take one from there for ours, since we opened it; or leave out the head of one that merged and is reviewed on.
#[test]
fn the_requests_under_review_are_not_known_before_the_first_look() {
    let desk = Desk::open();
    let cache = TempDir::new().expect("a folder");
    let standings = OpenRequests::of(room(cache.path()));
    let pushed: At = "2026-07-20T10:00:00+00:00".parse().expect("a moment");
    let look = |ci: Ci| {
        let activity = Activity {
            pushed: Some(pushed),
            notes: Vec::new(),
            opener: ci.opener.clone(),
        };
        let github = Arc::new(FakeGitHub {
            activities: [(URL.to_owned(), activity)].into(),
            ..github(ci)
        });
        let looks = desk.request_sources(&github, cache.path());
        standings
            .look(&looks, &KeptFiles::default())
            .expect("a look");
        standings.list_open(&looks);
        standings.under_review(&pull(URL).repo)
    };
    assert_eq!(standings.under_review(&pull(URL).repo), None);
    let ready = ci(HEAD, RollupState::Success, &[]);
    let draft = Ci {
        draft: true,
        ..ready.clone()
    };
    let open = UnderReview {
        name: pull(URL).into(),
        head: ready.head.clone(),
        base: ReviewBase::Branch(ready.base.clone()),
        below: None,
        ours: true,
        branch: Some(ready.branch.clone()),
        draft: false,
        pushed: Some(pushed.into()),
    };
    let begun = UnderReview {
        draft: true,
        ..open.clone()
    };
    assert_eq!(look(draft), Some(vec![begun]));
    assert_eq!(
        standings.told().linked_heads(),
        BTreeMap::from([(pull(URL), ready.head.clone())])
    );
    standings.hear(&event(Kind::PullRequest));
    assert_eq!(look(ready.clone()), Some(vec![open.clone()]));
    standings.hear(&event(Kind::PullRequest));
    let stranger = Ci {
        opener: "stranger".into(),
        ..ready.clone()
    };
    let forked = Ci {
        cross: true,
        ..ready
    };
    let theirs = UnderReview {
        ours: false,
        branch: None,
        ..open
    };
    assert_eq!(look(stranger), Some(vec![theirs.clone()]));
    standings.hear(&event(Kind::PullRequest));
    let other = URL.replace("/pull/9", "/pull/31");
    let owed = ReviewOwed {
        url: pull(&other),
        head: commit_id("e"),
    };
    let settled = PrSettled {
        url: pull(&other).into(),
        state: PrState::Merged,
    };
    for body in [linked(&other), owed.into(), settled.into()] {
        let manager = session("local_manager");
        desk.folder
            .append("T-0001", &manager, body, None)
            .expect("an event");
    }
    assert_eq!(look(forked), Some(vec![theirs]));
    let heads = standings.told().linked_heads();
    assert_eq!(heads.get(&pull(&other)), Some(&commit_id("e")));
}

/// The merge table and the list of a request's files read GitHub once between them, also after a push the reviews are not
/// at yet, and a list GitHub refused is left alone for a while. Breaks, each in turn: keep them for the merge table by
/// the head the reviews are in at; ask again for a refused list at each look.
#[test]
fn a_requests_files_are_read_once_whoever_asks() {
    let desk = Desk::open();
    desk.at_merge();
    // Its files tell that a developer reviews it too.
    desk.write("peer", verdict_of("developer", Decision::Approve));
    let kept = KeptFiles::default();
    let reads = |github: FakeGitHub| {
        let cache = TempDir::new().expect("a folder");
        let github = Arc::new(github);
        let reading = github.clone();
        let looks = RequestSources {
            store: Arc::clone(desk.folder.shared().reading()),
            settings: configured(desk.config.clone(), StaffLimits::default()),
            github: github.clone(),
            carry: Arc::new(KeptCarry::new(
                github.clone(),
                Known::new(cache.path()),
                Carry::monotonic(),
            )),
            checks: Box::new(move |prs| reading.checks(prs)),
        };
        let standings = OpenRequests::of(room(cache.path()));
        for _ in 0..2 {
            standings.look(&looks, &kept).expect("a look");
            standings.list(&looks, &kept, standings.changes());
        }
        let told = standings.told();
        let at_merge = told.of(&pull(URL)).expect("the request").merge.is_some();
        (at_merge, github.file_reads.load(Ordering::Relaxed))
    };
    let at = |head: &str| {
        let mut github = github(ci(head, RollupState::Success, &[]));
        github.add(URL, HEAD, &["src/lib.rs"]);
        github.add(URL, head, &["src/lib.rs"]);
        github
    };
    assert_eq!(reads(at(HEAD)), (true, 1));
    assert_eq!(reads(at(MERGED)), (true, 1), "a push");
    let refusing = FakeGitHub {
        merge_state: [].into(),
        files: [].into(),
        ..github(ci(
            "cccccccccccccccccccccccccccccccccccccccc",
            RollupState::Success,
            &[],
        ))
    };
    assert_eq!(reads(refusing), (false, 1), "refused");
}

/// An event of GitHub has the thread look again, and so does the start of checks that had ended. Breaks, each in turn:
/// leave the events out of what it waits for; pass over each run that goes on; say that events come before one did; list
/// the files outside the guard, and the thread ends with the first listing that panics.
#[test]
fn an_event_has_the_thread_look_again() {
    let desk = Desk::open();
    let cache = TempDir::new().expect("a folder");
    let room = room(cache.path());
    let standings = Arc::new(OpenRequests::of(room.clone()));
    let github = Arc::new(github(ci(HEAD, RollupState::Success, &[])));
    *github.while_listing.lock().expect("a lock") =
        Some(Box::new(|| panic!("a listing that panics")));
    let reading = github.clone();
    let looks_begun = Arc::new(AtomicUsize::new(0));
    let begun = looks_begun.clone();
    let looks = RequestSources {
        store: Arc::clone(desk.folder.shared().reading()),
        settings: configured(desk.config.clone(), StaffLimits::default()),
        github: github.clone(),
        carry: Arc::new(KeptCarry::new(
            github,
            Known::new(cache.path()),
            Carry::monotonic(),
        )),
        checks: Box::new(move |prs| {
            begun.fetch_add(1, Ordering::SeqCst);
            reading.checks(prs)
        }),
    };
    Arc::clone(&standings)
        .follow(looks, || ())
        .expect("a thread");
    // Listing the files counts as told anew, so the looks are counted where each reads the checks.
    let looked = |times: usize| {
        let deadline = Instant::now() + Duration::from_secs(20);
        room.wait(deadline, |_| {
            (looks_begun.load(Ordering::SeqCst) >= times).then_some(())
        })
    };
    assert_eq!(looked(1), Some(()));
    assert!(!standings.hears());
    standings.hear(&event(Kind::PullRequest));
    assert!(standings.hears());
    assert_eq!(looked(2), Some(()));
    standings.hear(&GitHubEvent {
        head: Some(commit_id(HEAD)),
        going: true,
        ..event(Kind::CheckSuite)
    });
    assert_eq!(looked(3), Some(()), "ended checks start again");
}

/// What GitHub did not tell is asked again soon, though no event comes. Break: leave the verdicts out that GitHub did not
/// tell to count.
#[test]
fn a_look_that_left_something_untold_is_followed_soon() {
    let desk = Desk::open();
    desk.at_merge();
    desk.self_review(MERGED);
    let rest = |github: &FakeGitHub| {
        let cache = TempDir::new().expect("a folder");
        let mut carry = Carry::new(github, Known::new(cache.path()), Carry::monotonic());
        desk.look(github, &mut carry, &Told::default(), &MovedRepos::default())
            .rest()
    };
    let mut told = github(ci(MERGED, RollupState::Success, &[]));
    told.add(URL, MERGED, &["src/lib.rs"]);
    assert_eq!(rest(&told), Duration::from_secs(5 * 60));
    let failing = FakeGitHub {
        parents_fail: true,
        activities: Default::default(),
        ..github(ci(MERGED, RollupState::Success, &[]))
    };
    assert_eq!(rest(&failing), Duration::from_secs(15));
}

/// What a request lacks is asked at the head GitHub names, also before anybody wrote of it. Break: record no more than
/// its thread's own head asks.
#[test]
fn a_look_tells_the_reviews_at_a_head_nobody_wrote_of() {
    let desk = Desk::open();
    desk.at_merge();
    let pushed = github(ci(MERGED, RollupState::Success, &[]));
    let told = desk.look(
        &pushed,
        &mut NoCarry,
        &Told::default(),
        &MovedRepos::default(),
    );
    let task = desk.folder.store().load(&desk.task).expect("the task");
    let (pr, head) = (pull(URL), commit_id(MERGED));
    let mut carried = told.carried();
    let reviews = task
        .turns(&mut carried)
        .reviews(&pr, Some(&head))
        .map(|reviews| reviews.len());
    assert_eq!(reviews, Ok(0));
}

/// The link of a request of another account than [`URL`]'s, which no task links.
const ELSEWHERE: &str = "https://github.com/acme/shop/pull/12";

/// [`github`] with [`ELSEWHERE`] as PR 9 is, both with their checks as `state`, and what was written on each read.
fn two_accounts(state: RollupState) -> FakeGitHub {
    let mut github = github(ci(HEAD, state, &[]));
    let nothing = Activity {
        pushed: None,
        notes: Vec::new(),
        opener: app(),
    };
    for pr in [URL, ELSEWHERE] {
        github
            .merge_state
            .insert(pr.to_owned(), github.merge_state[URL].clone());
        github.ci.insert(pr.to_owned(), github.ci[URL].clone());
        github.activities.insert(pr.to_owned(), nothing.clone());
    }
    github
}

/// [`two_accounts`] with the limit of the account of [`URL`] used up.
fn one_paused(state: RollupState) -> FakeGitHub {
    FakeGitHub {
        paused: ["ada".to_owned()].into(),
        ..two_accounts(state)
    }
}

/// One account's used-up limit leaves the other's requests told. Breaks: fail the whole look, and the other's red checks
/// stay unknown; take the request not read for one that is gone; call it as fresh as the look; or give no time of its last read.
#[test]
fn a_used_up_limit_stops_the_requests_of_its_own_account_alone() {
    let mut desk = Desk::open();
    desk.named = [pull(ELSEWHERE)].into();
    let none = MovedRepos::default();
    let passed = two_accounts(RollupState::Success);
    let first = desk.look(&passed, &mut NoCarry, &Told::default(), &none);
    let start = desk.now;
    let red = |told: &Told, pr: &str| {
        told.of(&pull(pr))
            .and_then(|one| one.ci.clone())
            .map(|ci| ci.red())
    };

    desk.now = start + Duration::from_secs(301);
    let part = desk.look(
        &one_paused(RollupState::Failure),
        &mut NoCarry,
        &first,
        &none,
    );
    assert_eq!(part.at(), Some(desk.now), "the look came through");
    assert_eq!(
        [URL, ELSEWHERE].map(|pr| red(&part, pr)),
        [Some(false), Some(true)]
    );
    assert!(part.fresh(&pull(ELSEWHERE), desk.now).is_some());
    assert!(
        part.fresh(&pull(URL), desk.now).is_none(),
        "it was told five minutes ago"
    );
    assert_eq!(
        part.old_reads(&pull(URL), desk.now),
        (Some(start), Some(start))
    );
    assert_eq!(
        part.rest(),
        Duration::from_secs(15),
        "it is asked about again soon"
    );

    let back = desk.look(
        &two_accounts(RollupState::Failure),
        &mut NoCarry,
        &part,
        &none,
    );
    assert_eq!([URL, ELSEWHERE].map(|pr| red(&back, pr)), [Some(true); 2]);
    assert!(back.fresh(&pull(URL), desk.now).is_some());
}

/// Break: forget the event of a request that was not read, and its new merge state shows five minutes later; or ask of
/// the other account's requests again each time.
#[test]
fn an_event_of_a_paused_account_is_answered_once_its_limit_is_back() {
    let mut desk = Desk::open();
    desk.named = [pull(ELSEWHERE)].into();
    let none = MovedRepos::default();
    let first = desk.look(
        &two_accounts(RollupState::Success),
        &mut NoCarry,
        &Told::default(),
        &none,
    );
    desk.now += Duration::from_secs(20);
    let part = desk.look(
        &one_paused(RollupState::Success),
        &mut NoCarry,
        &first,
        &moved(Kind::PullRequest),
    );
    desk.now += Duration::from_secs(20);
    let back = two_accounts(RollupState::Success);
    desk.look(&back, &mut NoCarry, &part, &none);
    assert_eq!(back.batched(Batch::MergeStates), [URL]);
}

/// Breaks: say nothing of the age where the look itself is new, and a move that is missing reads as no move; or nothing of
/// a request that no look has read yet.
#[test]
fn moves_name_the_age_of_what_a_paused_account_does_not_tell() {
    let mut desk = Desk::open();
    desk.named = [pull(ELSEWHERE)].into();
    let none = MovedRepos::default();
    let first = desk.look(
        &two_accounts(RollupState::Success),
        &mut NoCarry,
        &Told::default(),
        &none,
    );
    desk.now += Duration::from_secs(420);
    let part = desk.look(
        &one_paused(RollupState::Success),
        &mut NoCarry,
        &first,
        &none,
    );
    assert_eq!(Behind::of(&part, desk.now), Some(Behind::Part(7)));

    let start = desk.look(
        &one_paused(RollupState::Success),
        &mut NoCarry,
        &Told::default(),
        &none,
    );
    assert_eq!(Behind::of(&start, desk.now), Some(Behind::Untold));
    let later = desk.look(
        &one_paused(RollupState::Success),
        &mut NoCarry,
        &start,
        &none,
    );
    assert_eq!(Behind::of(&later, desk.now), Some(Behind::Untold));
    let back = desk.look(
        &two_accounts(RollupState::Success),
        &mut NoCarry,
        &later,
        &none,
    );
    assert_eq!(Behind::of(&back, desk.now), None);
}

/// Break: read every open task's plan for a developer who cannot receive the idle-rows move, skip a task's plan for its
/// lead while a request is unsettled, or drop the owner's hold from [`Next`].
#[test]
fn developer_next_reads_no_plan_and_carries_the_hold() {
    let desk = Desk::open();
    let plan =
        "| task | owner | state |\n|---|---|---|\n| A | free (developer) | open |\n";
    fs::write(desk.folder.root().join(&desk.task).join("plan.md"), plan).expect("a plan");
    let hold = Change::Held {
        at: AT.parse().expect("a moment"),
        entry: "W-0001".to_owned(),
        words: "stop all work".to_owned(),
        except: Except::default(),
    };
    let line = hold.line().expect("a line");
    desk.folder
        .store()
        .write(|write| write.add_lines(FOLDER, slice::from_ref(&line), "staff"))
        .expect("a hold");

    let staff = KeptStaff::of(Arc::clone(desk.folder.shared().reading()));
    staff.members().expect("warm staff");
    let reads = Reads {
        store: desk.folder.store(),
        staff: Some(&staff),
        limits: &StaffLimits::default(),
        build: desk.folder.build(),
        asks_word: false,
        told: None,
        movers: None,
        conflicts: Some(&ConflictsTold::default()),
        ledger: None,
        holds: &|_| Ok(Vec::new()),
        questions: &|_| Ok(TaskQuestions::default()),
    };

    // While PR 9 is still unsettled: developer reads no plan.md, lead still reads plan.md.
    let before = Used::so_far();
    let dev = Next::of("local_developer", &reads, Vec::new()).expect("developer next");
    let after = Used::so_far();
    assert_eq!(
        after.looks - before.looks,
        0,
        "kept staff skips stamp looks"
    );
    assert_eq!(after.files - before.files, 0, "developer reads no plan.md");
    assert!(
        dev.hold
            .as_deref()
            .is_some_and(|text| text.starts_with("held by Ada since ")),
        "{:?}",
        dev.hold
    );

    let before = Used::so_far();
    Next::of("local_team-lead", &reads, Vec::new()).expect("lead next");
    let after = Used::so_far();
    assert_eq!(
        after.looks - before.looks,
        0,
        "kept staff skips stamp looks"
    );
    assert_eq!(
        after.files - before.files,
        1,
        "lead reads plan.md even with an open request"
    );

    // Once PR 9 settles: developer still reads no plan.md, lead receives the idle-rows move.
    desk.write(
        "manager",
        PrSettled {
            url: pull(URL).into(),
            state: PrState::Merged,
        },
    );
    staff.members().expect("refresh staff");

    let before = Used::so_far();
    Next::of("local_developer", &reads, Vec::new()).expect("developer next");
    let after = Used::so_far();
    assert_eq!(
        after.looks - before.looks,
        0,
        "kept staff skips stamp looks"
    );
    assert_eq!(after.files - before.files, 0, "developer reads no plan.md");

    let before = Used::so_far();
    let lead = Next::of("local_team-lead", &reads, Vec::new()).expect("lead next");
    let after = Used::so_far();
    assert_eq!(
        after.looks - before.looks,
        0,
        "kept staff skips stamp looks"
    );
    let moves = &lead.moves;
    assert!(
        moves.iter().any(|m| m
            .why
            .iter()
            .any(|why| why.contains("close or move on plan rows"))),
        "{moves:?}"
    );
}

/// Breaks: show the notes that wait to every member; show one kept just now; or leave out why one waits that the day's dollars hold
/// back.
#[test]
fn a_team_lead_sees_the_notes_that_wait_too_long() {
    let desk = Desk::open();
    let store = desk.folder.shared();
    let now = store.reading().now();
    let day = SignedDuration::from_hours(24);
    let [old, new] = [now - day, now].map(|at| {
        let kept = store.keeps_note("ada", at.into());
        kept.expect("a note")
    });
    for (key, role) in [("team-lead", "team-lead"), ("developer", "developer")] {
        let line = hired(AT, &format!("local_{key}"), key, role);
        let log =
            store.write(|write| write.add_lines(FOLDER, slice::from_ref(&line), "staff"));
        log.expect("the staff");
    }
    let cache = TempDir::new().expect("a folder");
    let standings = Arc::new(OpenRequests::of(room(cache.path())));
    let nexts = desk.nexts(cache.path(), &standings);
    let late = |key: &str| {
        let session = format!("local_{key}");
        let asking = Asking {
            name: member_name(key),
            member: session.parse().expect("a session"),
            session: session.parse().expect("a session"),
        };
        let next = Answer::<NextRoute>::answer(&nexts, &asking, ()).expect("the moves");
        let late = next.unjudged.into_iter();
        late.map(|one| (one.id, one.spent)).collect::<Vec<_>>()
    };
    assert_eq!(late("team-lead"), [(old, false)]);
    assert_eq!(late("developer"), []);

    let records = &nexts.records.folder;
    fs::create_dir_all(records).expect("the records");
    let today = now.to_zoned(TimeZone::UTC).date();
    let spent = format!(r#"{{"told":{{"spent":"{today}"}},"posted":[]}}"#);
    fs::write(records.join("unjudged-notes.json"), spent).expect("a record");
    assert_eq!(late("team-lead"), [(old, true), (new, true)]);
}
