//! The lines the trigger rules say in a running conversation: what fires each kind of condition and what does not,
//! once per conversation, and the line a reply to the owner owes when it names a pull request without its link.

use std::{
    convert::Infallible,
    error::Error,
    fs::{
        self,
        OpenOptions,
        Permissions,
    },
    io::{
        self,
        Write as _,
    },
    os::unix::fs::PermissionsExt as _,
    path::{
        Path,
        PathBuf,
    },
    process::{
        Command,
        Stdio,
    },
};

use co_cli::cmd::hook::{
    call::{
        ToolCall,
        ToolInput,
        ToolResponse,
    },
    lines::{
        Line,
        Lines,
        LinesError,
        Rooms,
    },
    post::Conversation,
    triggers::Table,
};
use co_core::{
    Build,
    Home,
    HookRoom,
    MANAGER,
    daemon::StoreId,
};
use co_watch::{
    duty::{
        Duty,
        News,
        Records,
    },
    power::{
        Charge,
        Outage,
        Power,
        PowerTold,
        Supply,
    },
};
use jiff::Timestamp;
use serde::Serialize;
use tempfile::TempDir;

use crate::triggers::read;

/// The conversation the calls belong to.
const CONVERSATION: &str = "5f1c-a7";

/// A home and the marks in it.
pub(crate) struct Desk {
    pub(crate) home: TempDir,
    table: Table,
}

impl Desk {
    pub(crate) fn open(table: Table) -> Desk {
        let home = tempfile::tempdir().expect("a home");
        Desk { home, table }
    }

    fn lines(&self) -> Lines {
        Lines::of(&Home::at(self.home.path()))
    }

    /// The file `name` among the marks of [`CONVERSATION`].
    fn mark(&self, name: &str) -> PathBuf {
        Home::at(self.home.path())
            .cache("co/lines")
            .join(CONVERSATION)
            .join(name)
    }

    /// The line `call` adds to `conversation`.
    fn take(&self, conversation: &str, call: &ToolCall) -> Vec<String> {
        let conversation: Conversation = conversation.parse().expect("a conversation");
        self.take_in(&conversation, call, HookRoom::hook())
    }

    /// The line `call` adds to `conversation` in what is left of `room`.
    fn take_in(
        &self,
        conversation: &Conversation,
        call: &ToolCall,
        room: HookRoom,
    ) -> Vec<String> {
        let line = self.placed(conversation, call, [room, HookRoom::none()]);
        let line = line.map(|line| match line {
            Line::Beside(line) | Line::Behind(line) => line,
        });
        line.into_iter().collect()
    }

    /// The same in what is left beside the call and behind its output, by where it stands.
    fn placed(
        &self,
        conversation: &Conversation,
        call: &ToolCall,
        [beside, behind]: [HookRoom; 2],
    ) -> Option<Line> {
        let lines = self.lines();
        lines.read(&self.table, conversation, call);
        lines.take(
            conversation,
            self.table.said_on(call, self.home.path()),
            &mut Rooms { beside, behind },
        )
    }

    /// The line `reply` owes the conversation, as its next hook takes it.
    fn owed(&self, reply: &str) -> Option<String> {
        let conversation: Conversation = CONVERSATION.parse().expect("a conversation");
        self.lines()
            .replied(&self.table, &conversation, reply)
            .expect("the reply reads");
        self.lines().owed(&conversation).expect("the line reads")
    }

