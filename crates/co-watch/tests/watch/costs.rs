//! What a duty's turn asks of GitHub and of the system, over 10 and over 300 tasks that hold a request each.
//!
//! [`line`] gives what each may ask for.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    error::Error,
    fs,
    path::Path,
    sync::{
        Arc,
        Mutex,
    },
};

use co_core::{
    At,
    Body,
    Build,
    ChangeName,
    Config,
    Decision,
    DecisionId,
    Home,
    Left,
    Live,
    NoteId,
    PrCoworkers,
    PrOutside,
    PrRow,
    PrSettled,
    PrState,
    Presence,
    PullRequestRef,
    QuestionId,
    Refusal,
    StaffLimits,
    StaffRow,
    Subject,
    TakeSaid,
    Taken,
    TaskId,
    Verdict,
};
use co_fixtures::{
    AnySystem,
    Folder,
    Prepared,
    clock::StoppedAt,
    cost::{
        Cost,
        FEW,
        HoldsCosts as _,
        MANY,
        line,
    },
    github::{
        FakeGitHub,
        app,
        ci_at,
        open_state,
    },
    movers::none_carried,
    pr,
    settings::{
        configured,
        settings,
    },
    tasks::{
        HEAD,
        REPO,
        TaskFolder,
        URL,
        commit_id,
        found,
        linked,
        pull,
        session,
        step,
        verdict_of,
    },
};
use co_github::{
    Activity,
    Approval,
    GitHub as _,
    Head,
    Known,
    MergeState,
    MergeStatus,
    OpenPull,
    RollupState,
};
use co_messages::{
    doubles::{
        NoSecret,
        OpenPrs,
        Unasked,
    },
    members::KeptStaff,
    messages::record::{
        MergeLine,
        Record,
    },
    msg::merge::Whose,
    question::Asking,
    send::Sending,
};
use co_run::Runs;
use co_store::{
    order::Subtask,
    task::{
        KeptFiles,
        NoCarry,
        Step,
        Tasks as _,
    },
};
use co_watch::{
    acted::Acted,
    appapprovals::{
        AppApprovals,
        ApprovalNews,
        Rounds,
    },
    approved::Approved,
    attendance::Attendance,
    authorless::Authorless,
    calls::{
        CallBoard,
        CallNews,
        Calls,
        Looked as CallsLooked,
    },
    coworkers::{
        self,
        CoworkerNews,
        Coworkers,
        Replying,
    },
    crowded::Crowded,
    decided::JudgesDecisions,
    duty::{
        Duty,
        Passed,
        Tell,
        news::Bell,
    },
    event::GitHubEvent,
    gripes::TopGripes,
    headchecks::HeadChecks,
    hook::Kind,
    lastmerge::{
        LastMerge,
        RowEnds,
    },
    leadlast::{
        LeadLast,
        Looked,
    },
    leftapprovals::LeftApprovalsDuty,
    leftover::{
        LeftoverDuty,
        WritesLeftover,
    },
    leftrows::LeftRows,
    looktells::LookTells,
    offers::{
        Judges,
        OfferNews,
        Offers,
    },
    openchanges::Here,
    openers::Openers,
    overtime::Overtime,
    placeline::PlaceLine,
    published::Releases,
    recalls::Pushes,
    reminders::DueReminders,
    resolved::Resolved,
    rounds::{
        self,
        RoundTells,
    },
    rowfree::{
        Limits,
        Rowfree,
        TakesBack,
    },
    rowruns::RowRuns,
    runends::RunEnds,
    runsover::RunsOver,
    standings::{
        MovedRepos,
        Outside,
        Told,
    },
    stillneeded::{
        Owner,
        StillNeeded,
    },
    storelink::StoreLink,
    turns::TurnServed,
    unjudged::{
        Reading,
        ReadsNotes,
        Unjudged,
    },
    unseated::Unseated,
    weekly::WeeklyRuns,
};

use jiff::Timestamp;

use crate::{
    appapprovals::Site,
    calls::{
        Idling,
        NoDesigns,
        Other,
        Sizes,
    },
    covers::Asks,
    coworkers::Ends,
    crowded::{
        self,
        Judge,
    },
    duties::Desk,
    resolved::AtWork,
    rounds::Hands,
    selfmerge::Unknown,
    unseated::Judged,
};

const NOW: &str = "2026-12-17T10:05:00Z";
const MEMBER: &str = "local_peer";
/// The first request of a [`Company`].
const FIRST: &str = pr!(100);
/// The look at the open requests, which the listener's events begin.
const OPEN_REQUESTS: &str = "open-requests";

