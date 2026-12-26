//! `co hook write` over a Bash line that starts a container without a label: the call as it runs, for whom, what the
//! member reads, what is written down, and which form the refusal judges.

use std::{
    error::Error,
    fs,
    os::unix::fs::PermissionsExt as _,
};

use co_cli::cmd::hook::{
    repaired::Repaired,
    write::{
        CRASHED,
        LINE,
    },
};
use co_core::{
    Clock,
    Home,
};
use co_fixtures::tasks::{
    TaskFolder,
    assigned,
    session,
};
use jiff::Timestamp;
use serde::Deserialize;
use tempfile::TempDir;

use crate::member::{
    Member,
    Takes as _,
};

type Outcome = Result<(), Box<dyn Error>>;

/// The settings that name the one member.
const ON: &str = "on = true\nmembers = [\"dry-developer\"]\n";
/// The labels of a member's containers.
const LABELS: &str = "[container]\ntest_of = \"shop.test-of\"\nkeep = \"shop.keep\"\n";
/// A line that starts a container without a label.
const BARE: &str = "docker run -d postgres:18";

/// A home, a build folder and a store of one developer.
struct Desk {
    home: TempDir,
    build: TempDir,
    tasks: TaskFolder,
    /// Whose calls the hook hears.
    session: &'static str,
}

impl Desk {
    /// The desk whose `shell.toml` is `shell`.
    fn open(shell: &str) -> Result<Desk, Box<dyn Error>> {
        let desk = Desk {
            home: tempfile::tempdir()?,
            build: tempfile::tempdir()?,
            tasks: TaskFolder::open(),
            session: "local_developer",
        };
        fs::write(desk.build.path().join("memory.toml"), "only_way = true\n")?;
        fs::write(desk.build.path().join("shell.toml"), shell)?;
        desk.member().hired("dry-developer");
        Ok(desk)
    }

    /// The desk whose `shell.toml` is `shell` with the labels, and whose `dry-developer` has a row; the task.
    fn labels(shell: &str) -> Result<(Desk, String), Box<dyn Error>> {
        let desk = Desk::open(&format!("{shell}{LABELS}"))?;
        let task = desk.tasks.takes("dry-developer", "The menu", "open")?;
        Ok((desk, task))
    }

    fn member(&self) -> Member<'_> {
        Member {
            home: self.home.path(),
            store: self.tasks.root(),
            session: self.session,
        }
    }

    /// What the hook answers to the Bash call of `line`; none when it says nothing.
    fn answer(&self, line: &str) -> Result<Option<Decision>, Box<dyn Error>> {
        self.answer_to("Bash", line)
    }

    /// What the hook answers to the call of `tool` with the command `line`.
    fn answer_to(
        &self,
        tool: &str,
        line: &str,
    ) -> Result<Option<Decision>, Box<dyn Error>> {
        let line = serde_json::to_string(line)?;
        let input = format!(
            r#"{{"session_id":"5f1c-a7","hook_event_name":"PreToolUse","tool_use_id":"toolu_1","cwd":"/work","tool_name":"{tool}","tool_input":{{"command":{line},"timeout":30000,"description":"a look","run_in_background":true}}}}"#
        );
        let out = self.member().hook(self.build.path(), &input);
        if out.is_empty() {
            return Ok(None);
        }
        Ok(Some(
            serde_json::from_slice::<Answer>(&out)?.hook_specific_output,
        ))
    }

    /// The lines written down.
    fn log(&self) -> Result<Vec<Repaired>, Box<dyn Error>> {
        let path = Repaired::log(&Home::at(self.home.path()));
        if !path.exists() {
            return Ok(Vec::new());
        }
        let log = fs::read_to_string(path)?;
        Ok(log
            .lines()
            .map(serde_json::from_str)
            .collect::<Result<_, _>>()?)
    }
}

/// The hook's answer, every field named.
#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Answer {
    hook_specific_output: Decision,
}

#[derive(Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
struct Decision {
    hook_event_name: String,
    permission_decision: Option<String>,
    permission_decision_reason: Option<String>,
    updated_input: Option<Given>,
    additional_context: Option<String>,
}

/// The call's whole input.
#[derive(Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
struct Given {
    command: String,
    timeout: u64,
    description: String,
    run_in_background: bool,
}

