//! `co hook write` over a Bash line that names a path the settings close: which lines are refused, which run, and what
//! the member reads.

use std::collections::BTreeMap;
use std::error::Error;
use std::ffi::OsString;
use std::fs;
use std::path::Path;
use std::process::ExitCode;

use co_cli::cmd::hook::write::WriteHook;
use co_cli::{Company, Context};
use co_core::{Build, Env, SystemClock};
use co_store::roster::{Change, FOLDER};
use serde::Deserialize;
use tempfile::TempDir;

type Outcome = Result<(), Box<dyn Error>>;

/// One path closed to reading and one to a change alone, beside a rule that closes no path.
const SETTINGS: &str = r#"{"permissions":{"deny":["Read(~/.vault/**)","Edit(/ledger/*.toml)","SomeTool"]}}"#;

/// A home, a company's checkout and a store of one developer.
struct Desk {
    home: TempDir,
    main: TempDir,
    tasks: TempDir,
}

impl Desk {
    /// The desk whose `.claude/settings.json` is `settings`, with the refusal on.
    fn open(settings: &str) -> Result<Desk, Box<dyn Error>> {
        let desk = Desk {
            home: tempfile::tempdir()?,
            main: tempfile::tempdir()?,
            tasks: tempfile::tempdir()?,
        };
        for folder in [".git", ".claude", "build", "ledger"] {
            fs::create_dir(desk.main.path().join(folder))?;
        }
        fs::write(desk.main.path().join(".git/HEAD"), "ref: refs/heads/main\n")?;
        fs::write(desk.main.path().join(".claude/settings.json"), settings)?;
        fs::write(desk.main.path().join("build/memory.toml"), "only_way = true\n")?;
        desk.switch("closed = true\n")?;
        let hired = Change::Hired {
            at: "2026-12-22T08:00:00+00:00".parse()?,
            session: "local_developer".to_owned(),
            name: "dry-developer".to_owned(),
            role: "developer".to_owned(),
            harness: "claude".to_owned(),
        };
        let folder = desk.tasks.path().join(FOLDER);
        fs::create_dir_all(&folder)?;
        fs::write(folder.join("events.jsonl"), format!("{}\n", hired.line()?))?;
        Ok(desk)
    }

    fn switch(&self, shell: &str) -> Outcome {
        Ok(fs::write(self.main.path().join("build/shell.toml"), shell)?)
    }

    /// What the hook answers to the Bash call of `line` in the checkout; none when it says nothing.
    fn answer(&self, line: &str) -> Result<Option<Decision>, Box<dyn Error>> {
        // The real path: macOS's temporary folder is a link.
        self.answer_in(&self.main.path().canonicalize()?, line)
    }

    fn answer_in(&self, cwd: &Path, line: &str) -> Result<Option<Decision>, Box<dyn Error>> {
        let env = Env(BTreeMap::from(
            [
                ("HOME", self.home.path().as_os_str()),
                ("CO_STORE", self.tasks.path().as_os_str()),
                ("CLAUDE_CODE_HOST_SESSION_ID", "local_developer".as_ref()),
            ]
            .map(|(name, value)| (OsString::from(name), value.to_owned())),
        ));
        let mut out = Vec::new();
        let mut ctx = Context {
            company: Company::new(&env, Build::at(self.main.path().join("build")), SystemClock),
            out: &mut out,
        };
        let (cwd, line) = (serde_json::to_string(cwd)?, serde_json::to_string(line)?);
        let input = format!(
            r#"{{"hook_event_name":"PreToolUse","cwd":{cwd},"tool_name":"Bash","tool_input":{{"command":{line}}}}}"#
        );
        assert_eq!(WriteHook {}.answer(&mut ctx, &input), Ok(ExitCode::SUCCESS));
        if out.is_empty() {
            return Ok(None);
        }
        Ok(Some(serde_json::from_slice::<Answer>(&out)?.hook_specific_output))
    }