/// No row is written.
struct Unwritten;

impl WritesLeftover for Unwritten {
    fn due(&self) -> Result<Vec<TaskId>, Refusal> {
        Ok(Vec::new())
    }

    fn write_later(&self, _: &TaskId) -> Result<Vec<String>, Refusal> {
        Ok(Vec::new())
    }

    fn write(&self, _: &TaskId, _: &ChangeName) -> Result<Option<String>, Refusal> {
        Ok(None)
    }
}

/// No end is written.
struct NoEnds;

impl RowEnds for NoEnds {
    fn frees(&self, _: &Subtask) -> Result<bool, Refusal> {
        Ok(false)
    }

    fn end(
        &self,
        _: &TaskId,
        _: &str,
        _: &BTreeSet<ChangeName>,
    ) -> Result<Vec<Tell>, Refusal> {
        Ok(Vec::new())
    }
}

/// A company with a number of tasks, each with a row at work and a request.
struct Company {
    desk: Desk,
    github: Arc<FakeGitHub>,
}

/// Members who stand so.
struct AtRest(Vec<StaffRow>);

impl Attendance for AtRest {
    fn rows(&self) -> Result<Vec<StaffRow>, Refusal> {
        Ok(self.0.clone())
    }
}

impl Limits for AtRest {
    fn limited(&self, _: &StaffRow) -> bool {
        false
    }
}

/// An owner who is asked nothing.
struct NobodyAsks;

impl Owner for NobodyAsks {
    fn hidden(&self) -> Result<BTreeSet<String>, Refusal> {
        Ok(BTreeSet::new())
    }

    fn ask(&self, _: Asking) -> Result<QuestionId, Refusal> {
        Err(Refusal::new("nobody is asked here"))
    }
}

/// Reads the notes of a company that has none.
struct NoneWaits;

impl JudgesDecisions for NoneWaits {
    fn judge(&self, id: DecisionId, _: Timestamp) -> Reading {
        panic!("{id} was judged")
    }
}

impl ReadsNotes for NoneWaits {
    fn read(&self, id: NoteId, _: Option<&str>, _: Timestamp) -> Reading {
        panic!("{id} was read")
    }
}

/// Gives no row back.
struct KeepsRows;

impl TakesBack for KeepsRows {
    fn take_back(&self, _: &TaskId, _: Option<At>, _: Left) -> Result<(), Refusal> {
        Err(Refusal::new("no row is given back here"))
    }
}

/// Tells of each merge line that the company merges it.
struct OfTheCompany;

impl Judges for OfTheCompany {
    fn whose(&self, _: &MergeLine) -> Result<Whose, Refusal> {
        Ok(Whose::Company)
    }
}

/// The rounds of nobody else's request.
struct NoRounds;

impl Rounds for NoRounds {
    fn approval(&self, pr: &PullRequestRef) -> Result<Approval, Refusal> {
        panic!("the round of {pr} was read")
    }
}

/// What the made-up GitHub tells of a request.
trait Tells {
    /// The request at `url` stands as `state`: its head is `sha`, its checks passed and nothing was written on it.
    fn tell(&mut self, url: &str, sha: &str, state: PrState);
}

impl Tells for FakeGitHub {
    fn tell(&mut self, url: &str, sha: &str, state: PrState) {
        let quiet = Activity {
            pushed: None,
            notes: Vec::new(),
            opener: app(),
        };
        let sha = commit_id(sha);
        self.add(url, sha.as_str(), &["src/lib.rs"]);
        let head_at = sha.clone();
        let head = Head {
            sha,
            title: "Keys that turn".to_owned(),
            ready_since: "2026-12-17T08:00:00+00:00".parse().unwrap(),
            additions: 1,
            deletions: 1,
            files: 1,
            state,
            draft: false,
            fork: false,
            author: app(),
            member: false,
            base: "main".to_owned(),
            branch: "feature".to_owned(),
            deleted_base: None,
            asked: Vec::new(),
        };
        self.head_states.insert(url.to_owned(), head);
        let merge = MergeState {
            state,
            ..open_state(MergeStatus::Clean)
        };
        self.merge_state.insert(url.to_owned(), merge);
        let checks = ci_at(head_at.as_str(), Some(RollupState::Success), "page", "main");
        self.ci.insert(url.to_owned(), checks);
        self.activities.insert(url.to_owned(), quiet);
    }
}

