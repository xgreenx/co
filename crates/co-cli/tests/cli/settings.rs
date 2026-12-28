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
        hook::closed::Closed,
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
use co_core::{
    Acts,
    Build,
    Env,
    HOST_SESSION,
    Home,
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

#[cfg(target_os = "macos")]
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
            "gives = \"runs\"",
            "gives = { refused-by = [\"work\"] }",
            "\"ls ~/your-company-work\": it runs",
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
            "no hook as `co hook settings` prints it: PreToolUse for Bash|",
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
            "no hook as `co hook settings` prints it: PreToolUse for Bash|",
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

/// The long texts and the short ones beside them. Breaks, each in turn: compare no steps, no decisions, no length of a
/// rule, no length of them all, and no place of `recall.toml`.
#[test]
fn a_short_text_lists_what_the_long_one_has_and_stays_short() -> Outcome {
    let with = |file: &str, text: &str| -> Result<Vec<String>, Box<dyn Error>> {
        let checkout = Checkout::open()?;
        for (name, text) in [
            (
                "docs/flow.md",
                "| 1 | **Intake** | a |\n| 2 | **Plan** | b |\n",
            ),
            ("docs/flow-steps.md", "1. **Intake** a\n2. **Plan** b\n"),
            (
                "docs/decisions.md",
                "- **D-001 One** a\n- **D-002 Two** b\n",
            ),
            ("docs/rules.md", "- **D-001 One** a\n- **D-002 Two** b\n"),
            ("build/recall.toml", "guides = [\"docs\"]\n"),
            (file, text),
        ] {
            fs::write(checkout.0.path().join(name), text)?;
        }
        checkout.faults()
    };
    assert!(
        with("docs/other.md", "")?.is_empty(),
        "{:#?}",
        with("docs/other.md", "")?
    );
    let long = format!("- **D-001 One** {}\n- **D-002 Two** b\n", "a".repeat(420));
    let agent = "Read `docs/org.md` and `docs/other.md`.";
    for (file, text, told) in [
        (
            "docs/flow-steps.md",
            "1. **Intake** a\n2. **Planning** b\n",
            "differs from docs/flow.md in 2 Plan, 2 Planning",
        ),
        (
            "docs/flow-steps.md",
            "2. **Plan** b\n1. **Intake** a\n",
            "differs from docs/flow.md in the order, or one twice",
        ),
        (
            "docs/flow.md",
            "No table.\n",
            "docs/flow.md: nothing in it reads as docs/flow-steps.md lists it",
        ),
        (
            "docs/rules.md",
            "- **D-001 One** a\n",
            "docs/rules.md: it differs from docs/decisions.md in D-002",
        ),
        (
            "docs/rules.md",
            &long,
            "docs/rules.md: D-001 has 420 bytes or more",
        ),
        (
            "build/recall.toml",
            "guides = [\"docs\", \"notes\"]\n",
            "build/recall.toml: notes holds no text",
        ),
        (
            "build/templates/agent.md",
            agent,
            "docs/other.md: No such file",
        ),
    ] {
        let faults = with(file, text)?;
        assert!(
            faults.iter().any(|fault| fault.contains(told)),
            "{told}: {faults:#?}"
        );
    }
    let checkout = Checkout::open()?;
    fs::write(
        checkout.0.path().join("build/templates/agent.md"),
        "Read `docs/org.md`.",
    )?;
    fs::write(
        checkout.0.path().join("docs/org.md"),
        format!(
            "{}{}",
            fs::read_to_string(checkout.0.path().join("docs/org.md"))?,
            "a".repeat(19_000)
        ),
    )?;
    let faults = checkout.faults()?;
    assert!(
        faults
            .iter()
            .any(|fault| fault.contains("19000 are too many")),
        "{faults:#?}"
    );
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
/// program `co update` named alone, and one called `co` serves it.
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

/// The place holds a folder that nobody may list, so whatever goes through it fails. Breaks: lay the lock without its
/// switch, compare nothing in `settings check` or go through the places there, call a place without a rule nothing wrong, pass
/// over rules that do not read, leave out a place that is not there, or refuse a session that nobody knows once all is laid.
#[test]
fn the_lock_of_the_table_is_laid_compared_and_switched_in_the_home_alone() -> Outcome {
    let checkout = Checkout::open()?;
    let table = "[lock]\non = true\nwho = { only = [\"one\"] }\nplaces = [\"~/shut\", \"~/gone\"]\n";
    fs::write(checkout.0.path().join("build/shell.toml"), table)?;
    let home = tempfile::tempdir()?;
    fs::create_dir(home.path().join("shut"))?;
    let installed = Installed::with(&settings("office"))?;
    let co = |args: &[&str],
              root: Option<&Path>|
     -> Result<(String, String), Box<dyn Error>> {
        let ran = installed
            .typed()?
            .args(args)
            .args(root)
            .env("HOME", home.path())
            .output()?;
        Ok((
            String::from_utf8(ran.stdout)?,
            String::from_utf8(ran.stderr)?,
        ))
    };
    let root = Some(checkout.0.path());
    let parts = home.path().canonicalize()?.join(".local/state/co/lock");
    let differs = "it is not as co lays it";
    assert_eq!(
        co(&["settings", "check"], root)?.0.matches(differs).count(),
        5
    );

    let (script, open) = co(&["settings", "lay", "--lock"], root)?;

    assert_eq!(
        script,
        format!("{}\n", parts.join("run").display()),
        "{open}"
    );
    assert_eq!(
        open,
        "co settings lay: ~/gone is not there\nco settings lay: no list of locked sessions stands yet, so the lock holds nobody: co's daemon writes it within a minute\n"
    );
    let said = co(&["settings", "check"], root)?.0;
    assert!(
        said.contains("- .claude/settings.json: ~/shut is in `places` of the lock")
            && said.contains("\"Read(~/shut/**)\"")
            && !said.contains(differs)
            && said.contains("the lock: ~/gone is not there"),
        "{said}"
    );
    let rules = checkout.0.path().join(".claude/settings.json");
    let bare = fs::read_to_string(&rules)?;
    let unlisted = r#"{"permissions": {"deny": "Read(~/shut/**)"},"#;
    fs::write(&rules, bare.replacen('{', unlisted, 1))?;
    let said = co(&["settings", "check"], root)?.0;
    assert!(
        said.contains("- .claude/settings.json: invalid type: string"),
        "{said}"
    );
    let ruled = r#"{"permissions": {"deny": ["Read(~/shut/**)", "Read(~/gone)"]},"#;
    fs::write(&rules, bare.replacen('{', ruled, 1))?;
    symlink("/", home.path().join("shut/out"))?;
    let run = |args: &[&str], root: Option<&Path>| {
        let mut run = installed.typed()?;
        run.args(args).args(root).env("HOME", home.path());
        Ok::<_, Box<dyn Error>>(run.output()?)
    };
    let laid = run(&["settings", "lay", "--lock"], root)?;
    let said = String::from_utf8(laid.stderr)?;
    assert!(
        laid.status.code() == Some(1) && said.contains("leads out of it"),
        "{said}"
    );
    // No main checkout tells whose this session is.
    let laid = installed
        .typed()?
        .args(["settings", "lay", "--lock"])
        .args(root)
        .env("HOME", home.path())
        .env(HOST_SESSION, "local_somebody")
        .output()?;
    let said = String::from_utf8(laid.stderr)?;
    assert!(
        laid.status.code() == Some(1)
            && said.contains("1 way into closed places")
            && !said.contains("leads out of it")
            && !said.contains("\nco: "),
        "{said}"
    );
    let nobodys = home.path().join("shut/nobodys");
    fs::create_dir(&nobodys)?;
    fs::set_permissions(&nobodys, fs::Permissions::from_mode(0o000))?;
    let said = co(&["settings", "check"], root)?.0;
    fs::set_permissions(&nobodys, fs::Permissions::from_mode(0o700))?;
    assert!(
        said.contains("the lock: ~/gone is not there")
            && !said.contains("~/shut")
            && !said.contains("the lock is not checked"),
        "{said}"
    );
    let profile = fs::read_to_string(parts.join("profile.sb"))?;
    assert!(
        profile.contains("/shut\")") && profile.contains("/gone\")"),
        "{profile}"
    );
    for (turn, off) in [("off", true), ("on", false)] {
        co(&["lock", turn], None)?;
        assert_eq!(parts.join("off").exists(), off, "co lock {turn}");
        assert_eq!(
            co(&["settings", "check"], root)?.0.contains("switched off"),
            off
        );
    }
    fs::remove_dir_all(home.path().join("shut"))?;
    let gone = "~/shut stood there and is gone";
    let checked = run(&["settings", "check"], root)?;
    assert!(String::from_utf8(checked.stdout)?.contains(gone));
    let laid = run(&["settings", "lay", "--lock"], root)?;
    assert!(
        laid.status.code() == Some(1) && String::from_utf8(laid.stderr)?.contains(gone)
    );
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

/// Breaks: go through the places without a word of a second name or of a link that leads out; leave the lock off where one
/// is found; or go through them with nothing said where none is.
#[test]
fn what_the_lock_leaves_open_is_printed_by_its_check_and_as_it_is_switched_on() -> Outcome
{
    let home = tempfile::tempdir()?;
    let shut = home.path().join("shut");
    fs::create_dir(&shut)?;
    fs::write(shut.join("word"), "made up")?;
    let installed = Installed::with(&settings("office"))?;
    let table = "[lock]\non = true\nwho = { only = [\"one\"] }\nplaces = [\"~/shut\"]\n";
    let build = installed.0.path().join("build");
    fs::create_dir(&build)?;
    fs::write(build.join("shell.toml"), table)?;
    Origin::git(installed.0.path(), &["init", "--quiet"])?;
    let co = |act: &str| -> Result<(Option<i32>, String), Box<dyn Error>> {
        let ran = installed
            .typed()?
            .arg("lock")
            .args(act.split(' '))
            .env("HOME", home.path())
            .output()?;
        let said = String::from_utf8([ran.stdout, ran.stderr].concat())?;
        Ok((ran.status.code(), said))
    };
    let (code, said) = co("check")?;
    let none = "nothing in the closed places reads under the lock\n";
    assert!(said.starts_with(none), "{said}");
    // The jobs of the Mac that the tests run on are counted too.
    assert!(cfg!(target_os = "macos") || code == Some(0), "{said}");

    fs::hard_link(shut.join("word"), home.path().join("copy"))?;
    symlink("/", shut.join("out"))?;
    let found = |said: &str| {
        said.contains("word has a second name") && said.contains("out leads out of it")
    };
    let (code, said) = co("check --paths")?;
    assert!(code == Some(3) && found(&said), "{code:?}: {said}");
    co("off")?;
    let (code, said) = co("on")?;
    assert!(code == Some(0) && found(&said), "{code:?}: {said}");
    assert!(!home.path().join(".local/state/co/lock/off").exists());
    Ok(())
}

/// Breaks: count what the walk found in the members' work folders with the rest; look at none of it for a second name;
/// print a path to say how many; or call all well where no walk looked, where it was long ago, or where it looked for
/// other places.
#[test]
fn the_lock_s_check_counts_what_the_walk_found_at_any_depth() -> Outcome {
    let home = tempfile::tempdir()?;
    let folder = home.path().canonicalize()?;
    let installed = Installed::with(&settings("office"))?;
    let main = installed.0.path().canonicalize()?;
    let table = "[lock]\non = true\nwho = { only = [\"one\"] }\nplaces = [\"~/all/**/secret\", \"~/office-work/**/secret\"]\n";
    let rules = r#"{"permissions":{"deny":["Read(~/all/**/secret)","Read(~/office-work/**/secret)"]}}"#;
    for (file, text) in [
        (main.join("build/shell.toml"), table),
        (main.join(".claude/settings.json"), rules),
        (folder.join("all/a/b/secret"), "made up"),
        (folder.join("office-work/one/clone/secret"), "made up"),
        (folder.join("office-work/two/clone/secret"), "made up"),
        (folder.join("tasks/kept"), ""),
    ] {
        fs::create_dir_all(file.parent().ok_or("no folder")?)?;
        fs::write(file, text)?;
    }
    Origin::git(&main, &["init", "--quiet"])?;
    let tasks = folder.join("tasks");
    let state = Home::at(&folder).state_dir(&StoreId::of(&tasks)?);
    fs::create_dir_all(&state)?;
    let walk = |began: Timestamp| -> Outcome {
        Ok(Closed::of(&main, &folder)?.places(began)?.save(&state)?)
    };
    let check = || -> Result<(Option<i32>, String), Box<dyn Error>> {
        let mut co = installed.typed()?;
        co.args(["lock", "check", "--paths"])
            .env("HOME", &folder)
            .env("CO_STORE", &tasks);
        let ran = co.output()?;
        Ok((
            ran.status.code(),
            String::from_utf8([ran.stdout, ran.stderr].concat())?,
        ))
    };
    let unsought = |count: u32| {
        format!(
            "{count} of the places at any depth: no walk of the last two hours looked for them, so nobody knows what \
             reads there; the daemon walks each hour\n"
        )
    };
    let (code, said) = check()?;
    assert!(code == Some(3) && said.starts_with(&unsought(2)), "{said}");
    let now = Timestamp::now();
    walk(now - SignedDuration::from_hours(3))?;
    let (code, said) = check()?;
    assert!(code == Some(3) && said.starts_with(&unsought(2)), "{said}");
    let narrow = r#"{"permissions":{"deny":["Read(~/all/**/secret)"]}}"#;
    fs::write(main.join(".claude/settings.json"), narrow)?;
    walk(now)?;
    let (code, said) = check()?;
    assert!(code == Some(3) && said.starts_with(&unsought(1)), "{said}");

    fs::write(main.join(".claude/settings.json"), rules)?;
    walk(now)?;
    let count = format!(
        "3 closed at any depth, by the walk at {}; 2 of them in members' work folders\n",
        now.strftime("%H:%M UTC")
    );
    let (_, said) = check()?;
    let none = format!("{count}nothing in the closed places reads under the lock\n");
    assert!(said.starts_with(&none), "{said}");

    fs::hard_link(folder.join("all/a/b/secret"), folder.join("copy"))?;
    let (code, said) = check()?;
    assert!(
        code == Some(3)
            && said.contains("secret has a second name")
            && said.contains(&count),
        "{code:?}: {said}"
    );
    Ok(())
}

/// The lay that changes the lock names each member with a command from before, by its first word, and what the app started
/// apart from it; the next one, which changes nothing, tells of what began before that change alone. Breaks: tell of every
/// child of a session as a command; tell of one that began after; print a value; leave out the member's name; or take the
/// time of the last lay for that of the last change.
#[test]
fn a_lay_names_the_members_whose_commands_began_before_it() -> Outcome {
    let home = tempfile::tempdir()?;
    fs::create_dir(home.path().join("shut"))?;
    let installed = Installed::with(&settings("office"))?;
    let build = installed.0.path().join("build");
    fs::create_dir(&build)?;
    let table = "[lock]\non = true\nwho = { only = [\"one\"] }\nplaces = [\"~/shut\"]\n";
    fs::write(build.join("shell.toml"), table)?;
    Origin::git(installed.0.path(), &["init", "--quiet"])?;
    let tasks = tempfile::tempdir()?;
    let staff = tasks.path().join(FOLDER);
    fs::create_dir(&staff)?;
    let hires = ["cook", "waiter"].map(|name| {
        hired(
            "2026-12-17T09:00:00+00:00",
            &format!("local_{name}"),
            name,
            "developer",
        )
    });
    fs::write(staff.join("events.jsonl"), hires.join("\n") + "\n")?;
    let sessions = home.path().join(".claude/sessions");
    fs::create_dir_all(&sessions)?;

    // A session starts each line it reads as a program of its own: a command with Claude Code's settings, a helper without.
    let seat = |name: &str| -> Result<Seated, Box<dyn Error>> {
        let mut claude = Command::new("/bin/bash")
            .args([
                "-c",
                "while read -r line; do /bin/bash -c \"$line\" & done; wait",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .process_group(0)
            .spawn()?;
        let pid = Pid(i32::try_from(claude.id())?);
        let record = SessionRecord {
            pid: Some(pid.0),
            proc_start: Some(pid.read().ok_or("no process")?.start().started),
            host_session_id: Some(format!("local_{name}")),
            ..SessionRecord::default()
        };
        fs::write(
            sessions.join(format!("{}.json", pid.0)),
            serde_json::to_string(&record)?,
        )?;
        let lines = claude.stdin.take().ok_or("no input")?;
        let told = BufReader::new(claude.stdout.take().ok_or("no output")?);
        Ok(Seated {
            claude,
            lines,
            told,
        })
    };
    let (mut cook, waiter) = (seat("cook")?, seat("waiter")?);
    let command = |own: &str| {
        format!(
            "source /nowhere/shell-snapshots/a.sh 2>/dev/null; eval '{own}; echo runs; sleep 60; :'"
        )
    };
    let helper = "echo runs; sleep 61; :";
    let secret = command("KEY=made-up");
    for line in [helper, &secret] {
        cook.starts(line)?;
    }
    let lay = |who: Option<&str>| -> Result<String, Box<dyn Error>> {
        let mut co = installed.typed()?;
        co.args(["settings", "lay", "--lock"])
            .env("HOME", home.path())
            .env("CO_STORE", tasks.path());
        if let Some(who) = who {
            co.env(HOST_SESSION, who);
        }
        Ok(String::from_utf8(co.output()?.stderr)?)
    };

    let first = lay(None)?;
    assert!(first.contains("- cook: `KEY` since 20"), "{first}");
    assert!(first.contains("a plugin started (bash)"), "{first}");
    assert!(
        !first.contains("waiter") && !first.contains("made-up"),
        "{first}"
    );
    let counted = lay(Some("local_waiter"))?;
    assert!(
        counted.contains("commands of 1 members") && !counted.contains("KEY"),
        "{counted}"
    );

    // A start is told in full seconds, and on Linux up to two too early: `later` waits until one reads as after the lock.
    let laid = Timestamp::now().as_second();
    loop {
        let mut probe = Command::new("/bin/sleep").arg("0.1").spawn()?;
        let read = Pid(i32::try_from(probe.id())?).read();
        probe.wait()?;
        if read.ok_or("no process")?.since > laid {
            break;
        }
    }
    let later = command("later");
    cook.starts(&later)?;
    let same = lay(None)?;
    assert!(
        same.contains("`KEY`") && !same.contains("`later`"),
        "{same}"
    );
    fs::write(build.join("shell.toml"), table.replace("~/shut", "~/else"))?;
    let changed = lay(None)?;
    assert!(
        changed.contains("`KEY`") && changed.contains("`later`"),
        "{changed}"
    );
    drop((cook, waiter));
    let none = lay(None)?;
    assert!(
        !none.contains("began before") && !none.contains("older too"),
        "{none}"
    );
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

/// What stands for a session's claude, and where it reads what to start.
struct Seated {
    claude: Child,
    lines: ChildStdin,
    /// Where each of them says that it runs.
    told: BufReader<ChildStdout>,
}

impl Seated {
    /// Starts `line`, which runs once this returns.
    fn starts(&mut self, line: &str) -> Outcome {
        writeln!(self.lines, "{line}")?;
        let mut said = String::new();
        self.told.read_line(&mut said)?;
        assert_eq!(said, "runs\n", "{line}");
        Ok(())
    }
}

impl Drop for Seated {
    fn drop(&mut self) {
        // It leads a group of its own, which holds all it started.
        killpg(
            unistd::Pid::from_raw(self.claude.id().cast_signed()),
            Signal::SIGKILL,
        )
        .ok();
        drop(self.claude.wait());
    }
}

/// Breaks, each in turn: let every member look; let none; name a place to a member as the lock is laid or switched on, or to
/// a lead who did not ask for the paths.
#[test]
fn the_look_names_places_to_a_lead_and_a_count_to_the_others() -> Outcome {
    let home = tempfile::tempdir()?;
    let shut = home.path().join("shut");
    fs::create_dir(&shut)?;
    symlink("/", shut.join("out"))?;
    let installed = Installed::with(&settings("office"))?;
    let build = installed.0.path().join("build");
    fs::create_dir(&build)?;
    let table = "[lock]\non = true\nwho = { only = [\"one\"] }\nplaces = [\"~/shut\"]\nkept = [\"~/kept\"]\n";
    fs::write(build.join("shell.toml"), table)?;
    fs::create_dir(home.path().join("kept"))?;
    fs::write(home.path().join("kept/word"), "made up")?;
    fs::hard_link(home.path().join("kept/word"), home.path().join("copy"))?;
    Origin::git(installed.0.path(), &["init", "--quiet"])?;
    let tasks = tempfile::tempdir()?;
    let staff = tasks.path().join(FOLDER);
    fs::create_dir(&staff)?;
    let roles = ["developer", "team-lead", "manager"];
    let hires = roles.map(|role| {
        hired(
            "2026-12-17T09:00:00+00:00",
            &format!("local_{role}"),
            role,
            role,
        )
    });
    fs::write(staff.join("events.jsonl"), hires.join("\n") + "\n")?;
    let co =
        |who: &str, args: &[&str]| -> Result<(Option<i32>, String), Box<dyn Error>> {
            let ran = Command::new(installed.program()?)
                .args(args)
                .env("HOME", home.path())
                .env("CO_STORE", tasks.path())
                .env("CLAUDE_CODE_HOST_SESSION_ID", format!("local_{who}"))
                .output()?;
            let said = String::from_utf8([ran.stdout, ran.stderr].concat())?;
            Ok((ran.status.code(), said))
        };
    let named = |said: &str| said.contains("out leads out of it");
    let lay = ["settings", "lay", "--lock"];

    for lead in ["team-lead", "manager"] {
        let (code, said) = co(lead, &["lock", "check", "--paths"])?;
        assert!(
            code == Some(3) && named(&said) && said.contains("kept/word: has a name"),
            "{lead}, {code:?}: {said}"
        );
        let (code, said) = co(lead, &["lock", "check"])?;
        assert!(
            code == Some(3)
                && said.contains("1 way into closed places")
                && said.contains("have a name outside those places: 1\n")
                && !said.contains(&*home.path().to_string_lossy()),
            "{lead}, {code:?}: {said}"
        );
        assert_eq!(co(lead, &["lock", "off", "--paths"])?.0, Some(1), "{lead}");
        assert!(
            named(&co(lead, &["lock", "on"])?.1) && named(&co(lead, &lay)?.1),
            "{lead}"
        );
    }
    for other in ["developer", "nobody"] {
        let (code, said) = co(other, &["lock", "check"])?;
        let refused =
            said.contains("ask a team lead to run it") && !said.contains("shut");
        assert!(code == Some(1) && refused, "{other}, {code:?}: {said}");
        for args in [&["lock", "on"][..], &lay] {
            let said = co(other, args)?.1;
            let counted =
                said.contains("1 way into closed places") && !said.contains("shut");
            assert!(counted, "{other}, {args:?}: {said}");
        }
    }
    Ok(())
}

/// A home whose place `~/shut` a link leads out of, and a company whose lock closes that place.
fn shut_place() -> Result<(TempDir, Installed), Box<dyn Error>> {
    let home = tempfile::tempdir()?;
    let shut = home.path().join("shut");
    fs::create_dir(&shut)?;
    symlink("/", shut.join("out"))?;
    let installed = Installed::with(&settings("office"))?;
    let build = installed.0.path().join("build");
    fs::create_dir(&build)?;
    let table = "[lock]\non = true\nwho = { only = [\"one\"] }\nplaces = [\"~/shut\"]\n";
    fs::write(build.join("shell.toml"), table)?;
    Origin::git(installed.0.path(), &["init", "--quiet"])?;
    Ok((home, installed))
}

/// Breaks: take a store that is there and does not open for none; or refuse where none stands yet.
#[test]
fn a_store_that_does_not_open_leaves_nobody_a_terminal() -> Outcome {
    let (home, installed) = shut_place()?;
    let folder = tempfile::tempdir()?;
    let [unopened, missing] = ["round", "missing"].map(|name| folder.path().join(name));
    symlink("round", &unopened)?;
    let check = |tasks: &Path| -> Result<_, Box<dyn Error>> {
        let ran = installed
            .typed()?
            .args(["lock", "check", "--paths"])
            .env("HOME", home.path())
            .env("CO_STORE", tasks)
            .output()?;
        let said = String::from_utf8([ran.stdout, ran.stderr].concat())?;
        Ok((ran.status.code(), said))
    };

    let (code, said) = check(&unopened)?;
    let refused = said.contains("cannot tell who runs as a member")
        && said.contains(&unopened.display().to_string())
        && !said.contains("shut");
    assert!(code == Some(1) && refused, "{code:?}: {said}");

    let (code, said) = check(&missing)?;
    assert!(
        code == Some(3) && said.contains("out leads out of it"),
        "{code:?}: {said}"
    );
    Ok(())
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
            joint: false,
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
/// says so. Breaks: let `HeadCheck::lets` pass every request; check the head's own tree in place of the merge's; or tell
/// nothing of a pass.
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
    let refused = origin
        .lets(COMPANY, &ours)?
        .expect_err("a conflict stops the merge");
    assert!(
        refused.contains("conflicts with main") && refused.contains("docs/org.md"),
        "{refused}"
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
/// out; take the lints for silent where their file says nothing; ask one of a company without the file; or leave an entry
/// whose switch is on.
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
    fs::write(&shell, "closed = false\n")?;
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
        "`only_way` of memory.toml",
        "`only_read_by` of second-look.toml",
        "`asks_split` of routing.toml",
        "`asks_steps` of routing.toml",
        "`next_piece` of routing.toml",
        "`news` of routing.toml",
        "`named_rows_free` of routing.toml",
        "`reviewers_called` of routing.toml",
        "`gate.merge.self` of approvals.toml",
        "`next` of version.toml",
        "`follow` of version.toml",
        "`fresh_start` of routing.toml",
        "`asked` of lints.toml",
        "`closed` of shell.toml",
        "`refuse_crashed` of shell.toml",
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
        ("memory.toml", "only_way"),
        ("lanes.toml", "programs_need_gb"),
        ("lanes.toml", "silent"),
        ("triggers.toml", "long_run"),
        ("second-look.toml", "only_read_by"),
        ("routing.toml", "asks_split"),
        ("routing.toml", "asks_steps"),
        ("routing.toml", "next_piece"),
        ("routing.toml", "news"),
        ("routing.toml", "named_rows_free"),
        ("routing.toml", "reviewers_called"),
        ("approvals.toml", "gate.merge.self"),
        ("version.toml", "next"),
        ("version.toml", "follow"),
        ("routing.toml", "fresh_start"),
        ("lints.toml", "asked"),
        ("shell.toml", "closed"),
        ("shell.toml", "refuse_crashed"),
        ("shell.toml", "lock.on"),
    ];
    fs::write(&entries, all.map(|(file, key)| entry(file, key)).concat())?;
    assert_eq!(faults()?, Vec::<String>::new());
    fs::write(&shell, "closed = true\n")?;
    assert_eq!(
        faults()?,
        [
            "build/unreleased.toml: closed is on, by `closed` of shell.toml: take its entry out"
        ]
    );
    fs::write(&shell, "closed = false\n")?;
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
    let keys = ["next_piece", "news", "fresh_start"];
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

/// Breaks: take any role or any repository, so one spelled wrong guards nothing and nobody hears of it; or refuse one that
/// is spelled right.
#[test]
fn a_guard_of_changes_names_a_role_and_a_repository_whose_changes_go() -> Outcome {
    let checkout = Checkout::open()?;
    let root = checkout.0.path();
    let (home, env) = (Home::at(checkout.1.path()), Env::current());
    let lanes = root.join("build/lanes.toml");
    let text = fs::read_to_string(&lanes)?;
    let leaves = r#"
[leaves]
programs = ["cargo test"]
unpushed = ["ada/engine"]
unseen = []
threads = 4
guarded = { roles = ["developer", "develper"], repositories = ["ada/engine", "ada/engin"] }
"#;
    fs::write(&lanes, format!("{text}{leaves}"))?;
    let found = Found::at(root, &home, &env, &StaffRoll::Unread)?;
    let guards = |fault: &&String| fault.contains("lanes.toml");
    assert_eq!(
        found.wrong().iter().filter(guards).collect::<Vec<_>>(),
        [
            "build/lanes.toml: `guarded` names develper, no role of roles.toml",
            "build/lanes.toml: `guarded` names ada/engin, which `unpushed` does not name",
        ]
    );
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
    Ok(())
}

/// A clone of `acme/shop` in the office of an installed program with the sample's settings.
struct Shop(Installed);

impl Shop {
    /// One that holds `files`.
    fn with(files: &[&str]) -> Result<Shop, Box<dyn Error>> {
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
        for file in files {
            let file = clone.join(file);
            fs::create_dir_all(file.parent().ok_or("a file in a folder")?)?;
            fs::write(file, "")?;
        }
        shop.git(&clone, &["add", "."])?;
        Ok(shop)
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

/// A project that names the repository of a [`Shop`].
const PROJECTS: &str = "shop = [\"acme/shop\"]\n";

/// The command names what a repository with Rust below its top gets, and changes nothing in it.
#[test]
fn a_rust_project_is_set_up_by_one_command() -> Outcome {
    let shop = Shop::with(&["rust/Cargo.toml"])?;
    shop.setting("questions.toml", ASKS_WAYS)?;
    shop.setting("projects.toml", PROJECTS)?;
    let (code, said) = shop.set_up()?;
    assert_eq!(code, Some(0), "{said}");
    assert!(
        said.contains("traces: the daemon compiles its main branch"),
        "{said}"
    );
    assert!(!shop.clone().join(".github").exists());
    Ok(())
}

/// What is missing is told and ends the command with 3: questions about the ways, a project that names the repository, the
/// App on that account. Breaks: leave `asks_ways`, `compiled` or `reached` out of `SetUp::whole`; or refuse a company without
/// projects.
#[test]
fn a_project_hears_what_it_lacks() -> Outcome {
    let shop = Shop::with(&["Cargo.toml"])?;
    let (code, said) = shop.set_up()?;
    assert_eq!(code, Some(3), "{said}");
    assert!(said.contains("questions, missing"), "{said}");
    fs::remove_file(shop.0.0.path().join("build/projects.toml"))?;
    shop.setting("questions.toml", ASKS_WAYS)?;
    let (code, said) = shop.set_up()?;
    assert_eq!(code, Some(3), "{said}");
    assert!(said.contains("names `acme/shop` in no project"), "{said}");
    shop.setting("projects.toml", PROJECTS)?;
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

/// Break: take any repository for one of Rust.
#[test]
fn a_repository_without_rust_gets_nothing() -> Outcome {
    let shop = Shop::with(&["index.ts"])?;
    let (code, said) = shop.set_up()?;
    assert_eq!(code, Some(1), "{said}");
    assert!(said.contains("git knows no Cargo.toml"), "{said}");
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
    let for_nobody = fresh.replace("[\"dev-2\"]", "[]");
    let lanes = Build::compiled().text("lanes.toml")?;
    let (silent, room) = (
        format!("{lanes}\n[silent]\nafter = \"45m\"\n"),
        format!("programs_need_gb = 40\n{lanes}"),
    );
    let reader = Build::compiled().text("reader.toml")?;
    let (no_day, _) = reader.split_once("[day]").ok_or("a table of the days")?;
    let triggers = Build::compiled().text("triggers.toml")?;
    const ASKS: &str = "author = \"Answer each.\"\nasked_at_once = { small = 1, large = 1, lines = 9 }\n";
    const QUESTION: &str = "question = { name = \"one\", text = \"Is it?\", card = \"cards/developer.md:4\" }\n";
    let asks = |more: &str| format!("{ASKS}{more}");
    let closes = asks(&QUESTION.replacen("question", "closing", 1));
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
        ("shell.toml", "closed", "", SwitchPosition::Off),
        (
            "shell.toml",
            "closed",
            "closed = false\n",
            SwitchPosition::Off,
        ),
        (
            "shell.toml",
            "closed",
            "closed = true\n",
            SwitchPosition::On,
        ),
        ("shell.toml", "lock.on", "", SwitchPosition::Off),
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
        ("fresh.toml", "for", &fresh, SwitchPosition::On),
        ("fresh.toml", "for", &for_nobody, SwitchPosition::Off),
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
        ("triggers.toml", "long_run", &triggers, SwitchPosition::On),
        (
            "triggers.toml",
            "long_run",
            "rule = []\n",
            SwitchPosition::Off,
        ),
        ("questions.toml", "closing", ASKS, SwitchPosition::Off),
        ("questions.toml", "closing", &closes, SwitchPosition::On),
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
