//! `co hook write`: with `build/memory.toml`'s `only_way` on, a call that writes into a Claude project's memory folder is
//! refused with the command that takes a note; every other call goes on.

use std::{
    collections::BTreeMap,
    ffi::OsString,
    fs,
    path::{
        Path,
        PathBuf,
    },
    process::ExitCode,
};

use co_cli::{
    Company,
    Context,
    cmd::hook::{
        call::{
            ToolCall,
            ToolInput,
        },
        write::{
            LINE,
            WriteHook,
        },
    },
};
use co_core::{
    Build,
    Env,
    SystemClock,
};
use serde::{
    Deserialize,
    Serialize,
};
use tempfile::TempDir;

/// The home the hook's calls are read under.
const HOME: &str = "/Users/dry";
/// A memory folder, from the home.
const FOLDER: &str = ".claude/projects/-tmp-repo/memory";

/// The hook's input as Claude Code writes it.
#[derive(Serialize)]
struct Input {
    #[serde(flatten)]
    call: ToolCall,
    cwd: PathBuf,
}

/// The hook's answer, every field named.
#[derive(Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Answer {
    hook_specific_output: Decision,
}

#[derive(Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Decision {
    hook_event_name: String,
    permission_decision: String,
    permission_decision_reason: String,
}

/// A build folder whose `memory.toml` holds the switch.
struct Switch(TempDir);

impl Switch {
    fn new(only_way: bool) -> Switch {
        Switch::of(&format!("only_way = {only_way}\n"))
    }

    /// The build folder whose `memory.toml` is `text`.
    fn of(text: &str) -> Switch {
        let build = TempDir::new().expect("a build folder");
        fs::write(build.path().join("memory.toml"), text).expect("the switch");
        Switch(build)
    }

    /// What the hook prints for `text`.
    fn answer(&self, text: &str) -> String {
        let env = Env(BTreeMap::from([(
            OsString::from("HOME"),
            OsString::from(HOME),
        )]));
        let mut out = Vec::new();
        let mut ctx = Context {
            company: Company::new(&env, Build::at(self.0.path()), SystemClock),
            out: &mut out,
        };
        assert_eq!(WriteHook {}.answer(&mut ctx, text), Ok(ExitCode::SUCCESS));
        String::from_utf8(out).expect("text")
    }

    /// Whether the call is refused, with the hook's one line.
    fn refuses(&self, tool: &str, given: ToolInput, cwd: &Path) -> bool {
        let call = ToolCall {
            tool_name: tool.to_owned(),
            tool_input: given,
            ..ToolCall::default()
        };
        let input = Input {
            call,
            cwd: cwd.to_owned(),
        };
        let printed =
            self.answer(&serde_json::to_string(&input).expect("the hook's input"));
        if printed.is_empty() {
            return false;
        }
        let expected = Answer {
            hook_specific_output: Decision {
                hook_event_name: "PreToolUse".to_owned(),
                permission_decision: "deny".to_owned(),
                permission_decision_reason: LINE.to_owned(),
            },
        };
        assert_eq!(
            serde_json::from_str::<Answer>(&printed).expect("an answer"),
            expected
        );
        true
    }

    fn refuses_file(&self, tool: &str, file: &str) -> bool {
        let given = ToolInput {
            file_path: Some(file.to_owned()),
            ..ToolInput::default()
        };
        self.refuses(tool, given, Path::new("/tmp/repo"))
    }

    fn refuses_line(&self, line: &str) -> bool {
        self.refuses_line_in(line, Path::new("/tmp/repo"))
    }

    fn refuses_line_in(&self, line: &str, cwd: &Path) -> bool {
        let given = ToolInput {
            command: Some(line.to_owned()),
            ..ToolInput::default()
        };
        self.refuses("Bash", given, cwd)
    }
}

/// Break: a tool left out of the writers.
#[test]
fn a_file_tool_is_refused_in_a_memory_folder_and_reading_is_free() {
    let on = Switch::new(true);
    let note = format!("{HOME}/{FOLDER}/a-note.md");
    for tool in ["Write", "Edit", "MultiEdit"] {
        assert!(on.refuses_file(tool, &note), "{tool}");
    }
    assert!(on.refuses_file("Write", &format!("{HOME}/{FOLDER}/MEMORY.md")));
    assert!(!on.refuses_file("Read", &note));
}

/// Break: the `memory` part of the path unchecked, or the home.
#[test]
fn a_file_beside_a_memory_folder_is_free() {
    let on = Switch::new(true);
    for file in [
        format!("{HOME}/.claude/projects/-tmp-repo/notes.md"),
        format!("{HOME}/.claude/projects/memory/notes.md"),
        "/tmp/repo/.claude/projects/-tmp-repo/memory/a.md".to_owned(),
        "/tmp/repo/memory/a.md".to_owned(),
    ] {
        assert!(!on.refuses_file("Write", &file), "{file}");
    }
}

