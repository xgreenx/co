//! `co decision add`, `recall`, `needs`, `remind` and `gripe` on a task folder: who may write, what each prints, and what the
//! ledger logs hold after. Python's `Cli` cases of `test_decisions` and `test_needs`.

use co_fixtures::github::APP_LOGIN;
use std::{
    cell::RefCell,
    collections::BTreeSet,
    error::Error,
    fs::{
        self,
        Permissions,
    },
    os::unix::fs::PermissionsExt as _,
    path::PathBuf,
    slice,
    sync::Arc,
    time::Duration,
};

use co_cli::cmd::{
    hook::heard::Transcripts,
    ledger::{
        KeptNeeds,
        NeedsArgs,
        NeedsForm,
        Office,
        Pen,
        RecallArgs,
        RemindAdd,
        RemindCommand,
        RemindDone,
        RemindMove,
        TellsNeeds,
        decision::{
            Added,
            Called,
            DecisionAdd,
            DecisionConfirm,
            DecisionEnd,
            DecisionFix,
            DecisionList,
            DecisionNone,
            DecisionShow,
            DecisionSort,
            DecisionWork,
            ReachFlags,
            Recorded,
            Replaces,
            ToConfirm,
            WordFlags,
            Worked,
        },
        gripes::{
            GripeArgs,
            GripesArgs,
            GripesEnd,
        },
    },
    memory::propose::Told,
    msg::BodyFile,
    note::{
        NoteCommand,
        NoteEnd,
        NoteMomentArgs,
        NoteRecheck,
        Over,
    },
};
use co_core::{
    Assigned,
    At,
    Blocker,
    Body,
    Build,
    CompanySession,
    Config,
    Decision,
    DifferenceId,
    Home,
    Instead,
    MergesWithoutOwner,
    NoteId,
    PrLinked,
    Refusal,
    ReposAdded,
    StaffLimits,
    TaskId,
    Verdict,
    Way,
    company::{
        BLOCKING_LABEL,
        BOARD_ACCOUNTS,
        OWNER,
        OWNER_WORD,
    },
    daemon::{
        Caller,
        Daemon,
        Handler as _,
        Reply,
        Route,
        Unanswered,
    },
};
use co_fixtures::{
    github::FakeGitHub,
    member_name,
    settings::configured,
    staff::hired,
    tasks::{
        TaskFolder,
        URL,
        pull,
        session,
        subject,
        verdict_of,
    },
};
use co_github::{
    Association,
    GitHub as _,
    Login,
    SearchHit,
    SearchKind,
    github::pull_request::{
        Account,
        Label,
    },
};
use co_ledger::{
    Day,
    Signature,
    decisions::{
        self,
        Difference,
        DifferenceState,
        DifferenceStates,
        Draft,
        Ends,
        Ledger,
        Level,
        Reach,
        Wanted,
        WordGiven,
    },
    notes::{
        self,
        Event,
        Form,
        JUDGE,
        Move,
        Moving,
        Needed,
        Notes,
        On,
        Shown,
        Source,
        Topic,
        Without,
    },
};
use co_messages::{
    answer::Identify,
    awaited::{
        Item,
        Link,
    },
    envelope::{
        Asking,
        Envelope,
        InboxAsk,
        InboxRoute,
        Kind,
        Message,
        Received,
        Sender,
        Sort,
    },
    messages::{
        mailroom::{
            History,
            Mailroom,
        },
        room::Room,
    },
    question::StatesRoute,
    word::{
        self,
        ShowRoute,
        Word,
    },
};
use co_reader::Screen;
use co_review::new_features::Touches;
use co_store::{
    log::LogRow as _,
    store::{
        CURRENT,
        Writer,
    },
    task::{
        LoadError,
        NoCarry,
        TaskFile,
        Tasks as _,
    },
};
use co_watch::{
    standings::OpenRequests,
    waiting::{
        Outside,
        Waiting,
    },
};
use serde::{
    Deserialize,
    Serialize,
};
use serde_json::value::{
    RawValue,
    to_raw_value,
};

use crate::msg::Scripted;

type Outcome = Result<(), Box<dyn Error>>;

/// The moment each command runs at.
const NOW: &str = "2026-12-17T16:00:00+00:00";

/// Main's head, to which a task opened now is pinned.
const MAIN: &str = "0123456789abcdef0123456789abcdef01234567";

/// A PR of a repository the owner merges, by the build's merge table.
const INFRA: &str = "https://github.com/acme/infra/pull/46";

/// The issue the board lists as blocking.
const BLOCKING_P0: &str = "https://github.com/acme/infra/issues/8";

/// What ends every answer to a question.
const NONE_FITS: &str = "\nNone of these fits? Then recall has no answer: look in the code and the verdicts, or ask \
                         your team lead.\n";
/// What stands above the notes of an answer.
const NOTES: &str = "notes of members that may fit, each by its first sentence; `co recall <its id>` prints it whole:";

/// How `co recall` ends the notes it prints whole.
const WRONG: &str = "A note here is wrong or out of date? `co note recheck <its id> --because \"<what is wrong>\"`: nobody \
                     is shown it until it is judged again.";

/// The review groups each PR's verdicts require.
const GROUPS: [&[&str]; 2] = [&["developer"], &["security-auditor"]];

/// The staffed task folder, the build's tables, a fake GitHub, the daemon's mail, and the `docs/decisions.md` recall
/// reads.
struct Desk {
    folder: TaskFolder,
    task: String,
    config: Config,
    /// A home without the model, so notes are searched by words.
    home: Home,
    github: FakeGitHub,
    mail: Mailbox,
    decisions_md: PathBuf,
}

/// The daemon's mail: the messages `msg.inbox` answers with, and each ask it took.
#[derive(Default)]
struct Mailbox {
    held: Vec<Received>,
    asked: RefCell<Vec<InboxAsk>>,
    /// The owner's list; none for a daemon that does not answer for it.
    listed: Option<Vec<Item>>,
}

impl Daemon for Mailbox {
    fn ask_line(
        &self,
        route: &str,
        ask: &RawValue,
        _deadline: Duration,
    ) -> Result<Box<RawValue>, Unanswered> {
        assert_eq!(route, InboxRoute::NAME);
        self.asked
            .borrow_mut()
            .push(serde_json::from_str(ask.get())?);
        Ok(to_raw_value(&Reply::Answer(&self.held))?)
    }
}

/// The daemon's route of `co needs`, asked by one caller.
struct NeedsDaemon(TellsNeeds);

impl Daemon for NeedsDaemon {
    fn ask_line(
        &self,
        route: &str,
        ask: &RawValue,
        _: Duration,
    ) -> Result<Box<RawValue>, Unanswered> {
        assert_eq!(self.0.routes(), [route]);
        let caller = Caller {
            pid: 1,
            pid_version: 1,
        };
        Ok(to_raw_value(&self.0.handle(&caller, route, ask))?)
    }
}

/// Every caller is the member of this key, or none is a member.
struct Known(Option<&'static str>);

impl Identify for Known {
    fn asking(&self, _: &Caller) -> Result<Asking, Refusal> {
        let key = self.0.ok_or_else(|| Refusal::new("nobody's session"))?;
        let id = format!("local_{key}");
        Ok(Asking {
            name: key.parse().expect("a name"),
            member: id.parse().expect("a session"),
            session: id.parse().expect("a session"),
        })
    }
}

/// A sent message as Python's messages log holds it.
#[derive(Serialize)]
struct Logged<'a> {
    v: u32,
    kind: &'a str,
    id: &'a str,
    sender: &'a str,
    name: &'a str,
    address: &'a str,
    text: &'a str,
}

impl Desk {
    fn open() -> Desk {
        let folder = TaskFolder::open();
        let task = folder.staffed().id;
        let decisions_md = folder.root().join("decisions.md");
        Desk {
            home: Home::at(folder.root()),
            folder,
            task,
            config: Config::load(&Build::compiled()).expect("the build's tables"),
            github: FakeGitHub::new(),
            mail: Mailbox::default(),
            decisions_md,
        }
    }

    /// What `run` prints as the member `key` is, or co's refusal.
    fn by<T>(
        &self,
        key: &str,
        run: impl FnOnce(&Pen<'_>) -> Result<T, Refusal>,
    ) -> Result<T, Refusal> {
        let session = session(&format!("local_{key}"));
        let store = self.folder.store();
        let pen = Pen {
            office: Office {
                store: store.reading(),
                session: &session,
                home: &self.home,
                build: self.folder.build(),
                decisions_md: self.decisions_md.clone(),
                now: NOW.parse().expect("a moment"),
            },
            store,
            config: &self.config,
        };
        run(&pen)
    }

    /// What `co decision add` recorded for `add` as the member `key`, or co's refusal.
    fn recorded(&self, key: &str, add: DecisionAdd) -> Result<Recorded, Refusal> {
        self.recorded_on(key, add, &Scripted::new())
    }

    /// As [`Desk::recorded`], with `daemon` to look a word up.
    fn recorded_on(
        &self,
        key: &str,
        add: DecisionAdd,
        daemon: &Scripted,
    ) -> Result<Recorded, Refusal> {
        self.by(key, |office| {
            Ok(
                match add.run(
                    office,
                    daemon,
                    |_| Err(Refusal::new("no chat here")),
                    || MAIN.parse(),
                )? {
                    Added::Recorded(recorded) => *recorded,
                    Added::Asked(asked) => return Err(Refusal::new(asked.to_string())),
                },
            )
        })
    }

    /// What `co decision list` prints for the task, or for one of its rows.
    fn list(&self, row: Option<&str>) -> Result<String, Box<dyn Error>> {
        let list = DecisionList {
            task: Some(self.task.parse()?),
            row: row.map(str::parse).transpose()?,
            level: None,
        };
        Ok(self.by("developer", |office| list.run(office))?)
    }

    /// The line `co decision add` prints for `add` as the member `key` records it, or co's refusal.
    fn add(&self, key: &str, add: DecisionAdd) -> Result<String, Refusal> {
        self.recorded(key, add).map(|recorded| recorded.to_string())
    }

    /// A gripe that cost 40 minutes, named on the row `row` of the task.
    fn gripe(&self, text: &str, row: &str) -> Result<GripeArgs, Box<dyn Error>> {
        Ok(GripeArgs {
            text: text.to_owned(),
            lost: Some("40m".parse()?),
            row: Some(format!("{}/{row}", self.task).parse()?),
            same: None,
            new: false,
        })
    }

    fn remind(&self, key: &str, command: RemindCommand) -> Result<String, Refusal> {
        self.by(key, |office| command.run(office))
            .map(|reminded| reminded.to_string())
    }

    fn recall(&self, terms: &[&str], all: bool) -> Result<String, Refusal> {
        let recall = RecallArgs {
            terms: terms.iter().map(|term| (*term).to_owned()).collect(),
            all,
            limit: 5,
            topics: false,
            repo: None,
        };
        self.by("manager", |office| recall.run(office, &self.mail))
    }

    /// The topics the start of the member `key`'s session prints.
    fn topics(&self, key: &str) -> Result<String, Refusal> {
        let recall = RecallArgs {
            terms: Vec::new(),
            all: false,
            limit: 5,
            topics: true,
            repo: None,
        };
        self.by(key, |office| recall.run(office, &self.mail))
    }

    fn needs(&self, json: bool) -> Result<String, Refusal> {
        let form = if json {
            NeedsForm::Json
        } else {
            NeedsForm::Text
        };
        self.kept_needs()?
            .told(Some("local_developer"), self.mail.listed.clone(), form)
    }

    /// What the daemon keeps for `co needs` once it looked at GitHub.
    fn kept_needs(&self) -> Result<KeptNeeds, Refusal> {
        let room = Arc::new(Room::opening());
        let waiting = Waiting::of(
            &BOARD_ACCOUNTS,
            Arc::clone(&room),
            Arc::new(OpenRequests::of(room)),
        );
        let (store, github) = (self.folder.store(), &self.github);
        waiting.look(Outside {
            store: store.reading(),
            config: &self.config,
            github,
            checks: &|prs| github.checks(prs),
            follows: &|_, _| false,
        })?;
        Ok(KeptNeeds {
            waiting: Arc::new(waiting),
            store: Arc::clone(store.reading()),
            build: self.folder.build().clone(),
            settings: configured(self.config.clone(), StaffLimits::default()),
        })
    }

    /// A log of the store, `""` when none.
    fn log(&self, folder: &str) -> Result<String, Box<dyn Error>> {
        Ok(self.folder.store().read_log(folder)?)
    }

    /// `body` written into the task by `key`'s session.
    fn write(&self, key: &str, body: impl Into<Body>, text: Option<&str>) -> Outcome {
        let session = session(&format!("local_{key}"));
        let writer = Writer {
            session: &session,
            routing: self.folder.routing(),
            carry: &mut NoCarry,
        };
        let body = body.into();
        self.folder.store().append(
            &self.task,
            |_| Ok::<_, LoadError>(body.clone()),
            writer,
            text,
        )?;
        Ok(())
    }

    /// `url` linked and approved by every group it requires and by the team lead: its turn is the merge.
    fn to_merge(&self, url: &str) -> Outcome {
        let linked = PrLinked {
            url: pull(url).into(),
            author: String::new(),
        };
        self.write("developer", linked, None)?;
        for key in ["developer", "peer", "security-auditor", "team-lead"] {
            let role = match key {
                "peer" => "developer",
                key => key,
            };
            let verdict = Verdict {
                subject: subject(url).into(),
                required: GROUPS
                    .iter()
                    .map(|group| group.iter().map(|g| (*g).to_owned()).collect())
                    .collect(),
                ..verdict_of(role, Decision::Approve)
            };
            self.write(key, verdict, Some("verdict"))?;
        }
        Ok(())
    }
}

/// The flags `--for`, `--rows` and `--ends`.
fn reach(whom: &str, rows: Option<&str>, ends: &str) -> ReachFlags {
    ReachFlags {
        whom: Some(whom.parse().expect("a level")),
        rows: rows.map(|rows| rows.parse().expect("rows")),
        ends: Some(ends.parse().expect("an end")),
    }
}

fn decision(words: &str) -> DecisionAdd {
    DecisionAdd {
        said: Some("2026-11-26".parse().expect("a day")),
        source: Some("chat:1".parse().expect("a place")),
        settles: Some("s".into()),
        task: None,
        reach: reach("company", None, "replaced"),
        replaces: Some(Replaces::Nothing),
        words: Some(words.into()),
        words_file: None,
        word: None,
        message: None,
        on: None,
        item: None,
        keep: Vec::new(),
        keeps: None,
        feature: Some(Touches(Vec::new())),
        features: None,
        split_file: None,
        says: WordFlags::default(),
        asked: Vec::new(),
    }
}

impl Desk {
    /// [`decision`] with a file of one new feature, the work of `task`, built by `row`.
    fn asks_for(&self, task: &str, row: &str) -> Result<DecisionAdd, Box<dyn Error>> {
        let file = self.folder.root().join("features.toml");
        let feature =
            "area = \"Chat\"\nname = \"Files\"\nfeature = \"Pictures open in place.\"";
        fs::write(
            &file,
            format!("task = {task}\n[[feature]]\n{feature}\nrow = {row}\n"),
        )?;
        Ok(DecisionAdd {
            feature: None,
            features: Some(file),
            ..decision("Show me the pictures")
        })
    }

