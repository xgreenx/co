//! Writes the answers of a made-up company, each by its route from the company's logs, for the tests of a page:
//! `cargo run -p co-web --example samples`. The program carries them from `answers`. With `--check` it writes nothing
//! and fails when one is not what the routes answer now. Started by its path, it takes the crate of the repository it
//! is started in.

mod day;
mod decisions;
mod deploys;
mod disk;
mod follow;
mod gripes;
mod history;
mod look;
mod merges;
mod review;
mod roles;
mod runs;
mod stream;
mod table;
mod talk;
mod traffic;
mod waits;
mod wishes;

use co_fixtures::{
    movers::{
        FoundLast,
        none_carried,
    },
    tasks::{
        commit_id,
        pull,
        subject,
    },
};
use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    error::Error,
    fs,
    path::PathBuf,
    process::ExitCode,
    sync::{
        Arc,
        Mutex,
    },
};

use co_core::{
    Assigned,
    At,
    AtError,
    Blocker,
    Body,
    Build,
    Clock,
    Config,
    Created,
    Decision,
    Event,
    Moved,
    NoteId,
    Orbit,
    PrLinked,
    Presence,
    PullRequestRef,
    Refusal,
    StaffList,
    StaffRoute,
    StaffRow,
    StepTaken,
    TakeSaid,
    Taken,
    TaskId,
    Verdict,
    Whole as _,
    daemon::{
        Route,
        Serves,
    },
};
use co_github::Size;
use co_ledger::{
    Signature,
    decisions::{
        Draft,
        Ends,
        KeptLedger,
        Ledger,
        Level,
        Line,
        Reach,
    },
    notes::{
        AnyOf,
        Event as Trigger,
        Form,
        Line as NoteLine,
        Move,
        Moving,
        Needed,
        Notes,
        On,
        Program,
        Showing,
        Shown,
        Source,
        Topic,
        Without,
    },
};
use co_messages::{
    members::KeptStaff,
    messages::{
        mailroom::{
            History,
            Mailroom,
        },
        record::{
            MessageId,
            Record,
            Sent,
        },
        room::Room,
    },
    traffic::TrafficRoute,
};
use co_page::{
    OneTask,
    day::DayRoute,
    decisions::DecisionsRoute,
    deploys::DeploysRoute,
    disk::DiskRoute,
    follow::FollowRoute,
    history::HistoryRoute,
    link::Sizes,
    look::LookRoute,
    members::{
        AtLimit,
        Crew,
        Crews,
    },
    merges::MergeTitlesRoute,
    notes::{
        Learned,
        LiveNotes,
    },
    review::ReviewRoute,
    rows::{
        Rows,
        RowsRoute,
        TaskPlan,
    },
    runs::RunsRoute,
    stream::StreamRoute,
    switches::{
        Switched,
        Switches,
    },
    talk::TalkRoute,
    tasks::{
        OpenTasks,
        Standing,
    },
    work::WorkRoute,
};
use co_shown::{
    PageList,
    PageScreen,
    Screens,
    Stored,
};
use co_store::{
    action::{
        ChatsRoute,
        InChat,
    },
    log::LogRow as _,
    roster::{
        Change,
        FOLDER as STAFF,
    },
    store::{
        CURRENT,
        Store,
    },
};
use co_web::sample::samples;
use jiff::Timestamp;
use serde::Serialize;
use tempfile::TempDir;