/// Break: any one of the writers, a `cd`, a variable or an operator unread.
#[test]
fn a_shell_write_into_a_memory_folder_is_refused() {
    let on = Switch::new(true);
    for line in [
        "echo x > ~/.claude/projects/-tmp-repo/memory/a.md",
        "echo x >>~/.claude/projects/-tmp-repo/memory/MEMORY.md",
        "echo x &> ~/.claude/projects/-tmp-repo/memory/a.md",
        "echo x >| ~/.claude/projects/-tmp-repo/memory/a.md",
        "cat > \"$HOME/.claude/projects/-tmp-repo/memory/a.md\" <<'EOF'\ntext\nEOF",
        "cat note.md | tee -a ${HOME}/.claude/projects/-tmp-repo/memory/a.md",
        "cp note.md /Users/dry/.claude/projects/-tmp-repo/memory",
        "ls; mv note.md ~/.claude/projects/-tmp-repo/memory/ 2>/dev/null",
        "cd ~/.claude/projects/-tmp-repo/memory && echo x > a.md",
        "cd ~/.claude/projects/-tmp-repo && echo x > ./memory/../memory/a.md",
        "M=~/.claude/projects/-tmp-repo/memory; echo x > $M/a.md",
        "P=$HOME/.claude/projects; F=\"$P/-tmp-repo/memory/a.md\"\necho x > \"${F}\"",
    ] {
        assert!(on.refuses_line(line), "{line}");
    }
    let folder = Path::new(HOME).join(FOLDER);
    assert!(
        on.refuses_line_in("echo x > a.md", &folder),
        "the session's own folder"
    );
}

/// Break: each file a line names taken as written, a heredoc's text among them.
#[test]
fn a_shell_line_that_only_reads_a_memory_folder_is_free() {
    let on = Switch::new(true);
    for line in [
        "cat ~/.claude/projects/-tmp-repo/memory/a.md > /tmp/a.md",
        "cp ~/.claude/projects/-tmp-repo/memory/a.md /tmp/a.md",
        "mv ~/.claude/projects/-tmp-repo/memory/a.md /tmp/old.md",
        "F=~/.claude/projects/-tmp-repo/memory/a.md; grep -c x $F 2>/dev/null | tee /tmp/n",
        "cat > /tmp/a.sh <<'EOF'\necho x > ~/.claude/projects/-tmp-repo/memory/a.md\nEOF",
        "co msg send dev-1 --body-file /tmp/a.md; echo 'writes > ~/.claude/projects/-tmp-repo/memory/a.md'",
        "cd ~/.claude/projects/-tmp-repo/memory; cd /tmp; echo x > a.md",
    ] {
        assert!(!on.refuses_line(line), "{line}");
    }
}

/// Break: the switch unread.
#[test]
fn nothing_is_refused_while_the_switch_is_off() {
    let off = Switch::new(false);
    assert!(!off.refuses_file("Write", &format!("{HOME}/{FOLDER}/a.md")));
    assert!(!off.refuses_line("echo x > ~/.claude/projects/-tmp-repo/memory/a.md"));
}

/// Breaks, each in turn: take a table without the switch as one that is off, or let the call go on where the table does
/// not read.
#[test]
fn a_switch_that_does_not_read_lets_no_note_in() {
    for (slip, told) in [("onlyway = true\n", "onlyway"), ("", "only_way")] {
        let slipped = Switch::of(slip);
        let asks = |file: &str| {
            let given = ToolInput {
                file_path: Some(file.to_owned()),
                ..ToolInput::default()
            };
            let call = ToolCall {
                tool_name: "Write".to_owned(),
                tool_input: given,
                ..ToolCall::default()
            };
            let input = Input {
                call,
                cwd: "/tmp/repo".into(),
            };
            slipped.answer(&serde_json::to_string(&input).expect("the hook's input"))
        };
        let printed = asks(&format!("{HOME}/{FOLDER}/a.md"));
        let Decision {
            permission_decision,
            permission_decision_reason: why,
            ..
        } = serde_json::from_str::<Answer>(&printed)
            .expect("an answer")
            .hook_specific_output;
        assert_eq!(permission_decision, "deny");
        assert!(why.starts_with(LINE) && why.contains(told), "{why}");
        assert_eq!(asks("/tmp/repo/src/a.rs"), "", "a write elsewhere goes on");
    }
}

/// Break: an input that does not read refuses the call.
#[test]
fn an_input_that_does_not_read_refuses_nothing() {
    assert_eq!(Switch::new(true).answer("no hook's input"), "");
}
