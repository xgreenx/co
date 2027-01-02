//! `msg.decisions` over a store: a member is shown each of the owner's decisions for its open rows once, a restart of
//! the daemon included, and the line of the message log that keeps it.

use std::{
    cell::Cell,
    error::Error,
    fs,
    path::PathBuf,
    slice,
    sync::Arc,
};

use co_core::{
    At,
    Build,
    CompanySession,
    Config,
    HookRoom,
    ReposAdded,
    StaffLimits,
    company::OWNER,
};
use co_fixtures::{
    clock::StoppedAt,
    staff::hired,
    tasks::{
        AT,
        TaskFolder,
        session,
    },
};
use co_ledger::decisions::{
    Draft,
    Ends,
    Ledger,
    Level,
    Reach,
    WORDS_DECIDE,
};
use co_messages::{
    members::KeptStaff,
    messages::{
        WATCHER,
        mailroom::{
            History,
            Mailroom,
            Runners,
        },
        record::{
            Record,
            Sent,
            Wake,
        },
        room::Room,
    },
    msg::decisions::{
        Decisions as _,
        LogEnd,
        StoreDecisions,
    },
};
use co_store::{
    action::Action,
    exchanges::Exchanges,
    log::LogRow as _,
    roster::{
        Began,
        Change,
        Holds,
        Laid,
    },
    settings::{
        Settings,
        SettingsSet,
    },
    store::{
        CURRENT,
        StoreError,
    },
    task::{
        TaskFile,
        Tasks as _,
    },
};
use jiff::{
    SignedDuration,
    Timestamp,
};
use tempfile::TempDir;

type Outcome = Result<(), Box<dyn Error>>;

/// The staffed task's plan: a row of its developer's and one of its architect's.
const PLAN: &str = "| row | owner | state |\n|---|---|---|\n\
    | **A.** the page | dry-developer | open |\n| **B.** the log | dry-architect | open |\n";

/// The staffed task, its decisions and the daemon's message log.
struct Company {
    folder: TaskFolder,
    task: String,
    log: TempDir,
    /// The folder of its settings.
    build: TempDir,
    /// How many times a chat went on in another conversation, each a minute after the one before.
    moves: Cell<i64>,
}

impl Company {
    fn open() -> Result<Company, Box<dyn Error>> {
        let folder = TaskFolder::open();
        let task = folder.staffed().id;
        let company = Company {
            folder,
            task,
            log: tempfile::tempdir()?,
            build: tempfile::tempdir()?,
            moves: Cell::default(),
        };
        company.plan(PLAN)?;
        Ok(company)
    }

    /// Writes the task's plan through the store.
    fn plan(&self, text: &str) -> Outcome {
        self.folder.store().write(|write| {
            write.replace(
                &self.task,
                TaskFile::Plan,
                |_| Ok::<_, StoreError>(text.to_owned()),
                "plan.md",
            )?;
            Ok::<_, StoreError>(())
        })?;
        Ok(())
    }

    /// Hires `local_<key>` in `role`, and its chat begins a conversation that the staff log names.
    fn begins(&self, key: &str, role: &str) -> Outcome {
        let session = format!("local_{key}");
        let began = Change::Began(Began {
            at: AT.parse()?,
            session: session.clone(),
            conversation: "0a1b2c3d-0000-4000-8000-000000000001".to_owned(),
            empty: true,
        });
        let lines = [
            hired(AT, &session, &format!("dry-{key}"), role),
            began.line()?,
        ];
        let store = self.folder.store();
        store.write(|write| write.add_lines("staff", &lines, "staff"))?;
        Ok(())
    }

    /// The chat of `local_<key>` goes on in `conversation`, which knows the rows `given` from now on, or what it knew.
    fn goes_on(&self, key: &str, conversation: &str, given: &[&str]) -> Outcome {
        let at = self.moves()?;
        let session = format!("local_{key}");
        let mut lines = vec![Change::Began(Began {
            at,
            session: session.clone(),
            conversation: conversation.to_owned(),
            empty: false,
        })];
        if !given.is_empty() {
            let actions = given.iter().map(|row| self.work_on(row).parse());
            lines.push(Change::Holds(Holds {
                at,
                session,
                conversation: conversation.to_owned(),
                actions: actions.collect::<Result<_, _>>()?,
                begun: false,
                given: Vec::new(),
            }));
        }
        let store = self.folder.store();
        store.write(|write| write.add_rows(&lines, "staff"))?;
        Ok(())
    }

    /// The daemon lays an empty conversation in the chat of `local_<key>`, under the name of the one before.
    fn begins_anew(&self, key: &str) -> Outcome {
        let laid = Change::Laid(Laid {
            at: self.moves()?,
            session: format!("local_{key}"),
            folder: None,
            anew: true,
            began: None,
        });
        let store = self.folder.store();
        store.write(|write| write.add_rows(slice::from_ref(&laid), "staff"))?;
        Ok(())
    }

    /// When the next move of a chat is.
    fn moves(&self) -> Result<At, Box<dyn Error>> {
        self.moves.set(self.moves.get() + 1);
        let first = Timestamp::from(AT.parse::<At>()?);
        Ok((first + SignedDuration::from_mins(self.moves.get())).into())
    }

    /// The work on `row` of the task.
    fn work_on(&self, row: &str) -> String {
        format!("developer/work/{}/{row}", self.task)
    }

    /// Writes the task's plan as an editor does, past the store.
    fn edit(&self, text: &str) -> Outcome {
        Ok(fs::write(
            self.folder.root().join(&self.task).join("plan.md"),
            text,
        )?)
    }