/// A member's role, session and name.
type Member = (&'static str, &'static str, &'static str);

/// The members.
const MEMBERS: [Member; 4] = [
    ("team-lead", LEAD, "lead-1"),
    ("developer", "local_dev", "dev-1"),
    ("developer", "local_dev2", "dev-2"),
    ("reviewer", "local_rev", "rev-1"),
];

type Outcome<T = ()> = Result<T, Box<dyn Error>>;

/// The commit each verdict is on.
const HEAD: &str = "0123456789abcdef0123456789abcdef01234567";
/// The member that opens the tasks and gives the last approve.
const LEAD: &str = "local_lead";

fn main() -> Outcome<ExitCode> {
    let check = match std::env::args().skip(1).collect::<Vec<_>>().as_slice() {
        [] => false,
        [flag] if flag == "--check" => true,
        other => return Err(format!("the one flag is --check, not {other:?}").into()),
    };
    let here = std::env::var_os("CARGO_MANIFEST_DIR")
        .map_or_else(|| "crates/co-web".into(), PathBuf::from);
    let folder = here.join("answers");
    let company = Company::sample()?;
    let room = company.room(Vec::new())?;
    let empty = Company::of(&[])?;
    let (disk, waits) = (disk::sample()?, waits::sample()?);
    let changes = stream::sample(stream::Sampled {
        crew: company.crew(&room)?,
        open: company.standing(&room)?,
        waits,
        disk: disk.clone(),
        learned: company.learned()?,
        switches: empty.switches()?,
    })?;
    let (work, review) = review::sample()?;
    let mut stale = false;
    let answers = [
        (RowsRoute::NAME, json(&company.plan(&room)?)?),
        (MergeTitlesRoute::NAME, json(&merges::titles()?)?),
        (DayRoute::NAME, json(&day::sample()?)?),
        (HistoryRoute::NAME, json(&history::sample()?)?),
        (TalkRoute::NAME, json(&talk::sample()?)?),
        (DeploysRoute::NAME, json(&deploys::sample()?)?),
        (DiskRoute::NAME, json(&disk)?),
        (DecisionsRoute::NAME, json(&decisions::sample()?)?),
        (LookRoute::NAME, json(&look::sample()?)?),
        (ReviewRoute::NAME, json(&review)?),
        (WorkRoute::NAME, json(&work)?),
        (FollowRoute::NAME, json(&follow::sample()?)?),
        (StreamRoute::NAME, json(&changes)?),
        ("page.stream.by_topic", json(&changes)?),
    ];
    let carried: BTreeMap<&str, &str> = samples().collect();
    let asked: BTreeSet<&str> = carried.keys().copied().collect();
    let answered: BTreeSet<&str> = answers.iter().map(|(route, _)| *route).collect();
    for route in asked.symmetric_difference(&answered) {
        stale = true;
        eprintln!(
            "`{route}` stands in one list alone: that of co-web's questions, or that of the samples"
        );
    }
    for (route, text) in answers {
        // A run without `--check` was built with the files as they stood before it.
        if check && carried.get(route).is_some_and(|carried| *carried != text) {
            stale = true;
            eprintln!(
                "co-web's question `{route}` carries another file than `answers/{route}.json`, or an old one"
            );
        }
        let file = folder.join(format!("{route}.json"));
        if !check {
            fs::write(&file, text)?;
        } else if fs::read_to_string(&file)? != text {
            stale = true;
            eprintln!(
                "{} is not what `{route}` answers: run `cargo run -p co-web --example samples`",
                file.display()
            );
        }
    }
    Ok(if stale {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    })
}

/// `answer` as its file holds it.
fn json(answer: &impl Serialize) -> Outcome<String> {
    Ok(serde_json::to_string_pretty(answer)? + "\n")
}

/// The judge over an empty list.
struct Open(Build);

impl Screens for Open {
    fn screen(&self) -> Result<Arc<PageScreen>, Refusal> {
        let approvals = Config::load(&Build::compiled())
            .map_err(|error| Refusal::new(error.to_string()))?
            .approvals;
        let stored = BTreeMap::<TaskId, Stored>::new();
        Ok(Arc::new(PageList::of(&self.0)?.screen(&stored, approvals)?))
    }
}

/// The moment of the answers.
const NOW: &str = "2026-05-04T10:20:00Z";

/// A clock set by hand.
struct Hand(Mutex<Timestamp>);

impl Hand {
    fn at(moment: &str) -> Outcome<Hand> {
        Ok(Hand(Mutex::new(moment.parse()?)))
    }

    fn set(&self, at: &str) -> Outcome {
        *self.0.lock().whole() = at.parse()?;
        Ok(())
    }
}

impl Clock for Hand {
    fn now(&self) -> Timestamp {
        *self.0.lock().whole()
    }
}

/// How much each request changes.
struct Counted;

impl Sizes for Counted {
    fn size(&self, pr: &PullRequestRef) -> Option<Size> {
        // The page has to show a request that GitHub has yet to tell of, too.
        (pr.number % 4 != 3).then_some(Size {
            files: pr.number % 7 + 1,
            added: pr.number * 19,
            removed: pr.number * 5,
        })
    }
}

/// What each member does now, which no log of the company says.
struct Present;

impl Present {
    /// The member `name` in `role`, in `state` since then.
    fn row(
        name: &str,
        role: &str,
        state: Presence,
        since: Option<&str>,
    ) -> Result<StaffRow, Refusal> {
        Ok(StaffRow {
            session: format!("local_{name}"),
            name: name.into(),
            role: role.into(),
            hired: "2026-05-01T09:00:00+00:00".into(),
            state,
            since: since
                .map(str::parse)
                .transpose()
                .map_err(|error: AtError| Refusal::new(error.to_string()))?,
            unread: 0,
            woke: None,
            limits: Vec::new(),
            older_settings: false,
        })
    }
}

impl Serves for Present {
    type Route = StaffRoute;
    type Error = Refusal;

    fn serve(&self, (): ()) -> Result<StaffList, Refusal> {
        Ok(StaffList {
            v: StaffList::VERSION,
            staff: vec![
                Present::row(
                    "dev-1",
                    "developer",
                    Presence::Working,
                    Some("2026-05-04T10:00:00+00:00"),
                )?,
                Present::row(
                    "dev-2",
                    "developer",
                    Presence::Idle,
                    Some("2026-05-02T09:00:00+00:00"),
                )?,
                Present::row("dev-3", "", Presence::Off, None)?,
                Present::row("rev-1", "reviewer", Presence::Headless, None)?,
            ],
        })
    }
}

impl AtLimit for Present {
    fn limited(&self, _: &StaffRow) -> bool {
        false
    }
}

/// An answer of the route `R` that stands.
struct Told<R: Route>(R::Answer);

impl<R> Serves for Told<R>
where
    R: Route<Answer: Clone + Send + Sync> + Send + Sync,
{
    type Route = R;
    type Error = Refusal;

    fn serve(&self, _: R::Ask) -> Result<R::Answer, Refusal> {
        Ok(self.0.clone())
    }
}

/// A company in a folder of its own.
struct Company {
    home: TempDir,
}

/// A task of the company.
struct Sample {
    id: &'static str,
    title: &'static str,
    goal: Option<&'static str>,
    orbit: Option<Orbit>,
    step: &'static str,
    /// How many rows of its plan are done.
    done: usize,
    /// Its open rows, each with its owners.
    open: &'static [(&'static str, &'static str)],
}

/// The company's tasks, in the page's order.
const TASKS: [Sample; 5] = [
    Sample {
        id: "T-0001",
        title: "Garden shop",
        goal: Some(
            "Customers can order seeds for a day they choose. They pay at the door.",
        ),
        orbit: Some(Orbit::Now),
        step: "execution",
        done: 18,
        open: &[
            (
                "Calendar: days without delivery",
                "dev-1 (took; was free (developer))",
            ),
            ("Basket: seeds by weight", "dev-2, rev-1"),
            ("Receipt", "free (developer)"),
            ("Search", "free (developer)"),
            ("Labels", "free (developer)"),
            ("Opening", "free (developer)"),
            ("Stock", "free (developer)"),
        ],
    },
    Sample {
        id: "T-0002",
        title: "Bus times",
        goal: Some("Each stop shows the next three buses."),
        orbit: Some(Orbit::Now),
        step: "execution",
        done: 9,
        open: &[
            ("Stops: the next three buses", "rev-1"),
            ("Routes", "free (developer)"),
            ("Delays", "free (developer)"),
            ("Holidays", "free (developer)"),
            ("Night", "free (developer)"),
            ("Map", "free (developer)"),
            ("Screen", "free (developer)"),
            ("Sound", "free (developer)"),
            ("Tickets", "free (developer)"),
            ("Colours", "free (developer)"),
            ("Print", "free (developer)"),
        ],
    },
    Sample {
        id: "T-0003",
        title: "Recipe book",
        goal: Some("Families keep their recipes in one place."),
        orbit: Some(Orbit::Next),
        step: "execution",
        done: 8,
        open: &[],
    },
    Sample {
        id: "T-0004",
        title: "Old maps",
        goal: Some("The town's old maps can be seen online."),
        orbit: Some(Orbit::Later),
        step: "execution",
        done: 3,
        open: &[
            ("Scans: sorted by year", "free (developer)"),
            ("Names", "free (developer)"),
            ("Paper", "free (developer)"),
        ],
    },
    Sample {
        id: "T-0005",
        title: "Choir plan",
        goal: None,
        orbit: None,
        step: "discovery",
        done: 0,
        open: &[],
    },
];

impl Sample {
    fn plan(&self) -> String {
        let done = (1..=self.done).map(|n| format!("| Part{n} | dev-1 | 2 | done |\n"));
        let open = self
            .open
            .iter()
            .map(|(row, owner)| format!("| {row} | {owner} |  | open |\n"));
        let rows: String = done.chain(open).collect();
        format!("| row | owner | points | state |\n|---|---|---|---|\n{rows}")
    }
}

impl Company {
    /// The company with its tasks, two pull requests, two decisions, a question to the owner and a task whose log does
    /// not read.
    fn sample() -> Outcome<Company> {
        let company = Company::of(&MEMBERS)?;
        for (n, task) in TASKS.iter().enumerate() {
            company.open(task, n)?;
        }
        company.pull_request(
            "T-0001",
            "https://github.com/acme/site/pull/12",
            "local_dev",
            true,
        )?;
        company.pull_request(
            "T-0002",
            "https://github.com/acme/app/pull/7",
            "local_dev",
            false,
        )?;
        company.decide("2026-05-02", "The shop opens in one country first.")?;
        company.decide("2026-05-04", "Seeds are sold by weight.")?;
        let blocker = Blocker {
            id: "B1".into(),
            role: "developer".into(),
            what: "Which town comes second?".into(),
            to: "owner".into(),
            options: Vec::new(),
            recommend: String::new(),
            details: None,
        };
        company.log(
            "T-0002",
            "2026-05-04T10:30:00+00:00",
            "local_dev2",
            blocker.into(),
        )?;
        let unreadable = company.tasks().join("T-0006");
        fs::create_dir(&unreadable)?;
        fs::write(unreadable.join(CURRENT), "{\n")?;
        Ok(company)
    }

    /// A company of `members` without a task, whose page may show everything.
    fn of(members: &[Member]) -> Outcome<Company> {
        let company = Company {
            home: tempfile::tempdir()?,
        };
        fs::create_dir(company.home.path().join("build"))?;
        company.set("page.toml", "unnamed = []\n")?;
        company.set("projects.toml", "shop = [\"acme/shop\"]\n")?;
        company.set("routing.toml", &Build::compiled().text("routing.toml")?)?;
        company.hire(members)?;
        Ok(company)
    }

    /// Writes `text` as the settings `file`.
    fn set(&self, file: &str, text: &str) -> Outcome {
        Ok(fs::write(self.home.path().join("build").join(file), text)?)
    }

    fn tasks(&self) -> PathBuf {
        self.home.path().join("tasks")
    }

    fn build(&self) -> Build {
        Build::at(self.home.path().join("build"))
    }

    fn store(&self) -> Arc<Store> {
        Arc::new(Store::folder(self.tasks()))
    }

    fn ledger(&self) -> Arc<KeptLedger> {
        Arc::new(KeptLedger::of(Arc::clone(self.store().reading())))
    }

    fn staff(&self) -> Arc<KeptStaff> {
        Arc::new(KeptStaff::of(Arc::clone(self.store().reading())))
    }

    fn screens(&self) -> Arc<dyn Screens> {
        Arc::new(Open(self.build()))
    }

    /// Its mailroom, whose log holds `records`.
    fn room(&self, records: Vec<Record>) -> Outcome<Arc<Room>> {
        let history = History {
            tasks: "0f1e2d".into(),
            log: Vec::new(),
        };
        let folder = self.home.path().join("messages");
        let room = Room::of(Mailroom::start(
            &folder,
            &history,
            "2026-05-01T07:00:00+00:00".parse()?,
        )?);
        room.add(records)?;
        Ok(Arc::new(room))
    }

    /// Puts `members` on the staff.
    fn hire(&self, members: &[Member]) -> Outcome {
        let mut log = String::new();
        for &(role, session, name) in members {
            let hired = Change::Hired {
                at: "2026-05-01T08:00:00+00:00".parse()?,
                session: session.into(),
                name: name.into(),
                role: role.into(),
                harness: "claude".into(),
            };
            log += &format!("{}\n", hired.line()?);
        }
        let folder = self.tasks().join(STAFF);
        fs::create_dir_all(&folder)?;
        Ok(fs::write(folder.join(CURRENT), log)?)
    }

    /// Opens `task`, the `nth` of the list, with its members, plan and goal.
    fn open(&self, task: &Sample, nth: usize) -> Outcome {
        let at = "2026-05-01T07:00:00+00:00";
        let created = Created {
            title: task.title.into(),
            repos: vec!["acme/site".into(), "acme/app".into()],
            differs: None,
        };
        self.log(task.id, at, LEAD, created.into())?;
        for (role, member, name) in MEMBERS {
            let assigned = Assigned {
                role: role.into(),
                member: member.into(),
                name: name.into(),
                repo: None,
                reviews: String::new(),
            };
            self.log(task.id, at, LEAD, assigned.into())?;
        }
        let step = StepTaken {
            step: task.step.into(),
            note: String::new(),
        };
        self.log(task.id, at, LEAD, step.into())?;
        for (row, _) in task
            .open
            .iter()
            .filter(|(_, owner)| owner.contains("(took"))
        {
            let taken = Taken {
                role: "developer".into(),
                member: "local_dev".into(),
                name: "dev-1".into(),
                row: row.split(' ').next().unwrap_or_default().into(),
                repos: Vec::new(),
                word: None,
                leaves: None,
                said: TakeSaid::default(),
            };
            self.log(
                task.id,
                "2026-05-04T09:35:00+00:00",
                "local_dev",
                taken.into(),
            )?;
        }
        if let Some(to) = task.orbit {
            let placed = format!("2026-05-0{}T08:00:00+00:00", nth + 1);
            self.log(task.id, &placed, LEAD, Moved { to, word: None }.into())?;
        }
        let folder = self.tasks().join(task.id);
        if let Some(goal) = task.goal {
            fs::write(folder.join("intake.md"), format!("- **Goal**: {goal}\n"))?;
        }
        if task.done + task.open.len() > 0 {
            fs::write(folder.join("plan.md"), task.plan())?;
        }
        Ok(())
    }

    /// Links `url` in `task` as `author` with its own review, and the reviews it needs when it is `approved`.
    fn pull_request(
        &self,
        task: &str,
        url: &str,
        author: &str,
        approved: bool,
    ) -> Outcome {
        let link = PrLinked {
            url: pull(url).into(),
            author: String::new(),
        };
        self.log(task, "2026-05-03T09:00:00+00:00", author, link.into())?;
        let verdict = |role: &str| Verdict {
            subject: subject(url).into(),
            sha: Some(commit_id(HEAD)),
            role: role.into(),
            decision: Decision::Approve,
            checks: Vec::new(),
            note: String::new(),
            required: vec![vec!["team-lead".to_owned()]].into(),
            name: String::new(),
            base_sha: None,
            findings: Vec::new(),
            read: None,
            since_base: None,
            since: None,
            since_bytes: 0,
            unled: false,
            beside: None,
            lifts: BTreeMap::new(),
            judged: Vec::new(),
            answered: Vec::new(),
            back: Vec::new(),
            act: None,
            taken: None,
            rounds: Vec::new(),
            from_summary: false,
        };
        self.log(
            task,
            "2026-05-04T09:30:00+00:00",
            author,
            verdict("developer").into(),
        )?;
        if approved {
            self.log(
                task,
                "2026-05-04T09:40:00+00:00",
                LEAD,
                verdict("team-lead").into(),
            )?;
        }
        Ok(())
    }

    /// Records what the owner said on `said` for the first task.
    fn decide(&self, said: &str, settles: &str) -> Outcome {
        let level = Level::Task {
            task: "T-0001".parse()?,
            rows: vec!["Calendar".parse()?],
        };
        self.record(Draft {
            said: said.parse()?,
            words: "Yes.".into(),
            settles: settles.into(),
            task: None,
            source: "chat:1".parse()?,
            supersedes: None,
            owes_word: false,
            reach: Some(Reach::of(level, Ends::Task)?),
            word: None,
            message: None,
            question: None,
            keeps: None,
            wanted: None,
        })
    }

    /// Records the decision `draft`.
    fn record(&self, draft: Draft) -> Outcome {
        let folder = self.tasks().join(Line::FOLDER);
        fs::create_dir_all(&folder)?;
        let log = folder.join(CURRENT);
        let text = if log.exists() {
            fs::read_to_string(&log)?
        } else {
            String::new()
        };
        let approvals = Config::load(&Build::compiled())?.approvals;
        let checked = draft.checked(&approvals, &Store::folder(self.tasks()))?;
        let (_, line) = text
            .parse::<Ledger>()?
            .add(checked, "2026-05-04T09:00:00+00:00".parse()?)?;
        Ok(fs::write(log, format!("{text}{}\n", line.line()?))?)
    }

    /// `body` at the end of the log of `task`, by `session`.
    fn log(&self, task: &str, at: &str, session: &str, body: Body) -> Outcome {
        let folder = self.tasks().join(task);
        fs::create_dir_all(&folder)?;
        let at: At = at.parse()?;
        let event = Event {
            at,
            session: session.into(),
            body,
        };
        let log = folder.join(CURRENT);
        let text = if log.exists() {
            fs::read_to_string(&log)?
        } else {
            String::new()
        };
        Ok(fs::write(log, format!("{text}{}\n", event.to_json()?))?)
    }

    /// Adds the note `form`, written at `at`; its reader lets it in when `live`, found by `found` too.
    fn learn(
        &self,
        at: &str,
        form: Form,
        live: bool,
        found: Option<Topic>,
    ) -> Outcome<NoteId> {
        let folder = self.tasks().join(NoteLine::FOLDER);
        fs::create_dir_all(&folder)?;
        let log = folder.join(CURRENT);
        let mut text = if log.exists() {
            fs::read_to_string(&log)?
        } else {
            String::new()
        };
        let approvals = Config::load(&Build::compiled())?.approvals;
        let written = format!("{at}T09:00:00+00:00").parse()?;
        let (standing, line) = text.parse::<Notes>()?.add(
            form.checked(&approvals)?,
            "dev-1",
            None,
            written,
        )?;
        text = format!("{text}{}\n", line.line()?);
        if live {
            let moving = Moving {
                to: Move::Live {
                    topic: None,
                    found,
                    text: None,
                },
                because: "it holds",
            };
            let signature = Signature {
                by: "rev-1",
                at: format!("{at}T15:00:00+00:00").parse()?,
            };
            let notes = text.parse::<Notes>()?;
            let (_, line) =
                notes.move_to(standing.note.id, moving, signature, &approvals)?;
            text = format!("{text}{}\n", line.line()?);
        }
        fs::write(log, text)?;
        Ok(standing.note.id)
    }

    /// Its notes: one shown three times, one never, two that a question finds, and one that waits for its reader.
    fn notes(&self) -> Outcome {
        let locked = Form {
            needed: on(
                On::Answer,
                &[&["label printer is locked", "label printer was locked"]],
                &["till open"],
            )?,
            program: Some(Program {
                command: "till open".into(),
                does: "Unlocks the printer first.".into(),
            }),
            roles: vec!["developer".into()],
            repositories: vec!["acme/site".into()],
            source: Source::File {
                repository: "acme/site".parse()?,
                path: "docs/printer.md".into(),
                quote: "its own key".into(),
            },
            learned_in: Some("acme/site".into()),
            ..note(
                "Unlock the label printer with its own key: https://github.com/acme/site/pull/12 has the steps.",
            )?
        };
        let found = Topic {
            topic: "Label printer".into(),
            question: "What opens the label printer?".into(),
        };
        let id = self.learn("2026-05-01", locked, true, Some(found))?;
        let mut shown = String::new();
        for (member, at) in [("dev-1", "02"), ("dev-2", "03"), ("dev-1", "04")] {
            let showing = Showing {
                at: format!("2026-05-{at}T10:00:00+00:00").parse()?,
                note: id,
                member: member.into(),
                conversation: "c-1".into(),
                call: None,
            };
            shown = format!("{shown}{}\n", serde_json::to_string(&showing)?);
        }
        fs::write(self.shown(), shown)?;
        let price = Form {
            needed: on(On::Message, &[&["new price"]], &[])?,
            source: Source::Message {
                id: "M-000001".into(),
                quote: "from tomorrow on".into(),
            },
            ..note("A `new price` holds from the next morning on.")?
        };
        self.learn("2026-05-02", price, true, None)?;
        self.learn(
            "2026-05-01",
            note("Seeds keep for two years in a dry room.")?,
            true,
            None,
        )?;
        let app = Form {
            repositories: vec!["acme/app".into()],
            ..note("The app rounds a weight up to ten grams.")?
        };
        self.learn("2026-05-03", app, true, None)?;
        self.learn(
            "2026-05-04",
            note("Bulbs are sold by the piece.")?,
            false,
            None,
        )?;
        Ok(())
    }

    /// The log of its notes' showings.
    fn shown(&self) -> PathBuf {
        self.home.path().join("notes-shown.jsonl")
    }

    /// What `page.notes` answers of it.
    fn learned(&self) -> Outcome<Learned> {
        self.notes()?;
        let route = LiveNotes {
            staff: self.staff(),
            screens: self.screens(),
            store: Arc::clone(self.store().reading()),
            shown: self.shown(),
        };
        Ok(route.serve(())?)
    }

    /// What `page.members` answers of it.
    fn crew(&self, room: &Arc<Room>) -> Outcome<Crew> {
        let holds = |member: &str, action: &str, waits: Option<&str>| {
            let chat = InChat {
                action: action.parse()?,
                task: Some("T-0001".parse()?),
                waits: waits.map(str::to_owned),
            };
            Ok::<_, Box<dyn Error>>((format!("local_{member}"), chat))
        };
        let chats = [
            holds("dev-1", "developer/work/T-0001/Calendar", None)?,
            holds("dev-2", "developer/review/acme/site#12", Some("its merge"))?,
        ];
        let route = Crews {
            staff: Present,
            chats: Box::new(Told::<ChatsRoute>(chats.into())),
            screens: self.screens(),
            limits: Arc::new(Present),
            kept: self.staff(),
            store: Arc::clone(self.store().reading()),
            questions: room.clone(),
            movers: Arc::new(FoundLast::of(None)),
            carried: none_carried(),
            runs: Arc::new(Told::<RunsRoute>(runs::sample()?)),
            messages: Arc::new(Told::<TrafficRoute>(traffic::sample()?)),
            clock: Arc::new(Hand::at(NOW)?),
        };
        Ok(route.serve(())?)
    }

    /// What `page.tasks` answers of it.
    fn standing(&self, room: &Arc<Room>) -> Outcome<Standing> {
        let route = OpenTasks {
            questions: room.clone(),
            staff: self.staff(),
            screens: self.screens(),
            build: self.build(),
            written: Arc::default(),
            store: Arc::clone(self.store().reading()),
            ledger: self.ledger(),
            sizes: Arc::new(Counted),
            movers: Arc::new(FoundLast::of(None)),
            carried: none_carried(),
        };
        Ok(route.serve(())?)
    }

    /// What `page.rows` answers of its first task.
    fn plan(&self, room: &Arc<Room>) -> Outcome<Rows> {
        let route = TaskPlan {
            questions: room.clone(),
            build: self.build(),
            staff: self.staff(),
            screens: self.screens(),
            store: Arc::clone(self.store().reading()),
        };
        Ok(route.serve(OneTask {
            task: "T-0001".parse()?,
        })?)
    }

    /// What `page.switches` answers of it on a machine that builds quietly once its file is there.
    fn switches(&self) -> Outcome<Switches> {
        let route = Switched {
            staff: self.staff(),
            quiet: Some(self.home.path().join("quiet")),
        };
        Ok(route.serve(())?)
    }
}

/// A message from the member of the session and name `from` to the member of the session `to`.
struct Mail<'a> {
    at: &'a str,
    from: (&'a str, &'a str),
    to: &'a str,
    text: &'a str,
}

