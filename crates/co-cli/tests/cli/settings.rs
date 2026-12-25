//! A program of any company: which one it serves, by the settings file beside it, and what it says without one.

use std::error::Error;
use std::fs::{self, Permissions};
use std::io::{BufRead as _, BufReader};
use std::os::unix::fs::{PermissionsExt as _, symlink};
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use co_core::daemon::{Stamp, StoreId};
use co_core::{Acts, Build, Home};
use co_fixtures::github::Repo;
use co_fixtures::store::GitStore;
use co_store::log::LogRow as _;
use co_store::roster::{Change, FOLDER};
use tempfile::TempDir;

use crate::ran::{Ran, short_home};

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
        let dir = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR"))?;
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
        Ok(Command::new(self.program()?).args(["hook", "settings"]).output()?)
    }

    /// What it says as it refuses to run.
    fn refusal(&self) -> Result<String, Box<dyn Error>> {
        let ran = self.hooks()?;
        assert_eq!(ran.status.code(), Some(1));
        assert_eq!(String::from_utf8(ran.stdout)?, "");
        Ok(String::from_utf8(ran.stderr)?)
    }
}

/// Break: read the settings it was built with first.
#[test]
fn one_program_serves_the_company_of_the_file_beside_it() -> Outcome {
    for checkout in ["office", "studio"] {
        let ran = Installed::with(&settings(checkout))?.hooks()?;
        assert!(ran.status.success(), "{}", String::from_utf8_lossy(&ran.stderr));
        let out = String::from_utf8(ran.stdout)?;
        assert!(out.contains(&format!("$HOME/{checkout}/bin/co")), "{out}");
    }
    Ok(())
}

/// A checkout of the sample company, with a search that holds back each text with `zebra` in it.
struct Checkout(TempDir);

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
        let search = dir.path().join("build/names.sh");
        fs::write(&search, "#!/bin/sh\n! grep -q zebra\n")?;
        fs::set_permissions(&search, Permissions::from_mode(0o755))?;
        Ok(Checkout(dir))
    }

    /// `file` with `from` written over by `to`.
    fn turned(self, file: &str, from: &str, to: &str) -> Result<Checkout, Box<dyn Error>> {
        let path = self.0.path().join(file);
        let text = fs::read_to_string(&path)?;
        assert!(text.contains(from), "{file}: {from}");
        fs::write(&path, text.replacen(from, to, 1))?;
        Ok(self)
    }

    /// What `co settings check` prints of it, one line for each fault; its exit code says whether there is one.
    fn faults(&self) -> Result<Vec<String>, Box<dyn Error>> {
        let installed = Installed::with(&settings("office"))?;
        let ran = Command::new(installed.program()?)
            .args(["settings", "check"])
            .arg(self.0.path())
            .output()?;
        let faults: Vec<String> = String::from_utf8(ran.stdout)?.lines().map(str::to_owned).collect();
        assert_eq!(
            ran.status.success(),
            faults.is_empty(),
            "{}",
            String::from_utf8_lossy(&ran.stderr)
        );
        Ok(faults)
    }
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
        ("secret = true", "secret = false", "\"ghp_{36}\": it counts as a secret"),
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
        ("gives = \"taken\"", "gives = { over = \"off\" }", "dev-1 takes it"),
        ("held = false", "held = true", "\"The page loads faster.\" goes out"),
    ] {
        let faults = Checkout::open()?.turned(expected, from, to)?.faults()?;
        assert!(faults.iter().any(|fault| fault.contains(told)), "{told}: {faults:#?}");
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
/// Break: compare what fires alone, and a line that names a rule nobody has passes where nothing fires.
#[test]
fn a_line_names_the_rules_that_its_call_fires() -> Outcome {
    let rules =
        "[[rule]]\nname = \"listing\"\nwhen = [{ command = '^ls' }]\nsay = { live = true, line = \"Look closely.\" }\n";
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
    assert!(told("[\"listing\"]")?.is_empty(), "{:#?}", told("[\"listing\"]")?);
    let faults = told("[]")?;
    assert!(faults[0].ends_with("fires listing, not nothing"), "{faults:#?}");
    let faults = told("[\"gone\"]")?;
    assert!(faults[0].ends_with("triggers.toml has no rule gone"), "{faults:#?}");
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
        ("in = \"note\"", "in = \"letter\"", "unknown variant `letter`"),
        (
            "texts = [\"ghp_{36}\"",
            "texts = [\"{key}\"",
            "nothing fills the blank {key}",
        ),
    ] {
        let faults = Checkout::open()?.turned("build/expected.toml", from, to)?.faults()?;
        assert!(faults.iter().any(|fault| fault.contains(told)), "{told}: {faults:#?}");
    }
    let checkout = Checkout::open()?;
    let file = checkout.0.path().join("build/expected.toml");
    let text = fs::read_to_string(&file)?.replace(name, "");
    fs::write(&file, format!("name = []\n{text}"))?;
    let faults = checkout.faults()?;
    assert!(
        faults.iter().any(|fault| fault.contains("a kind without a line")),
        "{faults:#?}"
    );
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

/// `co update` writes the settings its own program lacks, as origin's main holds them, and starts again with them: here
/// it then stops, as the checkout is off main. Break: refuse the update like any other command.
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
    assert!(said.contains("the main checkout is on aside, not main"), "{said}");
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
    let installed = Installed::with(&format!("colour = \"red\"\n{}", settings("office")))?;

    let said = installed.refusal()?;

    let named = format!("co: {} does not read: ", installed.file()?.display());
    assert!(said.starts_with(&named) && said.contains("colour"), "{said}");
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
        assert!(ran.status.success(), "{}", String::from_utf8_lossy(&ran.stderr));
        let out = String::from_utf8(ran.stdout)?;
        let repos = out.lines().skip(1).filter_map(|line| line.strip_prefix("# "));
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

    assert_eq!(serde_json::from_str::<Stamp>(&line)?.build.as_deref(), Some(BUILD));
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
        fs::copy(Build::compiled().path().join(Build::ORG), build.join(Build::ORG))?;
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
        assert!(ran.err.contains("approvals.toml"), "{stopped:?}: {}", ran.err);
    }
    assert!(!company.tasks().join("T-0001").exists());
    Ok(())
}