    /// Records that the owner stopped all work but `except`.
    fn hold(&self, except: &[String]) -> Outcome {
        let held = Change::Held {
            at: AT.parse()?,
            entry: "u-1".into(),
            words: "stop all but these".into(),
            except: except.iter().cloned().collect(),
        };
        self.folder
            .store()
            .write(|write| write.add_rows(slice::from_ref(&held), "staff hold"))?;
        Ok(())
    }

    /// Records that the owner decided `settles` for `rows`, or for the whole task when it names none.
    fn decide(&self, settles: &str, rows: &[&str]) -> Outcome {
        let level = Level::Task {
            task: self.task.parse()?,
            rows: rows
                .iter()
                .map(|row| row.parse())
                .collect::<Result<_, _>>()?,
        };
        self.decide_for(settles, Reach::of(level, Ends::Task)?, None)
    }

    /// Records that the owner decided `settles` for whom `reach` says, as `by` wrote it down.
    fn decide_for(&self, settles: &str, reach: Reach, by: Option<&str>) -> Outcome {
        self.record(self.draft(settles, reach)?, by)
    }

    /// The owner's decision of `settles` for whom `reach` says.
    fn draft(&self, settles: &str, reach: Reach) -> Result<Draft, Box<dyn Error>> {
        Ok(Draft {
            said: "2026-12-17".parse()?,
            words: settles.to_owned(),
            settles: settles.to_owned(),
            task: Some(self.task.clone()),
            source: "chat:1".parse()?,
            supersedes: None,
            owes_word: false,
            reach: Some(reach),
            word: None,
            message: None,
            question: None,
            keeps: None,
            wanted: None,
        })
    }

    fn record(&self, draft: Draft, by: Option<&str>) -> Outcome {
        let store = self.folder.store();
        let approvals = Config::load(&Build::compiled())?.approvals;
        let mut checked = draft.checked(&approvals, store)?;
        if let Some(by) = by {
            checked = checked.by(by.to_owned());
        }
        let (_, line) = Ledger::of(store)?.add(checked, AT.parse()?)?;
        store.write(|write| write.add_rows(slice::from_ref(&line), "decision"))?;
        Ok(())
    }

    fn messages(&self) -> PathBuf {
        self.log.path().join("messages")
    }

    /// The settings by which every chat goes from piece to piece.
    fn settings(&self) -> Result<Settings, Box<dyn Error>> {
        let compiled = Build::compiled();
        let build = Build::at(self.build.path());
        let projects = "projects.toml";
        fs::copy(compiled.path().join(projects), build.path().join(projects))?;
        fs::write(
            build.path().join(Exchanges::FILE),
            "for = \"all\"\nbegins = \"begins.jsonl\"\n",
        )?;
        let config = Config::load(&compiled)?;
        Ok(Settings::from(SettingsSet {
            build,
            config,
            limits: StaffLimits::default(),
        }))
    }

    /// The daemon's decisions, its message log read from the file.
    fn daemon(&self) -> Result<Daemon, Box<dyn Error>> {
        let at: At = AT.parse()?;
        let history = History {
            tasks: "9a8b7c".into(),
            log: Vec::new(),
        };
        let folder = self.messages();
        let mailroom = match Mailroom::started(&folder) {
            true => Mailroom::open(&folder)?,
            false => Mailroom::start(&folder, &history, at)?,
        };
        let room = Arc::new(Room::of(mailroom));
        let store = Arc::clone(self.folder.shared());
        let staff = Arc::new(KeptStaff::of(Arc::clone(store.reading())));
        let clock = Arc::new(StoppedAt(at.into()));
        let decisions = StoreDecisions::of(
            Arc::clone(store.reading()),
            staff,
            self.settings()?,
            Arc::clone(&room),
            clock,
        );
        Ok(Daemon { decisions, room })
    }
}

struct Daemon {
    decisions: StoreDecisions,
    room: Arc<Room>,
}

impl Daemon {
    /// The notice that a post of `local_<key>` finds sent to it; none when nothing is new.
    fn told(&self, key: &str) -> Result<Option<Sent>, Box<dyn Error>> {
        let member: CompanySession = format!("local_{key}").parse()?;
        let unread = |mailroom: &Mailroom| {
            mailroom
                .inbox(member.as_str())
                .unread()
                .cloned()
                .collect::<Vec<_>>()
        };
        let before = self.room.read(unread).len();
        self.decisions.tell(&member)?;
        Ok(self.room.read(unread).into_iter().nth(before))
    }

    /// What each decision settles that `local_<key>` is told as new.
    fn new_for(&self, key: &str) -> Result<Vec<String>, Box<dyn Error>> {
        Ok(self
            .told(key)?
            .map(|sent| settled(&sent.text))
            .unwrap_or_default())
    }

    /// The chat of `member` runs `actions` from now on, and nothing else.
    fn works(&self, member: &str, actions: &[&str]) -> Outcome {
        let mut runners = Runners::default();
        for action in actions {
            runners.runs(action.parse::<Action>()?, member);
        }
        let file = PathBuf::from("staff/events.jsonl");
        self.room.run(runners, Some(LogEnd { file, end: 0 }));
        Ok(())
    }

    /// The decisions in force for the developer.
    fn in_force(&self, room: HookRoom) -> Result<Option<String>, Box<dyn Error>> {
        Ok(self.decisions.in_force(&"local_developer".parse()?, room)?)
    }
}

