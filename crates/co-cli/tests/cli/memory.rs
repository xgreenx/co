//! `co memory` on the binary: a member flags a fact by its id and another memory by its words, and `co memory flags`
//! lists both with who flagged them, over a test store and a home whose work folder keeps the queue.

use std::fs;
use std::process::{Command, Output};

use co_core::company::WORK;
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
            // Short enough for a socket's path.
            home: tempfile::tempdir_in("/tmp").expect("a home"),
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