impl Mail<'_> {
    /// The message as it was sent under `id`.
    fn sent(self, id: MessageId) -> Outcome<Sent> {
        Ok(Sent {
            id,
            at: self.at.parse()?,
            sender: self.from.0.into(),
            name: self.from.1.into(),
            to: vec![self.to.into()],
            address: self.to.into(),
            text: self.text.into(),
            meeting: None,
            notice: false,
            no_deadline: false,
            answer: false,
            reply: None,
            moved_from: None,
            asks_back: false,
            acts: Vec::new(),
            files: Vec::new(),
            follows: None,
            offer: false,
            wake: None,
            about: None,
            from: None,
            teller: None,
        })
    }
}

/// A note for everybody that the question about seeds finds.
fn note(text: &str) -> Outcome<Form> {
    Ok(Form {
        text: text.parse()?,
        needed: Needed::Topic(Topic {
            topic: "Seeds".into(),
            question: "How are seeds kept and sold?".into(),
        }),
        program: None,
        without: Without::Unshown {
            why: "a sample".into(),
        },
        source: Source::Ruling { id: "D-001".into() },
        touches: Vec::new(),
        roles: Vec::new(),
        repositories: Vec::new(),
        learned_in: None,
    })
}

/// The event `event` that holds one form of each of `words`; `command` are the answered command's own.
fn on(event: On, words: &[&[&str]], command: &[&str]) -> Outcome<Needed> {
    let word = |forms: &[&str]| {
        AnyOf::try_from(
            forms
                .iter()
                .map(|&form| form.to_owned())
                .collect::<Vec<_>>(),
        )
    };
    Ok(Needed::Event(Trigger {
        on: event,
        has: words
            .iter()
            .map(|forms| word(forms))
            .collect::<Result<_, _>>()?,
        lacks: Vec::new(),
        command: command
            .iter()
            .map(|&form| word(&[form]))
            .collect::<Result<_, _>>()?,
        seen: Shown::Unshown {
            why: "a sample".into(),
        },
    }))
}