    /// What `co hook <hook>` prints for `input` in this home, whose store is a copy without a daemon.
    pub(crate) fn hook(&self, hook: &str, input: &str) -> Result<String, Box<dyn Error>> {
        let mut child = Command::new(env!("CARGO_BIN_EXE_co"))
            .args(["hook", hook])
            .env("HOME", self.home.path())
            .env("CO_STORE", self.home.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        child
            .stdin
            .take()
            .ok_or("no standard input")?
            .write_all(input.as_bytes())?;
        Ok(String::from_utf8(child.wait_with_output()?.stdout)?)
    }
}

/// A Bash call running `command` and printing `stdout`.
fn shell(command: &str, stdout: &str) -> ToolCall {
    ToolCall {
        tool_name: "Bash".to_owned(),
        tool_input: ToolInput {
            command: Some(command.to_owned()),
            ..ToolInput::default()
        },
        tool_response: Some(ToolResponse {
            stdout: Some(stdout.to_owned()),
            ..ToolResponse::default()
        }),
        error: None,
    }
}

/// A call that the build's rules are asked about.
trait Fires {
    /// The build's rules that it fires.
    fn fired(&self) -> Vec<String>;
}

impl Fires for ToolCall {
    fn fired(&self) -> Vec<String> {
        let table = Table::of(&Build::compiled()).expect("the build's table");
        table
            .said_on(self, Path::new("/no/such/disk"))
            .filter(|said| said.files.is_empty())
            .map(|said| said.rule.to_owned())
            .collect()
    }
}

/// A table of one rule fired by `when`, live or not.
fn table(when: &str, live: bool) -> Table {
    read(&format!(
        "[[rule]]\nname = \"rule\"\nwhen = [{when}]\nsay = {{ live = {live}, line = \"Mind it.\" }}\n"
    ))
    .expect("a table")
}

/// Break: write no mark; the second call says the line again.
#[test]
fn a_rule_says_its_line_once_a_conversation_and_again_after_a_compaction() {
    let desk = Desk::open(table(r#"{ sleep = "60" }"#, true));
    let sleep = shell("sleep 90; cat out.txt", "");
    assert_eq!(
        desk.take(CONVERSATION, &shell("ls", "")),
        Vec::<String>::new()
    );
    assert_eq!(desk.take(CONVERSATION, &sleep), ["Mind it."]);
    assert_eq!(
        desk.take(CONVERSATION, &sleep),
        Vec::<String>::new(),
        "once"
    );
    assert_eq!(
        desk.take("other", &sleep),
        ["Mind it."],
        "each conversation"
    );
    desk.lines().renew(CONVERSATION, None).expect("renewed");
    assert_eq!(
        desk.take(CONVERSATION, &sleep),
        ["Mind it."],
        "again after a compaction"
    );
}

/// Break: say every rule that has a line; the switched-off one speaks.
#[test]
fn a_rule_switched_off_says_nothing() {
    let desk = Desk::open(table(r#"{ sleep = "60" }"#, false));
    assert_eq!(
        desk.take(CONVERSATION, &shell("sleep 90", "")),
        Vec::<String>::new()
    );
}

/// Break: look for the word `sleep` anywhere in the command; the quoted one and the one searched for fire.
#[test]
fn a_sleep_that_holds_the_turn_for_a_minute_fires() {
    for command in [
        "sleep 60",
        "cd /work && sleep 240; cat out.txt",
        "ls\nsleep 1.5m\nls",
        "until grep -q done out.txt; do /bin/sleep 90; done",
        "cat > note.md <<'EOF'\nit doesn't sleep\nEOF\nsleep 100",
    ] {
        assert_eq!(shell(command, "").fired(), ["long-sleep"], "{command}");
    }
    for command in [
        "sleep 59",
        "echo 'sleep 90'",
        "# sleep 90 isn't needed\nls",
        "rg sleep 90",
    ] {
        assert_eq!(
            shell(command, "").fired(),
            Vec::<String>::new(),
            "{command}"
        );
    }
    let mut beside = shell("sleep 90", "");
    beside.tool_input.run_in_background = true;
    assert_eq!(beside.fired(), Vec::<String>::new(), "beside the turn");
}

/// Break: fire on any failure of a command with an unbraced variable; the missing file's fires.
#[test]
fn an_error_that_shows_a_cut_word_fires() {
    let show = "git show $R:crates/core/src/db.rs";
    let cut = "fatal: ambiguous argument '5e1f0a7rates/core/src/db.rs': unknown revision or path not in the working tree.";
    let whole = "fatal: path 'crates/core/src/db.rs' does not exist in '5e1f0a7'";
    assert_eq!(shell(show, cut).fired(), ["cut-variable"]);
    assert_eq!(
        shell("git show $R:src/a.tsx", "(eval):1: bad substitution").fired(),
        ["cut-variable"]
    );
    let mut failed = shell(show, "");
    failed.tool_response = None;
    failed.error = Some(format!("Exit code 128\n{cut}"));
    assert_eq!(failed.fired(), ["cut-variable"], "a failed call's error");
    for (command, printed) in [
        (show, whole),
        (show, "5e1f0a7rates/core/src/db.rs"),
        ("git show ${R}:crates/core/src/db.rs", cut),
        ("bash old.sh", "(eval):1: bad substitution"),
    ] {
        assert_eq!(
            shell(command, printed).fired(),
            Vec::<String>::new(),
            "{command}: {printed}"
        );
    }
}

/// Break: read a failed call's standard output alone; the merge that stopped fires nothing.
#[test]
fn an_output_pattern_finds_a_failed_call_s_text_without_its_exit_code() {
    let rule =
        |pattern: &str| Desk::open(table(&format!("{{ output = '{pattern}' }}"), true));
    let mut merge = shell("git merge origin/main", "");
    merge.tool_response = None;
    merge.error = Some("Exit code 1\nAutomatic merge failed; fix conflicts".to_owned());
    assert_eq!(
        rule(r"\AAutomatic merge").take(CONVERSATION, &merge),
        ["Mind it."]
    );
    assert_eq!(
        rule("Exit code").take(CONVERSATION, &merge),
        Vec::<String>::new()
    );
    let mut silent = merge.clone();
    silent.error = Some("Exit code 1".to_owned());
    assert_eq!(
        rule("Exit code").take(CONVERSATION, &silent),
        Vec::<String>::new()
    );
    let mut read = merge;
    read.error = Some("File does not exist.".to_owned());
    assert_eq!(
        rule(r"\AFile does not").take(CONVERSATION, &read),
        ["Mind it."]
    );
}

/// A table of `rules`, each a name and what stands under it, saying that name.
fn rules(rules: &[(&str, &str)]) -> Table {
    let rule = |(name, rest): &(&str, &str)| {
        format!(
            "[[rule]]\nname = \"{name}\"\n{rest}\nsay = {{ live = true, line = \"{name}\" }}\n"
        )
    };
    read(&rules.iter().map(rule).collect::<String>()).expect("a table")
}

/// Break: say every line that fires; the first call brings both.
#[test]
fn one_result_brings_one_line_the_first_not_said_yet() {
    let desk = Desk::open(rules(&[
        ("narrow", r#"when = [{ output = "refused: sed" }]"#),
        ("wide", r#"when = [{ output = "refused" }]"#),
    ]));
    let sed = shell("sed -n 1p a", "refused: sed");
    assert_eq!(desk.take(CONVERSATION, &sed), ["narrow"]);
    assert_eq!(
        desk.take(CONVERSATION, &sed),
        ["wide"],
        "the narrow one is said"
    );
    assert_eq!(desk.take(CONVERSATION, &sed), Vec::<String>::new());
}

/// A rule that says the file `skills/rust/SKILL.md` at a call on Rust.
const RULE: &str = "[[rule]]\nname = \"rust\"\nwhen = [\"rust\"]\n\
                    say = { live = true, line = \"The rules:\", file = \"~/skills/rust/SKILL.md\" }\n";

/// A home whose file `skills/rust/SKILL.md` holds `text`, and the table of [`RULE`].
fn with_file(text: &str) -> Desk {
    let desk = Desk::open(read(RULE).expect("a table"));
    let folder = desk.home.path().join("skills/rust");
    fs::create_dir_all(&folder).expect("the file's folder");
    fs::write(folder.join("SKILL.md"), text).expect("the file");
    desk
}

/// Break: say the line alone, or the file at each call; the first lacks the text, the second brings it again.
#[test]
fn a_rule_says_a_file_whole_once_a_conversation_and_again_after_a_compaction() {
    let desk = with_file("---\nname: rust\n---\n\n- No `unwrap`.\n");
    let cargo = shell("cargo check", "");
    let whole = ["The rules:\n\n- No `unwrap`.\n"];
    assert_eq!(desk.take(CONVERSATION, &cargo), whole);
    assert_eq!(desk.take(CONVERSATION, &cargo), Vec::<String>::new());
    desk.lines()
        .renew(CONVERSATION, None)
        .expect("it starts over");
    assert_eq!(desk.take(CONVERSATION, &cargo), whole);
}

/// Break: mark the rule before its text is known to fit; the next call, with room for it, says nothing.
#[test]
fn a_file_that_does_not_fit_waits_for_the_next_call() {
    let desk = with_file(&"x".repeat(HookRoom::KEPT / 2));
    let conversation: Conversation = CONVERSATION.parse().expect("a conversation");
    let cargo = shell("cargo check", "");
    assert!(
        desk.take_in(&conversation, &cargo, HookRoom::hook().half())
            .is_empty()
    );
    assert_eq!(desk.take(CONVERSATION, &cargo).len(), 1);
}

/// Break: say the text whatever its length, and the session reads its first 2 KB.
#[test]
fn a_file_no_hook_can_hold_is_named() {
    let desk = with_file(&"x".repeat(HookRoom::KEPT));
    let file = desk.home.path().join("skills/rust/SKILL.md");
    let said = desk.take(CONVERSATION, &shell("cargo check", ""));
    assert_eq!(
        said,
        [format!("The rules: Read it whole: {}", file.display())]
    );
}

/// Breaks: leave a long file out where the output has room behind it; say it again; or let the call that could only name it be
/// the last that tells it.
#[test]
fn a_file_no_hook_can_hold_stands_behind_an_output() {
    let text = "x".repeat(HookRoom::KEPT);
    let conversation: Conversation = CONVERSATION.parse().expect("a conversation");
    let cargo = shell("cargo check", "");
    let rooms = [HookRoom::hook(), HookRoom::of(20_000)];
    for is_named_first in [false, true] {
        let desk = with_file(&text);
        if is_named_first {
            assert_eq!(desk.take(CONVERSATION, &cargo).len(), 1);
            assert_eq!(desk.take(CONVERSATION, &cargo), Vec::<String>::new());
        }
        let whole = Line::Behind(format!("The rules:\n\n{text}"));
        assert_eq!(desk.placed(&conversation, &cargo, rooms), Some(whole));
        assert_eq!(desk.placed(&conversation, &cargo, rooms), None);
    }
}

/// Breaks: say the missing file alone, and the conversation never hears of the other one; or leave the missing one out where
/// the other is named for its length.
#[test]
fn a_missing_file_leaves_the_others_said() -> Result<(), Box<dyn Error>> {
    let rule = "[[rule]]\nname = \"how\"\nwhen = [{ call = 'cargo' }]\n\
                say = { live = true, line = \"How:\", file = [\"~/gone.md\", \"~/how.md\"] }\n";
    let long = "x".repeat(HookRoom::KEPT);
    for (text, said) in [
        ("First.\n", "How:\n\nFirst.\n"),
        (long.as_str(), "How: Read it whole: {home}/how.md"),
    ] {
        let desk = Desk::open(read(rule)?);
        let home = desk.home.path();
        fs::write(home.join("how.md"), text)?;
        let said = said.replace("{home}", &home.display().to_string());
        let gone = format!("The file {} did not read.", home.join("gone.md").display());
        let heard = desk.take(CONVERSATION, &shell("cargo check", ""));
        assert_eq!(heard, [format!("{said}\n{gone}")]);
    }
    Ok(())
}

/// Break: leave the rule unmarked where its file is missing; each call says so.
#[test]
fn a_missing_file_is_told_once() {
    let desk = Desk::open(read(RULE).expect("a table"));
    let cargo = shell("cargo check", "");
    let said = desk.take(CONVERSATION, &cargo);
    assert!(
        said.len() == 1 && said[0].ends_with("SKILL.md did not read."),
        "{said:?}"
    );
    assert_eq!(desk.take(CONVERSATION, &cargo), Vec::<String>::new());
}

/// Break: leave the rule unmarked at a read of its file; the next call brings a second copy. Mark it at a read that
/// failed, and the conversation holds none.
#[test]
fn a_conversation_that_read_the_file_itself_gets_no_second_copy() {
    let desk = with_file("- No `unwrap`.\n");
    let cat = shell("cat ~/skills/rust/SKILL.md", "- No `unwrap`.\n");
    let refused = ToolCall {
        error: Some("Exit code 1".to_owned()),
        ..cat.clone()
    };
    let cargo = shell("cargo check", "");
    assert!(desk.take("a", &refused).is_empty());
    assert_eq!(desk.take("a", &cargo).len(), 1);
    let read = ToolCall {
        tool_name: "Read".to_owned(),
        tool_input: ToolInput {
            file_path: Some("/home/a/skills/rust/SKILL.md".to_owned()),
            ..ToolInput::default()
        },
        ..ToolCall::default()
    };
    let skill = ToolCall {
        tool_name: "Skill".to_owned(),
        tool_input: ToolInput {
            skill: Some("rust".to_owned()),
            ..ToolInput::default()
        },
        ..ToolCall::default()
    };
    let quiet = shell("cat ~/skills/rust/SKILL.md 2>/dev/null", "");
    let beside = shell("cat ~/skills/rust/SKILL.md; ls | head", "");
    for (conversation, itself) in [
        ("b", &cat),
        ("c", &read),
        ("d", &skill),
        ("e", &quiet),
        ("f", &beside),
    ] {
        assert!(desk.take(conversation, itself).is_empty(), "{itself:?}");
        assert!(
            desk.take(conversation, &cargo).is_empty(),
            "after {itself:?}"
        );
    }
}

/// Break: take any command that names the file; after `wc` the conversation never gets the text.
#[test]
fn a_command_that_names_the_file_without_showing_it_is_no_read() {
    let desk = with_file("- No `unwrap`.\n");
    let cargo = shell("cargo check", "");
    for (at, command) in [
        "cat ~/skills/other/SKILL.md",
        "wc -c ~/skills/rust/SKILL.md",
        "ls -l ~/skills/rust/SKILL.md",
        "cat ~/skills/rust/SKILL.md | head -3",
        "cat ~/skills/rust/SKILL.md > copy.md",
        "cat ~/skills/rust/SKILL.md 2>&1 | head -3",
        "cat ~/skills/other/SKILL.md; wc ~/skills/rust/SKILL.md",
    ]
    .into_iter()
    .enumerate()
    {
        let conversation = format!("a-{at}");
        assert!(
            desk.take(&conversation, &shell(command, "")).is_empty(),
            "{command}"
        );
        assert_eq!(desk.take(&conversation, &cargo).len(), 1, "after {command}");
    }
    let mut long = shell("cat ~/skills/rust/SKILL.md", "");
    long.tool_response = Some(ToolResponse {
        persisted_output_path: Some("/tool-results/b1.txt".to_owned()),
        ..ToolResponse::default()
    });
    assert!(desk.take("b", &long).is_empty());
    assert_eq!(
        desk.take("b", &cargo).len(),
        1,
        "the conversation holds the output's start alone"
    );
}

/// Break: take any path, or a trigger that brings no file; the table reads a file outside the home folder, or holds a
/// rule that never says its file.
#[test]
fn a_file_outside_the_home_folder_or_never_said_is_refused() {
    let reads = |when: &str, file: &str| {
        let text = format!(
            "[[rule]]\nname = \"a\"\nwhen = [{when}]\nsay = {{ live = true, line = \"b\", file = {file:?} }}\n"
        );
        read(&text).is_ok()
    };
    assert!(reads("\"rust\"", "~/rust/SKILL.md"));
    assert!(reads("{ message = \"a\" }", "~/rust/SKILL.md"));
    for file in [
        "rust/SKILL.md",
        "/etc/passwd",
        "~/../a",
        "~/a/../../b",
        "~/",
        "~//etc/passwd",
        "",
    ] {
        assert!(!reads("\"rust\"", file), "{file:?}");
    }
    for when in [
        "\"bare_number\"",
        "\"power_back\"",
        "{ battery = [50] }",
        "{ prompt = \"a\" }",
    ] {
        assert!(!reads(when, "~/rust/SKILL.md"), "{when}");
        assert!(
            !reads(&format!("\"rust\", {when}"), "~/rust/SKILL.md"),
            "{when} beside another"
        );
    }
}

/// Break: stop at the first rule that fires; one that waits for room holds back the next one's line.
#[test]
fn a_file_that_waits_lets_the_next_rule_speak() {
    let mut desk = with_file(&"x".repeat(HookRoom::KEPT / 2));
    let table = format!(
        "{RULE}[[rule]]\nname = \"next\"\nwhen = [\"rust\"]\nsay = {{ live = true, line = \"next\" }}\n"
    );
    desk.table = read(&table).expect("a table");
    let conversation: Conversation = CONVERSATION.parse().expect("a conversation");
    let cargo = shell("cargo check", "");
    assert_eq!(
        desk.take_in(&conversation, &cargo, HookRoom::hook().half()),
        ["next"]
    );
}

/// Break: leave `also` or `unless` unread; the text without the second word, or the one with the barred word, fires.
#[test]
fn a_pattern_holds_with_all_it_needs_and_none_of_what_it_bars() {
    let when = r#"when = [{ output = { find = "alpha", also = ["beta", "gamma"], unless = ["delta"] } }]"#;
    let table = rules(&[("rule", when)]);
    for (printed, fires) in [
        ("gamma beta alpha", true),
        ("alpha beta", false),
        ("beta gamma", false),
        ("alpha beta gamma delta", false),
    ] {
        let said = table.said_on(&shell("ls", printed), Path::new("/")).count();
        assert_eq!(said == 1, fires, "{printed}");
    }
}

/// Break: leave `tool` unread; the Read of the file fires.
#[test]
fn a_rule_for_a_tool_leaves_the_others_alone() {
    let table = rules(&[(
        "rule",
        "tool = [\"Write\"]\nwhen = [{ call = \"/tests/\" }]",
    )]);
    let said = |tool: &str| {
        let mut call = shell("", "");
        call.tool_name = tool.to_owned();
        call.tool_input.file_path = Some("/w/tests/a.rs".to_owned());
        table.said_on(&call, Path::new("/")).count()
    };
    assert_eq!((said("Write"), said("Read")), (1, 0));
}

/// Break: look for the pattern in the path of any call; the read of the file fires.
#[test]
fn a_wrote_pattern_finds_the_file_a_call_wrote() {
    let table = rules(&[("rule", r#"when = [{ wrote = "(^|/)tests/" }]"#)]);
    let said = |tool: &str| {
        let mut call = shell("", "");
        call.tool_name = tool.to_owned();
        call.tool_input.command = None;
        call.tool_input.file_path = Some("/w/tests/a.rs".to_owned());
        table.said_on(&call, Path::new("/")).count()
    };
    assert_eq!((said("Write"), said("Edit"), said("Read")), (1, 1, 0));
}

/// Break: match the text of any file a tool writes, a note's too.
#[test]
fn a_program_pattern_finds_the_text_of_a_program() {
    let table = rules(&[(
        "rule",
        r#"when = [{ program = { find = "import torch", unless = ["cuda"] } }]"#,
    )]);
    for (command, fires) in [
        (
            "cat > /w/run.py <<'EOF'\nimport torch\nEOF\npython3 /w/run.py",
            true,
        ),
        ("python3 - <<'EOF'\nimport torch\nEOF", true),
        ("python3 -c 'import torch'", true),
        (
            "cat > /w/run.py <<'EOF'\nimport torch\ntorch.device('cuda')\nEOF",
            false,
        ),
        ("python3 /w/run.py", false),
    ] {
        let said = table.said_on(&shell(command, ""), Path::new("/")).count();
        assert_eq!(said == 1, fires, "{command}");
    }
    let said = |tool: &str, path: &str| {
        let text = Some("import torch\n".to_owned());
        let call = ToolCall {
            tool_name: tool.to_owned(),
            tool_input: ToolInput {
                file_path: Some(path.to_owned()),
                content: text.clone().filter(|_| tool == "Write"),
                new_string: text.filter(|_| tool == "Edit"),
                ..ToolInput::default()
            },
            ..ToolCall::default()
        };
        table.said_on(&call, Path::new("/")).count()
    };
    assert_eq!(
        (said("Write", "/w/run.py"), said("Edit", "/w/run.py")),
        (1, 1)
    );
    assert_eq!(said("Write", "/w/notes.md"), 0);
}

/// Break: let a rule for a role speak where the role is unknown.
#[test]
fn a_rule_for_a_role_speaks_to_it_alone() {
    let said = |role: Option<&str>| {
        let table = rules(&[
            (
                "developers",
                "roles = [\"developer\", \"reviewer\"]\nwhen = [{ call = \"^ls\" }]",
            ),
            ("all", "when = [{ call = \"^ls\" }]"),
        ])
        .for_role(role);
        let call = shell("ls", "");
        let said = table.said_on(&call, Path::new("/"));
        said.map(|said| said.rule.to_owned()).collect::<Vec<_>>()
    };
    assert_eq!(said(Some("developer")), ["developers", "all"]);
    assert_eq!(said(Some("team-lead")), ["all"]);
    assert_eq!(said(None), ["all"]);
}

/// Break: take a message's text without its header line, or leave the quote marks; one of the two patterns is lost.
#[test]
fn a_message_fires_wherever_it_reaches_the_conversation() {
    let messages = "Company messages for you.\n\nM-7 from lead-2 to dev-13 (dev-13) at 2026-12-22T13:56:33+00:00\n\
                    > Look at pull/35\n> now.\n\nM-8 from rev-1 to dev-13 (dev-13) at 2026-12-22T13:57:33+00:00\n> Yes.";
    let from = |pattern: &str| {
        rules(&[("rule", &format!("when = [{{ message = '{pattern}' }}]"))])
    };
    for (pattern, fires) in [
        (r"(?s)\AM-7 from lead-2 .*\nLook at pull/35\nnow", true),
        (r"(?s)from lead-2.*Yes", false),
        ("Company messages", false),
    ] {
        let table = from(pattern);
        assert_eq!(table.said_of(messages).count() == 1, fires, "{pattern}");
        let printed = shell("co msg inbox", messages);
        let said = table.said_on(&printed, Path::new("/")).count();
        assert_eq!(said == 1, fires, "printed: {pattern}");
    }
    assert_eq!(
        from("pull/35")
            .said_on(&shell("ls", "pull/35"), Path::new("/"))
            .count(),
        0
    );
}

/// Break: say a line past the room left; it goes with the messages it would push into a file.
#[test]
fn a_message_s_line_waits_when_the_messages_fill_the_room() {
    let desk = Desk::open(table(r#"{ sleep = "60" }"#, true));
    let conversation: Conversation = CONVERSATION.parse().expect("a conversation");
    let message = "M-7 from lead-2 to dev-13 (dev-13) at 2026-12-22T13:56:33+00:00\n\
                   > https://github.com/acme/site/pull/35";
    let mut full = HookRoom::hook();
    assert!(full.take(&"x".repeat(HookRoom::KEPT - 20)));
    let heard = |room| {
        desk.lines()
            .heard(&Build::compiled(), &conversation, message, room)
    };
    assert_eq!(heard(full), None);
    assert!(
        heard(HookRoom::hook()).is_some_and(|line| line.contains("the manager alone"))
    );
    assert_eq!(heard(HookRoom::hook()), None, "once");
}

/// Break: fire on every command while the disk is low; the `ls` fires.
#[test]
fn a_build_or_a_look_at_a_low_disk_fires() {
    let low = Desk::open(table("{ disk_under = 1048576 }", true));
    let high = Desk::open(table("{ disk_under = 0 }", true));
    for (n, command) in [
        "cargo test -p co-cli",
        "cd build/rust && CI=1 cargo +nightly clippy --all-targets",
        "forge build",
        "df -g / | tail -1",
    ]
    .iter()
    .enumerate()
    {
        let conversation = format!("c-{n}");
        assert_eq!(
            low.take(&conversation, &shell(command, "")),
            ["Mind it."],
            "{command}"
        );
        assert_eq!(
            high.take(&conversation, &shell(command, "")),
            Vec::<String>::new(),
            "{command}"
        );
    }
    for command in [
        "ls",
        "cargo fmt --check",
        "cargo clean",
        "echo cargo build",
        "co run add --task T-1 -- cargo test",
    ] {
        assert_eq!(
            low.take(CONVERSATION, &shell(command, "")),
            Vec::<String>::new(),
            "{command}"
        );
    }
}

/// Break: read the output's length; the long one that stayed in the conversation fires.
#[test]
fn an_output_that_went_to_a_file_fires() {
    let mut long = shell("cat big.log", "the first lines");
    assert_eq!(long.fired(), Vec::<String>::new());
    long.tool_response = Some(ToolResponse {
        persisted_output_path: Some("/tool-results/b1.txt".to_owned()),
        ..ToolResponse::default()
    });
    assert_eq!(long.fired(), ["long-output"]);
}

/// Break: count the pipe alone; the call that ends on it fires.
#[test]
fn a_pipe_that_takes_the_exit_code_of_a_check_fires_when_the_line_goes_on() {
    for command in [
        "cargo test -p co-cli 2>&1 | tail -3 && git push",
        "cd /w && nice -n 15 cargo clippy | grep -E '^error' | head -5 && echo clean",
        "/w/bin/co verdict T-1 link < /dev/null | tail -1 && \\\n  gh pr ready 5",
        "git -C /w push origin HEAD |\n tail -1 && gh pr create",
        "RUN=$(co task list | head -1) && echo $RUN",
        "co msg send dev-1 --body-file - <<'EOF' | tail -1 && ls\nit's in\nEOF",
        "PYTHONPATH=build python3 -m unittest test_entry 2>&1 | tail -1 && git add build",
        "pnpm install --frozen-lockfile 2>&1 | tail -4 && pnpm check",
    ] {
        assert_eq!(shell(command, "").fired(), ["hidden-exit"], "{command}");
    }
    for command in [
        "cargo test && git push",
        "cargo test 2>&1 | tail -3",
        "cargo test | tail -3; git push",
        "cargo test > out.txt 2>&1 && ls | wc -l && git push",
        "cargo test | grep 'test result: ok' && git push",
        "cargo test | grep -qE 'ok|passed' && git push",
        "set -o pipefail; cargo test | tail -3 && git push",
        "cargo test | tail -3 && [ ${pipestatus[1]} = 0 ]",
        "git -C /w log --oneline | head -3 && git status",
        "co pr show 7 | awk 'NR>=32 && f'",
        "cargo test 'a|b' && git push",
        "echo 'cargo test | tail -1 && git push'",
        "python3 -I rows.py | head -3 && git status",
    ] {
        assert_eq!(
            shell(command, "").fired(),
            Vec::<String>::new(),
            "{command}"
        );
    }
}

/// Break: count a linked number as bare; the reply that links it once owes a line.
#[test]
fn a_reply_to_the_owner_that_names_a_number_without_its_link_owes_a_line_once() {
    let desk = Desk::open(Table::of(&Build::compiled()).expect("the build's table"));
    let bare = "PR 70 is the website docs.";
    assert_eq!(
        desk.owed(bare),
        None,
        "a conversation the owner does not read"
    );
    desk.lines()
        .renew(CONVERSATION, Some(MANAGER))
        .expect("renewed");
    for (reply, named) in [
        (bare, "PR 70"),
        ("Since #592 no upload passed.", "#592"),
        ("The two (PRs 336/337) wait.", "PRs 336"),
    ] {
        let line = desk
            .owed(reply)
            .unwrap_or_else(|| panic!("nothing owed for {reply}"));
        assert!(line.ends_with(&format!(" It named: {named}.")), "{line}");
        let conversation: Conversation = CONVERSATION.parse().expect("a conversation");
        assert_eq!(
            desk.lines().owed(&conversation).expect("no line"),
            None,
            "taken once"
        );
    }
    for reply in [
        "https://github.com/o/r/pull/70 is merged.",
        "[PR 700](https://github.com/o/r/pull/700) is merged, so #700 is done.",
        "Run `gh pr view #592`.",
        "Case #12 is a tie.",
    ] {
        assert_eq!(desk.owed(reply), None, "{reply}");
    }
}

/// `co hook post` and `co hook failed` print the line, and `co hook stop` keeps the reply's for the next of them.
/// Break: leave the Stop input's words unread; the last call prints nothing.
#[test]
fn the_hooks_say_the_lines() -> Result<(), Box<dyn Error>> {
    let desk = Desk::open(Table::of(&Build::compiled())?);
    let call = |event: &str, command: &str, answer: &str| {
        format!(
            r#"{{"session_id":"{CONVERSATION}","hook_event_name":"{event}","tool_name":"Bash","tool_input":{{"command":"{command}"}},{answer}}}"#
        )
    };
    let slept = desk.hook(
        "post",
        &call(
            "PostToolUse",
            "sleep 60",
            r#""tool_response":{"stdout":""}"#,
        ),
    )?;
    assert!(slept.contains("That sleep held your turn."), "{slept}");
    let error = r#""error":"Exit code 128\nfatal: ambiguous argument 'v1rates/a.rs': unknown revision""#;
    let cut = desk.hook(
        "failed",
        &call("PostToolUseFailure", "git show $T:crates/a.rs", error),
    )?;
    assert!(cut.contains("Write `${VAR}:` with braces."), "{cut}");
    let refused = call(
        "PostToolUseFailure",
        "git push",
        r#""error":"Exit code 1\nrefused""#,
    );
    for _ in 0..2 {
        assert_eq!(desk.hook("failed", &refused)?, "");
    }
    let pushed = desk.hook(
        "post",
        &call(
            "PostToolUse",
            "git push",
            r#""tool_response":{"stdout":""}"#,
        ),
    )?;
    assert!(pushed.contains("`git push` kept failing"), "{pushed}");
    desk.lines().renew(CONVERSATION, Some(MANAGER))?;
    let stop = format!(
        r#"{{"session_id":"{CONVERSATION}","last_assistant_message":"PR 70 is merged."}}"#
    );
    assert_eq!(desk.hook("stop", &stop)?, "", "the turn ends");
    let next = call("PostToolUse", "ls", r#""tool_response":{"stdout":""}"#);
    let told = desk.hook("post", &next)?;
    assert!(told.contains("It named: PR 70."), "{told}");
    assert_eq!(desk.hook("post", &next)?, "", "once");
    Ok(())
}

/// A Mac whose power a test sets.
struct Scripted(Charge);

impl Supply for Scripted {
    type Error = Infallible;

    fn charge(&self) -> Result<Charge, Infallible> {
        Ok(self.0)
    }

    fn news(&self) -> io::Result<Box<dyn News>> {
        Err(io::ErrorKind::Unsupported.into())
    }
}

/// The power duty over it, and what each conversation is told of its record.
struct Outages {
    desk: Desk,
    told: PowerTold,
    passes: i64,
}

impl Outages {
    /// What a call adds to `conversation` once the Mac holds `percent`, on its battery or not.
    fn told(
        &mut self,
        conversation: &str,
        battery: bool,
        percent: Option<u8>,
    ) -> Result<Option<String>, Box<dyn Error>> {
        let supply = Scripted(Charge {
            battery,
            percent,
            minutes: None,
        });
        self.passes += 60;
        Power { supply }.pass(&mut self.told, Timestamp::from_second(self.passes)?)?;
        let conversation = conversation.parse().map_err(|_| "no conversation")?;
        Ok(self
            .desk
            .lines()
            .power(&self.desk.table, &conversation, &self.told)?)
    }
}

/// From 100% to 5% and back, each number read once more after the next lower one. Break: mark the percent for the step.
#[test]
fn a_conversation_hears_each_step_of_the_battery_once_and_that_power_is_back()
-> Result<(), Box<dyn Error>> {
    let mut mac = Outages {
        desk: Desk::open(Table::of(&Build::compiled())?),
        told: PowerTold::default(),
        passes: 0,
    };
    assert_eq!(
        mac.told(CONVERSATION, false, Some(100))?,
        None,
        "with power"
    );
    let mut heard = Vec::new();
    for percent in (5..=100).rev() {
        for read in [percent, percent + 1, percent] {
            heard.extend(mac.told(CONVERSATION, true, Some(read.min(100)))?);
        }
    }
    let said = |line: &str, percent: u8| {
        format!("The Mac runs on its battery{line} {percent}% is left.")
    };
    let low = ": push what is committed and stop.";
    let half = ": start no long run.";
    let steps = [
        (".", 100),
        (".", 90),
        (".", 80),
        (".", 70),
        (half, 60),
        (half, 50),
        (half, 40),
        (low, 30),
        (low, 20),
        (low, 10),
    ];
    assert_eq!(heard, steps.map(|(line, percent)| said(line, percent)));
    assert_eq!(
        mac.told("late", true, Some(5))?,
        Some(said(low, 5)),
        "the step it is at, and none before it"
    );
    let back = "The Mac has power again: go on as before.";
    assert_eq!(
        mac.told(CONVERSATION, false, Some(5))?.as_deref(),
        Some(back)
    );
    assert_eq!(mac.told(CONVERSATION, false, Some(6))?, None, "once");
    assert_eq!(
        mac.told("unaware", false, Some(6))?,
        None,
        "never told of the battery"
    );
    assert_eq!(
        mac.told(CONVERSATION, true, Some(57))?,
        Some(said(half, 57)),
        "the next outage"
    );
    Ok(())
}

/// A compacted conversation hears the step again, and that power is back even where that comes first. Break: let `renew`
/// drop the battery's mark; a session told to stop is never told to go on.
#[test]
fn a_compacted_conversation_still_hears_that_power_is_back() -> Result<(), Box<dyn Error>>
{
    let mut mac = Outages {
        desk: Desk::open(Table::of(&Build::compiled())?),
        told: PowerTold::default(),
        passes: 0,
    };
    let low = "The Mac runs on its battery: push what is committed and stop. 9% is left.";
    assert_eq!(mac.told(CONVERSATION, true, Some(9))?.as_deref(), Some(low));
    mac.desk.lines().renew(CONVERSATION, None)?;
    assert_eq!(
        mac.told(CONVERSATION, true, Some(9))?.as_deref(),
        Some(low),
        "again"
    );
    mac.desk.lines().renew(CONVERSATION, None)?;
    let back = "The Mac has power again: go on as before.";
    assert_eq!(
        mac.told(CONVERSATION, false, Some(9))?.as_deref(),
        Some(back)
    );
    mac.desk.lines().renew(CONVERSATION, None)?;
    assert_eq!(mac.told(CONVERSATION, false, Some(9))?, None, "once");
    Ok(())
}

/// A battery that gives no percent is at the first step. Break: read it as empty.
#[test]
fn a_battery_without_a_percent_is_told_once() -> Result<(), Box<dyn Error>> {
    let mut mac = Outages {
        desk: Desk::open(Table::of(&Build::compiled())?),
        told: PowerTold::default(),
        passes: 0,
    };
    let line = "The Mac runs on its battery. What is left is not known.";
    assert_eq!(mac.told(CONVERSATION, true, None)?.as_deref(), Some(line));
    assert_eq!(mac.told(CONVERSATION, true, None)?, None);
    Ok(())
}

/// `co hook post` and `co hook failed` read the record the store's daemon saved. A record that does not read says
/// nothing, that power is back least of all. Break: take an unread record for power.
#[test]
fn the_hooks_read_the_daemon_s_record_of_the_power() -> Result<(), Box<dyn Error>> {
    let desk = Desk::open(Table::of(&Build::compiled())?);
    let records =
        Records::of(&Home::at(desk.home.path()), &StoreId::of(desk.home.path())?);
    fs::create_dir_all(&records.folder)?;
    let file = records.folder.join("power.json");
    let save = |outage| {
        fs::write(
            &file,
            serde_json::to_vec(&Kept {
                told: PowerTold { outage },
            })?,
        )
    };
    let call = |event: &str, answer: &str| {
        format!(
            r#"{{"session_id":"{CONVERSATION}","hook_event_name":"{event}","tool_name":"Bash","tool_input":{{"command":"ls"}},{answer}}}"#
        )
    };
    let post = call("PostToolUse", r#""tool_response":{"stdout":""}"#);
    let failed = call("PostToolUseFailure", r#""error":"Exit code 1\nno""#);
    let since = "2026-12-23T02:05:00Z".parse()?;
    let outage = |percent| Outage {
        since,
        percent: Some(percent),
        minutes: Some(70),
    };
    assert_eq!(desk.hook("post", &post)?, "", "no record");
    // As the daemon that ran before an update saved it.
    fs::write(
        &file,
        r#"{"told":{"outage":{"since":"2026-12-23T02:05:00Z","percent":57,"minutes":70}}}"#,
    )?;
    let told = desk.hook("post", &post)?;
    assert!(
        told.contains("start no long run. 57% is left, about 1:10 h."),
        "{told}"
    );
    assert_eq!(desk.hook("post", &post)?, "", "once");
    save(Some(outage(29)))?;
    let told = desk.hook("failed", &failed)?;
    assert!(
        told.contains("push what is committed and stop. 29% is left"),
        "{told}"
    );
    fs::write(&file, "{")?;
    assert_eq!(desk.hook("post", &post)?, "", "unread");
    save(None)?;
    let told = desk.hook("post", &post)?;
    assert!(told.contains("The Mac has power again"), "{told}");
    Ok(())
}

/// Break: count a role that did not read as none; the line that a manager's reply owes is dropped without a word.
#[test]
fn a_reply_says_when_the_role_does_not_read() -> Result<(), Box<dyn Error>> {
    let desk = Desk::open(Table::of(&Build::compiled())?);
    let conversation: Conversation = CONVERSATION.parse()?;
    desk.lines().renew(CONVERSATION, Some(MANAGER))?;
    let role = desk.mark("member.role");
    fs::remove_file(&role)?;
    fs::create_dir(&role)?;
    let refused = desk.lines().replied(&desk.table, &conversation, "Done.");
    assert!(matches!(refused, Err(LinesError::Io { path, .. }) if path == role));
    Ok(())
}

/// Break: count a line that did not read as none; what the last reply owes is dropped without a word.
#[test]
fn an_owed_line_that_does_not_read_is_told() -> Result<(), Box<dyn Error>> {
    let desk = Desk::open(Table::of(&Build::compiled())?);
    let conversation: Conversation = CONVERSATION.parse()?;
    let owed = desk.mark("owed.line");
    fs::create_dir_all(&owed)?;
    let refused = desk.lines().owed(&conversation);
    assert!(matches!(refused, Err(LinesError::Io { path, .. }) if path == owed));
    Ok(())
}

/// Claude Code's transcript of one conversation, as its hooks name it.
struct Recorded {
    desk: Desk,
    transcript: PathBuf,
}

impl Recorded {
    /// A conversation whose transcript is not there yet.
    fn open() -> Result<Recorded, Box<dyn Error>> {
        let desk = Desk::open(Table::of(&Build::compiled())?);
        let transcript = desk.home.path().join("5f1c-a7.jsonl");
        Ok(Recorded { desk, transcript })
    }

    /// The line that answers a call with a refusal of `command`, or with another command's output that holds one.
    fn answer(command: &str, error: bool) -> String {
        format!(
            r#"{{"type":"user","message":{{"role":"user","content":[{{"type":"tool_result","content":"Permission to use Bash with command {command} has been denied.","is_error":{error},"tool_use_id":"toolu_01"}}]}}}}"#
        ) + "\n"
    }

    /// The line that answers a failed call with `text`, as JSON writes it.
    fn failed(text: &str) -> String {
        format!(
            r#"{{"type":"user","message":{{"role":"user","content":[{{"type":"tool_result","content":"{text}","is_error":true,"tool_use_id":"toolu_02"}}]}}}}"#
        ) + "\n"
    }

    /// Appends `text`.
    fn write(&self, text: &str) -> io::Result<()> {
        let mut transcript = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.transcript)?;
        transcript.write_all(text.as_bytes())
    }

    /// What the hook adds to the next call's result.
    fn next(&self) -> Result<String, Box<dyn Error>> {
        self.desk.hook(
            "post",
            &format!(
                r#"{{"session_id":"{CONVERSATION}","transcript_path":"{}","hook_event_name":"PostToolUse","tool_name":"Bash","tool_input":{{"command":"ls"}},"tool_response":{{"stdout":""}}}}"#,
                self.transcript.display()
            ),
        )
    }
}

/// No hook runs after a refused call, so the next hook finds it in what the transcript gained, once a conversation: not
/// a refusal from before the first hook, one another call's output quotes, or one half written. Break: keep no length
/// after a read; the old refusal speaks. Break: take the half line; the whole one is lost.
#[test]
fn the_next_hook_says_the_line_of_a_refused_call() -> Result<(), Box<dyn Error>> {
    let conversation = Recorded::open()?;
    let sed = Recorded::answer("sed -n '/^## /p' .tasks/T-0071/plan.md | head", true);
    conversation.write(&sed)?;
    assert_eq!(conversation.next()?, "", "refused before the first hook");
    conversation.write(&Recorded::answer("sed -n 5p .tasks/T-0071/plan.md", false))?;
    assert_eq!(conversation.next()?, "", "quoted in an output");
    let (half, rest) = sed.split_at(sed.len() / 2);
    conversation.write(half)?;
    assert_eq!(conversation.next()?, "", "half written");
    conversation.write(rest)?;
    let told = conversation.next()?;
    assert!(
        told.contains("Read the file with Read, `cat` or `tail`."),
        "{told}"
    );
    conversation.write(&sed)?;
    assert_eq!(conversation.next()?, "", "once");
    conversation.write(&Recorded::answer(
        "ls ~/.claude/skills; ls ~/.claude/plugins",
        true,
    ))?;
    let told = conversation.next()?;
    assert!(told.contains("run the others as plain commands"), "{told}");
    Ok(())
}

/// Break: count a place that did not read as none; the read starts at the transcript's end, and the refusal is lost.
#[test]
fn a_refusal_waits_while_the_place_read_last_does_not_read() -> Result<(), Box<dyn Error>>
{
    let conversation = Recorded::open()?;
    conversation.write("{}\n")?;
    assert_eq!(conversation.next()?, "", "the first hook keeps the length");
    let read = conversation.desk.mark("transcript.read");
    let kept = fs::read(&read)?;
    fs::set_permissions(&read, Permissions::from_mode(0o000))?;
    conversation.write(&Recorded::answer("sed -n 5p .tasks/T-0071/plan.md", true))?;
    assert_eq!(conversation.next()?, "", "nothing says how far it was read");
    fs::set_permissions(&read, Permissions::from_mode(0o600))?;
    assert_eq!(fs::read(&read)?, kept, "the place stays");
    let told = conversation.next()?;
    assert!(
        told.contains("Read the file with Read, `cat` or `tail`."),
        "{told}"
    );
    Ok(())
}

/// A new conversation's first prompt comes before its transcript, and its first call may be the refused one. Break:
/// leave the missing transcript an error; the refusal counts as one from before the first hook.
#[test]
fn a_refused_first_call_is_told() -> Result<(), Box<dyn Error>> {
    let conversation = Recorded::open()?;
    assert_eq!(conversation.next()?, "", "no transcript yet");
    conversation.write(&Recorded::answer("sed -n 5p .tasks/T-0071/plan.md", true))?;
    let told = conversation.next()?;
    assert!(
        told.contains("Read the file with Read, `cat` or `tail`."),
        "{told}"
    );
    Ok(())
}

/// Break: read the first wording alone; the call refused for its path is told nothing. Break: take each answer that ends
/// so; the output of a failed command is told as a refusal.
#[test]
fn a_call_refused_for_a_path_is_told_too() -> Result<(), Box<dyn Error>> {
    let conversation = Recorded::open()?;
    assert_eq!(conversation.next()?, "", "no transcript yet");
    let answer = "sed to '/home/ada/company/plan.md' was blocked by a deny rule.";
    conversation.write(&Recorded::failed(&format!("Exit code 1\\n{answer}")))?;
    assert_eq!(conversation.next()?, "", "printed by a command that failed");
    conversation.write(&Recorded::failed(answer))?;
    let told = conversation.next()?;
    assert!(
        told.contains("Read the file with Read, `cat` or `tail`."),
        "{told}"
    );
    Ok(())
}

/// Breaks: ask at the first failure; keep the marks of a command that worked; ask each time; count a check.
#[test]
fn a_command_that_works_after_two_failures_asks_for_a_note_once()
-> Result<(), Box<dyn Error>> {
    let desk = Desk::open(Table::of(&Build::compiled())?);
    let conversation: Conversation = CONVERSATION.parse().expect("a conversation");
    let ran = |command: &str, passed: bool| {
        let error = (!passed).then(|| "Exit code 1\nrefused".to_owned());
        let call = ToolCall {
            error,
            ..shell(command, "")
        };
        desk.lines().tried(&desk.table, &conversation, &call)
    };
    let push = "git -C /a push origin x";
    for passed in [false, true, false, true] {
        assert_eq!(ran(push, passed)?, None, "one failure at a time");
    }
    for quiet in [
        "cargo test",
        "git push | tail -3",
        "co msg inbox",
        "./run.sh all",
        "chmod 600 a",
    ] {
        for passed in [false, false, true] {
            assert_eq!(ran(quiet, passed)?, None, "{quiet}");
        }
    }
    ran(push, false)?;
    ran("gh pr view 7", false)?;
    ran("cd /a && git push", false)?;
    let asked = ran(push, true)?.ok_or("no ask")?;
    assert!(
        asked.starts_with("`git push` kept failing and now works."),
        "{asked}"
    );
    for passed in [false, false, true] {
        assert_eq!(ran(push, passed)?, None, "once a conversation");
    }
    Ok(())
}

/// Claude Code drops what a hook adds to a mod's own call, so a call of the board's or of a rename's takes nothing
/// that the model's next result owes. Break: take a mod's call for the model's; the line goes to it and is lost.
#[test]
fn a_mods_call_takes_no_line() -> Result<(), Box<dyn Error>> {
    let desk = Desk::open(Table::of(&Build::compiled())?);
    desk.lines().renew(CONVERSATION, Some(MANAGER))?;
    let stop = format!(
        r#"{{"session_id":"{CONVERSATION}","last_assistant_message":"PR 70 is merged."}}"#
    );
    assert_eq!(desk.hook("stop", &stop)?, "", "the turn ends");
    let call = |tool: &str, id: &str| {
        format!(
            r#"{{"session_id":"{CONVERSATION}","hook_event_name":"PostToolUse","tool_name":"{tool}","tool_use_id":"{id}","tool_input":{{}},"tool_response":[{{"type":"text","text":"ok"}}]}}"#
        )
    };
    for tool in [
        "mcp__ccd_session_mgmt__list_sessions",
        "mcp__ccd_session_mgmt__get_session",
        "mcp__ccd_session_mgmt__set_session_title",
    ] {
        let printed = desk.hook(
            "post",
            &call(tool, "toolu_plugin_521c58264afd4a47bde66fe9b38486a0"),
        )?;
        assert_eq!(printed, "", "{tool}");
    }
    let told = desk.hook("post", &call("Read", "toolu_01F3hFGEPy7XnqpbQGMJbksc"))?;
    assert!(told.contains("It named: PR 70."), "{told}");
    Ok(())
}

/// The daemon's record of the power, as the hooks read it.
#[derive(Serialize)]
struct Kept {
    told: PowerTold,
}

/// A rule that says two files at the take of a review, as the table writes a list.
const TWO: &str = "[[rule]]\nname = \"review\"\nwhen = [{ call = 'pr take' }]\n\
                   say = { live = true, line = \"How:\", file = [\"~/how/a.md\", \"~/how/b.md\"] }\n";

/// Breaks: say the first file alone; or count the rule as told once one of them is read.
#[test]
fn a_rule_says_each_of_its_files() -> Result<(), Box<dyn Error>> {
    let desk = Desk::open(read(TWO)?);
    let folder = desk.home.path().join("how");
    fs::create_dir_all(&folder)?;
    fs::write(folder.join("a.md"), "First.\n")?;
    fs::write(folder.join("b.md"), "Second.\n")?;
    let take = shell("co pr take 7", "");
    assert_eq!(desk.take("a", &take), ["How:\n\nFirst.\n\nSecond.\n"]);
    assert!(desk.take("b", &shell("cat ~/how/a.md", "")).is_empty());
    assert_eq!(desk.take("b", &take).len(), 1);
    assert!(
        desk.take("c", &shell("cat ~/how/a.md ~/how/b.md", ""))
            .is_empty()
    );
    assert!(desk.take("c", &take).is_empty());
    Ok(())
}

/// Break: clear the marks as at an opening, and what the conversation holds is said to it again; or keep its old role.
#[test]
fn a_conversation_that_goes_on_keeps_what_it_was_told() -> Result<(), Box<dyn Error>> {
    let desk = with_file("- No `unwrap`.\n");
    let cargo = shell("cargo check", "");
    assert_eq!(desk.take(CONVERSATION, &cargo).len(), 1);
    desk.lines().resume(CONVERSATION, Some("developer"))?;
    desk.lines().resume(CONVERSATION, Some("reviewer"))?;
    assert_eq!(fs::read_to_string(desk.mark("member.role"))?, "reviewer");
    assert!(desk.take(CONVERSATION, &cargo).is_empty());
    Ok(())
}
