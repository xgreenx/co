//! `co memory` on the binary: a member flags a fact by its id and another memory by its words, and `co memory flags`
//! lists both with who flagged them, over a test store and a home whose work folder keeps the queue; `co memory check`
//! loads a store folder or names the line that stops it.

use std::env;
use std::fs;
use std::io::Write as _;
use std::path::Path;
use std::process::{Command, Output, Stdio};

use co_cli::cmd::hook::rules::{ToolCall, ToolInput};
use co_core::company::{CHECKOUT, OWNER, WORK};
use co_store::roster::FOLDER;
use tempfile::TempDir;

/// A test store with one standing developer, and the home its work folder is under.
struct Company {
    tasks: TempDir,
    home: TempDir,
}

impl Company {
    /// `dev-8` hired, running as session `local_dev-8`.
    fn hired() -> Company {
        let company = Company {
            tasks: tempfile::tempdir().expect("a store"),
            home: tempfile::tempdir().expect("a home"),
        };
        let folder = company.tasks.path().join(FOLDER);
        fs::create_dir_all(&folder).expect("the staff folder");
        let hire = r#"{"v": 1, "kind": "hired", "at": "2026-12-19T06:00:00+00:00", "session": "local_dev-8", "name": "dev-8", "role": "developer"}"#;
        fs::write(folder.join("events.jsonl"), format!("{hire}\n")).expect("the staff log");
        company
    }

    /// `co memory <args>` as `session`.
    fn memory(&self, session: &str, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_co"))
            .arg("memory")
            .args(args)
            .env_clear()
            .env("COMPANY_TASKS", self.tasks.path())
            .env("CLAUDE_CODE_HOST_SESSION_ID", session)
            .env("HOME", self.home.path())
            .output()
            .expect("co memory runs")
    }

    /// `co hook post` as dev-8, given Claude Code's PostToolUse input for `tool` on `file`: whether it succeeded.
    fn hook(&self, tool: &str, file: &Path) -> bool {
        let mut hook = Command::new(env!("CARGO_BIN_EXE_co"))
            .args(["hook", "post"])
            .env_clear()
            .env("COMPANY_TASKS", self.tasks.path())
            .env("CLAUDE_CODE_HOST_SESSION_ID", "local_dev-8")
            .env("HOME", self.home.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("co hook post runs");
        let call = ToolCall {
            tool_name: tool.into(),
            tool_input: ToolInput {
                file_path: Some(file.display().to_string()),
                ..ToolInput::default()
            },
            ..ToolCall::default()
        };
        let input = serde_json::to_string(&call).expect("the hook's input");
        hook.stdin
            .take()
            .expect("its input")
            .write_all(input.as_bytes())
            .expect("the input is written");
        hook.wait().expect("co hook post ends").success()
    }

    /// The files under the home named `name`.
    fn named(&self, name: &str) -> Vec<String> {
        let mut found = Vec::new();
        let mut folders = vec![self.home.path().to_owned()];
        while let Some(folder) = folders.pop() {
            for entry in fs::read_dir(&folder).expect("a folder").map_while(Result::ok) {
                let path = entry.path();
                if path.is_dir() {
                    folders.push(path);
                } else if entry.file_name() == name {
                    found.push(path.display().to_string());
                }
            }
        }
        found
    }

    /// `co memory <args>` as dev-8, which must succeed: what it printed.
    fn printed(&self, args: &[&str]) -> String {
        let output = self.memory("local_dev-8", args);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "co memory {args:?} failed: {stderr}");
        String::from_utf8(output.stdout).expect("text")
    }
}