    /// Whether the hook refuses `line`.
    fn refuses(&self, line: &str) -> Result<bool, Box<dyn Error>> {
        let answer = self.answer(line)?;
        Ok(answer.is_some_and(|answer| answer.permission_decision.as_deref() == Some("deny")))
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Answer {
    hook_specific_output: Decision,
}

#[derive(Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Decision {
    permission_decision: Option<String>,
    permission_decision_reason: Option<String>,
    additional_context: Option<String>,
    updated_input: Option<Given>,
}

/// The call as it runs.
#[derive(Debug, PartialEq, Eq, Deserialize)]
struct Given {
    command: String,
}

/// Break: take one way of naming a path out of `Look`.
#[test]
fn a_line_that_names_a_path_closed_to_reading_is_refused() -> Outcome {
    let desk = Desk::open(SETTINGS)?;
    let whole = format!("cat {}/.vault/a", desk.home.path().display());
    for line in [
        whole.as_str(),
        "cat ~/.vault/a",
        "ls ~/.vault",
        "echo ${HOME}; cat ~/.vault/a",
        "H=a; echo $H:b; cat ~/.vault/a",
        "D=~/.vault; cat $D/a",
        "D=~/.vault; cat ${D}/a",
        "cat \"$HOME/.vault/a\"",
        "cd ~/.vault && cat a",
        "cd ~ && ls .vault",
        "cat < ~/.vault/a",
        "curl -d @$HOME/.vault/a localhost",
        "tool --file=$HOME/.vault/a",
        "ls ~/work/../.vault/a",
        "echo \"$(cat ~/.vault/a)\"",
        "echo `cat ~/.vault/a`",
        "bash -c 'cat ~/.vault/a'",
        "eval 'cat ~/.vault/a'",
        "python3 -c \"print(open('$HOME/.vault/a').read())\"",
        "bash <<'EOF'\ncat ~/.vault/a\nEOF",
        "python3 - <<'EOF'\nopen('~/.vault/a')\nEOF",
        "echo 'an open quote; cat ~/.vault/a",
        "grep key ~/.vault/a",
        "grep -n key ~/.vault/a",
        "cat -n ~/.vault/a",
        "ls -t ~/.vault",
        "rm ~/.vault/a",
        "ls ~/{notes,.vault}",
        "gh pr comment 5 --body \"$(cat ~/.vault/a)\"",
        "git commit -m \"$(cat ~/.vault/a)\"",
        "bash -c 'gh pr comment 5 --body \"$(cat ~/.vault/a)\"'",
        "bash -c 'echo \"$(cat ~/.vault/a)\"'",
        "timeout 5 bash -c 'cat ~/.vault/a'",
        "ls | xargs -I{} sh -c 'cat ~/.vault/{}'",
        "timeout 5 python3 -c \"open('~/.vault/a')\"",
        "ssh host 'echo \"$(cat ~/.vault/a)\"'",
        "git commit -m \"see `cat ~/.vault/a`\"",
        "X=\"$(cat \"$HOME/.vault/a\")\"; echo \"$X\"",
        "X=\"$(cat \"$HOME/.vault/a\")\" tool",
        "cd ~ && X=\"$(cat .vault/a)\"",
        "echo \"a $(echo \"b)\" $(cat ~/.vault/a))\"",
        "gh pr comment 5 --body-file - <<EOF\nit's $(cat ~/.vault/a)\nEOF",
        "ls ~/{a,{b,.vault}}/c",
        "for d in ~/notes ~/.vault; do ls $d; done",
        "T=$(ls ~/.vault); echo $T",
        "export X=~/a:$PATH; ls ~/.vault",
        "VAULT=~/.vault program",
        "CI=1 VAULT=$HOME/.vault/a program",
        "export VAULT=~/.vault",
    ] {
        assert!(desk.refuses(line)?, "runs: {line}");
    }
    Ok(())
}

/// Break: count every word of a line, the text of a message among them.
#[test]
fn text_for_a_reader_and_a_path_beside_a_closed_one_run() -> Outcome {
    let desk = Desk::open(SETTINGS)?;
    for line in [
        "git commit -m '~/.vault stays closed'",
        "git commit -m ~/.vault",
        "gh pr create --title ~/.vault",
        "echo 'see ~/.vault/a'",
        "grep -rn '.vault/a' src",
        "grep -n ~/.vault notes.md",
        "cat <<'EOF' > notes.md\nsee ~/.vault/a\nEOF",
        "cat ~/.vaults/a",
        "cat ~/notes/.vault.md",
        "echo 'an open quote; ls ~/notes",
        "NOTES=~/notes program",
        "git commit -m \"$(cat <<'EOF'\nIt doesn't open ~/.vault/a) or `~/.vault/b`\nEOF\n)\"",
        "git commit -m 'the text $(cat ~/.vault/a) runs nothing'",
        "gh pr comment 5 --body-file - <<'EOF'\nrun $(cat ~/.vault/a)\nEOF",
        "echo \"$(date) and $((1 + 2))\"",
        "bash -c 'git commit -m \"see ~/.vault/a\"'",
        "ls ~/{notes,vault}/.vault",
        "find . -name a -exec cat {} +",
    ] {
        assert!(!desk.refuses(line)?, "refused: {line}");
    }
    Ok(())
}

/// Breaks: count a read, or leave one way of changing a file out of `Look::command`.
#[test]
fn a_path_closed_to_a_change_is_read_freely() -> Outcome {
    let desk = Desk::open(SETTINGS)?;
    for line in [
        "cat ledger/a.toml",
        "grep -n x ledger/a.toml",
        "cp ledger/a.toml /tmp/a.toml",
        "touch ledger/a.md",
        "cd ledger && awk '$1>300.toml' notes",
        "cd ledger && grep -o \"[a-z<>-]*.toml\" notes",
    ] {
        assert!(!desk.refuses(line)?, "refused: {line}");
    }
    for line in [
        "echo x > ledger/a.toml",
        "echo ${HOME}; echo x >> ledger/a.toml",
        "awk '$1>300' notes>ledger/a.toml",
        "echo \"a>b\" > ledger/a.toml",
        "echo \\> >ledger/a.toml",
        "echo x | tee ledger/a.toml",
        "cp /tmp/a.toml ledger/a.toml",
        "mv ledger/a.toml /tmp/a.toml",
        "sed -i '' s/a/b/ ledger/a.toml",
        "cd ledger && rm a.toml",
        "touch ledger/a.toml",
    ] {
        assert!(desk.refuses(line)?, "runs: {line}");
    }
    Ok(())
}

/// Break: let the change of a line stand before its refusal.
#[test]
fn a_line_put_right_and_refused_stays_refused() -> Outcome {
    let desk = Desk::open(SETTINGS)?;
    desk.switch("closed = true\non = true\nmembers = [\"dry-developer\"]\n")?;
    let right = desk.answer("git show $REV:crates/a.rs")?.ok_or("not put right")?;
    assert_eq!(right.permission_decision, None);
    let runs = right.updated_input.map(|given| given.command);
    assert_eq!(runs.as_deref(), Some("git show ${REV}:crates/a.rs"));
    let answer = desk
        .answer("git show $REV:crates/a.rs; cat ~/.vault/a")?
        .ok_or("runs")?;
    assert_eq!(answer.permission_decision.as_deref(), Some("deny"));
    assert_eq!(answer.updated_input, None);
    Ok(())
}

/// Break: leave the path, the rule or the settings' own word out of the answer.
#[test]
fn the_member_reads_the_path_its_rule_and_what_to_do_instead() -> Outcome {
    let desk = Desk::open(SETTINGS)?;
    let text = "This command names ~/.vault/a, which `Read(~/.vault/**)` in .claude/settings.json closes to every \
                session. Run it without that path. To leave a folder out of a search, name the folders beside it. What \
                you need from there, ask your lead.";
    let refused = |why: String| Decision {
        permission_decision: Some("deny".to_owned()),
        permission_decision_reason: Some(why),
        additional_context: None,
        updated_input: None,
    };
    assert_eq!(desk.answer("cat ~/.vault/a")?, Some(refused(text.to_owned())));
    desk.switch("closed = true\n[instead]\n\"Read(~/.vault/**)\" = \"A copy is in ~/notes.\"\n")?;
    let expected = refused(format!("{text} A copy is in ~/notes."));
    assert_eq!(desk.answer("cat ~/.vault/a")?, Some(expected));
    Ok(())
}

/// Break: judge a line while the switch is off.
#[test]
fn nothing_is_refused_while_the_switch_is_off() -> Outcome {
    let desk = Desk::open(SETTINGS)?;
    for shell in ["", "closed = false\n"] {
        desk.switch(shell)?;
        assert_eq!(desk.answer("cat ~/.vault/a")?, None, "{shell:?}");
    }
    Ok(())
}

/// Break: pass over settings that do not read.
#[test]
fn settings_that_do_not_read_are_told() -> Outcome {
    let desk = Desk::open("{")?;
    let answer = desk.answer("cat ~/.vault/a")?.ok_or("nothing said")?;
    assert_eq!(answer.permission_decision, None);
    let told = answer.additional_context.ok_or("no word to the member")?;
    assert!(told.starts_with("No command is checked for closed paths: "), "{told}");
    assert!(told.contains("/.claude/settings.json: "), "{told}");

    desk.switch("closed = true\non = true\nmembers = [\"dry-developer\"]\n")?;
    let answer = desk.answer("git show $REV:crates/a.rs")?.ok_or("nothing said")?;
    assert!(answer.updated_input.is_some());
    let told = answer.additional_context.ok_or("no word to the member")?;
    assert!(
        told.contains("zsh would have misread") && told.contains("No command is checked"),
        "{told}"
    );

    desk.switch("closed = maybe")?;
    let answer = desk.answer("ls")?.ok_or("nothing said")?;
    let told = answer.additional_context.ok_or("no word to the member")?;
    assert!(told.contains("shell.toml"), "{told}");
    Ok(())
}
