//! A program of any company: which one it serves, by the settings file beside it, and what it says without one.

use std::{
    cell::Cell,
    collections::BTreeSet,
    env,
    error::Error,
    fs,
    io::{
        BufRead as _,
        BufReader,
        Write as _,
    },
    os::unix::{
        fs::{
            PermissionsExt as _,
            symlink,
        },
        net::UnixListener,
        process::CommandExt as _,
    },
    path::{
        Path,
        PathBuf,
    },
    process::{
        Child,
        ChildStdin,
        ChildStdout,
        Command,
        Output,
        Stdio,
    },
    sync::{
        Arc,
        Mutex,
        mpsc,
    },
    thread,
    time::Duration,
};

use co_cli::{
    cmd::{
        daemon::closedplaces::Walk,
        settings::{
            Setting,
            check::Found,
            follow::MainCheckout,
            head::HeadCheck,
            kept::KeptChecks,
            older::{
                Older,
                Seat,
            },
            staff::{
                RollCall,
                StaffRoll,
            },
        },
    },
    provenance::Provenance,
};
use co_command::lock::{
    Lock,
    LockFolder,
    LockedPath,
};
use co_core::{
    Acts,
    Build,
    Env,
    HOST_SESSION,
    Home,
    LauncherRecord,
    Pid,
    Proc,
    Refusal,
    SessionRecord,
    Sha,
    SwitchPosition,
    company::{
        APP_LOGIN,
        BOT_LOGIN,
        PROGRAM_REPOSITORY,
        Settings,
    },
    daemon::{
        Daemon,
        Stamp,
        StoreId,
        Unanswered,
    },
};
use co_fixtures::{
    Program as _,
    github::{
        self,
        Repo,
    },
    staff::hired,
    store::{
        GitStore,
        git,
    },
};
use co_github::{
    Mirror,
    Mirrors,
};
use co_review::merge::{
    Files,
    HeadFiles as _,
    MergeRequest,
};
use co_store::{
    log::LogRow as _,
    roster::{
        Change,
        FOLDER,
    },
    store::Store,
};
use co_sys::FileLock;
use co_watch::{
    followmain::{
        Comes,
        Followed,
        Follows as _,
    },
    unreleased::Unreleased,
};
use jiff::{
    SignedDuration,
    Timestamp,
};
use nix::{
    sys::signal::{
        Signal,
        killpg,
    },
    unistd,
};
use serde_json::value::RawValue;
use tempfile::TempDir;

use crate::ran::{
    Ran,
    short_home,
};

mod sandbox;

type Outcome = Result<(), Box<dyn Error>>;

/// The build of an installed program, as its name holds it.
const BUILD: &str = "0123456789abcdef0123456789abcdef01234567";

/// The settings of a company whose checkout is `checkout`.
pub(crate) fn settings(checkout: &str) -> String {
    format!(
        r#"[company]
repository = "lin/office"
program = "ada/co"
public = ["ada/co"]

[owner]
name = "Lin"
login = "lin"
email = "lin@users.noreply.github.com"

[app]
login = "lin-app"
since = 2026-01-01T00:00:00Z

[folders]
checkout = "{checkout}"
work = "office-work"

[claude]
program = "claude"

[launchd]
prefix = "org.lin"

[board]
accounts = ["lin"]
fixtures = []

[alerts]
daily = "Daily"

[usage]
history_task = "T-0001"
"#
    )
}

/// An installed program in the `bin` of a company of its own.
struct Installed(TempDir, String);

impl Installed {
    /// This suite's `co`, named as `co update` names a build of it.
    fn open() -> Result<Installed, Box<dyn Error>> {
        Installed::named(&format!("co-{BUILD}"))
    }

    /// This suite's `co` under `name`.
    fn named(name: &str) -> Result<Installed, Box<dyn Error>> {
        // Beside the program, which a hard link needs. Cargo makes the folder, and not everybody starts these tests by it.
        let beside = env!("CARGO_TARGET_TMPDIR");
        fs::create_dir_all(beside)?;
        let dir = tempfile::tempdir_in(beside)?;
        fs::create_dir(dir.path().join("bin"))?;
        let installed = Installed(dir, name.to_owned());
        fs::hard_link(env!("CARGO_BIN_EXE_co"), installed.program()?)?;
        Ok(installed)
    }

    /// One beside the settings `text`.
    fn with(text: &str) -> Result<Installed, Box<dyn Error>> {
        let installed = Installed::open()?;
        fs::write(installed.file()?, text)?;
        Ok(installed)
    }

    fn program(&self) -> Result<PathBuf, Box<dyn Error>> {
        Ok(self.0.path().canonicalize()?.join("bin").join(&self.1))
    }

    /// It, typed in a terminal: the session that runs the tests, if any, does not type it.
    fn typed(&self) -> Result<Command, Box<dyn Error>> {
        let mut typed = Command::new(self.program()?);
        typed
            .env_remove(HOST_SESSION)
            .env_remove("CLAUDE_CODE_SESSION_ID");
        Ok(typed)
    }

    fn file(&self) -> Result<PathBuf, Box<dyn Error>> {
        Ok(self
            .0
            .path()
            .canonicalize()?
            .join("bin")
            .join(format!("{}.toml", self.1)))
    }

    /// `co hook settings`, whose commands name the company's checkout.
    fn hooks(&self) -> Result<Output, Box<dyn Error>> {
        Ok(Command::new(self.program()?)
            .args(["hook", "settings"])
            .output()?)
    }

    /// What it says as it refuses to run.
    fn refusal(&self) -> Result<String, Box<dyn Error>> {
        let ran = self.hooks()?;
        assert_eq!(ran.status.code(), Some(1), "{ran:?}");
        assert_eq!(String::from_utf8(ran.stdout)?, "");
        Ok(String::from_utf8(ran.stderr)?)
    }
}

/// Break: read the settings it was built with first.
#[test]
fn one_program_serves_the_company_of_the_file_beside_it() -> Outcome {
    for checkout in ["office", "studio"] {
        let ran = Installed::with(&settings(checkout))?.hooks()?;
        assert!(
            ran.status.success(),
            "{}",
            String::from_utf8_lossy(&ran.stderr)
        );
        let out = String::from_utf8(ran.stdout)?;
        assert!(out.contains(&format!("$HOME/{checkout}/bin/co")), "{out}");
    }
    Ok(())
}

/// A checkout of the sample company, and the home that `co settings check` runs in.
struct Checkout(TempDir, TempDir);

impl Checkout {
    fn open() -> Result<Checkout, Box<dyn Error>> {
        let dir = tempfile::tempdir()?;
        let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../sample");
        let copied = Command::new("cp")
            .arg("-R")
            .arg(sample.join("."))
            .arg(dir.path())
            .status()?;
        assert!(copied.success());
        Ok(Checkout(dir, tempfile::tempdir()?))
    }

    /// The skill `name` in its home, whose text is `text`.
    fn skill(self, name: &str, text: &str) -> Result<Checkout, Box<dyn Error>> {
        let folder = self.1.path().join(".claude/skills").join(name);
        fs::create_dir_all(&folder)?;
        fs::write(folder.join("SKILL.md"), text)?;
        Ok(self)
    }

    /// `file` with `from` written over by `to`.
    fn turned(
        self,
        file: &str,
        from: &str,
        to: &str,
    ) -> Result<Checkout, Box<dyn Error>> {
        let path = self.0.path().join(file);
        let text = fs::read_to_string(&path)?;
        assert!(text.contains(from), "{file}: {from}");
        fs::write(&path, text.replacen(from, to, 1))?;
        Ok(self)
    }

    /// A `build/co/Cargo.toml` that pins a version of co.
    fn pin(&self) -> Result<(), Box<dyn Error>> {
        let folder = self.0.path().join("build/co");
        fs::create_dir_all(&folder)?;
        fs::write(folder.join("Cargo.toml"), "")?;
        Ok(())
    }

    /// What `co settings check` prints of it.
    fn said(&self) -> Result<String, Box<dyn Error>> {
        let installed = Installed::with(&settings("office"))?;
        // A `git` of the checkout's `tools` comes first.
        let path = env::var_os("PATH").unwrap_or_default();
        let folders = [self.0.path().join("tools")]
            .into_iter()
            .chain(env::split_paths(&path));
        let ran = Command::new(installed.program()?)
            .args(["settings", "check"])
            .arg(self.0.path())
            .env("HOME", self.1.path())
            .env("PATH", env::join_paths(folders)?)
            .output()?;
        let said = String::from_utf8(ran.stdout)?;
        let faultless = !said.lines().any(|line| line.starts_with("- "));
        // 3 is a list with a fault in it; 1 says that co could not check.
        assert_eq!(
            ran.status.code(),
            Some(if faultless { 0 } else { 3 }),
            "{said}{}",
            String::from_utf8_lossy(&ran.stderr)
        );
        Ok(said)
    }

    /// `co settings lay` of it with `args`: what it printed.
    fn lay(&self, args: &[&str]) -> Result<String, Box<dyn Error>> {
        Ok(String::from_utf8(self.laid(args)?.stdout)?)
    }

    /// The same, with what it said beside.
    fn laid(&self, args: &[&str]) -> Result<Output, Box<dyn Error>> {
        let installed = Installed::with(&settings("office"))?;
        let ran = Command::new(installed.program()?)
            .args(["settings", "lay"])
            .args(args)
            .arg(self.0.path())
            .output()?;
        assert!(
            ran.status.success(),
            "{}",
            String::from_utf8_lossy(&ran.stderr)
        );
        Ok(ran)
    }

    /// Makes it a git repository.
    fn git(&self) -> Result<&Checkout, Box<dyn Error>> {
        let made = Command::new("git")
            .args(["init", "-q"])
            .arg(self.0.path())
            .status()?;
        assert!(made.success());
        Ok(self)
    }

    /// The faults among it.
    fn faults(&self) -> Result<Vec<String>, Box<dyn Error>> {
        let mut faults: Vec<String> = Vec::new();
        for line in self.said()?.lines() {
            match (line.starts_with("- "), faults.last_mut()) {
                (true, _) => faults.push(line.to_owned()),
                (false, Some(fault)) if line.starts_with("  ") => *fault += line,
                (false, _) => {}
            }
        }
        Ok(faults)
    }
}

/// Break: print nothing where nothing is wrong, or the path as it was given: whoever stands in a clone takes the answer for
/// one about their branch.
#[test]
fn the_check_says_first_which_checkout_it_read() -> Outcome {
    let checkout = Checkout::open()?;
    let folder = checkout.0.path().canonicalize()?;
    let said = checkout.said()?;
    let first = said.lines().next();
    assert_eq!(
        first,
        Some(format!("Read in {}.", folder.display()).as_str())
    );
    Ok(())
}

/// Each kind of line is asked, and each wrong one is told. Break: leave a kind out of `Expected::unmet`.
#[test]
fn each_kind_of_line_is_asked_of_the_checkout() -> Outcome {
    let faults = Checkout::open()?.faults()?;
    assert!(faults.is_empty(), "{faults:#?}");
    let expected = "build/expected.toml";
    for (from, to, told) in [
        (
            "lacks = [\"$name\"]",
            "lacks = [\"dev-api\"]",
            "the brief of developer has \"dev-api\"",
        ),
        (
            "has = [\"Approve",
            "has = [\"Refuse",
            "agents/reviewer.md has no \"Refuse the exact commit you read\"",
        ),
        (
            "secret = true",
            "secret = false",
            "\"ghp_{36}\": it counts as a secret",
        ),
        (
            "needs = [[\"developer\"]]",
            "needs = [[\"architect\"]]",
            "docs/org.md needs developer, not architect",
        ),
        (
            "gives = \"company\"",
            "gives = \"person\"",
            "docs/org.md of your-login/your-company is the company's to merge",
        ),
        (
            "gives = \"taken\"",
            "gives = { over = \"off\" }",
            "dev-1 takes it",
        ),
        (
            "held = false",
            "held = true",
            "\"The page loads faster.\" goes out",
        ),
        (
            "The page loads faster.",
            "your-company loads faster.",
            "\"your-company loads faster.\" is held back",
        ),
    ] {
        let faults = Checkout::open()?.turned(expected, from, to)?.faults()?;
        assert!(
            faults.iter().any(|fault| fault.contains(told)),
            "{told}: {faults:#?}"
        );
    }
    Ok(())
}

