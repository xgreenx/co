//! A shell script plays `co`. macOS starts no sandbox within another, so these run outside any.

use std::{
    error::Error,
    ffi::OsString,
    fs,
    os::unix::fs::PermissionsExt as _,
    path::{
        Path,
        PathBuf,
    },
    process::{
        Command,
        Stdio,
    },
    thread,
    time::{
        Duration,
        Instant,
    },
};

use co_stranger::{
    Interrupt,
    Proof,
};
use rustix::process::{
    Signal,
    getpid,
    kill_process,
};

type Outcome<T = ()> = Result<T, Box<dyn Error>>;

/// What each command of `co` does.
const PARTS: [(&str, &str); 9] = [
    ("--version", "echo 'co, a stand-in'"),
    (
        "init",
        "git init -q -b main && git commit -q --allow-empty -m 'The company' && mkdir bin && cp \"$0\" bin/co",
    ),
    // Like co, it answers from the company's program alone, and once the daemon serves.
    ("task", ANSWERS),
    ("daemon", "touch \"$home/serves\"; exec sleep 600"),
    // Like co, it refuses whom a sandbox holds: macOS starts no sandbox in one.
    (
        "start",
        "/usr/bin/sandbox-exec -p \"(version 1)(allow default)\" /usr/bin/true || exit 3; export ROLE=\"$2\"; shift 3; exec \"$@\"",
    ),
    ("take", "touch \"$home/taken\""),
    // Like co, it opens a change for a member of the task alone.
    ("open", "[ -e \"$home/taken\" ]"),
    (
        "verdict",
        "[ \"$ROLE\" = reviewer ] && touch \"$home/approved\"",
    ),
    (
        "merge",
        "[ -e \"$home/approved\" ] && git -C \"$home/company\" merge -q --ff-only first-change",
    ),
];
const ANSWERS: &str = "[ \"$0\" = \"$home/company/bin/co\" ] && [ -e \"$home/serves\" ] && echo 'T-0001 The first task'";

/// A proof for a user who has these folders already.
struct World {
    folder: tempfile::TempDir,
    profile: PathBuf,
}

impl World {
    fn new() -> Outcome<World> {
        let repository = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let folder = tempfile::tempdir()?;
        fs::create_dir(folder.path().join("user"))?;
        Ok(World {
            folder,
            profile: fs::canonicalize(repository.join("scripts/stranger/sandbox.sb"))?,
        })
    }

    fn user(&self) -> Outcome<PathBuf> {
        Ok(fs::canonicalize(self.folder.path().join("user"))?)
    }

    /// macOS's own `git` looks up the one of Xcode anew for each new home, which takes many seconds on a busy Mac. The proofs
    /// here take that one at once. With `xcrun_nocache` this look-up would be slow too.
    fn path() -> Outcome<OsString> {
        let found = Command::new("/usr/bin/xcrun")
            .args(["--find", "git"])
            .env_remove("xcrun_nocache")
            .output()?;
        let git = String::from_utf8(found.stdout)?;
        let folder = Path::new(git.trim()).parent().ok_or("no git")?;
        Ok(format!("{}:/usr/bin:/bin:/usr/sbin:/sbin", folder.display()).into())
    }

    /// Whether the proof passes with a `co` whose parts are [`PARTS`] but for `other`, and what it prints.
    fn goes(&self, other: &[(&str, &str)]) -> Outcome<(bool, String)> {
        self.goes_until(other, Interrupt::default())
    }

    /// The same of a proof that `interrupt` ends.
    fn goes_until(
        &self,
        other: &[(&str, &str)],
        interrupt: Interrupt,
    ) -> Outcome<(bool, String)> {
        let cases = PARTS.map(|(name, does)| {
            let other = other.iter().find(|(part, _)| *part == name);
            format!("{name}) {} ;;\n", other.map_or(does, |(_, does)| does))
        });
        let program = self.folder.path().join("co");
        let text = format!(
            "#!/bin/sh\nhome=$HOME\n[ \"$1\" = change ] && shift\ncase \"$1\" in\n{}*) exit 2 ;;\nesac\n",
            cases.concat()
        );
        fs::write(&program, text)?;
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755))?;
        let proof = Proof {
            profile: self.profile.clone(),
            user: self.user()?,
            path: World::path()?,
            refused: 1,
            summary: None,
            interrupt,
        };
        let mut said = Vec::new();
        let passed = proof.goes(&program, &mut said)?;
        Ok((passed, String::from_utf8(said)?))
    }

    /// The proof stops at `step` and says `why`.
    fn stops(&self, step: &str, why: &str, other: &[(&str, &str)]) -> Outcome {
        let (passed, said) = self.goes(other)?;
        let stopped = said
            .lines()
            .any(|line| line.contains("stopped after") && line.contains(step));
        assert!(!passed && stopped && said.contains(why), "{said}");
        Ok(())
    }
}

#[test]
fn a_reviewed_change_reaches_main() -> Outcome {
    let (passed, said) = World::new()?.goes(&[])?;
    assert!(
        passed && said.contains("from an empty folder to a merged change"),
        "{said}"
    );
    assert!(said.contains("co, a stand-in"), "{said}");
    Ok(())
}

#[test]
fn a_command_that_is_missing_is_named() -> Outcome {
    World::new()?.stops(
        "makes a company",
        "`co init` ended with 2",
        &[("init", "exit 2")],
    )
}