    /// What the last recorded decision asks to be built.
    fn wanted(&self) -> Result<Option<Wanted>, Box<dyn Error>> {
        let ledger: Ledger = self.log("decisions")?.parse()?;
        Ok(ledger
            .history()
            .first()
            .and_then(|(last, _)| last.wanted.clone()))
    }
}

/// A row that builds a feature.
const FILEVIEW: &str = "{ word = \"Fileview\", text = \"pictures open\", owner = \"free (developer)\", files = \"page/\", \
                        after = \"any\", points = 3 }";

/// Break: record the words without an answer, or leave the question out of the line to send again.
#[test]
fn a_decision_that_says_not_what_to_build_records_nothing() -> Outcome {
    let desk = Desk::open();
    let unsaid = DecisionAdd {
        feature: None,
        ..decision("Show me the pictures")
    };
    let asked = desk
        .add("manager", unsaid)
        .expect_err("a question")
        .to_string();
    assert!(asked.starts_with("Nothing is recorded yet."), "{asked}");
    assert!(
        asked.trim_end().ends_with(" --replaces none --feature '…'"),
        "{asked}"
    );
    assert_eq!(desk.log("decisions")?, "");
    let unknown = DecisionAdd {
        feature: Some(format!("{}/Talk", desk.task).parse()?),
        ..decision("Show me the pictures")
    };
    let refused = desk
        .add("manager", unknown)
        .expect_err("no such feature")
        .to_string();
    assert!(
        refused.contains("has no feature `Talk`: a new one comes with its work"),
        "{refused}"
    );
    assert_eq!(desk.log("decisions")?, "");
    desk.add("manager", decision("Be brief"))?;
    assert_eq!(desk.wanted()?, Some(Wanted::Nothing));
    Ok(())
}

/// Break: refuse a decision's new row near an open one and leave out which that is.
#[test]
fn a_decision_s_row_near_an_open_one_is_told_which() -> Outcome {
    let mut desk = Desk::open();
    desk.config.routing.asks_split = true;
    let words = "the porter counts the letters that come in by hour, day and street, and writes the number on a board";
    let plan = format!(
        "{PLAN}| Counter: {words} in the hall | free (developer) | Talk | open |\n"
    );
    fs::write(desk.folder.root().join(&desk.task).join("plan.md"), plan)?;
    let row = FILEVIEW.replace("pictures open", words);
    let split = desk.folder.root().join("split.toml");
    fs::write(
        &split,
        "first = \"Core\"\nbeside = \"none\"\ntests = \"the peer\"\n",
    )?;
    let asked = DecisionAdd {
        split_file: Some(split.display().to_string().parse()?),
        ..desk.asks_for(&format!("\"{}\"", desk.task), &row)?
    };
    let refused = desk
        .add("manager", asked)
        .expect_err("a question")
        .to_string();
    let near = format!(
        "- `Fileview` asks for much the same as:\n  - {}/Counter: ",
        desk.task
    );
    assert!(refused.contains(&near), "{refused}");
    Ok(())
}

/// Break: record the words and leave the line or the row to a later write.
#[test]
fn a_decided_feature_becomes_a_subtask_at_once() -> Outcome {
    let desk = Desk::open();
    let add = desk.asks_for(&format!("{:?}", desk.task), FILEVIEW)?;

    let recorded = desk.recorded("manager", add)?;

    let id = recorded.decision.id;
    let store = desk.folder.store();
    let spec = store.text(&desk.task, TaskFile::Spec)?;
    assert!(spec.contains("## Chat\n"), "{spec}");
    assert!(
        spec.ends_with("| Files | Pictures open in place. |  |\n"),
        "{spec}"
    );
    let plan = store.text(&desk.task, TaskFile::Plan)?;
    assert!(
        plan.contains(&format!("| **Fileview: pictures open** ({id}). |")),
        "{plan}"
    );
    let named = format!("{}/Files", desk.task).as_str().into();
    assert_eq!(desk.wanted()?, Some(Wanted::Features(vec![named])));
    Ok(())
}

/// Break: open the task in a write of its own, so a refused row leaves it behind.
#[test]
fn a_decided_feature_becomes_a_task_or_nothing() -> Outcome {
    let desk = Desk::open();
    let store = desk.folder.store();
    let before = store.folders()?;
    let own = "{ title = \"Pictures\", repos = [\"acme/shop\"], goal = \"Pictures of the shop.\" }";
    let refused = desk
        .add("manager", desk.asks_for(own, "\"Fileview\"")?)
        .expect_err("no such row")
        .to_string();
    assert!(
        refused.contains("the plan has no open row `Fileview`"),
        "{refused}"
    );
    assert_eq!(
        (store.folders()?, desk.log("decisions")?),
        (before, String::new())
    );

    let add = DecisionAdd {
        reach: reach("task", Some("all"), "task"),
        ..desk.asks_for(own, FILEVIEW)?
    };
    let recorded = desk.recorded("manager", add)?;

    let (task, _) = recorded.planned.expect("the new task");
    assert_eq!(recorded.decision.task.as_deref(), Some(task.as_str()));
    let opened = store.load(task.as_str())?;
    assert_eq!(
        (opened.title.as_str(), opened.id == desk.task),
        ("Pictures", false)
    );
    assert!(
        store
            .text(task.as_str(), TaskFile::Spec)?
            .contains("| Files | Pictures open in place. |")
    );
    assert!(
        store
            .text(task.as_str(), TaskFile::Plan)?
            .contains("| **Fileview: pictures open**")
    );
    Ok(())
}

/// Break: read the reach before the features are written, or not for a task they open.
#[test]
fn a_decision_reaches_what_its_features_add_and_nothing_unknown() -> Outcome {
    let desk = Desk::open();
    let store = desk.folder.store();
    let before = store.folders()?;
    let own = "{ title = \"Pictures\", repos = [\"acme/shop\"], goal = \"Pictures of the shop.\" }";
    let rows = |task: &str, rows: &str| -> Result<DecisionAdd, Box<dyn Error>> {
        Ok(DecisionAdd {
            reach: reach("task", Some(rows), "task"),
            ..desk.asks_for(task, FILEVIEW)?
        })
    };
    let refused = desk
        .add("manager", rows(own, "Search")?)
        .expect_err("no such row")
        .to_string();
    assert!(refused.contains("Search"), "{refused}");
    assert_eq!(
        (store.folders()?, desk.log("decisions")?),
        (before, String::new())
    );

    let standing = DecisionAdd {
        task: Some(desk.task.parse()?),
        ..rows(&format!("{:?}", desk.task), "Fileview")?
    };
    desk.recorded("manager", standing)?;
    desk.recorded("manager", rows(own, "Fileview")?)?;
    Ok(())
}

/// A task's features: `Talk`, which an open row builds, and `Files`, which none builds.
pub(crate) const SPEC: &str = "## Chat\n\n| name | feature | state |\n|---|---|---|\n| Talk | A task has a chat. |  |\n\
                    | Files | Pictures open in it. |  |\n";
pub(crate) const PLAN: &str = "| task | owner | feature | state |\n|---|---|---|---|\n| Room | dev-1 | Talk | open |\n";

impl Desk {
    /// [`decision`] on the feature `name` of the task, whose features are [`SPEC`] and rows [`PLAN`].
    fn touching(&self, name: &str) -> Result<DecisionAdd, Box<dyn Error>> {
        let own = self.folder.root().join(&self.task);
        fs::write(own.join("spec.md"), SPEC)?;
        fs::write(own.join("plan.md"), PLAN)?;
        Ok(DecisionAdd {
            feature: Some(format!("{}/{name}", self.task).parse()?),
            ..decision("Talk about the pictures")
        })
    }
}

/// A finished row that built a feature is named, and no new one is asked for. Break: ask for a row wherever none is open.
#[test]
fn a_decision_on_a_built_feature_names_the_row_that_built_it() -> Outcome {
    let desk = Desk::open();
    let touching = desk.touching("Files")?;
    let plan = format!("{PLAN}| Tray | dev-1 | Files | done |\n");
    fs::write(desk.folder.root().join(&desk.task).join("plan.md"), plan)?;
    let recorded = desk.recorded("manager", touching)?.to_string();
    let task = &desk.task;
    assert!(
        recorded.ends_with(&format!("`{task}/Files`: {task} Tray built it.\n")),
        "{recorded}"
    );
    assert!(!recorded.contains("co decision work"), "{recorded}");
    Ok(())
}

/// Breaks: print no line for a feature that no open row builds, in `add` or in `work`; or print one for a feature an
/// open row builds.
#[test]
fn a_decision_on_a_feature_no_row_builds_says_so() -> Outcome {
    let desk = Desk::open();
    let built = desk.recorded("manager", desk.touching("Talk")?)?;
    assert!(!built.to_string().contains("Talk`:"), "{built}");

    let recorded = desk.recorded("manager", desk.touching("Files")?)?;
    let id = recorded.decision.id;
    let line = format!(
        "`{}/Files`: no row builds it. `co decision work {id} --features <file>` gives it one.\n",
        desk.task
    );
    assert!(recorded.to_string().ends_with(&line), "{recorded}");

    let work = DecisionWork {
        id: built.decision.id,
        feature: Some(format!("{}/Files", desk.task).parse()?),
        features: None,
        split_file: None,
        says: WordFlags::default(),
        asked: Vec::new(),
    };
    let worked = desk.by("manager", |pen| work.run(pen, || MAIN.parse()))?;
    let line = line.replace(&id.to_string(), &built.decision.id.to_string());
    let id = built.decision.id;
    assert_eq!(
        worked.to_string(),
        format!(
            "{id}: recorded\n{id}.2 {}/Files: no words of the owner named\nNo point takes up these words of {OWNER}: give \
             each to a feature with --asked, or to a feature of its own.\n> Talk about the pictures\n{line}",
            desk.task
        )
    );
    Ok(())
}

/// Breaks: let any member say it, write the answer before the features are judged, or give the row no decision.
#[test]
fn a_tasks_lead_says_later_what_a_decision_builds() -> Outcome {
    let desk = Desk::open();
    let decided = DecisionAdd {
        task: Some(desk.task.parse()?),
        reach: reach("task", Some("all"), "task"),
        ..decision("Show me the pictures")
    };
    let id = desk.recorded("manager", decided)?.decision.id;
    let before = (desk.log("decisions")?, desk.folder.store().folders()?);
    let work = |key: &str,
                task: &str,
                row: &str|
     -> Result<Result<Worked, Refusal>, Box<dyn Error>> {
        let work = DecisionWork {
            id,
            feature: None,
            features: desk.asks_for(task, row)?.features,
            split_file: None,
            says: WordFlags::default(),
            asked: Vec::new(),
        };
        Ok(desk.by(key, |pen| work.run(pen, || MAIN.parse())))
    };
    let own = format!("{:?}", desk.task);
    for (key, row, why) in [
        (
            "developer",
            FILEVIEW,
            "belongs to its task's lead and to the manager",
        ),
        (
            "team-lead",
            "\"Fileview\"",
            "the plan has no open row `Fileview`",
        ),
    ] {
        let refused = work(key, &own, row)?.expect_err(why).to_string();
        assert!(refused.contains(why), "{refused}");
        assert_eq!(
            (desk.log("decisions")?, desk.folder.store().folders()?),
            before
        );
    }

    work("team-lead", &own, FILEVIEW)??;

    let plan = desk.folder.store().text(&desk.task, TaskFile::Plan)?;
    assert!(
        plan.contains(&format!("| **Fileview: pictures open** ({id}). |")),
        "{plan}"
    );
    let files = format!("{}/Files", desk.task).as_str().into();
    assert_eq!(desk.wanted()?, Some(Wanted::Features(vec![files])));

    let pictures = "{ title = \"Pictures\", repos = [\"acme/shop\"], goal = \"Pictures of the shop.\" }";
    let (task, _) = work("manager", pictures, FILEVIEW)??
        .planned
        .expect("the new task");
    let files = format!("{task}/Files").as_str().into();
    assert_eq!(desk.wanted()?, Some(Wanted::Features(vec![files])));
    Ok(())
}

/// Breaks: tell nobody of a decision that asks for nothing to be built, ring the lead for it, or tell the lead of one with
/// no task.
#[test]
fn a_decision_that_asks_for_nothing_goes_to_its_tasks_lead() -> Outcome {
    let desk = Desk::open();
    let none = DecisionAdd {
        task: Some(desk.task.parse()?),
        reach: reach("task", Some("all"), "task"),
        ..decision("Be brief")
    };
    let recorded = desk.recorded("manager", none)?;
    assert_eq!(recorded.lead.as_deref(), Some("local_team-lead"));
    let told = recorded.notices();
    let told: Vec<_> = told
        .iter()
        .map(|told| (told.address.as_str(), told.kind.clone()))
        .collect();
    assert_eq!(told, [("local_team-lead", Kind::Notice)], "it rings nobody");
    let wider = desk.recorded("manager", decision("Be briefer"))?;
    assert_eq!(wider.lead, None);
    let some = desk.recorded("manager", desk.touching("Talk")?)?;
    assert_eq!(some.lead, None);
    Ok(())
}

/// A decision that asks for nothing to be built counts at once, and waits for a second person: the task's lead for the
/// manager's word, the manager for the lead's. Breaks: let the one who said it confirm it; let a developer confirm it;
/// confirm one twice; keep it waiting once its features are named.
#[test]
fn nothing_to_build_waits_for_a_second_person() -> Outcome {
    let desk = Desk::open();
    let none = DecisionAdd {
        task: Some(desk.task.parse()?),
        reach: reach("task", Some("all"), "task"),
        ..decision("Be brief")
    };
    let id = desk.recorded("manager", none)?.decision.id;
    let confirm = |key: &str, id| {
        desk.by(key, |pen| {
            DecisionConfirm {
                what: ToConfirm::Decision(id),
                doubt: None,
            }
            .run(pen, Err(Refusal::new("no daemon")))
        })
    };
    for key in ["manager", "developer"] {
        let refused = confirm(key, id).expect_err("the lead confirms").to_string();
        assert!(
            refused.contains("a second person confirms it: dry-team-lead"),
            "{refused}"
        );
    }
    assert_eq!(
        confirm("team-lead", id)?,
        format!("{id}: confirmed: it asks for nothing to be built\n")
    );
    let twice = confirm("team-lead", id)
        .expect_err("confirmed already")
        .to_string();
    assert!(twice.contains("waits for no confirmation"), "{twice}");

    let later = DecisionAdd {
        task: Some(desk.task.parse()?),
        reach: reach("task", Some("all"), "task"),
        ..desk.touching("Talk")?
    };
    let later = desk.recorded("manager", later)?.decision.id;
    let work = |feature: &str| DecisionWork {
        id: later,
        feature: Some(feature.parse().expect("features")),
        features: None,
        split_file: None,
        says: WordFlags::default(),
        asked: Vec::new(),
    };
    desk.by("team-lead", |pen| work("none").run(pen, || MAIN.parse()))?;
    let own = confirm("team-lead", later)
        .expect_err("the lead's own word")
        .to_string();
    assert!(
        own.contains(
            "on the word of dry-team-lead; a second person confirms it: manager"
        ),
        "{own}"
    );
    desk.by("team-lead", |pen| work("Talk").run(pen, || MAIN.parse()))?;
    let built = confirm("manager", later)
        .expect_err("it asks for Talk")
        .to_string();
    assert!(built.contains("waits for no confirmation"), "{built}");
    desk.by("team-lead", |pen| work("none").run(pen, || MAIN.parse()))?;
    assert!(confirm("manager", later)?.contains("confirmed"));
    Ok(())
}

/// The owner's word 12 from the page, `sentence` made by `word`.
fn said(sentence: &str, word: Word) -> word::Said {
    word::Said {
        id: "W-0012".parse().expect("a word's number"),
        form: "1".repeat(32).parse().expect("a form's number"),
        at: "2026-11-26T23:40:12+00:00".parse().expect("a moment"),
        browser: "this Mac, Safari".to_owned(),
        way: Way::Inside,
        sentence: sentence.to_owned(),
        word: Some(word),
        files: Vec::new(),
    }
}

/// A decision on the word 12, which gives its own words, time and place.
fn on_word() -> DecisionAdd {
    DecisionAdd {
        said: None,
        source: None,
        words: None,
        word: "W-0012".parse().ok(),
        ..decision("")
    }
}

/// A decision takes the owner's words, their time and their place from the word's line in the daemon's log, and keeps
/// its sentence. Breaks: quote the sentence as the owner's words, or drop it from the record.
#[test]
fn a_decision_stands_on_a_word_from_the_page() -> Outcome {
    let desk = Desk::open();
    let line = |text: &str| Word::Line {
        to: member_name("ada"),
        text: text.to_owned(),
    };
    let first = Scripted::new().then(&said("To ada: Ship it.", line("Ship it.")));
    let recorded = desk.recorded_on("manager", on_word(), &first)?;
    assert_eq!(first.asked::<ShowRoute>(0).0.to_string(), "W-0012");
    let printed = recorded.to_string();
    let head = format!(
        "P-0001 2026-11-26 23:40, no task, words.jsonl:12\n{OWNER}'s words:\n> Ship it.\nW-0012 from the page, in \
         whole:\n> To ada: Ship it.\nThese words are typed on the owner's page.\nSettles: s\n"
    );
    assert!(printed.starts_with(&head), "{printed}");
    assert!(
        desk.log("decisions")?
            .contains(r#""sentence": "To ada: Ship it.""#)
    );
    let outside = word::Said {
        id: "W-0013".parse()?,
        way: Way::Internet,
        ..said("To ada: Sell it.", line("Sell it."))
    };
    let on_outside = DecisionAdd {
        word: Some(outside.id),
        ..on_word()
    };
    let recorded =
        desk.recorded_on("manager", on_outside, &Scripted::new().then(&outside))?;
    let whole = "> Over the internet: To ada: Sell it.\nThese words are typed on the owner's page.\nSettles: s\n";
    assert!(recorded.to_string().contains(whole), "{recorded}");
    Ok(())
}

/// One decision a word: the second names the first, unless it records that one anew, and a number that names another
/// sentence by now is refused. A sentence the form made is no quote. Breaks: look for no earlier decision, compare no
/// sentence, or quote a pressed one.
#[test]
fn a_word_makes_one_decision_and_only_with_what_was_typed() -> Outcome {
    let desk = Desk::open();
    let task = |text: &str| {
        said(
            &format!("A new task: {text}"),
            Word::Task {
                text: text.to_owned(),
            },
        )
    };
    let add = |add: DecisionAdd, said: &word::Said| {
        let recorded = desk.recorded_on("manager", add, &Scripted::new().then(said));
        recorded.map(|_| ()).map_err(|refusal| refusal.to_string())
    };
    let anew = |older: &str| -> Result<DecisionAdd, Box<dyn Error>> {
        Ok(DecisionAdd {
            replaces: Some(older.parse()?),
            ..on_word()
        })
    };
    let pressed = "W-0012 was pressed, not typed: its sentence is the program's";
    assert_eq!(
        add(on_word(), &said("Stop all work.", Word::Stop)),
        Err(pressed.to_owned())
    );
    let draw = task("Draw a map.");
    assert_eq!(add(on_word(), &draw), Ok(()));
    let used = |by: &str| {
        Err(format!(
            "W-0012 was used already, for {by}: one decision a word"
        ))
    };
    assert_eq!(add(on_word(), &draw), used("P-0001"));
    assert_eq!(add(anew("P-0001")?, &draw), Ok(()));
    assert_eq!(add(anew("P-0002")?, &draw), Ok(()));
    let cut = "W-0012 read otherwise when P-0001 was recorded on it: the log of the words has lost lines since";
    assert_eq!(
        add(anew("P-0003")?, &task("Sell the shop.")),
        Err(cut.to_owned())
    );
    assert_eq!(desk.log("decisions")?.lines().count(), 3);
    Ok(())
}

/// The message `id` the member `name` sent to `address`, as the daemon answers it.
fn mail(
    id: &str,
    name: &str,
    address: &str,
    text: &str,
) -> Result<Received, Box<dyn Error>> {
    let session: CompanySession = format!("local_{name}").parse()?;
    Ok(Received {
        at: NOW.parse()?,
        message: Message {
            envelope: Envelope {
                id: id.parse()?,
                sender: Sender::Member(session),
                name: member_name(name),
                to: vec![format!("local_{address}").parse()?],
                address: address.to_owned(),
                kind: Sort::Notice,
                acts: Vec::new(),
                no_deadline: false,
                re: None,
                answer: false,
                meeting: None,
            },
            text: text.to_owned(),
        },
        labels: vec![address.to_owned()],
        moved_from: None,
    })
}

fn day(text: &str) -> Day {
    text.parse().expect("a day")
}

/// One result as `gh search prs|issues` gives it, opened and updated a day before [`NOW`].
fn hit(url: &str, labels: &[&str]) -> Result<SearchHit, Box<dyn Error>> {
    let at: At = "2026-12-16T16:00:00+00:00".parse()?;
    Ok(SearchHit {
        url: url.into(),
        title: format!("title of {}", url.rsplit('/').nth(2).unwrap_or_default()),
        author: Account {
            login: Login::from(APP_LOGIN),
        },
        author_association: Association::Outside,
        created_at: at,
        updated_at: at,
        labels: labels
            .iter()
            .map(|name| Label {
                name: (*name).into(),
            })
            .collect(),
        assignees: Vec::new(),
        is_draft: false,
    })
}

/// The board as the pane reads it: the sections this test checks.
#[derive(Deserialize)]
struct Board {
    waits: Option<Vec<Item>>,
    v: u32,
    merge: Vec<Row>,
    blocking: Vec<Row>,
    reminders: Vec<Reminded>,
}

#[derive(Deserialize)]
struct Row {
    url: String,
    labels: Vec<String>,
}

#[derive(Deserialize)]
struct Reminded {
    text: String,
}

/// test_only_the_manager_writes_the_ledger, but `decision import`, which the Rust co leaves out.
#[test]
fn only_the_manager_writes_the_ledger() -> Outcome {
    let desk = Desk::open();
    let refused = desk.add("developer", decision("w"));
    assert_eq!(
        refused.map_err(|r| r.to_string()),
        Err("the decision ledger belongs to the manager".to_owned())
    );
    assert_eq!(desk.log("decisions")?, "");
    assert_eq!(
        desk.add("manager", decision("w"))?,
        format!(
            "P-0001 2026-11-26, no task, chat:1\n{OWNER}'s words:\n> w\nThese words are not proven.\nSettles: s\nFor: the company\nEnds: {}\n",
            Ends::Replaced
        )
    );
    assert_eq!(desk.log("decisions")?.lines().count(), 1);
    Ok(())
}

/// `co decision fix` is the manager's: it prints the decision's line at its corrected time, and a refused correction
/// writes no line.
#[test]
fn only_the_manager_corrects_when_a_decision_was_said() -> Outcome {
    let desk = Desk::open();
    desk.add("manager", decision("w"))?;
    let fix = |said: &str| -> Result<DecisionFix, Box<dyn Error>> {
        Ok(DecisionFix {
            id: "P-0001".parse()?,
            said: said.parse()?,
        })
    };
    let by_developer = fix("2026-11-25T09:30Z")?;
    assert_eq!(
        desk.by("developer", |office| by_developer.run(office))
            .map_err(|r| r.to_string()),
        Err("the decision ledger belongs to the manager".to_owned())
    );
    let by_manager = fix("2026-11-25T09:30Z")?;
    assert_eq!(
        desk.by("manager", |office| by_manager.run(office))?,
        "P-0001 2026-11-25 09:30 - \"w\" — settles: s (chat:1)\n"
    );
    let again = fix("2026-11-25T09:30Z")?;
    assert_eq!(
        desk.by("manager", |office| again.run(office))
            .map_err(|r| r.to_string()),
        Err("P-0001 already reads said 2026-11-25T09:30Z".to_owned())
    );
    let log = desk.log("decisions")?;
    assert_eq!(
        log.lines().skip(1).collect::<Vec<_>>(),
        [format!(
            r#"{{"v": 1, "kind": "corrected", "at": "{NOW}", "id": "P-0001", "said": "2026-11-25T09:30Z"}}"#
        )]
    );
    Ok(())
}

/// Only the manager says why a line of the owner's words holds no decision, and only of a line of a task's intake that
/// quotes him: a line of somebody else, one past the end of the file and a place outside the store are refused, and
/// none of these writes a row. Breaks: let any member mark a line; or take a line that quotes nobody.
#[test]
fn only_the_manager_says_why_a_line_of_the_owner_holds_no_decision() -> Outcome {
    let desk = Desk::open();
    let intake = format!(
        "- **{OWNER}, 2026-11-26, chat:** \"Can it wait?\"\n- **dev-1, 2026-11-26, chat:** \"It can.\"\n"
    );
    fs::write(
        desk.folder.root().join(&desk.task).join("intake.md"),
        intake,
    )?;
    let line = |line: usize| format!(".tasks/{}/intake.md:{line}", desk.task);
    let none = |source: &str| -> Result<DecisionNone, Box<dyn Error>> {
        Ok(DecisionNone {
            source: source.parse()?,
            because: "question".parse()?,
        })
    };
    let run = |key: &str, none: DecisionNone| {
        desk.by(key, |pen| none.run(pen))
            .map(|called| called.to_string())
            .map_err(|refusal| refusal.to_string())
    };
    assert_eq!(
        run("developer", none(&line(1))?),
        Err("the decision ledger belongs to the manager".to_owned())
    );
    for source in [line(2), line(3), "chat:1".to_owned()] {
        assert_eq!(
            run("manager", none(&source)?),
            Err(format!(
                "{source} is no line of a task's intake that quotes {OWNER}"
            ))
        );
    }
    assert_eq!(desk.log("decisions")?, String::new());

    assert_eq!(
        run("manager", none(&line(1))?),
        Ok(format!(
            "{}: question: it holds no decision, once a second person confirms it\n",
            line(1)
        ))
    );
    let log = desk.log("decisions")?;
    let rows: Vec<&str> = log.lines().collect();
    assert!(
        matches!(rows.as_slice(), [row] if row.contains(r#""kind": "plain""#)),
        "{log}"
    );
    Ok(())
}

/// The word that a line holds no decision goes to the task's lead, beside the words of the decision that the line is
/// said to confirm, and only the lead confirms the manager's. The words of a decision that holds for another task alone
/// are not in it. Breaks: let the one who said it confirm it; or quote any decision's words.
#[test]
fn a_line_that_holds_no_decision_waits_for_a_second_person() -> Outcome {
    let desk = Desk::open();
    let intake = format!(
        "- **{OWNER}, 2026-11-26, chat:** \"Yes, do it.\"\n- **{OWNER}, 2026-11-26, chat:** \"And that.\"\n"
    );
    fs::write(
        desk.folder.root().join(&desk.task).join("intake.md"),
        intake,
    )?;
    let company = desk.recorded("manager", decision("Be brief"))?.decision.id;
    let other = DecisionAdd {
        task: Some(desk.task.parse()?),
        reach: reach("task", Some("all"), "task"),
        ..decision("Keep it closed")
    };
    let other = desk.recorded("manager", other)?.decision.id;
    let elsewhere = desk.log("decisions")?.replace(&desk.task, "T-0999");
    fs::write(
        desk.folder.root().join("decisions").join("events.jsonl"),
        elsewhere,
    )?;
    let mark = |line: usize, id| -> Result<Called, Box<dyn Error>> {
        let none = DecisionNone {
            source: format!(".tasks/{}/intake.md:{line}", desk.task).parse()?,
            because: format!("confirms {id}").parse()?,
        };
        Ok(desk.by("manager", |pen| none.run(pen))?)
    };
    let called = mark(1, company)?;
    let told = |called: &Called| -> Vec<String> {
        let notices = called.notices().into_iter();
        notices.map(|notice| notice.address).collect()
    };
    assert_eq!(told(&called), ["local_team-lead"]);
    assert_eq!(called.words, "Yes, do it.");
    assert_eq!(called.beside.as_deref(), Some("Be brief"));
    assert_eq!(mark(2, other)?.beside, None);

    let source = called.source.to_string();
    let confirm = |key: &str| {
        let what = source.parse().expect("a line");
        desk.by(key, |pen| {
            DecisionConfirm { what, doubt: None }.run(pen, Err(Refusal::new("no daemon")))
        })
        .map_err(|refusal| refusal.to_string())
    };
    for key in ["manager", "developer"] {
        let refused = confirm(key).expect_err("the lead confirms");
        assert!(
            refused.contains("a second person confirms it: dry-team-lead"),
            "{refused}"
        );
    }
    assert_eq!(
        confirm("team-lead"),
        Ok(format!("{source}: confirmed: it holds no decision\n"))
    );
    let twice = confirm("team-lead").expect_err("confirmed already");
    assert!(twice.contains("waits for no confirmation"), "{twice}");
    Ok(())
}

/// The word on a line of a task without a lead goes to the managers but the one who said it. Break: tell the lead
/// alone, and nobody hears of it.
#[test]
fn a_line_marked_in_a_task_without_a_lead_goes_to_the_other_managers() -> Outcome {
    let desk = Desk::open();
    let task = desk.folder.create("No lead", &session("local_manager")).id;
    desk.folder.create("Another", &session("local_second"));
    let intake = format!("- **{OWNER}, 2026-11-26, chat:** \"Can it wait?\"\n");
    fs::write(desk.folder.root().join(&task).join("intake.md"), intake)?;
    let none = DecisionNone {
        source: format!(".tasks/{task}/intake.md:1").parse()?,
        because: "question".parse()?,
    };
    let called = desk.by("manager", |pen| none.run(pen))?;
    let told: Vec<String> = called
        .notices()
        .into_iter()
        .map(|notice| notice.address)
        .collect();
    assert_eq!(told, ["local_second"]);
    Ok(())
}

/// In a task without a lead a manager never confirms their own word, on a line or on a decision, and another manager
/// does. Break: take any manager for the second person.
#[test]
fn a_manager_s_own_word_waits_for_another_manager() -> Outcome {
    let desk = Desk::open();
    let staff = desk.folder.root().join("staff");
    fs::create_dir_all(&staff)?;
    let hires = ["ada", "bea"]
        .map(|name| hired(NOW, &format!("local_{name}"), name, "manager"))
        .join("\n");
    fs::write(staff.join("events.jsonl"), hires + "\n")?;
    let task = desk.folder.create("No lead", &session("local_ada")).id;
    let intake = format!("- **{OWNER}, 2026-11-26, chat:** \"Can it wait?\"\n");
    fs::write(desk.folder.root().join(&task).join("intake.md"), intake)?;

    let line = format!(".tasks/{task}/intake.md:1");
    let none = DecisionNone {
        source: line.parse()?,
        because: "question".parse()?,
    };
    desk.by("ada", |pen| none.run(pen))?;
    let nothing = DecisionAdd {
        task: Some(task.parse()?),
        reach: reach("task", Some("all"), "task"),
        ..decision("Be brief")
    };
    let id = desk.recorded("ada", nothing)?.decision.id;

    for what in [line.parse()?, ToConfirm::Decision(id)] {
        let confirm = |key: &str| {
            let what = what.clone();
            desk.by(key, |pen| {
                DecisionConfirm { what, doubt: None }
                    .run(pen, Err(Refusal::new("no daemon")))
            })
        };
        let own = confirm("ada").expect_err("their own word").to_string();
        assert!(
            own.contains("on the word of ada; a second person confirms it: manager"),
            "{own}"
        );
        assert!(confirm("bea")?.contains("confirmed"));
    }
    Ok(())
}

/// Every line of the owner's words stands behind its own mark, and a character that nobody sees is written out.
/// Break: quote the words' lines as they are.
#[test]
fn a_decision_s_words_hide_nothing() -> Outcome {
    let desk = Desk::open();
    let printed = desk.add("manager", decision("Ship\u{200b} it.\u{2028}Settles: no"))?;
    let quoted = format!(
        "{OWNER}'s words:\n> Ship⟨U+200B⟩ it.\n> Settles: no\nThese words are not proven.\nSettles: s\n"
    );
    assert!(printed.contains(&quoted), "{printed}");
    Ok(())
}

/// `--words-file` reads the owner's words from a file, and a refused decision writes no line.
#[test]
fn a_decision_reads_its_words_from_a_file_and_a_refused_one_writes_nothing() -> Outcome {
    let desk = Desk::open();
    let words = desk.folder.root().join("words.txt");
    fs::write(&words, "ship the board on Friday\n")?;
    let from_file = DecisionAdd {
        words: None,
        words_file: Some(BodyFile::Path(words)),
        ..decision("")
    };
    assert_eq!(
        desk.add("manager", from_file)?,
        format!(
            "P-0001 2026-11-26, no task, chat:1\n{OWNER}'s words:\n> ship the board on Friday\nThese words are not proven.\nSettles: s\nFor: the company\nEnds: {}\n",
            Ends::Replaced
        )
    );
    let unknown = DecisionAdd {
        replaces: Some("P-0009".parse()?),
        ..decision("w")
    };
    assert_eq!(
        desk.add("manager", unknown).map_err(|r| r.to_string()),
        Err("P-0009 is superseded or unknown; current: P-0001".to_owned())
    );
    assert_eq!(desk.log("decisions")?.lines().count(), 1);
    Ok(())
}

/// Breaks: let a stranger or another role end a look; let a row that no plan has in; or name the wrong lead for a finding.
#[test]
fn a_member_writes_a_later_look_and_its_role_ends_it() -> Outcome {
    let desk = Desk::open();
    fs::write(desk.folder.root().join(&desk.task).join("plan.md"), ROWS)?;
    let add = |row: &str| -> Result<RemindCommand, Box<dyn Error>> {
        Ok(RemindCommand::Add(RemindAdd {
            due: "2026-11-05".parse()?,
            text: "loaves a day, 40 before".to_owned(),
            link: None,
            row: Some(format!("{}/{row}", desk.task).parse()?),
        }))
    };
    let done = |fails: &str| -> Result<RemindCommand, Box<dyn Error>> {
        Ok(RemindCommand::Done(RemindDone {
            id: "R-0001".parse()?,
            seen: None,
            fails: Some(fails.to_owned()),
        }))
    };
    assert!(
        desk.remind("developer", add("Z")?)
            .is_err_and(|why| why.reason().ends_with("is no row of its task's plan"))
    );
    assert!(desk.remind("nobody", add("A")?).is_err());
    let task = &desk.task;
    assert_eq!(
        desk.remind("developer", add("A")?)?,
        format!("R-0001 at {task}/A due 2026-11-05: loaves a day, 40 before\n")
    );

    let refused = desk
        .remind("architect", done("30 loaves")?)
        .map_err(|why| why.to_string());
    assert!(refused.is_err_and(|why| why.contains("the later look R-0001 belongs to")));
    let ended = desk.by("developer", |office| match done("30 loaves") {
        Ok(command) => command.run(office),
        Err(error) => Err(Refusal::new(error.to_string())),
    })?;

    assert_eq!(ended.to_string(), "R-0001 done\n");
    assert_eq!(
        ended.broken.map(|broken| broken.row.to_string()),
        Some(format!("{task}/A"))
    );
    Ok(())
}

/// test_only_the_manager_writes_reminders, with the move between.
#[test]
fn only_the_manager_writes_reminders() -> Outcome {
    let desk = Desk::open();
    let add = |text: &str| {
        RemindCommand::Add(RemindAdd {
            due: day("2026-11-05"),
            text: text.into(),
            link: None,
            row: None,
        })
    };
    assert_eq!(
        desk.remind("developer", add("Drop the late-night coupons"))
            .map_err(|r| r.to_string()),
        Err(format!("reminders for {OWNER} belong to the manager"))
    );
    assert_eq!(
        desk.remind("manager", add("Drop them"))?,
        "R-0001 due 2026-11-05: Drop them\n"
    );
    let moved = RemindCommand::Move(RemindMove {
        id: "R-0001".parse()?,
        due: day("2026-11-09"),
    });
    assert_eq!(
        desk.remind("manager", moved)?,
        "R-0001 due 2026-11-09, postponed 1\n"
    );
    let done = RemindCommand::Done(RemindDone {
        id: "R-0001".parse()?,
        seen: None,
        fails: None,
    });
    assert_eq!(desk.remind("manager", done)?, "R-0001 done\n");
    assert_eq!(desk.log("reminders")?.lines().count(), 3);
    Ok(())
}

/// Breaks: record a gripe that is near another one, take a row the plan does not hold, or list nothing of who and how
/// long.
#[test]
fn a_member_names_a_gripe_and_says_which_of_the_near_ones_it_is() -> Outcome {
    let desk = Desk::open();
    fs::write(desk.folder.root().join(&desk.task).join("plan.md"), ROWS)?;
    let said = |key: &str, gripe: GripeArgs| desk.by(key, |pen| gripe.run(pen));
    let refused =
        said("developer", desk.gripe("A long queue", "Z")?).map_err(|e| e.to_string());
    assert_eq!(
        refused,
        Err(format!("{}/Z is no subtask of its task's plan", desk.task))
    );

    let first =
        "G-0001: The oven queue is long\n  named once by dry-developer; 40 min lost\n";
    assert_eq!(
        said("developer", desk.gripe("The oven queue is long", "A")?)?,
        first
    );
    let near = said("architect", desk.gripe("A long oven queue", "B")?)
        .expect_err("a near gripe");
    assert!(near.to_string().contains(first), "{near}");
    assert_eq!(desk.log("gripes")?.lines().count(), 1);

    let same = GripeArgs {
        same: Some("G-0001".parse()?),
        ..desk.gripe("A long oven queue", "B")?
    };
    said("architect", same)?;
    let listed = "G-0001: The oven queue is long\n  named 2 times by dry-architect, dry-developer; 1 h 20 min lost\n";
    assert_eq!(
        desk.by("peer", |pen| GripesArgs::list(false, &pen.office))?,
        listed
    );
    Ok(())
}

/// Breaks: let any member end one, take a subtask or a decision that is none, list an ended one, or tell nobody of a no.
#[test]
fn the_manager_ends_a_gripe_and_a_no_goes_to_who_named_it() -> Outcome {
    let desk = Desk::open();
    let plan = desk.folder.root().join(&desk.task).join("plan.md");
    fs::write(&plan, ROWS)?;
    let named = desk.gripe("The oven queue is long", "A")?;
    desk.by("developer", |pen| named.run(pen))?;
    let end =
        |key: &str, subtask: Option<&str>, decision: Option<&str>, no: Option<&str>| {
            let end = GripesEnd {
                id: "G-0001".parse()?,
                subtask: subtask
                    .map(|row| format!("{}/{row}", desk.task).parse())
                    .transpose()?,
                decision: decision.map(str::parse).transpose()?,
                no: no.map(str::to_owned),
            };
            let answered = desk.by(key, |pen| end.run(pen))?;
            let told = answered.told.iter().map(|told| told.address.clone());
            let told: Vec<String> = told.collect();
            Ok::<_, Box<dyn Error>>((answered.to_string(), told))
        };
    let refused = |answered: Result<(String, Vec<String>), Box<dyn Error>>| {
        answered.map_err(|e| e.to_string())
    };
    assert_eq!(
        refused(end("developer", None, None, Some("w"))),
        Err("the answer to a gripe belongs to the manager".to_owned())
    );
    assert!(refused(end("manager", Some("Z"), None, None)).is_err());
    assert_eq!(
        refused(end("manager", None, Some("P-0009"), None)),
        Err("P-0009 is no decision of the ledger".to_owned())
    );

    let list = |all| desk.by("developer", |pen| GripesArgs::list(all, &pen.office));
    let (_, told) = end("manager", Some("B"), None, None)?;
    assert!(told.is_empty());
    assert!(list(false)?.ends_with(&format!("; in mend: {}/B\n", desk.task)));
    fs::write(
        &plan,
        ROWS.replace(
            "dry-architect | acme/widgets | open",
            "dry-architect | acme/widgets | done (the queue is short)",
        ),
    )?;
    assert_eq!(list(false)?, "no open gripe\n");
    assert!(list(true)?.ends_with(&format!("; ended by {}/B\n", desk.task)));

    let (said, told) = end("manager", None, None, Some("One oven is enough"))?;
    assert_eq!(said, "G-0001 is ended by no: One oven is enough\n");
    assert_eq!(told, [format!("{}/A", desk.task)]);
    Ok(())
}

/// Breaks: write to a lead at their own row, which `co` refuses; to a row that is over, where nobody reads it; to the one who
/// gives the no; or say nothing of who hears none of it.
#[test]
fn the_no_to_a_gripe_reaches_a_lead_by_name_and_the_lead_of_a_row_that_is_over() -> Outcome
{
    let desk = Desk::open();
    let plan = desk.folder.root().join(&desk.task).join("plan.md");
    let rows =
        format!("{ROWS}| **D.** the key | dry-team-lead | acme/widgets | open |\n");
    fs::write(&plan, &rows)?;
    let named = desk.gripe("The oven queue is long", "A")?;
    desk.by("developer", |pen| named.run(pen))?;
    let same = |row: Option<&str>| -> Result<GripeArgs, Box<dyn Error>> {
        let named = desk.gripe("The oven queue is long", row.unwrap_or("A"))?;
        Ok(GripeArgs {
            same: Some("G-0001".parse()?),
            row: row.and(named.row),
            ..named
        })
    };
    for (key, row) in [("team-lead", Some("D")), ("architect", None)] {
        let named = same(row)?;
        desk.by(key, |pen| named.run(pen))?;
    }
    fs::write(
        &plan,
        rows.replace(
            "dry-developer | acme/widgets | open",
            "dry-developer | acme/widgets | done (baked)",
        ),
    )?;
    let no = GripesEnd {
        id: "G-0001".parse()?,
        subtask: None,
        decision: None,
        no: Some("One oven is enough".to_owned()),
    };
    let answered = desk.by("manager", |pen| no.run(pen))?;
    let told: Vec<(&str, bool)> = answered
        .told
        .iter()
        .map(|told| (told.address.as_str(), told.text.contains("dry-developer")))
        .collect();
    assert_eq!(
        told,
        [("local_team-lead", true), ("local_team-lead", false)]
    );
    assert_eq!(
        answered.to_string(),
        "G-0001 is ended by no: One oven is enough\nnot told: dry-architect: they named it on no row\n"
    );
    Ok(())
}

/// test_recall_reads_docs_decisions_and_meetings_and_says_none, from the store's files; a review thread prints only
/// with `--all`.
#[test]
fn recall_reads_docs_decisions_meetings_and_with_all_threads() -> Outcome {
    let desk = Desk::open();
    fs::write(
        &desk.decisions_md,
        format!(
            "# Company decisions\n\n- **D-122 The tea break** ({OWNER}, 2026-11-01): \"please switch the \
         kettle off after lunch\".\n  - **Amended** ({OWNER}, 2026-11-04): \"when the biscuits are out, nit\".\n- **D-002 \
         Other** ({OWNER}, 2026-11-02): \"x\".\n"
        ),
    )?;
    let task = desk.folder.root().join(&desk.task);
    fs::write(
        task.join("meetings.md"),
        format!(
            "## G-0001 paper report\n\n- **Called** by arch-1.\n\nDecision: {OWNER} picked option B for the nit.\n"
        ),
    )?;
    fs::create_dir_all(task.join("threads"))?;
    fs::write(
        task.join("threads").join("pr-9.md"),
        format!("{OWNER} (2026-11-20): \"ship the board on Friday\"\n"),
    )?;
    let printed = desk.recall(&["nit"], false)?;
    assert!(
        printed.starts_with(&format!(
            "D-122 The tea break (docs/decisions.md) [exact phrase]\n    :3 - **D-122 The tea break** ({OWNER}, 2026-11-01)"
        )),
        "{printed}"
    );
    assert!(
        printed.contains(&format!(
            "{} G-0001 paper report (meetings.md) [exact phrase]\n    :5 Decision: {OWNER} picked",
            desk.task
        )),
        "{printed}"
    );
    assert_eq!(
        desk.recall(&["nothing like this"], false)?,
        format!("none: no record of {OWNER}'s words matches\n{NONE_FITS}")
    );
    assert_eq!(
        desk.recall(&["board on Friday"], false)?,
        format!("none: no record of {OWNER}'s words matches\n{NONE_FITS}")
    );
    let all = desk.recall(&["board on Friday"], true)?;
    assert!(
        all.starts_with(&format!("{} (threads/pr-9.md) [exact phrase]\n", desk.task)),
        "{all}"
    );
    Ok(())
}

/// Breaks: refuse the search for one place that does not read; leave that place out in silence; or say that recall has no
/// answer, though it did not look everywhere.
#[test]
fn recall_all_names_the_places_that_do_not_read() -> Outcome {
    let desk = Desk::open();
    let threads = desk.folder.root().join(&desk.task).join("threads");
    fs::create_dir_all(&threads)?;
    fs::write(threads.join("pr-8.md"), "closed")?;
    fs::set_permissions(threads.join("pr-8.md"), Permissions::from_mode(0o000))?;
    fs::write(
        threads.join("pr-9.md"),
        format!("{OWNER} (2026-11-20): \"ship the board on Friday\"\n"),
    )?;
    let all = desk.recall(&["board on Friday"], true)?;
    assert!(
        all.starts_with(&format!("{} (threads/pr-9.md) [exact phrase]\n", desk.task)),
        "{all}"
    );
    let unread = format!("\nnot searched: {}/threads/pr-8.md: ", desk.task);
    assert!(all.contains(&unread), "{all}");
    assert!(!all.contains(NONE_FITS), "{all}");
    let own = desk.recall(&["board on Friday"], false)?;
    assert!(!own.contains("not searched"), "{own}");
    let meetings = desk.folder.root().join(&desk.task).join("meetings.md");
    fs::write(&meetings, "closed")?;
    fs::set_permissions(&meetings, Permissions::from_mode(0o000))?;
    let own = desk.recall(&["board on Friday"], false)?;
    assert!(
        own.contains(&format!("not searched: {}/meetings.md: ", desk.task)),
        "{own}"
    );
    Ok(())
}

/// `co recall` names the places in the company's own texts, the sample's `docs/keys.md`, that come nearest: each row
/// under its headings, a comment in its code being none, with the file and the line. Break: leave the texts out, or
/// weigh them among the tasks' rows, whose places they then take.
#[test]
fn recall_names_the_nearest_places_in_the_companys_own_texts() -> Outcome {
    let printed =
        Desk::open().recall(&["who tells the locksmith of a lost key"], false)?;
    assert!(
        printed.contains(
            "\nnearest in the company's own texts:\nA lost key (docs/keys.md) [3 of 4 words]\n    :7 1. Tell the front desk \
             the same day.\nA lost key (docs/keys.md) [3 of 4 words]\n    :8 2. The locksmith changes the \
             cylinder:\nA lost key (docs/keys.md) [3 of 4 words]\n    :10 ```sh # by its number,"
        ),
        "{printed}"
    );
    Ok(())
}

/// Every answer to a question ends with where else to look and whom to ask; a bare id is no question. Break: end a bare
/// id's print with it too.
#[test]
fn recall_says_where_else_to_look() -> Outcome {
    let desk = Desk::open();
    let asked = desk.recall(&["who tells the locksmith of a lost key"], false)?;
    assert!(asked.ends_with(NONE_FITS), "{asked}");
    let named = desk.recall(&["D-004"], false)?;
    assert!(!named.contains(NONE_FITS.trim()), "{named}");
    Ok(())
}

/// A member of a project that began before its record hears which texts are from before it, once, when no record with the
/// owner's words holds half of the question; not when one does, nor for a bare id, nor on no task of the project. Breaks:
/// tell it for every question; tell it to a caller on no task; count a record that shares one word as an answer.
#[test]
fn recall_names_the_texts_from_before_a_projects_record() -> Outcome {
    let desk = Desk::open();
    desk.add("manager", decision("the cellar stays locked"))?;
    let garden = ReposAdded {
        repos: vec!["acme/garden".to_owned()],
    };
    let manager = session("local_manager");
    desk.folder
        .append(&desk.task, &manager, garden.into(), None)?;
    let asked = |key: &str, term: &str| {
        let recall = RecallArgs {
            terms: vec![term.to_owned()],
            all: false,
            limit: 5,
            topics: false,
            repo: None,
        };
        desk.by(key, |office| recall.run(office, &desk.mail))
    };
    let older = "\ngarden began before its record, which begins 2026-11-21; read first: docs/keys.md; gone: docs/plants.md\n";
    for (key, term, told) in [
        (
            "developer",
            "which gravel fills those raised cellar beds",
            1,
        ),
        ("developer", "stays the cellar locked", 0),
        ("developer", "P-0001", 0),
        ("stranger", "which gravel fills those raised cellar beds", 0),
    ] {
        let printed = asked(key, term)?;
        assert_eq!(
            printed.matches(older).count(),
            told,
            "{key}, {term}: {printed}"
        );
    }
    Ok(())
}

/// The build's `notes.toml` holds T-0008 as a task whose texts stay with its members: recall finds its rows and threads
/// for them alone. Break: read every task's files for any caller.
#[test]
fn recall_leaves_out_a_task_that_stays_with_its_members() -> Outcome {
    let desk = Desk::open();
    let manager = session("local_manager");
    desk.folder.create_up_to("T-0008", "Sealed", &manager);
    let task = desk.folder.root().join("T-0008");
    fs::write(
        task.join("plan.md"),
        "- The cellar key hangs behind the clock.\n",
    )?;
    fs::create_dir_all(task.join("threads"))?;
    let thread = format!("{OWNER} (2026-11-20): \"move the cellar key\"\n");
    fs::write(task.join("threads").join("pr-9.md"), thread)?;
    let asked = |key: &str| {
        let recall = RecallArgs {
            terms: vec!["where is the cellar key".to_owned()],
            all: true,
            limit: 5,
            topics: false,
            repo: None,
        };
        desk.by(key, |office| recall.run(office, &desk.mail))
    };
    let member = asked("manager")?;
    assert_eq!(member.matches("T-0008 ").count(), 2, "{member}");
    let other = asked("developer")?;
    assert!(!other.contains("cellar"), "{other}");
    Ok(())
}

/// The command prints the decision a bare id names first, from the store's ledger, before a record that cites it.
#[test]
fn recall_prints_a_bare_ids_decision_first() -> Outcome {
    let desk = Desk::open();
    desk.add("manager", decision("keep the old helpers"))?;
    fs::write(
        &desk.decisions_md,
        format!(
            "# Company decisions\n\n- **D-122 The tea break** ({OWNER}, 2026-11-01): \"P-0001 holds, no second kettle\".\n"
        ),
    )?;
    let printed = desk.recall(&["P-0001"], false)?;
    assert_eq!(
        printed,
        format!(
            "{}\nP-0001 2026-11-26 - \"keep the old helpers\" — settles: s (chat:1) [the company]\n\
             D-122 The tea break (docs/decisions.md) [exact phrase]\n    :3 - **D-122 The tea break** ({OWNER}, 2026-11-01): \
             \"P-0001 holds, no second kettle\".\n",
            *decisions::WORDS_DECIDE
        )
    );
    Ok(())
}

/// `co recall` prints the decision of the caller's own open task before one that matches as well for the whole company,
/// and to a caller on no task the company's first. Break: hand recall no task of the caller's.
#[test]
fn recall_prints_the_decision_of_the_callers_task_first() -> Outcome {
    let desk = Desk::open();
    let store = desk.folder.store();
    let whole_task = Level::Task {
        task: desk.task.parse()?,
        rows: Vec::new(),
    };
    let levels = [
        (whole_task, Ends::Task, "mondays"),
        ("company".parse()?, Ends::Replaced, "tuesdays"),
    ];
    for (level, ends, words) in levels {
        let draft = Draft {
            said: "2026-11-26".parse()?,
            words: words.to_owned(),
            settles: "when may we restart".to_owned(),
            task: None,
            source: "chat:1".parse()?,
            supersedes: None,
            owes_word: false,
            reach: Some(Reach::of(level, ends)?),
            word: None,
            message: None,
            question: None,
            keeps: None,
            wanted: None,
        };
        let draft = draft.checked(&desk.config.approvals, store)?;
        let (_, line) = Ledger::of(store)?.add(draft, NOW.parse()?)?;
        store.write(|write| write.add_rows(slice::from_ref(&line), "decision"))?;
    }
    let first = |key: &str| -> Result<String, Refusal> {
        let recall = RecallArgs {
            terms: vec!["restart".to_owned()],
            all: false,
            limit: 1,
            topics: false,
            repo: None,
        };
        desk.by(key, |office| recall.run(office, &desk.mail))
    };
    assert!(first("developer")?.contains(&format!(
        "mondays\" — settles: when may we restart (chat:1) [{} whole task]",
        desk.task
    )));
    assert!(
        first("stranger")?
            .contains("tuesdays\" — settles: when may we restart (chat:1) [the company]")
    );
    Ok(())
}

/// `recall --all` finds the owner's words a member relayed wherever the mail is: a quote the caller sent through the
/// daemon, and one in Python's log, which the daemon also imported and which prints once. A search that matched nothing
/// says it covered only the caller's own mail; one without `--all` asks the daemon nothing.
///
/// Break: read Python's log alone, and the quote the caller sent since is not found.
#[test]
fn recall_all_reads_the_callers_mail_and_pythons_log() -> Outcome {
    let mut desk = Desk::open();
    let logged = Logged {
        v: 1,
        kind: "sent",
        id: "M-79100",
        sender: "local_manager",
        name: "manager",
        address: "dev-1",
        text: &format!("{OWNER} (2026-12-17): \"guests stay without tickets\""),
    };
    let log = desk.folder.root().join("messages");
    fs::create_dir_all(&log)?;
    fs::write(
        log.join("events.jsonl"),
        format!("{}\n", serde_json::to_string(&logged)?),
    )?;
    let sent = format!("{OWNER} (2026-12-18): \"merge the board after Recall\"");
    desk.mail.held = vec![
        mail(logged.id, logged.name, logged.address, logged.text)?,
        mail("M-200100", "manager", "dev-10", &sent)?,
    ];
    let found = desk.recall(&["board after Recall"], true)?;
    assert!(
        found.starts_with("manager to dev-10 (message M-200100) [exact phrase]\n"),
        "{found}"
    );
    let found = desk.recall(&["without tickets"], true)?;
    assert!(
        found.starts_with("manager to dev-1 (message M-79100) [exact phrase]\n"),
        "{found}"
    );
    assert_eq!(found.matches("(message M-79100)").count(), 1, "{found}");
    assert_eq!(
        desk.recall(&["nothing like this"], true)?,
        format!(
            "none: no record of {OWNER}'s words matches\nmessages: only those to or from you were searched\n{NONE_FITS}"
        )
    );
    assert_eq!(
        *desk.mail.asked.borrow(),
        [InboxAsk {
            all: true,
            after: None
        }; 3]
    );
    assert_eq!(
        desk.recall(&["nothing like this"], false)?,
        format!("none: no record of {OWNER}'s words matches\n{NONE_FITS}")
    );
    assert_eq!(desk.mail.asked.borrow().len(), 3);
    Ok(())
}

/// A message from a chat quotes nobody: a line of it in the form of the owner's words is found neither in the log nor in
/// the caller's mail, and the same line from a member is.
///
/// Break: read the chat's messages with the rest, in the log or in the mail.
#[test]
fn a_message_from_the_chat_is_never_read_as_the_owners_words() -> Outcome {
    let mut desk = Desk::open();
    let quote = |what: &str| {
        format!("Ada gives a task:\n> {OWNER}, 2026-12-18: \"open the cellar {what}\"")
    };
    let logged = |id, sender, name, text| Logged {
        v: 1,
        kind: "sent",
        id,
        sender,
        name,
        address: "manager",
        text,
    };
    let (typed, relayed) = (quote("at night"), quote("at noon"));
    let log = desk.folder.root().join("messages");
    fs::create_dir_all(&log)?;
    fs::write(
        log.join("events.jsonl"),
        format!(
            "{}\n{}\n",
            serde_json::to_string(&logged("M-200100", "S-0007", "chat", &typed))?,
            serde_json::to_string(&logged("M-200101", "local_lead", "lead-1", &relayed))?,
        ),
    )?;
    let mut chat = mail("M-200102", "chat", "manager", &quote("at dawn"))?;
    chat.message.envelope.sender = "S-0008".parse()?;
    let member = mail("M-200103", "lead-1", "manager", &quote("at dusk"))?;
    desk.mail.held = vec![chat, member];
    let found = desk.recall(&["open the cellar"], true)?;
    for (id, held) in [
        ("M-200100", false),
        ("M-200101", true),
        ("M-200102", false),
        ("M-200103", true),
    ] {
        assert_eq!(found.contains(id), held, "{id}: {found}");
    }
    Ok(())
}

/// test_needs_prints_json_for_the_pane_and_a_summary_for_a_chat, the merge owner from the build's merge table: the owner
/// merges the deployment PR at its merge turn, the company PR 9, whose path of the owner's the auditor cleared, only
/// once its task asks them. Breaks: judge without the checks an approve says; judge without the tasks that link it.
#[test]
fn needs_prints_json_for_the_pane_and_a_summary_for_a_chat() -> Outcome {
    let mut desk = Desk::open();
    desk.to_merge(URL)?;
    desk.to_merge(INFRA)?;
    let cleared = Verdict {
        checks: vec!["not-critical".into()],
        ..verdict_of("security-auditor", Decision::Approve)
    };
    desk.write("security-auditor", cleared, Some("verdict"))?;
    for (url, path) in [(URL, "build/routing.toml"), (INFRA, "terraform/shop.tf")] {
        desk.github
            .files
            .insert(url.to_owned(), vec![path.to_owned()]);
    }
    desk.github.found.insert(
        (SearchKind::Prs, format!("--author={APP_LOGIN}")),
        vec![hit(URL, &[])?, hit(INFRA, &[])?],
    );
    desk.github.found.insert(
        (SearchKind::Issues, format!("--label={BLOCKING_LABEL}")),
        vec![hit(BLOCKING_P0, &[&BLOCKING_LABEL, "P0"])?],
    );
    let reminder = RemindCommand::Add(RemindAdd {
        due: day("2026-10-07"),
        text: "Decide who opens the shop on Monday".into(),
        link: None,
        row: None,
    });
    desk.remind("manager", reminder)?;

    let board: Board = serde_json::from_str(&desk.needs(true)?)?;
    assert_eq!(board.v, 1);
    assert_eq!(board.waits, None, "the daemon does not answer");
    assert_eq!(
        board
            .merge
            .iter()
            .map(|row| row.url.as_str())
            .collect::<Vec<_>>(),
        [INFRA]
    );
    assert_eq!(board.blocking[0].labels, [&*BLOCKING_LABEL, "P0"]);
    assert_eq!(board.blocking[0].url, BLOCKING_P0);
    assert_eq!(
        board.reminders[0].text,
        "Decide who opens the shop on Monday"
    );

    let text = desk.needs(false)?;
    assert!(
        text.starts_with(
            "Waits now: not read, the co daemon did not give it\nNeeds you: 1 to merge · 1 blocking · 1 reminder · 0 \
             gripes · 0 questions · 0 to review · 0 to answer · 0 approved · 0 stale\n"
        ),
        "{text}"
    );
    assert!(
        text.contains(&format!("  {BLOCKING_P0}  P0  title of infra")),
        "{text}"
    );
    assert!(
        text.contains("  R-0001  2026-10-07  Decide who opens the shop on Monday"),
        "{text}"
    );

    let asks = MergesWithoutOwner {
        on: false,
        decision: None,
        word: None,
    };
    desk.write("developer", asks, None)?;
    let board: Board = serde_json::from_str(&desk.needs(true)?)?;
    let merge: BTreeSet<&str> = board.merge.iter().map(|row| row.url.as_str()).collect();
    assert_eq!(merge, [INFRA, URL].into());
    Ok(())
}

/// Break: read the list after the board's text, and what waits now stands below the old questions.
#[test]
fn needs_opens_with_the_owner_s_list() -> Outcome {
    let mut desk = Desk::open();
    let item = Item {
        n: 3,
        what: "Merge the menu.".to_owned(),
        recommend: "yes".parse()?,
        link: Some(Link::PullRequest(URL.parse()?)),
        since: NOW.parse()?,
        details: None,
        button: None,
        until: None,
        question: None,
    };
    desk.mail.listed = Some(vec![item.clone()]);

    let board: Board = serde_json::from_str(&desk.needs(true)?)?;
    assert_eq!(board.waits, Some(vec![item]));
    let text = desk.needs(false)?;
    let opens = format!(
        "Waits now\n3. Merge the menu. Recommended: yes. {URL} Since {NOW}.\nNeeds you: "
    );
    assert!(text.starts_with(&opens), "{text}");

    desk.mail.listed = Some(Vec::new());
    assert!(
        desk.needs(false)?.starts_with("Needs you: "),
        "an empty list takes no line"
    );
    Ok(())
}

/// The command, by its route. Breaks: give a caller who is no member the owner's list, or the text of a closed task's
/// blocker; or keep either from who may read it.
#[test]
fn needs_tells_its_caller_what_that_one_may_read() -> Outcome {
    let desk = Desk::open();
    let manager = session("local_manager");
    desk.folder.create_up_to("T-0008", "Sealed", &manager);
    let blocker = Blocker {
        id: "B1".to_owned(),
        role: "manager".to_owned(),
        what: "the cellar key".to_owned(),
        to: OWNER_WORD.to_owned(),
        options: vec!["the cellar lock".to_owned()],
        recommend: "the cellar door".to_owned(),
        details: None,
    };
    desk.folder
        .append("T-0008", &manager, blocker.into(), None)?;
    let messages = tempfile::tempdir()?;
    let history = History {
        tasks: "9a8b7c".into(),
        log: Vec::new(),
    };
    let mailroom =
        Mailroom::start(&messages.path().join("messages"), &history, NOW.parse()?)?;
    let room = Arc::new(Room::of(mailroom));
    let read = |key| -> Result<(bool, bool), Box<dyn Error>> {
        let daemon = NeedsDaemon(TellsNeeds {
            kept: desk.kept_needs()?,
            room: Arc::clone(&room),
            identify: Arc::new(Known(key)),
        });
        let text = NeedsArgs { json: false }.run(&daemon)?;
        assert!(text.contains("B1"), "{text}");
        Ok((
            !text.starts_with("Waits now: not read"),
            text.contains("cellar"),
        ))
    };
    assert_eq!(read(Some("manager"))?, (true, true));
    assert_eq!(read(Some("developer"))?, (true, false));
    assert_eq!(read(None)?, (false, false));
    Ok(())
}

/// The note `text` for `roles`, which a call that holds `word` brings.
fn note(text: &str, word: &str, roles: &[&str]) -> Form {
    Form {
        text: text.parse().expect("a note's text"),
        needed: Needed::Event(Event {
            on: On::Call,
            has: vec![vec![word.to_owned()].try_into().expect("a word")],
            lacks: Vec::new(),
            command: Vec::new(),
            seen: Shown::Unshown {
                why: "made here".to_owned(),
            },
        }),
        program: None,
        without: Without::Unshown {
            why: "made here".to_owned(),
        },
        source: Source::Ruling {
            id: "D-004".to_owned(),
        },
        touches: Vec::new(),
        roles: roles.iter().map(|&role| role.to_owned()).collect(),
        repositories: Vec::new(),
        learned_in: None,
    }
}

/// A note on `text` that rests on `source`.
fn resting(text: &str, source: Source) -> Form {
    Form {
        source,
        ..note(text, "df", &["developer"])
    }
}

/// A source no decision is.
fn flow() -> Source {
    Source::File {
        repository: "ada/company".parse().expect("a repo"),
        path: "docs/flow.md".into(),
        quote: "a hold".into(),
    }
}

impl Desk {
    /// `form` written into the notes log and let in by a reader.
    fn shown(&self, form: Form) -> Result<NoteId, Box<dyn Error>> {
        self.shown_by("developer", form)
    }

    /// The same of one that `by` wrote.
    fn shown_by(&self, by: &str, form: Form) -> Result<NoteId, Box<dyn Error>> {
        let now: At = NOW.parse()?;
        let checked = form.checked(&self.config.approvals)?;
        let (added, first) =
            Notes::of(self.folder.store())?.add(checked, by, None, now)?;
        let id = added.note.id;
        self.folder
            .store()
            .write(|write| write.add_rows(slice::from_ref(&first), "note"))?;
        let (_, second) = Notes::of(self.folder.store())?.move_to(
            id,
            Moving {
                to: Move::Live {
                    topic: None,
                    found: None,
                    text: None,
                },
                because: "it holds",
            },
            Signature {
                by: "reader",
                at: now,
            },
            &self.config.approvals,
        )?;
        self.folder
            .store()
            .write(|write| write.add_rows(slice::from_ref(&second), "note"))?;
        Ok(id)
    }

    /// Where `id` stands, and why it was moved there.
    fn stands(&self, id: NoteId) -> Result<(String, String), Box<dyn Error>> {
        let notes = Notes::of(self.folder.store())?;
        let standing = notes.note(id)?;
        let because = standing.moved.as_ref().map(|moved| moved.because.clone());
        Ok((standing.state.to_string(), because.unwrap_or_default()))
    }
}

/// A decision that replaces another sends the shown notes resting on the old one to their reader, and names the others
/// that share its words. Breaks: move nothing, and N-0001 is shown on; name a note that went back, and it prints twice; or
/// name the judge's, which this write ended.
#[test]
fn a_replacing_decision_brings_its_notes_back_and_names_the_nearest() -> Outcome {
    let desk = Desk::open();
    desk.add("manager", decision("release on Fridays"))?;
    let back = desk.shown(resting(
        "Release on Fridays.",
        Source::Decision {
            id: "P-0001".parse()?,
        },
    ))?;
    let near = desk.shown(resting("A release waits for its checks.", flow()))?;
    let far = desk.shown(resting("Quote zsh globs.", flow()))?;
    let id = "P-0001".parse()?;
    let of_judge = resting("Release any day but Friday.", Source::Decision { id });
    desk.shown_by(JUDGE, of_judge)?;
    let printed = desk.add(
        "manager",
        DecisionAdd {
            replaces: Some("P-0001".parse()?),
            ..decision("release any day")
        },
    )?;
    let lines: Vec<&str> = printed
        .lines()
        .skip_while(|line| !line.starts_with("N-"))
        .collect();
    assert_eq!(
        lines,
        [
            "N-0001 rested on what this replaces: its reader judges it again",
            "Notes nearest to it. Does each still hold? If not: co note recheck N-… or co note end N-…, with --because.",
            "N-0002 A release waits for its checks.",
        ]
    );
    assert_eq!(
        desk.stands(back)?,
        ("waiting".into(), "P-0002 replaces P-0001".into())
    );
    for id in [near, far] {
        assert_eq!(desk.stands(id)?.0, "live");
    }
    Ok(())
}

/// A note that the judge made of a decision ends with the words it was made of: as another replaces that one, as it is sorted
/// anew, or as one is ended by hand, over already or not. Breaks: leave it live in one of them; send it to the reader, who would be paid
/// for a note that is over; or leave one whose decision was over as it was judged.
#[test]
fn what_ends_a_decision_ends_the_judges_note_of_it() -> Outcome {
    let desk = Desk::open();
    let judged = |id: &str| -> Result<NoteId, Box<dyn Error>> {
        let id = id.parse()?;
        let form = resting("Release on Fridays.", Source::Decision { id });
        let form = form.checked(&desk.config.approvals)?;
        let store = desk.folder.store();
        let (added, line) = Notes::of(store)?.add(form, JUDGE, None, NOW.parse()?)?;
        store.write(|write| write.add_rows(slice::from_ref(&line), "note"))?;
        Ok(added.note.id)
    };
    for ends in ["replaced", "replaced", "replaced", "used"] {
        let reach = reach("company", None, ends);
        desk.add(
            "manager",
            DecisionAdd {
                reach,
                ..decision("release on Fridays")
            },
        )?;
    }
    let notes = ["P-0001", "P-0002", "P-0003", "P-0004"].map(judged);
    let [replaced, sorted, ended, used] = notes;
    let (replaced, sorted, ended, used) = (replaced?, sorted?, ended?, used?);
    let replaces = Some("P-0001".parse()?);
    desk.add(
        "manager",
        DecisionAdd {
            replaces,
            ..decision("release any day")
        },
    )?;
    let sort = DecisionSort {
        id: Some("P-0002".parse()?),
        reach: reach("company", None, "replaced"),
        settles: Some("release on Mondays".to_owned()),
        file: None,
    };
    desk.by("manager", |pen| sort.run(pen))?;
    for id in ["P-0003", "P-0004"] {
        let end = DecisionEnd {
            id: id.parse()?,
            why: "the releases stopped".to_owned(),
        };
        desk.by("manager", |pen| end.run(pen))?;
    }
    for (note, why) in [
        (replaced, "P-0005 replaces P-0001"),
        (sorted, "P-0002 was sorted anew"),
        (ended, "P-0003 is over: the releases stopped"),
        (used, "P-0004 is over: the releases stopped"),
    ] {
        assert_eq!(desk.stands(note)?, ("over: overturned".into(), why.into()));
    }
    Ok(())
}

/// Break: read the notes log whole as a decision is added, replaced, sorted or ended, and one damaged line keeps the owner's word
/// out of the ledger.
#[test]
fn a_damaged_notes_log_keeps_no_decision_out() -> Outcome {
    let desk = Desk::open();
    desk.add("manager", decision("before"))?;
    desk.shown(resting(
        "Release on Fridays.",
        Source::Decision {
            id: "P-0001".parse()?,
        },
    ))?;
    desk.folder.store().write(|write| {
        write.add_lines(notes::Line::FOLDER, &["{torn".to_owned()], "note")
    })?;
    let replaces = Some("P-0001".parse()?);
    desk.add(
        "manager",
        DecisionAdd {
            replaces,
            ..decision("w")
        },
    )?;
    let sort = DecisionSort {
        id: Some("P-0002".parse()?),
        reach: reach("company", None, "replaced"),
        settles: Some("said better".to_owned()),
        file: None,
    };
    desk.by("manager", |pen| sort.run(pen))?;
    let end = DecisionEnd {
        id: "P-0002".parse()?,
        why: "it fell away".to_owned(),
    };
    desk.by("manager", |pen| end.run(pen))?;
    assert_eq!(desk.log("decisions")?.lines().count(), 4);
    Ok(())
}

/// The place of an event is asked for only where one is given.
fn unasked(_: &Event) -> Result<Told, Refusal> {
    Err(Refusal::new("nobody looks for an event here"))
}

/// Breaks: record an event without `--save`, or without a word of where it would have come; or take a reason for one.
#[test]
fn a_note_is_given_the_event_that_brings_it() -> Outcome {
    let desk = Desk::open();
    let bare = |text: &str, question: &str| Form {
        needed: Needed::Topic(Topic {
            topic: "habits".to_owned(),
            question: question.to_owned(),
        }),
        ..resting(text, flow())
    };
    let glob = desk.shown(bare("Quote zsh globs.", "Why is a glob refused?"))?;
    let tone = desk.shown(bare("Keep the owner's tense.", "How close do I stay?"))?;
    let give = |id: Option<NoteId>, body: &str, save: bool| {
        let file = desk.folder.root().join("moment.txt");
        fs::write(&file, body).expect("the lines");
        let command = NoteCommand::Moment(NoteMomentArgs {
            id,
            body_file: id.map(|_| BodyFile::Path(file)),
            save,
        });
        let projects = desk.folder.root().join("transcripts");
        fs::create_dir_all(&projects).expect("a folder");
        let transcripts = Transcripts {
            projects,
            stored: PathBuf::new(),
            members: BTreeSet::new(),
        };
        let closed = Build::compiled().closed_tasks().expect("the closed tasks");
        let screen = Screen {
            approvals: &desk.config.approvals,
            closed: &closed,
        };
        let told = |event: &Event| Told::of(event, &transcripts, &screen);
        desk.by("developer", |office| command.run(office, told))
    };
    assert_eq!(
        give(None, "", false)?,
        "N-0001 Quote zsh globs.\nN-0002 Keep the owner's tense.\n"
    );
    let event = "on: answer\nhas: no matches found";
    let places = "In the last days it would have come at 0 of 0 calls, in 0 sessions.\n";
    let looked = give(Some(glob), event, false)?;
    assert!(
        looked.starts_with(&format!("{places}Did these need N-0001?")),
        "{looked}"
    );
    assert_eq!(
        Notes::of(desk.folder.store())?.shown().count(),
        0,
        "nothing is kept"
    );
    assert_eq!(
        give(Some(glob), event, true)?,
        format!("{places}N-0001 comes by itself at its answer\n")
    );
    let kept = give(Some(tone), "on: call\nhas: T-0008", true)
        .expect_err("a closed task")
        .to_string();
    assert!(kept.contains("stay with its members"), "{kept}");
    let why = "unseen: it is a judgement while one writes";
    let refused = give(Some(tone), why, true)
        .expect_err("no event")
        .to_string();
    assert!(
        refused.contains("none of answer, written, created and call"),
        "{refused}"
    );
    assert!(
        !refused.contains("`when`"),
        "no such line is read: {refused}"
    );
    assert_eq!(give(None, "", false)?, "N-0002 Keep the owner's tense.\n");
    let wrong = give(Some(tone), "on: answer", true)
        .expect_err("no words")
        .to_string();
    assert!(
        wrong.contains("an event needs the words that stand in it"),
        "{wrong}"
    );
    Ok(())
}

/// Break: move the note in co's name, or leave the reason out.
#[test]
fn a_member_sends_a_note_back_or_ends_it() -> Outcome {
    let desk = Desk::open();
    let id = desk.shown(resting("Quote zsh globs.", flow()))?;
    let recheck = NoteCommand::Recheck(NoteRecheck {
        id,
        because: "bash now".into(),
    });
    assert_eq!(
        desk.by("developer", |office| recheck.run(office, unasked))?,
        "N-0001 is waiting\n"
    );
    assert_eq!(desk.stands(id)?.1, "bash now");
    let end = |why| {
        NoteCommand::End(NoteEnd {
            id,
            why,
            because: "shown 9 times, never used".into(),
        })
    };
    assert_eq!(
        desk.by("developer", |office| end(Over::Unhelpful)
            .run(office, unasked))?,
        "N-0001 is over: unhelpful\n"
    );
    let again = desk.by("developer", |office| end(Over::Wrong).run(office, unasked));
    assert!(again.is_err(), "{again:?}");
    Ok(())
}

/// Each live note that fits a question answers whoever asks by its first sentence, behind the owner's decisions, also one
/// that no event brings; its id prints it whole, and nothing else. Its topic stands in the list of its roles' members
/// alone; one that waits answers nobody. Breaks: look at the asker's roles, print a note first, print each whole, or leave
/// out the notes past the limit of the records.
#[test]
fn recall_answers_everybody_from_the_live_notes() -> Outcome {
    let desk = Desk::open();
    let now: At = NOW.parse()?;
    let first = "Clean the build output of a clone nobody builds in.";
    let disk =
        "Clean the build output of a clone nobody builds in. Ask its owner before.";
    let topic = |topic: &str, question: &str| {
        Some(Topic {
            topic: topic.to_owned(),
            question: question.to_owned(),
        })
    };
    let parsers = Form {
        learned_in: Some("acme-labs/parser".to_owned()),
        ..note("The parser's disk holds its database.", "df", &["manager"])
    };
    let forms = [
        (
            note(disk, "df", &["manager"]),
            topic("disk", "What do I clean when the disk is full?"),
            true,
        ),
        (
            Form {
                needed: Needed::Topic(Topic {
                    topic: "builds".to_owned(),
                    question: "Why does no build start?".to_owned(),
                }),
                ..note("A full disk stops every build.", "df", &[])
            },
            None,
            true,
        ),
        (
            note("The lane's lock lives on the disk.", "df", &["developer"]),
            topic("lane", "Where is the lock?"),
            true,
        ),
        (note("The disk is new.", "df", &[]), None, false),
        (parsers, topic("parser", "Where is its database?"), true),
    ];
    desk.folder.store().write(|write| {
        for (form, found, live) in forms.clone() {
            let known = Notes::of(write)?;
            let (standing, line) =
                known.add(form.checked(&desk.config.approvals)?, "dev-1", None, now)?;
            write.add_rows(&[line], "note")?;
            if live {
                let known = Notes::of(write)?;
                let (_, line) = known.move_to(
                    standing.note.id,
                    Moving {
                        to: Move::Live {
                            topic: None,
                            found,
                            text: None,
                        },
                        because: "read",
                    },
                    Signature {
                        by: "reader-1",
                        at: now,
                    },
                    &desk.config.approvals,
                )?;
                write.add_rows(&[line], "note")?;
            }
        }
        Ok::<_, Refusal>(())
    })?;
    let printed = desk.recall(&["what may I clean, the disk is full"], false)?;
    let notes = format!(
        "{NOTES}\nN-0001 {first}\nN-0002 A full disk stops every build.\n{NONE_FITS}"
    );
    assert_eq!(printed, notes, "only notes fit");
    desk.add("manager", decision("clean the disk once it is full"))?;
    let printed = desk.recall(&["what may I clean, the disk is full"], false)?;
    let decisions = printed.strip_suffix(&format!("\n{notes}"));
    assert!(
        decisions.is_some_and(|text| text.contains("clean the disk once it is full")),
        "{printed}"
    );
    let whole = format!(
        "N-0001 (manager) {disk}\n  source: D-004, docs/decisions.md\n\n{WRONG}\n"
    );
    assert_eq!(desk.recall(&["N-0001"], false)?, whole);
    // Another live note speaks of it.
    desk.folder.store().write(|write| {
        let known = Notes::of(write)?;
        let speaks = note("N-0001 holds on the spare disk too.", "df", &[]);
        let speaks = speaks.checked(&desk.config.approvals)?;
        let (standing, line) = known.add(speaks, "dev-1", None, now)?;
        write.add_rows(&[line], "note")?;
        let live = Moving {
            to: Move::Live {
                topic: None,
                found: None,
                text: None,
            },
            because: "read",
        };
        let by = Signature {
            by: "reader-1",
            at: now,
        };
        let known = Notes::of(write)?;
        let approvals = &desk.config.approvals;
        let (_, line) = known.move_to(standing.note.id, live, by, approvals)?;
        write.add_rows(&[line], "note")?;
        Ok::<_, Refusal>(())
    })?;
    assert_eq!(desk.recall(&["N-0001"], false)?, whole);
    let fewest = RecallArgs {
        terms: vec!["what may I clean, the disk is full".to_owned()],
        all: false,
        limit: 1,
        topics: false,
        repo: None,
    };
    let printed = desk.by("manager", |office| fewest.run(office, &desk.mail))?;
    assert!(printed.ends_with(&notes), "{printed}");
    assert!(
        desk.topics("manager")?
            .ends_with("They are about:\n\nbuilds, disk, parser\n")
    );
    assert!(
        desk.topics("developer")?
            .ends_with("They are about:\n\nbuilds, lane\n")
    );
    let about = RecallArgs {
        terms: vec!["disk".to_owned()],
        all: false,
        limit: 5,
        topics: false,
        repo: Some("acme-labs/parser".parse()?),
    };
    let printed = desk.by("manager", |office| about.run(office, &desk.mail))?;
    let kept = format!("{NOTES}\nN-0005 The parser's disk holds its database.\n");
    assert!(printed.contains(&kept), "{printed}");
    let resting = desk.recall(&["D-004"], false)?;
    assert!(
        resting.contains(&format!("{NOTES}\nN-0001 {first}\n")),
        "{resting}"
    );
    let lock = desk.recall(&["where does the lock of the lane live"], false)?;
    assert!(
        lock.contains(&format!(
            "{NOTES}\nN-0003 The lane's lock lives on the disk.\n"
        )),
        "{lock}"
    );
    let again = "No note shares two words with this. Ask it in other words, or see `co recall --topics`.";
    for (unknown, said) in [
        ("kubernetes", format!("{again}\n{NONE_FITS}")),
        ("P-0002", "No note names it.\n".to_owned()),
    ] {
        let printed = desk.recall(&[unknown], false)?;
        assert!(!printed.contains(WRONG), "{printed}");
        assert!(printed.ends_with(&format!("\n\n{said}")), "{printed}");
    }
    Ok(())
}

/// A decision that reaches a closed task alone prints for its members only, from recall, `co decision show` and
/// `co decision list`; one the task records for the whole company prints for everybody. Break: leave the caller out of
/// one of the three.
#[test]
fn a_closed_tasks_decisions_stay_with_its_members() -> Outcome {
    let desk = Desk::open();
    let manager = session("local_manager");
    desk.folder.create_up_to("T-0008", "Sealed", &manager);
    let task: TaskId = "T-0008".parse()?;
    let settled = |words: &str, settles: &str, reach: ReachFlags| DecisionAdd {
        task: Some(task.clone()),
        settles: Some(settles.to_owned()),
        reach,
        ..decision(words)
    };
    let kept = settled(
        "behind the clock",
        "the cellar key",
        reach("task", Some("all"), "task"),
    );
    desk.add("manager", kept)?;
    let wide = settled(
        "lock it",
        "the cellar door",
        reach("company", None, "replaced"),
    );
    desk.add("manager", wide)?;

    let recalled = |key: &str| {
        let recall = RecallArgs {
            terms: vec!["cellar".to_owned()],
            all: false,
            limit: 5,
            topics: false,
            repo: None,
        };
        desk.by(key, |office| recall.run(office, &desk.mail))
    };
    let shown = |key: &str, id: &str| {
        let show = DecisionShow {
            said: false,
            id: id.parse().expect("an id"),
        };
        desk.by(key, |office| {
            show.run(office, Err(Refusal::new("no daemon")))
        })
    };
    let listed = |key: &str| {
        let list = DecisionList {
            task: Some(task.clone()),
            row: None,
            level: None,
        };
        desk.by(key, |office| list.run(office))
    };
    for printed in [
        recalled("manager")?,
        shown("manager", "P-0001")?,
        listed("manager")?,
    ] {
        assert!(printed.contains("the cellar key"), "{printed}");
    }
    let other = recalled("developer")?;
    assert!(
        other.contains("the cellar door") && !other.contains("cellar key"),
        "{other}"
    );
    let refused =
        |printed: Result<String, Refusal>| printed.map_err(|refusal| refusal.to_string());
    let stays = |what: &str| Err(format!("{what} stays with the members of T-0008"));
    assert_eq!(refused(shown("developer", "P-0001")), stays("P-0001"));
    assert_eq!(refused(listed("developer")), stays("what is decided"));
    assert!(shown("developer", "P-0002")?.contains("lock it"));
    Ok(())
}

/// The plan of the decision tests: two open rows with an owner each, and one that is done.
const ROWS: &str = "# Plan\n\n| part | owner | repo and files | state |\n|---|---|---|---|\n\
    | **A.** the board | dry-developer | acme/widgets | open |\n\
    | **B.** the docs | dry-architect | acme/widgets | open |\n\
    | **C.** the tag | dry-peer | acme/widgets | done |\n";

/// While an answer is missing nothing is recorded, and one answer holds every question, the decisions nearest to the new
/// one and the call to send again. Break: record it unsorted, or leave the given answers out of the call.
#[test]
fn a_decision_that_lacks_an_answer_is_asked_for_all_of_them_at_once() -> Outcome {
    let desk = Desk::open();
    fs::write(desk.folder.root().join(&desk.task).join("plan.md"), ROWS)?;
    desk.add(
        "manager",
        DecisionAdd {
            settles: Some("the board ships on Friday".into()),
            reach: reach(&desk.task, Some("A"), "rows"),
            ..decision("ship it on Friday")
        },
    )?;
    let asked = desk.add(
        "manager",
        DecisionAdd {
            settles: Some("the board's colour is blue".into()),
            task: Some(desk.task.parse()?),
            reach: ReachFlags {
                whom: Some("task".parse()?),
                ..ReachFlags::default()
            },
            replaces: None,
            ..decision("it's blue")
        },
    );
    let asked = asked.expect_err("two answers are missing").to_string();
    for flag in ["--for ", "--rows ", "--ends ", "--replaces "] {
        assert!(asked.contains(&format!("\n{flag}")), "{asked}");
    }
    assert!(
        asked.contains("\n- P-0001 2026-11-26: the board ships on Friday"),
        "{asked}"
    );
    assert!(!asked.contains("ship it on Friday"), "{asked}");
    let call = format!(
        "\nbin/co decision add --said 2026-11-26 --source chat:1 --settles \"the board's colour is blue\" \
         --task {} --words \"it's blue\" --for task --rows '…' --ends '…' --replaces '…'",
        desk.task
    );
    assert!(asked.contains(&call), "{asked}");
    assert_eq!(desk.log("decisions")?.lines().count(), 1);
    Ok(())
}

/// Whether the owner's words settle something is said by who records them. Breaks: record without that answer, or ask without
/// naming how words that only ask are put down; or take a decision for a question by its wording.
#[test]
fn whoever_records_a_decision_says_that_it_settles_something() -> Outcome {
    let desk = Desk::open();
    let unsaid = DecisionAdd {
        settles: None,
        ..decision("w")
    };
    let asked = desk
        .add("manager", unsaid)
        .expect_err("a question")
        .to_string();
    assert!(asked.starts_with("Nothing is recorded yet."), "{asked}");
    assert!(asked.contains("\n--settles "), "{asked}");
    assert!(asked.contains("--because question"), "{asked}");
    assert!(asked.contains(" --settles '…' "), "{asked}");
    assert_eq!(desk.log("decisions")?, "");
    for settles in [
        "Which train stops at the lake is the driver's to say",
        "May brings the bicycles back",
        "Is the board late? Then it ships on Friday",
    ] {
        let add = DecisionAdd {
            settles: Some(settles.into()),
            ..decision("w")
        };
        desk.add("manager", add)?;
    }
    assert_eq!(desk.log("decisions")?.lines().count(), 3);
    Ok(())
}

/// A decision that replaces another tells the owners of the open rows the old one held for that it is over, where the new
/// one holds for no row of theirs; the others read the new one among their new decisions. It rings nobody. Breaks: tell
/// every owner under the old one, and who the new one holds for hears it twice; tell none, and who still works by the old
/// rule never hears; send it as a prompt; look at the old one's task alone, and who the new one holds for by another task
/// hears that it holds for others; tell the manager who records it; or write to a lead at their own row, which `co` refuses.
#[test]
fn a_replacing_decision_tells_whom_it_no_longer_holds_for_and_rings_nobody() -> Outcome {
    let desk = Desk::open();
    let manager = session("local_manager");
    let on = |role: &str| Assigned {
        role: role.to_owned(),
        member: format!("local_{role}"),
        name: format!("dry-{role}"),
        repo: None,
        reviews: String::new(),
    };
    desk.folder
        .append(&desk.task, &manager, on("manager").into(), None)?;
    let rows = format!(
        "{ROWS}| **D.** the key | dry-manager | acme/widgets | open |\n| **E.** the bell | dry-team-lead | acme/widgets | open |\n"
    );
    fs::write(desk.folder.root().join(&desk.task).join("plan.md"), rows)?;
    let garden = desk.folder.create("The garden", &manager).id;
    let repos = ReposAdded {
        repos: vec!["acme/garden".to_owned()],
    };
    for body in [on("developer").into(), repos.into()] {
        desk.folder.append(&garden, &manager, body, None)?;
    }
    fs::write(desk.folder.root().join(&garden).join("plan.md"), ROWS)?;
    let its_repo = || reach("acme/garden", None, "replaced");
    let company = || reach("company", None, "replaced");
    let task = |rows| reach(&desk.task, Some(rows), "task");
    let other = || reach("acme/other", None, "replaced");
    let [a, b] = ["A", "B"].map(|row| format!("{}/{row}", desk.task));
    let lead = "local_team-lead";
    let cases = [
        (task("A"), company(), vec![]),
        (task("A"), task("all"), vec![]),
        (task("A"), task("A"), vec![]),
        (task("A"), task("B"), vec![a.as_str()]),
        (task("all"), task("A"), vec![b.as_str(), lead]),
        (task("all"), other(), vec![a.as_str(), b.as_str(), lead]),
        (task("E"), task("A"), vec![lead]),
        (task("A"), reach(&garden, Some("A"), "task"), vec![]),
        (
            task("A"),
            reach(&garden, Some("B"), "task"),
            vec![a.as_str()],
        ),
        (task("all"), its_repo(), vec![b.as_str(), lead]),
        (company(), task("A"), vec![]),
    ];
    for (before, now, released) in cases {
        let old = desk.recorded(
            "manager",
            DecisionAdd {
                reach: before,
                ..decision("w")
            },
        )?;
        assert_eq!(old.notices(), []);
        let old = old.decision.id;
        let add = DecisionAdd {
            reach: now,
            replaces: Some(old.to_string().parse()?),
            ..decision("w")
        };
        let new = desk.recorded("manager", add)?;
        let mut told = new.notices();
        told.sort_by(|a, b| a.address.cmp(&b.address));
        let whom: Vec<&str> = told.iter().map(|told| told.address.as_str()).collect();
        assert_eq!(whom, released, "{old}");
        for told in &told {
            assert_eq!(told.kind, Kind::Notice);
            assert!(
                told.text.starts_with(&format!("{old} held")),
                "{}",
                told.text
            );
        }
    }
    let unknown = DecisionAdd {
        reach: reach(&desk.task, Some("Z"), "rows"),
        ..decision("w")
    };
    assert_eq!(
        desk.add("manager", unknown).map_err(|r| r.to_string()),
        Err(format!("the plan of {} has no row Z", desk.task))
    );
    Ok(())
}

/// A row's list holds its own decisions and the whole task's and counts the others; an ended one leaves it, and no list
/// quotes the owner. Break: list the other rows' decisions, or one that is over.
#[test]
fn a_row_s_list_holds_what_holds_for_it() -> Outcome {
    let desk = Desk::open();
    fs::write(desk.folder.root().join(&desk.task).join("plan.md"), ROWS)?;
    let cases = [
        ("A", "rows", "ship A"),
        ("B", "rows", "ship B"),
        ("all", "task", "keep it small"),
    ];
    for (rows, ends, settles) in cases {
        let add = DecisionAdd {
            settles: Some(settles.into()),
            reach: reach(&desk.task, Some(rows), ends),
            ..decision("his words")
        };
        desk.add("manager", add)?;
    }
    let listed = desk.list(Some("A"))?;
    assert!(
        listed.contains("ship A") && listed.contains("keep it small"),
        "{listed}"
    );
    assert!(
        listed.contains("For other rows: 1.") && !listed.contains("ship B"),
        "{listed}"
    );
    assert!(!listed.contains("his words"), "{listed}");
    let end = |key: &str| {
        let end = DecisionEnd {
            id: "P-0003".parse().expect("an id"),
            why: "the app is out".into(),
        };
        desk.by(key, |office| end.run(office))
            .map_err(|r| r.to_string())
    };
    assert_eq!(
        end("developer"),
        Err("the decision ledger belongs to the manager".to_owned())
    );
    assert_eq!(
        end("manager"),
        Ok("P-0003 is over: the app is out\n".to_owned())
    );
    assert!(!desk.list(None)?.contains("keep it small"));
    Ok(())
}

/// A gripe named on a closed task's subtask is listed and offered as a near one to its members only. Break: list the
/// gripes, or look for near ones, without who may read their tasks.
#[test]
fn a_closed_tasks_gripes_stay_with_its_members() -> Outcome {
    let desk = Desk::open();
    desk.folder
        .create_up_to("T-0008", "Sealed", &session("local_manager"));
    fs::write(desk.folder.root().join("T-0008").join("plan.md"), ROWS)?;
    let gripe = |text: &str, row: &str| -> Result<GripeArgs, Box<dyn Error>> {
        Ok(GripeArgs {
            row: Some(row.parse()?),
            ..desk.gripe(text, "A")?
        })
    };
    let sealed = gripe("The cellar key is lost", "T-0008/A")?;
    desk.by("manager", |pen| sealed.run(pen))?;
    let listed = |key: &str| desk.by(key, |pen| GripesArgs::list(false, &pen.office));
    assert!(listed("manager")?.contains("cellar key"));
    assert_eq!(listed("developer")?, "no open gripe\n");

    let near = gripe("The cellar key is gone", "T-0008/A")?;
    let recorded = desk.by("developer", |pen| near.run(pen))?;
    assert!(recorded.starts_with("G-0002: "), "{recorded}");
    Ok(())
}

/// The decisions of a task, one of them and the gripes answer from the logs they name. Break: read who the members of
/// every task are for a task that anybody may read, and another task's unreadable log refuses all three.
#[test]
fn what_anybody_may_read_waits_for_no_other_tasks_log() -> Outcome {
    let desk = Desk::open();
    fs::write(desk.folder.root().join(&desk.task).join("plan.md"), ROWS)?;
    let add = DecisionAdd {
        settles: Some("ship A".into()),
        reach: reach(&desk.task, Some("A"), "rows"),
        ..decision("his words")
    };
    desk.add("manager", add)?;
    let gripe = desk.gripe("The oven queue is long", "A")?;
    desk.by("developer", |pen| gripe.run(pen))?;
    desk.folder
        .create_up_to("T-0002", "Shut", &session("local_manager"));
    let log = desk.folder.root().join("T-0002").join(CURRENT);
    fs::set_permissions(&log, Permissions::from_mode(0o000))?;

    assert!(desk.list(None)?.contains("ship A"));
    let show = DecisionShow {
        said: false,
        id: "P-0001".parse()?,
    };
    let shown = desk.by("developer", |office| {
        show.run(office, Err(Refusal::new("no daemon")))
    })?;
    assert!(shown.contains("his words"), "{shown}");
    let gripes = desk.by("developer", |pen| GripesArgs::list(false, &pen.office))?;
    assert!(gripes.contains("The oven queue is long"), "{gripes}");
    Ok(())
}

/// A daemon that tells how the differences stand with the owner.
struct Stands(DifferenceStates);

impl Daemon for Stands {
    fn ask_line(
        &self,
        route: &str,
        _: &RawValue,
        _: Duration,
    ) -> Result<Box<RawValue>, Unanswered> {
        assert_eq!(route, StatesRoute::NAME);
        Ok(to_raw_value(&Reply::Answer(&self.0))?)
    }
}

/// Breaks: call a second person for a difference that the owner has the question on, or take their word for it; or print one that the
/// owner said no to with the older words of a closed task, or a later decision of that task, to who is not its member.
#[test]
fn a_second_person_hears_what_the_owner_has_and_no_closed_task() -> Outcome {
    let desk = Desk::open();
    let manager = session("local_manager");
    desk.folder.create_up_to("T-0008", "Sealed", &manager);
    let rule = |words: &str, task: &str, reach: ReachFlags| -> Outcome {
        let add = DecisionAdd {
            task: Some(task.parse()?),
            reach,
            ..decision(words)
        };
        desk.add("manager", add)?;
        Ok(())
    };
    rule(
        "Lists will do.",
        &desk.task,
        reach("company", None, "replaced"),
    )?;
    rule(
        "The cellar key.",
        "T-0008",
        reach("task", Some("all"), "task"),
    )?;
    rule("Open them.", &desk.task, reach("task", Some("all"), "task"))?;
    let later = "No lists for the cellar key.";
    rule(later, "T-0008", reach("task", Some("all"), "task"))?;
    // The older ones are from before the order, and a line of the store holds their words.
    let log = desk.folder.root().join("decisions").join("events.jsonl");
    let held = fs::read_to_string(&log)?;
    let mut lines: Vec<String> = held.lines().map(str::to_owned).collect();
    let source = format!("\"source\": \".tasks/{}/intake.md:1\"", desk.task);
    for line in &mut lines[..2] {
        *line = line
            .replace("\"said\": \"2026-11-26\"", "\"said\": \"2026-11-01\"")
            .replace("\"source\": \"chat:1\"", &source);
    }
    let [waits, refused, asked] = ["P-0003/d1", "P-0003/d2", "P-0003/d3"]
        .map(|id| id.parse::<DifferenceId>().expect("a difference"));
    let differs = |id: DifferenceId, proposed: &str, by: &str| -> Result<_, Refusal> {
        Ok(Difference {
            id,
            on: decisions::On::Sentence("Open them.".to_owned()),
            instead: Instead {
                proposed: proposed.to_owned(),
                why: "they are many".to_owned(),
            },
            rows: Vec::new(),
            not_built: false,
            finding: None,
            by: Some(by.parse()?),
        })
    };
    let word = WordGiven {
        order: waits.order,
        places: Vec::new(),
        otherwise: vec![
            differs(waits, "a list", "P-0001=Lists will do; fits: the same")?,
            differs(refused, "a door", "P-0002=The cellar key; fits: it opens")?,
            differs(asked, "a table", "P-0001=Lists will do; fits: it is one")?,
        ],
        again: Vec::new(),
        same: Vec::new(),
        met: Vec::new(),
        dropped: Vec::new(),
        rows: Vec::new(),
        by: "manager".to_owned(),
        at: NOW.parse()?,
    };
    lines.push(word.line().line()?);
    fs::write(&log, lines.join("\n") + "\n")?;

    let states = [
        (refused, DifferenceState::Refused),
        (asked, DifferenceState::Waits),
    ];
    let daemon = Stands(states.into_iter().collect());
    let shown = desk.by("team-lead", |office| {
        let show = DecisionShow {
            said: true,
            id: waits.order,
        };
        show.run(office, Ok(&daemon))
    })?;
    for text in [
        "P-0003/d1 waits for your word",
        "P-0003/d2: it stays with those who may read",
        "P-0004, 2026-11-26: it stays with the members of T-0008.",
        "P-0003/d3: no second person is asked, as it waits for",
    ] {
        assert!(shown.contains(text), "{text}: {shown}");
    }
    assert!(!shown.contains("cellar key"), "{shown}");
    let confirm = |id: DifferenceId| {
        desk.by("team-lead", |pen| {
            let what = ToConfirm::Difference(id);
            DecisionConfirm { what, doubt: None }.run(pen, Ok(&daemon))
        })
    };
    let why = confirm(asked).expect_err("the owner has it").to_string();
    assert!(
        why.contains("P-0003/d3 waits for no second person"),
        "{why}"
    );
    let why = confirm(waits).expect_err("a later one is hidden");
    assert!(why.to_string().contains("nobody is left"), "{why}");
    lines.retain(|line| !line.contains(later));
    fs::write(&log, lines.join("\n") + "\n")?;
    assert!(confirm(waits)?.contains("P-0001 settles it"));
    Ok(())
}

/// A file sorts many at once: a wrong line keeps every one out and each is named; a decision another replaced is over.
/// Break: write the lines that read, or list the replaced one.
#[test]
fn a_file_sorts_many_decisions_or_none() -> Outcome {
    let desk = Desk::open();
    fs::write(desk.folder.root().join(&desk.task).join("plan.md"), ROWS)?;
    for words in ["w1", "w2", "w3"] {
        desk.add("manager", decision(words))?;
    }
    let before = desk.log("decisions")?;
    let file = desk.folder.root().join("sorted.jsonl");
    let line = |id: &str, row: &str, ends: &str, replaced_by: &str, settles: &str| {
        format!(
            "{{\"id\": \"{id}\", \"level\": \"task\", \"name\": \"{}\", \"holds\": \"on\", \"row\": {row}, \
             \"replaced_by\": {replaced_by}, \"ends\": \"{ends}\", \"why\": \"read\", \"settles\": {settles}}}\n",
            desk.task
        )
    };
    let sort = |text: String| -> Result<String, String> {
        fs::write(&file, text).expect("the file");
        let sort = DecisionSort {
            id: None,
            reach: ReachFlags::default(),
            settles: None,
            file: Some(BodyFile::Path(file.clone())),
        };
        desk.by("manager", |office| sort.run(office))
            .map_err(|r| r.to_string())
    };
    let first = line("P-0001", "\"A\"", "rows", "null", "\"ship A\"");
    let second = line("P-0002", "null", "replaced", "[\"P-0003\"]", "null");
    let wrong = [
        first.clone() + &line("P-0009", "null", "task", "null", "null"),
        first.clone() + &line("P-0002", "\"Z\"", "rows", "null", "null"),
        first.clone() + &line("P-0002", "null", "unsure", "null", "null"),
    ];
    for (text, named) in wrong.into_iter().zip(["P-0009", "no row Z", "unsure"]) {
        let refused = sort(text).expect_err("a wrong line");
        assert!(
            refused.starts_with("nothing is written:\n") && refused.contains(named),
            "{refused}"
        );
        assert_eq!(desk.log("decisions")?, before);
    }
    assert_eq!(sort(first + &second), Ok("2 decisions sorted\n".to_owned()));
    let listed = desk.list(None)?;
    assert!(
        listed.contains("P-0001 2026-11-26: ship A") && !listed.contains("P-0002"),
        "{listed}"
    );
    Ok(())
}

/// Break: leave out a line of the owner's words, or call a decision that is over one that holds.
#[test]
fn a_decision_shows_whole() -> Outcome {
    let desk = Desk::open();
    desk.add("manager", decision("ship it\nbut only the board"))?;
    let show = || -> Result<String, Box<dyn Error>> {
        let show = DecisionShow {
            said: false,
            id: "P-0001".parse()?,
        };
        Ok(desk.by("developer", |office| {
            show.run(office, Err(Refusal::new("no daemon")))
        })?)
    };
    let shown = show()?;
    assert!(
        shown.contains(
            "> ship it\n> but only the board\nThese words are not proven.\nSettles: s\n"
        ),
        "{shown}"
    );
    assert!(shown.ends_with("It holds.\n"), "{shown}");
    let replacing = DecisionAdd {
        replaces: Some("P-0001".parse()?),
        ..decision("ship nothing")
    };
    desk.add("manager", replacing)?;
    assert!(show()?.ends_with("It is over: replaced by P-0002.\n"));
    Ok(())
}

/// A decision's points hold the part of the owner's line that each answers, and what no point takes up of that line is
/// printed, in `add` and in `work`. Breaks: look for the words in the decision's own words alone; or print nothing of
/// the line's other sentences.
#[test]
fn a_decision_s_points_hold_the_owners_words_and_tell_what_none_takes_up() -> Outcome {
    let desk = Desk::open();
    let line = format!(
        "- **{}, 2026-11-26, chat:** \"Pictures open in place. Talk stays short.\"\n",
        &*OWNER
    );
    let own = desk.folder.root().join(&desk.task);
    fs::write(own.join("intake.md"), line)?;
    let added = DecisionAdd {
        source: Some(format!(".tasks/{}/intake.md:1", desk.task).parse()?),
        asked: vec!["Files=Pictures open  in place".parse()?],
        ..desk.touching("Files")?
    };
    let added = DecisionAdd {
        words: Some("Pictures open in place.".into()),
        ..added
    };
    let recorded = desk.recorded("manager", added)?;
    let id = recorded.decision.id;
    let task = &desk.task;
    let printed = recorded.to_string();
    let untaken = format!(
        "No point takes up these words of {}: give each to a feature with --asked, or to a feature of its own.\n> Talk stays short.\n",
        &*OWNER
    );
    assert!(
        printed.contains(&format!(
            "Point {id}.1 {task}/Files: \"Pictures open in place\"\n"
        )),
        "{printed}"
    );
    assert!(printed.contains(&untaken), "{printed}");

    let work = DecisionWork {
        id,
        feature: Some(format!("{task}/Files, {task}/Talk").parse()?),
        features: None,
        split_file: None,
        says: WordFlags::default(),
        asked: vec!["Talk=Talk stays short.".parse()?],
    };
    let worked = desk.by("manager", |pen| work.run(pen, || MAIN.parse()))?;
    assert_eq!(
        worked.to_string(),
        format!(
            "{id}: recorded\n{id}.1 {task}/Files: \"Pictures open in place\"\n{id}.2 {task}/Talk: \"Talk stays short.\"\n`{task}/Files`: no row builds it. `co decision work {id} --features <file>` gives it one.\n"
        )
    );
    Ok(())
}
