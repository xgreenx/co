//! `co hook stop`'s check of its input against the conversation the process walk finds, and the Rust rules `co hook
//! post` adds once to a due conversation's first tool call on a `.rs` file, and `co hook failed`'s line
//! beside a cut output. The settings `co hook settings` prints.

use std::collections::BTreeMap;
use std::error::Error;
use std::fs;
use std::io::Write as _;
use std::os::unix::fs::symlink;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

use clap::Parser as _;
use co_cli::Cli;
use co_cli::cmd::hook::failed::LIMIT;
use co_cli::cmd::hook::post::Conversation;
use co_cli::cmd::hook::rules::{Heading, Rules, RulesError, ToolCall, ToolInput, ToolResponse};
use co_cli::cmd::hook::{Allowed, StopInput};
use co_command::git::GitSettings;
use co_core::company::CHECKOUT;
use co_core::{Env, Home};
use serde::Deserialize;
use tempfile::TempDir;

/// `.claude/settings.json` as Claude Code reads it.
#[derive(Deserialize)]
struct Settings {
    hooks: BTreeMap<String, Vec<Group>>,
    env: BTreeMap<String, String>,
}

#[derive(Deserialize)]
struct Group {
    hooks: Vec<Entry>,
}

#[derive(Deserialize)]
struct Entry {
    command: String,
}

/// A session with the printed settings gets the git variables `co shims` wants, and each hook's command is one of
/// co's, run from the main checkout. Break: misspell a subcommand in the table.
#[test]
fn the_printed_settings_call_co_s_own_commands_with_its_git_settings() -> Result<(), Box<dyn Error>> {
    let out = Command::new(env!("CARGO_BIN_EXE_co"))
        .args(["hook", "settings"])
        .output()?;
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let settings: Settings = serde_json::from_slice(&out.stdout)?;
    let env = settings
        .env
        .into_iter()
        .map(|(name, value)| (name.into(), value.into()));
    assert_eq!(GitSettings::SESSION.first_difference(&Env(env.collect())), None);
    let events: Vec<&str> = settings.hooks.keys().map(String::as_str).collect();
    assert_eq!(
        events,
        [
            "PostToolUse",
            "PostToolUseFailure",
            "PreToolUse",
            "SessionStart",
            "Stop",
            "UserPromptSubmit"
        ]
    );
    let co = format!("\"$HOME/{CHECKOUT}/bin/co\" ");
    for hook in settings.hooks.values().flatten().flat_map(|group| &group.hooks) {
        let args = hook.command.strip_prefix(&co).ok_or(hook.command.as_str())?;
        let args = args.strip_suffix(" || true").unwrap_or(args);
        Cli::try_parse_from(["co"].into_iter().chain(args.split(' '))).map_err(|e| format!("{args}: {e}"))?;
    }
    Ok(())
}

fn input(session: Option<&str>) -> StopInput {
    StopInput {
        session_id: session.map(str::to_owned),
        stop_hook_active: false,
        last_assistant_message: None,
    }
}

/// Break: compare nothing; the input naming c-1 passes in c-2's process.
#[test]
fn an_input_naming_another_conversation_than_the_walk_s_lets_the_turn_end_naming_both() {
    match input(Some("c-1")).matches(Some("c-2")) {
        Err(allowed @ Allowed::Elsewhere { .. }) => assert_eq!(
            allowed.to_string(),
            "standard input names conversation c-1, but this process runs in c-2"
        ),
        other => panic!("not refused as elsewhere: {other:?}"),
    }
}

#[test]
fn an_input_naming_the_walk_s_conversation_or_either_naming_none_passes() {
    for (given, walked) in [
        (Some("c-1"), Some("c-1")),
        (None, Some("c-1")),
        (Some("c-1"), None),
        (None, None),
    ] {
        let checked = input(given).matches(walked);
        assert!(checked.is_ok(), "{given:?} in {walked:?}: {checked:?}");
    }
}

/// The skill as it lies at `~/.claude/skills/rust-code-quality/SKILL.md`: frontmatter, then the rules.
const SKILL: &str =
    "---\nname: rust-code-quality\ndescription: the listing's line\n---\n\n# Rust code quality\n- No `unwrap`.\n";
/// The conversation the calls belong to.
const CONVERSATION: &str = "5f1c-a7";

/// A home holding the skill, and its marks.
struct Desk {
    home: TempDir,
    rules: Rules,
}

