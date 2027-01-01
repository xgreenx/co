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
use tempfile::TempDir;

use crate::ran::short_home;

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
}

/// What the reader finds of a note.
trait Stream {
    /// What the stand-in prints: one answered look-up, #1, and an answer that says this, with `rest` of its fields.
    fn stream(self, rest: &str) -> String;
}

impl Stream for Found {
    fn stream(self, rest: &str) -> String {
        let check = |holds: bool| format!(r#"{{"holds":{holds},"why":"w","proof":[1]}}"#);
        let (yes, today, fits) = (
            check(true),
            check(self != Found::Outdated),
            check(self != Found::Misplaced),
        );
        format!(
            r##"{{"type":"system","subtype":"init","tools":["mcp__look__read"]}}
{{"type":"user","message":{{"content":[{{"type":"tool_result","content":"#1\nfn run"}}]}}}}
{{"type":"result","result":"","total_cost_usd":0.1,"structured_output":{{"new":{yes},"worth":{yes},"source":{yes},"today":{today},"decisions":{yes},"moment":{fits},"places":[],"event":"","topic":{{"topic":"waits","question":"Why does run hang?"}},{rest}}}}}"##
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

/// The reader sees the decision a note rests on, and of one that stays with a closed task's members only that it does.
/// Break: print the line of either.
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
        let asked = fs::read_to_string(desk.folder("home/asked"))?;
        assert_eq!(asked.contains("the cellar key"), shown, "{asked}");
        assert_eq!(
            asked.contains("it stays with the members of T-0008"),
            !shown,
            "{asked}"
        );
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

/// Breaks: let a note live whose event is turned down; or pay a reader for one that names no event.
#[test]
fn a_note_goes_live_only_with_an_event_that_stands() -> Outcome {
    let desk = Desk::open()?;
    let rest = r#""program":"","say":"","changes":[]"#;
    let done = desk.read(&Found::Misplaced.stream(rest))?;
    assert_eq!(done.status.code(), Some(0), "{done:?}");
    let (state, because) = desk.note()?;
    assert_eq!(state, State::Ended(End::Moved(Ending::Refused)));
    assert_eq!(
        because.as_deref(),
        Some("Its event does not bring it when it is needed: w")
    );

    let desk = Desk::open()?;
    let bare = Form {
        needed: Needed::Topic(Topic {
            topic: "run".to_owned(),
            question: "How long does run wait?".to_owned(),
        }),
        ..Form::from(Desk::form("run waits 30 s.", Vec::new(), None)?)
    };
    desk.wait(bare.checked(&approvals()?)?)?;
    let done = desk.read(&Found::Sound.stream(rest))?;
    assert_eq!(done.status.code(), Some(1), "{done:?}");
    assert!(String::from_utf8(done.stderr)?.contains("co note moment N-0001"));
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
