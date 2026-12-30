//! `co hook stop`'s check of its input against the conversation the process walk finds, which tool calls touch Rust, and
//! `co hook failed`'s line beside a cut output. The settings `co hook settings` prints.

use std::{
    collections::BTreeMap,
    error::Error,
    fs,
    io::Write as _,
    path::Path,
    process::{
        Command,
        Output,
        Stdio,
    },
};

use clap::Parser as _;
use co_cli::{
    Cli,
    cmd::hook::{
        Allowed,
        StopInput,
        call::{
            ToolCall,
            ToolInput,
            ToolResponse,
        },
        failed::LIMIT,
        lines::Lines,
    },
};
use co_command::git::GitSettings;
use co_core::{
    Compaction,
    Env,
    Home,
    company::CHECKOUT,
};
use co_review::reading::Printed;
use serde::Deserialize;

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
/// co's, run from the main checkout, or from the session's own folder for the roles of that folder. Break: misspell a
/// subcommand in the table.
#[test]
fn the_printed_settings_call_co_s_own_commands_with_its_git_settings()
-> Result<(), Box<dyn Error>> {
    let out = Command::new(env!("CARGO_BIN_EXE_co"))
        .args(["hook", "settings"])
        .output()?;
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let settings: Settings = serde_json::from_slice(&out.stdout)?;
    assert_eq!(
        settings.env.get(Compaction::VARIABLE).map(String::as_str),
        Some("400000")
    );
    let env = settings
        .env
        .into_iter()
        .map(|(name, value)| (name.into(), value.into()));
    assert_eq!(
        GitSettings::SESSION.first_difference(&Env(env.collect())),
        None
    );
    let events: Vec<&str> = settings.hooks.keys().map(String::as_str).collect();
    assert_eq!(
        events,
        [
            "PostToolUse",
            "PostToolUseFailure",
            "PreCompact",
            "PreToolUse",
            "SessionStart",
            "Stop",
            "UserPromptSubmit"
        ]
    );
    let co = format!("\"$HOME/{CHECKOUT}/bin/co\" ");
    for hook in settings
        .hooks
        .values()
        .flatten()
        .flat_map(|group| &group.hooks)
    {
        let args = match hook.command.strip_prefix("\"$CLAUDE_PROJECT_DIR\"/bin/co ") {
            Some("roles hook") => "roles hook",
            _ => hook
                .command
                .strip_prefix(&co)
                .ok_or(hook.command.as_str())?,
        };
        let args = args.strip_suffix(" || true").unwrap_or(args);
        Cli::try_parse_from(["co"].into_iter().chain(args.split(' ')))
            .map_err(|e| format!("{args}: {e}"))?;
    }
    Ok(())
}