/// Break: take a manager's merge for the owner's, or the other way round: a path that leaves the owner's `never` row then
/// goes to a manager, and no line tells.
#[test]
fn a_line_tells_the_owners_merge_from_one_that_a_manager_judges() -> Outcome {
    let said = |merger: &str, gives: &str| -> Result<Vec<String>, Box<dyn Error>> {
        Checkout::open()?
            .turned(
                "build/approvals.toml",
                r#""*" = "company""#,
                &format!(r#""*" = "{merger}""#),
            )?
            .turned(
                "build/expected.toml",
                r#"gives = "company""#,
                &format!(r#"gives = "{gives}""#),
            )?
            .faults()
    };
    for (merger, told) in [
        ("manager", "a manager's to judge"),
        ("owner", "the owner's to merge"),
    ] {
        for gives in ["company", "person", "manager", "owner"] {
            let faults = said(merger, gives)?;
            let is_told = faults.iter().any(|fault| fault.contains(told));
            let holds = gives == merger || gives == "person";
            assert_eq!(is_told, !holds, "{merger} for {gives}: {faults:#?}");
        }
    }
    Ok(())
}

/// A pattern that no text may have is looked for in each table of `build/`, a new one too, and told with its line. Breaks,
/// each in turn: pass over a table that the line does not leave out; ask one that it does; count the line from the start of
/// `between`; take a pattern that is none; leave out a table that is not there; or read one that is a link out of the
/// checkout.
#[test]
fn a_line_forbids_a_pattern_in_every_table_but_some() -> Outcome {
    let (expected, but) = (
        "build/expected.toml",
        "[\"expected.toml\", \"limits.toml\"]",
    );
    let faults = Checkout::open()?.turned(
        "build/lanes.toml",
        "",
        "# ask\n# \"dev-7\" or \"dev-8\"\n",
    )?;
    let faults = faults.faults()?;
    for name in ["dev-7", "dev-8"] {
        let told = format!("build/lanes.toml:2: has \"\\\"{name}\\\"\"");
        assert!(
            faults.iter().any(|fault| fault.contains(&told)),
            "{told}: {faults:#?}"
        );
    }

    let agent = "agents/reviewer.md";
    let text = fs::read_to_string(Checkout::open()?.0.path().join(agent))?;
    let line = 1 + text
        .lines()
        .position(|line| line.contains("You change nothing"))
        .ok_or("the line")?;
    let lacks = "of = { file = [\"agents/reviewer.md\"] }";
    let part = format!(
        "{lacks}\nbetween = [\"You change\", \"pull request\"]\nlacks-like = ['no\\w+']"
    );
    let has = "has = [\"Approve the exact commit you read\", \"You change nothing in the pull request yourself.\"]\n";
    let checkout = Checkout::open()?
        .turned(expected, has, "")?
        .turned(expected, lacks, &part)?;
    let (faults, told) = (
        checkout.faults()?,
        format!("{agent}:{line}: has \"nothing\""),
    );
    assert!(
        faults.iter().any(|fault| fault.contains(&told)),
        "{told}: {faults:#?}"
    );

    for (from, to, told) in [
        (
            but,
            "[\"expected.toml\", \"gone.toml\"]",
            "build/ has no gone.toml",
        ),
        (but, "[]", "build/expected.toml:"),
        ("['\"dev-\\d+\"']", "['(']", "regex parse error"),
        ("['\"dev-\\d+\"']", "['']", "an empty phrase asks nothing"),
    ] {
        let faults = Checkout::open()?.turned(expected, from, to)?.faults()?;
        assert!(
            faults.iter().any(|fault| fault.contains(told)),
            "{told}: {faults:#?}"
        );
    }

    let checkout = Checkout::open()?;
    let outside = tempfile::NamedTempFile::new()?;
    fs::write(outside.path(), "to = \"dev-7\"\n")?;
    symlink(outside.path(), checkout.0.path().join("build/fruit.toml"))?;
    let faults = checkout.faults()?;
    let told = "build/fruit.toml: it lies outside the checkout";
    assert!(
        faults.iter().any(|fault| fault.contains(told)),
        "{told}: {faults:#?}"
    );
    assert!(
        !faults.iter().any(|fault| fault.contains("dev-7")),
        "{faults:#?}"
    );
    Ok(())
}

/// Breaks: take only the lines that `co hook settings` prints; or take a startup's program from the folder the session
/// starts in, where a branch can bring one.
#[test]
fn a_hook_may_start_the_program_of_co_update_at_once() -> Outcome {
    let (startup, main) = (
        r#"\"$CLAUDE_PROJECT_DIR\"/bin/co "#,
        r#"\"$HOME/your-company/bin/co\" "#,
    );
    let program = r#"\"$HOME/your-company/bin/co-current\" "#;
    let direct = |startup_runs: &str| -> Result<Vec<String>, Box<dyn Error>> {
        let checkout = Checkout::open()?;
        let path = checkout.0.path().join(".claude/settings.json");
        let text = fs::read_to_string(&path)?;
        assert_eq!(
            (text.matches(startup).count(), text.matches(main).count()),
            (1, 8)
        );
        let of_main = format!(r#"CO_CHECKOUT=\"$HOME/your-company\" {program}"#);
        fs::write(
            &path,
            text.replace(main, &of_main).replace(startup, startup_runs),
        )?;
        let mut faults = checkout.faults()?;
        faults.retain(|fault| fault.contains("hook"));
        Ok(faults)
    };
    let of_project = format!(r#"CO_CHECKOUT=\"$CLAUDE_PROJECT_DIR\" {program}"#);
    assert_eq!(direct(&of_project)?, Vec::<String>::new());
    let planted =
        r#"CO_CHECKOUT=\"$CLAUDE_PROJECT_DIR\" \"$CLAUDE_PROJECT_DIR/bin/co-current\" "#;
    let [fault] = direct(planted)?
        .try_into()
        .map_err(|faults| format!("{faults:?}"))?;
    assert!(
        fault.contains("prints it: SessionStart for startup: "),
        "{fault}"
    );
    Ok(())
}

/// Break: ask for the window alone, and the size of a role holds for nobody.
#[test]
fn the_sizes_at_which_conversations_are_compacted_need_their_variable_and_hook() -> Outcome
{
    let checkout = Checkout::open()?;
    let (roles, settings) = (
        checkout.0.path().join("build/roles.toml"),
        checkout.0.path().join(".claude/settings.json"),
    );
    let named = fs::read_to_string(&roles)?
        .replacen("[common]\n", "[common]\ncompact_at = 400000\n", 1)
        .replacen(
            "[role.manager]\n",
            "[role.manager]\ncompact_at = 600000\n",
            1,
        );
    fs::write(&roles, named)?;
    let faults = checkout.faults()?.join("\n");
    for told in [
        "`env` lacks `CLAUDE_CODE_AUTO_COMPACT_WINDOW` = \"400000\"",
        "prints it: PreCompact for auto: ",
    ] {
        assert!(faults.contains(told), "{told}: {faults}");
    }
    let text = fs::read_to_string(&settings)?
        .replacen(
            "{",
            r#"{"env": {"CLAUDE_CODE_AUTO_COMPACT_WINDOW": "400000"},"#,
            1,
        )
        .replacen(
            r#""Stop": ["#,
            r#""PreCompact": [{"matcher": "auto", "hooks": [{"type": "command", "timeout": 10,
                "command": "\"$HOME/your-company/bin/co\" hook compact || true"}]}], "Stop": ["#,
            1,
        );
    fs::write(&settings, text)?;
    assert_eq!(checkout.faults()?, Vec::<String>::new());
    let said = checkout.said()?;
    assert!(
        said.contains("compacted at 400000 tokens, those of role manager at 600000"),
        "{said}"
    );
    Ok(())
}

/// Break: ask for the hook for the size of a role alone, and a review is compacted where work is.
#[test]
fn a_later_size_for_reviews_needs_the_hook_too() -> Outcome {
    let checkout = Checkout::open()?;
    let roles = checkout.0.path().join("build/roles.toml");
    let named = fs::read_to_string(&roles)?.replacen(
        "[common]\n",
        "[common]\ncompact_at = 400000\nreview_compact_at = 600000\n",
        1,
    );
    fs::write(&roles, named)?;
    let faults = checkout.faults()?.join("\n");
    assert!(
        faults.contains("prints it: PreCompact for auto: "),
        "{faults}"
    );
    let said = checkout.said()?;
    assert!(
        said.contains("compacted at 400000 tokens, those of a review at 600000"),
        "{said}"
    );
    Ok(())
}

/// Breaks: let co print more at once than a session shows, by a variable without its setting or by a lower setting; or refuse
/// the two where they fit.
#[test]
fn co_prints_no_more_at_once_than_a_session_shows() -> Outcome {
    let checkout = Checkout::open()?;
    let settings = checkout.0.path().join(".claude/settings.json");
    let plain = fs::read_to_string(&settings)?;
    let variable = r#""env": {"CO_OUTPUT_SHOWN": "128000"},"#;
    let cases = [
        (variable.to_owned(), false),
        (
            format!(r#""bashOutputMaxChars": 127999, {variable}"#),
            false,
        ),
        (r#""bashOutputMaxChars": 29999,"#.to_owned(), false),
        (format!(r#""bashOutputMaxChars": 128000, {variable}"#), true),
        (r#""bashOutputMaxChars": 128000,"#.to_owned(), true),
    ];
    for (keys, fits) in cases {
        fs::write(&settings, plain.replacen('{', &format!("{{{keys}"), 1))?;
        let faults = checkout.faults()?;
        let told = faults
            .iter()
            .any(|fault| fault.contains("`bashOutputMaxChars`"));
        assert_eq!(told, !fits, "{keys}: {faults:?}");
        assert_eq!(faults.is_empty(), fits, "{keys}: {faults:?}");
    }
    Ok(())
}

/// A session says by the stamp which settings it runs with, so a change of the file without a new stamp is refused. Breaks:
/// sum the stamp too, and none ever fits; or write the file anew and lose how it is laid out.
#[test]
fn the_settings_hold_the_stamp_that_fits_them() -> Outcome {
    let checkout = Checkout::open()?;
    let file = checkout.0.path().join(".claude/settings.json");
    let stamp = |checkout: &Checkout| -> Result<Output, Box<dyn Error>> {
        Ok(
            Command::new(Installed::with(&settings("office"))?.program()?)
                .args(["settings", "stamp"])
                .current_dir(checkout.0.path())
                .env("HOME", checkout.1.path())
                .output()?,
        )
    };
    let bare = fs::read_to_string(&file)?;
    assert!(
        checkout
            .said()?
            .contains("`env` has no `CO_SETTINGS_STAMP`")
    );
    let none = stamp(&checkout)?;
    let said = String::from_utf8(none.stderr)?;
    assert!(
        said.contains("no place for the stamp"),
        "{}: {said}",
        none.status
    );

    let placed = bare.replacen('{', r#"{"env": {"CO_SETTINGS_STAMP": ""},"#, 1);
    fs::write(&file, &placed)?;
    let [fault] = checkout
        .faults()?
        .try_into()
        .map_err(|all| format!("{all:?}"))?;
    assert!(
        fault.contains("`co settings stamp`, run in this checkout, writes it"),
        "{fault}"
    );
    let printed = String::from_utf8(stamp(&checkout)?.stdout)?;
    let stamped = fs::read_to_string(&file)?;
    let entry = format!(r#""CO_SETTINGS_STAMP": "{}""#, printed.trim());
    assert_eq!(
        stamped,
        placed.replacen(r#""CO_SETTINGS_STAMP": """#, &entry, 1)
    );
    assert_eq!(checkout.faults()?, Vec::<String>::new());
    stamp(&checkout)?;
    assert_eq!(fs::read_to_string(&file)?, stamped);

    fs::write(&file, stamped.replacen('{', "{ ", 1))?;
    assert_eq!(checkout.faults()?.len(), 1);
    Ok(())
}

/// What co asks of every company. Each is written wrong alone; the break is to leave its question out of `Found::at`.
#[test]
fn a_checkout_is_asked_what_every_company_s_must_hold() -> Outcome {
    let (settings, roles) = (".claude/settings.json", "build/roles.toml");
    for (file, from, to, told) in [
        (
            settings,
            "hook write || true",
            "hook wrote || true",
            "no hook as `co hook settings` prints it: PreToolUse for Write|Edit|MultiEdit: ",
        ),
        (
            settings,
            "\"timeout\": 30",
            "\"timeout\": 1",
            "prints it: SessionStart: \"$HOME/your-company/bin/co\" shims, 30 seconds",
        ),
        (
            settings,
            "{",
            "{ \"disableAllHooks\": true,",
            "`disableAllHooks` turns each hook off",
        ),
        (
            settings,
            "hook write || true\",",
            "hook write || true\", \"async\": true,",
            "no hook as `co hook settings` prints it: PreToolUse for Write|Edit|MultiEdit: ",
        ),
        (
            "build/git-hooks/public.config",
            "# Written",
            "# Changed",
            "build/git-hooks/public.config: it is not the text co lays; `co settings lay` lays it",
        ),
        (
            "build/limits.toml",
            "",
            "limit = 1\n",
            "build/limits.toml: ",
        ),
        (
            "build/expected.toml",
            "texts = [\"agents\"",
            "texts = [\"docs/flow.md\", \"agents\"",
            "build/expected.toml: texts: docs/flow.md is not in the checkout",
        ),
        (
            "build/expected.toml",
            "files = [\"docs/org.md\"]\ngives = \"company\"",
            "files = [\"docs/org.md\"]\napprove = { role = \"develoer\", check = \"tests\" }\ngives = \"person\"",
            "`approve` names develoer, no role of build/roles.toml",
        ),
        (
            roles,
            "[role.reviewer]\ntitle = \"Reviewer\"\ncard = \"reviewer\"",
            "[role.reviewer]\ntitle = \"Reviewer\"\ncard = \"developer\"",
            "docs/org.md cards without a role in build/roles.toml: Reviewer",
        ),
        (
            "build/templates/brief/developer.md",
            "",
            "$pr\n",
            "the brief of developer: ",
        ),
        (
            "build/templates/brief/review.md",
            "$pr",
            "$request",
            "the review brief of reviewer: ",
        ),
    ] {
        let faults = Checkout::open()?.turned(file, from, to)?.faults()?;
        assert!(
            faults.iter().any(|fault| fault.contains(told)),
            "{file}: {told}: {faults:#?}"
        );
    }
    Ok(())
}

/// A file co lays that is missing or another is laid again, each by its new text, and one that stands stays. Break:
/// lay only where none stands, or lay over each.
#[test]
fn co_lays_each_of_its_files_that_is_missing_or_another() -> Outcome {
    let checkout = Checkout::open()?;
    let root = checkout.0.path();
    fs::remove_file(root.join("bin/co"))?;
    fs::write(root.join("build/slack/sandbox"), "(version 1)\n")?;
    assert_eq!(checkout.faults()?.len(), 2);

    assert_eq!(checkout.lay(&[])?, "bin/co\nbuild/slack/sandbox\n");
    assert!(checkout.faults()?.is_empty(), "{:#?}", checkout.faults()?);
    assert_eq!(checkout.lay(&[])?, "");
    Ok(())
}

/// A company set up before co laid its launcher has its only program at `bin/co`. Break: lay over whatever stands
/// there.
#[test]
fn co_never_lays_over_a_program_at_the_launchers_path() -> Outcome {
    let checkout = Checkout::open()?;
    let launcher = checkout.0.path().join("bin/co");
    launcher.copy_of(Path::new("/usr/bin/true"))?;
    let program = fs::read(&launcher)?;

    assert_eq!(checkout.lay(&[])?, "");
    assert_eq!(fs::read(&launcher)?, program);
    assert!(!checkout.0.path().join("bin/co-current").exists());
    let faults = checkout.faults()?;
    assert_eq!(faults.len(), 1, "{faults:#?}");
    assert!(
        faults[0].starts_with("- bin/co: it is a program, which co never lays over"),
        "{faults:#?}"
    );
    Ok(())
}

/// Break: compare the text alone.
#[test]
fn a_launcher_that_can_t_be_run_is_a_fault() -> Outcome {
    let checkout = Checkout::open()?;
    let launcher = checkout.0.path().join("bin/co");
    fs::set_permissions(&launcher, fs::Permissions::from_mode(0o644))?;
    assert_eq!(
        checkout.faults()?,
        ["- bin/co: it can't be run; `co settings lay` lays it"]
    );
    Ok(())
}

/// Each `co` command and option that a text `build/expected.toml` names holds in code is one of this program's, else it
/// is a fault at its file and line; a folder named `co`, a placeholder and the words `co claude` hands on are no command.
/// Breaks: leave `Texts::unknown` out of `Found::commands`; or walk on past a command that passes its words on.
#[test]
fn a_command_that_a_text_names_is_one_of_this_program_s() -> Outcome {
    let brief = "Read `co msg sned <id>`, then `co take <task> <row> --fast`, `co run add --taks T-1 -- cargo test`.\n\
                 Known: `co msg send <name> --re <id> --body-file -`, `cd co && co order --all`, `git -C co status`, `co msg <what> again`, `co version`, `co claude -p --model haiku`, `co claude --model haiku -p`.\n";
    let checkout = Checkout::open()?
        .turned("build/templates/brief/developer.md", "", brief)?
        .turned(
            "build/templates/card/stop.md",
            "",
            "Then `$co order --al`.\n",
        )?;
    let file = "build/templates/brief/developer.md";
    assert_eq!(
        checkout.faults()?,
        [
            format!("- {file}:1: `msg sned <id>`: co msg has no command sned"),
            format!(
                "- {file}:1: `take <task> <row> --fast`: co take has no option --fast"
            ),
            format!(
                "- {file}:1: `run add --taks T-1 -- cargo test`: co run add has no option --taks"
            ),
            "- build/templates/card/stop.md:1: `order --al`: co order has no option --al"
                .to_owned(),
        ]
    );
    Ok(())
}

/// The hooks git runs in the checkout's repository are co's: one missing and somebody's own are faults, and `co
/// settings lay --hooks` lays the missing ones beside somebody's. Break: leave the hooks out of `Found::laid`, or lay
/// over somebody's hook.
#[test]
fn the_hooks_git_runs_are_cos_and_somebody_s_own_stays() -> Outcome {
    let checkout = Checkout::open()?;
    checkout.git()?;
    checkout.pin()?;
    let hooks = checkout.0.path().join(".git/hooks");
    let own = "#!/bin/sh\nmake check\n";
    hooks.join("pre-push").script(own)?;
    let faults = checkout.faults()?;
    assert_eq!(faults.len(), 3, "{faults:#?}");
    assert!(
        faults[2].ends_with("pre-push: it is somebody's own, which co leaves; `co settings lay --hooks` lays co's"),
        "{faults:#?}"
    );

    let laid = checkout.lay(&["--hooks"])?;
    assert_eq!(laid.lines().count(), 2, "{laid}");
    assert_eq!(fs::read_to_string(hooks.join("pre-push"))?, own);
    assert_eq!(checkout.faults()?.len(), 1);
    Ok(())
}

/// A company without `build/co/Cargo.toml` has no pin for the hooks after a merge or a rebase to update to: only the
/// pre-push hook is asked for and laid. Break: ask for every hook whatever the checkout holds.
#[test]
fn a_company_without_a_pin_needs_the_pre_push_hook_alone() -> Outcome {
    let checkout = Checkout::open()?;
    checkout.git()?;
    let faults = checkout.faults()?;
    assert_eq!(faults.len(), 1, "{faults:#?}");
    assert!(faults[0].contains("pre-push: it is missing"), "{faults:#?}");

    let laid = checkout.lay(&["--hooks"])?;
    assert!(
        laid.ends_with("pre-push\n") && laid.lines().count() == 1,
        "{laid}"
    );
    assert!(checkout.faults()?.is_empty());
    Ok(())
}

/// A company whose settings name no `[owner] email`, as before co laid the clones' settings, still runs, and so does the
/// check: the one laid file that holds the address is told as not laid and is no fault, and `co settings lay` leaves it.
/// Break: refuse settings without the key; or check that file whatever the settings hold.
#[test]
fn a_company_without_the_owner_s_email_runs_and_is_told_what_is_not_laid() -> Outcome {
    let email = "email = \"your-login@users.noreply.github.com\"\n";
    let checkout = Checkout::open()?.turned("build/company.toml", email, "")?;
    let config = checkout.0.path().join("build/git-hooks/program/config");
    let before = fs::read(&config)?;
    let installed = Installed::with(
        &settings("office").replace("email = \"lin@users.noreply.github.com\"\n", ""),
    )?;
    let run = |args: &[&str]| -> Result<Output, Box<dyn Error>> {
        Ok(Command::new(installed.program()?)
            .args(["settings"])
            .args(args)
            .arg(checkout.0.path())
            .env("HOME", checkout.1.path())
            .output()?)
    };

    let checked = run(&["check"])?;
    let said = String::from_utf8(checked.stdout)?;
    assert!(!said.lines().any(|line| line.starts_with("- ")), "{said}");
    assert!(
        said.contains(
            "build/git-hooks/program/config: co lays it once `email` under `[owner]`"
        ),
        "{said}"
    );
    let laid = run(&["lay"])?;
    assert!(
        laid.status.success(),
        "{}",
        String::from_utf8_lossy(&laid.stderr)
    );
    assert!(String::from_utf8(laid.stdout)?.is_empty());
    assert_eq!(fs::read(&config)?, before);
    Ok(())
}

/// A company that names no login of its owner has no fault, and the check says what does not count there. Break: say
/// nothing, and an owner waits for their comment on GitHub to be heard.
#[test]
fn a_company_without_the_owner_s_login_is_told_what_does_not_count() -> Outcome {
    let login = "login = \"your-login\"\n";
    let checkout = Checkout::open()?.turned("build/company.toml", login, "")?;

    let said = checkout.said()?;

    assert!(!said.lines().any(|line| line.starts_with("- ")), "{said}");
    assert!(
        said.contains("Nothing wrong: build/company.toml: no `login` under `[owner]`"),
        "{said}"
    );
    Ok(())
}

/// Breaks: say nothing, and co looks for a branch that origin lacks; or say nothing where the clone was never told.
#[test]
fn a_company_is_told_that_origin_calls_its_main_branch_otherwise() -> Outcome {
    let checkout = Checkout::open()?;
    let folder = checkout.0.path();
    folder.init("trunk");
    folder.commit_paths(&["build"], "the company");
    let said = checkout.said()?;
    assert!(
        said.contains("this clone does not know origin's default branch: `git remote set-head origin -a`"),
        "{said}"
    );
    folder.holds_origins("trunk", "HEAD");
    let told = "Nothing wrong: build/company.toml: co takes main for the company's main branch, and origin's default \
                branch is trunk: write `main = \"trunk\"` under `[company]`";
    let said = checkout.said()?;
    assert!(said.contains(told), "{said}");

    let named = checkout.turned(
        "build/company.toml",
        "[company]\n",
        "[company]\nmain = \"trunk\"\n",
    )?;
    let said = named.said()?;
    assert!(!said.contains("origin's default branch is"), "{said}");
    Ok(())
}

/// Origin's default branch goes into the settings by itself, in a clone that was never told of it too. Breaks: leave that to
/// a person; write over a line that stands; or leave `main`, by which co works, where origin has it.
#[test]
fn a_company_s_main_branch_is_written_where_origin_has_no_main() -> Outcome {
    let checkout = Checkout::open()?;
    let folder = checkout.0.path();
    let origin = tempfile::tempdir()?;
    origin.path().init("trunk");
    origin
        .path()
        .run(&["commit", "-q", "--allow-empty", "-m", "the first"]);
    folder.init("trunk");
    let origins = origin.path().display().to_string();
    folder.run(&["remote", "add", "origin", &origins]);
    let file = folder.join("build/company.toml");
    let before = fs::read_to_string(&file)?;
    let named = before.replacen("[company]\n", "[company]\nmain = \"trunk\"\n", 1);

    // The hook after a merge holds the branch too.
    let laid = "build/company.toml\nbuild/git-hooks/post-merge\n";
    assert_eq!(checkout.lay(&[])?, laid);
    assert_eq!(fs::read_to_string(&file)?, named);
    assert_eq!(checkout.lay(&[])?, "");

    let other = before.replacen("[company]\n", "[company]\nmain = \"main\"\n", 1);
    fs::write(&file, &other)?;
    let said = String::from_utf8(checkout.laid(&[])?.stderr)?;
    assert!(!said.contains("the main branch"), "{said}");
    assert_eq!(fs::read_to_string(&file)?, other);

    fs::write(&file, &before)?;
    origin.path().run(&["branch", "main"]);
    checkout.lay(&[])?;
    assert_eq!(fs::read_to_string(&file)?, before);
    Ok(())
}

/// A skill lies in the home, no part of the checkout: a command it names that this program lacks is told apart, and the
/// checkout has no fault. Break: add the skills' lines to `Found::wrong`.
#[test]
fn a_skill_s_stale_command_is_told_apart_and_no_fault() -> Outcome {
    let skill = "# Rust\n\n```sh\n~/your-company/bin/co roles sync --pinned abc\n```\n";
    let checkout = Checkout::open()?.skill("rust", skill)?;
    let home = checkout.1.path().display().to_string();
    assert!(checkout.faults()?.is_empty(), "{:#?}", checkout.faults()?);
    let told = format!(
        "In a skill: {home}/.claude/skills/rust/SKILL.md:4: `roles sync --pinned abc`: co roles sync has no option --pinned"
    );
    assert!(checkout.said()?.contains(&told), "{}", checkout.said()?);
    Ok(())
}

/// A value of `env` that looks like a credential is a fault before the file is merged, told by the variable's name alone.
/// Break: leave the question out of `Found::company`.
#[test]
fn a_credential_in_the_company_s_env_is_a_fault() -> Outcome {
    let value = format!("ghp_{}", "a1B2c3".repeat(6));
    let env = format!(
        "program = \"claude\"\nenv = {{ NODE_EXTRA_CA_CERTS = \"/tls/{value}\" }}"
    );
    let faults = Checkout::open()?
        .turned("build/company.toml", "program = \"claude\"", &env)?
        .faults()?;
    let told = "- build/company.toml: the value of NODE_EXTRA_CA_CERTS in `env` under `[claude]` looks like a credential";
    assert_eq!(faults, [told]);
    Ok(())
}

/// `[room]` of `checks.toml` is asked with the file: marks that fall pass, marks that rise are a fault. Break: read
/// `checks.toml` past `[room]`, or take its marks as they come.
#[test]
fn the_room_co_asks_for_is_checked_with_its_file() -> Outcome {
    let checkout = Checkout::open()?;
    let file = checkout.0.path().join("build/checks.toml");
    fs::write(
        &file,
        "[room]\nupdate_gb = 43\nmarks_gb = [54, 48, 40, 20]\n",
    )?;
    assert!(checkout.faults()?.is_empty(), "{:#?}", checkout.faults()?);
    fs::write(&file, "[room]\nmarks_gb = [20, 40, 48, 54]\n")?;
    let faults = checkout.faults()?;
    assert!(
        matches!(faults.as_slice(), [fault] if fault.contains("checks.toml") && fault.contains("falls from mark to mark")),
        "{faults:#?}"
    );
    Ok(())
}

/// A `Read` rule closes its path to Claude's own tools alone, so one whose path the lock leaves open to commands is told, and
/// is no fault: a program of the company's may have to read there. Break: call it a fault, or say nothing.
#[test]
fn a_read_rule_without_a_place_in_the_lock_is_told_and_no_fault() -> Outcome {
    let checkout = Checkout::open()?;
    let lock =
        "[lock]\non = false\nwho = { all-but = [\"manager\"] }\nplaces = [\"~/keys\"]\n";
    let rules =
        r#"{ "permissions": { "deny": ["Read(~/keys/**)", "Read(~/seals/**)"] },"#;
    fs::write(checkout.0.path().join("build/shell.toml"), lock)?;
    let checkout = checkout.turned(".claude/settings.json", "{", rules)?;

    assert_eq!(checkout.faults()?, [""; 0]);
    let said = checkout.said()?;
    assert!(
        said.contains(".claude/settings.json: ~/seals has"),
        "{said}"
    );
    assert!(!said.contains("~/keys has"), "{said}");
    Ok(())
}

/// The models of `[claude]` are asked: a known one passes, an unknown one is told and no fault, since a new model may serve
/// before co knows its price. Breaks: take any name without a word; or hold the settings back for a new model.
#[test]
fn a_model_co_does_not_know_is_told_and_no_fault() -> Outcome {
    let known = "program = \"claude\"\nmodels = { wake = \"claude-sonnet-5-6\" }";
    let checkout =
        Checkout::open()?.turned("build/company.toml", "program = \"claude\"", known)?;
    assert!(checkout.faults()?.is_empty(), "{:#?}", checkout.faults()?);
    let unknown = "program = \"claude\"\nmodels = { judge = \"claude-opus-9\" }";
    let checkout = Checkout::open()?.turned(
        "build/company.toml",
        "program = \"claude\"",
        unknown,
    )?;
    assert!(checkout.faults()?.is_empty(), "{:#?}", checkout.faults()?);
    let told = "build/company.toml: `judge` of `models` under `[claude]` is claude-opus-9, a model whose price co does not know";
    assert!(checkout.said()?.contains(told), "{}", checkout.said()?);
    Ok(())
}

/// Breaks: leave a folder that others write to the first act of a program; or hold back for one that is not there.
#[test]
fn the_folders_of_the_company_s_programs_are_looked_at() -> Outcome {
    let checkout = Checkout::open()?;
    let acts = checkout.0.path().join("build/acts");
    let tools = checkout.1.path().join("tools");
    fs::create_dir_all(&acts)?;
    fs::create_dir(&tools)?;
    fs::write(
        acts.join("acts.toml"),
        format!(
            "[program]\npath = [\"{}\", \"/usr/bin\"]\n",
            tools.display()
        ),
    )?;
    fs::set_permissions(&tools, fs::Permissions::from_mode(0o775))?;
    let faults = checkout.faults()?;
    assert!(
        matches!(&faults[..], [one] if one.contains("build/acts/acts.toml: `path` of `[program]`") && one.contains("it can be written by other accounts")),
        "{faults:?}"
    );
    fs::set_permissions(&tools, fs::Permissions::from_mode(0o755))?;
    assert_eq!(checkout.faults()?, Vec::<String>::new());
    fs::remove_dir(&tools)?;
    assert_eq!(checkout.faults()?, Vec::<String>::new());
    let said = checkout.said()?;
    assert!(
        said.contains("is not there, so it is passed over"),
        "{said}"
    );
    Ok(())
}

/// A session that the company's settings pay for ends at its price, so its model has one. Break: tell of it alone.
#[test]
fn a_model_that_reads_for_the_company_has_a_price() -> Outcome {
    let checkout = Checkout::open()?;
    let build = checkout.0.path().join("build");
    let faults = |model: &str| {
        let reader = format!("model = \"{model}\"\ndollars = 1.0\n[repositories]\n");
        fs::write(build.join("reader.toml"), reader)?;
        checkout.faults()
    };
    assert_eq!(
        faults("acme-small[1m]")?,
        [
            "- build/reader.toml: acme-small has no price, so nothing would end a session that costs too much: write it \
             into build/prices.toml"
        ]
    );
    assert_eq!(faults("claude-haiku-5-5[1m]")?, Vec::<String>::new());
    fs::write(
        build.join("prices.toml"),
        "[page.own]\nurl = \"https://example.com\"\nread = \"2026-01-31\"\n[model.acme-small]\npage = \"own\"\n\
         card = { input = 0, write_5m = 0, write_1h = 0, read = 0, output = 0 }\n",
    )?;
    assert_eq!(
        faults("acme-small")?,
        Vec::<String>::new(),
        "zero is a price"
    );
    Ok(())
}

/// Breaks: hold the settings back for a role's model without a price; or say nothing of what it spends unseen.
#[test]
fn a_role_s_model_without_a_price_is_told_and_no_fault() -> Outcome {
    let checkout = Checkout::open()?.turned(
        "build/roles.toml",
        "model = \"opus\"",
        "model = \"acme-small\"",
    )?;
    assert_eq!(checkout.faults()?, Vec::<String>::new());
    let said = checkout.said()?;
    assert_eq!(
        said.matches("is acme-small, a model whose price co does not know")
            .count(),
        1,
        "{said}"
    );
    Ok(())
}

/// Break: leave a model that the search cannot run to the first question of a member.
#[test]
fn the_model_that_finds_notes_is_one_that_the_search_runs() -> Outcome {
    let checkout = Checkout::open()?;
    let revision = "0123456789abcdef0123456789abcdef01234567";
    fs::write(
        checkout.0.path().join("build/memory.toml"),
        format!(
            "only_way = false\n[model]\nrepository = \"acme/small\"\nrevision = \"{revision}\"\npooling = \"mean\"\n"
        ),
    )?;
    assert_eq!(checkout.faults()?, Vec::<String>::new());
    let models = checkout
        .1
        .path()
        .join(".cache/co/memory/models/small-01234567");
    fs::create_dir_all(&models)?;
    for file in ["config.json", "tokenizer.json", "model.safetensors"] {
        fs::write(models.join(file), "{\"model_type\": \"xlm-roberta\"}")?;
    }
    let faults = checkout.faults()?;
    assert!(
        matches!(&faults[..], [one] if one.contains("of the kind \"xlm-roberta\"")),
        "{faults:?}"
    );
    Ok(())
}

/// A hook of the company's own beside the printed ones is no fault. Break: hold each hook against the printed ones.
#[test]
fn a_hook_of_the_company_s_own_is_told_and_no_fault() -> Outcome {
    let own = "\"Stop\": [{ \"hooks\": [{ \"type\": \"command\", \"command\": \"bin/bell\" }] },";
    let checkout =
        Checkout::open()?.turned(".claude/settings.json", "\"Stop\": [", own)?;
    assert!(checkout.faults()?.is_empty(), "{:#?}", checkout.faults()?);
    assert!(
        checkout
            .said()?
            .contains("a hook that co does not print: Stop: bin/bell")
    );
    Ok(())
}

/// The page is fetched from its repository, read and asked its samples, and one git gives the content of all its files.
/// Breaks: read no page; take one that has no samples; start a git for each file; or take a file whose content git
/// lacks for an empty one.
#[test]
fn the_page_that_the_company_names_answers_this_program() -> Outcome {
    let answers = Path::new(env!("CARGO_MANIFEST_DIR")).join("../co-web/answers");
    let with = |list: &str,
                samples: bool,
                lost: bool|
     -> Result<Vec<String>, Box<dyn Error>> {
        let checkout = Checkout::open()?;
        let page = checkout.0.path().join("example/page");
        fs::create_dir_all(page.join("page/answers"))?;
        for (file, text) in [
            ("page.json", list),
            ("start.html", "the owner's"),
            ("hello.html", "a stranger's"),
        ] {
            fs::write(page.join("page").join(file), text)?;
        }
        for answer in fs::read_dir(&answers)?.filter(|_| samples) {
            let answer = answer?;
            fs::copy(
                answer.path(),
                page.join("page/answers").join(answer.file_name()),
            )?;
        }
        page.init("main");
        let commit = page.commit_all("a page");
        fs::write(
            checkout.0.path().join("build/web.toml"),
            format!("repository = \"example/page\"\ncommit = \"{commit}\"\n"),
        )?;
        fs::create_dir(checkout.0.path().join("tools"))?;
        let here = checkout.0.path().display();
        let lose = match lost {
            true => "case \"$*\" in *cat-file*) sed 's/$/ missing/'; exit ;; esac\n",
            false => "",
        };
        checkout.0.path().join("tools/git").script(&format!(
            "#!/bin/sh\nPATH=\"${{PATH#*:}}\"\necho \"$*\" >> \"{here}/tools/asked\"\n{lose}for arg; do\n  shift\n  case \"$arg\" in https://github.com/*) \
             arg=\"{here}/${{arg#https://github.com/}}\" ;; esac\n  set -- \"$@\" \"$arg\"\ndone\nexec git \"$@\"\n"
        ))?;
        let faults = checkout.faults()?;
        let asked = fs::read_to_string(checkout.0.path().join("tools/asked"))?;
        assert_eq!(
            asked
                .lines()
                .filter(|line| line.contains("cat-file"))
                .count(),
            1,
            "{asked}"
        );
        Ok(faults)
    };
    let list =
        r#"{"version": 1, "owner": "start.html", "stranger": "hello.html", "open": []}"#;
    let faults = with(list, true, false)?;
    assert!(faults.is_empty(), "{faults:#?}");
    let faults = with(list, false, false)?;
    assert!(
        faults[0].contains("the page keeps no copy of the samples"),
        "{faults:#?}"
    );
    let faults = with("{}", true, false)?;
    assert!(
        faults[0].starts_with("- build/web.toml: ") && faults.len() == 1,
        "{faults:#?}"
    );
    let faults = with(list, true, true)?;
    assert!(
        faults[0].contains("git holds no content of answers/"),
        "{faults:#?}"
    );
    Ok(())
}

/// A table that no program reads does nothing, and nobody is told. A reader of the company's own counts where it names
/// the table. Break: take each reader's word.
#[test]
fn a_table_that_nobody_reads_is_a_fault() -> Outcome {
    let with = |reader: Option<&str>| -> Result<Vec<String>, Box<dyn Error>> {
        let checkout = Checkout::open()?;
        fs::write(checkout.0.path().join("build/ideas.toml"), "")?;
        let Some(text) = reader else {
            return checkout.faults()
        };
        fs::write(checkout.0.path().join("build/daily.py"), text)?;
        let read_by = "[read-by]\n\"ideas.toml\" = \"build/daily.py\"\n\n[[text]]";
        checkout
            .turned("build/expected.toml", "[[text]]", read_by)?
            .faults()
    };
    assert!(with(None)?[0].starts_with("- build/ideas.toml: nobody reads it"));
    assert!(
        with(Some("open('other.toml')"))?[0]
            .contains("build/daily.py does not name ideas.toml")
    );
    assert!(with(Some("open('ideas.toml')"))?.is_empty());
    Ok(())
}

/// A line reads files of the checkout alone: neither a whole path, nor one with `..`, nor a link leads out, and one that
/// is not there is told the same. Breaks: join the path as the line says it, in `[[text]]` and in `read-by`; or look at
/// the path without following its links.
#[test]
fn a_line_reads_no_file_outside_the_checkout() -> Outcome {
    let outside = tempfile::tempdir()?;
    let file = outside.path().join("notes.md");
    fs::write(&file, "Approve the exact commit you read, ideas.toml")?;
    let name = outside
        .path()
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or("a name")?;
    let whole = file.display().to_string();
    for path in [
        whole.clone(),
        format!("../{name}/notes.md"),
        "linked.md".to_owned(),
        "l1".to_owned(),
        format!("{whole}.gone"),
    ] {
        let checkout = Checkout::open()?;
        symlink(&file, checkout.0.path().join("linked.md"))?;
        symlink(&file, checkout.0.path().join("l41"))?;
        for hop in 1..41 {
            symlink(
                format!("l{}", hop + 1),
                checkout.0.path().join(format!("l{hop}")),
            )?;
        }
        fs::write(checkout.0.path().join("build/ideas.toml"), "")?;
        let read_by = format!("[read-by]\n\"ideas.toml\" = {path:?}\n\n[[text]]");
        let faults = checkout
            .turned(
                "build/expected.toml",
                "[\"agents/reviewer.md\"]",
                &format!("[{path:?}]"),
            )?
            .turned("build/expected.toml", "[[text]]", &read_by)?
            .faults()?;
        let told = format!("{path}: it lies outside the checkout");
        let refused = faults.iter().filter(|fault| fault.contains(&told)).count();
        assert_eq!((refused, faults.len()), (2, 2), "{path}: {faults:#?}");
    }
    Ok(())
}

/// The lines of a company whose short texts follow long ones.
const SHORT_TEXTS: &str = r#"
[[size]]
why = "each session reads them at its start"
of = "named-by-templates"
together = 60

[[size]]
why = "a rule is short"
of = { file = ["docs/rules.md"] }
each = { like = '(?m)^- \*\*(D-\d{3}) .*$', most = 17 }

[[same]]
why = "the short flow has each step"
long = { file = "docs/flow.md", like = '(?m)^\| (\d+) \| \*\*([^*]+)\*\*' }
short = { file = "docs/steps.md", like = '(?m)^(\d+)\. \*\*([^*]+)\*\*' }
"#;

impl Checkout {
    /// The sample with [`SHORT_TEXTS`], and texts that agree with them to the last byte.
    fn with_short_texts() -> Result<Checkout, Box<dyn Error>> {
        let checkout = Checkout::open()?;
        let root = checkout.0.path();
        let expected = root.join("build/expected.toml");
        let lines = fs::read_to_string(&expected)? + SHORT_TEXTS;
        fs::write(expected, lines)?;
        for (name, text) in [
            (
                "docs/flow.md",
                "| 1 | **Intake** | a |\n| 2 | **Plan** | b |\n",
            ),
            ("docs/steps.md", "1. **Intake** a\n2. **Plan** b\n"),
            ("docs/rules.md", "- **D-001 One** a\n- **D-002 Two** b\n"),
            (
                "build/templates/agent.md",
                "Read `docs/rules.md` and `docs/start.md`.",
            ),
            ("docs/start.md", "The page loads fast now\n"),
        ] {
            fs::write(root.join(name), text)?;
        }
        Ok(checkout)
    }

    /// Its faults once `file` holds `text`.
    fn faults_with(&self, file: &str, text: &str) -> Result<Vec<String>, Box<dyn Error>> {
        fs::write(self.0.path().join(file), text)?;
        self.faults()
    }
}

/// Breaks, each in turn: compare no parts, or not their order; ask no length of a part, or none of the texts together; pass
/// over a pattern that finds nothing, or a document that is not there; or take the limit itself for too much.
#[test]
fn a_short_text_lists_what_the_long_one_has_and_stays_short() -> Outcome {
    assert_eq!(Checkout::with_short_texts()?.faults()?, [""; 0]);
    for (file, text, told) in [
        (
            "docs/steps.md",
            "1. **Intake** a\n2. **Planning** b\n",
            "docs/steps.md: it differs from docs/flow.md in 2 Plan, 2 Planning",
        ),
        (
            "docs/steps.md",
            "2. **Plan** b\n1. **Intake** a\n",
            "docs/steps.md: it differs from docs/flow.md in the order, or one twice",
        ),
        (
            "docs/flow.md",
            "No table.\n",
            "nothing in docs/flow.md is like",
        ),
        (
            "docs/rules.md",
            "- **D-001 One** ab\n",
            "docs/rules.md: D-001 has 18 bytes, 17 at the most",
        ),
        (
            "docs/start.md",
            "The page loads fast now!!\n",
            "docs/rules.md, docs/start.md: 62 bytes together, 60 at the most",
        ),
        (
            "build/templates/agent.md",
            "Read `docs/gone.md`.",
            "docs/gone.md: No such file",
        ),
        (
            "build/recall.toml",
            "guides = [\"docs\", \"notes\"]\n",
            "build/recall.toml: notes holds no text",
        ),
    ] {
        let faults = Checkout::with_short_texts()?.faults_with(file, text)?;
        assert!(
            faults.iter().any(|fault| fault.contains(told)),
            "{told}: {faults:#?}"
        );
    }
    Ok(())
}

/// A document that a card names is there in a company that measures none. Break: look for it in a `[[size]]` alone.
#[test]
fn a_document_that_a_template_names_is_there_without_a_size() -> Outcome {
    let checkout = Checkout::open()?;
    let faults =
        checkout.faults_with("build/templates/agent.md", "Read `docs/gone.md`.")?;
    let gone = |fault: &String| fault.contains("docs/gone.md: No such file");
    assert!(faults.iter().any(gone), "{faults:#?}");
    Ok(())
}

/// Breaks: leave out a kind that is missing; or look for a changed text in the folders of the settings alone.
#[test]
fn a_company_is_told_what_is_not_measured_and_checks_the_texts_it_names() -> Outcome {
    let checkout = Checkout::with_short_texts()?;
    let build = Build::at(checkout.0.path().join("build"));
    let reads = |path: &str| Found::reads(&build, &[path.to_owned()]);
    assert!(!reads("handbook/start.md"));
    let expected = checkout.0.path().join("build/expected.toml");
    let text = fs::read_to_string(&expected)?;
    let elsewhere = text.replace(r#""docs/rules.md""#, r#""handbook/start.md""#);
    fs::write(&expected, elsewhere)?;
    assert!(reads("handbook/start.md"));

    let kinds = ["size", "same"];
    let untold = |said: &str, kind: &str| {
        said.contains(&format!(
            "build/expected.toml: it has no `[[{kind}]]`, so nobody asks "
        ))
    };
    fs::write(&expected, &text)?;
    let said = checkout.said()?;
    assert!(!kinds.iter().any(|kind| untold(&said, kind)), "{said}");
    let lines = text.split_inclusive("\n\n");
    let bare: String = lines
        .filter(|part| !part.contains("[[size]]") && !part.contains("[[same]]"))
        .collect();
    fs::write(&expected, bare)?;
    let said = checkout.said()?;
    assert!(kinds.iter().all(|kind| untold(&said, kind)), "{said}");
    assert_eq!(checkout.faults()?, [""; 0]);
    Ok(())
}

/// Breaks, each in turn: take a size with both limits or with none, a pattern without a group, or two patterns that name
/// their parts by another number of groups.
#[test]
fn a_size_or_a_pair_that_asks_nothing_is_refused() -> Outcome {
    let each = "each = { like = '(?m)^- \\*\\*(D-\\d{3}) .*$', most = 17 }";
    let short = "like = '(?m)^(\\d+)\\. \\*\\*([^*]+)\\*\\*'";
    for (from, to, told) in [
        ("together = 60", "", "either `together`"),
        (each, &format!("together = 9\n{each}"), "either `together`"),
        (
            each,
            "each = { like = '^- .*$', most = 17 }",
            "has no group",
        ),
        (short, "like = '(?m)^(\\d+)'", "as many groups"),
    ] {
        let checkout =
            Checkout::with_short_texts()?.turned("build/expected.toml", from, to)?;
        let faults = checkout.faults()?;
        assert!(
            faults.iter().any(|fault| fault.contains(told)),
            "{told}: {faults:#?}"
        );
    }
    Ok(())
}

/// Every fault is told at once. Break: stop at the first one.
#[test]
fn every_wrong_line_is_told_at_once() -> Outcome {
    let expected = "build/expected.toml";
    let checkout = Checkout::open()?
        .turned(expected, "held = false", "held = true")?
        .turned(expected, "secret = true", "secret = false")?;
    assert_eq!(checkout.faults()?.len(), 3, "{:#?}", checkout.faults()?);
    Ok(())
}

/// A rule that a line names and no table has is a fault of the line; a call fires the rules it names, in their order.
/// Breaks: compare what fires alone, and a line that names a rule nobody has is told as one that did not fire; or read
/// every role's rules for a line that names one.
#[test]
fn a_line_names_the_rules_that_its_call_fires() -> Outcome {
    let rules = "[[rule]]\nname = \"listing\"\nroles = [\"developer\"]\nwhen = [{ call = '^ls' }]\nsay = { live = true, line = \"Look closely.\" }\n";
    let told = |fires: &str| -> Result<Vec<String>, Box<dyn Error>> {
        Checkout::open()?
            .turned("build/triggers.toml", "rule = []\n", rules)?
            .turned(
                "build/expected.toml",
                "[\"ls -la\", \"git status\"]\nfires = []",
                &format!("[\"ls -la\"]\nfires = {fires}"),
            )?
            .faults()
    };
    assert!(
        told("[\"listing\"]")?.is_empty(),
        "{:#?}",
        told("[\"listing\"]")?
    );
    let faults = told("[]")?;
    assert!(
        faults[0].ends_with("fires listing, not nothing"),
        "{faults:#?}"
    );
    assert!(told("[\"listing\"]\nrole = \"developer\"")?.is_empty());
    let faults = told("[\"listing\"]\nrole = \"reviewer\"")?;
    assert!(
        faults[0].ends_with("fires nothing, not listing"),
        "{faults:#?}"
    );
    let faults = told("[\"gone\"]")?;
    assert!(
        faults[0].ends_with("triggers.toml has no rule gone"),
        "{faults:#?}"
    );
    Ok(())
}

/// Break: leave out the expressions of `also` or of `unless`, or build none: the rule passes, and no text ever fires it.
#[test]
fn an_expression_too_large_to_build_is_a_fault_of_its_rule() -> Outcome {
    let large = r"\w{1000}";
    for when in [
        format!("'{large}'"),
        format!("{{ find = 'a', also = ['{large}'] }}"),
        format!("{{ find = 'a', unless = ['{large}'] }}"),
    ] {
        let rule = format!(
            "[[rule]]\nname = \"large\"\nwhen = [{{ output = {when} }}]\nsay = {{ live = true, line = \"Look closely.\" }}\n"
        );
        let faults = Checkout::open()?
            .turned("build/triggers.toml", "rule = []\n", &rule)?
            .faults()?;
        assert!(
            faults.iter().any(|fault| fault.contains("the rule large")),
            "{when}: {faults:#?}"
        );
    }
    Ok(())
}

/// Nobody empties the file unseen, nor writes what is asked of nobody. Breaks: take an empty kind; or let a key pass that
/// no kind has.
#[test]
fn a_kind_without_a_line_and_an_unknown_word_are_refused() -> Outcome {
    let name = "[[name]]\nwhy = \"a plain sentence goes out\"\ntexts = [\"The page loads faster.\"]\nheld = false\n";
    for (from, to, told) in [
        (name, "", "missing field `name`"),
        (name, "[[names]]\nheld = false\n", "unknown field `names`"),
        (
            "held = false",
            "held = false\nheld_by = \"us\"",
            "unknown field `held_by`",
        ),
        (
            "in = \"note\"",
            "in = \"letter\"",
            "unknown variant `letter`",
        ),
        (
            "texts = [\"The page loads faster.\"]",
            "texts = []",
            "an empty list asks nothing",
        ),
        (
            "texts = [\"ghp_{36}\"",
            "texts = [\"{key}\"",
            "nothing fills the blank {key}",
        ),
    ] {
        let faults = Checkout::open()?
            .turned("build/expected.toml", from, to)?
            .faults()?;
        assert!(
            faults.iter().any(|fault| fault.contains(told)),
            "{told}: {faults:#?}"
        );
    }
    let checkout = Checkout::open()?;
    let file = checkout.0.path().join("build/expected.toml");
    let text = fs::read_to_string(&file)?.replace(name, "");
    fs::write(&file, format!("name = []\n{text}"))?;
    let faults = checkout.faults()?;
    assert!(
        faults
            .iter()
            .any(|fault| fault.contains("an empty list asks nothing")),
        "{faults:#?}"
    );
    Ok(())
}

/// A line that would hold whatever the checkout says is refused. Breaks, each in turn: look for the end of `between` from
/// the start of its first phrase; take an empty phrase; ask the rules of a role that nobody has; pass over what stands
/// beside `failed`; take a trigger that names no call.
#[test]
fn a_line_that_asks_nothing_is_refused() -> Outcome {
    let of = "of = { file = [\"agents/reviewer.md\"] }";
    let has = "has = [\"Approve the exact commit you read\", \"You change nothing in the pull request yourself.\"]";
    let call = "given = [\"ls -la\", \"git status\"]\nfires = []";
    for (from, to, told) in [
        (
            of,
            "of = { file = [\"agents/reviewer.md\"] }\nbetween = [\"Approve the\", \"Approve the\"]",
            "has no \"Approve the\" behind \"Approve the\"",
        ),
        (has, "has = [\"\"]", "an empty phrase asks nothing"),
        (
            call,
            "given = [\"ls -la\"]\nfires = []\nrole = \"develoer\"",
            "develoer",
        ),
        (
            call,
            "given = [\"ls -la\"]\nfailed = [\"denied\"]\nfires = []",
            "`failed` stands without",
        ),
        (call, "fires = []", "it names no call"),
    ] {
        let faults = Checkout::open()?
            .turned("build/expected.toml", from, to)?
            .faults()?;
        assert!(
            faults.iter().any(|fault| fault.contains(told)),
            "{told}: {faults:#?}"
        );
    }
    Ok(())
}

/// A company sets a proxy's variables alone for the claude that `co` starts, each in its own form. The refusal names the
/// variable and never its value. Breaks: take any name; take any value; let the file's reader refuse, which shows the line.
#[test]
fn a_claude_starts_with_a_proxy_s_variables_alone() -> Outcome {
    let ran = |name: &str, value: &str| {
        let env = format!("program = \"claude\"\nenv = {{ {name} = \"{value}\" }}");
        Installed::with(&settings("office").replace("program = \"claude\"", &env))
    };
    for (name, value) in [
        ("HTTPS_PROXY", "http://127.0.0.1:8080"),
        ("HTTP_PROXY", "https://proxy.office.example/"),
        ("HTTPS_PROXY", "http://[::1]:8080"),
        ("NO_PROXY", "127.0.0.1,localhost,*.office.example"),
        ("NODE_EXTRA_CA_CERTS", "~/.proxy/tls/ca.pem"),
        ("CLAUDE_CODE_OAUTH_TOKEN", "placeholder"),
    ] {
        let done = ran(name, value)?.hooks()?;
        assert!(
            done.status.success(),
            "{name}: {}",
            String::from_utf8_lossy(&done.stderr)
        );
    }
    for name in [
        "ANTHROPIC_API_KEY",
        "ANTHROPIC_BASE_URL",
        "BASH_ENV",
        "CLAUDE_CONFIG_DIR",
        "DYLD_INSERT_LIBRARIES",
        "HOME",
        "NODE_OPTIONS",
        "PATH",
        "https_proxy",
    ] {
        let said = ran(name, "a-value-to-hide")?.refusal()?;
        assert!(
            said.contains(&format!("a proxy's variables alone, and {name} is none")),
            "{said}"
        );
        assert!(!said.contains("a-value-to-hide"), "{said}");
    }
    for (name, value) in [
        ("HTTPS_PROXY", "http://lin:{}@proxy.example:8080"),
        ("HTTP_PROXY", "http://{}@proxy.example"),
        ("HTTPS_PROXY", "http://proxy.example/?token={}"),
        ("HTTPS_PROXY", "socks5://{}.example"),
        ("NO_PROXY", "localhost,lin:{}@proxy.example"),
        ("NODE_EXTRA_CA_CERTS", "{}/ca.pem"),
        ("NODE_EXTRA_CA_CERTS", "/tls/ca.pem\\n--require={}"),
        ("CLAUDE_CODE_OAUTH_TOKEN", "{}-token"),
        ("CLAUDE_CODE_OAUTH_TOKEN", "placeholder-{}"),
        ("HTTPS_PROXY", ""),
    ] {
        let said = ran(name, &value.replace("{}", "hidden"))?.refusal()?;
        assert!(
            said.contains(&format!("the value of {name} in `env` is not")),
            "{said}"
        );
        assert!(!said.contains("hidden"), "{said}");
    }
    Ok(())
}

/// The App's settings beside the program alone make a company with an App, so that a checkout that lost them moves no
/// call to the owner's account. Break: ask the checkout's folder alone.
#[test]
fn the_app_s_settings_beside_the_program_name_an_app() -> Outcome {
    let installed = Installed::with(&settings("office"))?;
    let git_settings = || -> Result<bool, Box<dyn Error>> {
        Ok(String::from_utf8(installed.hooks()?.stdout)?.contains("GIT_CONFIG_COUNT"))
    };
    assert!(!git_settings()?, "neither folder names an App");

    let beside = Acts::beside(&installed.program()?);
    fs::create_dir(&beside)?;
    fs::write(beside.join("app.toml"), "")?;

    assert!(git_settings()?);
    Ok(())
}

/// A company without GitHub's App, launchd jobs or a board leaves their tables out. Break: make any of the three a table
/// that every file holds, and the program refuses to start.
#[test]
fn settings_without_the_app_launchd_or_the_board_serve_a_company() -> Outcome {
    let mut short = settings("office");
    for table in [
        "[app]\nlogin = \"lin-app\"\nsince = 2026-01-01T00:00:00Z\n\n",
        "[launchd]\nprefix = \"org.lin\"\n\n",
        "[board]\naccounts = [\"lin\"]\nfixtures = []\n\n",
    ] {
        assert!(short.contains(table), "the settings hold {table}");
        short = short.replace(table, "");
    }

    let ran = Installed::with(&short)?.hooks()?;

    assert!(
        ran.status.success(),
        "{}",
        String::from_utf8_lossy(&ran.stderr)
    );
    let out = String::from_utf8(ran.stdout)?;
    assert!(out.contains("$HOME/office/bin/co"), "{out}");
    Ok(())
}

/// The tests' App is the sample's. Break: rename the App of the sample's settings alone.
#[test]
fn the_tests_app_is_the_one_the_sample_names() {
    assert_eq!(APP_LOGIN.get(), Some(github::APP_LOGIN));
    assert_eq!(BOT_LOGIN.get(), Some(github::BOT_LOGIN));
}

/// One that anyone downloaded, under the name they gave it, and one `co update` installed. Break: refuse the sample to a
/// program `co update` named alone, and one called `co` serves it; ask one that only reads a commit for settings; or look for a mistyped command in the tables of a company
/// that is not there.
#[test]
fn a_program_without_settings_says_what_is_missing_and_what_comes_next() -> Outcome {
    for name in ["co", "company-tool", &format!("co-{BUILD}")] {
        let installed = Installed::named(name)?;

        assert_eq!(
            installed.refusal()?,
            format!(
                "co has no settings yet: no file {name}.toml beside {}\n\
                 Set up a company:   https://github.com/xgreenx/co#set-up-a-company\n\
                 Look around first:  co --help\n",
                installed.program()?.display()
            )
        );
        for asked in ["--help", "--version"] {
            let ran = Command::new(installed.program()?).arg(asked).output()?;
            assert!(ran.status.success() && !ran.stdout.is_empty(), "{asked}");
        }
        let mistyped = Command::new(installed.program()?).arg("tsak").output()?;
        assert_eq!(mistyped.status.code(), Some(2), "{mistyped:?}");
        // A machine that only reads code has no company.
        let commit = "a".repeat(40);
        let came = installed.program()?.with_file_name("came");
        let make = Command::new(installed.program()?)
            .args(["callers", "make", "/nowhere", &commit])
            .arg(&came)
            .output()?;
        let said = String::from_utf8(make.stderr)?;
        assert!(said.contains("/nowhere") && came.exists(), "{said}");
    }
    Ok(())
}

/// A build's program that was copied serves the sample as it does where cargo put it. Break: ask only where it lies; or
/// believe a note that names another build's folder.
#[test]
fn a_copy_of_a_build_s_program_serves_the_sample_by_the_note_of_its_place() -> Outcome {
    let installed = Installed::named("samples")?;
    let note = Settings::made_note(&installed.program()?);

    fs::write(&note, env!("CARGO_BIN_EXE_co"))?;
    let ran = installed.hooks()?;
    assert!(
        ran.status.success(),
        "{}",
        String::from_utf8_lossy(&ran.stderr)
    );

    fs::write(&note, "/another/target/debug/co")?;
    assert!(installed.refusal()?.contains("no settings yet"));
    Ok(())
}

/// `co update` writes the settings its own program lacks, as origin's main holds them, and starts again with them: here
/// it then stops, as the checkout is off main. Asked to try a program alone, it looks for that one. Breaks: refuse the
/// update like any other command; or start it again with `update` alone.
#[test]
fn an_update_writes_the_missing_settings_of_its_own_program() -> Outcome {
    let installed = Installed::open()?;
    let root = installed.0.path().canonicalize()?;
    root.init("aside");
    fs::create_dir_all(root.join("build/rust"))?;
    fs::write(root.join("build/rust/lib.rs"), "one")?;
    fs::write(root.join("build/company.toml"), settings("office"))?;
    root.commit_paths(&["build"], "one");
    root.run(&["update-ref", "refs/remotes/origin/main", "HEAD"]);

    let ran = Command::new(installed.program()?)
        .arg("update")
        .env("HOME", &root)
        .current_dir(&root)
        .output()?;

    let said = String::from_utf8(ran.stderr)?;
    assert!(
        said.contains("the main checkout is on aside, not main"),
        "{said}"
    );
    assert_eq!(fs::read_to_string(installed.file()?)?, settings("office"));

    fs::remove_file(installed.file()?)?;
    let ran = Command::new(installed.program()?)
        .args(["update", "try", "no-program"])
        .env("HOME", &root)
        .current_dir(&root)
        .output()?;
    let said = String::from_utf8(ran.stderr)?;
    assert!(
        said.contains("no-program") && !said.contains("is on aside"),
        "{said}"
    );
    assert_eq!(fs::read_to_string(installed.file()?)?, settings("office"));
    Ok(())
}

/// Break: take a file that does not read for a missing one.
#[test]
fn settings_that_cannot_be_read_are_named() -> Outcome {
    let installed = Installed::open()?;
    fs::create_dir(installed.file()?)?;

    let said = installed.refusal()?;

    let named = format!("co: {} is unreadable: ", installed.file()?.display());
    assert!(said.starts_with(&named), "{said}");
    Ok(())
}

/// Break: take `deny_unknown_fields` from the settings' document.
#[test]
fn a_setting_no_program_knows_is_named() -> Outcome {
    let installed =
        Installed::with(&format!("colour = \"red\"\n{}", settings("office")))?;

    let said = installed.refusal()?;

    let named = format!("co: {} does not read: ", installed.file()?.display());
    assert!(
        said.starts_with(&named) && said.contains("colour"),
        "{said}"
    );
    Ok(())
}

/// The clones that get the public repositories' settings. Break: leave `program` out of a list that lacks it, or put the
/// company's own repository on it.
#[test]
fn co_s_repository_is_public_without_a_word_of_the_settings() -> Outcome {
    let text = settings("office");
    let list = r#"public = ["ada/co"]"#;
    let clones = |text: &str| -> Result<Vec<String>, Box<dyn Error>> {
        let ran = Command::new(Installed::with(text)?.program()?)
            .args(["hook", "clones"])
            .output()?;
        assert!(
            ran.status.success(),
            "{}",
            String::from_utf8_lossy(&ran.stderr)
        );
        let out = String::from_utf8(ran.stdout)?;
        let repos = out
            .lines()
            .skip(2)
            .filter_map(|line| line.strip_prefix("# "));
        Ok(repos.map(str::to_owned).collect())
    };
    assert_eq!(clones(&text)?, ["ada/co"]);
    assert_eq!(clones(&text.replace(list, ""))?, ["ada/co"]);
    assert_eq!(
        clones(&text.replace(list, r#"public = ["ada/page"]"#))?,
        ["ada/page", "ada/co"]
    );
    let own = text.replace("lin/office", "ada/co").replace(list, "");
    assert_eq!(clones(&own)?, [] as [&str; 0]);
    Ok(())
}

/// Break: serve them.
#[test]
fn the_sample_s_settings_are_refused() -> Outcome {
    let installed = Installed::with(&format!("sample = true\n{}", settings("office")))?;

    assert_eq!(
        installed.refusal()?,
        format!(
            "co: {} holds the sample's settings and no company's\n",
            installed.file()?.display()
        )
    );
    Ok(())
}

/// The daemon refuses a program of another build, so each names its own. Break: take the build from anything but the name.
#[test]
fn a_program_names_its_build_to_the_daemon() -> Outcome {
    let installed = Installed::with(&settings("office"))?;
    symlink(Build::compiled().path(), installed.0.path().join("build"))?;
    let store = GitStore::open();
    // Under `/tmp`, so the socket under it fits a socket address.
    let home = short_home();
    let socket = Home::at(home.path()).daemon_socket(&StoreId::of(store.root())?);
    fs::create_dir_all(socket.parent().ok_or("the socket's folder")?)?;
    let listener = UnixListener::bind(&socket)?;
    let mut wait = Command::new(installed.program()?)
        .args(["msg", "wait"])
        .env("CO_STORE", store.root())
        .env("CLAUDE_CODE_HOST_SESSION_ID", "local_waiter")
        .env("HOME", home.path())
        .spawn()?;

    let (stream, _) = listener.accept()?;
    let mut line = String::new();
    BufReader::new(&stream).read_line(&mut line)?;
    wait.kill()?;
    wait.wait()?;

    assert_eq!(
        serde_json::from_str::<Stamp>(&line)?.build.as_deref(),
        Some(BUILD)
    );
    Ok(())
}

/// A company whose `approvals.toml` is empty, and the session of one member there.
struct Unread {
    installed: Installed,
    home: TempDir,
}

impl Unread {
    fn open() -> Result<Unread, Box<dyn Error>> {
        let company = Unread {
            installed: Installed::with(&settings("office"))?,
            home: tempfile::tempdir()?,
        };
        let main = company.installed.0.path();
        main.init("main");
        let build = main.join("build");
        fs::create_dir(&build)?;
        for table in fs::read_dir(Build::compiled().path())? {
            let table = table?;
            if table.path().extension().is_some_and(|end| end == "toml") {
                fs::copy(table.path(), build.join(table.file_name()))?;
            }
        }
        fs::create_dir(main.join("docs"))?;
        fs::copy(
            Build::compiled().path().join(Build::ORG),
            build.join(Build::ORG),
        )?;
        fs::write(build.join("approvals.toml"), "")?;
        let hired = Change::Hired {
            at: "2026-12-22T08:00:00+00:00".parse()?,
            session: "local_developer".to_owned(),
            name: "dry-developer".to_owned(),
            role: "developer".to_owned(),
            harness: "antigravity".to_owned(),
        };
        let staff = company.tasks().join(FOLDER);
        fs::create_dir_all(&staff)?;
        fs::write(staff.join("events.jsonl"), format!("{}\n", hired.line()?))?;
        Ok(company)
    }

    fn tasks(&self) -> PathBuf {
        self.installed.0.path().join(".tasks")
    }

    fn run(&self, args: &[&str]) -> Result<Ran, Box<dyn Error>> {
        let mut co = Command::new(self.installed.program()?);
        co.args(args)
            .env("HOME", self.home.path())
            .env("CLAUDE_CODE_HOST_SESSION_ID", "local_developer")
            .env_remove("CO_STORE")
            .current_dir(self.installed.0.path());
        Ok(Ran::of(&mut co))
    }
}

/// Breaks: look at the release at a summon alone, and a start by hand runs one that no trial has seen; or note the look in the
/// record, which nobody opened here, and the member loses its conversation.
#[test]
fn a_start_by_hand_runs_the_tried_codex_alone_and_leaves_the_record() -> Outcome {
    let company = Unread::open()?;
    let build = company.installed.0.path().join("build");
    let approvals = "approvals.toml";
    fs::copy(
        Build::compiled().path().join(approvals),
        build.join(approvals),
    )?;
    let harness = "[member.dry-developer]\nwork = \"work\"\n\
                   [launcher.adapter.codex]\nexecutable = \"codex\"\nmodel = \"one\"\n";
    fs::write(build.join("harness.toml"), harness)?;
    let staff = company.tasks().join(FOLDER).join("events.jsonl");
    let hired = fs::read_to_string(&staff)?;
    fs::write(&staff, hired.replace("antigravity", "codex"))?;
    let home = company.home.path().canonicalize()?;
    fs::create_dir(home.join("work"))?;
    home.join("codex-code-mode-host").script("#!/bin/sh\n")?;
    home.join("codex").script(
        "#!/bin/sh\ncase \"$*\" in *--version) echo codex-cli 0.178.0 ;; *) echo started ;; esac\n",
    )?;

    let folder = Home::at(company.home.path())
        .launchers()
        .join("dry-developer");
    fs::create_dir_all(&folder)?;
    let kept = LauncherRecord {
        conversation: "thread-1".to_owned(),
        ..LauncherRecord::default()
    };
    kept.save(&folder)?;
    let login = ["harness", "cli", "dry-developer", "--", "login"];

    let other = company.run(&login)?;
    home.join("codex").script(
        "#!/bin/sh\ncase \"$*\" in *--version) echo codex-cli 0.177.4 ;; *) echo started ;; esac\n",
    )?;
    let tried = company.run(&login)?;

    assert_eq!((other.code, other.out.as_str()), (Some(1), ""));
    assert!(other.err.contains("codex-cli 0.178.0"), "{}", other.err);
    assert_eq!((tried.code, tried.out.as_str()), (Some(0), "started\n"));
    assert_eq!(LauncherRecord::read(&folder)?, kept);
    Ok(())
}

/// Breaks: start the CLI by hand without its own home or its variables; without the lock that was laid, as the company's table
/// is gone; or beside a start of its launcher's, and two renew one sign-in.
#[test]
fn a_start_by_hand_has_the_members_home_and_never_runs_beside_another() -> Outcome {
    let company = Unread::open()?;
    let build = company.installed.0.path().join("build");
    let approvals = "approvals.toml";
    fs::copy(
        Build::compiled().path().join(approvals),
        build.join(approvals),
    )?;
    let harness = "[member.dry-developer]\nwork = \"work\"\n\
                   [launcher.adapter.antigravity]\nexecutable = \"agy\"\nmodel = \"one\"\n\
                   [launcher.adapter.antigravity.service]\n\
                   clear = \"unset -m 'SAMPLE_*'\"\nports = 2\nask = \"/probe/read\"\n";
    fs::write(build.join("harness.toml"), harness)?;
    let home = company.home.path().canonicalize()?;
    fs::create_dir(home.join("work"))?;
    home.join("agy")
        .script("#!/bin/sh\necho \"$* in $HOME by $SSH_TTY at $(pwd -P)\"\n")?;
    // The program gets the home as it was given; macOS itself follows a link in it before it asks the lock.
    let launchers = Home::at(company.home.path()).launchers();
    let folder = launchers.join("dry-developer");
    let login = ["harness", "cli", "dry-developer", "--", "login", "--now"];

    let ran = company.run(&login)?;

    let state = folder.join("state");
    let said = format!(
        "login --now in {} by file at {}\n",
        state.display(),
        home.join("work").display()
    );
    assert_eq!((ran.code, ran.out), (Some(0), said), "{}", ran.err);
    // The start lays the clearing file in the CLI's home, as the launcher does before each summon.
    let zshenv = fs::read_to_string(state.join(".zshenv"))?;
    assert_eq!(zshenv, "unset -m 'SAMPLE_*'\n", "the clearing line is laid");
    let lock = "on = true\nwho = { only = [] }\nplaces = []\n[own]\nwho = { only = [\"dry-developer\"] }\n";
    let lock: Lock = toml::from_str(lock)?;
    let parts = LockFolder::of(&Home::at(&home))?;
    parts.lay(&lock)?;
    fs::remove_file(parts.path().join("profile-own.sb"))?;
    fs::remove_file(build.join("shell.toml"))?;
    let unlaid = company.run(&login)?;
    assert_eq!((unlaid.code, unlaid.out.as_str()), (Some(1), ""));
    assert!(unlaid.err.contains("lays the lock"), "{}", unlaid.err);
    parts.lay(&Lock { own: None, ..lock })?;
    let held = FileLock::try_open(&folder.join("program"))?.ok_or("nobody holds it")?;
    let beside = company.run(&login)?;
    drop(held);
    let left = LauncherRecord {
        harness: Pid::own().read().map(|own| own.start()),
        ..LauncherRecord::default()
    };
    left.save(&folder)?;
    for refused in [beside, company.run(&login)?] {
        assert_eq!((refused.code, refused.out.as_str()), (Some(1), ""));
        assert!(refused.err.contains("runs now"), "{}", refused.err);
    }
    Ok(())
}

/// Breaks: lay a lock whose table opens what it does not close, or call such a table right; look at no program, or at the
/// check alone; or read the
/// members' programs where the table opens nothing for them.
#[test]
fn a_table_that_opens_more_than_it_closes_is_wrong() -> Outcome {
    let checkout = Checkout::open()?;
    let root = checkout.0.path();
    let (home, env) = (Home::at(checkout.1.path()), Env::current());
    let wrong = |harness: &str,
                 kept: &str,
                 own: &str|
     -> Result<Vec<String>, Box<dyn Error>> {
        fs::write(root.join("build/harness.toml"), harness)?;
        let table = format!(
            "[lock]\non = true\nwho = {{ only = [] }}\nplaces = []\nkept = [{kept}]\n{own}"
        );
        fs::write(root.join("build/shell.toml"), table)?;
        let found = Found::at(root, &home, &env, &StaffRoll::Unread)?;
        let told = found.wrong().iter().cloned();
        Ok(told.filter(|one| one.contains("[lock.own]")).collect())
    };
    let harness = "[member.ann]\nwork = \"work/ann\"\n\
                   [launcher.adapter.codex]\nexecutable = \"tools/one\"\nmodel = \"one\"\n";
    let own = "[lock.own]\nwho = { only = [] }\nwrites = [\"~/work/{name}\"]\n";
    let (work, tools) = ("\"~/work/ann\"", "\"~/tools\"");
    assert_eq!(wrong(harness, &format!("{work}, {tools}"), own)?, [""; 0]);
    for (kept, fault) in [
        (
            tools,
            "`~/work/ann` of `[lock.own]` lies in no path of `[lock] kept`",
        ),
        (work, "tools/one has to lie in a path of `[lock] kept`"),
    ] {
        let told = wrong(harness, kept, own)?;
        assert!(
            told.iter().any(|one| one.contains(fault)),
            "{kept}: {told:?}"
        );
    }
    assert_eq!(wrong("no table", work, "")?, [""; 0]);

    wrong(harness, work, own)?;
    let installed = Installed::with(&settings("office"))?;
    let laid = installed
        .typed()?
        .args(["settings", "lay", "--lock"])
        .arg(root)
        .env("HOME", home.path())
        .output()?;
    let said = String::from_utf8(laid.stderr)?;
    assert!(
        !laid.status.success() && said.contains("tools/one has to lie in a path"),
        "{said}"
    );
    assert!(!home.path().join(".local/state/co/lock/run").exists());
    Ok(())
}

/// Breaks: load the approvals as the store opens to read; take the load out of `co harness run`.
#[test]
fn approvals_that_do_not_read_stop_a_write_and_a_harness_and_no_read() -> Outcome {
    let company = Unread::open()?;

    let read = company.run(&["harness", "usage"])?;
    assert_eq!(read.code, Some(0), "{}", read.err);
    assert!(read.out.contains("dry-developer"), "{}", read.out);

    for stopped in [
        ["task", "keep-back", "T-0001"].as_slice(),
        &["harness", "run", "dry-developer"],
    ] {
        let ran = company.run(stopped)?;
        assert_eq!(ran.code, Some(1), "{stopped:?}: {}", ran.out);
        assert!(
            ran.err.contains("approvals.toml"),
            "{stopped:?}: {}",
            ran.err
        );
    }
    assert!(!company.tasks().join("T-0001").exists());
    Ok(())
}

/// Breaks: call the folders of a build wrong where the lock keeps the check itself out of its places; say nothing of it; or
/// pass over a table that is wrong itself.
#[test]
fn folders_that_the_lock_keeps_the_check_from_are_told() -> Outcome {
    let home = tempfile::tempdir()?;
    let shut = home.path().join("shut");
    fs::create_dir_all(shut.join("deep"))?;
    fs::create_dir(home.path().join("programs"))?;
    let installed = Installed::with(&settings("office"))?;
    let build = installed.0.path().join("build");
    fs::create_dir(&build)?;
    let lock = "[lock]\non = true\nwho = { only = [\"one\"] }\nplaces = [\"~/shut/deep\"]\nkept = [\"~/programs\"]\n";
    fs::write(build.join("shell.toml"), lock)?;
    fs::write(build.join("compiles.toml"), "starts = [\"~/programs\"]\n")?;
    Origin::git(installed.0.path(), &["init", "--quiet"])?;
    let check = || -> Result<String, Box<dyn Error>> {
        let checked = installed
            .typed()?
            .args(["settings", "check"])
            .arg(installed.0.path())
            .env("HOME", home.path())
            .output()?;
        Ok(String::from_utf8(checked.stdout)?)
    };
    let open = check()?;
    assert!(!open.contains("compiles.toml"), "{open}");
    fs::set_permissions(&shut, fs::Permissions::from_mode(0o000))?;
    let closed = check();
    fs::write(build.join("compiles.toml"), "start = [\"~/programs\"]\n")?;
    let wrong = check();
    fs::set_permissions(&shut, fs::Permissions::from_mode(0o700))?;
    let closed = closed?;
    let wrong = wrong?;
    assert!(wrong.contains("- build/compiles.toml: "), "{wrong}");
    assert!(
        closed.contains(
            "Nothing wrong: the folders of build/compiles.toml are not checked: "
        ) && !closed.contains("- build/compiles.toml"),
        "{closed}"
    );
    Ok(())
}

/// Breaks: say nothing of a kept folder that is gone where somebody looks at the disk or checks the settings; name the
/// first one alone; name one that is there; or call it a fault of the checkout, which another machine reads too.
#[test]
fn a_kept_folder_that_is_gone_is_named() -> Outcome {
    let home = tempfile::tempdir()?;
    fs::create_dir_all(home.path().join("work/ada"))?;
    let installed = Installed::with(&settings("office"))?;
    let checkout = installed.0.path();
    fs::create_dir(checkout.join("build"))?;
    Origin::git(checkout, &["init", "--quiet"])?;
    let said = |keep: &str, args: &[&str]| -> Result<String, Box<dyn Error>> {
        let rules = format!("repos = []\nclones = []\nkeep = [{keep}]\n");
        fs::write(checkout.join("build/disk.toml"), rules)?;
        let ran = installed
            .typed()?
            .args(args)
            .env("HOME", home.path())
            .current_dir(checkout)
            .output()?;
        let errors = String::from_utf8_lossy(&ran.stderr);
        let said = String::from_utf8(ran.stdout)?;
        assert!(!said.is_empty(), "{args:?}: {errors}");
        Ok(said)
    };
    let gone = "the settings keep what is not there, which holds nothing back: work/bob, work/eve\n";
    for (args, before) in [
        (&["disk"][..], "build/disk.toml: "),
        (
            &["settings", "check", "."][..],
            "Nothing wrong: build/disk.toml: ",
        ),
    ] {
        let lost = said("\"work/bob\", \"work/ada\", \"work/eve\"", args)?;
        assert!(lost.contains(&format!("{before}{gone}")), "{lost}");
        let held = said("\"work/ada\"", args)?;
        assert!(!held.contains("the settings keep"), "{held}");
    }
    Ok(())
}

/// Breaks: say nothing of a folder of programs that is gone; name one that is there, or a usual one that no line names; or
/// call it a fault of the checkout.
#[test]
fn a_folder_of_programs_that_is_gone_is_named() -> Outcome {
    let home = tempfile::tempdir()?;
    fs::create_dir_all(home.path().join(".here/bin"))?;
    let installed = Installed::with(&settings("office"))?;
    let checkout = installed.0.path();
    fs::create_dir(checkout.join("build"))?;
    Origin::git(checkout, &["init", "--quiet"])?;
    for (table, told) in [
        ("", 0),
        ("program_folders = [\"~/.here/bin\", \"~/.gone/bin\"]\n", 1),
    ] {
        fs::write(checkout.join("build/shell.toml"), table)?;
        let ran = installed
            .typed()?
            .args(["settings", "check", "."])
            .env("HOME", home.path())
            .current_dir(checkout)
            .output()?;
        let said = String::from_utf8(ran.stdout)?;
        assert!(said.contains("Nothing wrong"), "{said}");
        assert_eq!(
            said.matches("`program_folders` names").count(),
            told,
            "{said}"
        );
        assert_eq!(said.matches(".gone/bin").count(), told, "{said}");
    }
    Ok(())
}

/// Breaks: pass over a folder of programs that the lock does not keep, or only remark on it; or ask for a lock where the
/// settings have none.
#[test]
fn a_folder_of_programs_that_the_lock_does_not_keep_is_a_fault() -> Outcome {
    let home = tempfile::tempdir()?;
    for folder in [".here/bin", ".open/bin"] {
        fs::create_dir_all(home.path().join(folder))?;
    }
    let installed = Installed::with(&settings("office"))?;
    let checkout = installed.0.path();
    fs::create_dir(checkout.join("build"))?;
    Origin::git(checkout, &["init", "--quiet"])?;
    let said = |folder: &str, lock: &str| -> Result<String, Box<dyn Error>> {
        let table = format!("program_folders = [\"~/{folder}\"]\n{lock}");
        fs::write(checkout.join("build/shell.toml"), table)?;
        let ran = installed
            .typed()?
            .args(["settings", "check", "."])
            .env("HOME", home.path())
            .current_dir(checkout)
            .output()?;
        Ok(String::from_utf8([ran.stdout, ran.stderr].concat())?)
    };
    let lock = "[lock]\non = true\nwho = { only = [\"one\"] }\nplaces = []\nkept = [\"~/.here\"]\n";
    // A fault begins with a dash, a remark with `Nothing wrong`.
    let is_fault = |line: &str| {
        line.starts_with("- build/shell.toml: `program_folders` names ")
            && line.ends_with("/.open/bin, which `kept` of `[lock]` does not hold")
    };
    let open = said(".open/bin", lock)?;
    assert_eq!(
        open.lines().filter(|line| is_fault(line)).count(),
        1,
        "{open}"
    );
    for (folder, lock) in [(".here/bin", lock), (".open/bin", "")] {
        let held = said(folder, lock)?;
        assert!(!held.contains("`program_folders` names"), "{held}");
    }
    Ok(())
}

/// Breaks: only tell of a table by which no lock is laid; or look at the home first, and pass over the table where a
/// folder there does not read.
#[test]
fn a_table_by_which_no_lock_is_laid_is_a_fault() -> Outcome {
    let home = tempfile::tempdir()?;
    let state = home.path().join(".local/state/co");
    fs::create_dir_all(&state)?;
    let installed = Installed::with(&settings("office"))?;
    let checkout = installed.0.path();
    fs::create_dir(checkout.join("build"))?;
    Origin::git(checkout, &["init", "--quiet"])?;
    let said = |readers: &str| -> Result<String, Box<dyn Error>> {
        let table = format!(
            "[lock]\non = true\nwho = {{ only = [\"one\"] }}\nplaces = [\"~/shut\"]\nreaders = {{ {readers} }}\n"
        );
        fs::write(checkout.join("build/shell.toml"), table)?;
        let ran = installed
            .typed()?
            .args(["settings", "check", "."])
            .env("HOME", home.path())
            .current_dir(checkout)
            .output()?;
        Ok(String::from_utf8([ran.stdout, ran.stderr].concat())?)
    };
    for (readers, fault) in [
        (
            "open = [], kept = [\"~/.local\"]",
            "- build/shell.toml: `~/.local` of `[lock.readers] kept` holds the lock's own switch",
        ),
        (
            "open = [\"~/work\"]",
            "- build/shell.toml: `~/work` of `[lock.readers] open` ",
        ),
    ] {
        let there = said(readers)?;
        fs::set_permissions(&state, fs::Permissions::from_mode(0o000))?;
        let closed = said(readers);
        fs::set_permissions(&state, fs::Permissions::from_mode(0o700))?;
        for said in [there, closed?] {
            assert!(said.contains(fault), "{said}");
        }
    }
    let sound = said("open = [\"~/shut/word\"], kept = [\"~/work\"]")?;
    assert!(!sound.contains("[lock.readers]"), "{sound}");
    Ok(())
}

/// A lead lays the lock from a command of its own session, which ends by itself. Break: name that one too.
#[test]
fn the_command_that_lays_the_lock_is_not_older_than_it() {
    let process = |pid: i32, own: &str| Proc {
        pid: Pid(pid),
        ppid: Pid(7),
        exe: String::new(),
        argv: vec![format!("source ~/shell-snapshots/a.sh; eval '{own}'")],
        env: None,
        since: 5,
    };
    let seats = [Seat {
        member: "cook".to_owned(),
        claude: Pid(7),
    }];
    let processes = [process(8, "co settings lay --lock"), process(9, "until x")];
    let laid = Timestamp::from_second(5).expect("a moment");
    let lines = Older::of(&seats, &processes, laid, &[Pid(8)]).lines(true);
    let named = "- cook: `until` since 1970-01-01T00:00:05Z";
    assert_eq!(lines.get(1).map(String::as_str), Some(named), "{lines:?}");
}

/// A repository of the sample company, and the main checkout that clones it, as a merge into it finds them.
struct Origin {
    folder: TempDir,
    sample: Checkout,
}

/// How the new commits of main came: otherwise than by the company's own merges for this reason, if any.
struct Came(Option<&'static str>);

impl Comes for Came {
    fn otherwise(&self, commits: &[Sha]) -> Option<String> {
        assert!(!commits.is_empty(), "asked of the new ones alone");
        self.0.map(str::to_owned)
    }
}

impl Origin {
    /// The sample's files, committed.
    fn open() -> Result<Origin, Box<dyn Error>> {
        let sample = Checkout::open()?;
        let origin = sample.0.path();
        Origin::git(origin, &["init", "--quiet", "--initial-branch=main"])?;
        Origin::git(origin, &["add", "--all"])?;
        Origin::git(origin, &["commit", "--quiet", "--message", "the sample"])?;
        let folder = tempfile::tempdir()?;
        let cloned = Command::new("git")
            .args(["clone", "--quiet"])
            .arg(origin)
            .arg(folder.path().join("main"))
            .status()?;
        assert!(cloned.success());
        Ok(Origin { folder, sample })
    }

    /// Runs git with `words` in `folder`.
    fn git(folder: &Path, words: &[&str]) -> Result<String, Box<dyn Error>> {
        let ran = Command::new("git")
            .args([
                "-c",
                "user.name=Lin",
                "-c",
                "user.email=lin@example.com",
                "-C",
            ])
            .arg(folder)
            .args(words)
            .output()?;
        assert!(
            ran.status.success(),
            "{}",
            String::from_utf8_lossy(&ran.stderr)
        );
        Ok(String::from_utf8(ran.stdout)?.trim().to_owned())
    }

    /// A commit on top of `from` whose `file` begins with `text`, `main` moving to it where `from` is main: its sha.
    fn commit(
        &self,
        from: &str,
        file: &str,
        text: &str,
    ) -> Result<String, Box<dyn Error>> {
        self.written(from, file, |was| format!("{text}{was}"))
    }

    /// The same, with `write` giving the whole new file from what it was.
    fn written(
        &self,
        from: &str,
        file: &str,
        write: impl FnOnce(&str) -> String,
    ) -> Result<String, Box<dyn Error>> {
        let origin = self.sample.0.path();
        if from != "main" {
            Origin::git(origin, &["checkout", "--quiet", "--detach", from])?;
        }
        let path = origin.join(file);
        let was = fs::read_to_string(&path).unwrap_or_default();
        path.parent().map_or(Ok(()), fs::create_dir_all)?;
        fs::write(&path, write(&was))?;
        Origin::git(origin, &["add", "--", file])?;
        Origin::git(origin, &["commit", "--quiet", "--message", file])?;
        let sha = Origin::git(origin, &["rev-parse", "HEAD"])?;
        Origin::git(origin, &["checkout", "--quiet", "main"])?;
        Ok(sha)
    }

    /// The checks of the requests into it.
    fn checks(&self) -> KeptChecks {
        KeptChecks {
            repository: "your-login/your-company".to_owned(),
            checkout: self.folder.path().join("main"),
            home: Home::at(self.sample.1.path()),
            staff: Arc::new(StaffRoll::Unread),
            kept: Mutex::default(),
        }
    }

    /// Has the main checkout follow main: where it stands then.
    fn follows(&self) -> Result<Followed, Box<dyn Error>> {
        self.follows_as(Came(None))
    }

    /// The same, where the new commits came as `comes` says.
    fn follows_as(&self, comes: Came) -> Result<Followed, Box<dyn Error>> {
        let folder = self.folder.path().join("main");
        let checkout = MainCheckout {
            repository: "your-login/your-company".to_owned(),
            folder: folder.clone(),
            home: Home::at(self.sample.1.path()),
            comes,
            versions: self.folder.path().join("versions"),
            staff: Arc::new(StaffRoll::Unread),
        };
        let before = Origin::git(&folder, &["rev-parse", "HEAD"])?;
        let followed = checkout.follow()?;
        let after = Origin::git(&folder, &["rev-parse", "HEAD"])?;
        let main = Origin::git(self.sample.0.path(), &["rev-parse", "main"])?;
        let stands = if followed == Followed::AtMain {
            main
        } else {
            before
        };
        assert_eq!(after, stands, "{followed:?}");
        Ok(followed)
    }

    /// What the check of the main checkout says of merging `sha` into main through the pull request `pr`: what it
    /// tells where the merge passes, else its faults or why it refused.
    fn lets(&self, pr: &str, sha: &str) -> Result<Result<Files, String>, Box<dyn Error>> {
        self.lets_by(pr, sha, &StaffRoll::Unread)
    }

    /// The same, with the members of `staff`.
    fn lets_by(
        &self,
        pr: &str,
        sha: &str,
        staff: &dyn RollCall,
    ) -> Result<Result<Files, String>, Box<dyn Error>> {
        let checkout = self.folder.path().join("main");
        let check = HeadCheck {
            repository: "your-login/your-company",
            checkout: &checkout,
            home: &Home::at(self.sample.1.path()),
            env: &Env::current(),
            staff,
        };
        let request = MergeRequest {
            pr: pr.parse()?,
            sha: sha.parse()?,
            unnamed: None,
            read: None,
            decision: None,
            reverts: None,
        };
        Ok(match check.lets(&request) {
            Ok(Files::Faulty(faults)) => Err(faults),
            Ok(lets) => Ok(lets),
            Err(why) => Err(why.to_string()),
        })
    }
}

/// The company's pull request that a test asks to merge.
const COMPANY: &str = "https://github.com/your-login/your-company/pull/5";
/// A brief line naming a command co doesn't have, and the fault the check tells of it.
const STALE: (&str, &str) = (
    "Read `co msg sned <id>`.\n",
    "build/templates/brief/developer.md:1: `msg sned <id>`: co msg has no command sned",
);

/// A merge into the company's repository checks the tree it makes with a freshly fetched main: a head from before a
/// mend of main merges, one that conflicts with main does not, and one into another repository is not checked; each pass
/// says so. Breaks: let `HeadCheck::lets` pass every request; check the head's own tree in place of the merge's; tell
/// nothing of a pass; or fail on a conflict, which `co self-merge try` then keeps no word of.
#[test]
fn a_merge_into_the_company_checks_what_it_makes() -> Outcome {
    let origin = Origin::open()?;
    let brief = "build/templates/brief/developer.md";
    let passes = |told: Result<Files, String>| matches!(told, Ok(Files::Clean(told)) if told.starts_with("`co settings check` passes at the merge with main "));
    let main = Origin::git(origin.sample.0.path(), &["rev-parse", "main"])?;
    assert!(passes(origin.lets(COMPANY, &main)?));

    let stale = origin.commit("main~0", brief, STALE.0)?;
    let refused = origin
        .lets(COMPANY, &stale)?
        .expect_err("a stale command stops the merge");
    assert!(refused.contains(STALE.1), "{refused}");
    assert_eq!(
        origin.lets("https://github.com/lin/other/pull/2", &stale)?,
        Ok(Files::Elsewhere)
    );

    let faulty = origin.commit("main", brief, STALE.0)?;
    let behind = origin.commit(&faulty, "docs/org.md", "A line.\n")?;
    let mended =
        fs::read_to_string(origin.sample.0.path().join(brief))?.replacen(STALE.0, "", 1);
    fs::write(origin.sample.0.path().join(brief), mended)?;
    Origin::git(
        origin.sample.0.path(),
        &["commit", "--quiet", "--all", "--message", "mended"],
    )?;
    assert!(passes(origin.lets(COMPANY, &behind)?));

    let theirs = origin.commit("main", "docs/org.md", "Main's line.\n")?;
    let ours =
        origin.commit(&format!("{theirs}~1"), "docs/org.md", "The head's line.\n")?;
    let told = origin.lets(COMPANY, &ours)?;
    assert!(
        matches!(&told, Ok(Files::Conflicts(why)) if why.contains("conflicts with main") && why.contains("docs/org.md")),
        "{told:?}"
    );
    Ok(())
}

/// The check runs once for a head and main: the company's repository is out of reach at the second ask. Breaks, in
/// `KeptChecks::at_merge()`: keep nothing; check a request that changes no file the check reads; keep what was found when
/// main moved; or keep what is said of a version's request, whose trial may still pass.
#[test]
fn what_the_check_finds_at_a_merge_is_kept_while_the_commits_stand() -> Outcome {
    let origin = Origin::open()?;
    let sample = origin.sample.0.path();
    let brief = "build/templates/brief/developer.md";
    let checks = origin.checks();
    let stale: Sha = origin.commit("main~0", brief, STALE.0)?.parse()?;
    let asked = |pr: &str, sha: &Sha, path: &str| {
        checks.at_merge(
            &pr.parse().expect("a request"),
            Some((sha, &[path.to_owned()])),
        )
    };
    let away = sample.with_extension("away");
    let unreachable =
        |ask: &dyn Fn() -> Result<Option<String>, Refusal>| -> Result<_, Box<dyn Error>> {
            fs::rename(sample, &away)?;
            let told = ask();
            fs::rename(&away, sample)?;
            Ok(told)
        };

    assert_eq!(asked(COMPANY, &stale, "mods/board.tsx")?, None);
    assert_eq!(
        asked("https://github.com/lin/other/pull/2", &stale, brief)?,
        None
    );
    unreachable(&|| asked(COMPANY, &stale, brief))?.expect_err("nothing is kept yet");
    let found = asked(COMPANY, &stale, brief)?.ok_or("a file that the check reads")?;
    assert!(
        found.contains(STALE.1) && found.contains(stale.as_str()),
        "{found}"
    );
    assert_eq!(
        unreachable(&|| asked(COMPANY, &stale, brief))??,
        Some(found)
    );

    origin.commit("main", brief, STALE.0)?;
    Origin::git(&checks.checkout, &["fetch", "--quiet", "origin"])?;
    unreachable(&|| asked(COMPANY, &stale, brief))?.expect_err("main moved");

    let pin = "build/co/Cargo.toml";
    asked(COMPANY, &stale, pin)?.ok_or("a version's request")?;
    unreachable(&|| asked(COMPANY, &stale, pin))?.expect_err("its trial may pass");
    Ok(())
}

/// The check of one request waits for no other's. Break: hold one lock during each check.
#[test]
fn a_check_waits_for_no_other_request_s() -> Outcome {
    let origin = Origin::open()?;
    let brief = "build/templates/brief/developer.md";
    let checks = origin.checks();
    let [first, second] =
        ["one\n", "two\n"].map(|text| origin.commit("main~0", brief, text));
    let (first, second): (Sha, Sha) = (first?.parse()?, second?.parse()?);
    let paths = [brief.to_owned()];
    let folder = origin.folder.path();
    let (gate, begun, serves) = (
        folder.join("gate"),
        folder.join("begun"),
        folder.join("serves"),
    );
    assert!(Command::new("mkfifo").arg(&gate).status()?.success());
    // The first fetch stands until the gate has been opened and closed; each later one goes through.
    let script = format!(
        "#!/bin/sh\nmkdir '{}' 2>/dev/null && cat '{}' >&2\nexec git-upload-pack \"$@\"\n",
        begun.display(),
        gate.display()
    );
    fs::write(&serves, script)?;
    fs::set_permissions(&serves, fs::Permissions::from_mode(0o755))?;
    let serves = serves.to_str().ok_or("a path in UTF-8")?;
    Origin::git(
        &checks.checkout,
        &["config", "remote.origin.uploadpack", serves],
    )?;

    let other = "https://github.com/your-login/your-company/pull/6".parse()?;
    let (tell, told) = mpsc::channel();
    let (held, told) = thread::scope(|scope| -> Result<_, Box<dyn Error>> {
        let held = scope.spawn(|| {
            checks.at_merge(&COMPANY.parse().expect("a request"), Some((&first, &paths)))
        });
        let gate = fs::File::options().write(true).open(&gate)?;
        scope.spawn(|| tell.send(checks.at_merge(&other, Some((&second, &paths)))));
        let told = told.recv_timeout(Duration::from_secs(30));
        drop(gate);
        Ok((held.join().expect("the first check"), told))
    })?;
    let told = told??.ok_or("the other's")?;
    assert!(told.contains(second.as_str()), "{told}");
    let told = held?.ok_or("the first's")?;
    assert!(told.contains(first.as_str()), "{told}");
    Ok(())
}

/// A head whose files are not read yet is told in the company's repository alone. Break: tell nothing.
#[test]
fn a_head_whose_files_are_not_read_is_told() -> Outcome {
    let origin = Origin::open()?;
    let checks = origin.checks();
    let told = checks.at_merge(&COMPANY.parse()?, None)?.ok_or("words")?;
    assert!(told.ends_with("are not read yet"), "{told}");
    assert_eq!(
        checks.at_merge(&"https://github.com/lin/other/pull/2".parse()?, None)?,
        None
    );
    Ok(())
}

/// A daemon whose check of a merge takes longer than its caller waits.
struct Busy;

impl Daemon for Busy {
    fn ask_line(
        &self,
        _: &str,
        _: &RawValue,
        deadline: Duration,
    ) -> Result<Box<RawValue>, Unanswered> {
        Err(Unanswered::Late(deadline))
    }
}

/// A check that did not end in time is told, so that nobody takes silence for "nothing found". Break: print nothing.
#[test]
fn a_check_that_takes_too_long_is_told() {
    let told = KeptChecks::told_by(&Busy, &COMPANY.parse().expect("a request"));
    let words = format!(
        "`co settings check` at the merge of {COMPANY} did not end within 10s: ask again"
    );
    assert_eq!(told, Some(words));
}

/// A fault that main has stops no merge and is told, wherever its file is laid; one the merge adds stops it. Breaks:
/// refuse every fault of the merge; or compare faults with the folder they name.
#[test]
fn a_fault_of_main_stops_no_merge() -> Outcome {
    let origin = Origin::open()?;
    let brief = "build/templates/brief/developer.md";
    origin.commit("main", brief, STALE.0)?;
    origin.commit("main", "build/company.toml", "= a line toml doesn't read\n")?;
    let clean = origin.commit("main~0", "docs/org.md", "A line.\n")?;
    let told = origin
        .lets(COMPANY, &clean)?
        .map_err(|why| format!("refused: {why}"))?;
    assert!(matches!(told, Files::Pass(told) if told.contains(STALE.1)));

    let added = origin.commit(
        "main~0",
        "build/templates/card/stop.md",
        "Then `co order --al`.\n",
    )?;
    let refused = origin
        .lets(COMPANY, &added)?
        .expect_err("a new fault stops the merge");
    assert!(refused.contains("co order has no option --al"), "{refused}");
    let had = refused
        .split_once("Main has these already, which stop no merge:")
        .map(|(_, had)| had);
    assert!(had.is_some_and(|had| had.contains(STALE.1)), "{refused}");
    Ok(())
}

/// A version of co may lay another text than the program that runs here, and its request brings it: it passes as the very
/// commit that the version's trial on this machine passed. Breaks: let a text pass by what the pin names alone; take the
/// record of another commit; or let a text pass that the trial did not lay.
#[test]
fn a_version_s_request_brings_the_text_that_it_lays() -> Outcome {
    let origin = Origin::open()?;
    let hook = "build/git-hooks/company/pre-push";
    let stops = |told: Result<Files, String>| matches!(told, Err(why) if why.contains(&format!("{hook}: it is not the text co lays")));
    let alone = origin.commit("main~0", hook, "# another text\n")?;
    assert!(
        stops(origin.lets(COMPANY, &alone)?),
        "nobody lays that text"
    );

    let rev = "f".repeat(40);
    let pin = format!(
        "[dependencies]\nco-cli = {{ git = \"https://github.com/{PROGRAM_REPOSITORY}\", rev = \"{rev}\" }}\n"
    );
    let version = origin.commit(&alone, "build/co/Cargo.toml", &pin)?;
    assert!(stops(origin.lets(COMPANY, &version)?), "no trial laid it");

    let home = Home::at(origin.sample.1.path());
    let own = home.work().join("co-update/versions").join(&rev);
    fs::create_dir_all(&own)?;
    let tried = |head: &str, laid: &str| {
        let record =
            format!("{{\"head\":\"{head}\",\"back\":false,\"laid\":[\"{laid}\"]}}");
        fs::write(own.join("tried.json"), record)
    };
    tried(&alone, hook)?;
    assert!(
        stops(origin.lets(COMPANY, &version)?),
        "the trial was of another commit"
    );
    tried(&version, "bin/co")?;
    assert!(
        stops(origin.lets(COMPANY, &version)?),
        "the trial laid another file"
    );
    tried(&version, hook)?;
    let told = origin.lets(COMPANY, &version)?;
    assert!(
        matches!(&told, Ok(Files::Pass(told)) if told.contains(hook)),
        "{told:?}"
    );
    // A way back may take a file away with it.
    tried(&version, &format!("{hook}\",\"docs/gone.md"))?;
    let told = origin.lets(COMPANY, &version)?;
    assert!(matches!(&told, Ok(Files::Pass(_))), "{told:?}");
    Ok(())
}

/// A key that this program does not know stops the merge that brings it, by the key and the program's version: once merged
/// it would stop every command. Breaks: compare the merge's faults with nothing; or name no version, and nobody knows
/// what the request waits for; or name main's commit, and its author hears of the same fault each time main moves.
#[test]
fn a_key_of_a_later_version_stops_its_merge_and_names_the_version_that_runs() -> Outcome {
    let origin = Origin::open()?;
    let later = origin.commit(
        "main~0",
        "build/company.toml",
        "\nof_a_later_version = true\n",
    )?;
    let refused = origin
        .lets(COMPANY, &later)?
        .expect_err("a key nobody reads stops the merge");
    assert!(refused.contains("of_a_later_version"), "{refused}");
    let runs = format!("of {}, which runs here", Provenance::here());
    assert!(refused.contains(&runs), "{refused}");
    Origin::git(
        origin.sample.0.path(),
        &[
            "commit",
            "--quiet",
            "--allow-empty",
            "--message",
            "main moves",
        ],
    )?;
    let again = origin.lets(COMPANY, &later)?.expect_err("it still does");
    assert_eq!(again, refused, "the same fault is told once");
    Ok(())
}

/// Every file of the merge is laid, whatever its `.gitattributes` asks of an archive, and a link as a file that leads
/// nowhere. Breaks: lay the tree by `git archive`; or lay links as links.
#[test]
fn a_head_hides_no_file_from_the_check() -> Outcome {
    let origin = Origin::open()?;
    let stale = origin.commit("main~0", "docs/stale.md", STALE.0)?;
    let hidden =
        origin.commit(&stale, ".gitattributes", "docs/stale.md export-ignore\n")?;
    let refused = origin
        .lets(COMPANY, &hidden)?
        .expect_err("a file kept from an archive is checked");
    assert!(
        refused.contains("docs/stale.md:1: `msg sned <id>`"),
        "{refused}"
    );

    let sample = origin.sample.0.path();
    Origin::git(sample, &["checkout", "--quiet", "--detach", "main"])?;
    fs::remove_file(sample.join("build/roles.toml"))?;
    symlink(
        origin.folder.path().join("main/build/roles.toml"),
        sample.join("build/roles.toml"),
    )?;
    Origin::git(
        sample,
        &["commit", "--quiet", "--all", "--message", "a link"],
    )?;
    let linked = Origin::git(sample, &["rev-parse", "HEAD"])?;
    Origin::git(sample, &["checkout", "--quiet", "main"])?;
    let refused = origin
        .lets(COMPANY, &linked)?
        .expect_err("a link leads to no file");
    assert!(refused.contains("roles.toml"), "{refused}");
    Ok(())
}

/// Breaks: move it past a file changed by hand, a version under way, a merge that says not yet, or a fault that it has not;
/// tell one fault in other words after each merge.
#[test]
fn the_main_checkout_follows_main_unless_something_holds_it_back() -> Outcome {
    let origin = Origin::open()?;
    let main = origin.folder.path().join("main");
    assert_eq!(origin.follows()?, Followed::AtMain, "nothing merged");
    origin.commit("main", "docs/org.md", "A line.\n")?;

    let by_hand = main.join("agents/CORE.md");
    let was = fs::read_to_string(&by_hand)?;
    fs::write(&by_hand, format!("{was}By hand.\n"))?;
    let Followed::Held(why) = origin.follows()? else {
        return Err("a file changed by hand".into());
    };
    assert!(why.contains("by hand:\nagents/CORE.md"), "{why}");
    fs::write(&by_hand, was)?;

    let versions = origin.folder.path().join("versions");
    fs::create_dir_all(&versions)?;
    fs::write(versions.join("under-way"), "next")?;
    let version = FileLock::try_open(&versions.join("lock"))?.ok_or("the lock")?;
    let Followed::Waits(why) = origin.follows()? else {
        return Err("a version under way".into());
    };
    assert!(why.contains("`co version next` is under way"), "{why}");
    drop(version);
    let came = "- by hand";
    let Followed::Held(why) = origin.follows_as(Came(Some(came)))? else {
        return Err("a commit that no merge brought".into());
    };
    assert!(why.contains(came), "{why}");
    fs::write(main.join("unknown.txt"), "Git does not know it.")?;
    assert_eq!(origin.follows()?, Followed::AtMain);

    let at = origin.sample.0.path();
    let words = [
        "commit",
        "--quiet",
        "--allow-empty",
        "--message",
        "A key goes\n\nNot yet: after the restart.",
    ];
    Origin::git(at, &words)?;
    let Followed::Held(why) = origin.follows()? else {
        return Err("a merge that says not yet".into());
    };
    assert!(why.contains("A key goes"), "{why}");
    Origin::git(&main, &["merge", "--quiet", "--ff-only", "origin/main"])?;

    origin.commit("main", "build/templates/brief/developer.md", STALE.0)?;
    let Followed::Held(why) = origin.follows()? else {
        return Err("a fault of the settings".into());
    };
    assert!(why.contains(STALE.1), "{why}");
    origin.commit("main", "docs/org.md", "A line beside it.\n")?;
    assert_eq!(
        origin.follows()?,
        Followed::Held(why),
        "one fault, whatever merged since"
    );
    let mended = fs::read_to_string(at.join("build/templates/brief/developer.md"))?
        .replacen(STALE.0, "", 1);
    fs::write(at.join("build/templates/brief/developer.md"), mended)?;
    Origin::git(at, &["commit", "--quiet", "--all", "--message", "mended"])?;
    assert_eq!(origin.follows()?, Followed::AtMain, "its mend merged");

    Origin::git(&main, &["switch", "--quiet", "--create", "work"])?;
    origin.commit("main", "docs/org.md", "Another line.\n")?;
    let Followed::Held(why) = origin.follows()? else {
        return Err("another branch".into());
    };
    assert!(why.contains("not on main"), "{why}");
    Ok(())
}

/// Breaks: ask no entry for a switch that is off, a list that names nobody among them, or for a `mode` that its file leaves
/// out; take the lints for silent where their file says nothing; ask one of a company without the file; leave an entry
/// whose switch is on; or refuse one whose switch is gone.
#[test]
fn a_switch_that_is_off_has_its_entry() -> Outcome {
    let checkout = Checkout::open()?;
    let build = checkout.0.path().join("build");
    let (home, env) = (Home::at(checkout.1.path()), Env::current());
    let faults = || -> Result<Vec<String>, Box<dyn Error>> {
        let found = Found::at(checkout.0.path(), &home, &env, &StaffRoll::Unread)?;
        let faults = found.wrong().iter();
        let faults = faults.filter(|fault| fault.starts_with("build/unreleased.toml"));
        Ok(faults.cloned().collect())
    };
    assert_eq!(faults()?, Vec::<String>::new());

    let shell = build.join("shell.toml");
    fs::write(&shell, "")?;
    let lints = build.join("lints.toml");
    fs::write(&lints, "asked = false\n")?;
    let entries = build.join("unreleased.toml");
    fs::write(&entries, "")?;
    fs::write(build.join("disk.toml"), "repos = []\nclones = []\n")?;
    let second_look = build.join("second-look.toml");
    fs::write(&second_look, "enforce_reviews = true\n")?;
    let missing = faults()?;
    let off = [
        "`by_itself` of disk.toml",
        "`finished` of disk.toml",
        "`only_way` of memory.toml",
        "`describes` of memory.toml",
        "`looks.clean` of memory.toml",
        "`looks.situations` of memory.toml",
        "`looks.sentences` of memory.toml",
        "`looks.reader` of memory.toml",
        "`looks.writer` of memory.toml",
        "`row_end.asks` of memory.toml",
        "`row_end.drafts` of memory.toml",
        "`only_read_by` of second-look.toml",
        "`asks_split` of routing.toml",
        "`asks_steps` of routing.toml",
        "`asks_word` of routing.toml",
        "`next_piece` of routing.toml",
        "`news` of routing.toml",
        "`named_rows_free` of routing.toml",
        "`reviewers_called` of routing.toml",
        "`gate.merge.self` of approvals.toml",
        "`next` of version.toml",
        "`follow` of version.toml",
        "`asked` of lints.toml",
        "`lock.on` of shell.toml",
        "`programs_need_gb` of lanes.toml",
        "`silent` of lanes.toml",
        "`long_run` of triggers.toml",
    ];
    for switch in off {
        let named = missing.iter().filter(|fault| fault.contains(switch));
        assert_eq!(named.count(), 1, "{switch}: {missing:?}");
    }
    assert_eq!(missing.len(), off.len(), "{missing:?}");

    let entry = |file: &str, key: &str| {
        format!(
            "[[feature]]\nname = \"{key}\"\ndoes = \"a\"\nwhy = \"b\"\nneeds = \"c\"\nby = \"d\"\n\
             switch = {{ file = \"{file}\", key = \"{key}\" }}\n"
        )
    };
    let all = [
        ("disk.toml", "by_itself"),
        ("disk.toml", "finished"),
        ("memory.toml", "only_way"),
        ("memory.toml", "describes"),
        ("memory.toml", "looks.clean"),
        ("memory.toml", "looks.situations"),
        ("memory.toml", "looks.sentences"),
        ("memory.toml", "looks.reader"),
        ("memory.toml", "looks.writer"),
        ("memory.toml", "row_end.asks"),
        ("memory.toml", "row_end.drafts"),
        ("lanes.toml", "programs_need_gb"),
        ("lanes.toml", "silent"),
        ("triggers.toml", "long_run"),
        ("second-look.toml", "only_read_by"),
        ("routing.toml", "asks_split"),
        ("routing.toml", "asks_steps"),
        ("routing.toml", "asks_word"),
        ("routing.toml", "next_piece"),
        ("routing.toml", "news"),
        ("routing.toml", "named_rows_free"),
        ("routing.toml", "reviewers_called"),
        ("approvals.toml", "gate.merge.self"),
        ("version.toml", "next"),
        ("version.toml", "follow"),
        ("lints.toml", "asked"),
        ("shell.toml", "lock.on"),
    ];
    let all = all.map(|(file, key)| entry(file, key)).concat();
    // The version before asks for the entry of a switch that this one no longer has.
    fs::write(&entries, format!("{all}{}", entry("disk.toml", "gone")))?;
    assert_eq!(faults()?, Vec::<String>::new());
    let found = Found::at(checkout.0.path(), &home, &env, &StaffRoll::Unread)?;
    let gone = "Nothing wrong: build/unreleased.toml: gone: disk.toml has no switch `gone`: take its entry out once this version serves";
    assert!(found.to_string().contains(gone), "{found}");
    fs::write(&entries, all)?;
    assert_eq!(faults()?, Vec::<String>::new());
    let lock = "[lock]\non = true\nwho = { only = [\"one\"] }\nplaces = []\n";
    fs::write(&shell, lock)?;
    assert_eq!(
        faults()?,
        [
            "build/unreleased.toml: lock.on is on, by `lock.on` of shell.toml: take its entry out"
        ]
    );
    fs::write(&shell, "")?;
    // The lints ask where the file says nothing of it, and one of them starts as off.
    fs::write(&lints, "")?;
    assert_eq!(
        faults()?,
        [
            "build/unreleased.toml: asked is on, by `asked` of lints.toml: take its entry out",
            "build/unreleased.toml: `lint.program-start.mode` of lints.toml is off, and no entry says why, what it needs and who turns it on"
        ]
    );
    fs::write(&lints, "asked = false\n")?;
    let outside = build.join("outside.toml");
    let sample = Build::compiled().text("outside.toml")?;
    fs::write(&outside, sample.replace("mode = \"off\"\n", ""))?;
    assert_eq!(
        faults()?,
        [
            "build/unreleased.toml: `mode` of outside.toml is off, and no entry says why, what it needs and who turns it on"
        ]
    );
    fs::remove_file(&outside)?;
    fs::remove_file(&entries)?;
    assert_eq!(faults()?, Vec::<String>::new());
    Ok(())
}

/// A member that `limits.toml` or a `[[limits]]` line names and the staff lacks is told, never a fault; one who left is
/// told in `limits.toml` alone, and without a staff nothing is asked. Breaks: refuse such a name, tell none, or take one who
/// left for unknown.
#[test]
fn a_member_the_settings_name_is_one_of_the_staff() -> Outcome {
    let checkout = Checkout::open()?;
    let root = checkout.0.path();
    let limits = root.join("build/limits.toml");
    let text = fs::read_to_string(&limits)?;
    fs::write(
        &limits,
        format!(
            "{text}\n[[limit]]\nmember = \"dev-9\"\nnever = \"reviews\"\nreason = \"r\"\n"
        ),
    )?;
    let (home, env) = (Home::at(checkout.1.path()), Env::current());
    let names = |names: &[&str]| names.iter().map(|name| (*name).to_owned()).collect();
    let found = |now: &[&str], left: &[&str]| {
        let staff = StaffRoll::Known {
            now: names(now),
            left: names(left),
        };
        Found::at(root, &home, &env, &staff)
    };
    let members = |found: &Found| -> Vec<String> {
        let faults = found.wrong().iter().filter(|fault| fault.contains("staff"));
        faults.cloned().collect()
    };

    let known = found(&["dev-1", "dev-9"], &[])?;
    assert_eq!(members(&known), Vec::<String>::new());
    assert!(!known.to_string().contains("of the staff"), "{known}");
    let unknown = found(&[], &[])?;
    assert_eq!(
        members(&unknown),
        Vec::<String>::new(),
        "a name the staff lacks refuses nothing"
    );
    for told in [
        "build/limits.toml: dev-9 is no member of the staff",
        "build/expected.toml: [[limits]] names dev-1, no member of the staff",
    ] {
        assert!(unknown.to_string().contains(told), "{unknown}");
    }
    let left = found(&[], &["dev-1", "dev-9"])?;
    assert_eq!(members(&left), Vec::<String>::new());
    assert!(
        !left.to_string().contains("no member of the staff"),
        "{left}"
    );
    assert!(
        left.to_string()
            .contains("build/limits.toml: dev-9 has left the staff"),
        "{left}"
    );
    let unread = Found::at(root, &home, &env, &StaffRoll::Unread)?;
    assert_eq!(members(&unread), Vec::<String>::new());
    assert!(
        unread
            .to_string()
            .contains("are not asked: no company's staff is here"),
        "{unread}"
    );
    Ok(())
}

/// A file that `routing.toml` names and its repository no longer has is told and refuses nothing. Breaks: tell none; or tell a
/// path with a `*`, a file that is there, or one of a repository without a copy; or pass that repository over
/// without a word.
#[test]
fn a_review_path_without_its_file_is_told() -> Outcome {
    let checkout = Checkout::open()?;
    let (root, copies) = (checkout.0.path(), checkout.1.path().join("names"));
    let routing = root.join("build/routing.toml");
    let kinds = "[review.importance]\n";
    let rules = r#"security = [["developer"]]

[[review.path]]
repo = "lin/tool"
globs = ["src/kept.rs", "src/moved.rs", "src/gone/**"]
importance = "security"

[[review.path]]
repo = "lin/unseen"
globs = ["src/any.rs"]
importance = "security"
"#;
    let text = fs::read_to_string(&routing)?;
    fs::write(
        &routing,
        text.replacen(kinds, &format!("{kinds}{rules}"), 1),
    )?;
    let tool = Mirrors::git_dir(&copies, &"lin/tool".parse()?);
    fs::create_dir_all(&tool)?;
    let from = checkout.1.path().join("tool");
    fs::create_dir_all(from.join("src"))?;
    fs::write(from.join("src/kept.rs"), "")?;
    git(&from, &["init", "-q"]);
    git(&from, &["add", "."]);
    git(&from, &["commit", "-q", "-m", "a file"]);
    git(&tool, &["init", "-q", "--bare"]);
    let into = format!("HEAD:{}", Mirror::NEWEST);
    git(&from, &["push", "-q", &tool.display().to_string(), &into]);

    let home = Home::at(checkout.1.path());
    let mut found = Found::at(root, &home, &Env::current(), &StaffRoll::Unread)?;
    let (wrong, before) = (found.wrong().to_vec(), found.to_string());
    found.paths(&copies);
    let told = "Nothing wrong: build/routing.toml: src/moved.rs is no file on the main of lin/tool, so nobody is asked to review it\n\
                Nothing wrong: build/routing.toml: the paths of lin/unseen are not looked at: the daemon has no copy of it\n";
    assert_eq!(found.to_string(), format!("{before}{told}"));
    assert_eq!(found.wrong(), wrong, "none of it is wrong");
    Ok(())
}

/// Each word of the lock is a role or a member. Breaks: take any word, so one spelled wrong locks a member who stands
/// outside; know members alone, so a role is refused; or refuse one who left, so a member's leaving breaks main.
#[test]
fn a_word_of_the_lock_is_a_role_or_a_member() -> Outcome {
    let checkout = Checkout::open()?;
    let root = checkout.0.path();
    let (home, env) = (Home::at(checkout.1.path()), Env::current());
    let staff = StaffRoll::Known {
        now: ["dev-1".to_owned()].into(),
        left: ["dev-2".to_owned()].into(),
    };
    for list in ["only", "all-but"] {
        let words = r#"["manager", "developer", "dev-1", "dev-2", "develper"]"#;
        let table =
            format!("[lock]\non = false\nwho = {{ {list} = {words} }}\nplaces = []\n");
        fs::write(root.join("build/shell.toml"), table)?;
        let found = Found::at(root, &home, &env, &staff)?;
        let lock = |fault: &&String| fault.contains("[lock]");
        assert_eq!(
            found.wrong().iter().filter(lock).collect::<Vec<_>>(),
            [
                "build/shell.toml: [lock] names develper, neither a role nor a member of the staff"
            ],
            "{list}"
        );
        let left = "build/shell.toml: [lock] names dev-2, who has left the staff";
        assert!(found.to_string().contains(left), "{found}");
        let unread = Found::at(root, &home, &env, &StaffRoll::Unread)?;
        assert_eq!(unread.wrong().iter().find(lock), None, "{list}");
    }
    Ok(())
}

/// A CLI that serves on this machine whose `service` table is missing or empty is named, since it parses but does
/// not start; so is a CLI that serves nowhere and has the table. Breaks: pass over either, or name a serving one that has it.
#[test]
fn a_cli_that_its_service_table_keeps_from_starting_is_told() -> Outcome {
    let checkout = Checkout::open()?;
    let root = checkout.0.path();
    let (home, env) = (Home::at(checkout.1.path()), Env::current());
    let harness = root.join("build/harness.toml");
    let base = "[member.neon-1]\nwork = \"work/neon-1\"\n\n\
                [launcher.adapter.antigravity]\nexecutable = \"agy\"\nmodel = \"one\"\n";
    let service = |fault: &&String| fault.contains("antigravity.service");

    fs::write(&harness, base)?;
    let found = Found::at(root, &home, &env, &StaffRoll::Unread)?;
    assert_eq!(
        found.wrong().iter().filter(service).collect::<Vec<_>>(),
        [
            "build/harness.toml: [launcher.adapter.antigravity.service] is missing or empty, yet antigravity serves on this machine, so its CLI does not start"
        ]
    );

    let with = "\n[launcher.adapter.antigravity.service]\nclear = \"c\"\nports = 2\nask = \"/a\"\n";
    fs::write(&harness, format!("{base}{with}"))?;
    let found = Found::at(root, &home, &env, &StaffRoll::Unread)?;
    assert_eq!(found.wrong().iter().filter(service).count(), 0, "{found}");

    fs::write(
        &harness,
        format!("{base}{with}").replace("antigravity", "kimi"),
    )?;
    let found = Found::at(root, &home, &env, &StaffRoll::Unread)?;
    let needless = |fault: &&String| fault.contains("kimi.service");
    assert_eq!(
        found.wrong().iter().filter(needless).collect::<Vec<_>>(),
        [
            "build/harness.toml: [launcher.adapter.kimi.service] stands there, yet kimi serves nowhere, so its CLI does not start"
        ]
    );
    Ok(())
}

/// Breaks: take a role that the company lacks, and the size it stands in leaves out whom it was written for; or a size at
/// which no team lead works.
#[test]
fn a_size_names_roles_of_the_company_alone() -> Outcome {
    let checkout = Checkout::open()?;
    let root = checkout.0.path();
    let (home, env) = (Home::at(checkout.1.path()), Env::current());
    let small = "[small]\nothers = 0\nroles = { manager = 1, develper = 2 }\n";
    fs::write(root.join("build/sizes.toml"), small)?;
    let roles = root.join("build/roles.toml");
    let lead = "\n[role.team-lead]\ncard = \"manager\"\nmodel = \"opus\"\ntools = []\ndescription = \"Leads.\"\nread = []\n";
    fs::write(&roles, fs::read_to_string(&roles)? + lead)?;
    let found = Found::at(root, &home, &env, &StaffRoll::Unread)?;
    let sizes = |fault: &&String| fault.contains("sizes.toml");
    assert_eq!(
        found.wrong().iter().filter(sizes).collect::<Vec<_>>(),
        [
            "build/sizes.toml: small has no place for a team-lead, who hears what no other member at work can",
            "build/sizes.toml: small names develper, no role of build/roles.toml"
        ]
    );
    Ok(())
}

/// Each name by which the end of a row asks is a member's. Break: leave out one of the lists, and a name spelled wrong asks nobody.
#[test]
fn a_name_that_the_end_of_a_row_asks_is_a_member() -> Outcome {
    let checkout = Checkout::open()?;
    let root = checkout.0.path();
    let (home, env) = (Home::at(checkout.1.path()), Env::current());
    let staff = StaffRoll::Known {
        now: ["dev-1".to_owned()].into(),
        left: ["dev-2".to_owned()].into(),
    };
    for key in ["asks", "drafts"] {
        let table = format!("[row_end]\n{key} = [\"dev-1\", \"dev-2\", \"developer\"]\n");
        fs::write(root.join("build/memory.toml"), table)?;
        let found = Found::at(root, &home, &env, &staff)?;
        let place = format!("build/memory.toml: `{key}` of `[row_end]` names");
        let wrong: Vec<_> = found
            .wrong()
            .iter()
            .filter(|it| it.contains(" names "))
            .collect();
        assert_eq!(
            wrong,
            [&format!("{place} developer, no member of the staff")]
        );
        let left = format!("{place} dev-2, who has left the staff");
        assert!(found.to_string().contains(&left), "{found}");
    }
    Ok(())
}

/// Each word of a list of `routing.toml` is a role or a member, as one of the lock. Break: leave out one of the lists, and
/// those whom a misspelt word is for hear nothing.
#[test]
fn a_word_of_a_routing_list_is_a_role_or_a_member() -> Outcome {
    let checkout = Checkout::open()?;
    let root = checkout.0.path();
    let (home, env) = (Home::at(checkout.1.path()), Env::current());
    let staff = StaffRoll::Known {
        now: ["dev-1".to_owned()].into(),
        left: ["dev-2".to_owned()].into(),
    };
    let routing = root.join("build/routing.toml");
    let sample = fs::read_to_string(&routing)?;
    let keys = ["next_piece", "news"];
    let others = sample.lines().filter(|line| {
        !keys
            .iter()
            .any(|key| line.starts_with(&format!("{key} = ")))
    });
    let others: Vec<&str> = others.collect();
    for key in keys {
        let words = r#"["developer", "dev-1", "dev-2", "develper"]"#;
        fs::write(
            &routing,
            format!("{key} = {words}\n{}\n", others.join("\n")),
        )?;
        let found = Found::at(root, &home, &env, &staff)?;
        let wrong = format!(
            "build/routing.toml: {key} names develper, neither a role nor a member of the staff"
        );
        let names = |fault: &&String| fault.contains(" names ");
        let named: Vec<_> = found.wrong().iter().filter(names).collect();
        assert_eq!(named, [&wrong]);
        let left =
            format!("build/routing.toml: {key} names dev-2, who has left the staff");
        assert!(found.to_string().contains(&left), "{found}");
    }
    Ok(())
}

/// Breaks: take a row whose name is a command of co, which never starts; or a `here` that is never read; or don't tell
/// that a program lacks its stand-in.
#[test]
fn a_started_program_that_cannot_start_is_told() -> Outcome {
    let checkout = Checkout::open()?;
    let root = checkout.0.path();
    let (home, env) = (Home::at(checkout.1.path()), Env::current());
    let lanes = root.join("build/lanes.toml");
    let text = fs::read_to_string(&lanes)?;
    let rows = r#"
[start.run]
start = ["run"]
[start.crates]
start = ["cargo"]
here = ["cargo", "-q"]
[start.just]
start = ["just"]
"#;
    fs::write(&lanes, format!("{text}{rows}"))?;
    let builds = root.join("bin/builds");
    fs::create_dir_all(&builds)?;
    for name in ["run", "crates"] {
        fs::write(builds.join(name), "")?;
    }
    let found = Found::at(root, &home, &env, &StaffRoll::Unread)?;
    let starts = |line: &&String| line.contains("[start.");
    assert_eq!(
        found.wrong().iter().filter(starts).collect::<Vec<_>>(),
        [
            "build/lanes.toml: `[start.crates]`: `here` is never read, since co starts its own copy of that program",
            "build/lanes.toml: `[start.run]` is never read: `co run` is a command of co",
        ]
    );
    let said = found.to_string();
    assert_eq!(said.matches("has no stand-in").count(), 1, "{said}");
    assert!(said.contains("`[start.just]` has no stand-in"), "{said}");
    Ok(())
}

/// Breaks: pass over a guard whose name no started program goes by; or refuse one that a row's name, a word that starts it or
/// a shipped row meets.
#[test]
fn a_guard_that_no_started_program_meets_is_told() -> Outcome {
    let checkout = Checkout::open()?;
    let root = checkout.0.path();
    let (home, env) = (Home::at(checkout.1.path()), Env::current());
    let lanes = root.join("build/lanes.toml");
    let text = fs::read_to_string(&lanes)?;
    let guards = ["just", "make", "env", "forge", "Just", "mkae"];
    let guards = guards.map(|name| format!("[guard.{name}]\nowners = [\"publish\"]\n"));
    let rows = "[start.just]\nstart = [\"env\", \"/opt/Make\"]\n";
    fs::write(&lanes, format!("{text}\n{rows}{}", guards.concat()))?;
    let found = Found::at(root, &home, &env, &StaffRoll::Unread)?;
    let named = |name| {
        format!(
            "build/lanes.toml: `[guard.{name}]` guards nothing: no program that co starts has this file name in small letters"
        )
    };
    let wrong = found.wrong().iter();
    let idle: Vec<&String> = wrong.filter(|line| line.contains("[guard.")).collect();
    assert_eq!(idle, [&named("Just"), &named("mkae")]);
    Ok(())
}

/// Breaks: let the settings pass, though each recording would end before its turn; or ask for the program where nothing asks
/// for records.
#[test]
fn settings_that_ask_for_records_let_the_recorder_start() -> Outcome {
    let checkout = Checkout::open()?;
    let root = checkout.0.path();
    let (home, env) = (Home::at(checkout.1.path()), Env::current());
    let queue =
        "build/lanes.toml: `[record]` needs `co-recorder`, which `programs` lacks";
    let record = "[record]\ncommits = 20\nafter = \"24h\"\n";
    for (programs, record, wrong) in [
        ("cargo test", record, &[queue][..]),
        ("co-recorder", record, &[]),
        ("cargo test", "", &[]),
    ] {
        let text = format!(
            "programs = [\"{programs}\"]\n{record}[leaves]\nunseen = []\nthreads = 4\n"
        );
        fs::write(root.join("build/lanes.toml"), text)?;
        let found = Found::at(root, &home, &env, &StaffRoll::Unread)?;
        let lanes = |fault: &&String| fault.contains("lanes.toml");
        let named: Vec<_> = found.wrong().iter().filter(lanes).collect();
        assert_eq!(named, wrong);
    }
    Ok(())
}

/// A store with nobody ever on its staff, as a clone that tries a version has, gives no staff to ask; one with a hire
/// gives it. Break: read an empty staff as one that knows nobody, so each named member is a stranger.
#[test]
fn a_store_without_a_staff_asks_no_member() -> Outcome {
    let tasks = tempfile::tempdir()?;
    let store = Store::folder(tasks.path());
    assert_eq!(StaffRoll::of(&store), StaffRoll::Unread);
    let staff = tasks.path().join(FOLDER);
    fs::create_dir(&staff)?;
    let hire = hired(
        "2026-12-17T09:00:00+00:00",
        "local_dev-1",
        "dev-1",
        "developer",
    );
    fs::write(staff.join("events.jsonl"), hire + "\n")?;
    let StaffRoll::Known { now, .. } = StaffRoll::of(&Store::folder(tasks.path())) else {
        return Err("a staff of one".into());
    };
    assert_eq!(now.into_iter().collect::<Vec<_>>(), ["dev-1"]);
    Ok(())
}

/// The staff as a test gives it, counting how often it was asked.
struct Counted(StaffRoll, Cell<usize>);

impl RollCall for Counted {
    fn roll(&self) -> StaffRoll {
        self.1.set(self.1.get() + 1);
        self.0.clone()
    }
}

/// A merge that names a member the staff lacks in `limits.toml` passes and tells it; one that changes no file naming
/// members asks no staff; one whose lock names nobody is refused. Breaks: refuse the stranger, tell nothing of it, read
/// the staff at every merge, or not for the lock.
#[test]
fn a_merge_tells_a_member_the_staff_lacks_and_refuses_a_lock_that_names_nobody() -> Outcome
{
    let origin = Origin::open()?;
    let staff = Counted(
        StaffRoll::Known {
            now: ["dev-1".to_owned()].into(),
            left: BTreeSet::new(),
        },
        Cell::new(0),
    );
    let limit = "\n[[limit]]\nmember = \"dev-9\"\nnever = \"reviews\"\nreason = \"r\"\n";
    let stranger =
        origin.written("main~0", "build/limits.toml", |was| format!("{was}{limit}"))?;
    let told = origin.lets_by(COMPANY, &stranger, &staff)?;
    let Ok(Files::Pass(told)) = told else {
        return Err(format!("told and let through: {told:?}").into());
    };
    assert!(
        told.contains("build/limits.toml: dev-9 is no member of the staff")
            && told.contains("stop no merge"),
        "{told}"
    );
    assert_eq!(staff.1.get(), 1);

    let other = origin.commit("main~0", "docs/org.md", "A line.\n")?;
    let clean = origin.lets_by(COMPANY, &other, &staff)?;
    assert!(matches!(clean, Ok(Files::Clean(_))), "{clean:?}");
    assert_eq!(staff.1.get(), 1, "no file that names members changed");

    let table = "[lock]\non = false\nwho = { all-but = [\"develper\"] }\nplaces = []\n";
    let misspelt = origin.commit("main~0", "build/shell.toml", table)?;
    let refused = origin.lets_by(COMPANY, &misspelt, &staff)?;
    let Err(why) = refused else {
        return Err(format!("let through: {refused:?}").into());
    };
    assert!(why.contains("[lock] names develper"), "{why}");

    let table = "[lock]\non = false\nwho = { all-but = [\"developer\"] }\nplaces = []\n\n[lock.readers]\nwho = { all-but = [\"manger\"] }\nopen = []\n";
    let misspelt = origin.commit("main~0", "build/shell.toml", table)?;
    let refused = origin.lets_by(COMPANY, &misspelt, &staff)?;
    let Err(why) = refused else {
        return Err(format!("let through: {refused:?}").into());
    };
    assert!(
        why.contains("[lock.readers] names manger") && !why.contains("names developer"),
        "{why}"
    );
    Ok(())
}

/// A clone of `acme/shop` in the office of an installed program with the sample's settings.
struct Shop(Installed);

impl Shop {
    /// One whose newest commit holds `files`, each with its text, on a machine with the compiler of Rust alone.
    fn with(files: &[(&str, &str)]) -> Result<Shop, Box<dyn Error>> {
        let shop = Shop(Installed::with(&settings("office"))?);
        let office = shop.0.0.path();
        let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../sample/.");
        let copied = Command::new("cp")
            .arg("-R")
            .arg(&sample)
            .arg(office)
            .status()?;
        assert!(copied.success());
        shop.git(office, &["init", "-q"])?;
        let clone = shop.clone();
        fs::create_dir(&clone)?;
        shop.git(&clone, &["init", "-q"])?;
        shop.git(
            &clone,
            &[
                "remote",
                "add",
                "origin",
                "https://github.com/acme/shop.git",
            ],
        )?;
        for (file, text) in files {
            shop.lay(&format!("shop/{file}"), text)?;
        }
        shop.git(&clone, &["add", "."])?;
        shop.git(
            &clone,
            &[
                "-c",
                "user.name=a",
                "-c",
                "user.email=a@b",
                "commit",
                "-qm",
                "all",
            ],
        )?;
        shop.lay("home/.rustup/toolchains/1.101.0/bin/cargo", "")?;
        shop.setting("questions.toml", ASKS_WAYS)?;
        Ok(shop)
    }

    /// Writes `text` to `file` below the office.
    fn lay(&self, file: &str, text: &str) -> Outcome {
        let file = self.0.0.path().join(file);
        fs::create_dir_all(file.parent().ok_or("a file in a folder")?)?;
        Ok(fs::write(file, text)?)
    }

    fn clone(&self) -> PathBuf {
        self.0.0.path().join("shop")
    }

    fn git(&self, folder: &Path, args: &[&str]) -> Outcome {
        let ran = Command::new("git")
            .arg("-C")
            .arg(folder)
            .args(args)
            .status()?;
        assert!(ran.success());
        Ok(())
    }

    /// Writes `text` to `file` of the office's settings.
    fn setting(&self, file: &str, text: &str) -> Outcome {
        Ok(fs::write(self.0.0.path().join("build").join(file), text)?)
    }

    /// `co settings project` in its clone: how it ended, and what it said.
    fn set_up(&self) -> Result<(Option<i32>, String), Box<dyn Error>> {
        let ran = Command::new(self.0.program()?)
            .args(["settings", "project"])
            .current_dir(self.clone())
            .env("HOME", self.0.0.path().join("home"))
            .env_remove("CO_TYPESCRIPT")
            .output()?;
        let said = [ran.stdout, ran.stderr].concat();
        Ok((ran.status.code(), String::from_utf8(said)?))
    }
}

const ASKS_WAYS: &str = r#"author = "Answer."
asked_at_once = { small = 3, large = 5, lines = 100 }

[ways]
most = 3
question = { name = "tested", text = "Which test goes this way?", card = "cards/developer.md:4" }
"#;

/// The command names what a repository with Rust below its top gets, and changes nothing in it.
#[test]
fn a_rust_project_is_set_up_by_one_command() -> Outcome {
    let shop = Shop::with(&[("rust/Cargo.toml", "")])?;
    let (code, said) = shop.set_up()?;
    assert_eq!(code, Some(0), "{said}");
    assert!(said.contains("- Rust: nothing to set up"), "{said}");
    assert!(!shop.clone().join(".github").exists());
    fs::remove_dir_all(shop.0.0.path().join("home/.rustup"))?;
    let (code, said) = shop.set_up()?;
    assert_eq!(code, Some(3), "{said}");
    assert!(
        said.contains("`rustup toolchain install 1.101.0 --profile minimal`"),
        "{said}"
    );
    Ok(())
}

/// Breaks: read Rust alone; pass over a language that stands beside another; or ask for the reader of one that is not there.
#[test]
fn each_language_of_a_project_is_named_with_the_command_that_it_lacks() -> Outcome {
    let page = [("page/package.json", "{}"), ("page/index.ts", "")];
    let shop = Shop::with(&page)?;
    let place = shop.0.0.path().join("home/.local/share/co-typescript");
    let (code, said) = shop.set_up()?;
    assert_eq!(code, Some(3), "{said}");
    let brings = format!(
        "`npm install --prefix \"{0}\" --ignore-scripts typescript@7.1.2 && ln -sfn \"$(command -v node)\" \"{0}/node\"`",
        place.display()
    );
    assert!(said.contains(&brings), "{said}");
    assert!(!said.contains("Rust"), "{said}");
    shop.lay("home/.local/share/co-typescript/node", "")?;
    let packages = "home/.local/share/co-typescript/node_modules";
    shop.lay(
        &format!("{packages}/typescript/package.json"),
        r#"{"version": "7.1.2"}"#,
    )?;
    let (_, said) = shop.set_up()?;
    assert!(said.contains("@typescript: "), "{said}");
    shop.lay(&format!("{packages}/@typescript/its/package.json"), "")?;
    let (code, said) = shop.set_up()?;
    assert_eq!(code, Some(0), "{said}");
    assert!(
        said.contains("- JavaScript and TypeScript: nothing to set up"),
        "{said}"
    );

    let [json, script] = page;
    let shop = Shop::with(&[json, script, ("Cargo.toml", ""), ("src/A.sol", "")])?;
    let (code, said) = shop.set_up()?;
    assert_eq!(code, Some(3), "{said}");
    assert!(said.contains("- Rust: nothing to set up"), "{said}");
    assert!(
        said.contains("- JavaScript and TypeScript, missing:"),
        "{said}"
    );
    assert!(
        said.contains("- Solidity, missing: no solc is installed"),
        "{said}"
    );
    Ok(())
}

/// Breaks: pass over the version that the settings name; ask for one that no contract needs where another fits; read those of
/// a library or a test; or name a version twice.
#[test]
fn a_project_of_contracts_hears_which_compiler_it_lacks() -> Outcome {
    let named = ("foundry.toml", "[profile.default]\nsolc = \"0.8.30\"\n");
    let own = ("src/A.sol", "pragma solidity ^0.8.20;\n");
    let shop = Shop::with(&[named, own])?;
    let (code, said) = shop.set_up()?;
    assert_eq!(code, Some(3), "{said}");
    assert!(said.contains("- Solidity, missing: solc 0.8.30 "), "{said}");
    assert!(said.contains("`svm install 0.8.30`"), "{said}");

    let open = ("foundry.toml", "");
    let beside = [
        ("lib/kit/src/B.sol", "pragma solidity 0.5.17;\n"),
        ("test/A.t.sol", "pragma solidity 0.6.12;\n"),
    ];
    let also = ("src/C.sol", "pragma solidity ^0.8.20;\n");
    let shop = Shop::with(&[open, own, also, beside[0], beside[1]])?;
    let (_, said) = shop.set_up()?;
    assert_eq!(said.matches("svm install").count(), 1, "{said}");
    assert!(said.contains("`svm install 0.8.20`"), "{said}");
    shop.lay("home/.svm/0.8.33/solc-0.8.33", "")?;
    let (code, said) = shop.set_up()?;
    assert_eq!(code, Some(0), "{said}");
    assert!(said.contains("- Solidity: nothing to set up"), "{said}");
    Ok(())
}

/// What is missing is told and ends the command with 3: questions about the ways, the App on that account. Breaks: leave
/// `asks_ways` or `reached` out of `SetUp::whole`; or refuse a company without projects.
#[test]
fn a_project_hears_what_it_lacks() -> Outcome {
    let shop = Shop::with(&[("Cargo.toml", "")])?;
    fs::remove_file(shop.0.0.path().join("build/questions.toml"))?;
    let (code, said) = shop.set_up()?;
    assert_eq!(code, Some(3), "{said}");
    assert!(said.contains("questions, missing"), "{said}");
    fs::remove_file(shop.0.0.path().join("build/projects.toml"))?;
    shop.setting("questions.toml", ASKS_WAYS)?;
    let (code, said) = shop.set_up()?;
    assert_eq!(code, Some(0), "{said}");
    shop.setting(
        "app.toml",
        "id = 1\nkey = \"~/app.pem\"\n\n[installations]\nada = 101\n",
    )?;
    let (code, said) = shop.set_up()?;
    assert_eq!(code, Some(3), "{said}");
    assert!(
        said.contains("no installation of the App on `acme`"),
        "{said}"
    );
    Ok(())
}

/// Break: say that nothing is missing where nothing is read, as of a script that no project holds.
#[test]
fn a_repository_without_code_that_is_read_gets_nothing() -> Outcome {
    let shop = Shop::with(&[("index.ts", "")])?;
    let (code, said) = shop.set_up()?;
    assert_eq!(code, Some(1), "{said}");
    assert!(said.contains("there is nothing to set up"), "{said}");
    let none = shop.clone();
    fs::remove_dir_all(none.join(".git/refs/heads"))?;
    fs::create_dir(none.join(".git/refs/heads"))?;
    let (code, said) = shop.set_up()?;
    assert_eq!(code, Some(1), "{said}");
    assert!(said.contains("git names no commit"), "{said}");
    Ok(())
}

/// Break: take an importance that the routing table lacks, and the rounds that it was to skip are asked without a word.
#[test]
fn a_skipped_round_names_an_importance_that_is_there() -> Outcome {
    let checkout = Checkout::open()?;
    let build = Build::at(checkout.0.path().join("build"));
    let routing = build.text("routing.toml")?;
    let table = "[review.importance]\n";
    assert!(routing.contains(table), "{routing}");
    let named = routing.replace(table, &format!("{table}gate = [[\"developer\"]]\n"));
    fs::write(build.path().join("routing.toml"), named)?;
    let reads = |importance: &str| -> Result<Result<(), String>, Box<dyn Error>> {
        let text = format!("skip_rounds = [\"{importance}\"]\n");
        fs::write(build.path().join("reviews.toml"), text)?;
        Ok(Setting::Reviews.read(&build).map_err(|e| e.to_string()))
    };
    assert_eq!(reads("gate")?, Ok(()));
    let refused = reads("gaet")?.err().ok_or("it is taken")?;
    assert!(
        refused.contains("skip_rounds") && refused.contains("gaet"),
        "{refused}"
    );
    Ok(())
}

/// Breaks: take a key that its file leaves out for one that is off, where the program takes it for on; for on, where a lint starts
/// as off; miss a table that is left out; take a feature that only tells for one that is on, or ask its entry; take a file
/// that is not there for one that asks entries, or its switches for off where the program starts with one on; or refuse an
/// entry with the `off` of an older version.
#[test]
fn a_switch_stands_as_the_program_takes_it() -> Outcome {
    let checkout = Checkout::open()?;
    let build = Build::at(checkout.0.path().join("build"));
    let stands = |file: &str,
                  key: &str,
                  text: Option<&str>|
     -> Result<SwitchPosition, Box<dyn Error>> {
        let path = build.path().join(file);
        match text {
            Some(text) => fs::write(&path, text)?,
            None => fs::remove_file(&path)?,
        }
        let listed = |switch: &str| -> Result<(usize, bool), Box<dyn Error>> {
            let entry = format!(
                "[[feature]]\nname = \"a\"\ndoes = \"b\"\nwhy = \"c\"\nneeds = \"d\"\nby = \"e\"\n\
                 switch = {{ {switch} }}\n"
            );
            fs::write(build.path().join(Unreleased::FILE), entry)?;
            let unreleased = Unreleased::of(&build)?.ok_or("no entries")?;
            let (switched, unread) = Setting::switched(&build);
            assert_eq!(unread, Vec::<String>::new(), "{file}: {text:?}");
            let unsaid = unreleased.unsaid(&switched);
            let asks = unsaid.contains(&format!("`{key}` of {file}"));
            Ok((unreleased.off(&switched).count(), asks))
        };
        let own = format!("file = \"{file}\", key = \"{key}\"");
        let is_listed = listed(&own)? == (1, false);
        assert_eq!(
            listed(&format!("{own}, off = false"))? == (1, false),
            is_listed
        );
        // The entry of another file says nothing of it.
        let (_, asks) = listed("file = \"none.toml\", key = \"none\"")?;
        Ok(match (is_listed, asks) {
            (true, true) => SwitchPosition::Off,
            (true, false) => SwitchPosition::Told,
            (false, false) => SwitchPosition::On,
            (false, true) => return Err("it is on and asks for an entry".into()),
        })
    };
    let outside = Build::compiled().text("outside.toml")?;
    let mode = |line: &str| outside.replace("mode = \"off\"\n", line);
    let (left_out, told, held) = (
        mode(""),
        mode("mode = \"told\"\n"),
        mode("mode = \"held\"\n"),
    );
    let fresh = Build::compiled().text("fresh.toml")?;
    let rests = format!("{fresh}[rest]\nover = 100000\ncached = \"1h\"\n");
    let summed = format!("{rests}summed_before = \"10m\"\n");
    let lanes = Build::compiled().text("lanes.toml")?;
    let (silent, room) = (
        format!("{lanes}\n[silent]\nafter = \"45m\"\n"),
        format!("programs_need_gb = 40\n{lanes}"),
    );
    let reader = Build::compiled().text("reader.toml")?;
    let (no_day, _) = reader.split_once("[day]").ok_or("a table of the days")?;
    let unread = "model = \"claude-haiku-5-5\"\ndollars = 1.0\n[repositories]\n";
    let triggers = Build::compiled().text("triggers.toml")?;
    const ASKS: &str = "author = \"Answer each.\"\nasked_at_once = { small = 1, large = 1, lines = 9 }\n";
    const QUESTION: &str = "question = { name = \"one\", text = \"Is it?\", card = \"cards/developer.md:4\" }\n";
    let asks = |more: &str| format!("{ASKS}{more}");
    let (ways, traces) = (
        asks(&format!("[ways]\nmost = 1\n{QUESTION}")),
        asks(&format!("[traces]\nmost = 1\n{QUESTION}")),
    );
    let (bonds, points) = (
        asks(&format!("[bonds]\n{QUESTION}")),
        asks(&format!("[points]\n{QUESTION}")),
    );
    let before = format!("{points}before = \"Will you?\"\n");
    let uses = asks("[uses]\nmost = 1\n");
    const DISK: &str = "repos = []\nclones = []\n";
    let deletes =
        format!("{DISK}[finished]\nrests = \"1h\"\ntrial = \"72h\"\nrebuilt = []\n");
    let names = format!("{deletes}only_names = true\n");
    let cases = [
        (
            "second-look.toml",
            "enforce_reviews",
            "",
            SwitchPosition::On,
        ),
        (
            "second-look.toml",
            "enforce_reviews",
            "enforce_reviews = false\n",
            SwitchPosition::Off,
        ),
        ("shell.toml", "lock.on", "", SwitchPosition::Off),
        (
            "shell.toml",
            "lock.on",
            "[lock]\non = false\nwho = { only = [\"one\"] }\nplaces = []\n",
            SwitchPosition::Off,
        ),
        (
            "shell.toml",
            "lock.on",
            "[lock]\non = true\nwho = { only = [\"one\"] }\nplaces = []\n",
            SwitchPosition::On,
        ),
        ("outside.toml", "mode", &left_out, SwitchPosition::Off),
        ("outside.toml", "mode", &outside, SwitchPosition::Off),
        ("outside.toml", "mode", &told, SwitchPosition::Told),
        ("outside.toml", "mode", &held, SwitchPosition::On),
        (
            "lints.toml",
            "lint.ask-in-loop.mode",
            "",
            SwitchPosition::Told,
        ),
        (
            "lints.toml",
            "lint.ask-in-loop.mode",
            "[lint.ask-in-loop]\nmode = \"off\"\n",
            SwitchPosition::Off,
        ),
        (
            "lints.toml",
            "lint.ask-in-loop.mode",
            "[lint.ask-in-loop]\nmode = \"ask\"\n",
            SwitchPosition::On,
        ),
        (
            "lints.toml",
            "lint.program-start.mode",
            "",
            SwitchPosition::Off,
        ),
        (
            "lints.toml",
            "lint.program-start.mode",
            "asked = false\n",
            SwitchPosition::Told,
        ),
        (
            "lints.toml",
            "asked",
            "asked = false\n",
            SwitchPosition::Off,
        ),
        ("fresh.toml", "rest", &fresh, SwitchPosition::Off),
        ("fresh.toml", "rest", &rests, SwitchPosition::On),
        (
            "fresh.toml",
            "rest.summed_before",
            &rests,
            SwitchPosition::Off,
        ),
        (
            "fresh.toml",
            "rest.summed_before",
            &summed,
            SwitchPosition::On,
        ),
        ("lanes.toml", "silent", &lanes, SwitchPosition::Off),
        ("lanes.toml", "silent", &silent, SwitchPosition::On),
        (
            "lanes.toml",
            "programs_need_gb",
            &lanes,
            SwitchPosition::Off,
        ),
        ("lanes.toml", "programs_need_gb", &room, SwitchPosition::On),
        ("reader.toml", "day", &reader, SwitchPosition::On),
        ("reader.toml", "day", no_day, SwitchPosition::Off),
        ("reader.toml", "decided", &reader, SwitchPosition::On),
        ("reader.toml", "decided", unread, SwitchPosition::Off),
        ("reader.toml", "dollars_a_day", &reader, SwitchPosition::On),
        ("reader.toml", "dollars_a_day", unread, SwitchPosition::Off),
        ("triggers.toml", "long_run", &triggers, SwitchPosition::On),
        (
            "triggers.toml",
            "long_run",
            "rule = []\n",
            SwitchPosition::Off,
        ),
        ("questions.toml", "ways", ASKS, SwitchPosition::Off),
        ("questions.toml", "ways", &ways, SwitchPosition::On),
        ("questions.toml", "traces", ASKS, SwitchPosition::Off),
        ("questions.toml", "traces", &traces, SwitchPosition::On),
        ("questions.toml", "bonds", ASKS, SwitchPosition::Off),
        ("questions.toml", "bonds", &bonds, SwitchPosition::On),
        ("questions.toml", "points", ASKS, SwitchPosition::Off),
        ("questions.toml", "points", &points, SwitchPosition::On),
        (
            "questions.toml",
            "points.before",
            &points,
            SwitchPosition::Off,
        ),
        (
            "questions.toml",
            "points.before",
            &before,
            SwitchPosition::On,
        ),
        ("questions.toml", "uses", ASKS, SwitchPosition::Off),
        ("questions.toml", "uses", &uses, SwitchPosition::On),
        ("reviews.toml", "printed.outline", "", SwitchPosition::Off),
        (
            "reviews.toml",
            "printed.outline",
            "[printed]\noutline = true\n",
            SwitchPosition::On,
        ),
        ("disk.toml", "finished", DISK, SwitchPosition::Off),
        ("disk.toml", "finished", &names, SwitchPosition::Told),
        ("disk.toml", "finished", &deletes, SwitchPosition::On),
    ];
    for (file, key, text, expected) in cases {
        assert_eq!(stands(file, key, Some(text))?, expected, "{key}: {text:?}");
    }
    // Without its file the reviews are enforced all the same.
    assert_eq!(
        stands("second-look.toml", "enforce_reviews", None)?,
        SwitchPosition::On
    );
    // Off, and nobody is asked why.
    for (file, key) in [
        ("second-look.toml", "only_read_by"),
        ("questions.toml", "ways"),
    ] {
        fs::write(build.path().join(file), "")?;
        assert_eq!(stands(file, key, None)?, SwitchPosition::Told, "{key}");
    }
    Ok(())
}

/// Break: call a lint on that is off since it starts so, and ask for its entry to be taken out.
#[test]
fn the_entry_of_a_lint_that_starts_as_off_stands() -> Outcome {
    let checkout = Checkout::open()?;
    let build = checkout.0.path().join("build");
    let (home, env) = (Home::at(checkout.1.path()), Env::current());
    fs::write(build.join("lints.toml"), "")?;
    fs::write(
        build.join("unreleased.toml"),
        "[[feature]]\nname = \"starts\"\ndoes = \"a\"\nwhy = \"b\"\nneeds = \"c\"\nby = \"d\"\n\
         switch = { file = \"lints.toml\", key = \"lint.program-start.mode\", off = \"off\" }\n",
    )?;
    let found = Found::at(checkout.0.path(), &home, &env, &StaffRoll::Unread)?;
    let wrong = found.wrong();
    assert!(
        !wrong.iter().any(|fault| fault.contains("starts is on")),
        "{wrong:?}"
    );
    Ok(())
}

/// Breaks: say nothing of a kept check that does not read, or of one that lacks a line, which then never runs; or call a name
/// in the strengths without a file a fault, which stops the company.
#[test]
fn a_kept_check_that_does_not_read_is_a_fault() -> Outcome {
    let checkout = Checkout::open()?;
    let folder = checkout.0.path().join("build/intents/acme/station");
    fs::create_dir_all(&folder)?;
    let head = "because a link\nsaid no at a place\n";
    let good = "check it stops once\nfind  call of stop\nmust  in main\n";
    fs::write(folder.join("stops-once.txt"), format!("{head}{good}"))?;
    fs::write(
        checkout.0.path().join("build/intents/strength.toml"),
        "[\"acme/station\"]\nnever-written = \"told\"\n",
    )?;
    let none = checkout.faults()?;
    let said = checkout.said()?;
    assert!(said.contains("never-written"), "{said}");

    fs::write(folder.join("no-words.txt"), format!("{head}must\n"))?;
    fs::write(folder.join("no-fault.txt"), good)?;
    let faults = checkout.faults()?;
    let new: Vec<&String> = faults.iter().filter(|one| !none.contains(one)).collect();
    assert_eq!(new.len(), 2, "{new:?}");
    for name in ["no-words.txt", "no-fault.txt"] {
        assert!(new.iter().any(|fault| fault.contains(name)), "{new:?}");
    }
    Ok(())
}
