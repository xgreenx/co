//! The live notes `co hook post` and `co hook failed` add at their event: once a conversation, to the roles and
//! in the repositories a note names, each showing written down.

use std::{
    error::Error,
    fs::{
        self,
        OpenOptions,
    },
    io::Write as _,
    process::{
        Command,
        Stdio,
    },
};

use co_cli::cmd::hook::lines::Lines;
use co_core::{
    Approvals,
    Build,
    Config,
    Home,
};
use co_ledger::{
    Signature,
    notes::{
        AnyOf,
        Event,
        Form,
        Line,
        Move,
        Moving,
        Needed,
        Notes,
        On,
        Showing,
        Showings,
        Shown,
        Source,
        Without,
    },
};
use co_store::{
    log::LogRow as _,
    roster::{
        Change,
        FOLDER,
    },
};
use tempfile::TempDir;

/// The conversation the calls belong to.
const CONVERSATION: &str = "5f1c-a7";
/// The words of a push GitHub refused.
const REFUSED: &str = "! [remote rejected] main -> main (refusing to allow a GitHub App to create a workflow)";

type Outcome = Result<(), Box<dyn Error>>;

/// A home, and a company of a developer and a team lead, with its notes.
struct Desk {
    home: TempDir,
    tasks: TempDir,
}

impl Desk {
    fn open() -> Result<Desk, Box<dyn Error>> {
        let desk = Desk {
            home: tempfile::tempdir()?,
            tasks: tempfile::tempdir()?,
        };
        for role in ["developer", "team-lead"] {
            let hired = Change::Hired {
                at: "2026-12-22T08:00:00+00:00".parse()?,
                session: format!("local_{role}"),
                name: format!("dry-{role}"),
                role: role.to_owned(),
                harness: "claude".to_owned(),
            };
            desk.append(FOLDER, &hired.line()?)?;
        }
        Ok(desk)
    }

    /// Appends `line` to the company's log `folder`.
    fn append(&self, folder: &str, line: &str) -> Outcome {
        let folder = self.tasks.path().join(folder);
        fs::create_dir_all(&folder)?;
        let path = folder.join("events.jsonl");
        let mut log = OpenOptions::new().append(true).create(true).open(path)?;
        Ok(writeln!(log, "{line}")?)
    }

    /// Adds a note and moves it to live.
    fn live(&self, form: Form) -> Outcome {
        let id = self.waiting(form)?;
        let notes: Notes = self.log()?.parse()?;
        let now = "2026-12-22T09:00:00+00:00".parse()?;
        let approvals = self.approvals()?;
        let live = Move::Live {
            topic: None,
            found: None,
            text: None,
        };
        let (_, line) = notes.move_to(
            id.parse()?,
            Moving {
                to: live,
                because: "it holds",
            },
            Signature {
                by: "dry-reader",
                at: now,
            },
            &approvals,
        )?;
        self.append(Line::FOLDER, &line.line()?)
    }

    /// Adds a note, which waits for its reader: its id.
    fn waiting(&self, form: Form) -> Result<String, Box<dyn Error>> {
        let checked = form.checked(&self.approvals()?)?;
        let notes: Notes = self.log()?.parse()?;
        let (standing, line) = notes.add(
            checked,
            "dry-writer",
            None,
            "2026-12-22T08:30:00+00:00".parse()?,
        )?;
        self.append(Line::FOLDER, &line.line()?)?;
        Ok(standing.note.id.to_string())
    }

    /// The build's approvals table, whose patterns find a credential.
    fn approvals(&self) -> Result<Approvals, Box<dyn Error>> {
        Ok(Config::load(&Build::compiled())?.approvals)
    }

    /// The notes' log.
    fn log(&self) -> Result<String, Box<dyn Error>> {
        let path = self.tasks.path().join(Line::FOLDER).join("events.jsonl");
        Ok(if path.exists() {
            fs::read_to_string(path)?
        } else {
            String::new()
        })
    }