/// Breaks: leave a field of the input out, answer with a permission, or say nothing to the member.
#[test]
fn a_container_is_labelled_with_the_rest_of_its_call() -> Outcome {
    let (desk, task) = Desk::labels(ON)?;
    let label = format!("--label shop.test-of={task}");
    let expected = Decision {
        hook_event_name: "PreToolUse".to_owned(),
        updated_input: Some(Given {
            command: format!("docker run {label} -d postgres:18"),
            timeout: 30000,
            description: "a look".to_owned(),
            run_in_background: true,
        }),
        additional_context: Some(format!(
            "Its container got `{label}`, so it may be removed once {task} is closed. One that is to stay starts with \
             `--label shop.keep=<why>`."
        )),
        ..Decision::default()
    };
    assert_eq!(desk.answer(BARE)?, Some(expected));
    assert_eq!(
        desk.answer("docker run --label shop.keep=demo redis")?,
        None,
        "it has one"
    );
    Ok(())
}

/// Break: leave Monitor out of the tools whose command a shell runs.
#[test]
fn a_monitor_s_container_is_labelled_too() -> Outcome {
    let (desk, _) = Desk::labels(ON)?;
    let changed = desk
        .answer_to("Monitor", BARE)?
        .is_some_and(|answer| answer.updated_input.is_some());
    assert!(changed);
    Ok(())
}

/// Breaks: change a line where zsh reads it otherwise than bash; or a path that `git grep` holds against whole names.
#[test]
fn a_line_that_starts_no_container_runs_as_written() -> Outcome {
    let (desk, _) = Desk::labels(ON)?;
    for line in [
        "git show $REV:crates/a.rs",
        "echo ====",
        "LIST=\"a b\"; for x in $LIST; do echo \"$x\"; done",
        "git grep -n word -- 'crates/*/src'",
    ] {
        assert_eq!(desk.answer(line)?, None, "{line}");
    }
    Ok(())
}

/// Break: write the log open to others, or without one of the two forms.
#[test]
fn both_forms_are_written_down_for_the_owner_alone() -> Outcome {
    let (desk, task) = Desk::labels(ON)?;
    desk.answer(BARE)?;
    desk.answer("docker ps")?;
    let log = desk.log()?;
    let [one] = &log[..] else {
        return Err(format!("{log:?}").into());
    };
    let ran = format!("docker run --label shop.test-of={task} -d postgres:18");
    assert_eq!(
        (one.member.as_str(), one.written.as_str(), one.ran.as_str()),
        ("dry-developer", BARE, ran.as_str())
    );
    assert_eq!(one.conversation.as_deref(), Some("5f1c-a7"));
    assert_eq!(
        one.call.as_ref().map(|call| call.0.as_str()),
        Some("toolu_1")
    );
    let mode = fs::metadata(Repaired::log(&Home::at(desk.home.path())))?
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);
    Ok(())
}

/// Breaks: look the name up on the staff alone, where a manager does not stand; serve nobody without the list, or
/// everybody.
#[test]
fn without_a_list_every_standing_member_and_the_manager_are_served() -> Outcome {
    let (mut desk, task) = Desk::labels("on = true\n")?;
    desk.tasks.append(
        &task,
        &session("local_manager"),
        assigned("developer", "local_guest", "dry-guest"),
        None,
    )?;
    desk.tasks.takes("dry-guest", "The shop", "open")?;
    desk.tasks.takes("manager", "The page", "open")?;
    for (caller, served) in [
        ("local_developer", true),
        ("local_manager", true),
        ("local_guest", false),
        ("local_stranger", false),
    ] {
        desk.session = caller;
        assert_eq!(desk.answer(BARE)?.is_some(), served, "{caller}");
    }
    let log = desk.log()?;
    let members: Vec<&str> = log.iter().map(|one| one.member.as_str()).collect();
    assert_eq!(members, ["dry-developer", "manager"]);
    let (nobody, _) = Desk::labels("on = true\nmembers = []\n")?;
    assert_eq!(nobody.answer(BARE)?, None, "a list of nobody");
    Ok(())
}

/// Break: the word or the names unread.
#[test]
fn nobody_else_s_line_changes() -> Outcome {
    for shell in [
        "on = false\nmembers = [\"dry-developer\"]\n",
        "on = true\nmembers = [\"dry-lead\"]\n",
        "members = [\"dry-developer\"]\n",
        "on = false\n",
        "",
    ] {
        let (desk, _) = Desk::labels(shell)?;
        assert_eq!(desk.answer(BARE)?, None, "{shell}");
        assert!(desk.log()?.is_empty(), "{shell}");
    }
    let (unread, _) = Desk::labels("on = maybe\n")?;
    let told = unread.answer(BARE)?.ok_or("nothing said")?;
    assert_eq!(told.updated_input, None, "the line runs as it was written");
    let (desk, _) = Desk::labels(ON)?;
    fs::remove_file(desk.build.path().join("shell.toml"))?;
    assert_eq!(desk.answer(BARE)?, None, "without the file");
    Ok(())
}