/// What each decision in `text` settles, by its line `- P-… <day>: <settles> (…)`.
fn settled(text: &str) -> Vec<String> {
    text.lines()
        .filter_map(|line| {
            line.strip_prefix("- ")?
                .split_once(": ")?
                .1
                .split_once(" (")
        })
        .map(|(settles, _)| settles.to_owned())
        .collect()
}

/// The first look brings all that holds, each later one what is new. Breaks: write no line when something was shown, and
/// the second look shows it again; keep the line in memory alone, and it comes again after a restart; start a member
/// without a line at the end of the log, and it never reads what was decided before.
#[test]
fn a_member_is_shown_a_decision_once() -> Outcome {
    let company = Company::open()?;
    company.decide("the page is blue", &["A"])?;
    let daemon = company.daemon()?;
    assert_eq!(daemon.new_for("developer")?, ["the page is blue"]);
    company.decide("the page is fast", &["A"])?;
    company.decide("the log is short", &["B"])?;
    assert_eq!(daemon.new_for("developer")?, ["the page is fast"]);
    assert_eq!(daemon.new_for("developer")?, [""; 0]);
    let daemon = company.daemon()?;
    assert_eq!(daemon.new_for("developer")?, [""; 0], "after a restart too");
    company.decide("all is tested", &[])?;
    assert_eq!(daemon.new_for("developer")?, ["all is tested"]);
    Ok(())
}

/// What holds for the company, or for a repository or a project of the member's tasks, comes to each member of these once,
/// whoever owns the rows; what stood before its first look only its start counts. Breaks: tell the owners of open rows alone;
/// keep no line of it, and it comes twice; tell what is over, somebody else's repository, or a member its own writing; or
/// count it as heard at a start in an empty conversation, whose text has none of it.
#[test]
fn a_decision_wider_than_a_task_reaches_each_member_it_holds_for_once() -> Outcome {
    let company = Company::open()?;
    company.plan(&PLAN.replace("dry-architect", "any"))?;
    let added = ReposAdded {
        repos: vec!["acme/site".to_owned()],
    };
    company.folder.append(
        &company.task,
        &session("local_manager"),
        added.into(),
        None,
    )?;
    let standing = |level| Reach::of(level, Ends::Replaced);
    company.decide_for("it is old", standing(Level::Company)?, None)?;
    company.decide("the page is blue", &["A"])?;
    let daemon = company.daemon()?;
    assert_eq!(daemon.new_for("developer")?, ["the page is blue"]);
    assert_eq!(daemon.new_for("architect")?, [""; 0]);
    let repo = company.folder.shared().load(&company.task)?.repos[0].clone();
    company.decide_for(
        "all is plain",
        standing(Level::Company)?,
        Some("dry-developer"),
    )?;
    company.decide_for(
        "the page is small",
        standing(Level::Repository(repo))?,
        None,
    )?;
    company.decide_for(
        "the site is quick",
        standing(Level::Project("site".parse()?))?,
        None,
    )?;
    company.decide_for(
        "no more of it",
        standing(Level::Repository("acme/other".parse()?))?,
        None,
    )?;
    let over = Ends::On("2026-01-01".parse()?);
    company.decide_for("it was for a day", Reach::of(Level::Company, over)?, None)?;
    let started = daemon.in_force(HookRoom::hook())?.ok_or("nothing holds")?;
    assert_eq!(settled(&started), ["the page is blue"]);
    let wide = ["the page is small", "the site is quick"];
    assert_eq!(
        daemon.new_for("developer")?,
        wide,
        "it wrote the first itself"
    );
    assert_eq!(
        daemon.new_for("architect")?,
        ["all is plain", wide[0], wide[1]]
    );
    let daemon = company.daemon()?;
    for key in ["developer", "architect"] {
        assert_eq!(daemon.new_for(key)?, [""; 0], "once, after a restart too");
    }
    Ok(())
}

/// A new decision goes into the conversation of the piece that its reader works on, and waits while there is none. Breaks:
/// address it to the member, and it belongs to no piece; or count it as shown between two pieces, and nobody reads it.
#[test]
fn a_new_decision_lies_at_the_piece_that_its_reader_works_on() -> Outcome {
    let company = Company::open()?;
    company.decide("the page is blue", &["A"])?;
    company.begins("developer", "developer")?;
    let daemon = company.daemon()?;
    daemon.works("local_developer", &[])?;
    assert_eq!(daemon.told("developer")?, None, "its chat runs no piece");
    let row = format!("developer/work/{}/A", company.task);
    daemon.works("local_developer", &[&row])?;
    let told = daemon.told("developer")?.ok_or("nothing was told")?;
    assert_eq!((told.to, told.address), (vec![row.clone()], row));
    assert_eq!(settled(&told.text), ["the page is blue"]);
    assert_eq!(daemon.new_for("developer")?, [""; 0], "it is told once");
    Ok(())
}

/// Whose chat goes from piece to piece is told by the settings. Break: take the roles with rows from a list, and a performance
/// engineer reads a new decision in the conversation of the piece that they left.
#[test]
fn a_new_decision_waits_for_the_next_piece_of_every_chat_that_is_exchanged() -> Outcome {
    let company = Company::open()?;
    company.plan(&PLAN.replace("dry-architect", "dry-peer"))?;
    company.decide("the log is short", &["B"])?;
    company.begins("peer", "performance-engineer")?;
    let daemon = company.daemon()?;
    daemon.works("local_peer", &[])?;
    assert_eq!(daemon.told("peer")?, None, "its chat runs no piece");
    let row = format!("performance-engineer/work/{}/B", company.task);
    daemon.works("local_peer", &[&row])?;
    assert_eq!(daemon.new_for("peer")?, ["the log is short"]);
    Ok(())
}