impl Desk {
    fn open() -> Desk {
        let home = tempfile::tempdir().expect("a home");
        let skill = Home::at(home.path()).rust_rules();
        fs::create_dir_all(skill.parent().expect("the skill's folder")).expect("the skill's folder");
        fs::write(&skill, SKILL).expect("the skill");
        let rules = Rules::of(&Home::at(home.path()));
        Desk { home, rules }
    }

    /// What `co hook post` adds after `call` on the conversation's main thread.
    fn take(&self, call: &ToolCall) -> Option<String> {
        let conversation: Conversation = CONVERSATION.parse().expect("a conversation");
        self.rules.take(&conversation, call)
    }

    fn is_due(&self) -> bool {
        self.rules.is_due(&CONVERSATION.parse().expect("a conversation"))
    }

    fn mark(&self) -> PathBuf {
        Home::at(self.home.path()).rules_due().join(CONVERSATION)
    }
}

/// A call of `tool` given `input`, answering nothing.
fn call(tool: &str, input: ToolInput) -> ToolCall {
    ToolCall {
        tool_name: tool.to_owned(),
        tool_input: input,
        tool_response: None,
        error: None,
    }
}

/// A Read of `file`.
fn read(file: &str) -> ToolCall {
    let input = ToolInput {
        file_path: Some(file.to_owned()),
        ..ToolInput::default()
    };
    call("Read", input)
}

/// A Bash call running `command` and printing `stdout`.
fn shell(command: &str, stdout: &str) -> ToolCall {
    let input = ToolInput {
        command: Some(command.to_owned()),
        ..ToolInput::default()
    };
    ToolCall {
        tool_response: Some(ToolResponse {
            stdout: Some(stdout.to_owned()),
            ..ToolResponse::default()
        }),
        ..call("Bash", input)
    }
}

/// A due conversation's first call on a `.rs` file adds the rules, past the skill's frontmatter, and takes the mark;
/// a call on no Rust leaves it; a compaction's card marks it due again. Break: keep the mark after adding the rules,
/// and the second Rust call adds them again.
#[test]
fn a_due_conversation_s_first_rust_call_adds_the_rules_once() {
    let desk = Desk::open();
    let rust = read("/work/src/lib.rs");
    assert!(!desk.is_due(), "no mark before the card");
    desk.rules.due(CONVERSATION).expect("marked");
    assert!(desk.is_due());
    assert_eq!(desk.take(&read("/work/README.md")), None);
    assert!(desk.is_due(), "a call on no Rust leaves the mark");
    let rules = format!("{Heading}\n\n# Rust code quality\n- No `unwrap`.\n");
    assert_eq!(desk.take(&rust), Some(rules));
    assert!(!desk.is_due(), "once a conversation");
    assert_eq!(desk.take(&rust), None, "a take without the mark adds nothing");
    desk.rules.due(CONVERSATION).expect("marked again");
    assert!(desk.take(&rust).is_some(), "again after a compaction");
}

/// Each way a call touches Rust takes the rules, and none of the others does. Break: leave Bash's output unread, and
/// `co pr diff` of a `.rs` file adds nothing.
#[test]
fn a_call_touches_rust_by_a_rs_file_a_cargo_run_or_a_diff_of_one() {
    let diff = |file: &str| format!("diff --git a/{file} b/{file}\n--- a/{file}\n+++ b/{file}\n@@ -1 +1 @@\n");
    let grep = |pattern: &str, glob: Option<&str>, kind: Option<&str>| {
        let input = ToolInput {
            pattern: Some(pattern.to_owned()),
            glob: glob.map(str::to_owned),
            kind: kind.map(str::to_owned),
            ..ToolInput::default()
        };
        call("Grep", input)
    };
    let glob = ToolInput {
        pattern: Some("crates/**/*.rs".to_owned()),
        ..ToolInput::default()
    };
    let edit = ToolInput {
        file_path: Some("/w/src/a.rs".to_owned()),
        ..ToolInput::default()
    };
    let cases = [
        (read("/w/src/a.rs"), true),
        (call("MultiEdit", edit), true),
        (shell("sed -n 1,9p crates/a/src/b.rs", ""), true),
        (shell("nice -n 15 cargo test -p co-cli", ""), true),
        (shell("grep -rn foo --include='*.rs' .", ""), true),
        (
            shell("co pr diff https://github.com/o/r/pull/9", &diff("src/main.rs")),
            true,
        ),
        (grep("fn main", None, Some("rust")), true),
        (grep("fn main", Some("*.rs"), None), true),
        (call("Glob", glob), true),
        (shell("cat Cargo.toml", "[workspace]"), false),
        (
            shell("co pr diff https://github.com/o/r/pull/9", &diff("src/app.ts")),
            false,
        ),
        (grep("\\.rs$", None, None), false),
        (read("/w/rs/notes.md"), false),
    ];
    for (call, touches) in cases {
        assert_eq!(call.touches_rust(), touches, "{call:?}");
    }
}