/// How the request of each task of a [`Company`] stands.
#[derive(Clone, Copy)]
enum Requests {
    /// Open, and nobody approved it.
    Open,
    /// Open, with the approves it requires, at its head.
    Approved,
    /// Open, with its author's approve and its reviewer's at its head: it waits for its lead.
    WaitsForLead,
    /// Open, with its reviewer's `changes` at its head, whose round goes on.
    Asked,
    Merged,
}

impl Requests {
    fn state(self) -> PrState {
        match self {
            Requests::Open
            | Requests::Approved
            | Requests::WaitsForLead
            | Requests::Asked => PrState::Open,
            Requests::Merged => PrState::Merged,
        }
    }

    /// Who gave a verdict on each, one in a position.
    fn judges(self) -> &'static [(&'static str, &'static str)] {
        match self {
            Requests::Open | Requests::Merged => &[],
            Requests::Approved => &[
                ("local_second", "developer"),
                ("local_team-lead", "team-lead"),
            ],
            Requests::WaitsForLead => {
                &[(MEMBER, "developer"), ("local_second", "developer")]
            }
            Requests::Asked => &[("local_second", "developer")],
        }
    }

    /// What each of them said.
    fn decision(self) -> Decision {
        match self {
            Requests::Asked => Decision::Changes,
            Requests::Open
            | Requests::Approved
            | Requests::WaitsForLead
            | Requests::Merged => Decision::Approve,
        }
    }

    /// The tasks of a company of each size, in a folder named by it.
    fn tasks(self) -> &'static Prepared {
        static OPEN: Prepared =
            Prepared::new("costs-open", |root| Requests::Open.fill(root));
        static APPROVED: Prepared =
            Prepared::new("costs-approved", |root| Requests::Approved.fill(root));
        static WAITS: Prepared =
            Prepared::new("costs-waits", |root| Requests::WaitsForLead.fill(root));
        static ASKED: Prepared =
            Prepared::new("costs-asked", |root| Requests::Asked.fill(root));
        static MERGED: Prepared =
            Prepared::new("costs-merged", |root| Requests::Merged.fill(root));
        match self {
            Requests::Open => &OPEN,
            Requests::Approved => &APPROVED,
            Requests::WaitsForLead => &WAITS,
            Requests::Asked => &ASKED,
            Requests::Merged => &MERGED,
        }
    }

    fn fill(self, root: &Path) -> Result<(), Box<dyn Error>> {
        for size in [FEW, MANY] {
            let company = Company::made(size, self);
            Folder(company.desk.tasks.root()).copy(&root.join(size.to_string()))?;
        }
        Ok(())
    }
}

impl Company {
    /// One with `size` tasks, [`FEW`] or [`MANY`], whose requests stand as `requests`.
    fn of(size: usize, requests: Requests) -> Company {
        let tasks = TaskFolder::copied(requests.tasks(), &size.to_string());
        Company::over(Desk::of(tasks), size, requests.state())
    }

    /// The company over the tasks `desk` has, and their requests at GitHub.
    fn over(desk: Desk, size: usize, state: PrState) -> Company {
        desk.at(NOW);
        let mut github = FakeGitHub::new();
        github.tell(URL, HEAD, state);
        for number in 0..size {
            let url = Company::request(number);
            github.tell(&url, &format!("{:x}", 0xa000 + number), state);
        }
        let open = (0..size).map(|number| OpenPull {
            pr: pull(&Company::request(number)),
            // Its number is the second at which it opened.
            ..crowded::open(number as u64 % 60, "docs/menu.md")
        });
        github.open_in.insert(REPO.to_owned(), open.collect());
        Company {
            desk,
            github: Arc::new(github),
        }
    }

    /// The link of the request of the task `number`.
    fn request(number: usize) -> String {
        format!("https://github.com/{REPO}/pull/{}", 100 + number)
    }

