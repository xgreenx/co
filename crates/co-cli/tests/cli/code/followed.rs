//! The answer of `co code` comes by the hook behind its call, whatever the line does with what the command prints.

use std::{
    collections::BTreeMap,
    fs,
    io::Write as _,
    path::PathBuf,
    process::{
        Command,
        Stdio,
    },
    thread,
};

use co_core::Home;
use jiff::{
    SignedDuration,
    Timestamp,
};
use serde::{
    Deserialize,
    Serialize,
};

use super::{
    Asks,
    Done,
    MAIN,
    Of,
    Outcome,
    STOP,
    World,
};

/// What the command prints where the answer follows.
const FOLLOWS: &str = "The answer of `co code` follows";

#[derive(Default, Serialize)]
struct Input<'a> {
    session_id: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    agent_id: Option<&'a str>,
    hook_event_name: &'a str,
    tool_name: &'a str,
    tool_use_id: &'a str,
    transcript_path: &'a str,
    tool_input: Typed<'a>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tool_response: Option<Response<'a>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<&'a str>,
    /// How long the call took.
    #[serde(skip_serializing_if = "Option::is_none")]
    duration_ms: Option<u64>,
    /// What the mod of the session tells `co hook bring`, and `co hook brought`.
    #[serde(skip_serializing_if = "Option::is_none")]
    held: Option<&'a [PathBuf]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    window: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    files: Option<&'a [PathBuf]>,
}

/// An answer that the mod puts into the conversation.
#[derive(Deserialize)]
struct Brought {
    file: PathBuf,
    text: String,
}

#[derive(Default, Serialize)]
struct Typed<'a> {
    command: &'a str,
}

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
struct Response<'a> {
    stdout: &'a str,
    /// What the Grep tool showed.
    #[serde(skip_serializing_if = "Option::is_none")]
    content: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    background_task_id: Option<&'a str>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Said {
    hook_specific_output: Added,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Added {
    #[serde(default)]
    additional_context: String,
    #[serde(default)]
    updated_tool_output: Printed,
}

#[derive(Default, Deserialize)]
struct Printed {
    #[serde(default)]
    stdout: String,
    #[serde(default)]
    content: String,
}

/// An answer that waits, as its file holds it.
#[derive(Deserialize, Serialize)]
struct Waiting {
    whose: Whose,
    begins: BTreeMap<String, String>,
    look: Option<String>,
    text: String,
}

#[derive(Deserialize, Serialize)]
struct Whose {
    ran: Ran,
}

#[derive(Deserialize, Serialize)]
struct Ran {
    line: String,
    since: Timestamp,
}

/// A line that went on in the background.
#[derive(Deserialize, Serialize)]
struct Awaited {
    line: String,
    by: String,
    at: Timestamp,
}

/// A conversation whose calls have the hooks behind them, and what its session shows of one output.
#[derive(Clone, Copy)]
struct Chat<'w> {
    world: &'w World,
    name: &'w str,
    shown: &'w str,
    /// The conversation whose answers the session's mod says that it brings; empty for none.
    carries: &'w str,
}