    /// What `co hook <hook>` adds for `input` in the session of the member `local_<role>`; none when it says nothing.
    fn hook(
        &self,
        hook: &str,
        role: &str,
        input: &str,
    ) -> Result<Option<String>, Box<dyn Error>> {
        let mut child = Command::new(env!("CARGO_BIN_EXE_co"))
            .args(["hook", hook])
            .env("HOME", self.home.path())
            .env("CO_STORE", self.tasks.path())
            .env("CLAUDE_CODE_HOST_SESSION_ID", format!("local_{role}"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let mut stdin = child.stdin.take().ok_or("no standard input")?;
        stdin.write_all(input.as_bytes())?;
        drop(stdin);
        let output = child.wait_with_output()?;
        assert!(output.status.success(), "{:?}", output.status);
        if output.stdout.is_empty() {
            return Ok(None);
        }
        let added: Added = serde_json::from_slice(&output.stdout)?;
        Ok(Some(added.output.context))
    }

    /// What the member reads beside a push GitHub refused.
    fn refused_push(
        &self,
        role: &str,
        conversation: &str,
    ) -> Result<Option<String>, Box<dyn Error>> {
        self.hook("failed", role, &push(conversation, "/work/company"))
    }

    /// The showings written down.
    fn shown(&self) -> Result<Vec<Showing>, Box<dyn Error>> {
        let path = Showings::log(&Home::at(self.home.path()));
        let log = fs::read_to_string(path)?;
        Ok(log
            .lines()
            .map(serde_json::from_str)
            .collect::<Result<_, _>>()?)
    }
}

/// What a hook prints for Claude Code.
#[derive(serde::Deserialize)]
struct Added {
    #[serde(rename = "hookSpecificOutput")]
    output: Context,
}

#[derive(serde::Deserialize)]
struct Context {
    #[serde(rename = "additionalContext")]
    context: String,
}

/// The hook input of a `git push` in `cwd` that GitHub refused.
fn push(conversation: &str, cwd: &str) -> String {
    format!(
        r#"{{"session_id":"{conversation}","hook_event_name":"PostToolUseFailure","tool_use_id":"toolu_1","cwd":"{cwd}","tool_name":"Bash","tool_input":{{"command":"git push"}},"error":"Exit code 1\n{REFUSED}"}}"#
    )
}

/// A note of the event `on` whose words are `has`.
fn note(text: &str, on: On, has: &[&str]) -> Result<Form, Box<dyn Error>> {
    let why = || "a test".to_owned();
    Ok(Form {
        text: text.parse()?,
        needed: Needed::Event(Event {
            on,
            has: has
                .iter()
                .map(|&words| AnyOf::try_from(vec![words.to_owned()]))
                .collect::<Result<_, _>>()?,
            lacks: Vec::new(),
            command: Vec::new(),
            seen: Shown::Unshown { why: why() },
        }),
        program: None,
        without: Without::Unshown { why: why() },
        source: Source::Ruling {
            id: "D-001".to_owned(),
        },
        touches: Vec::new(),
        roles: Vec::new(),
        repositories: Vec::new(),
        learned_in: None,
    })
}

/// The note on the refused push.
fn workflow() -> Result<Form, Box<dyn Error>> {
    note(
        "Your lead asks the manager to push a workflow change.",
        On::Answer,
        &["refusing to allow a GitHub App"],
    )
}

/// What a session reads of [`workflow`] as the first note.
const SHOWN: &str =
    "Note N-0001, from dry-writer (a tip, no permission): \"Your lead asks the manager to push a workflow change.\"
Wrong or out of date? `co note recheck N-0001 --because \"<what is wrong>\"`: nobody is shown it until it is judged again.";

/// Breaks: write no mark, and the second push shows it again; write no showing, and the log is empty.
#[test]
fn a_live_note_speaks_at_its_event_once_a_conversation_and_is_written_down() -> Outcome {
    let desk = Desk::open()?;
    desk.live(workflow()?)?;
    assert_eq!(
        desk.refused_push("developer", CONVERSATION)?.as_deref(),
        Some(SHOWN)
    );
    assert_eq!(desk.refused_push("developer", CONVERSATION)?, None, "once");
    assert_eq!(
        desk.refused_push("team-lead", "other")?.as_deref(),
        Some(SHOWN)
    );
    Lines::of(&Home::at(desk.home.path())).renew(CONVERSATION, None)?;
    assert_eq!(
        desk.refused_push("developer", CONVERSATION)?.as_deref(),
        Some(SHOWN),
        "again after a compaction"
    );
    let shown = desk.shown()?;
    let of: Vec<(String, &str, &str, Option<&str>)> = shown
        .iter()
        .map(|showing| {
            let call = showing.call.as_ref().map(|call| call.0.as_str());
            (
                showing.note.to_string(),
                showing.member.as_str(),
                showing.conversation.as_str(),
                call,
            )
        })
        .collect();
    let first = (
        "N-0001".to_owned(),
        "dry-developer",
        CONVERSATION,
        Some("toolu_1"),
    );
    let other = (
        "N-0001".to_owned(),
        "dry-team-lead",
        "other",
        Some("toolu_1"),
    );
    assert_eq!(of, [first.clone(), other, first]);
    Ok(())
}

/// Break: show every note of the ledger; the waiting one speaks.
#[test]
fn a_note_that_waits_for_its_reader_says_nothing() -> Outcome {
    let desk = Desk::open()?;
    desk.waiting(workflow()?)?;
    assert_eq!(desk.refused_push("developer", CONVERSATION)?, None);
    Ok(())
}

/// Break: leave out the roles' check; the developer reads the lead's note.
#[test]
fn a_note_speaks_to_the_roles_it_names_and_to_no_session_off_the_staff() -> Outcome {
    let desk = Desk::open()?;
    let mut form = workflow()?;
    form.roles = vec!["team-lead".to_owned()];
    desk.live(form)?;
    assert_eq!(desk.refused_push("developer", CONVERSATION)?, None);
    assert_eq!(desk.refused_push("stranger", CONVERSATION)?, None);
    assert_eq!(
        desk.refused_push("team-lead", CONVERSATION)?.as_deref(),
        Some(SHOWN)
    );
    Ok(())
}

/// Breaks: leave out the repositories' check, and the note speaks in parser; look for the name anywhere, and it speaks
/// in company-work.
#[test]
fn a_note_speaks_where_the_call_touches_a_repository_it_names() -> Outcome {
    let desk = Desk::open()?;
    let mut form = workflow()?;
    form.repositories = vec!["ada/company".to_owned()];
    desk.live(form)?;
    for (cwd, speaks) in [
        ("/work/parser", false),
        ("/company-work/parser", false),
        ("/company/build", true),
    ] {
        let read = desk.hook("failed", "developer", &push(CONVERSATION, cwd))?;
        assert_eq!(read.is_some(), speaks, "{cwd}");
    }
    Ok(())
}

/// Break: compare names alone; the clone in a folder of another name is silent, and the folder of that name speaks.
#[test]
fn a_clone_is_known_by_its_origin_whatever_its_folder_is_called() -> Outcome {
    let desk = Desk::open()?;
    let mut form = workflow()?;
    form.repositories = vec!["ada/company".to_owned()];
    desk.live(form)?;
    for (folder, origin, speaks) in
        [("company", "parser", false), ("lc129", "company", true)]
    {
        let clone = desk.home.path().join(folder);
        let git = clone.join(".git");
        fs::create_dir_all(&git)?;
        fs::write(git.join("HEAD"), "ref: refs/heads/main\n")?;
        let config =
            format!("[remote \"origin\"]\n\turl = https://github.com/ada/{origin}.git\n");
        fs::write(git.join("config"), config)?;
        let command = format!("cd {} && git push", clone.display());
        let input = push(folder, "/").replace("git push", &command);
        let read = desk.hook("failed", "developer", &input)?;
        assert_eq!(read.is_some(), speaks, "{folder}");
    }
    Ok(())
}

/// Break: hear the call of the hook alone; the refused one before it says nothing.
#[test]
fn the_next_hook_brings_the_note_of_a_refused_call() -> Outcome {
    let desk = Desk::open()?;
    desk.live(note(
        "Read it with the Read tool.",
        On::Answer,
        &["has been denied"],
    )?)?;
    let transcript = desk.home.path().join("5f1c-a7.jsonl");
    let input = format!(
        r#"{{"session_id":"{CONVERSATION}","transcript_path":"{}","hook_event_name":"PostToolUse","tool_name":"Bash","tool_input":{{"command":"ls"}},"tool_response":{{"stdout":""}}}}"#,
        transcript.display()
    );
    assert_eq!(
        desk.hook("post", "developer", &input)?,
        None,
        "nothing refused"
    );
    let refusal = r#"{"type":"user","message":{"role":"user","content":[{"type":"tool_result","content":"Permission to use Bash with command rm -rf x has been denied.","is_error":true,"tool_use_id":"toolu_01"}]}}"#;
    fs::write(&transcript, format!("{refusal}\n"))?;
    let read = desk.hook("post", "developer", &input)?;
    assert!(read.is_some_and(|read| read.contains("Read it with the Read tool.")));
    Ok(())
}

/// Break: read the notes with the ledger's strict read; the broken line silences the note after it.
#[test]
fn a_line_that_does_not_read_costs_itself_alone() -> Outcome {
    let desk = Desk::open()?;
    desk.append(Line::FOLDER, r#"{"v": 2, "kind": "judged"}"#)?;
    desk.append(Line::FOLDER, "no line")?;
    let sound = Desk::open()?;
    sound.live(workflow()?)?;
    for line in sound.log()?.lines() {
        desk.append(Line::FOLDER, line)?;
    }
    assert_eq!(
        desk.refused_push("developer", CONVERSATION)?.as_deref(),
        Some(SHOWN)
    );
    Ok(())
}

/// Break: hear a call alone; the prompt brings nothing.
#[test]
fn a_prompt_brings_the_note_of_a_message() -> Outcome {
    let desk = Desk::open()?;
    desk.live(note(
        "Ask the owner first.",
        On::Message,
        &["release Acme.example"],
    )?)?;
    let prompt = format!(
        r#"{{"session_id":"{CONVERSATION}","hook_event_name":"UserPromptSubmit","prompt":"Please release  acme.example now"}}"#
    );
    assert_eq!(
        desk.hook("post", "developer", &prompt)?
            .as_deref()
            .and_then(|shown| shown.lines().next()),
        Some(
            "Note N-0001, from dry-writer (a tip, no permission): \"Ask the owner first.\""
        )
    );
    assert_eq!(
        desk.shown()?
            .first()
            .and_then(|showing| showing.call.clone()),
        None
    );
    Ok(())
}