/// Each conversation hears once of what holds wider than for one task. Breaks: count it for the member alone, and the
/// conversation of the row that they come back to never has it; keep no mark of a conversation that was told nothing; look at
/// the store's journal alone, which stands as the chat goes on; lose the marks with a restart; or tell a chat that keeps one
/// conversation for all its rows at each of them.
#[test]
fn a_decision_for_the_company_is_told_in_each_conversation_of_its_reader() -> Outcome {
    let company = Company::open()?;
    company.plan(&PLAN.replace("dry-architect", "dry-developer"))?;
    company.begins("developer", "developer")?;
    let [a, b] = ["A", "B"].map(|row| format!("developer/work/{}/{row}", company.task));
    let daemon = company.daemon()?;
    let works = |daemon: &Daemon, row: &str| -> Outcome {
        let name = row.rsplit('/').next().unwrap_or(row);
        company.goes_on("developer", &format!("of-{name}"), &[name])?;
        daemon.works("local_developer", &[row])
    };
    for row in [&a, &b] {
        works(&daemon, row)?;
        assert_eq!(daemon.new_for("developer")?, [""; 0]);
    }
    let standing = Reach::of(Level::Company, Ends::Replaced)?;
    company.decide_for("all is plain", standing, None)?;
    let daemon = company.daemon()?;
    works(&daemon, &b)?;
    assert_eq!(daemon.new_for("developer")?, ["all is plain"]);
    works(&daemon, &a)?;
    let told = daemon
        .told("developer")?
        .ok_or("nothing at the other row")?;
    assert_eq!(
        (settled(&told.text), told.address),
        (vec!["all is plain".to_owned()], a.clone())
    );
    let daemon = company.daemon()?;
    for row in [&a, &b] {
        works(&daemon, row)?;
        assert_eq!(daemon.new_for("developer")?, [""; 0], "once in {row}");
    }

    daemon.works("local_architect", &[&a])?;
    assert_eq!(daemon.new_for("architect")?, [""; 0]);
    let standing = Reach::of(Level::Company, Ends::Replaced)?;
    company.decide_for("all is short", standing, None)?;
    assert_eq!(daemon.new_for("architect")?, ["all is short"]);
    daemon.works("local_architect", &[&b])?;
    assert_eq!(daemon.new_for("architect")?, [""; 0], "one conversation");
    Ok(())
}

/// A conversation that holds two rows heard for both. Break: mark the rows that run, and one that goes on by itself tells it again.
#[test]
fn a_decision_told_beside_two_rows_is_told_at_neither_again() -> Outcome {
    let company = Company::open()?;
    company.plan(&PLAN.replace("dry-architect", "dry-developer"))?;
    company.begins("developer", "developer")?;
    company.goes_on("developer", "of-both", &["A", "B"])?;
    let [a, b] = ["A", "B"].map(|row| format!("developer/work/{}/{row}", company.task));
    let (a, b) = (a.as_str(), b.as_str());
    for (settles, first, other) in [("all is plain", b, a), ("all is short", a, b)] {
        let daemon = company.daemon()?;
        for runs in [&[first][..], &[a, b]] {
            daemon.works("local_developer", runs)?;
            assert_eq!(daemon.new_for("developer")?, [""; 0]);
        }
        let standing = Reach::of(Level::Company, Ends::Replaced)?;
        company.decide_for(settles, standing, None)?;
        assert_eq!(daemon.new_for("developer")?, [settles]);
        let daemon = company.daemon()?;
        for alone in [first, other] {
            daemon.works("local_developer", &[alone])?;
            assert_eq!(daemon.new_for("developer")?, [""; 0], "{settles}: {alone}");
        }
    }
    Ok(())
}

/// Breaks: look up the marks of the rows that go on alone, and what a conversation was told at one that ended counts for nothing;
/// or go by the newest mark, and one that was told at a row elsewhere hides what this conversation never had.
#[test]
fn a_conversation_of_several_rows_is_told_all_that_it_lacks() -> Outcome {
    let company = Company::open()?;
    company.begins("developer", "developer")?;
    let daemon = company.daemon()?;
    let runs = |rows: &[&str]| -> Outcome {
        let rows: Vec<String> = rows.iter().map(|row| company.work_on(row)).collect();
        let rows: Vec<&str> = rows.iter().map(String::as_str).collect();
        daemon.works("local_developer", &rows)
    };
    let decides = |settles: &str| -> Outcome {
        company.decide_for(settles, Reach::of(Level::Company, Ends::Replaced)?, None)
    };
    company.goes_on("developer", "of-two", &["A", "B"])?;
    runs(&["A"])?;
    assert_eq!(daemon.new_for("developer")?, [""; 0]);

    company.goes_on("developer", "of-one", &["C"])?;
    runs(&["C"])?;
    decides("all is plain")?;
    assert_eq!(daemon.new_for("developer")?, ["all is plain"]);

    company.goes_on("developer", "of-two", &[])?;
    runs(&["B"])?;
    assert_eq!(daemon.new_for("developer")?, ["all is plain"], "A ended");

    company.goes_on("developer", "of-one", &[])?;
    runs(&["C"])?;
    decides("all is short")?;
    assert_eq!(daemon.new_for("developer")?, ["all is short"]);
    company.goes_on("developer", "of-two", &["A", "B", "C"])?;
    runs(&["B", "C"])?;
    assert_eq!(daemon.new_for("developer")?, ["all is short"], "C came");
    assert_eq!(daemon.new_for("developer")?, [""; 0], "once");
    Ok(())
}