/// A skill that does not read adds nothing and keeps the mark for a later call; a mark is never made through a link,
/// nor named by a path. Break: open the mark following links, and the planted link's target is written.
#[test]
fn an_unread_skill_keeps_the_mark_and_a_mark_follows_no_link() {
    let desk = Desk::open();
    let rust = read("/w/src/a.rs");
    let skill = Home::at(desk.home.path()).rust_rules();
    desk.rules.due(CONVERSATION).expect("marked");
    fs::remove_file(&skill).expect("the skill goes");
    assert_eq!(desk.take(&rust), None);
    assert!(desk.is_due(), "the mark stays for a later call");
    fs::write(&skill, SKILL).expect("the skill is back");
    assert!(desk.take(&rust).is_some());

    let target = desk.home.path().join("target.txt");
    fs::write(&target, "kept").expect("the target");
    symlink(&target, desk.mark()).expect("a planted link");
    assert!(matches!(desk.rules.due(CONVERSATION), Err(RulesError::Io { .. })));
    assert_eq!(fs::read_to_string(&target).expect("the target"), "kept");
    assert!(matches!(desk.rules.due("../../.ssh/id"), Err(RulesError::Named(_))));
}

/// A home without the skill marks no conversation, so no call on a `.rs` file warns of it. Break: mark it all the same.
#[test]
fn a_home_without_the_skill_marks_no_conversation() {
    let desk = Desk::open();
    fs::remove_file(Home::at(desk.home.path()).rust_rules()).expect("the skill goes");

    desk.rules.due(CONVERSATION).expect("nothing to mark");

    assert!(!desk.is_due());
}

/// A due conversation that reads the skill itself, by Read, by a command or by the Skill tool, takes the mark and
/// gets no second copy at its first Rust call. Break: leave the mark at a read of the skill, and the Rust call after
/// adds the rules.
#[test]
fn a_conversation_that_reads_the_rules_itself_gets_no_second_copy() {
    let desk = Desk::open();
    let skill = ToolInput {
        skill: Some("rust-code-quality".to_owned()),
        ..ToolInput::default()
    };
    let reads = [
        read(&Home::at(desk.home.path()).rust_rules().to_string_lossy()),
        shell("cat ~/.claude/skills/rust-code-quality/SKILL.md", "---\n"),
        call("Skill", skill),
    ];
    for itself in reads {
        desk.rules.due(CONVERSATION).expect("marked");
        assert_eq!(desk.take(&itself), None, "{itself:?}");
        assert_eq!(desk.take(&read("/w/src/a.rs")), None, "after {itself:?}");
    }
    desk.rules.due(CONVERSATION).expect("marked");
    assert_eq!(desk.take(&shell("cat ~/.claude/skills/no-water/SKILL.md", "")), None);
    assert!(desk.is_due(), "another skill's read leaves the mark");
}

/// `co hook failed` on `input`, in a session that keeps `limit` characters of a command's output, or sets no limit.
fn failed(input: &str, limit: Option<&str>) -> Result<Output, Box<dyn Error>> {
    hook("failed", input, limit)
}

/// `co hook <name>` on `input`, in a session that keeps `limit` characters of a command's output, or sets no limit.
fn hook(name: &str, input: &str, limit: Option<&str>) -> Result<Output, Box<dyn Error>> {
    let mut command = Command::new(env!("CARGO_BIN_EXE_co"));
    command.args(["hook", name]).env_remove(LIMIT);
    if let Some(limit) = limit {
        command.env(LIMIT, limit);
    }
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    child
        .stdin
        .take()
        .ok_or("no standard input")?
        .write_all(input.as_bytes())?;
    Ok(child.wait_with_output()?)
}

