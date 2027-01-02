//! `co memory read` on the binary: a waiting note read by an `sh` script standing in for claude, and where the ledger
//! then has it.

use std::{
    collections::BTreeMap,
    error::Error,
    fs,
    path::PathBuf,
    process::{
        Command,
        Output,
    },
    sync::Arc,
};

use co_cli::cmd::memory::own::OwnReader;
use co_core::{
    Approvals,
    At,
    Build,
    Config,
    Env,
    company::OWNER,
};
use co_fixtures::{
    Program as _,
    github::Repo as _,
};
use co_ledger::{
    Signature,
    decisions::{
        Decision,
        Ends,
        Kept,
        Ledger,
        Level,
        Message,
        Moment,
        OwnerAsked,
        Reach,
    },
    notes::{
        AnyOf,
        Checked,
        End,
        Ending,
        Event,
        Form,
        How,
        JUDGE,
        Move,
        Moving,
        Needed,
        Notes,
        On,
        Place,
        Program,
        Shown,
        Source,
        State,
        Topic,
        Touch,
        Without,
    },
};
use co_memory::finder::Purse;
use co_messages::{
    messages::{
        mailroom::{
            History,
            Mailroom,
        },
        record::{
            Record,
            Sent,
        },
        room::Room,
    },
    msg::acted::AskedAct,
};
use co_store::{
    log::LogRow as _,
    order::Subtask,
    store::Store,
};
use co_watch::{
    decided::JudgesDecisions as _,
    unjudged::{
        Reading,
        ReadsNotes as _,
    },
    unread::ComparesRows as _,
};
use serde::Deserialize;
use tempfile::TempDir;

use crate::ran::short_home;

/// What a session writes of a note whose program is not asked for and whose text stays.
const REST: &str = r#""program":"","say":"","changes":[]"#;
/// The ledger's log, and the time of its lines.
const LOG: &str = "tasks/notes/events.jsonl";
const AT: &str = "2026-12-22T14:00:00+00:00";

/// The message that a note rests on.
const MESSAGE: &str = "M-200001";

type Outcome<T = ()> = Result<T, Box<dyn Error>>;

/// A test store with one waiting note, a home, and a PATH whose claude prints a stream.
struct Desk {
    root: TempDir,
}

fn approvals() -> Outcome<Approvals> {
    Ok(Config::load(&Build::compiled())?.approvals)
}

/// What the stand-in's answer finds of a note that is new and worth keeping.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Found {
    Sound,
    /// It is no longer true.
    Outdated,
    /// Its moment does not fit.
    Misplaced,
    /// We have it already.
    Known,
}

/// What the reader finds of a note.
trait Stream {
    /// What the stand-in prints: one answered look-up, #1, and an answer that says this, with `rest` of its fields.
    fn stream(self, rest: &str) -> String;
}

impl Stream for Found {
    fn stream(self, rest: &str) -> String {
        let check = |holds: bool| format!(r#"{{"holds":{holds},"why":"w","proof":[1]}}"#);
        let (yes, new, today, fits) = (
            check(true),
            check(self != Found::Known),
            check(self != Found::Outdated),
            check(self != Found::Misplaced),
        );
        format!(
            r##"{{"type":"system","subtype":"init","tools":["mcp__look__read"]}}
{{"type":"user","message":{{"content":[{{"type":"tool_result","content":"#1\nfn run"}}]}}}}
{{"type":"result","result":"","total_cost_usd":0.1,"structured_output":{{"new":{new},"worth":{yes},"source":{yes},"today":{today},"decisions":{yes},"moment":{fits},"places":[],"event":"","topic":{{"topic":"waits","question":"Why does run hang?"}},{rest}}}}}"##
        )
    }
}

/// What the daemon reads notes by, and the messages it opens.
struct Own {
    reader: OwnReader,
    room: Arc<Room>,
}

impl Own {
    /// Over the store of `desk`, where `ada` wrote to `to` what the note of [`Desk::rests_on_message`] quotes, with the settings
    /// `reader` in place of the sample's where there are some.
    fn of(desk: &Desk, to: &str, reader: Option<&str>) -> Outcome<Own> {
        Own::over(desk, Own::sent(to)?, reader)
    }

    /// What `ada` wrote to `to`.
    fn sent(to: &str) -> Outcome<Sent> {
        Ok(Sent {
            id: MESSAGE.parse()?,
            at: AT.parse()?,
            sender: "local_ada".to_owned(),
            name: "ada".to_owned(),
            to: vec![to.to_owned()],
            address: to.to_owned(),
            text: "The cellar: wait(30)".to_owned(),
            files: Vec::new(),
            meeting: None,
            notice: true,
            no_deadline: false,
            answer: false,
            reply: None,
            moved_from: None,
            asks_back: false,
            acts: Vec::new(),
            follows: None,
            offer: false,
            wake: None,
            about: None,
            from: None,
            teller: None,
        })
    }

    /// The same with the message `sent`.
    fn over(desk: &Desk, sent: Sent, reader: Option<&str>) -> Outcome<Own> {
        let history = History {
            tasks: "9a8b7c".into(),
            log: Vec::new(),
        };
        let folder = desk.folder("home/messages");
        let room = Arc::new(Room::of(Mailroom::start(&folder, &history, AT.parse()?)?));
        room.add(vec![Record::Sent(sent)])?;
        let build = desk.folder("company/build");
        let shipped = Build::compiled();
        let build = match reader {
            None => shipped,
            Some(text) => {
                fs::create_dir_all(&build)?;
                desk.folder("company").init("main");
                for file in fs::read_dir(shipped.path())? {
                    let file = file?;
                    std::os::unix::fs::symlink(
                        file.path(),
                        build.join(file.file_name()),
                    )?;
                }
                let docs = shipped.path().with_file_name("docs");
                std::os::unix::fs::symlink(docs, desk.folder("company/docs"))?;
                fs::remove_file(build.join("reader.toml"))?;
                fs::write(build.join("reader.toml"), text)?;
                Build::at(build)
            }
        };
        let path = format!("{}:/bin:/usr/bin", desk.folder("bin").display());
        let env = Env(BTreeMap::from([
            ("CO_STORE".into(), desk.folder("tasks").into()),
            ("HOME".into(), desk.folder("home").into()),
            ("PATH".into(), path.into()),
        ]));
        Ok(Own {
            reader: OwnReader {
                store: Arc::new(Store::folder(desk.folder("tasks"))),
                build,
                env,
                room: Arc::clone(&room),
                purse: Purse::at(desk.folder("home/paid.json")),
            },
            room,
        })
    }

    /// The reading of the one note, whose writer is `local_dev-1`, claude printing `printed`.
    fn read(&self, desk: &Desk, printed: &str) -> Outcome<Reading> {
        fs::write(desk.folder("home/printed"), printed)?;
        let now = AT.parse::<At>()?.into();
        Ok(self
            .reader
            .read("N-0001".parse()?, Some("local_dev-1"), now))
    }
}

impl Desk {
    /// Makes the one note, waiting, rest on the message [`MESSAGE`].
    fn rests_on_message(&self) -> Outcome {
        let form = Form {
            source: Source::Message {
                id: MESSAGE.to_owned(),
                quote: "wait(30)".to_owned(),
            },
            ..Form::from(Desk::form("run waits 30 s.", Vec::new(), None)?)
        };
        self.wait(form.checked(&approvals()?)?)
    }

    fn open() -> Outcome<Desk> {
        Desk::with(None)
    }

    /// One whose note names what a program would do in its place.
    fn with(program: Option<Program>) -> Outcome<Desk> {
        // Under `/tmp`, so the daemon's socket path in it fits a socket address.
        let root = short_home();
        for folder in ["home/.claude/projects", "tasks/notes", "bin"] {
            fs::create_dir_all(root.path().join(folder))?;
        }
        root.path()
            .join("bin/claude")
            .script("#!/bin/sh\ncat > \"$HOME/asked\"\ncat \"$HOME/printed\"\n")?;
        let desk = Desk { root };
        desk.wait(Desk::form("run waits 30 s.", Vec::new(), program)?)?;
        Ok(desk)
    }