/// Break: go by what the member heard elsewhere, and a conversation that no line tells of never has it.
#[test]
fn a_conversation_without_a_mark_is_told_what_its_member_heard_elsewhere() -> Outcome {
    let company = Company::open()?;
    company.begins("developer", "developer")?;
    let standing = Reach::of(Level::Company, Ends::Replaced)?;
    company.decide_for("all is plain", standing, None)?;
    let daemon = company.daemon()?;
    for row in ["A", "B"] {
        company.goes_on("developer", &format!("of-{row}"), &[row])?;
        daemon.works("local_developer", &[&company.work_on(row)])?;
        assert_eq!(daemon.new_for("developer")?, ["all is plain"], "{row}");
        assert_eq!(daemon.new_for("developer")?, [""; 0], "once in {row}");
    }
    Ok(())
}

/// Breaks: find the mark by what keeps a conversation alone, and one that begins empty for the same row never has what the one
/// before it was told; or keep that beginning out of the line, and it is told again at each look.
#[test]
fn a_conversation_begun_anew_for_the_same_row_is_told_all_again() -> Outcome {
    let company = Company::open()?;
    company.begins("developer", "developer")?;
    let daemon = company.daemon()?;
    company.goes_on("developer", "of-a", &["A"])?;
    daemon.works("local_developer", &[&company.work_on("A")])?;
    let standing = Reach::of(Level::Company, Ends::Replaced)?;
    company.decide_for("all is plain", standing, None)?;
    assert_eq!(daemon.new_for("developer")?, ["all is plain"]);
    company.goes_on("developer", "of-a", &["A"])?;
    assert_eq!(daemon.new_for("developer")?, [""; 0], "it goes on");

    company.goes_on("developer", "of-a-anew", &["A"])?;
    assert_eq!(
        daemon.new_for("developer")?,
        ["all is plain"],
        "another name"
    );
    assert_eq!(daemon.new_for("developer")?, [""; 0], "once");
    company.begins_anew("developer")?;
    let daemon = company.daemon()?;
    daemon.works("local_developer", &[&company.work_on("A")])?;
    assert_eq!(
        daemon.new_for("developer")?,
        ["all is plain"],
        "the same name"
    );
    assert_eq!(daemon.new_for("developer")?, [""; 0], "once");
    Ok(())
}

/// Break: go by the mark of a row wherever it was told, and the row's own conversation never has what was told beside another one.
#[test]
fn a_row_that_goes_back_to_its_own_conversation_is_told_what_that_lacks() -> Outcome {
    let company = Company::open()?;
    company.begins("developer", "developer")?;
    let daemon = company.daemon()?;
    let [a, b] = ["A", "B"].map(|row| company.work_on(row));
    company.goes_on("developer", "of-b", &["B"])?;
    daemon.works("local_developer", &[&b])?;
    assert_eq!(daemon.new_for("developer")?, [""; 0]);

    company.goes_on("developer", "of-a", &["A", "B"])?;
    daemon.works("local_developer", &[&a, &b])?;
    let standing = Reach::of(Level::Company, Ends::Replaced)?;
    company.decide_for("all is plain", standing, None)?;
    assert_eq!(daemon.new_for("developer")?, ["all is plain"]);

    company.goes_on("developer", "of-b", &[])?;
    let daemon = company.daemon()?;
    daemon.works("local_developer", &[&b])?;
    assert_eq!(daemon.new_for("developer")?, ["all is plain"]);
    assert_eq!(daemon.new_for("developer")?, [""; 0], "once");
    Ok(())
}

/// Break: go by the beginning of what the row that is left keeps by itself, and what that one was told counts for this one.
#[test]
fn a_conversation_that_lost_its_first_row_is_told_what_it_lacks() -> Outcome {
    let company = Company::open()?;
    company.begins("developer", "developer")?;
    let daemon = company.daemon()?;
    let b = company.work_on("B");
    for (conversation, rows) in [("of-b", &["B"][..]), ("of-a", &["A", "B"])] {
        company.goes_on("developer", conversation, rows)?;
        daemon.works("local_developer", &[&b])?;
        assert_eq!(daemon.new_for("developer")?, [""; 0]);
    }
    company.goes_on("developer", "of-b", &[])?;
    let standing = Reach::of(Level::Company, Ends::Replaced)?;
    company.decide_for("all is plain", standing, None)?;
    assert_eq!(daemon.new_for("developer")?, ["all is plain"]);

    // Another member took the other row.
    company.goes_on("developer", "of-a", &["B"])?;
    let daemon = company.daemon()?;
    daemon.works("local_developer", &[&b])?;
    assert_eq!(daemon.new_for("developer")?, ["all is plain"]);
    assert_eq!(daemon.new_for("developer")?, [""; 0], "once");
    Ok(())
}

/// Break: take the least mark of all rows, and a row that comes from a conversation which heard less brings back what this one had.
#[test]
fn a_row_that_joins_a_conversation_brings_nothing_back() -> Outcome {
    let company = Company::open()?;
    company.begins("developer", "developer")?;
    let daemon = company.daemon()?;
    let [a, b] = ["A", "B"].map(|row| company.work_on(row));
    for (conversation, row, action) in [("of-b", "B", &b), ("of-a", "A", &a)] {
        company.goes_on("developer", conversation, &[row])?;
        daemon.works("local_developer", &[action])?;
        assert_eq!(daemon.new_for("developer")?, [""; 0]);
    }
    let standing = Reach::of(Level::Company, Ends::Replaced)?;
    company.decide_for("all is plain", standing, None)?;
    assert_eq!(daemon.new_for("developer")?, ["all is plain"]);

    company.goes_on("developer", "of-a", &["A", "B"])?;
    daemon.works("local_developer", &[&a, &b])?;
    assert_eq!(daemon.new_for("developer")?, [""; 0]);
    Ok(())
}