/// A fact flagged by its id, then by a second member, and a memory flagged by its words: `co memory flags` lists two
/// items under the members' names, in the order first flagged. Break: `co memory flag` writing under any home but
/// the work folder, or naming the flagger by session id when it is a member.
#[test]
fn a_member_flags_a_fact_and_lists_the_queue() {
    let company = Company::hired();
    assert_eq!(company.printed(&["flags"]), "no memory is flagged\n");

    let first = company.printed(&["flag", "F148", "--reason", "D-116: commits are the owner's"]);
    assert!(first.starts_with("flagged F148, 1 flag:\n  dev-8 at "), "{first}");

    let output = company.memory("local_guest", &["flag", "148", "--reason", "the bot authors none"]);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let second = String::from_utf8(output.stdout).expect("text");
    assert!(second.starts_with("flagged F148, 2 flags:\n  dev-8 at "), "{second}");
    assert!(second.contains("\n  local_guest at "), "{second}");

    company.printed(&["flag", "--text", "The bot authors commits.", "--reason", "D-116"]);

    let listed = company.printed(&["flags"]);
    let heads: Vec<&str> = listed.lines().filter(|line| !line.starts_with("  ")).collect();
    assert_eq!(heads, ["F148, 2 flags:", r#""The bot authors commits.", 1 flag:"#]);
    assert!(company.home.path().join(WORK).join("memory/flags.jsonl").is_file());
}

/// Break: a flag with no memory, or with both an id and words, written to the queue.
#[test]
fn a_flag_names_one_memory() {
    let company = Company::hired();
    for args in [
        &["flag", "--reason", "stale"][..],
        &["flag", "F148", "--text", "words", "--reason", "stale"],
        &["flag", "F148", "--reason", "two\nlines"],
    ] {
        let output = company.memory("local_dev-8", args);
        assert!(!output.status.success(), "co memory {args:?} succeeded");
    }
    assert_eq!(company.printed(&["flags"]), "no memory is flagged\n");
}

/// The shipped build keeps the curator's intake off until the owner's word: `co memory propose` and its sweep
/// refuse, and a flag or a session's write of a listed project's memory file queues nothing for the curator. Break:
/// `live = true` in build/memory.toml, or a writer sending with the intake off.
#[test]
fn the_shipped_intake_sends_nothing() {
    let company = Company::hired();
    let body = company.home.path().join("memory.txt");
    fs::write(&body, "Authors send the merge line.\n").expect("a body file");
    let body = body.to_str().expect("a UTF-8 path");
    for words in [
        &["propose", "--kind", "knowledge", "--body-file", body][..],
        &["propose", "--memory-files"],
    ] {
        let refused = company.memory("local_dev-8", words);
        assert!(!refused.status.success());
        let stderr = String::from_utf8_lossy(&refused.stderr);
        assert!(
            stderr.contains(&format!("the curator's intake is off until {OWNER}'s word")),
            "{words:?}: {stderr}"
        );
    }

    company.printed(&["flag", "F148", "--reason", "D-116"]);
    // Claude Code names a project's folder by its path, with a dash for each other character.
    let checkout = env::home_dir().expect("a home").join(CHECKOUT);
    let project = checkout
        .display()
        .to_string()
        .replace(|c: char| !c.is_alphanumeric(), "-");
    let memory = company
        .home
        .path()
        .join(".claude/projects")
        .join(project)
        .join("memory");
    fs::create_dir_all(&memory).expect("a memory folder");
    let file = memory.join("merge-line.md");
    fs::write(&file, "Authors send the merge line.\n").expect("a memory file");
    assert!(company.hook("Write", &file));

    assert_eq!(company.named("queue.jsonl"), Vec::<String>::new());
}

/// `co memory check` counts a store's facts, passages and triggers through a link to its folder, and refuses a
/// store with a line it cannot read, naming the file and the line. Break: a check that reads the export alone.
#[test]
fn a_store_check_counts_a_store_and_names_a_line_it_cannot_read() {
    let company = Company::hired();
    let folder = company.home.path().join("export");
    fs::create_dir_all(&folder).expect("the store");
    let fact = r#"{"type": "fact", "id": 9, "kind": "decision", "text": "The lead merges.", "about": [], "cites": []}"#;
    fs::write(folder.join("graph.jsonl"), format!("{fact}\n")).expect("the export");
    fs::write(folder.join("applies.jsonl"), "").expect("the situations");
    fs::write(
        folder.join("triggers.jsonl"),
        "{\"id\": 9, \"triggers\": [\"merging\"]}\n",
    )
    .expect("the triggers");
    let link = company.home.path().join("store");
    std::os::unix::fs::symlink(&folder, &link).expect("a link");
    let store = link.display().to_string();

    let counted = company.printed(&["check", "--store", &store]);
    assert!(
        counted.contains(": 1 facts, ") && counted.ends_with(", 1 triggers\n"),
        "{counted}"
    );

    fs::write(
        folder.join("triggers.jsonl"),
        "{\"id\": 9, \"triggers\": \"merging\"}\n",
    )
    .expect("the triggers");
    let refused = company.memory("local_dev-8", &["check", "--store", &store]);
    let stderr = String::from_utf8_lossy(&refused.stderr);
    assert!(!refused.status.success());
    assert!(stderr.contains("triggers.jsonl line 1: "), "{stderr}");
}
