//! The members that somebody starts in a terminal, by a daemon of their own and the co binary. The tests pass where no
//! sandbox holds them: a program below one starts no member.

use std::{
    error::Error,
    fs,
    io::{
        BufRead as _,
        BufReader,
    },
    process::{
        Command,
        Stdio,
    },
};

use co_core::CLAUDE_CHILD;

use super::{
    Lab,
    OWN_BUILD,
};

impl Lab {
    /// co as somebody types it in a terminal, with the variables by which a session of `member` would be known.
    fn typed(&self, member: &str, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_co"));
        command
            .args(args)
            .env("HOME", self.home.path())
            .env("CO_STORE", self.store.root())
            .env("CLAUDE_CODE_HOST_SESSION_ID", member)
            .env(CLAUDE_CHILD, "1");
        command
    }

    /// What a command of [`Lab::typed`] prints, its errors behind it.
    fn printed(command: &mut Command) -> String {
        let done = command.output().unwrap_or_else(|e| panic!("{e}"));
        let text = |bytes| String::from_utf8(bytes).unwrap_or_else(|e| panic!("{e}"));
        text(done.stdout) + &text(done.stderr)
    }
}

/// The program and what it runs are the member; the variables alone make nobody one. Breaks: name the member by the
/// variable, and the second process reads the inbox; let a member start another, and it approves its own work; take a name
/// that another member has.
#[test]
fn a_program_started_in_a_terminal_is_a_member_and_no_other_process_is() {
    let lab = Lab::open();
    let _serving = lab.serving_by_home();
    let co = env!("CARGO_BIN_EXE_co");
    let start = |name: &str, program: &[&str]| {
        let started = ["start", "developer", "--name", name, "--"];
        lab.typed("local_cook-1", &[&started, program].concat())
    };
    let printed = Lab::printed;

    let inbox = printed(&mut start(
        "cook-1",
        &["/bin/sh", "-c", "\"$0\" msg inbox; true", co],
    ));
    assert!(
        inbox.contains("cook-1") && inbox.contains("no unread messages"),
        "{inbox}"
    );
    let needs_a_name: [&[&str]; 4] = [
        &["msg", "inbox"],
        &["msg", "send", "dev-1", "--ask", "--body-file", "/dev/null"],
        &["take", "T-0001", "Brakes"],
        &["verdict", "T-0001", "route", "approve"],
    ];
    for args in needs_a_name {
        let posing = printed(&mut lab.typed("local_cook-1", args));
        assert!(
            posing.contains("no Claude Code process runs above"),
            "{args:?}: {posing}"
        );
    }

    // The name is free again, as the program ended.
    let below = printed(&mut start(
        "cook-1",
        &[
            co,
            "start",
            "reviewer",
            "--name",
            "taster-1",
            "--",
            "/usr/bin/true",
        ],
    ));
    assert!(below.contains("a member starts no other member"), "{below}");
    let taken = printed(&mut start("dev-1", &["/usr/bin/true"]));
    assert!(
        taken.contains("dev-1 is a member who was not started here"),
        "{taken}"
    );

    let mut runs = start("cook-1", &["/bin/cat"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap_or_else(|e| panic!("{e}"));
    let out = runs.stdout.take().unwrap_or_else(|| panic!("its output"));
    let said = BufReader::new(out).lines().next();
    assert!(matches!(said, Some(Ok(said)) if said.contains("cook-1")));
    let twice = printed(&mut start("cook-1", &["/usr/bin/true"]));
    drop(runs.stdin.take());
    runs.wait().unwrap_or_else(|e| panic!("{e}"));
    assert!(twice.contains("cook-1 runs already"), "{twice}");
}

/// Breaks: give each program a new name, though the one before it ended; or give two that run the same.
#[test]
fn a_program_without_a_name_takes_the_first_free_one_of_its_role() {
    let lab = Lab::open();
    let _serving = lab.serving_by_home();
    let start = |role: &str, program: &str| {
        lab.typed("local_cook-1", &["start", role, "--", program])
    };
    for _ in 0..2 {
        let said = Lab::printed(&mut start("reviewer", "/usr/bin/true"));
        assert!(said.contains("runs as reviewer-1."), "{said}");
    }

    let mut runs = start("reviewer", "/bin/cat")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap_or_else(|e| panic!("{e}"));
    let out = runs.stdout.take().unwrap_or_else(|| panic!("its output"));
    let said = BufReader::new(out).lines().next();
    let beside = Lab::printed(&mut start("reviewer", "/usr/bin/true"));
    drop(runs.stdin.take());
    runs.wait().unwrap_or_else(|e| panic!("{e}"));
    assert!(matches!(said, Some(Ok(said)) if said.contains("runs as reviewer-1.")));
    assert!(beside.contains("runs as reviewer-2."), "{beside}");

    let unknown = Lab::printed(&mut start("juggler", "/usr/bin/true"));
    assert!(
        unknown.contains("no member of the staff has the role \"juggler\""),
        "{unknown}"
    );
}

/// Break: ask only who runs above the process, and nobody does once its parents ended.
#[test]
fn a_program_that_a_sandbox_holds_starts_no_member_after_its_parents_ended() {
    let lab = Lab::open();
    let _serving = lab.serving_by_home();
    let co = env!("CARGO_BIN_EXE_co");
    let start = "(\"$0\" start developer --name cook-1 -- /usr/bin/true 2>&1 &)";
    let typed = lab.typed("local_cook-1", &[]);
    let done = Command::new("/usr/bin/sandbox-exec")
        .args([
            "-p",
            "(version 1)(allow default)",
            "/bin/sh",
            "-c",
            start,
            co,
        ])
        .envs(
            typed
                .get_envs()
                .filter_map(|(name, value)| Some((name, value?))),
        )
        .output()
        .unwrap_or_else(|e| panic!("{e}"));
    let said = String::from_utf8_lossy(&done.stdout);
    assert!(
        said.contains("a sandbox of macOS holds this program"),
        "{said}"
    );
}

/// Break: go by the role alone, whatever the lock says.
#[test]
fn no_program_is_started_in_a_role_that_the_lock_leaves_out() -> Result<(), Box<dyn Error>>
{
    let lab = Lab::open();
    let lock = "[lock]\non = true\nwho = { all-but = [\"team-lead\"] }\nplaces = []\n";
    let build = lab.main_with(|build| fs::write(build.join("shell.toml"), lock))?;
    let _serving = lab.serving_build(OWN_BUILD, &build);
    let start = |role: &str| {
        let args = ["start", role, "--name", "cook-1", "--", "/usr/bin/true"];
        lab.typed("local_cook-1", &args).output()
    };
    let refused = start("team-lead")?;
    let why = String::from_utf8(refused.stderr)?;
    assert!(
        !refused.status.success() && why.contains("`[lock]`"),
        "{why}"
    );
    let started = start("developer")?;
    let why = String::from_utf8_lossy(&started.stderr);
    assert!(started.status.success(), "{why}");
    Ok(())
}

/// Breaks: hear a member's own program, or one that a sandbox holds, as the owner.
#[test]
fn the_owners_yes_comes_from_a_terminal_and_from_no_member() {
    let lab = Lab::open();
    let _serving = lab.serving_by_home();
    let sha = "a".repeat(40);
    let yes = ["yes", "C-0001", "--sha", &sha];
    let co = env!("CARGO_BIN_EXE_co");

    let heard = Lab::printed(&mut lab.typed("local_dev", &yes));
    assert!(heard.contains("are on the staff"), "{heard}");
    let member = ["start", "developer", "--name", "cook-1", "--", co];
    let refused =
        Lab::printed(&mut lab.typed("local_cook-1", &[&member[..], &yes].concat()));
    assert!(
        refused.contains("a member's session runs this program"),
        "{refused}"
    );
    let typed = lab.typed("local_cook-1", &[]);
    let mut boxed = Command::new("/usr/bin/sandbox-exec");
    boxed
        .args(["-p", "(version 1)(allow default)", co])
        .args(yes);
    for (name, value) in typed.get_envs() {
        boxed.envs(value.map(|value| (name, value)));
    }
    let refused = Lab::printed(&mut boxed);
    assert!(
        refused.contains("a sandbox of macOS holds this program"),
        "{refused}"
    );
}