/// Breaks: go by what the member heard last, and a conversation that it takes over from another never has what came since that
/// one's last look; or take another member's mark of a row as it is, and one that begins the row anew never has what the other
/// heard in theirs.
#[test]
fn a_member_who_takes_a_row_over_is_told_all_that_its_conversation_lacks() -> Outcome {
    // Who hears it first, the conversation in which the peer goes on with the developer's row, and whether that one's chat has
    // gone on to another row.
    for (key, row, conversation, given, leaves) in [
        ("peer", "B", "of-developer", &[][..], false),
        ("developer", "A", "of-peer-anew", &["A"], false),
        ("developer", "A", "of-peer-anew", &["A"], true),
    ] {
        let company = Company::open()?;
        for key in ["developer", "peer"] {
            company.begins(key, "developer")?;
        }
        let daemon = company.daemon()?;
        let works = |key: &str, row: &str| {
            daemon.works(&format!("local_{key}"), &[&company.work_on(row)])
        };
        for (key, row) in [("developer", "A"), ("peer", "B")] {
            company.goes_on(key, &format!("of-{key}"), &[row])?;
            works(key, row)?;
            assert_eq!(daemon.new_for(key)?, [""; 0]);
        }
        let standing = Reach::of(Level::Company, Ends::Replaced)?;
        company.decide_for("all is plain", standing, None)?;
        works(key, row)?;
        assert_eq!(daemon.new_for(key)?, ["all is plain"], "{key}");
        if leaves {
            company.goes_on("developer", "of-developer", &["C"])?;
        }
        company.goes_on("peer", conversation, given)?;
        works("peer", "A")?;
        let told = daemon.new_for("peer")?;
        assert_eq!(told, ["all is plain"], "{conversation}, {leaves}");
        assert_eq!(daemon.new_for("peer")?, [""; 0], "once");
    }
    Ok(())
}

/// A row given by the plan alone brings what was decided for it. Break: keep no rows in the line, and its new owner
/// reads none of it.
#[test]
fn a_row_the_plan_gives_brings_what_holds_for_it() -> Outcome {
    let company = Company::open()?;
    company.decide("the log is short", &["B"])?;
    let daemon = company.daemon()?;
    assert_eq!(daemon.new_for("developer")?, [""; 0]);
    company.plan(&PLAN.replace("dry-architect", "dry-developer"))?;
    assert_eq!(daemon.new_for("developer")?, ["the log is short"]);
    assert_eq!(daemon.new_for("developer")?, [""; 0]);
    Ok(())
}

/// A session that starts reads all that holds for its open rows, each time, and is not shown it again. Break: read
/// `DecisionsAsk::InForce` as `DecisionsAsk::New`, and a session after a compaction works without them.
#[test]
fn a_session_that_starts_reads_all_that_holds() -> Outcome {
    let company = Company::open()?;
    company.decide("the page is blue", &["A"])?;
    company.decide("the log is short", &["B"])?;
    let daemon = company.daemon()?;
    for _ in 0..2 {
        let text = daemon.in_force(HookRoom::hook())?.ok_or("nothing holds")?;
        assert_eq!(settled(&text), ["the page is blue"]);
    }
    assert_eq!(daemon.new_for("developer")?, [""; 0]);
    Ok(())
}

/// While a stop of the owner's holds a row, a start names the row and leaves out what was decided for it, which comes once
/// the row goes on again. Breaks: read the stop as none, and the start lists it; count what a stopped row brings as shown,
/// and nobody tells it after the stop.
#[test]
fn a_start_names_the_rows_a_stop_holds_and_keeps_their_decisions_for_later() -> Outcome {
    let company = Company::open()?;
    company.plan(&PLAN.replace("dry-architect", "dry-developer"))?;
    company.decide("the page is blue", &["A"])?;
    company.decide("the log is short", &["B"])?;
    company.hold(&[format!("{}/A", company.task)])?;
    let daemon = company.daemon()?;
    let text = daemon.in_force(HookRoom::hook())?.ok_or("nothing holds")?;
    assert_eq!(settled(&text), ["the page is blue"]);
    let stopped = format!("\nStopped, so do no work on them: {}/B.", company.task);
    assert!(text.ends_with(&stopped), "{text}");
    assert_eq!(daemon.new_for("developer")?, [""; 0]);
    company.hold(slice::from_ref(&company.task))?;
    assert_eq!(daemon.new_for("developer")?, ["the log is short"]);
    Ok(())
}

/// A member whose every row a stop holds reads their names, with no decision beside them, and still when the owner's own
/// words are to be read. Breaks: say nothing where no decision is left to show; or leave the sentence to the decisions.
#[test]
fn a_member_whose_every_row_is_stopped_reads_their_names() -> Outcome {
    let company = Company::open()?;
    company.decide("the page is blue", &["A"])?;
    company.hold(&["T-0999".to_owned()])?;
    let text = company.daemon()?.in_force(HookRoom::hook())?;
    let stopped = format!("Stopped, so do no work on them: {}/A.", company.task);
    assert_eq!(text, Some(format!("{}\n{stopped}", *WORDS_DECIDE)));
    Ok(())
}