    /// The company of [`Company::of`], each of its events written.
    fn made(size: usize, requests: Requests) -> Company {
        let state = requests.state();
        let desk = Desk::planned(&[]);
        desk.hire(MEMBER, "dry-peer", "developer");
        let (manager, member) = (session("local_manager"), session(MEMBER));
        for number in 0..size {
            let url = Company::request(number);
            let task = desk.tasks.create("A page", &manager).id;
            let plan = "| task | owner | state |\n|---|---|---|\n| Menu: the page | dry-peer (took) | open |\n";
            fs::write(desk.tasks.root().join(&task).join("plan.md"), plan).unwrap();
            let taken = Taken {
                role: "developer".to_owned(),
                member: MEMBER.to_owned(),
                name: "dry-peer".to_owned(),
                row: "Menu".to_owned(),
                repos: vec![REPO.to_owned()],
                word: None,
                leaves: None,
                said: TakeSaid::default(),
            };
            let row = PrRow {
                url: pull(&url).into(),
                row: "Menu".to_owned(),
                beside: Vec::new(),
            };
            let mut bodies: Vec<Body> = vec![
                step(Step::Execution, ""),
                taken.into(),
                linked(&url),
                row.into(),
            ];
            if state != PrState::Open {
                bodies.push(
                    PrSettled {
                        url: pull(&url).into(),
                        state,
                    }
                    .into(),
                );
            }
            for body in bodies {
                desk.tasks.append(&task, &member, body, None).unwrap();
            }
        }
        let company = Company::over(desk, size, state);
        company.judged_by(requests.judges(), requests.decision());
        company
    }

    /// Each request has the `decision` of each of `members`, one in a position, at its head.
    fn judged_by(&self, members: &[(&str, &str)], decision: Decision) {
        let tasks = self.desk.tasks.store().reading().tasks().unwrap();
        for task in tasks.iter() {
            for pr in task.linked_prs() {
                let Some(open) = self.github.head_states.get(&pr.to_string()) else {
                    continue;
                };
                for (by, role) in members {
                    let verdict = Verdict {
                        subject: Subject::PullRequest(pr.clone()).into(),
                        sha: Some(open.sha.clone()),
                        required: vec![
                            vec!["developer".to_owned()],
                            vec!["team-lead".to_owned()],
                        ]
                        .into(),
                        ..verdict_of(role, decision)
                    };
                    self.desk
                        .tasks
                        .append(&task.id, &session(by), verdict.into(), None)
                        .unwrap();
                }
            }
        }
    }

    fn staff(&self) -> Arc<KeptStaff> {
        Arc::clone(&self.desk.staff)
    }

    fn approved(&self) -> Approved<FakeGitHub> {
        Approved {
            staff: self.staff(),
            room: Arc::clone(&self.desk.room),
            settings: settings(StaffLimits::default()),
            github: Arc::clone(&self.github),
            yes: Arc::new(Asks::of(false)),
            known: Known::new(self.desk.tasks.root().join("known")),
            unread: false,
        }
    }

    fn last_merge(&self) -> LastMerge<NoEnds> {
        LastMerge::new(self.staff(), self.desk.duties.sends.clone(), NoEnds)
    }

    fn leftover(&self) -> LeftoverDuty<Unwritten> {
        LeftoverDuty {
            staff: self.staff(),
            settings: settings(StaffLimits::default()),
            sends: self.desk.duties.sends.clone(),
            writer: Unwritten,
            tried: Vec::new(),
        }
    }

    /// A look at the open requests after `last`, with what `moved` since, and what it asked for.
    fn look(&self, last: &Told, moved: &MovedRepos) -> (Told, Cost) {
        let config = Config::load(&Build::compiled()).unwrap();
        let outside = Outside {
            store: self.desk.store.reading(),
            config: &config,
            github: &*self.github,
            files: &KeptFiles::default(),
            checks: &|prs| self.github.checks(prs),
            follows: &|_, _| false,
            named: BTreeSet::new(),
            now: NOW.parse().unwrap(),
        };
        Cost::of(&self.github, || {
            Told::read(&outside, &mut NoCarry, last, moved).unwrap()
        })
    }

    fn lead_last(&self) -> LeadLast<FakeGitHub> {
        let mut config = Config::load(&Build::compiled()).unwrap();
        // The reviewers' calls ask the leads.
        config.routing.reviewers_called =
            Some("2026-12-01T00:00:00+00:00".parse().unwrap());
        LeadLast {
            staff: self.staff(),
            sends: self.desk.duties.sends.clone(),
            carry: self.desk.carry(&self.github),
            github: Arc::clone(&self.github),
            settings: configured(config, StaffLimits::default()),
            turns: none_carried(),
            looked: Looked::default(),
        }
    }

    fn round_tells(&self) -> RoundTells<Hands> {
        RoundTells {
            hands: Hands::default(),
            staff: self.staff(),
            room: Arc::clone(&self.desk.room),
            carry: self.desk.carry(&self.github),
            settings: settings(StaffLimits::default()),
            turns: none_carried(),
            work: self.desk.tasks.root().with_file_name("work"),
            home: Home::at("/nowhere"),
            runner: Arc::new(AnySystem),
            looked: rounds::Looked::default(),
        }
    }