#[test]
fn a_merge_before_the_review_is_found() -> Outcome {
    let merge = "git -C \"$home/company\" merge -q --ff-only first-change";
    let why = "merged without a verdict of its reviewer";
    World::new()?.stops("once it is reviewed", why, &[("merge", merge)])
}

#[test]
fn a_verdict_of_the_author_that_counts_is_found() -> Outcome {
    let why = "merged without a verdict of its reviewer";
    World::new()?.stops(
        "once it is reviewed",
        why,
        &[("verdict", "touch \"$home/approved\"")],
    )
}

#[test]
fn a_merge_that_moves_nothing_is_found() -> Outcome {
    World::new()?.stops(
        "once it is reviewed",
        "merge-base",
        &[("merge", "[ -e \"$home/approved\" ]")],
    )
}

/// The daemon ends once it answered, so that the proof is past the step that asks it first.
#[test]
fn a_daemon_that_ends_is_found() -> Outcome {
    let daemon = "touch \"$home/serves\"; until [ -e \"$home/answered\" ]; do sleep 0.1; done; echo gone";
    let task = format!("{ANSWERS} && touch \"$home/answered\"");
    World::new()?.stops(
        "once it is reviewed",
        "the daemon ended",
        &[("daemon", daemon), ("task", &task)],
    )
}

#[test]
fn a_first_task_that_is_missing_is_found() -> Outcome {
    World::new()?.stops(
        "serves the first task",
        "names no T-0001",
        &[("task", "echo none")],
    )
}

#[test]
fn a_user_with_a_company_is_left_alone() -> Outcome {
    let world = World::new()?;
    let kept = world.user()?.join(".local/state/co");
    fs::create_dir_all(&kept)?;
    let (passed, said) = world.goes(&[])?;
    assert!(
        !passed && said.contains("not begun") && said.contains("has a company already"),
        "{said}"
    );
    assert!(kept.is_dir());
    Ok(())
}

/// Waits until no process has `text` in its command line.
#[expect(
    clippy::disallowed_methods,
    reason = "nothing tells of the end of a process that somebody else started"
)]
fn none_runs(text: &str) -> Outcome {
    let until = Instant::now() + Duration::from_secs(10);
    while Command::new("/usr/bin/pgrep")
        .args(["-f", text])
        .stdout(Stdio::null())
        .status()?
        .success()
    {
        assert!(Instant::now() < until, "{text} still runs");
        thread::sleep(Duration::from_millis(200));
    }
    Ok(())
}

/// The developer ends at once, and the reviewer waits for it.
#[test]
fn no_member_outlives_the_proof() -> Outcome {
    let world = World::new()?;
    world.stops(
        "once it is reviewed",
        "the developer ended with",
        &[("open", "exit 7")],
    )?;
    let script = format!("{}/stranger-.*/reviewer.sh", world.user()?.display());
    none_runs(&script)
}

#[test]
fn an_open_sandbox_is_found() -> Outcome {
    let mut world = World::new()?;
    world.profile = world.folder.path().join("open.sb");
    let no_network = "(deny network*)(deny process-exec* (regex #\"/gh$\"))";
    let no_home = "(deny file-read-data file-write* (subpath (param \"USER\")))\
                   (allow file-read* file-write* (subpath (param \"HOME\")))";
    for (rules, let_in) in [
        (String::new(), "the sandbox let `/usr/bin/nc"),
        (no_network.to_owned(), "the sandbox let `/bin/cat"),
        (format!("{no_network}{no_home}"), "the sandbox let `/bin/ls"),
    ] {
        fs::write(&world.profile, format!("(version 1)(allow default){rules}"))?;
        world.stops("no network", let_in, &[])?;
    }
    Ok(())
}

/// The signal comes while the daemon serves and `co task list` hangs. The daemon stands in a process group of its own, as
/// each command does, so the signal reaches the proof alone.
#[test]
fn an_interrupted_proof_leaves_nothing_behind() -> Outcome {
    for signal in [Signal::INT, Signal::TERM, Signal::HUP] {
        let world = World::new()?;
        let user = world.user()?;
        let asked = world.folder.path().join("asked");
        let made = Command::new("/usr/bin/mkfifo").arg(&asked).status()?;
        assert!(made.success());
        let task = format!("echo > '{}'; exec sleep 600", asked.display());
        // Its command line names the home for as long as it runs.
        let daemon = "mkdir \"$home/../.cache/co\" \"$home/../.local/state/co\"; while :; do sleep 0.1; done";
        let interrupt = Interrupt::by_signal()?;
        let sends = thread::spawn(move || {
            // The pipe opens once the command writes to it.
            fs::read(&asked)?;
            Ok::<_, std::io::Error>(kill_process(getpid(), signal)?)
        });
        let began = Instant::now();
        let (passed, said) =
            world.goes_until(&[("daemon", daemon), ("task", &task)], interrupt)?;
        assert!(began.elapsed() < Duration::from_secs(100), "{said}");
        assert!(!passed && said.contains("it was interrupted"), "{said}");
        sends.join().expect("it sends")?;
        for above in [".cache", ".local/state"] {
            let left = fs::read_dir(user.join(above))?.count();
            assert_eq!(left, 0, "{signal:?} left something in {above}");
        }
        let mut homes = fs::read_dir(&user)?.collect::<Result<Vec<_>, _>>()?;
        homes
            .retain(|entry| entry.file_name().to_string_lossy().starts_with("stranger-"));
        assert!(homes.is_empty(), "{homes:?}");
        none_runs(&format!("{}/stranger-", user.display()))?;
    }
    Ok(())
}