/// Break: let the change answer in the refusal's place.
#[test]
fn a_refusal_wins_over_a_label() -> Outcome {
    let (desk, _) = Desk::labels(ON)?;
    let refused = Decision {
        hook_event_name: "PreToolUse".to_owned(),
        permission_decision: Some("deny".to_owned()),
        permission_decision_reason: Some(LINE.to_owned()),
        ..Decision::default()
    };
    let line = format!("{BARE} > ~/.claude/projects/-tmp-repo/memory/a.md");
    assert_eq!(desk.answer(&line)?, Some(refused));
    Ok(())
}

/// A clock that crashes what asks it for the time, as a fault in the hook's own check would.
struct Broken;

impl Clock for Broken {
    fn now(&self) -> Timestamp {
        panic!("a made-up fault")
    }
}

/// Breaks: judge the call outside what catches a crash, or refuse without the setting.
#[test]
fn a_command_whose_check_crashes_is_refused() -> Outcome {
    let (desk, _) = Desk::labels(&format!("{ON}refuse_crashed = true\n"))?;
    let input = |line: &str| {
        format!(
            r#"{{"hook_event_name":"PreToolUse","cwd":"/work","tool_name":"Bash","tool_input":{{"command":"{line}"}}}}"#
        )
    };
    let by_broken = |line: &str| {
        desk.member()
            .hook_by(desk.build.path(), &input(line), Broken)
    };
    let answer = serde_json::from_slice::<Answer>(&by_broken(BARE))?.hook_specific_output;
    let refused = Decision {
        hook_event_name: "PreToolUse".to_owned(),
        permission_decision: Some("deny".to_owned()),
        permission_decision_reason: Some(CRASHED.to_owned()),
        ..Decision::default()
    };
    assert_eq!(answer, refused);
    assert_eq!(by_broken("ls"), b"", "its check ends without the time");
    assert_eq!(desk.log()?, []);
    fs::write(
        desk.build.path().join("shell.toml"),
        format!("{ON}{LABELS}"),
    )?;
    assert_eq!(by_broken(BARE), b"", "the setting is off");
    Ok(())
}