    fn authorless(&self) -> Authorless<FakeGitHub> {
        Authorless {
            staff: self.staff(),
            sends: self.desk.duties.sends.clone(),
            settings: settings(StaffLimits::default()),
            github: Arc::clone(&self.github),
            known: Known::new(self.desk.tasks.root().join("known")),
            turns: none_carried(),
            unread: false,
        }
    }

    fn left_rows(&self) -> LeftRows {
        LeftRows {
            staff: self.staff(),
            settings: settings(StaffLimits::default()),
            store: Arc::clone(self.desk.store.reading()),
            tried: Vec::new(),
        }
    }

    fn look_tells(&self) -> LookTells {
        LookTells {
            staff: self.staff(),
            sends: self.desk.duties.sends.clone(),
            store: Arc::clone(self.desk.store.reading()),
        }
    }

    fn reminders(&self) -> DueReminders {
        DueReminders {
            store: Arc::clone(self.desk.store.reading()),
        }
    }

    fn runs(&self) -> Runs {
        let queue = self.desk.tasks.root().with_file_name("queue");
        fs::create_dir_all(&queue).unwrap();
        Runs::at(queue).unwrap()
    }

    /// The member at rest.
    fn at_rest(&self) -> AtRest {
        AtRest(vec![StaffRow {
            session: MEMBER.to_owned(),
            name: "dry-peer".to_owned(),
            role: "developer".to_owned(),
            hired: "2026-12-01".to_owned(),
            state: Presence::Idle,
            since: None,
            unread: 0,
            woke: None,
            limits: Vec::new(),
            older_settings: false,
        }])
    }

    fn overtime(&self) -> Overtime {
        let build = self.desk.tasks.root().with_file_name("times");
        fs::create_dir_all(&build).unwrap();
        fs::write(build.join("times.toml"), "[points]\n1 = \"15m\"\n").unwrap();
        let line = PlaceLine::open(
            self.desk.tasks.root().with_file_name(PlaceLine::FILE),
            Arc::clone(&self.desk.room),
            Arc::new(self.desk.tasks.clock().clone()),
        );
        Overtime {
            store: Arc::clone(self.desk.store.reading()),
            room: Arc::clone(&self.desk.room),
            runs: Arc::new(RowRuns::of(Some(self.runs()))),
            line: Arc::new(line.unwrap()),
            build: Build::at(build),
            sends: self.desk.duties.sends.clone(),
        }
    }

    fn openers(&self) -> Openers<FakeGitHub> {
        Openers {
            store: Arc::clone(&self.desk.store),
            github: Arc::clone(&self.github),
            settings: settings(StaffLimits::default()),
            ours: Default::default(),
            hidden: Default::default(),
            strangers: Default::default(),
        }
    }

    /// A coworker opened each request, and its reviewer asks for one change there.
    fn of_coworkers(&self) {
        let written = &self.desk.tasks;
        let tasks = written.store().reading().tasks().unwrap();
        let links = tasks
            .iter()
            .flat_map(|task| task.linked_prs().map(move |url| (&task.id, url)));
        for (task, url) in links {
            let outside = PrOutside {
                url: url.clone(),
                author: "bo".to_owned(),
            };
            let theirs = PrCoworkers { url: url.clone() };
            let changes = Verdict {
                subject: Subject::from(url).into(),
                findings: vec![found()],
                ..verdict_of("developer", Decision::Changes)
            };
            let bodies: [Body; 3] = [outside.into(), theirs.into(), changes.into()];
            for body in bodies {
                written.append(task, &session(MEMBER), body, None).unwrap();
            }
        }
    }

    fn coworkers(&self) -> Coworkers<FakeGitHub> {
        let set = settings(StaffLimits::default());
        Coworkers {
            staff: self.staff(),
            sends: self.desk.duties.sends.clone(),
            github: Arc::clone(&self.github),
            replying: Arc::new(Replying {
                store: Arc::clone(&self.desk.store),
                acting: Some(Arc::clone(&self.github) as Arc<_>),
                settings: set.clone(),
            }),
            build: set.now().build.clone(),
            carry: self.desk.carry(&self.github),
            turns: none_carried(),
            records: Arc::new(Ends(Arc::clone(&self.desk.store))),
            news: CoworkerNews::of(Arc::clone(&self.desk.room)),
            looked: coworkers::Looked::default(),
        }
    }

    fn published(&self) -> Releases<FakeGitHub> {
        Releases {
            store: Arc::clone(&self.desk.store),
            github: Arc::clone(&self.github),
            room: Arc::clone(&self.desk.room),
            settings: settings(StaffLimits::default()),
        }
    }

