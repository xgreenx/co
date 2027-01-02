//! `co memory read` on the binary: a waiting note read by an `sh` script standing in for claude, and where the ledger
//! then has it.

use std::{
    error::Error,
    fs,
    path::PathBuf,
    process::{
        Command,
        Output,
    },
};

use co_core::{
    Approvals,
    Build,
    Config,
};
use co_fixtures::Program as _;
use co_ledger::{
    Signature,
    decisions::Decision,
    notes::{
        AnyOf,
        Checked,
        End,
        Ending,
        Event,
        Form,
        How,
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
use co_store::{
    log::LogRow as _,
    store::Store,
};
use serde::Deserialize;
use tempfile::TempDir;

use crate::ran::short_home;

/// What a session writes of a note whose program is not asked for and whose text stays.
const REST: &str = r#""program":"","say":"","changes":[]"#;
/// The ledger's log, and the time of its lines.
const LOG: &str = "tasks/notes/events.jsonl";
const AT: &str = "2026-12-22T14:00:00+00:00";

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

impl Desk {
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

/// The reader sees the decision a note rests on, and not among what we have already. A note on one that stays with a closed task's members is turned away before any
/// session reads it. Break: hand it to the reader.
#[test]
fn a_closed_tasks_decision_stays_out_of_the_reader_s_prompt() -> Outcome {
    let desk = Desk::open()?;
    fs::create_dir_all(desk.folder("tasks/decisions"))?;
    for (task, shown) in [("", true), ("T-0008", false)] {
        let decision = Decision {
            id: "P-0001".parse()?,
            at: AT.parse()?,
            said: "2026-12-20".parse()?,
            words: "w".to_owned(),
            settles: "the cellar key".to_owned(),
            task: Some(task.to_owned()).filter(|task| !task.is_empty()),
            source: "chat:1".parse()?,
            supersedes: None,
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