impl<'w> Chat<'w> {
    /// One that had its first prompt.
    fn open(world: &'w World) -> Outcome<Chat<'w>> {
        Asks(world).goes_on("{}")?;
        let chat = Chat {
            world,
            name: Asks::NAME,
            shown: "30000",
            carries: "",
        };
        chat.prompted()?;
        Ok(chat)
    }

    fn command(&self, mut command: Command) -> Command {
        command
            .env("CLAUDE_CODE_SESSION_ID", self.name)
            .env("CO_OUTPUT_SHOWN", self.shown)
            .env("CO_CARRIES", self.carries);
        command
    }

    /// `line` in a shell as Claude Code starts one; `$CO` is the program.
    fn shell(&self, line: &str) -> Outcome<Command> {
        self.shell_with(line, " < /dev/null")
    }

    /// The same, where the line reads its `input` from there, or what the test writes.
    fn shell_with(&self, line: &str, input: &str) -> Outcome<Command> {
        let mut shell = self.command(self.world.command(&[]));
        let program = shell.get_program().to_owned();
        let envs: Vec<_> = shell
            .get_envs()
            .map(|(name, value)| (name.to_owned(), value.map(ToOwned::to_owned)))
            .collect();
        shell = Command::new("/bin/sh");
        for (name, value) in envs {
            match value {
                Some(value) => shell.env(name, value),
                None => shell.env_remove(name),
            };
        }
        let typed = format!(
            "true && eval {}{input} && pwd -P >| /dev/null",
            shlex::try_quote(line)?
        );
        shell
            .args(["-c", &typed])
            .env("CO", program)
            .current_dir(&self.world.clone);
        Ok(shell)
    }

    fn runs(&self, line: &str) -> Outcome<Done> {
        Done::of(self.shell(line)?.output()?)
    }

    /// The folder of the answers that wait for it.
    fn answers(&self) -> PathBuf {
        let home = Home::at(self.world.folder.path());
        home.cache("co/answers").join(self.name)
    }

    /// Makes the one answer that waits so much older.
    fn waits_since(&self, earlier: SignedDuration) -> Outcome {
        let mut waits = fs::read_dir(self.answers())?;
        let path = waits.next().ok_or("no answer")??.path();
        let mut waiting: Waiting = serde_json::from_str(&fs::read_to_string(&path)?)?;
        waiting.whose.ran.since -= earlier;
        Ok(fs::write(path, serde_json::to_string(&waiting)?)?)
    }

    /// What the command `name` of the hooks prints for `input`.
    fn says(&self, name: &str, input: Input<'_>) -> Outcome<Vec<u8>> {
        let transcript = Asks(self.world).transcript();
        let input = Input {
            session_id: self.name,
            transcript_path: transcript.to_str().ok_or("a path of letters")?,
            ..input
        };
        let mut hook = self
            .command(self.world.command(&["hook", name]))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let mut stdin = hook.stdin.take().ok_or("no standard input")?;
        stdin.write_all(&serde_json::to_vec(&input)?)?;
        drop(stdin);
        let done = hook.wait_with_output()?;
        assert!(done.status.success(), "co hook {name}: {}", done.status);
        Ok(done.stdout)
    }

    /// What the hook `name` adds for `input`.
    fn hook(&self, name: &str, input: Input<'_>) -> Outcome<Added> {
        let said = self.says(name, input)?;
        if said.is_empty() {
            return Ok(Added::default());
        }
        let said: Said = serde_json::from_slice(&said)?;
        Ok(said.hook_specific_output)
    }

    /// What the mod of the session gets behind a call of `line`, where it holds `held` and the conversation may hold `window` tokens.
    fn brings(
        &self,
        line: &str,
        agent_id: Option<&str>,
        (held, window): (&[PathBuf], usize),
    ) -> Outcome<Vec<Brought>> {
        let input = Input {
            agent_id,
            hook_event_name: "PostToolUse",
            tool_name: "Bash",
            tool_use_id: "toolu_1",
            tool_input: Typed { command: line },
            held: Some(held),
            window: Some(window),
            ..Input::default()
        };
        Ok(serde_json::from_slice(&self.says("bring", input)?)?)
    }

    /// Tells that a request carried `files`.
    fn carried(&self, files: &[PathBuf]) -> Outcome {
        let input = Input {
            hook_event_name: "PostToolUse",
            files: Some(files),
            ..Input::default()
        };
        self.says("brought", input)?;
        Ok(())
    }

    fn prompted(&self) -> Outcome<Added> {
        let input = Input {
            hook_event_name: "UserPromptSubmit",
            ..Input::default()
        };
        self.hook("prompt", input)
    }

    /// What is added behind a call of `line` that printed `stdout`, by the subagent `agent` where one is named.
    fn behind(&self, line: &str, stdout: &str, agent: Option<&str>) -> Outcome<Added> {
        self.answered(
            line,
            agent,
            Response {
                stdout,
                ..Response::default()
            },
        )
    }

    fn answered(
        &self,
        line: &str,
        agent_id: Option<&str>,
        response: Response<'_>,
    ) -> Outcome<Added> {
        let input = Input {
            agent_id,
            hook_event_name: "PostToolUse",
            tool_name: "Bash",
            tool_use_id: "toolu_1",
            tool_input: Typed { command: line },
            tool_response: Some(response),
            ..Input::default()
        };
        self.hook("post", input)
    }

    fn failed(&self, line: &str) -> Outcome<Added> {
        let input = Input {
            hook_event_name: "PostToolUseFailure",
            tool_name: "Bash",
            tool_use_id: "toolu_1",
            tool_input: Typed { command: line },
            error: Some("Exit code 1"),
            ..Input::default()
        };
        self.hook("failed", input)
    }
}

/// A function of `long` bytes in `src/long.rs`.
fn with_long(long: usize) -> Outcome<World> {
    with_comment(&"x".repeat(long))
}

/// The same with this `text` in its comment.
fn with_comment(text: &str) -> Outcome<World> {
    let world = World::new()?;
    let text = format!("fn long() {{\n    // {text}\n}}\n");
    fs::write(world.clone.join("src/long.rs"), text)?;
    world.keeps(&LONG)?;
    Ok(world)
}

/// What the index of [`with_long`] holds.
const LONG: [Of<'static>; 2] = [
    Of("long", "src/long.rs", [1, 1, 3], false, false, &[]),
    Of("stop", "src/main.rs", [6, 6, 8], false, false, &[]),
];

/// Breaks: print the answer where the line can cut it; look for the command's own line in the output; bring it twice; or take what
/// the hook brought for unread, or what it did not bring yet for read.
#[test]
fn no_line_cuts_the_answer() -> Outcome {
    for line in [
        "\"$CO\" code stop",
        "\"$CO\" code stop | tail -1",
        "\"$CO\" code stop | cut -c1-4 | head -1",
        "\"$CO\" code stop > /dev/null 2>&1",
        "cd . && said=$(\"$CO\" code stop); echo 'it'\"'\"'s done'",
    ] {
        let world = World::new()?;
        let chat = Chat::open(&world)?;
        let ran = chat.runs(line)?;
        assert_eq!(ran.code, Some(0), "{line}: {ran}");
        assert!(!ran.stdout.contains("let kept"), "{line}: {ran}");
        assert!(ran.stdout.lines().count() <= 1, "{line}: {ran}");
        let told = chat.behind(line, &ran.stdout, None)?;
        let told = told.updated_tool_output.stdout;
        assert!(told.starts_with(&ran.stdout), "{line}: {told}");
        assert!(told.contains(STOP), "{line}: {told}");
        let twice = chat.behind(line, "", None)?.updated_tool_output.stdout;
        assert_eq!(twice, "", "{line}");

        chat.runs(line)?;
        let again = chat.behind(line, "", None)?.updated_tool_output.stdout;
        assert!(again.contains("still the same as above"), "{again}");
    }
    let world = World::new()?;
    let chat = Chat::open(&world)?;
    let line = "\"$CO\" code stop";
    chat.runs(line)?;
    chat.runs(line)?;
    let both = chat.behind(line, "", None)?.updated_tool_output.stdout;
    assert_eq!(both.matches(STOP).count(), 2, "{both}");
    Ok(())
}

/// Breaks: name an answer that no hook brings: in a session whose hooks never ran, in a script, or where `--whole` asks for it; or
/// give the answer to another conversation.
#[test]
fn an_answer_that_no_hook_brings_is_printed() -> Outcome {
    let world = World::new()?;
    Asks(&world).goes_on("{}")?;
    let line = "\"$CO\" code stop";
    let early = Chat {
        world: &world,
        name: Asks::NAME,
        shown: "30000",
        carries: "",
    };
    let ran = early.runs(line)?;
    assert!(ran.stdout.contains(STOP), "{ran}");
    let chat = Chat::open(&world)?;
    let script = world.folder.path().join("look.sh");
    fs::write(&script, format!("{line}\n"))?;
    for line in [
        &*format!("sh '{}' | cat", script.display()),
        "\"$CO\" code --whole stop | cat",
    ] {
        let ran = chat.runs(line)?;
        assert!(ran.stdout.contains(STOP), "{line}: {ran}");
    }
    let ran = chat.runs(line)?;
    assert!(ran.stdout.starts_with(FOLLOWS), "{ran}");
    let other = Chat {
        name: "5f1c-a7",
        ..early
    };
    let told = other.behind(line, "", None)?.updated_tool_output.stdout;
    assert_eq!(told, "");
    let told = chat.behind(line, "", None)?.updated_tool_output.stdout;
    assert!(told.contains(STOP), "{told}");
    Ok(())
}

/// Breaks: give a subagent's answer to its session or to another subagent, or the session's to a subagent; count what a
/// subagent read as read by its session; or keep from it what the index did not read, since its session knows that.
#[test]
fn a_subagent_gets_its_own_answer() -> Outcome {
    let world = World::new()?;
    let chat = Chat::open(&world)?;
    let (own, main) = ("\"$CO\" code stop | tail -1", "\"$CO\" code last");
    chat.runs(own)?;
    chat.runs(main)?;
    let other = chat.behind("ls", "", Some("b2"))?;
    assert_eq!(other.updated_tool_output.stdout, "");
    let told = chat.behind(main, "", None)?.updated_tool_output.stdout;
    assert!(told.contains("fn last() {}"), "{told}");
    assert!(!told.contains(STOP), "{told}");
    let told = chat.behind(own, "", Some("a1"))?.updated_tool_output.stdout;
    assert!(told.contains(STOP), "{told}");
    assert!(!told.contains("fn last() {}"), "{told}");
    assert!(
        told.contains("The code below `mac/` was not read."),
        "{told}"
    );
    chat.runs(own)?;
    let told = chat.behind(own, "", None)?.updated_tool_output.stdout;
    assert!(told.contains(STOP), "{told}");
    Ok(())
}

/// Breaks: lose the answer of a call that failed, as by a search without a match; cut one that has no room there; say nothing of
/// it; or give it to a subagent, whose call goes through first.
#[test]
fn an_answer_behind_a_call_that_failed_comes_too() -> Outcome {
    let world = with_long(12_000)?;
    let chat = Chat::open(&world)?;
    let line = "\"$CO\" code stop | grep nowhere";
    assert_eq!(chat.runs(line)?.code, Some(1));
    let told = chat.failed(line)?.additional_context;
    assert!(told.contains(STOP), "{told}");

    let line = "\"$CO\" code long | grep nowhere";
    chat.runs(line)?;
    let told = chat.failed(line)?.additional_context;
    assert!(told.contains("without room beside this call: 1."), "{told}");
    assert!(!told.contains("fn long()"), "{told}");
    let prompt = chat.prompted()?.additional_context;
    assert!(!prompt.contains("co code"), "{prompt}");
    let sub = chat.behind("ls", "", Some("a1"))?;
    assert_eq!(sub.updated_tool_output.stdout, "");
    let told = chat.behind("ls", "a\n", None)?.updated_tool_output.stdout;
    assert!(told.contains(&"x".repeat(12_000)), "{told}");
    Ok(())
}

/// Breaks: put an answer behind an output that leaves it no room, and the session shows 2 KB of both; let a later one go before it;
/// or lose either.
#[test]
fn an_answer_without_room_waits_for_the_next_call() -> Outcome {
    let world = with_long(12_000)?;
    let chat = Chat::open(&world)?;
    let line = "cat log; \"$CO\" code long; \"$CO\" code stop";
    chat.runs(line)?;
    let log = "a".repeat(20_000);
    let none = chat.behind(line, &log, None)?;
    assert_eq!(none.updated_tool_output.stdout, "");
    let told = none.additional_context;
    assert!(told.contains("without room beside this call: 2."), "{told}");
    let told = chat.behind("ls", "", None)?.updated_tool_output.stdout;
    let places = [told.find("fn long()"), told.find("fn stop()")];
    assert!(places[0].is_some() && places[0] < places[1], "{told}");
    Ok(())
}

/// Breaks: let an answer that is longer than the session shows of any call wait for one, and all later ones behind it; cut it
/// without the file that holds the rest; or take what was cut for read.
#[test]
fn an_answer_longer_than_any_call_shows_blocks_no_other() -> Outcome {
    let world = with_long(60_000)?;
    let chat = Chat::open(&world)?;
    let place = "\n- `long` src/long.rs:1-3, 60022 bytes";
    let line = "\"$CO\" code --around long; \"$CO\" code stop";
    chat.runs(line)?;
    let told = chat.behind(line, "", None)?.updated_tool_output.stdout;
    assert!(told.contains(STOP), "{told}");
    assert!(told.contains(place), "{told}");
    let (_, file) = told
        .split_once("and stands in ")
        .ok_or("no word of the rest")?;
    let (file, _) = file.split_once(". So here").ok_or("no path")?;
    let whole = fs::read_to_string(file)?;
    assert!(whole.contains(&"x".repeat(60_000)), "{file}");
    let twice = chat.behind("ls", "", None)?.updated_tool_output.stdout;
    assert_eq!(twice, "");

    let line = "\"$CO\" code --around long";
    chat.runs(line)?;
    let again = chat.behind(line, "", None)?.updated_tool_output.stdout;
    assert!(again.contains(place), "{again}");
    assert!(!again.contains("still the same as above"), "{again}");
    Ok(())
}

/// Break: count the first lines as read where the cut took their end, and no later answer tells what the index did not read.
#[test]
fn first_lines_that_were_cut_come_again() -> Outcome {
    const LAST: &str = "Nor was `win/`.";
    let world = with_long(60_000)?;
    let gap = format!(
        "The code below `{}/` was not read. {LAST}",
        "m".repeat(3_000)
    );
    // So many functions that their places have no room either.
    let many: String = (0..1000)
        .map(|nth| format!("fn of_{nth}() {{}}\n"))
        .collect();
    let file = world.clone.join("src/long.rs");
    fs::write(&file, fs::read_to_string(&file)? + &many)?;
    world.keeps_with_gap(&LONG.each_ref().map(Of::written), &gap)?;
    let chat = Chat::open(&world)?;
    let line = "\"$CO\" code src/long.rs; \"$CO\" code stop";
    chat.runs(line)?;
    let told = chat.behind(line, "", None)?.updated_tool_output.stdout;
    let (cut, stop) = told
        .split_once("more characters; all of the output: ")
        .ok_or("nothing is cut")?;
    assert!(!cut.contains(LAST), "{cut}");
    assert!(stop.contains(LAST) && stop.contains(STOP), "{stop}");

    let line = "\"$CO\" code last";
    chat.runs(line)?;
    let known = chat.behind(line, "", None)?.updated_tool_output.stdout;
    assert!(known.contains("fn last() {}"), "{known}");
    assert!(!known.contains(LAST), "{known}");
    Ok(())
}

/// Breaks: cut an answer that a command shows whole, since the Grep tool shows less.
#[test]
fn an_answer_too_long_for_a_search_waits_for_a_command() -> Outcome {
    let world = with_long(22_000)?;
    let chat = Chat::open(&world)?;
    let line = "\"$CO\" code long";
    chat.runs(line)?;
    let log = "a".repeat(20_000);
    let full = chat.behind(line, &log, None)?;
    assert_eq!(full.updated_tool_output.stdout, "");
    let input = Input {
        hook_event_name: "PostToolUse",
        tool_name: "Grep",
        tool_use_id: "toolu_2",
        tool_response: Some(Response {
            content: Some("a hit"),
            ..Response::default()
        }),
        ..Input::default()
    };
    let search = chat.hook("post", input)?.updated_tool_output.content;
    assert!(!search.contains("fn long()"), "{search}");
    let told = chat.behind("ls", "", None)?.updated_tool_output.stdout;
    assert!(told.contains(&"x".repeat(22_000)), "{told}");
    Ok(())
}

/// Breaks: look for the answer of a line that went on in the background behind its own call alone; know it by the last shell of a
/// pipe, which begins late; or take the answer of the same line that a subagent runs later.
#[test]
fn an_answer_from_the_background_comes_with_a_later_call() -> Outcome {
    let world = World::new()?;
    let chat = Chat::open(&world)?;
    let line = "read go; \"$CO\" code stop | tail -1";
    let gone = Response {
        background_task_id: Some("b1"),
        ..Response::default()
    };
    // It goes on once the hook ran behind its call.
    let mut shell = chat
        .shell_with(line, "")?
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()?;
    let told = chat.answered(line, None, gone)?;
    assert_eq!(told.updated_tool_output.stdout, "");
    let mut stdin = shell.stdin.take().ok_or("no standard input")?;
    stdin.write_all(b"go\n")?;
    drop(stdin);
    assert!(shell.wait()?.success());
    let sub = chat.behind("ls", "", Some("a1"))?;
    assert_eq!(sub.updated_tool_output.stdout, "");
    let told = chat.behind("ls", "", None)?.updated_tool_output.stdout;
    assert!(told.contains(STOP), "{told}");

    // The hook heard of the first run long before the second one.
    let kept = chat.answers().join("awaited.jsonl");
    let mut awaited: Awaited = serde_json::from_str(fs::read_to_string(&kept)?.trim())?;
    awaited.at -= SignedDuration::from_mins(1);
    fs::write(&kept, serde_json::to_string(&awaited)? + "\n")?;
    let mut second = chat.shell_with(line, " < /dev/null")?;
    second.stdout(Stdio::null()).status()?;
    let main = chat.behind("ls", "", None)?.updated_tool_output.stdout;
    assert_eq!(main, "");
    let told = chat
        .behind(line, "", Some("a1"))?
        .updated_tool_output
        .stdout;
    assert!(told.contains("`stop`"), "{told}");
    Ok(())
}

/// Breaks: count an answer as read behind a call whose turn ended before it, which nobody reads; or bring with a line what the same
/// line answered in a call that was cut off long before.
#[test]
fn an_answer_that_nobody_read_is_none_that_was_read() -> Outcome {
    let world = World::new()?;
    let chat = Chat::open(&world)?;
    let line = "\"$CO\" code stop";
    let ended = world.folder.path().join(".cache/co/lines").join(Asks::NAME);
    fs::create_dir_all(&ended)?;
    let ended = ended.join("turn.ended");
    for hook in ["post", "failed"] {
        chat.runs(line)?;
        fs::write(&ended, "2999-01-01T00:00:00Z")?;
        let input = Input {
            hook_event_name: "PostToolUse",
            tool_name: "Bash",
            tool_use_id: "toolu_1",
            tool_input: Typed { command: line },
            tool_response: Some(Response::default()),
            duration_ms: Some(60_000),
            ..Input::default()
        };
        let over = chat.hook(hook, input)?;
        let over = over.updated_tool_output.stdout + &over.additional_context;
        assert!(!over.contains(STOP), "{hook}: {over}");
        fs::remove_file(&ended)?;
        let told = chat.behind("ls", "", None)?.updated_tool_output.stdout;
        assert!(told.contains(STOP), "{hook}: {told}");
        Asks(&world).goes_on(r#"{"type":"system","subtype":"compact_boundary"}"#)?;
    }

    // A hook may come some seconds after its call, but none comes to a call from long before.
    for (earlier, comes) in [(40, true), (3_600, false)] {
        chat.runs(line)?;
        chat.waits_since(SignedDuration::from_secs(earlier))?;
        let input = Input {
            hook_event_name: "PostToolUse",
            tool_name: "Bash",
            tool_use_id: "toolu_1",
            tool_input: Typed { command: line },
            tool_response: Some(Response::default()),
            duration_ms: Some(10),
            ..Input::default()
        };
        let told = chat.hook("post", input)?.updated_tool_output.stdout;
        assert_eq!(told.contains("`stop`"), comes, "{earlier}: {told}");
    }
    Ok(())
}

/// Breaks: let two hooks that run at once take the same answer, or neither; or keep all back behind one that does not read.
#[test]
fn calls_side_by_side_take_each_answer_once() -> Outcome {
    let world = World::new()?;
    let chat = Chat::open(&world)?;
    let line = "\"$CO\" code stop";
    for _ in 0..4 {
        chat.runs(line)?;
    }
    fs::write(chat.answers().join("0-1.json"), "{")?;
    let told: Vec<String> = thread::scope(|scope| {
        let hooks: Vec<_> = (0..8)
            .map(|_| {
                scope.spawn(|| {
                    let added = chat.behind(line, "", None);
                    added
                        .map(|added| added.updated_tool_output.stdout)
                        .map_err(|error| error.to_string())
                })
            })
            .collect();
        let hooks = hooks.into_iter();
        hooks
            .map(|hook| hook.join().expect("a hook"))
            .collect::<Result<_, String>>()
    })?;
    assert_eq!(told.concat().matches(STOP).count(), 4, "{told:?}");
    Ok(())
}

/// Break: lose an answer whose hook was ended before it had printed it, or count that as read.
#[test]
fn an_answer_of_a_hook_that_was_ended_comes_again() -> Outcome {
    let world = World::new()?;
    let chat = Chat::open(&world)?;
    let line = "\"$CO\" code stop";
    chat.runs(line)?;
    let mut waits = fs::read_dir(chat.answers())?;
    let kept = waits.next().ok_or("no answer")??.path();
    // No process has this id.
    let taken = kept.with_extension(format!("taken-{}", i32::MAX));
    fs::rename(&kept, &taken)?;
    let told = chat.behind(line, "", None)?.updated_tool_output.stdout;
    assert!(told.contains(STOP), "{told}");
    assert!(fs::read_dir(chat.answers())?.next().is_none());
    Ok(())
}

/// Breaks: tell at each answer what the index did not read; keep it back though a file differs from the commit since, or after a
/// compaction.
#[test]
fn what_an_answer_begins_with_is_told_once() -> Outcome {
    let world = World::new()?;
    let chat = Chat::open(&world)?;
    let asks = |line: &str| -> Outcome<String> {
        chat.runs(line)?;
        Ok(chat.behind(line, "", None)?.updated_tool_output.stdout)
    };
    let gap = "The code below `mac/` was not read.";
    let first = asks("\"$CO\" code stop")?;
    assert!(first.contains(gap), "{first}");
    let second = asks("\"$CO\" code last")?;
    assert!(second.contains("fn last() {}"), "{second}");
    assert!(!second.contains(gap), "{second}");
    fs::write(world.clone.join("src/main.rs"), format!("//\n{MAIN}"))?;
    let edited = asks("\"$CO\" code Kept")?;
    assert!(edited.contains("Files that differ"), "{edited}");
    let more = asks("\"$CO\" code start")?;
    assert!(!more.contains("Files that differ"), "{more}");
    Asks(&world).goes_on(r#"{"type":"system","subtype":"compact_boundary"}"#)?;
    let anew = asks("\"$CO\" code Rings")?;
    assert!(anew.contains(gap), "{anew}");
    Ok(())
}

/// Breaks: cut an answer that the mod brings; bring it twice while the mod holds it, or never again once it holds it no more; let the
/// hook behind the same call take it too; or count it as read before a request carried it, or never.
#[test]
fn the_mod_of_a_session_brings_an_answer_of_any_length() -> Outcome {
    let world = with_long(400_000)?;
    let chat = Chat {
        carries: Asks::NAME,
        ..Chat::open(&world)?
    };
    let line = "\"$CO\" code long | tail -1";
    chat.runs(line)?;
    let first = chat.brings(line, None, (&[], 1_000_000))?;
    let [one] = &first[..] else {
        return Err(format!("{} answers", first.len()).into());
    };
    assert!(one.text.starts_with("The answer of `co code`:\n"));
    assert!(one.text.contains(&"x".repeat(400_000)), "{}", one.text);
    let held = [one.file.clone()];
    assert!(chat.brings("ls", None, (&held, 1_000_000))?.is_empty());
    let hook = chat.behind(line, "", None)?.updated_tool_output.stdout;
    assert_eq!(hook, "");

    // The mod was loaded anew before a request carried it.
    let anew = chat.brings("ls", None, (&[], 1_000_000))?;
    assert_eq!(anew.len(), 1);
    assert!(anew[0].text.contains(&"x".repeat(400_000)));
    chat.runs(line)?;
    let early = chat.brings(line, None, (&held, 1_000_000))?;
    assert!(early[0].text.contains(&"x".repeat(400_000)));
    let files: Vec<PathBuf> = [&anew[0], &early[0]].map(|one| one.file.clone()).into();
    chat.carried(&files)?;
    assert!(fs::read_dir(chat.answers())?.next().is_none());
    chat.runs(line)?;
    let again = chat.brings(line, None, (&[], 1_000_000))?;
    let again = &again[0].text;
    assert!(again.contains("still the same as above"), "{again}");
    Ok(())
}

/// Breaks: put an answer into a conversation that it ends, or leave out where its code stands; say nothing where that has no room
/// either; tell its first lines twice once it comes again; refuse one of usual length near the end of a
/// conversation; give a subagent's to another; or take away a file that is no answer.
#[test]
fn the_mod_brings_no_answer_past_the_conversation() -> Outcome {
    let world = with_long(400_000)?;
    let chat = Chat {
        carries: Asks::NAME,
        ..Chat::open(&world)?
    };
    let line = "\"$CO\" code long; \"$CO\" code stop";
    chat.runs(line)?;
    assert!(chat.brings("ls", Some("b2"), (&[], 100_000))?.is_empty());
    let told = chat.brings(line, Some("a1"), (&[], 100_000))?;
    let [long, stop] = &told[..] else {
        return Err(format!("{} answers", told.len()).into());
    };
    assert!(long.text.contains("without the code"), "{}", long.text);
    assert!(
        long.text
            .ends_with("\n- `long` src/long.rs:1-3, 400022 bytes"),
        "{}",
        long.text
    );
    assert!(!long.text.contains("xxx"));
    // No request carried it, so it comes again.
    let anew = chat.brings("ls", Some("a1"), (&[], 100_000))?;
    assert_eq!(anew[0].text, long.text);
    assert!(stop.text.contains(STOP), "{}", stop.text);

    let line = "\"$CO\" code stop";
    chat.runs(line)?;
    let last = chat.brings(line, None, (&[], 0))?;
    assert!(last[0].text.contains(STOP), "{}", last[0].text);
    let main = world.clone.join("src/main.rs");
    chat.carried(std::slice::from_ref(&main))?;
    assert!(main.exists());

    let text = "fn needle() {}\n".repeat(20_000);
    fs::write(world.clone.join("src/main.rs"), text)?;
    let line = "\"$CO\" code needle; \"$CO\" code src/main.rs";
    chat.runs(line)?;
    let held: Vec<PathBuf> = told.iter().map(|one| one.file.clone()).collect();
    let told = chat.brings(line, Some("a1"), (&held, 100_000))?;
    let [counted, huge] = &told[..] else {
        return Err(format!("{} answers", told.len()).into());
    };
    let counted = &counted.text;
    assert!(
        counted.contains("\n- src/main.rs: 20000 lines"),
        "{counted}"
    );
    let huge = &huge.text;
    assert!(huge.contains("the output is too huge"), "{huge}");
    assert!(huge.len() < 400, "{huge}");
    Ok(())
}

/// Breaks: let a hook bring what the mod of its session does, as an answer from the background behind another tool; take the word of
/// the session around it for its own; print the answer where no hook ran yet; or lose who reads what goes on in the background
/// where that is the first call.
#[test]
fn a_hook_leaves_the_answers_to_the_mod_of_its_session() -> Outcome {
    let world = World::new()?;
    Asks(&world).goes_on("{}")?;
    let chat = Chat {
        world: &world,
        name: Asks::NAME,
        shown: "30000",
        carries: Asks::NAME,
    };
    let line = "\"$CO\" code stop";
    // Claude Code runs this hook as soon as the line is in the background, before the line wrote anything.
    let gone = Response {
        background_task_id: Some("b1"),
        ..Response::default()
    };
    assert_eq!(
        chat.answered(line, None, gone)?.updated_tool_output.stdout,
        ""
    );
    let ran = chat.runs(line)?;
    assert!(ran.stdout.starts_with(FOLLOWS), "{ran}");
    assert_eq!(chat.failed(line)?.additional_context, "");
    assert_eq!(chat.prompted()?.additional_context, "");
    let told = chat.brings("ls", None, (&[], 600_000))?;
    assert!(told[0].text.contains(STOP), "{}", told[0].text);
    chat.carried(std::slice::from_ref(&told[0].file))?;

    let within = Chat {
        carries: "5f1c-a7",
        ..chat
    };
    within.runs(line)?;
    let told = within.behind(line, "", None)?.updated_tool_output.stdout;
    assert!(told.contains("still the same as above"), "{told}");
    Ok(())
}

/// Breaks: reckon the room by the signs of usual code, so that one whose every sign is a token of its own goes in past the end of the
/// conversation.
#[test]
fn a_text_of_many_tokens_needs_more_room() -> Outcome {
    for (text, room) in [
        ("aB3+".repeat(40_000), 160_000),
        ("\u{4e02}".repeat(50_000), 150_000),
        (" \t".repeat(80_000), 160_000),
        (" ".repeat(2_400_000), 150_000),
        ("7 ".repeat(80_000), 160_000),
        ("x".repeat(160_000), 160_000),
        ("qzkvj ".repeat(32_000), 128_000),
    ] {
        let world = with_comment(&text)?;
        let chat = Chat {
            carries: Asks::NAME,
            ..Chat::open(&world)?
        };
        let line = "\"$CO\" code long";
        for (window, is_whole) in [(room - 20_000, false), (room + 60_000, true)] {
            chat.runs(line)?;
            let told = chat.brings(line, Some("a1"), (&[], window))?;
            assert_eq!(told.len(), 1);
            assert_eq!(told[0].text.contains(&text), is_whole, "{window}");
            chat.carried(std::slice::from_ref(&told[0].file))?;
        }
    }
    Ok(())
}

/// Breaks: let each answer of usual length into a conversation without room, as many as one line asks for, or beside one that no
/// request carried yet; keep silent that one waits; or never bring it.
#[test]
fn one_answer_alone_goes_past_the_room() -> Outcome {
    let world = with_long(50_000)?;
    let chat = Chat {
        carries: Asks::NAME,
        ..Chat::open(&world)?
    };
    let line = "\"$CO\" code long; \"$CO\" code stop";
    chat.runs(line)?;
    let first = chat.brings(line, Some("a1"), (&[], 0))?;
    let [long] = &first[..] else {
        return Err(format!("{} answers", first.len()).into());
    };
    assert!(long.text.contains(&"x".repeat(50_000)));
    assert!(
        long.text.contains("without room beside these: 1."),
        "no word of the other"
    );
    let held = [long.file.clone()];
    let none = chat.brings("ls", Some("a1"), (&held, 0))?;
    assert!(none.is_empty());
    chat.carried(&held)?;
    let second = chat.brings("ls", Some("a1"), (&[], 0))?;
    assert_eq!(second.len(), 1);
    assert!(second[0].text.contains(STOP), "{}", second[0].text);
    Ok(())
}

/// Breaks: show the two ends of an answer that no call shows where there is room to say where all of its code stands.
#[test]
fn an_answer_that_no_call_shows_names_its_places() -> Outcome {
    for long in [70_000, 40_000] {
        let world = with_long(long)?;
        let chat = Chat::open(&world)?;
        let line = "\"$CO\" code long";
        chat.runs(line)?;
        let told = chat.behind(line, "", None)?.updated_tool_output.stdout;
        let place = format!("\n- `long` src/long.rs:1-3, {} bytes", long + 22);
        assert!(told.contains(&place), "{told}");
        assert!(!told.contains("xxx"), "{told}");
        let (_, file) = told
            .split_once("and stands in ")
            .ok_or("no word of the file")?;
        let (file, _) = file.split_once(". So here").ok_or("no path")?;
        assert!(fs::read_to_string(file)?.contains(&"x".repeat(long)));
    }
    Ok(())
}

/// Breaks: count a history whole where its answer has no room, or leave a commit out of what stands then.
#[test]
fn a_history_without_room_names_its_commits() -> Outcome {
    let world = World::new()?;
    world.commits(("src/long.rs", &"x".repeat(200_000)), "Make it long")?;
    world.commits(("src/long.rs", "fn long() {}\n"), "Make it short")?;
    let chat = Chat {
        carries: Asks::NAME,
        ..Chat::open(&world)?
    };
    // Typed in another folder, git needs the clone's.
    let file = world.clone.join("src/long.rs");
    let line = format!("cd / && \"$CO\" code --history {}", file.display());
    chat.runs(&line)?;
    let told = chat.brings(&line, Some("a1"), (&[], 60_000))?;
    let told = &told[0].text;
    assert!(told.contains(": Make it short\n"), "{told}");
    assert!(told.contains(": Make it long\n"), "{told}");
    let git = format!(
        "`git -C {} show <commit>` prints one.",
        world.clone.canonicalize()?.display()
    );
    assert!(told.contains(&git), "{git}: {told}");
    assert!(told.contains("These are all."), "{told}");
    assert!(!told.contains("xxx"));
    Ok(())
}