/// Breaks: read the line's first command alone; leave a `$(…)` in quotes unread; judge a session that is no member's; let a list that does not read refuse.
#[test]
fn a_build_that_a_member_starts_past_the_queue_is_refused_with_the_line_that_queues_it()
-> Outcome {
    let mut desk = Desk::open("")?;
    let lanes = desk.build.path().join("lanes.toml");
    let settings = "programs = [\"cargo test\", \"cargo fmt\", \"pnpm test\", \"pnpm -C ts test\", \
                    \"cargo build\"]\n";
    fs::write(&lanes, settings)?;
    assert_eq!(desk.answer("cargo test")?, None, "no list, no refusal");
    fs::write(&lanes, format!("{settings}by_hand = [\"cargo fmt\"]\n"))?;
    for (line, queued) in [
        (
            "cd engine && cargo test -p engine 'a turn'",
            "cargo test -p engine 'a turn'",
        ),
        ("bash -c \"cargo test\"", "cargo test"),
        ("cargo test | tail -5", "cargo test"),
        (
            "/usr/local/bin/cargo +nightly --locked t engine",
            "cargo test --locked engine",
        ),
        ("timeout -k 5 90 cargo test", "cargo test"),
        ("ls crates | xargs -n 1 cargo test -p", "cargo test -p"),
        ("rustup run nightly cargo test", "cargo test"),
        ("zsh -lc 'cd engine && cargo test'", "cargo test"),
        ("bash -eo pipefail -c 'cargo test'", "cargo test"),
        ("bash --norc -c -e 'cargo test'", "cargo test"),
        ("timeout --signal KILL 10 cargo test", "cargo test"),
        ("pnpm --dir ts test", "pnpm -C ts test"),
        ("pnpm --dir=ts run test", "pnpm -C ts test"),
        ("pnpm run test", "pnpm test"),
        ("\"$(command -v cargo)\" test", "cargo test"),
        ("`which cargo` test engine", "cargo test engine"),
        ("echo \"$(which cargo) of today\"; cargo test", "cargo test"),
        ("out=\"$(cargo test 2>&1)\"", "cargo test"),
        ("python3 - <<'END'\nprint(1)\nEND\ncargo test", "cargo test"),
        (
            "echo \"$(cat <<'END'\nnotes\nEND\ncargo test)\"",
            "cargo test",
        ),
        ("echo \"$(cd engine; cargo test)\"", "cargo test"),
        ("cargo test engine > log 2>&1", "cargo test engine"),
        ("cargo test >log engine", "cargo test engine"),
        ("bash <<'END'\ncd engine\ncargo test\nEND", "cargo test"),
        ("cat <<'END' | sh -s engine\ncargo test\nEND", "cargo test"),
        ("/bin/bash -c 'cargo test'", "cargo test"),
        (
            "cargo run -q -p engine --example turns -- 3",
            "cargo build -q -p engine --example turns",
        ),
        (
            "cargo run -p engine --example=turns",
            "cargo build -p engine '--example=turns'",
        ),
        ("cargo run", "cargo build"),
        (
            "cargo run -p engine -- --example turns",
            "cargo build -p engine",
        ),
        (
            "cd engine && cargo +nightly run --release -p engine -- serve 'a shop'",
            "cargo build --release -p engine",
        ),
        (
            "cargo r --bin engine serve --port 1 > log",
            "cargo build --bin engine",
        ),
    ] {
        let decision = desk
            .answer(line)?
            .ok_or_else(|| format!("{line}: a refusal"))?;
        assert_eq!(
            decision.permission_decision.as_deref(),
            Some("deny"),
            "{line}"
        );
        let why = decision.permission_decision_reason.ok_or("a reason")?;
        assert!(
            why.contains(&format!("`co run add --task <task> -- {queued}`")),
            "{why}"
        );
    }
    for line in [
        "cargo fmt",
        "co run add --task T-1 -- cargo test",
        "timeout 90 co run add --task T-1 -- cargo test",
        "ls | xargs -0 grep cargo test",
        "cargo test --list",
        "bash build/run.sh engine 'cargo test'",
        "echo 'cargo test'",
        "git commit -m 'cargo test'",
        "bash -o pipefail build/run.sh cargo test",
        "echo '$(cargo test)'",
        "which cargo",
        "git commit -m \"$(cat <<'END'\nran:\ncargo test\nEND\n)\"",
        "grep \"\\$(\" notes; cat > case.txt <<'END'\n(cd engine; cargo test)\nEND",
    ] {
        assert_eq!(desk.answer(line)?, None, "{line}");
    }
    let build = desk.answer("cargo build -p engine")?.ok_or("a refusal")?;
    let why = build.permission_decision_reason.ok_or("a reason")?;
    assert!(
        why.ends_with("Where you need no program, `cargo check` there is quicker."),
        "{why}"
    );
    let set = desk
        .answer("CI=1 SIZE='a b' cargo test")?
        .ok_or("a refusal")?;
    let why = set.permission_decision_reason.ok_or("a reason")?;
    assert!(
        why.contains("`CI=1 SIZE='a b' co run add --task <task> -- cargo test`"),
        "{why}"
    );
    assert!(why.contains("a run on this machine alone"), "{why}");
    let set = desk
        .answer("SIZE=2 cargo run --example turns -- 'a turn' 3")?
        .ok_or("a refusal")?;
    let why = set.permission_decision_reason.ok_or("a reason")?;
    for said in [
        "`SIZE=2 co run add --task <task> -- cargo build --example turns`",
        "`<path> 'a turn' 3`",
        "needs the variables of your line too",
    ] {
        assert!(why.contains(said), "{why}");
    }
    desk.session = "local_nobody";
    assert_eq!(desk.answer("cargo test")?, None, "no member's session");
    desk.session = "local_developer";
    fs::write(&lanes, "programs = 1\n")?;
    assert_eq!(
        desk.answer("cargo test")?,
        None,
        "a list that does not read"
    );
    Ok(())
}