    /// Makes `form` the one note, waiting.
    fn wait(&self, form: Checked) -> Outcome {
        let (_, line) = Notes::default().add(form, "dev-1", None, AT.parse()?)?;
        Ok(fs::write(self.folder(LOG), format!("{}\n", line.line()?))?)
    }

    /// The event that the notes of [`Desk::form`] name.
    fn event(&self) -> Outcome<Option<Event>> {
        let form = Form::from(Desk::form("run waits 30 s.", Vec::new(), None)?);
        Ok(match form.needed {
            Needed::Event(event) => Some(event),
            Needed::Topic(_) => None,
        })
    }

    /// Makes the one note, waiting, say in words when it matters, with `event` beside it.
    fn says_when(&self, event: Option<Event>) -> Outcome {
        let form = Form {
            needed: Needed::Topic(Topic::when("when a run seems to hang")),
            ..Form::from(Desk::form("It waits 30 s.", Vec::new(), None)?)
        };
        self.wait(form.checked(&approvals()?)?)?;
        let Some(event) = event else {
            return Ok(());
        };
        let mut lines = fs::read_to_string(self.folder(LOG))?;
        let signature = Signature {
            by: "dev-1",
            at: AT.parse()?,
        };
        let (_, line) = lines.parse::<Notes>()?.give_moment(
            "N-0001".parse()?,
            event,
            signature,
            &approvals()?,
        )?;
        lines.push_str(&line.line()?);
        lines.push('\n');
        Ok(fs::write(self.folder(LOG), lines)?)
    }

    /// A sound note that says `text` and what `program` would do in its place.
    fn form(
        text: &str,
        touches: Vec<Touch>,
        program: Option<Program>,
    ) -> Outcome<Checked> {
        let form = Form {
            text: text.parse()?,
            needed: Needed::Event(Event {
                on: On::Call,
                has: vec![AnyOf::try_from(vec!["co run".to_owned()])?],
                lacks: Vec::new(),
                command: Vec::new(),
                seen: Shown::Unshown {
                    why: "nobody saw it".to_owned(),
                },
            }),
            program,
            without: Without::Unshown {
                why: "nobody saw it".to_owned(),
            },
            source: Source::File {
                repository: "o/tool".parse().expect("a repo"),
                path: "src/run.rs".to_owned(),
                quote: "wait(30)".to_owned(),
            },
            learned_in: None,
            touches,
            roles: Vec::new(),
            repositories: Vec::new(),
        };
        Ok(form.checked(&approvals()?)?)
    }

    fn folder(&self, name: &str) -> PathBuf {
        self.root.path().join(name)
    }

    /// Makes N-0001 live, and adds N-0002, which says `text` and replaces it.
    fn replace(&self, text: &str) -> Outcome {
        let old = "N-0001".parse()?;
        let mut lines = fs::read_to_string(self.folder(LOG))?;
        let live = Move::Live {
            topic: None,
            found: None,
            text: None,
        };
        let (_, line) = lines.parse::<Notes>()?.move_to(
            old,
            Moving {
                to: live,
                because: "read",
            },
            Signature {
                by: "reader",
                at: AT.parse()?,
            },
            &approvals()?,
        )?;
        lines.push_str(&line.line()?);
        lines.push('\n');
        let touches = vec![Touch {
            how: How::Replaces,
            what: "N-0001".parse()?,
        }];
        let (_, line) = lines.parse::<Notes>()?.add(
            Desk::form(text, touches, None)?,
            "dev-2",
            None,
            AT.parse()?,
        )?;
        lines.push_str(&line.line()?);
        lines.push('\n');
        Ok(fs::write(self.folder(LOG), lines)?)
    }

    fn read(&self, printed: &str) -> Outcome<Output> {
        self.read_note("N-0001", printed)
    }

    /// `co memory read <note>`, claude printing `printed`.
    fn read_note(&self, note: &str, printed: &str) -> Outcome<Output> {
        fs::write(self.folder("home/printed"), printed)?;
        Ok(Command::new(env!("CARGO_BIN_EXE_co"))
            .args(["memory", "read", note])
            .env_clear()
            .env("CO_STORE", self.folder("tasks"))
            .env("HOME", self.folder("home"))
            .env(
                "PATH",
                format!("{}:/bin:/usr/bin", self.folder("bin").display()),
            )
            .env("CLAUDE_CODE_HOST_SESSION_ID", "local_desk")
            .output()?)
    }