/// A failed command's output that fills the limit lost its end, and the member reads so beside it; a shorter one, and
/// one in a session with no limit, adds nothing. Claude Code trims the newline the cut left, so an output one short of
/// the limit was cut too.
/// Break: compare without the trimmed characters; the output of 9,999 adds nothing.
#[test]
fn a_failed_command_s_cut_output_is_named() -> Result<(), Box<dyn Error>> {
    let input = |length: usize| {
        let output = "x".repeat(length);
        format!(r#"{{"hook_event_name":"PostToolUseFailure","tool_name":"Bash","error":"Exit code 3\n{output}"}}"#)
    };
    let said = r#"{"hookSpecificOutput":{"hookEventName":"PostToolUseFailure","additionalContext":"The end of this command's output is missing: only its first 10000 characters are here. If it changes nothing, run it again into a file, `<command> > <file> 2>&1`, and read the file's last lines."}}"#;
    for (length, limit, answer) in [
        (10_000, Some("10000"), format!("{said}\n")),
        (9_999, Some("10000"), format!("{said}\n")),
        (9_000, Some("10000"), String::new()),
        (10_000, None, String::new()),
    ] {
        let out = failed(&input(length), limit)?;
        assert_eq!(out.status.code(), Some(0));
        assert_eq!(String::from_utf8(out.stdout)?, answer, "{length} of {limit:?}");
    }
    Ok(())
}

/// `co msg inbox` marks what it prints read, so a cut output names its messages: by id in the file the output went to,
/// or, for a failed command, in the inbox's whole list. An output that holds no message, a short one, and a cut one
/// that marked nothing name nothing.
/// Break: read the file's name as `persisted_output_path`; the long output adds nothing.
#[test]
fn a_cut_output_that_read_messages_says_where_they_are() -> Result<(), Box<dyn Error>> {
    let folder = tempfile::tempdir()?;
    let answer = |name: &str, output: &str| -> Result<(String, String), Box<dyn Error>> {
        let file = folder.path().join(name).display().to_string();
        fs::write(&file, output)?;
        let answer = format!(r#""tool_response":{{"stdout":"","persistedOutputPath":"{file}"}}"#);
        Ok((file, answer))
    };
    let (file, messages) = answer(
        "messages.txt",
        "a log\nM-200012 from lead-2 to dev-2 (dev-2) at 04:50\nM-200009 from lead-2 waits\n\nM-200013 from manager to dev-2 (dev-2) at 04:51\nGo.\n",
    )?;
    let (_, log) = answer("log.txt", "a line from a log\n")?;
    let short = r#""tool_response":{"stdout":"no unread messages"}"#;
    let cut = format!(r#""error":"Exit code 1\n{}""#, "x".repeat(10_000));
    let in_file = format!("The file {file} holds messages M-200012, M-200013, which count as read now");
    let in_list = "run `co msg inbox --all > <file>`";
    let inbox = "date; bin/co msg inbox < /dev/null";
    for (name, command, answer, says) in [
        ("post", inbox, messages.as_str(), Some(in_file.as_str())),
        ("post", "seq 1 5000", &messages, None),
        ("post", inbox, &log, None),
        ("post", inbox, short, None),
        ("failed", inbox, &cut, Some(in_list)),
    ] {
        let input = format!(r#"{{"tool_name":"Bash","tool_input":{{"command":"{command}"}},{answer}}}"#);
        let said = String::from_utf8(hook(name, &input, Some("10000"))?.stdout)?;
        match says {
            Some(line) => assert!(said.contains(line), "{name} {command}: {said}"),
            None => assert_eq!(said, "", "{name} {command}"),
        }
    }
    let input = format!(r#"{{"tool_name":"Bash","tool_input":{{"command":"seq 1 5000"}},{cut}}}"#);
    let said = String::from_utf8(hook("failed", &input, Some("10000"))?.stdout)?;
    assert!(!said.contains(in_list), "a command that marked nothing: {said}");
    Ok(())
}

/// An input that does not read never holds the call: exit 0, nothing for the conversation, one line on standard error.
#[test]
fn a_failure_that_does_not_read_adds_nothing() -> Result<(), Box<dyn Error>> {
    let out = failed("no json", Some("10000"))?;
    assert_eq!((out.status.code(), out.stdout.as_slice()), (Some(0), &b""[..]));
    assert!(String::from_utf8(out.stderr)?.starts_with("co hook failed: "));
    Ok(())
}