/// Breaks: leave out the folder a `cd` goes to, the script in a script, the free scripts or what a line writes.
#[test]
fn a_script_that_builds_is_refused_with_the_build_it_starts() -> Outcome {
    let desk = Desk::open("")?;
    fs::write(
        desk.build.path().join("lanes.toml"),
        "programs = [\"cargo test\"]\nby_hand = [\"vendor.sh\"]\n",
    )?;
    let folder = desk.home.path().join("engine");
    fs::create_dir(&folder)?;
    for (name, text) in [
        (
            "check.sh",
            "#!/bin/sh\n# It doesn't lint.\nset -eu\nif true; then\n  cargo test \"$@\" > log\nfi\n",
        ),
        ("outer.sh", "here=~/engine\nsh \"$here/check.sh\"\n"),
        ("vendor.sh", "cargo test\n"),
        ("look.sh", "# don't: cargo test\necho 'cargo test'\n"),
        ("values", "cargo test\n"),
        ("self.sh", "sh ~/engine/self.sh\nsh ~/engine/self.sh\n"),
    ] {
        fs::write(folder.join(name), text)?;
    }
    for (line, script) in [
        ("cd ~/engine && ./check.sh engine", "./check.sh"),
        ("bash -eu ~/engine/check.sh", "~/engine/check.sh"),
        (
            "timeout 60 zsh -f ~/engine/check.sh | tail -3",
            "~/engine/check.sh",
        ),
        ("cd ~/engine; . ./check.sh", "./check.sh"),
        ("out=\"$(sh ~/engine/check.sh)\"", "~/engine/check.sh"),
        ("bash -c 'cd ~/engine; sh check.sh'", "check.sh"),
        ("sh ~/engine/outer.sh", "~/engine/outer.sh"),
        (
            "cat > ~/engine/new.sh <<'END'\n# don't lint\ncargo test $@\nEND\nsh ~/engine/new.sh",
            "~/engine/new.sh",
        ),
        (
            "cat > ~/engine/new.sh <<'END'\ncat > log <<'IN'\nIN\ncargo test $@\nEND\nsh ~/engine/new.sh",
            "~/engine/new.sh",
        ),
        (
            "cd ~/engine; cat > new.sh <<'END'\ncargo test $@\nEND\nsh ./new.sh",
            "./new.sh",
        ),
        (
            "at=~/engine; cat > $at/new.sh <<'END'\ncargo test $@\nEND\nsh $at/new.sh",
            "~/engine/new.sh",
        ),
    ] {
        let decision = desk
            .answer(line)?
            .ok_or_else(|| format!("{line}: a refusal"))?;
        assert_eq!(
            decision.permission_decision.as_deref(),
            Some("deny"),
            "{line}"
        );
        let why = decision.permission_decision_reason.ok_or("a reason")?;
        assert!(
            why.contains(&format!("`{script}` starts `cargo test $@`")),
            "{line}: {why}"
        );
        assert!(
            why.ends_with(
                "A step that builds nothing runs by its own command, as `cargo fmt` does."
            ),
            "{line}: {why}"
        );
    }
    for line in [
        "sh ~/engine/vendor.sh",
        "sh ~/engine/look.sh",
        "sh ~/engine/self.sh",
        "sh ~/engine/none.sh",
        ". ~/engine/values",
        "cat > ~/engine/check.sh <<'END'\necho done\nEND\nsh ~/engine/check.sh",
        "cat > ~/look.sh <<'END'\ncargo test\nEND\nsh ~/engine/look.sh",
        "cat > ~/engine/new.sh <<'END'\ncargo test\nEND\nchmod +x ~/engine/new.sh",
        "sh ~/engine",
        "bash -n ~/engine/check.sh",
        "cat ~/engine/check.sh",
        "co run add --task T-1 -- sh ~/engine/check.sh",
    ] {
        assert_eq!(desk.answer(line)?, None, "{line}");
    }
    Ok(())
}

/// Breaks: label for a member whose row has ended, or by the row it took first; label where the settings name no labels.
#[test]
fn a_container_gets_the_label_of_the_task_whose_row_its_member_took_last() -> Outcome {
    let desk = Desk::open(&format!("{ON}{LABELS}"))?;
    assert_eq!(desk.answer(BARE)?, None, "no row");
    desk.tasks.takes("dry-developer", "The menu", "open")?;
    let last = desk.tasks.takes("dry-developer", "The shop", "open")?;
    desk.tasks.takes("dry-developer", "The page", "done")?;

    let given = desk
        .answer(BARE)?
        .and_then(|answer| answer.updated_input)
        .ok_or("no change")?;

    let label = format!("--label shop.test-of={last}");
    assert_eq!(given.command, format!("docker run {label} -d postgres:18"));
    fs::write(desk.build.path().join("shell.toml"), ON)?;
    assert_eq!(desk.answer(BARE)?, None, "no labels in the settings");
    Ok(())
}