    fn runs_over(&self) -> RunsOver {
        RunsOver {
            runs: self.runs(),
            store: Arc::clone(&self.desk.store),
            room: Arc::clone(&self.desk.room),
            settings: settings(StaffLimits::default()),
        }
    }

    fn still_needed(&self) -> StillNeeded<NobodyAsks> {
        StillNeeded {
            store: Arc::clone(&self.desk.store),
            sends: self.desk.duties.sends.clone(),
            settings: settings(StaffLimits::default()),
            owner: NobodyAsks,
        }
    }

    fn resolved(&self) -> Resolved<AtWork> {
        Resolved {
            store: Arc::clone(self.desk.store.reading()),
            staff: self.staff(),
            settings: settings(StaffLimits::default()),
            room: Arc::clone(&self.desk.room),
            offers: AtWork,
            co: "bin/co".into(),
            again: None,
        }
    }

    fn rowfree(&self) -> Rowfree<AtRest, KeepsRows> {
        Rowfree {
            store: Arc::clone(self.desk.store.reading()),
            sends: self.desk.duties.sends.clone(),
            attendance: self.at_rest(),
            gives: KeepsRows,
            runs: self.runs(),
            work: self.desk.tasks.root().with_file_name("work"),
            home: Home::at("/nowhere"),
            runner: Arc::new(AnySystem),
            co: "bin/co".into(),
        }
    }

    fn gripes(&self) -> TopGripes {
        TopGripes {
            store: Arc::clone(self.desk.store.reading()),
            build: Build::compiled(),
        }
    }

    fn calls(&self) -> Calls<FakeGitHub, AtRest> {
        let mut config = Config::load(&Build::compiled()).unwrap();
        config.routing.reviewers_called =
            Some("2026-12-01T00:00:00+00:00".parse().unwrap());
        let staff = self.staff();
        let (news, board) = (
            CallNews::of(Arc::clone(&self.desk.room)),
            CallBoard::of(Live::default()),
        );
        Calls {
            staff,
            store: Arc::clone(&self.desk.store),
            sends: self.desk.duties.sends.clone(),
            checks: Arc::new(HeadChecks::of(
                Arc::clone(&self.github),
                Arc::clone(&self.desk.room),
            )),
            carry: self.desk.carry(&self.github),
            github: Arc::clone(&self.github),
            settings: configured(config, StaffLimits::default()),
            attendance: self.at_rest(),
            news,
            board,
            pushes: Pushes(
                self.desk
                    .tasks
                    .root()
                    .with_file_name("told")
                    .join(Pushes::FILE),
            ),
            sides: Arc::new(Other(Vec::new())),
            designs: Arc::new(NoDesigns),
            yes: Arc::new(Asks::of(false)),
            sizes: Arc::new(Sizes::default()),
            idle: Arc::new(Idling::default()),
            exchange: Bell::hung().0,
            seed: 0,
            looked: CallsLooked::default(),
        }
    }

    fn unjudged(&self) -> Unjudged {
        Unjudged {
            store: Arc::clone(self.desk.store.reading()),
            sends: self.desk.duties.sends.clone(),
            staff: self.staff(),
            settings: settings(StaffLimits::default()),
            build: Build::compiled(),
            reads: Arc::new(NoneWaits),
            judges: Arc::new(NoneWaits),
            due: None,
        }
    }

    /// Its board is known, and none of its requests was judged.
    fn unseated(&self) -> Unseated {
        let board = CallBoard::of(Live::default());
        board.show(BTreeMap::new(), BTreeMap::new());
        Unseated {
            staff: self.staff(),
            sends: self.desk.duties.sends.clone(),
            settings: settings(StaffLimits::default()),
            board,
            lacks: Arc::new(Judged::default()),
            carried: none_carried(),
            next: None,
        }
    }

    fn acted(&self) -> Acted {
        Acted {
            sends: self.desk.duties.sends.clone(),
            staff: self.staff(),
        }
    }

    fn store_link(&self) -> StoreLink {
        StoreLink {
            store: Arc::clone(self.desk.store.reading()),
        }
    }

    fn run_ends(&self) -> RunEnds {
        RunEnds {
            runs: self.runs(),
            build: Build::compiled(),
            staff: self.staff(),
            room: Arc::clone(&self.desk.room),
            due: None,
        }
    }

    fn crowded(&self) -> Crowded<FakeGitHub> {
        Judge::over(
            &self.desk,
            Arc::clone(&self.github),
            CallBoard::of(Live::default()),
        )
        .duty()
    }