    /// The note's state, and why it moved there.
    fn note(&self) -> Outcome<(State, Option<String>)> {
        let notes = Notes::of(&Store::folder(self.folder("tasks")))?;
        let standing = notes.note("N-0001".parse()?)?;
        Ok((
            standing.state,
            standing.moved.as_ref().map(|moved| moved.because.clone()),
        ))
    }
}

#[test]
fn a_note_that_passes_goes_live_and_one_that_does_not_ends_with_the_reason() -> Outcome {
    let desk = Desk::open()?;
    let done = desk.read(
        &Found::Sound
            .stream(r#""program":"co run: print the wait.","say":"","changes":[]"#),
    )?;
    assert_eq!(done.status.code(), Some(0), "{done:?}");
    assert_eq!(
        String::from_utf8(done.stdout)?,
        "N-0001 is live\nA program could take its place: co run: print the wait.\n"
    );
    assert_eq!(desk.note()?.0, State::Live);
    assert!(fs::read_to_string(desk.folder("home/asked"))?.contains("run waits 30 s."));
    // A second reading finds nothing to judge, and starts no session.
    fs::remove_file(desk.folder("home/asked"))?;
    assert_eq!(desk.read("")?.status.code(), Some(1));
    assert!(!desk.folder("home/asked").exists());

    let desk = Desk::open()?;
    let rest = r#""program":"","say":"src/run.rs waits 60 s.","changes":[]"#;
    let done = desk.read(&Found::Outdated.stream(rest))?;
    assert_eq!(done.status.code(), Some(0), "{done:?}");
    let (state, because) = desk.note()?;
    assert_eq!(state, State::Ended(End::Moved(Ending::Refused)));
    assert_eq!(because.as_deref(), Some("src/run.rs waits 60 s."));
    Ok(())
}

/// What the reader is given of a note, as far as the tests read it.
#[derive(Deserialize)]
struct Given {
    have: Vec<Opened>,
    opened: Vec<Opened>,
}

/// One text of it.
#[derive(Deserialize)]
struct Opened {
    text: String,
}

/// The reader sees the decision a note rests on with all of the owner's words, and not among what we have already. A note on one
/// that stays with a closed task's members is turned away before any session reads it. Break: hand it to the reader; or show it
/// the first line of the words alone.
#[test]
fn a_closed_tasks_decision_stays_out_of_the_reader_s_prompt() -> Outcome {
    const LAST: &str = "attic stays open";
    let desk = Desk::open()?;
    fs::create_dir_all(desk.folder("tasks/decisions"))?;
    for (task, shown) in [("", true), ("T-0008", false)] {
        let decision = Decision {
            id: "P-0001".parse()?,
            at: AT.parse()?,
            said: "2026-12-20".parse()?,
            words: format!("{}\nbut the {LAST}", "Ask the cook first. ".repeat(20)),
            settles: "the cellar key".to_owned(),
            task: Some(task.to_owned()).filter(|task| !task.is_empty()),
            source: "chat:1".parse()?,
            supersedes: None,
            owes_word: false,
            reach: None,
            keeps: None,
            wanted: None,
            parts: Default::default(),
            named: Vec::new(),
            word: None,
            message: None,
            question: None,
            by: None,
            asked: None,
        };
        fs::write(
            desk.folder("tasks/decisions/events.jsonl"),
            decision.log_line().line()? + "\n",
        )?;
        let form = Form {
            source: Source::Decision {
                id: "P-0001".parse()?,
            },
            ..Form::from(Desk::form("run waits 30 s.", Vec::new(), None)?)
        };
        desk.wait(form.checked(&approvals()?)?)?;
        let done =
            desk.read(&Found::Sound.stream(r#""program":"","say":"","changes":[]"#))?;
        assert_eq!(done.status.code(), Some(0), "{done:?}");
        let asked = fs::read_to_string(desk.folder("home/asked")).unwrap_or_default();
        assert_eq!(asked.contains("the cellar key"), shown, "{asked}");
        if shown {
            let asked: Given = serde_json::from_str(&asked)?;
            let told = |parts: &[Opened]| {
                parts
                    .iter()
                    .any(|part| part.text.contains("the cellar key"))
            };
            assert!(told(&asked.opened), "its source is there to judge it by");
            let whole = asked.opened.iter().any(|part| part.text.contains(LAST));
            assert!(whole, "the owner's words are there to their end");
            assert!(!told(&asked.have), "its own source is no double of it");
        }
        assert_eq!(desk.note()?.0 == State::Live, shown);
        if shown {
            fs::remove_file(desk.folder("home/asked"))?;
        } else {
            assert_eq!(asked, "", "no session began");
        }
    }
    Ok(())
}

#[test]
fn a_half_right_note_goes_live_with_the_reader_s_text_and_its_writer_sees_both() -> Outcome
{
    let desk = Desk::open()?;
    let rest = r#""program":"","say":"src/run.rs waits 60 s.","changes":[{"was":"30 s","now":"60 s","proof":1,"quote":"fn run"}],"same":{"holds":true,"why":"w","proof":[]}"#;
    let done = desk.read(&Found::Outdated.stream(rest))?;

    assert_eq!(done.status.code(), Some(0), "{done:?}");
    let said = String::from_utf8(done.stdout)?;
    assert!(
        said.contains("run waits 30 s.") && said.contains("run waits 60 s."),
        "{said}"
    );
    let notes = Notes::of(&Store::folder(desk.folder("tasks")))?;
    let shown = notes.note("N-0001".parse()?)?;
    assert_eq!(
        (shown.state, shown.note.form.text.to_string()),
        (State::Live, "run waits 60 s.".to_owned())
    );
    Ok(())
}

/// Break: drop the reader's topic, and the question finds nothing.
#[test]
fn a_live_note_is_found_by_its_reader_s_question_too() -> Outcome {
    let desk = Desk::open()?;
    desk.wait(Desk::form("It waits 30 s.", Vec::new(), None)?)?;

    let done =
        desk.read(&Found::Sound.stream(r#""program":"","say":"","changes":[]"#))?;
    assert_eq!(done.status.code(), Some(0), "{done:?}");
    let notes = Notes::of(&Store::folder(desk.folder("tasks")))?;
    let found = notes.answering("Why does it hang?");
    assert_eq!(found.len(), 1);
    assert!(found[0].event().is_some(), "its event stands");
    Ok(())
}

/// Break: call no `note_tasks` when a note goes live, and nobody is asked to build the program.
#[test]
fn a_live_note_a_program_could_replace_gets_its_plan_row() -> Outcome {
    let desk = Desk::with(Some(Program {
        command: "co run".to_owned(),
        does: "Print the wait.".to_owned(),
    }))?;
    let task = Build::compiled()
        .notes_task()?
        .ok_or("no task for the rows")?;
    let folder = desk.folder("tasks").join(task);
    let plan = folder.join("plan.md");
    fs::create_dir_all(&folder)?;
    fs::write(folder.join("events.jsonl"), "")?;
    fs::write(&plan, "# Plan\n")?;
    let done =
        desk.read(&Found::Sound.stream(r#""program":"","say":"","changes":[]"#))?;

    assert_eq!(done.status.code(), Some(0), "{done:?}");
    let written = fs::read_to_string(&plan)?;
    assert!(
        written.contains("free (developer)") && written.contains("N-0001"),
        "{written}\n{done:?}"
    );
    Ok(())
}

/// An event decides of a note that nothing else brings. Beside a sentence it is an extra: turned down, it falls, the note goes
/// live by its words, and the writer hears why. Breaks: let a note live that has nothing left; or turn away the other.
#[test]
fn an_event_turned_down_ends_only_a_note_without_words() -> Outcome {
    let rest = r#""program":"","say":"","changes":[]"#;
    let desk = Desk::open()?;
    let done = desk.read(&Found::Misplaced.stream(rest))?;
    assert_eq!(done.status.code(), Some(0), "{done:?}");
    let (state, because) = desk.note()?;
    assert_eq!(state, State::Ended(End::Moved(Ending::Refused)));
    assert_eq!(
        because.as_deref(),
        Some("Its event does not bring it when it is needed: w")
    );

    for event in [None, desk.event()?] {
        let has_event = event.is_some();
        desk.says_when(event)?;
        let done = desk.read(&Found::Misplaced.stream(rest))?;
        assert_eq!(done.status.code(), Some(0), "{done:?}");
        let fell = match has_event {
            true => "Its event fell, and its `when` finds it: w\n",
            false => "",
        };
        assert_eq!(
            String::from_utf8(done.stdout)?,
            format!("N-0001 is live\n{fell}")
        );
        let asked = fs::read_to_string(desk.folder("home/asked"))?;
        assert_eq!(asked.contains("co run"), has_event, "the event it judges");
        let notes = Notes::of(&Store::folder(desk.folder("tasks")))?;
        let live = notes.live().next().ok_or("it is not live")?;
        assert_eq!(live.event(), None);
        for question in ["when a run seems to hang", "Why does run hang?"] {
            assert_eq!(notes.answering(question).len(), 1, "{question}");
        }
    }
    Ok(())
}

/// Without an event, a note that says what we have ends. Break: let it live by its words.
#[test]
fn a_note_we_have_already_lives_by_its_event_alone() -> Outcome {
    let desk = Desk::open()?;
    for (event, lives) in [(None, false), (desk.event()?, true)] {
        desk.says_when(event)?;
        let rest = r#""program":"","say":"","changes":[]"#;
        let done = desk.read(&Found::Known.stream(rest))?;
        assert_eq!(done.status.code(), Some(0), "{done:?}");
        let (state, because) = desk.note()?;
        assert_eq!(state == State::Live, lives, "{because:?}");
        if !lives {
            assert_eq!(because.as_deref(), Some("We have it already: w"));
        }
    }
    Ok(())
}

/// A call on a copy of the store is logged with that store's own files. Break: log it in the work folder, among the company's.
#[test]
fn a_call_on_a_copy_is_logged_apart() -> Outcome {
    const CONVERSATION: &str = "0f0e0d0c-0b0a-4908-8706-050403020100";
    let desk = Desk::open()?;
    let chats = desk.folder("home/.claude/projects/-w");
    fs::create_dir_all(&chats)?;
    fs::write(chats.join(format!("{CONVERSATION}.jsonl")), "")?;
    fs::write(desk.folder("body"), "A wait ends at 30 s.")?;
    let done = Command::new(env!("CARGO_BIN_EXE_co"))
        .args(["memory", "propose", "--body-file"])
        .arg(desk.folder("body"))
        .env("CO_STORE", desk.folder("tasks"))
        .env("HOME", desk.folder("home"))
        .env("CLAUDE_CODE_HOST_SESSION_ID", "local_desk")
        .env("CLAUDE_CODE_SESSION_ID", CONVERSATION)
        .output()?;
    assert_eq!(done.status.code(), Some(0), "{done:?}");
    let mut logs = Vec::new();
    let mut folders = vec![desk.folder("home")];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder)? {
            let path = entry?.path();
            if path.is_dir() {
                folders.push(path);
            } else if path.ends_with("memory/proposed.jsonl") {
                logs.push(path);
            }
        }
    }
    assert_eq!(logs.len(), 1, "{logs:?}");
    assert!(
        logs[0].starts_with(desk.folder("home/.local/state")),
        "{logs:?}"
    );
    Ok(())
}

/// Nobody can say whether a message is of a closed task while the daemon is silent, so the note waits. Break: read on, and the
/// reader is shown it.
#[test]
fn a_note_on_a_message_that_nobody_can_read_waits() -> Outcome {
    let desk = Desk::open()?;
    let form = Form {
        source: Source::Message {
            id: "M-0001".to_owned(),
            quote: "it waits".to_owned(),
        },
        ..Form::from(Desk::form("run waits 30 s.", Vec::new(), None)?)
    };
    desk.wait(form.checked(&approvals()?)?)?;
    let done =
        desk.read(&Found::Sound.stream(r#""program":"","say":"","changes":[]"#))?;
    assert_eq!(done.status.code(), Some(1), "{done:?}");
    assert_eq!(desk.note()?.0, State::Waiting);
    assert!(!desk.folder("home/asked").exists());
    Ok(())
}

#[test]
fn a_reading_without_a_verdict_leaves_the_note_waiting() -> Outcome {
    let desk = Desk::open()?;
    let done = desk.read(
        r#"{"type":"system","tools":["mcp__look__read"]}
{"type":"result","result":"overloaded","total_cost_usd":0}"#,
    )?;

    assert_eq!(done.status.code(), Some(1), "{done:?}");
    let said = String::from_utf8(done.stderr)?;
    assert!(
        said.contains("N-0001 stays waiting") && said.contains("overloaded"),
        "{said}"
    );
    assert_eq!(desk.note()?.0, State::Waiting);
    Ok(())
}

#[test]
fn a_note_ends_the_one_it_replaces_only_once_the_reader_saw_that_one_and_says_yes()
-> Outcome {
    let desk = Desk::open()?;
    desk.replace("run waits 60 s.")?;
    let state = |note: &str| -> Outcome<State> {
        let notes = Notes::of(&Store::folder(desk.folder("tasks")))?;
        Ok(notes.note(note.parse()?)?.state)
    };

    let rest = r#""program":"","say":"","changes":[]"#;
    let done = desk.read_note("N-0002", &Found::Sound.stream(rest))?;
    assert_eq!(done.status.code(), Some(1), "{done:?}");
    assert!(fs::read_to_string(desk.folder("home/asked"))?.contains("run waits 30 s."));
    assert_eq!(
        (state("N-0001")?, state("N-0002")?),
        (State::Live, State::Waiting)
    );

    let yes = format!(r#"{rest},"replaces":{{"holds":true,"why":"w","proof":[]}}"#);
    let done = desk.read_note("N-0002", &Found::Sound.stream(&yes))?;
    assert_eq!(done.status.code(), Some(0), "{done:?}");
    let new = "N-0002".parse()?;
    assert_eq!(
        (state("N-0001")?, state("N-0002")?),
        (State::Ended(End::Replaced(new)), State::Live)
    );
    Ok(())
}

/// Nothing of a closed task reaches a reader by an event or by a step of the session that the note quotes. Breaks: look at the
/// form alone; or at the quoted words alone.
#[test]
fn a_note_that_shows_a_closed_task_elsewhere_reaches_no_reader() -> Outcome {
    const CONVERSATION: &str = "0f0e0d0c-0b0a-4908-8706-050403020100";
    let desk = Desk::open()?;
    let chats = desk.folder("home/.claude/projects/-w");
    fs::create_dir_all(&chats)?;
    let steps = r#"{"type":"assistant","uuid":"asked","message":{"content":[{"type":"tool_use","id":"c","name":"Bash","input":{"command":"cat T-0008/plan.md"}}]}}
{"type":"user","uuid":"read","message":{"content":[{"type":"tool_result","tool_use_id":"c","content":"the key lies below"}]}}
"#;
    fs::write(chats.join(format!("{CONVERSATION}.jsonl")), steps)?;
    let mut event = desk.event()?.ok_or("no event")?;
    event.lacks = vec!["T-0008".to_owned()];
    desk.says_when(Some(event))?;
    let by_event = fs::read_to_string(desk.folder(LOG))?;
    let quoting = Form {
        source: Source::Session(Place {
            session: CONVERSATION.to_owned(),
            entry: "read".to_owned(),
            quote: "the key lies below".to_owned(),
        }),
        ..Form::from(Desk::form("It lies below.", Vec::new(), None)?)
    };
    desk.wait(quoting.checked(&approvals()?)?)?;
    let by_step = fs::read_to_string(desk.folder(LOG))?;
    for log in [by_event, by_step] {
        fs::write(desk.folder(LOG), log)?;
        let done = desk.read(&Found::Sound.stream(REST))?;
        assert_eq!(done.status.code(), Some(0), "{done:?}");
        assert_eq!(desk.note()?.0, State::Ended(End::Moved(Ending::Refused)));
        assert!(!desk.folder("home/asked").exists(), "no session began");
    }
    let form =
        "text: It lies below.\nwhen: I go down\nproof: session: the key lies below\n";
    fs::write(desk.folder("body"), form)?;
    let done = Command::new(env!("CARGO_BIN_EXE_co"))
        .args(["memory", "propose", "--body-file"])
        .arg(desk.folder("body"))
        .env("CO_STORE", desk.folder("tasks"))
        .env("HOME", desk.folder("home"))
        .env("CLAUDE_CODE_HOST_SESSION_ID", "local_desk")
        .env("CLAUDE_CODE_SESSION_ID", CONVERSATION)
        .output()?;
    assert_eq!(done.status.code(), Some(1), "{done:?}");
    let said = String::from_utf8(done.stderr)?;
    let which = "holds \"the key lies below\" names it: quote another place";
    assert!(said.contains(which) && !said.contains("T-0008"), "{said}");
    Ok(())
}

/// The reader's word counts for the event that it read. Break: move the note whatever stands there by then.
#[test]
fn a_note_that_got_another_event_meanwhile_waits() -> Outcome {
    let desk = Desk::open()?;
    let first = desk.event()?.ok_or("no event")?;
    let mut other = first.clone();
    other.lacks = vec!["a dry run".to_owned()];
    desk.says_when(Some(other.clone()))?;
    fs::copy(desk.folder(LOG), desk.folder("home/later"))?;
    desk.says_when(Some(first))?;
    desk.folder("bin/claude").script(&format!(
        "#!/bin/sh\ncat > /dev/null\ncp \"$HOME/later\" '{}'\ncat \"$HOME/printed\"\n",
        desk.folder(LOG).display()
    ))?;
    for found in [Found::Sound, Found::Misplaced] {
        let done = desk.read(&found.stream(REST))?;
        assert_eq!(done.status.code(), Some(1), "{done:?}");
        let said = String::from_utf8(done.stderr)?;
        assert!(said.contains("got another event"), "{said}");
        let notes = Notes::of(&Store::folder(desk.folder("tasks")))?;
        let waits = notes.waiting().next().ok_or("it does not wait")?;
        assert_eq!(waits.event(), Some(&other));
        desk.says_when(desk.event()?)?;
    }
    Ok(())
}

/// A member whose conversation was given two rows of a closed task, or a review of its request, keeps no note of it. Breaks: go by
/// the one action that a conversation was begun for; or by the words of its key.
#[test]
fn whoever_works_on_a_closed_task_in_any_way_is_asked_nothing() -> Outcome {
    const CONVERSATION: &str = "0f0e0d0c-0b0a-4908-8706-050403020100";
    let desk = Desk::open()?;
    let chats = desk.folder("home/.claude/projects/-w");
    fs::create_dir_all(&chats)?;
    fs::write(chats.join(format!("{CONVERSATION}.jsonl")), "")?;
    fs::write(desk.folder("body"), "It stays dry.")?;
    for (task, pull) in [("T-0008", 7), ("T-0001", 8)] {
        let folder = desk.folder("tasks").join(task);
        fs::create_dir_all(&folder)?;
        let log = format!(
            r#"{{"v": 1, "at": "{AT}", "kind": "created", "session": "local_lead", "title": "A task", "repos": ["ada/company"]}}
{{"v": 1, "at": "{AT}", "kind": "pr", "session": "local_lead", "url": "https://github.com/ada/company/pull/{pull}", "author": ""}}
"#
        );
        fs::write(folder.join("events.jsonl"), log)?;
    }
    fs::create_dir_all(desk.folder("tasks/staff"))?;
    for (actions, code) in [
        (["work/T-0008/Cellar", "work/T-0008/Roof"], 1),
        (["work/T-0001/Menu", "review/ada/company#7"], 1),
        (["work/T-0001/Menu", "review/ada/company#8"], 0),
    ] {
        let actions = actions.map(|action| format!("developer/{action}"));
        let staff = format!(
            r#"{{"v": 1, "kind": "hired", "at": "{AT}", "session": "local_desk", "name": "dev-1", "role": "developer"}}
{{"v": 1, "kind": "began", "at": "{AT}", "session": "local_desk", "conversation": "{CONVERSATION}", "empty": true}}
{{"v": 1, "kind": "holds", "at": "{AT}", "session": "local_desk", "conversation": "{CONVERSATION}", "actions": {actions:?}}}
"#
        );
        fs::write(desk.folder("tasks/staff/events.jsonl"), staff)?;
        let done = Command::new(env!("CARGO_BIN_EXE_co"))
            .args(["memory", "propose", "--body-file"])
            .arg(desk.folder("body"))
            .env("CO_STORE", desk.folder("tasks"))
            .env("HOME", desk.folder("home"))
            .env("CLAUDE_CODE_HOST_SESSION_ID", "local_desk")
            .env("CLAUDE_CODE_SESSION_ID", CONVERSATION)
            .output()?;
        assert_eq!(done.status.code(), Some(code), "{actions:?}: {done:?}");
        let said = String::from_utf8(done.stderr)?;
        assert_eq!(said.contains("stay with its members"), code == 1, "{said}");
    }
    Ok(())
}

/// The daemon opens every message, its writer only their own. Breaks: open it by the rights of a member, and the note waits for
/// good; write the reader's words into the log, which more may read than the message; or tell them to a writer who may not open it.
#[test]
fn the_daemon_reads_a_note_that_rests_on_a_message_and_tells_who_may_open_it() -> Outcome
{
    let rest = r#""program":"","say":"The cellar waits 60 s.","changes":[]"#;
    for (to, opens) in [("local_dev-1", true), ("local_bob", false)] {
        let desk = Desk::open()?;
        desk.rests_on_message()?;
        let own = Own::of(&desk, to, None)?;
        let Reading::Done(said) = own.read(&desk, &Found::Outdated.stream(rest))? else {
            return Err("it is read".into());
        };
        let asked = fs::read_to_string(desk.folder("home/asked"))?;
        assert!(asked.contains("The cellar: wait(30)"), "{asked}");
        assert!(said.starts_with("N-0001 is turned away"), "{said}");
        assert_eq!(said.contains("60 s"), opens, "{said}");
        let (state, because) = desk.note()?;
        assert_eq!(state, State::Ended(End::Moved(Ending::Refused)));
        let because = because.ok_or("a reason")?;
        assert!(
            because.contains(MESSAGE) && !because.contains("60 s"),
            "{because}"
        );
        assert!(own.room.message(MESSAGE.parse()?)?.is_some());
    }
    Ok(())
}

/// Breaks: let a text go live that the reader put right by a message its writer may not open; or keep the reader's topic, which is
/// its words too.
#[test]
fn what_the_reader_writes_by_a_message_the_writer_may_not_open_stays_out_of_the_note()
-> Outcome {
    let mended = r#""program":"","say":"It waits 60 s.","changes":[{"was":"30 s","now":"60 s","proof":1,"quote":"fn run"}],"same":{"holds":true,"why":"w","proof":[]}"#;
    let desk = Desk::open()?;
    desk.rests_on_message()?;
    let own = Own::of(&desk, "local_bob", None)?;
    let read = own.read(&desk, &Found::Outdated.stream(mended))?;
    assert!(matches!(read, Reading::Done(_)), "{read:?}");
    assert_eq!(desk.note()?.0, State::Ended(End::Moved(Ending::Refused)));
    assert!(!fs::read_to_string(desk.folder(LOG))?.contains("60 s"));

    let desk = Desk::open()?;
    desk.rests_on_message()?;
    let own = Own::of(&desk, "local_bob", None)?;
    own.read(&desk, &Found::Sound.stream(REST))?;
    assert_eq!(desk.note()?.0, State::Live);
    assert!(!fs::read_to_string(desk.folder(LOG))?.contains("Why does run hang?"));
    Ok(())
}

/// A reading takes its whole price before it begins and gives back what it did not cost. Breaks: read without `dollars_a_day`;
/// begin one past it; count none that failed; or count a reading whole that cost a tenth.
#[test]
fn the_daemon_reads_within_the_dollars_of_a_day() -> Outcome {
    let settings = |day: &str| {
        format!("model = \"claude-opus-5-6\"\ndollars = 1.0\n{day}[repositories]\n")
    };
    let desk = Desk::open()?;
    let off = Own::of(&desk, "local_dev-1", Some(&settings("")))?;
    assert_eq!(off.read(&desk, "")?, Reading::Off);
    let file = desk.folder("company/build/reader.toml");
    for wrong in [settings("dollars_a_day = 0.5\n"), "dollars = ".to_owned()] {
        fs::write(&file, wrong)?;
        let stopped = off.read(&desk, "")?;
        assert!(matches!(stopped, Reading::Stopped(_)), "{stopped:?}");
    }
    fs::remove_file(file)?;
    assert_eq!(off.read(&desk, "")?, Reading::Off, "no reader is set up");
    assert!(!desk.folder("home/asked").exists());

    let desk = Desk::open()?;
    let own = Own::of(
        &desk,
        "local_dev-1",
        Some(&settings("dollars_a_day = 1.95\n")),
    )?;
    let sound = Found::Sound.stream(REST);
    let read = own.read(&desk, &sound)?;
    assert!(matches!(read, Reading::Done(_)), "{read:?}");
    // A tenth of a dollar is gone, so another whole one fits; what never said its price counts whole.
    desk.wait(Desk::form("run waits 30 s.", Vec::new(), None)?)?;
    let silent = own.read(&desk, "")?;
    assert!(matches!(silent, Reading::Failed(_)), "{silent:?}");
    assert_eq!(desk.note()?.0, State::Waiting);
    assert_eq!(own.read(&desk, &sound)?, Reading::Spent);
    Ok(())
}

/// A claude that does not start was paid nothing. Break: count the reading or the judgement as if it had cost all, and the day has
/// no whole reading left.
#[test]
fn a_claude_that_does_not_start_costs_the_day_nothing() -> Outcome {
    let settings = "model = \"claude-opus-5-6\"\ndollars = 1.0\ndollars_a_day = 1.0\n\
                    [decided]\nfrom = \"2026-12-22T00:00:00Z\"\ndollars = 0.1\n[repositories]\n";
    let desk = Desk::open()?;
    desk.decides()?;
    let own = Own::of(&desk, "local_dev-1", Some(settings))?;
    let (claude, away) = (desk.folder("bin/claude"), desk.folder("bin/away"));
    fs::rename(&claude, &away)?;
    for stopped in [own.judge(&desk, "")?, own.read(&desk, "")?] {
        assert!(matches!(stopped, Reading::Stopped(_)), "{stopped:?}");
    }
    fs::rename(&away, &claude)?;
    let read = own.read(&desk, &Found::Sound.stream(REST))?;
    assert!(matches!(read, Reading::Done(_)), "{read:?}");
    Ok(())
}

/// Breaks: judge a message by its words and its address alone, and one that was sent from the work on a closed task, is about it, asks
/// for an act on it or lay there before is handed to the reader.
#[test]
fn a_message_of_a_closed_task_s_work_reaches_no_reader() -> Outcome {
    let about = Sent {
        about: Some("T-0008/Key".parse()?),
        ..Own::sent("local_dev-1")?
    };
    let from = Sent {
        from: Some("developer/work/T-0008/Key".parse()?),
        ..Own::sent("local_dev-1")?
    };
    let lay_at = Sent {
        moved_from: Some("developer/work/T-0008/Key".to_owned()),
        ..Own::sent("local_dev-1")?
    };
    let asks = |act| -> Outcome<Sent> {
        Ok(Sent {
            acts: vec![act],
            ..Own::sent("local_dev-1")?
        })
    };
    let take = asks(AskedAct::Take("T-0008/Key".parse()?))?;
    let end = asks(AskedAct::End("T-0008/Key".parse()?))?;
    for sent in [about, from, lay_at, take, end] {
        let desk = Desk::open()?;
        desk.rests_on_message()?;
        let own = Own::over(&desk, sent, None)?;
        let read = own.read(&desk, &Found::Sound.stream(REST))?;
        assert!(matches!(read, Reading::Done(_)), "{read:?}");
        assert!(!desk.folder("home/asked").exists(), "no session began");
        assert_eq!(desk.note()?.0, State::Ended(End::Moved(Ending::Refused)));
    }
    Ok(())
}

/// What claude says as it ends without an answer may quote what it was shown. Breaks: hand those words on where the note rests on a
/// message; leave them out of every other one; or take what the vendor refuses every
/// session, such as at the account's limit, for the failure of one note.
#[test]
fn a_failed_reading_tells_no_word_that_may_be_of_a_message() -> Outcome {
    let ends = |more: &str| {
        format!(
            r#"{{"type":"system","subtype":"init","tools":["mcp__look__read"]}}
{{"type":"result",{more}"result":"The cellar: wait(30) is unclear","total_cost_usd":0.1}}"#
        )
    };
    for on_message in [true, false] {
        let desk = Desk::open()?;
        if on_message {
            desk.rests_on_message()?;
        }
        let own = Own::of(&desk, "local_dev-1", None)?;
        let Reading::Failed(why) = own.read(&desk, &ends(""))? else {
            return Err("it failed".into());
        };
        assert_eq!(why.contains("cellar"), !on_message, "{why}");
        assert_eq!(why.contains(MESSAGE), on_message, "{why}");
        for (status, stops_all) in [
            (400, false),
            (401, true),
            (404, true),
            (429, true),
            (529, true),
        ] {
            let refused =
                ends(&format!(r#""is_error":true,"api_error_status":{status},"#));
            let (why, all) = match own.read(&desk, &refused)? {
                Reading::Stopped(why) => (why, true),
                Reading::Failed(why) => (why, false),
                other => return Err(format!("{status}: {other:?}").into()),
            };
            assert_eq!(all, stops_all, "{status}: {why}");
            assert_eq!(why.contains("cellar"), !on_message, "{why}");
        }
        assert_eq!(desk.note()?.0, State::Waiting);
    }
    Ok(())
}

/// What a judging prints that says a decision is a yes, or none to use again.
fn judged(is_yes: bool) -> String {
    let rest = match is_yes {
        true => {
            r#""reuse":true,"no":"","text":"No release on Fridays.","when":"You plan a release.""#
        }
        false => r#""reuse":false,"no":"built","text":"","when":"""#,
    };
    format!(
        r#"{{"type":"result","result":"","total_cost_usd":0.02,"structured_output":{{"why":"it stands",{rest},"roles":[],"repositories":[]}}}}"#
    )
}

impl Desk {
    /// Records P-0001, which holds for a repository until another replaces it.
    fn decides(&self) -> Outcome {
        self.decides_on(None, None)
    }

    /// The same, said in `message` as an answer to `question`.
    fn decides_on(
        &self,
        message: Option<Message>,
        question: Option<OwnerAsked>,
    ) -> Outcome {
        let level = Level::Repository("ada/company".parse()?);
        let decision = Decision {
            owes_word: false,
            id: "P-0001".parse()?,
            at: AT.parse()?,
            said: "2026-12-20".parse()?,
            words: message
                .as_ref()
                .map_or("never on a Friday", |message| &message.text)
                .to_owned(),
            settles: "No release on Fridays".to_owned(),
            task: None,
            source: "chat:1".parse()?,
            supersedes: None,
            reach: Some(Reach::of(level, Ends::Replaced)?),
            keeps: None,
            wanted: None,
            parts: Default::default(),
            named: Vec::new(),
            word: None,
            message: message.as_ref().map(|message| message.id.clone()),
            question,
            by: None,
            asked: None,
        };
        fs::create_dir_all(self.folder("tasks/decisions"))?;
        let mut line = decision.log_line().line()? + "\n";
        if let Some(kept) = message.and_then(|message| Ledger::default().keep(&message)) {
            line += &(kept.line()? + "\n");
        }
        Ok(fs::write(
            self.folder("tasks/decisions/events.jsonl"),
            line,
        )?)
    }

    /// Whether P-0001 is to be judged still.
    fn is_due(&self) -> Outcome<bool> {
        let store = Store::folder(self.folder("tasks"));
        let ledger = Ledger::of(&store)?;
        let decision = ledger.recorded("P-0001".parse()?).ok_or("no decision")?;
        let moment = Moment::at(&store, "2026-12-22".parse()?);
        Ok(!ledger.to_judge([decision], &moment)?.is_empty())
    }
}

impl Own {
    /// The judging of P-0001, claude printing `printed`.
    fn judge(&self, desk: &Desk, printed: &str) -> Outcome<Reading> {
        fs::write(desk.folder("home/printed"), printed)?;
        let now = AT.parse::<At>()?.into();
        Ok(self.reader.judge("P-0001".parse()?, now))
    }
}

/// What was marked as a closed task's, in the owner's words or in what they were asked, reaches no model, and the rest does.
/// Breaks: hand over either as it was recorded.
#[test]
fn a_part_that_stays_with_a_closed_task_is_shown_to_no_judge() -> Outcome {
    let desk = Desk::open()?;
    let task = "T-0008".parse()?;
    let text = "never on a Friday, and the cellar stays shut".to_owned();
    let kept = Kept::of(&task, "the cellar stays shut", &text);
    let message = Message {
        id: "7c9e6679-7425-40de-944b-e07fc1f90ae7".parse()?,
        session: "550e8400-e29b-41d4-a716-446655440000".to_owned(),
        at: AT.parse()?,
        text,
        kept: kept.into_iter().collect(),
    };
    let text = "When do we release, and who has the attic key?".to_owned();
    let kept = Kept::of(&task, "who has the attic key", &text);
    let question = OwnerAsked {
        item: None,
        task: None,
        text,
        kept: kept.into_iter().collect(),
    };
    desk.decides_on(Some(message), Some(question))?;
    Own::of(&desk, "local_dev-1", None)?.judge(&desk, &judged(false))?;
    let asked = fs::read_to_string(desk.folder("home/asked"))?;
    for shown in ["never on a Friday", "When do we release"] {
        assert!(asked.contains(shown), "{asked}");
    }
    for kept in ["cellar", "attic"] {
        assert!(!asked.contains(kept), "{asked}");
    }
    Ok(())
}

/// Breaks: keep a yes live without its reader, or for other repositories than the decision holds for; keep a note of a no; or
/// forget either, and the decision is paid for again.
#[test]
fn a_yes_waits_as_a_note_for_its_reader_and_a_no_leaves_none() -> Outcome {
    for is_yes in [true, false] {
        let desk = Desk::open()?;
        fs::remove_file(desk.folder(LOG))?;
        desk.decides()?;
        let own = Own::of(&desk, "local_dev-1", None)?;
        let said = own.judge(&desk, &judged(is_yes))?;
        assert!(matches!(said, Reading::Done(_)), "{said:?}");
        assert!(
            fs::read_to_string(desk.folder("home/asked"))?.contains("never on a Friday")
        );
        assert!(!desk.is_due()?);
        let notes = Notes::of(&Store::folder(desk.folder("tasks")))?;
        let waiting: Vec<_> = notes.waiting().map(|one| &one.note).collect();
        let [note] = waiting.as_slice() else {
            assert!(!is_yes && waiting.is_empty(), "{waiting:?}");
            continue;
        };
        assert!(is_yes);
        assert_eq!(note.by, JUDGE);
        let id = "P-0001".parse()?;
        assert_eq!(note.form.source, Source::Decision { id });
        assert_eq!(note.form.repositories, ["ada/company"]);
        assert_eq!(
            note.form.needed,
            Needed::Topic(Topic::when("You plan a release."))
        );
    }
    Ok(())
}

/// Breaks: hide from the model what was built; or leave the note of the judgement before beside the word of the new one.
#[test]
fn a_decision_judged_anew_is_shown_what_was_built_and_keeps_no_older_note() -> Outcome {
    let desk = Desk::open()?;
    fs::remove_file(desk.folder(LOG))?;
    desk.decides()?;
    let own = Own::of(&desk, "local_dev-1", None)?;
    own.judge(&desk, &judged(true))?;
    let asked = fs::read_to_string(desk.folder("home/asked"))?;
    assert!(asked.contains(r#""features": []"#), "{asked}");

    fs::create_dir_all(desk.folder("tasks/T-0001"))?;
    fs::write(
        desk.folder("tasks/T-0001/spec.md"),
        "| name | feature | state |\n|---|---|---|\n| Gate | A release waits for Monday. | done |\n",
    )?;
    let log = desk.folder("tasks/decisions/events.jsonl");
    let whole = fs::read_to_string(&log)?;
    let named = r#"{"v":1,"kind":"wanted","id":"P-0001","wanted":{"features":["T-0001/Gate"]},"by":"manager","at":"2026-12-22T14:00:00+00:00"}"#;
    fs::write(&log, format!("{whole}{named}\n"))?;
    assert!(desk.is_due()?);
    for is_yes in [true, false] {
        let said = own.judge(&desk, &judged(is_yes))?;
        assert!(matches!(said, Reading::Done(_)), "{said:?}");
        let notes = Notes::of(&Store::folder(desk.folder("tasks")))?;
        assert_eq!(notes.waiting().count(), usize::from(is_yes));
        let asked = fs::read_to_string(desk.folder("home/asked"))?;
        assert!(asked.contains("A release waits for Monday."), "{asked}");
        assert!(asked.contains(r#""built": true"#), "{asked}");
        let again = named.replace("Gate\"", "Gate\",\"T-0001/Gone\"");
        let whole = fs::read_to_string(&log)?;
        fs::write(&log, format!("{whole}{again}\n"))?;
    }
    Ok(())
}

/// Break: show what a closed task is to do, where the sentence names no task.
#[test]
fn a_feature_of_a_closed_task_is_shown_to_no_judge() -> Outcome {
    let desk = Desk::open()?;
    desk.decides()?;
    fs::create_dir_all(desk.folder("tasks/T-0008"))?;
    fs::write(
        desk.folder("tasks/T-0008/spec.md"),
        "| name | feature | state |\n|---|---|---|\n| Key | The cellar opens. | done |\n",
    )?;
    let log = desk.folder("tasks/decisions/events.jsonl");
    let whole = fs::read_to_string(&log)?;
    let named = r#"{"v":1,"kind":"wanted","id":"P-0001","wanted":{"features":["T-0008/Key"]},"by":"manager","at":"2026-12-22T14:00:00+00:00"}"#;
    fs::write(&log, format!("{whole}{named}\n"))?;
    Own::of(&desk, "local_dev-1", None)?.judge(&desk, &judged(false))?;
    let asked = fs::read_to_string(desk.folder("home/asked"))?;
    assert!(asked.contains(r#""built": true"#), "{asked}");
    assert!(
        !asked.contains("cellar") && !asked.contains("T-0008"),
        "{asked}"
    );
    Ok(())
}

/// The call runs while others write. Breaks: write what the model said of words that no longer stand, or of a decision that
/// was taken back meanwhile.
#[test]
fn a_decision_that_changes_while_it_is_judged_gets_no_word_of_it() -> Outcome {
    let sorted = r#"{"v":1,"kind":"sorted","id":"P-0001","reach":{"level":"company","ends":"replaced"},"by":"manager","at":"2026-12-22T14:00:00+00:00"}"#;
    let used = sorted.replace("replaced", "used");
    let ended = r#"{"v":1,"kind":"ended","id":"P-0001","why":"it was wrong","by":"manager","at":"2026-12-22T14:00:00+00:00"}"#;
    for (before, meanwhile) in [("", sorted), (&used, ended)] {
        let desk = Desk::open()?;
        fs::remove_file(desk.folder(LOG))?;
        desk.decides()?;
        let log = desk.folder("tasks/decisions/events.jsonl");
        let whole = fs::read_to_string(&log)?;
        fs::write(&log, format!("{whole}{before}\n"))?;
        fs::write(desk.folder("home/meanwhile"), format!("{meanwhile}\n"))?;
        desk.folder("bin/claude").script(&format!(
            "#!/bin/sh\ncat > /dev/null\ncat \"$HOME/meanwhile\" >> '{}'\ncat \"$HOME/printed\"\n",
            log.display()
        ))?;
        let own = Own::of(&desk, "local_dev-1", None)?;
        let said = own.judge(&desk, &judged(true))?;
        assert!(matches!(said, Reading::Done(_)), "{said:?}");
        assert!(desk.is_due()?, "it is judged as it reads now");
        assert!(!desk.folder(LOG).exists(), "no note was written");
    }
    Ok(())
}

/// Break: show why a decision is over, what was to end it, or the title of its task, where that names a closed task.
#[test]
fn a_reason_that_names_a_closed_task_is_shown_to_no_judge() -> Outcome {
    let desk = Desk::open()?;
    desk.decides()?;
    let log = desk.folder("tasks/decisions/events.jsonl");
    let whole = fs::read_to_string(&log)?;
    let at = r#""by":"manager","at":"2026-12-22T14:00:00+00:00""#;
    let lines = [
        format!(
            r#"{{"v":1,"kind":"sorted","id":"P-0001","reach":{{"level":"company","ends":"used"}},{at}}}"#
        ),
        format!(
            r#"{{"v":1,"kind":"ended","id":"P-0001","why":"T-0008 took the cellar",{at}}}"#
        ),
    ];
    fs::write(&log, format!("{whole}{}\n", lines.join("\n")))?;
    let own = Own::of(&desk, "local_dev-1", None)?;
    own.judge(&desk, &judged(false))?;
    let asked = fs::read_to_string(desk.folder("home/asked"))?;
    assert!(
        asked.contains("ended by hand") && !asked.contains("cellar"),
        "{asked}"
    );
    let when = lines[0].replace(r#""used""#, r#"{"when":"T-0009 is found"}"#);
    fs::write(&log, format!("{whole}{when}\n{}\n", lines[1]))?;
    own.judge(&desk, &judged(false))?;
    let asked = fs::read_to_string(desk.folder("home/asked"))?;
    assert!(
        asked.contains("never on a Friday") && !asked.contains("is found"),
        "{asked}"
    );
    Ok(())
}

/// Breaks: judge without `[decided]`; take it without a day's dollars, which it would never have; or pay from a purse of its own.
#[test]
fn judgements_are_paid_out_of_the_readings_day() -> Outcome {
    let settings = |day: &str, decided: &str| {
        format!(
            "model = \"claude-opus-5-6\"\ndollars = 1.0\n{day}{decided}[repositories]\n"
        )
    };
    let on = "[decided]\nfrom = \"2026-12-22T00:00:00Z\"\ndollars = 0.1\n";
    let desk = Desk::open()?;
    desk.decides()?;
    let off = settings("dollars_a_day = 1.0\n", "");
    let own = Own::of(&desk, "local_dev-1", Some(&off))?;
    assert_eq!(own.judge(&desk, "")?, Reading::Off);
    let file = desk.folder("company/build/reader.toml");
    fs::write(&file, settings("", on))?;
    let stopped = own.judge(&desk, "")?;
    assert!(matches!(stopped, Reading::Stopped(_)), "{stopped:?}");
    assert!(!desk.folder("home/asked").exists());

    fs::write(&file, settings("dollars_a_day = 1.0\n", on))?;
    let read = own.read(&desk, &Found::Sound.stream(REST))?;
    assert!(matches!(read, Reading::Done(_)), "{read:?}");
    for cost in ["0.9", "0.05"] {
        let printed = judged(false).replace("0.02", cost);
        let said = own.judge(&desk, &printed)?;
        match cost {
            "0.9" => assert!(matches!(said, Reading::Done(_)), "{said:?}"),
            _ => assert_eq!(said, Reading::Spent),
        }
    }
    Ok(())
}

/// The reader's settings with `[order]`, for two readings a day at the most.
const HOLDS: &str = "model = \"claude-opus-5-6\"\ndollars = 0.1\ndollars_a_day = 0.2\n\
                     [order]\ndollars = 0.1\npoints = 8\n[repositories]\n";
const BELL: &str = "| task | owner | feature | what | gives | points | state |\n|---|---|---|---|---|---|---|\n\
                    | Bell | free (developer) | Bell | hums | a bell | 8 | open |\n";

impl Desk {
    /// A task with the row Bell, whose order says `Ring it.`, and a claude that answers by the lines `script`.
    fn rings(&self, script: &str) -> Outcome<Own> {
        fs::create_dir_all(self.folder("tasks/T-0001"))?;
        fs::create_dir_all(self.folder("tasks/decisions"))?;
        fs::write(self.folder("tasks/T-0001/plan.md"), BELL)?;
        let order = r#"{"v":1,"kind":"added","id":"P-0001","at":"2026-12-17T10:00:00+00:00","said":"2026-12-17","words":"Ring it.","settles":"It rings","source":"chat:1","supersedes":"","owes_word":true,"wanted":{"features":["T-0001/Bell"]}}"#;
        fs::write(
            self.folder("tasks/decisions/events.jsonl"),
            format!("{order}\n"),
        )?;
        let script = format!(
            "#!/bin/sh\ncat > \"$HOME/asked\"\necho >> \"$HOME/calls\"\n{script}\n"
        );
        self.folder("bin/claude").script(&script)?;
        Own::of(self, "local_dev-1", Some(HOLDS))
    }

    /// How often claude was started.
    fn calls(&self) -> usize {
        let calls = fs::read_to_string(self.folder("home/calls"));
        calls.map_or(0, |calls| calls.lines().count())
    }
}

impl Own {
    /// Has Bell read: what the log then holds of it, what was found and why nobody read it.
    fn holds(&self) -> Outcome<Vec<(Vec<String>, Option<String>)>> {
        let row = Subtask {
            task: "T-0001".parse()?,
            row: "Bell".to_owned(),
        };
        self.reader.compare(&row, "P-0001".parse()?)?;
        self.read_rows()
    }

    /// What the log holds of each reading: what was found, and why nobody read it.
    fn read_rows(&self) -> Outcome<Vec<(Vec<String>, Option<String>)>> {
        let ledger = Ledger::of(&*self.reader.store)?;
        let read = ledger.read_rows().iter().map(|read| {
            let found = read.findings.iter().map(ToString::to_string);
            (found.collect(), read.failed.clone())
        });
        Ok(read.collect())
    }
}

/// What a session prints that finds one thing otherwise.
const HUMS: &str = r#"echo '{"type":"result","result":"","total_cost_usd":0.02,"structured_output":{"findings":[{"sentence":"Ring it.","otherwise":"it hums"}]}}'"#;

/// Breaks: show the model less than the words and the row; or lose what it found.
#[test]
fn a_row_is_held_against_the_words_and_the_finding_is_kept() -> Outcome {
    let desk = Desk::open()?;
    let own = desk.rings(HUMS)?;
    let found = vec!["P-0001/f1, \"Ring it.\": it hums".to_owned()];
    assert_eq!(own.holds()?, [(found, None)]);
    let asked = fs::read_to_string(desk.folder("home/asked"))?;
    for text in ["Ring it.", "hums", "a bell"] {
        assert!(asked.contains(text), "{text}: {asked}");
    }
    assert_eq!(desk.calls(), 1);
    Ok(())
}

/// Breaks: try once, or for ever; or write nothing down, and the row rests without end.
#[test]
fn a_reader_that_fails_twice_lets_the_row_go_on() -> Outcome {
    let desk = Desk::open()?;
    let own = desk.rings("echo no; exit 1")?;
    let read = own.holds()?;
    let [(found, Some(_))] = read.as_slice() else {
        return Err(format!("one reading without an answer: {read:?}").into());
    };
    assert!(found.is_empty(), "{found:?}");
    assert_eq!(desk.calls(), 2);
    Ok(())
}

/// Breaks: write down what was found of a text that the row no longer has.
#[test]
fn what_was_found_of_a_row_that_changed_meanwhile_does_not_count() -> Outcome {
    let desk = Desk::open()?;
    let plan = desk.folder("tasks/T-0001/plan.md");
    let changes = format!(
        "sed 's/hums/rings/' '{0}' > \"$HOME/plan\"; cat \"$HOME/plan\" > '{0}'\n{HUMS}",
        plan.display()
    );
    let own = desk.rings(&changes)?;
    assert_eq!(own.holds()?, []);
    assert!(fs::read_to_string(plan)?.contains("rings"));
    Ok(())
}

/// Breaks: take a day without dollars, or a claude that does not start, for a reader that gave no answer, and the row goes on unread.
#[test]
fn a_row_waits_where_no_reading_can_begin() -> Outcome {
    let desk = Desk::open()?;
    let own = desk.rings("echo no; exit 1")?;
    let (claude, away) = (desk.folder("bin/claude"), desk.folder("bin/away"));
    fs::rename(&claude, &away)?;
    assert_eq!(own.holds()?, [], "nobody starts");
    fs::rename(&away, &claude)?;
    assert_eq!(own.holds()?.len(), 1, "two tries failed");
    let plan = desk.folder("tasks/T-0001/plan.md");
    fs::write(plan, BELL.replace("hums", "rings"))?;
    assert_eq!(own.holds()?.len(), 1, "the day's dollars are spent");
    assert_eq!(desk.calls(), 2);
    Ok(())
}

/// Breaks: pay for a comparison with words that the row's members may not read, and say that nothing was found.
#[test]
fn a_row_is_not_held_against_words_that_its_members_may_not_read() -> Outcome {
    let desk = Desk::open()?;
    let own = desk.rings(HUMS)?;
    let log = desk.folder("tasks/decisions/events.jsonl");
    let order = fs::read_to_string(&log)?;
    fs::write(&log, order.replace("chat:1", ".tasks/T-0008/intake.md:1"))?;
    fs::create_dir_all(desk.folder("tasks/T-0008"))?;
    fs::write(
        desk.folder("tasks/T-0008/intake.md"),
        format!("- **{OWNER}, 2026-12-17T09:01Z, chat**: \"Ring it. Softly.\"\n"),
    )?;
    let read = own.holds()?;
    let [(_, Some(why))] = read.as_slice() else {
        return Err(format!("one reading without an answer: {read:?}").into());
    };
    assert!(why.contains("may not read the words"), "{why}");
    assert_eq!(desk.calls(), 0);
    Ok(())
}