/// The manager's compaction waits until its conversation has its role's size, and nobody else's does. A subagent's does
/// not, whose context the transcript does not count, nor one of a model with a smaller context, nor one whose size does
/// not read. Breaks: hold at the size itself, hold whoever has no size of its own, or leave out the half of the window.
#[test]
fn a_compaction_waits_until_the_conversation_has_its_role_s_size()
-> Result<(), Box<dyn Error>> {
    let home = tempfile::tempdir()?;
    let transcript = home.path().join("a.jsonl");
    let compact = |role: Option<&str>, context: &str, more: &str| {
        Lines::of(&Home::at(home.path())).renew("c-1", role)?;
        fs::write(&transcript, format!("{context}\n"))?;
        let mut hook = Command::new(env!("CARGO_BIN_EXE_co"))
            .args(["hook", "compact"])
            .env("HOME", home.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let input = format!(
            r#"{{"session_id":"c-1","hook_event_name":"PreCompact","trigger":"auto","transcript_path":{:?}{more}}}"#,
            transcript
        );
        hook.stdin
            .take()
            .ok_or("no standard input")?
            .write_all(input.as_bytes())?;
        let out = hook.wait_with_output()?;
        assert!(out.status.success(), "{out:?}");
        Ok::<_, Box<dyn Error>>(String::from_utf8(out.stdout)?)
    };
    let holding = |tokens: u64| {
        format!(
            r#"{{"type":"assistant","message":{{"usage":{{"input_tokens":2,"cache_read_input_tokens":{}}}}}}}"#,
            tokens - 2
        )
    };
    assert_eq!(
        compact(Some("manager"), &holding(599_999), "")?,
        "{\"decision\":\"block\",\"reason\":\"the conversation holds 599999 tokens, and its role's is compacted at \
         600000\"}\n"
    );
    for (role, context, more) in [
        (Some("manager"), holding(600_000), ""),
        (Some("manager"), holding(199_999), ""),
        (Some("manager"), holding(500_000), r#","agent_id":"a-1""#),
        (Some("manager"), "no call yet".to_owned(), ""),
        (Some("developer"), holding(380_000), ""),
        (None, holding(380_000), ""),
    ] {
        assert_eq!(compact(role, &context, more)?, "", "{role:?} {context}");
    }
    Ok(())
}

fn input(session: Option<&str>) -> StopInput {
    StopInput {
        session_id: session.map(str::to_owned),
        stop_hook_active: false,
        transcript_path: None,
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

/// Breaks: take a message's text for work on the request it names; or a number for a request's that another command of the
/// line takes, or an option.
#[test]
fn a_command_names_the_requests_it_works_on() {
    let cases: [(&str, &[u64]); 16] = [
        ("gh pr view 202 -R acme/site", &[202]),
        (
            "co pr diff https://github.com/acme/site/pull/202 --since",
            &[202],
        ),
        (
            "git fetch origin pull/202/head && git diff FETCH_HEAD~3",
            &[202],
        ),
        (
            "co verdict T-0001 https://github.com/acme/site/pull/7 approve --sha abc",
            &[7],
        ),
        ("for n in 7 8; do gh pr checks $n; done", &[]),
        (
            "co msg send dev-1 --body-file - <<'E'\nRead https://github.com/acme/site/pull/202\nE",
            &[],
        ),
        (
            "cat > note.md <<'E'\nhttps://github.com/acme/site/pull/202\nE",
            &[],
        ),
        ("sleep 30; tail -5 run.log", &[]),
        ("co msg show 202", &[]),
        ("gh pr view 12 | head -40", &[12]),
        ("gh pr view 12 | tail -n 40", &[12]),
        ("gh pr list --limit 40 -R acme/site", &[]),
        ("gh -R acme/site pr checks 12 --watch -i 30", &[12]),
        ("timeout 60 gh pr checks 12", &[12]),
        (
            "for run in 9001 9002; do gh run view $run; done; gh pr diff 12",
            &[12],
        ),
        ("gh pr view 12; co run out 40122; echo pr 5", &[12]),
    ];
    for (command, requests) in cases {
        assert_eq!(
            shell(command, "").requests(),
            requests.iter().copied().collect(),
            "{command}"
        );
    }
}

/// Each way a call touches Rust counts, and none of the others does. Break: leave Bash's output unread, and
/// `co pr diff` of a `.rs` file counts as none.
#[test]
fn a_call_touches_rust_by_a_rs_file_a_cargo_run_or_a_diff_of_one() {
    let diff = |file: &str| {
        format!("diff --git a/{file} b/{file}\n--- a/{file}\n+++ b/{file}\n@@ -1 +1 @@\n")
    };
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
            shell(
                "co pr diff https://github.com/o/r/pull/9",
                &diff("src/main.rs"),
            ),
            true,
        ),
        (grep("fn main", None, Some("rust")), true),
        (grep("fn main", Some("*.rs"), None), true),
        (call("Glob", glob), true),
        (shell("cat Cargo.toml", "[workspace]"), false),
        (
            shell(
                "co pr diff https://github.com/o/r/pull/9",
                &diff("src/app.ts"),
            ),
            false,
        ),
        (grep("\\.rs$", None, None), false),
        (read("/w/rs/notes.md"), false),
    ];
    for (call, touches) in cases {
        assert_eq!(call.touches_rust(), touches, "{call:?}");
    }
}

/// `co hook failed` on `input`, in a session that keeps `limit` characters of a command's output, or sets no limit.
fn failed(input: &str, limit: Option<&str>) -> Result<Output, Box<dyn Error>> {
    hook("failed", input, limit)
}

/// `co hook <name>` on `input`, in a session that keeps `limit` characters of a command's output, or sets no limit.
fn hook(name: &str, input: &str, limit: Option<&str>) -> Result<Output, Box<dyn Error>> {
    hook_at(name, input, limit, None)
}

/// What `co hook <name>` answers `input` in the home `home`; in the test's own where it is none.
fn hook_at(
    name: &str,
    input: &str,
    limit: Option<&str>,
    home: Option<&Path>,
) -> Result<Output, Box<dyn Error>> {
    let limit = limit.map(|limit| (LIMIT, limit));
    hook_in(name, input, limit.as_slice(), home)
}

/// What `co hook <name>` answers `input` in a session with the variables `env` that say what is kept of an output, in the home
/// `home`; in the test's own where it is none.
fn hook_in(
    name: &str,
    input: &str,
    env: &[(&str, &str)],
    home: Option<&Path>,
) -> Result<Output, Box<dyn Error>> {
    let mut command = Command::new(env!("CARGO_BIN_EXE_co"));
    command.args(["hook", name]);
    command.env_remove(LIMIT).env_remove(Printed::VARIABLE);
    command.envs(env.iter().copied());
    if let Some(home) = home {
        command.env("HOME", home);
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

/// A failed command's output that fills the limit may have lost its end, and the member reads so beside it; a shorter one
/// adds nothing. Claude Code trims the newline the cut left, so an output one short of the limit was cut too. A failure
/// that names no exit code is all output.
/// Break: compare without what an output can seem shorter; the output of 9,999 adds nothing. Or drop the first line
/// whatever it says; the one without an exit code adds nothing.
#[test]
fn a_failed_command_s_cut_output_is_named() -> Result<(), Box<dyn Error>> {
    let input = |opens: &str, length: usize| {
        let output = "x".repeat(length);
        format!(
            r#"{{"hook_event_name":"PostToolUseFailure","tool_name":"Bash","error":"{opens}{output}"}}"#
        )
    };
    let said = r#"{"hookSpecificOutput":{"hookEventName":"PostToolUseFailure","additionalContext":"The end of this command's output may be missing: Claude Code keeps only its first 10000 bytes. If it changes nothing, run it again into a file, `<command> > <file> 2>&1`, and read the file's last lines."}}"#;
    let exited = r"Exit code 3\n";
    for (opens, length, limit, answer) in [
        (exited, 10_000, Some("10000"), format!("{said}\n")),
        (exited, 9_999, Some("10000"), format!("{said}\n")),
        ("", 10_000, Some("10000"), format!("{said}\n")),
        (exited, 9_000, Some("10000"), String::new()),
        (exited, 10_000, None, String::new()),
    ] {
        let out = failed(&input(opens, length), limit)?;
        assert_eq!(out.status.code(), Some(0));
        assert_eq!(
            String::from_utf8(out.stdout)?,
            answer,
            "{length} of {limit:?}"
        );
    }
    Ok(())
}

/// What Claude Code hands the hook of a command that failed, once it took `left_out` characters out of the middle.
fn without_middle(left_out: usize) -> String {
    let (before, after) = ("x".repeat(4_988), "x".repeat(5_000));
    format!(
        r"Exit code 1\n{before}\n\n... [{left_out} characters truncated] ...\n\n{after}"
    )
}

/// What Claude Code hands the hook of a command that printed `lines` numbered lines in Cyrillic and failed: of its first
/// 30,000 bytes the two ends, of 5,000 characters each.
fn cyrillic(lines: usize) -> String {
    let mut printed = String::from("Exit code 1");
    let opens = printed.len() + 1;
    for line in 1..=lines {
        printed.push_str(&format!("\nстрока номер {line}"));
    }
    let kept = printed.floor_char_boundary(opens + 30_000);
    let kept: Vec<char> = printed[..kept].chars().collect();
    let left_out = kept.len() - 10_000;
    let before: String = kept[..5_000].iter().collect();
    let after: String = kept[5_000 + left_out..].iter().collect();
    format!("{before}\n\n... [{left_out} characters truncated] ...\n\n{after}")
        .replace('\n', r"\n")
}

/// Claude Code leaves 10,000 characters of any failed command's output, so what it took out of the middle counts towards the
/// limit: that of `CO_OUTPUT_SHOWN`, which stands beside `bashOutputMaxChars`, else of `BASH_MAX_OUTPUT_LENGTH`, else 30,000.
/// The numbers of 19,804, 99,357 and 117,804 are those of `seq 1 20000; false` and `seq 1 30000; false` in Claude Code 2.1.354.
/// Break: count only the text that came; no lost end is told. Or let the variable win over the setting; the output of
/// 109,357 that is there to its end is told as cut. Or believe the line wherever it stands; the command's own is counted.
/// Or add the characters of the middle to the bytes that came; the lost end of the 1,600 lines in Cyrillic is not told.
#[test]
fn the_middle_that_is_missing_counts_towards_the_limit() -> Result<(), Box<dyn Error>> {
    let own = r"Exit code 1\na log\n\n... [99357 characters truncated] ...\n\nits end";
    let (variable, setting) = ((LIMIT, "30000"), (Printed::VARIABLE, "128000"));
    for (error, env, limit) in [
        (without_middle(19_804), &[variable][..], Some(30_000)),
        (without_middle(19_804), &[], Some(30_000)),
        (without_middle(9_804), &[(LIMIT, "20000")], Some(20_000)),
        (without_middle(1_855), &[variable], None),
        (without_middle(99_357), &[variable, setting], None),
        (without_middle(117_804), &[variable, setting], Some(128_000)),
        (own.to_owned(), &[variable], None),
        (cyrillic(1_600), &[variable], Some(30_000)),
        (cyrillic(900), &[variable], None),
    ] {
        let input = format!(
            r#"{{"hook_event_name":"PostToolUseFailure","tool_name":"Bash","error":"{error}"}}"#
        );
        let out = hook_in("failed", &input, env, None)?;
        let said = String::from_utf8(out.stdout)?;
        let told = limit.map(|limit| {
            format!("may be missing: Claude Code keeps only its first {limit} bytes")
        });
        match told {
            Some(told) => assert!(said.contains(&told), "{env:?}: {said}"),
            None => assert_eq!(said, "", "{env:?}"),
        }
    }
    Ok(())
}

/// A call that marked messages read, by whatever command line, whose output was cut names them: by id where the file the
/// output went to holds them, or, for a failed command, in the inbox's whole list. A short output, one whose file holds
/// none of them, and a call that marked nothing name nothing, whatever words stand in its command line.
/// Break: read the file's name as `persisted_output_path`; the long output adds nothing. Name all that the call marked;
/// the message the file does not hold is named. Judge by the command line; the script's messages are not named.
#[test]
fn a_cut_output_that_read_messages_says_where_they_are() -> Result<(), Box<dyn Error>> {
    let folder = tempfile::tempdir()?;
    let answer = |name: &str, output: &str| -> Result<(String, String), Box<dyn Error>> {
        let file = folder.path().join(name).display().to_string();
        fs::write(&file, output)?;
        let answer =
            format!(r#""tool_response":{{"stdout":"","persistedOutputPath":"{file}"}}"#);
        Ok((file, answer))
    };
    let (file, messages) = answer(
        "messages.txt",
        "a log\nM-200012 from lead-2 to dev-2 (dev-2) at 04:50\n\nM-200013 from manager to dev-2 (dev-2) at 04:51\nGo.\n",
    )?;
    let (_, log) = answer("log.txt", "a line from a log\n")?;
    let short = r#""tool_response":{"stdout":"M-200012 from lead-2"}"#;
    let cut = format!(r#""error":"{}""#, without_middle(19_804));
    let middle = format!(r#""error":"{}""#, without_middle(1_855));
    let in_file = format!(
        "The file {file} holds messages M-200012, M-200013, which count as read now"
    );
    let in_list = "run `co msg inbox --all > <file>`";
    let read = ["M-200012", "M-200013", "M-200014"];
    let (script, inbox) = ("./morning.sh", "date; bin/co msg inbox < /dev/null");
    for (name, command, read, answer, says) in [
        (
            "post",
            script,
            &read[..],
            messages.as_str(),
            Some(in_file.as_str()),
        ),
        ("post", inbox, &[], &messages, None),
        ("post", script, &read, &log, None),
        ("post", script, &read, short, None),
        ("failed", script, &read, &cut, Some(in_list)),
        ("failed", script, &read, &middle, Some(in_list)),
        ("failed", inbox, &[], &cut, None),
    ] {
        let home = tempfile::tempdir()?;
        let ids = read
            .iter()
            .map(|id| id.parse())
            .collect::<Result<Vec<_>, _>>()?;
        Lines::of(&Home::at(home.path())).note_read(&"c-1".parse()?, &ids)?;
        let input = format!(
            r#"{{"session_id":"c-1","tool_name":"Bash","tool_input":{{"command":"{command}"}},{answer}}}"#
        );
        let out = hook_at(name, &input, Some("30000"), Some(home.path()))?;
        let said = String::from_utf8(out.stdout)?;
        let named = [in_file.as_str(), in_list, "count as read"]
            .into_iter()
            .filter(|line| said.contains(line))
            .count();
        match says {
            Some(line) => assert!(said.contains(line), "{name} {command}: {said}"),
            None => assert_eq!(named, 0, "{name} {command}: {said}"),
        }
    }
    Ok(())
}

/// Of two calls that ran at once, a helper's for one, the one that ends first leaves the messages that the other marked read,
/// whether it ended well or failed.
/// Break: take the whole note with the first call; the second one's messages are not named.
#[test]
fn a_call_leaves_the_messages_that_the_one_beside_it_read() -> Result<(), Box<dyn Error>>
{
    let folder = tempfile::tempdir()?;
    let file = folder.path().join("messages.txt");
    fs::write(&file, "M-200013 from manager to dev-2 (dev-2) at 04:51\n")?;
    let file = file.display();
    let long =
        format!(r#""tool_response":{{"stdout":"","persistedOutputPath":"{file}"}}"#);
    let told = format!("The file {file} holds messages M-200013, which count as read");
    for (name, first) in [
        (
            "post",
            r#""tool_response":{"stdout":"M-200012 from lead-2"}"#,
        ),
        ("failed", r#""error":"Exit code 1\nM-200012 from lead-2""#),
    ] {
        let home = tempfile::tempdir()?;
        let ids = ["M-200012".parse()?, "M-200013".parse()?];
        Lines::of(&Home::at(home.path())).note_read(&"c-1".parse()?, &ids)?;
        let ends = |name: &str, answer: &str| -> Result<String, Box<dyn Error>> {
            let input = format!(
                r#"{{"session_id":"c-1","tool_name":"Bash","tool_input":{{"command":"./morning.sh"}},{answer}}}"#
            );
            let out = hook_at(name, &input, Some("10000"), Some(home.path()))?;
            Ok(String::from_utf8(out.stdout)?)
        };
        let said = ends(name, first)?;
        assert!(!said.contains("as read"), "{name}: {said}");
        let said = ends("post", &long)?;
        assert!(said.contains(&told), "after {name}: {said}");
        let said = ends("post", &long)?;
        assert!(!said.contains("as read"), "told twice: {said}");
    }
    Ok(())
}

/// An input that does not read never holds the call: exit 0, nothing for the conversation, one line on standard error.
#[test]
fn a_failure_that_does_not_read_adds_nothing() -> Result<(), Box<dyn Error>> {
    let out = failed("no json", Some("10000"))?;
    assert_eq!(
        (out.status.code(), out.stdout.as_slice()),
        (Some(0), &b""[..])
    );
    assert!(String::from_utf8(out.stderr)?.starts_with("co hook failed: "));
    Ok(())
}