    /// The duty over a merge line on each request.
    fn offers(&self) -> Offers<FakeGitHub, OfTheCompany> {
        for (number, url) in self.github.head_states.keys().enumerate() {
            let line = MergeLine {
                id: format!("M-{}", 900_000 + number).parse().unwrap(),
                by: MEMBER.to_owned(),
                pr: pull(url),
                sha: self.github.head_states[url].sha.to_string(),
                tested_on: None,
                unnamed: None,
                by_itself: None,
                what: None,
            };
            self.desk.room.add(vec![Record::MergeLine(line)]).unwrap();
        }
        let sending = Sending {
            room: Arc::clone(&self.desk.room),
            staff: self.staff(),
            secrets: Arc::new(NoSecret),
            settlements: Arc::new(OpenPrs),
            hearing: Arc::new(Unasked),
            clock: Arc::new(StoppedAt(NOW.parse().unwrap())),
            settings: settings(StaffLimits::default()),
        };
        let news = OfferNews::of(Arc::clone(&self.desk.room));
        Offers::of(
            self.staff(),
            sending,
            Arc::clone(&self.github),
            OfTheCompany,
            (
                news,
                Arc::new(TurnServed {
                    state: self.desk.state.path().to_owned(),
                    reviewed: Arc::new(Unknown),
                    here: Here { places: Vec::new() },
                    writes: Mutex::default(),
                }),
            ),
        )
    }

    fn app_approvals(&self) -> AppApprovals<FakeGitHub, Site, NoRounds> {
        AppApprovals {
            staff: self.staff(),
            settings: settings(StaffLimits::default()),
            github: Arc::clone(&self.github),
            acting: Site::default(),
            rounds: NoRounds,
            news: ApprovalNews::of(Arc::clone(&self.desk.duties.sends.room)),
            looked: Default::default(),
        }
    }

    fn left_approvals(&self) -> LeftApprovalsDuty<Site> {
        LeftApprovalsDuty {
            acting: Site::default(),
            repos: vec![REPO.parse().unwrap()],
            store: Arc::clone(self.desk.store.reading()),
            tried: Vec::new(),
        }
    }

    fn weekly(&self) -> WeeklyRuns {
        let build = self.desk.tasks.root().with_file_name("weekly");
        fs::create_dir_all(&build).unwrap();
        fs::write(build.join("times.toml"), "[points]\n1 = \"15m\"\n").unwrap();
        fs::write(
            build.join("roles.toml"),
            "[role.developer]\nbrief = \"x\"\nevery = \"tuesday 06:45\"\n",
        )
        .unwrap();
        let store = self.desk.store.reading();
        let build = Build::at(build);
        WeeklyRuns::of(
            WeeklyRuns::schedules(&build).unwrap(),
            build,
            self.staff(),
            Arc::clone(store),
            self.runs(),
        )
    }

    /// What each of two turns of `duty` in a row asks for.
    fn turns<D: Duty>(&self, mut duty: D) -> [Cost; 2] {
        [(), ()].map(|()| {
            let (passed, cost) =
                Cost::of(&self.github, || self.desk.duties.turn(&mut duty));
            assert!(matches!(passed, Passed::Told(_)), "{}: {passed:?}", D::NAME);
            cost
        })
    }
}

/// A company of each size, for several duties: its store takes longer to write than a duty to look at it.
struct Pair([Company; 2]);

impl Pair {
    /// Those whose requests are open.
    fn open() -> Pair {
        Pair([FEW, MANY].map(|size| Company::of(size, Requests::Open)))
    }

    /// Those whose requests are open and have each approve they need.
    fn approved() -> Pair {
        Pair([FEW, MANY].map(|size| Company::of(size, Requests::Approved)))
    }

    /// Two turns in a row of the duty that `duty` makes ask for what its line says. A daemon keeps what it read, so each
    /// duty has one that starts anew: what another one read before would count for nothing.
    #[track_caller]
    fn hold<D: Duty>(self, duty: impl Fn(&Company) -> D) -> Pair {
        let pair = self.0.map(|Company { desk, github }| Company {
            desk: desk.anew(),
            github,
        });
        let [few, many] = pair.each_ref().map(|company| company.turns(duty(company)));
        line(D::NAME).holds_costs(&few, &many);
        Pair(pair)
    }
}