/// What does not fit is counted, and comes as a message. Where not even that fits, nothing is shown and nothing
/// counts as shown. Break: record what found no room, and the member never reads it.
#[test]
fn decisions_too_long_for_the_room_are_counted_or_wait() -> Outcome {
    let company = Company::open()?;
    let daemon = company.daemon()?;
    for _ in 0..3 {
        company.decide("the page is blue ".repeat(20).trim(), &["A"])?;
    }
    let left = |units: usize| {
        let mut room = HookRoom::hook();
        room.take(&"x".repeat(HookRoom::KEPT - units));
        room
    };
    assert_eq!(daemon.in_force(left(10))?, None);
    let counted = format!(
        "3 of {OWNER}'s decisions that hold for your open rows. They follow whole with your next calls, in one message."
    );
    assert_eq!(daemon.in_force(left(300))?, Some(counted));
    let sent = daemon.told("developer")?;
    assert!(sent.is_none(), "the start sent them: {sent:?}");
    let unread = daemon
        .room
        .read(|mailroom| mailroom.inbox("local_developer").unread().count());
    assert_eq!(unread, 1);
    Ok(())
}

/// Breaks: have a start of a chat that goes on count a decision made meanwhile as shown, which nobody reads then; or tell again
/// what the chat holds.
#[test]
fn a_chat_that_goes_on_reads_what_was_decided_meanwhile() -> Outcome {
    let company = Company::open()?;
    company.decide("the page is blue", &["A"])?;
    let daemon = company.daemon()?;
    let member: CompanySession = "local_developer".parse()?;
    assert_eq!(daemon.new_for("developer")?, ["the page is blue"]);
    company.decide("the page is round", &["A"])?;
    for _ in 0..2 {
        assert_eq!(daemon.decisions.stopped(&member, HookRoom::hook())?, None);
    }
    assert_eq!(daemon.new_for("developer")?, ["the page is round"]);
    company.hold(&["T-0999".to_owned()])?;
    let text = daemon.decisions.stopped(&member, HookRoom::hook())?;
    let named = format!("Stopped, so do no work on them: {}/A.", company.task);
    assert!(text.is_some_and(|text| text.ends_with(&named)));
    Ok(())
}

/// The chat works on one row, goes on with another in a conversation of its own, and comes back. Breaks: go by what the member was
/// told anywhere, and the row's conversation never has what was decided while the other one ran; tell it again what it holds, or
/// all that the other row's conversation was told; or take a row that joins it later for one that it heard of.
#[test]
fn a_conversation_that_comes_back_is_told_what_was_decided_for_its_row() -> Outcome {
    let company = Company::open()?;
    company.plan(&PLAN.replace("dry-architect", "dry-developer"))?;
    company.begins("developer", "developer")?;
    company.decide("the page is blue", &["A"])?;
    company.decide("the log is short", &["B"])?;
    let works = |daemon: &Daemon, row: &str| -> Outcome {
        company.goes_on("developer", &format!("of-{row}"), &[row])?;
        daemon.works("local_developer", &[&company.work_on(row)])
    };
    let daemon = company.daemon()?;
    works(&daemon, "A")?;
    let both = ["the page is blue", "the log is short"];
    assert_eq!(daemon.new_for("developer")?, both);
    works(&daemon, "B")?;
    assert_eq!(daemon.new_for("developer")?, ["the log is short"]);
    company.decide("the page is round", &["A"])?;
    company.decide("the log is plain", &["B"])?;
    let news = ["the page is round", "the log is plain"];
    assert_eq!(daemon.new_for("developer")?, news);

    let daemon = company.daemon()?;
    works(&daemon, "A")?;
    let member: CompanySession = "local_developer".parse()?;
    assert_eq!(daemon.decisions.stopped(&member, HookRoom::hook())?, None);
    assert_eq!(daemon.new_for("developer")?, ["the page is round"]);
    assert_eq!(daemon.new_for("developer")?, [""; 0], "once");
    works(&daemon, "B")?;
    assert_eq!(daemon.new_for("developer")?, [""; 0], "it holds them");

    company.goes_on("developer", "of-A", &["A", "B"])?;
    let rows = ["A", "B"].map(|row| company.work_on(row));
    daemon.works("local_developer", &[&rows[0], &rows[1]])?;
    assert_eq!(
        daemon.new_for("developer")?,
        ["the log is short", "the log is plain"],
        "the row that joined"
    );
    Ok(())
}

/// Breaks: count what one message cannot hold, or cut a line of it; send the whole task's before the rows' own; send a text that
/// no hook can bring; or send it again.
#[test]
fn a_long_list_comes_whole_in_several_messages() -> Outcome {
    let company = Company::open()?;
    let long = "all is tested ".repeat(80);
    let long = long.trim();
    for _ in 0..20 {
        company.decide(long, &[])?;
    }
    company.decide("the page is blue", &["A"])?;
    for follows in [false, true] {
        let daemon = company.daemon()?;
        let member: CompanySession = "local_developer".parse()?;
        let sent = || -> Vec<String> {
            daemon.room.read(|mailroom| {
                let unread = mailroom.inbox(member.as_str()).unread();
                unread.map(|sent| sent.text.clone()).collect()
            })
        };
        let before = sent().len();
        if follows {
            let text = daemon.decisions.in_force(&member, HookRoom::hook())?;
            let text = text.ok_or("nothing is told")?;
            assert!(text.ends_with(&format!("in {before} messages.")), "{text}");
        } else {
            daemon.decisions.tell(&member)?;
        }
        let parts = sent().split_off(before);
        assert!(parts.len() > 1, "{}", parts.len());
        for part in &parts {
            assert!(
                part.encode_utf16().count() < HookRoom::KEPT,
                "{}",
                part.len()
            );
        }
        let all: Vec<String> = parts.iter().flat_map(|part| settled(part)).collect();
        assert_eq!(all.first().map(String::as_str), Some("the page is blue"));
        assert_eq!(all.iter().filter(|settles| *settles == long).count(), 20);
        daemon.decisions.tell(&member)?;
        assert_eq!(sent().len(), before + parts.len(), "once");
    }
    Ok(())
}

