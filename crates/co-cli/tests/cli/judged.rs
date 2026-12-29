//! What `co hook write` answers to a call: a build past the queue, a note in a closed folder, and a check that crashes.

use std::{
    error::Error,
    fs,
};

use co_cli::cmd::hook::write::{
    CRASHED,
    LINE,
};
use co_core::Clock;
use co_fixtures::tasks::TaskFolder;
use jiff::Timestamp;
use serde::Deserialize;
use tempfile::TempDir;

use crate::member::Member;

type Outcome = Result<(), Box<dyn Error>>;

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
    additional_context: Option<String>,
}

/// Breaks: leave Monitor out of the tools whose command a shell runs, or refuse a line that writes elsewhere.
#[test]
fn a_line_that_writes_a_note_is_refused() -> Outcome {
    let desk = Desk::open("")?;
    let refused = Decision {
        hook_event_name: "PreToolUse".to_owned(),
        permission_decision: Some("deny".to_owned()),
        permission_decision_reason: Some(LINE.to_owned()),
        ..Decision::default()
    };
    for tool in ["Bash", "Monitor"] {
        let note =
            desk.answer_to(tool, "echo a > ~/.claude/projects/-tmp-repo/memory/a.md")?;
        assert_eq!(note.as_ref(), Some(&refused), "{tool}");
        assert_eq!(
            desk.answer_to(tool, "docker run -d postgres:18 > a.md")?,
            None,
            "{tool}"
        );
    }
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
    let desk = Desk::open("closed = true\nrefuse_crashed = true\n")?;
    let input = |line: &str| {
        format!(
            r#"{{"hook_event_name":"PreToolUse","cwd":"/work","tool_name":"Bash","tool_input":{{"command":"{line}"}}}}"#
        )
    };
    let by_broken = |line: &str| {
        desk.member()
            .hook_by(desk.build.path(), &input(line), Broken)
    };
    let answer = serde_json::from_slice::<Answer>(&by_broken("ls"))?.hook_specific_output;
    let refused = Decision {
        hook_event_name: "PreToolUse".to_owned(),
        permission_decision: Some("deny".to_owned()),
        permission_decision_reason: Some(CRASHED.to_owned()),
        ..Decision::default()
    };
    assert_eq!(answer, refused);
    fs::write(desk.build.path().join("shell.toml"), "closed = true\n")?;
    assert_eq!(by_broken("ls"), b"", "the setting is off");
    Ok(())
}

/// Breaks: know the short names or the other spellings of the shipped programs alone; read those of one row alone; or take a
/// command for the queue's that it does not start.
#[test]
fn a_build_is_known_by_each_name_that_its_row_gives_it() -> Outcome {
    let desk = Desk::open("")?;
    let settings = "programs = [\"cargo test\", \"npx playwright test\", \"lamp build\"]\nby_hand = []\n\
                    [start.lamp]\nstart = [\"lamp\"]\naliases = { b = \"build\" }\n\
                    spelled = [[\"pnpm\", \"exec\", \"lamp\"]]\noptions_after = true\nvalued = [\"--root\"]\n\
                    [start.crates]\nstart = [\"cargo\"]\n";
    fs::write(desk.build.path().join("lanes.toml"), settings)?;
    for (line, queued) in [
        ("lamp b --all", "lamp build --all"),
        ("/opt/lamp --root shop b", "lamp build --root shop"),
        ("pnpm exec lamp b", "lamp build"),
        ("cargo t engine", "cargo test engine"),
        ("playwright test", "npx playwright test"),
        ("npm exec playwright test", "npx playwright test"),
        ("pnpm exec playwright test", "npx playwright test"),
        (
            "pnpm playwright test a.spec.ts",
            "npx playwright test a.spec.ts",
        ),
    ] {
        let decision = desk
            .answer(line)?
            .ok_or_else(|| format!("{line}: a refusal"))?;
        let why = decision.permission_decision_reason.ok_or("a reason")?;
        assert!(
            why.contains(&format!("`co run add --task <task> -- {queued}`")),
            "{line}: {why}"
        );
    }
    for line in [
        "lamp c",
        "lamp b --help",
        "pnpm exec lamps b",
        "playwright show-report",
    ] {
        assert_eq!(desk.answer(line)?, None, "{line}");
    }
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