/// Break: ask GitHub again for a merge that was told.
#[test]
fn the_last_merge_duty_asks_for_all_merges_at_once() {
    let [few, many] = [FEW, MANY].map(|size| {
        let company = Company::of(size, Requests::Merged);
        company.turns(company.last_merge())
    });
    line(LastMerge::<NoEnds>::NAME).holds_costs(&few, &many);
}

/// Break: read a task again for each of its merged requests.
#[test]
fn the_leftover_duty_reads_each_task_once() {
    let [few, many] = [FEW, MANY].map(|size| {
        let company = Company::of(size, Requests::Merged);
        company.turns(company.leftover())
    });
    line(LeftoverDuty::<Unwritten>::NAME).holds_costs(&few, &many);
}

/// A look at every open request, then one after the end of a check at the head of one.
///
/// Break: have a check's event ask again how each request of the repository merges.
#[test]
fn an_event_asks_only_about_the_request_at_its_commit() {
    let [few, many] = [FEW, MANY].map(|size| {
        let company = Company::of(size, Requests::Open);
        let first = company.look(&Told::default(), &MovedRepos::default());
        let mut moved = MovedRepos::default();
        moved.hear(&GitHubEvent {
            delivery: None,
            kind: Kind::CheckRun,
            repo: pull(FIRST).repo,
            number: None,
            head: Some(company.github.head_states[FIRST].sha.clone()),
            outside: None,
            going: false,
            change: None,
            branch: None,
            workflow: None,
            base: None,
            draft: None,
        });
        let again = company.look(&first.0, &moved);
        [first.1, again.1]
    });
    line(OPEN_REQUESTS).holds_costs(&few, &many);
}

/// Break: go through the verdicts on a request again for each question about them.
#[test]
fn the_lead_last_duty_asks_for_all_requests_at_once() {
    let [few, many] = [FEW, MANY].map(|size| {
        let company = Company::of(size, Requests::WaitsForLead);
        company.turns(company.lead_last())
    });
    line(LeadLast::<FakeGitHub>::NAME).holds_costs(&few, &many);
}

/// Breaks: ask for the ends of each request by a call of its own; count its verdicts again for each question about them; or
/// read it again though nothing happened there.
#[test]
fn the_rounds_duty_asks_for_all_requests_at_once() {
    let [few, many] = [FEW, MANY].map(|size| {
        let company = Company::of(size, Requests::Asked);
        company.turns(company.round_tells())
    });
    line(RoundTells::<Hands>::NAME).holds_costs(&few, &many);
}

/// Breaks: ask for the head of each request by a call of its own; read a task once more for each of its looks; or read what people wrote
/// again though nothing happened.
#[test]
fn the_coworkers_duty_reads_a_request_again_only_once_something_happened() {
    let [few, many] = [FEW, MANY].map(|size| {
        let company = Company::of(size, Requests::Asked);
        company.of_coworkers();
        company.turns(company.coworkers())
    });
    line(Coworkers::<FakeGitHub>::NAME).holds_costs(&few, &many);
}

#[test]
fn the_authorless_duty_asks_for_all_requests_at_once() {
    let [few, many] = [FEW, MANY].map(|size| {
        let company = Company::of(size, Requests::Approved);
        company.desk.fire("dry-peer");
        company.turns(company.authorless())
    });
    line(Authorless::<FakeGitHub>::NAME).holds_costs(&few, &many);
}

/// Breaks, each in turn: have one of them read a task again, or the store though nothing changed.
#[test]
fn a_duty_over_open_requests_reads_an_unchanged_store_once() {
    Pair::open()
        .hold(|company| company.desk.leadless())
        .hold(Company::left_rows)
        .hold(Company::look_tells)
        .hold(Company::reminders);
}

/// Breaks, each in turn: ask for each request's head by a call of its own; read a task twice, or the store though nothing
/// changed; or ask of a request or a release that no row names.
#[test]
fn a_duty_over_approved_requests_asks_once_for_all_of_them() {
    Pair::approved()
        .hold(Company::approved)
        .hold(Company::calls)
        .hold(Company::overtime)
        .hold(Company::openers)
        .hold(Company::published)
        .hold(Company::runs_over)
        .hold(Company::still_needed)
        .hold(Company::resolved)
        .hold(Company::rowfree)
        .hold(Company::gripes)
        .hold(Company::unjudged)
        .hold(Company::unseated)
        .hold(Company::acted)
        .hold(Company::store_link)
        .hold(Company::run_ends)
        .hold(Company::app_approvals)
        .hold(Company::left_approvals)
        .hold(Company::weekly)
        .hold(Company::crowded)
        .hold(Company::offers);
}