/// The notice and the line that records it are logged together, and the notice is a message like any other: one a hook
/// lost stays unread and comes again. Break: hand the text to the hook alone, and a lost one never comes.
#[test]
fn a_new_decision_comes_as_a_notice_of_the_watcher() -> Outcome {
    let company = Company::open()?;
    company.decide("the page is blue", &["A"])?;
    let daemon = company.daemon()?;
    let told = daemon.told("developer")?.ok_or("nothing is told")?;
    assert_eq!(
        (told.sender.as_str(), told.notice, told.wake),
        (WATCHER, true, Some(Wake::Ride))
    );
    let kept = company.daemon()?.room.read(|mailroom| {
        let unread = mailroom.inbox("local_developer").unread();
        unread.map(|sent| sent.id).collect::<Vec<_>>()
    });
    assert_eq!(kept, [told.id]);
    Ok(())
}

/// A decision that takes the place of another, for the whole task, reaches the owner of each open row once, and rings
/// nobody. Breaks: log it with `Wake::Now`; leave out what replaces another.
#[test]
fn a_decision_that_replaces_another_rides_to_each_owner_once() -> Outcome {
    let company = Company::open()?;
    company.decide("the page is blue", &["A"])?;
    let daemon = company.daemon()?;
    assert_eq!(daemon.new_for("developer")?, ["the page is blue"]);
    let whole = Level::Task {
        task: company.task.parse()?,
        rows: Vec::new(),
    };
    let draft = Draft {
        supersedes: Some("P-0001".parse()?),
        ..company.draft("all is plain now", Reach::of(whole, Ends::Task)?)?
    };
    company.record(draft, None)?;
    for key in ["developer", "architect"] {
        let told = daemon.told(key)?.ok_or("nothing is told")?;
        assert_eq!(settled(&told.text), ["all is plain now"]);
        assert!(!told.prompts(), "{key} is rung");
        assert_eq!(daemon.new_for(key)?, [""; 0]);
    }
    Ok(())
}

/// A look reads nothing but the store's journal until a write adds to it: a plan's edit comes with the next write.
/// Break: look at each post.
#[test]
fn a_look_reads_nothing_until_the_store_is_written() -> Outcome {
    let company = Company::open()?;
    company.decide("the log is short", &["B"])?;
    let daemon = company.daemon()?;
    assert_eq!(daemon.new_for("developer")?, [""; 0]);
    company.edit(&PLAN.replace("dry-architect", "dry-developer"))?;
    assert_eq!(daemon.new_for("developer")?, [""; 0]);
    company.decide("the log is plain", &["B"])?;
    assert_eq!(
        daemon.new_for("developer")?,
        ["the log is short", "the log is plain"]
    );
    Ok(())
}

/// A row given up and taken again brings its decisions again. Break: record no look that shows nothing.
#[test]
fn a_row_that_comes_back_brings_its_decisions_again() -> Outcome {
    let company = Company::open()?;
    company.decide("the page is blue", &["A"])?;
    let daemon = company.daemon()?;
    assert_eq!(daemon.new_for("developer")?, ["the page is blue"]);
    company.plan(&PLAN.replace("dry-developer", "dry-architect"))?;
    assert_eq!(daemon.new_for("developer")?, [""; 0]);
    company.plan(PLAN)?;
    assert_eq!(daemon.new_for("developer")?, ["the page is blue"]);
    Ok(())
}

/// The kind of a line is what an older co, which knows none such, reads past.
#[test]
fn the_line_names_the_member_the_log_s_length_and_its_rows() -> Outcome {
    let company = Company::open()?;
    company.decide("the page is blue", &["A"])?;
    company.daemon()?.new_for("developer")?;
    let log = fs::read_to_string(company.messages().join(CURRENT))?;
    let line = log.lines().last().ok_or("no line")?;
    let kept = format!(
        r#"{{"v": 1, "kind": "decisions_shown", "member": "local_developer", "up_to": 1, "rows": {{"{}": ["A"]}}, "wide": 1, "at": "#,
        company.task
    );
    assert!(line.starts_with(&kept), "{line}");
    let read: Record = serde_json::from_str(line)?;
    assert!(
        matches!(read, Record::DecisionsShown(shown) if shown.member == "local_developer")
    );
    Ok(())
}

/// Decisions for which only the stopped rows left no room come as a message. Break: count them as shown with the text that
/// leaves them out.
#[test]
fn decisions_without_room_beside_the_stopped_rows_come_as_a_message() -> Outcome {
    let company = Company::open()?;
    company.plan(&PLAN.replace("dry-architect", "dry-developer"))?;
    company.decide("the page is blue", &["A"])?;
    company.hold(&[format!("{}/A", company.task)])?;
    let daemon = company.daemon()?;
    let stopped = format!(
        "{}\nStopped, so do no work on them: {}/B.",
        *WORDS_DECIDE, company.task
    );
    let mut room = HookRoom::hook();
    assert!(room.take(&"x".repeat(HookRoom::KEPT - stopped.encode_utf16().count())));
    assert_eq!(daemon.in_force(room)?, Some(stopped));
    assert_eq!(daemon.new_for("developer")?, ["the page is blue"]);
    Ok(())
}
