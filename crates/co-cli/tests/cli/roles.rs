//! `co roles` on the binary: SessionStart's own line through a launcher, which starts no git when nothing
//! is new, and every line a session's start runs, which start no process then; a second sync at a pin already served,
//! which starts no git and writes nothing; the keep lines a sync drops, a member's earlier pin among them; and what its
//! command line refuses. A `git`, `gh` and `python3` first on PATH log every one co starts.

use std::collections::BTreeMap;
use std::error::Error;
use std::fmt;
use std::fs;
use std::io::ErrorKind;
use std::os::unix::fs::{MetadataExt, symlink};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::{Mutex, PoisonError};
use std::thread;

use co_cli::main_head::{KeptGate, MainHead};
use co_core::company::CHECKOUT;
use co_core::{AskedMethod, At, Build, Clock, Config, Env};
use co_fixtures::github::Repo;
use co_fixtures::roles::{ORG, REVIEWER, ROLES, THINKING};
use co_fixtures::tasks::{TaskFolder, session};
use co_fixtures::{Prepared, Program};
use co_roles::roles::{Catalog, Checkout, Compose, EXPORT, PROMPTS, Personality};
use co_store::roster::{Change, FOLDER};
use jiff::Timestamp;
use tempfile::TempDir;

type Outcome<T = ()> = Result<T, Box<dyn Error>>;

/// The commit the fixture's `build/roles.toml` names, replaced with the personality remote's.
const FIXTURE_PIN: &str = "cccccccccccccccccccccccccccccccccccccccc";
/// A launcher that names its checkout and runs that checkout's binary.
const LAUNCHER: &str = r#"#!/bin/sh
here=$(cd "$(dirname "$0")/.." && pwd -P)
CO_CHECKOUT="$here" exec "$here/bin/co-current" "$@"
"#;
/// The tools a session's start could start, each logged by a script of its name first on PATH.
const LOGGED: [&str; 3] = ["git", "gh", "python3"];

/// What a run printed and how it exited.
struct Done {
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

impl Done {
    fn of(output: Output) -> Outcome<Done> {
        Ok(Done {
            code: output.status.code(),
            stdout: String::from_utf8(output.stdout)?,
            stderr: String::from_utf8(output.stderr)?,
        })
    }
}

impl fmt::Display for Done {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "exit {:?}\nstdout:\n{}\nstderr:\n{}",
            self.code, self.stdout, self.stderr
        )
    }
}

/// A personality remote, a company checkout pinned to it with its agents committed and its launcher running this
/// build's binary, a task store with one open task, and a logging `git`.
struct World {
    dir: TempDir,
    root: PathBuf,
    tasks: TaskFolder,
    task: String,
    pin: String,
}

impl World {
    fn open() -> Outcome<World> {
        static PERSONALITY: Prepared = Prepared::new("personality", |remote| {
            for (path, text) in [
                ("agents/CORE.md", "# Core\n\n- **LN-59** Answer first.\n"),
                ("agents/developer.md", "# Developer\n\nTests first.\n"),
                ("agents/reviewer.md", "# Reviewer\n\nVerify each finding.\n"),
                ("roles/THINKING.md", THINKING),
                ("roles/HABITS.md", "# Habits\n"),
            ] {
                write(&remote.join(path), text)?;
            }
            remote.init("main");
            remote.run(&["add", "."]);
            remote.run(&["commit", "-qm", "cards"]);
            Ok(())
        });
        let dir = TempDir::new()?;
        let remote = dir.path().join("personality");
        PERSONALITY.copy(&remote)?;
        let personality = remote.run(&["rev-parse", "HEAD"]);
        let root = dir.path().join("company");
        write(&root.join("docs/org.md"), ORG)?;
        let roles = format!("{ROLES}\n{REVIEWER}").replace(FIXTURE_PIN, &personality);
        write(&root.join("build/roles.toml"), &roles)?;
        let build = Build::compiled();
        let copied = Command::new("cp")
            .arg("-R")
            .arg(build.path().join("templates"))
            .arg(root.join("build"))
            .status()?;
        if !copied.success() {
            return Err(format!("copying the templates: {copied}").into());
        }
        let launcher = root.join("bin/co");
        fs::create_dir_all(root.join("bin"))?;
        launcher.script(LAUNCHER)?;
        symlink(env!("CARGO_BIN_EXE_co"), root.join("bin/co-current"))?;
        root.init("main");
        root.run(&["remote", "add", "origin", &root.display().to_string()]);
        let catalog = Catalog::load(&Build::at(root.join("build")))?;
        let personality = Personality::new(&root, catalog.pin.clone(), Some(remote.display().to_string()));
        personality.sync()?;
        Compose {
            root: &root,
            catalog: &catalog,
        }
        .write(&personality)?;
        root.run(&["add", "build", "docs", ".claude"]);
        root.run(&["commit", "-qm", "cards"]);
        root.run(&["fetch", "-q", "origin"]);
        let pin = root.run(&["rev-parse", "HEAD"]);
        let log = dir.path().join("git.log");
        for tool in LOGGED {
            let Some(real) = Env::current().real().which_real(tool, dir.path()) else {
                continue;
            };
            let logging = format!(
                "#!/bin/sh\necho \"{tool} $*\" >> '{}'\nexec '{}' \"$@\"\n",
                log.display(),
                real.display()
            );
            let shim = dir.path().join("shims").join(tool);
            fs::create_dir_all(dir.path().join("shims"))?;
            shim.script(&logging)?;
        }
        let company = dir.path().join("home").join(&*CHECKOUT);
        fs::create_dir_all(company.parent().ok_or("a folder above the company")?)?;
        symlink(&root, &company)?;
        let tasks = TaskFolder::open();
        let task = tasks.create("A task", &session("local_m")).id;
        Ok(World {
            dir,
            root,
            tasks,
            task,
            pin,
        })
    }

    /// This process's environment with the logging tools first on PATH.
    fn env(&self) -> Env {
        let mut env = Env::current();
        env.0.insert("PATH".into(), self.path().into());
        env
    }

    /// PATH with the logging tools first.
    fn path(&self) -> String {
        let shims = self.dir.path().join("shims");
        format!("{}:{}", shims.display(), std::env::var("PATH").unwrap_or_default())
    }

    /// `co <args>` as a member runs it in the company checkout on the task store.
    fn co(&self, args: &[&str]) -> Outcome<Done> {
        self.co_in(&self.root, args)
    }

    /// `co <args>` of the company checkout as a member runs it in `folder`.
    fn co_in(&self, folder: &Path, args: &[&str]) -> Outcome<Done> {
        let output = Command::new(env!("CARGO_BIN_EXE_co"))
            .args(args)
            .env_clear()
            .env("PATH", self.path())
            .env("HOME", self.dir.path().join("home"))
            .env("CO_CHECKOUT", &self.root)
            .env("CO_STORE", self.tasks.root())
            .env("CLAUDE_CODE_HOST_SESSION_ID", "local_dev")
            .current_dir(folder)
            .output()?;
        Done::of(output)
    }

    /// `co roles sync --pin <the company's commit> --task <the open task>`.
    fn sync(&self) -> Outcome<Done> {
        self.co(&["roles", "sync", "--pin", &self.pin, "--task", &self.task])
    }

    /// `co roles sync --pin <pin> --task <name>`, as a member's card has it run.
    fn sync_as(&self, pin: &str, name: &str) -> Outcome<Done> {
        self.co(&["roles", "sync", "--pin", pin, "--task", name])
    }

    /// The developer `name`, hired with the session `local_<key>`.
    fn hire(&self, name: &str, key: &str) -> Outcome {
        let hired = Change::Hired {
            at: "2026-12-18T10:00:00+00:00".parse::<At>()?,
            session: format!("local_{key}"),
            name: name.to_owned(),
            role: "developer".to_owned(),
            harness: "claude".to_owned(),
        };
        let line = hired.line()?;
        self.tasks
            .store()
            .write(|write| write.add_lines(FOLDER, &[line], "staff hire"))?;
        Ok(())
    }

    /// A new commit on main, fetched as origin's: a newer pin.
    fn commit_again(&self) -> Outcome<String> {
        write(&self.root.join("docs/next.md"), "# Next\n")?;
        self.root.run(&["add", "docs"]);
        self.root.run(&["commit", "-qm", "next"]);
        self.root.run(&["fetch", "-q", "origin"]);
        Ok(self.root.run(&["rev-parse", "HEAD"]))
    }

    /// The folder holding the prompts of `pin`.
    fn prompts(&self, pin: &str) -> PathBuf {
        self.root.join(EXPORT).join(format!("{pin}{PROMPTS}"))
    }

    /// `line` run as Claude Code runs a SessionStart hook in the company checkout for the session `local_<key>`, its
    /// store the task folder.
    fn session_start_of(&self, line: &str, key: &str) -> Outcome<Done> {
        let output = Command::new("sh")
            .arg("-c")
            .arg(line)
            .env_clear()
            .env("PATH", self.path())
            .env("HOME", self.dir.path().join("home"))
            .env("CLAUDE_PROJECT_DIR", &self.root)
            .env("CO_STORE", self.tasks.root())
            .env("CLAUDE_CODE_HOST_SESSION_ID", format!("local_{key}"))
            .current_dir(&self.root)
            .output()?;
        Done::of(output)
    }

    /// `line` run as Claude Code runs a SessionStart hook in the company checkout.
    fn session_start(&self, line: &str) -> Outcome<Done> {
        let output = Command::new("sh")
            .arg("-c")
            .arg(line)
            .env_clear()
            .env("PATH", self.path())
            .env("HOME", self.dir.path().join("home"))
            .env("CLAUDE_PROJECT_DIR", &self.root)
            .current_dir(&self.root)
            .output()?;
        Done::of(output)
    }

    /// The command lines of the logged tools started since the last [`World::forget_gits`].
    fn gits(&self) -> Outcome<Vec<String>> {
        match fs::read_to_string(self.dir.path().join("git.log")) {
            Ok(text) => Ok(text.lines().map(str::to_owned).collect()),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(Vec::new()),
            Err(e) => Err(e.into()),
        }
    }

    fn forget_gits(&self) -> Outcome {
        let log = self.dir.path().join("git.log");
        match fs::remove_file(log) {
            Err(e) if e.kind() != ErrorKind::NotFound => Err(e.into()),
            _ => Ok(()),
        }
    }

    /// The keep list: each pin with the tasks that keep it.
    fn kept(&self) -> Outcome<Vec<(String, Vec<String>)>> {
        Ok(Checkout(self.root.clone()).kept()?.into_iter().collect())
    }
}

/// Size, mode, modification time and link target of every entry under `folder`, links not followed.
type Snapshot = BTreeMap<PathBuf, (u64, u32, i64, i64, Option<PathBuf>)>;

fn snapshot(folder: &Path) -> Outcome<Snapshot> {
    let mut found = Snapshot::new();
    let mut folders = vec![folder.to_path_buf()];
    while let Some(next) = folders.pop() {
        for entry in fs::read_dir(&next)? {
            let path = entry?.path();
            let meta = fs::symlink_metadata(&path)?;
            let target = meta.is_symlink().then(|| fs::read_link(&path)).transpose()?;
            if meta.is_dir() {
                folders.push(path.clone());
            }
            found.insert(path, (meta.len(), meta.mode(), meta.mtime(), meta.mtime_nsec(), target));
        }
    }
    Ok(found)
}

/// The commands a session's start runs in the company's checkout, the one for the `startup` source first;
/// a company's own tests hold its `.claude/settings.json` to them.
fn start_hooks() -> [String; 4] {
    let co = format!("\"$HOME/{CHECKOUT}/bin/co\"");
    [
        "\"$CLAUDE_PROJECT_DIR\"/bin/co roles hook".to_owned(),
        format!("{co} shims"),
        format!("{co} staff card --hook"),
        format!("{co} recall --topics || true"),
    ]
}

/// `text` at `path`, its folders made.
fn write(path: &Path, text: &str) -> Outcome {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    Ok(fs::write(path, text)?)
}

/// Y1: a pin is a commit, so its folder is written once and skipped after. Break: resolve the pin, or read its prompts
/// from git, on a sync whose task already keeps a served pin.
#[test]
fn a_second_sync_at_the_same_pin_starts_no_git_process_and_writes_nothing() -> Outcome {
    let world = World::open()?;
    let first = world.sync()?;
    assert_eq!(first.code, Some(0), "{first}");
    let prompts = world.root.join(EXPORT).join(format!("{}{PROMPTS}", world.pin));
    assert!(prompts.join("developer.md").is_file(), "{first}");
    assert!(
        !world.gits()?.is_empty(),
        "the first sync reads the pin's prompts from git"
    );
    assert_eq!(world.kept()?, [(world.pin.clone(), vec![world.task.clone()])]);
    world.forget_gits()?;
    let before = snapshot(&world.root)?;
    let second = world.sync()?;
    assert_eq!(second.code, Some(0), "{second}");
    let held = format!(
        "{EXPORT}/{}{PROMPTS}/ holds the prompts of task pin {}\n",
        world.pin,
        &world.pin[..7]
    );
    assert_eq!(second.stdout, held, "{second}");
    assert_eq!(world.gits()?, Vec::<String>::new());
    assert_eq!(snapshot(&world.root)?, before);
    Ok(())
}

/// A pin without role prompts serves none: the sync names what main lacks and says of no folder that it holds them.
/// Break: name every kept pin's folder.
#[test]
fn a_pin_without_role_prompts_is_named_and_never_as_served() -> Outcome {
    let world = World::open()?;
    world.root.run(&["rm", "-rq", "--cached", ".claude/agents"]);
    world.root.run(&["commit", "-qm", "no prompts"]);
    world.root.run(&["fetch", "-q", "origin"]);
    let bare = world.root.run(&["rev-parse", "HEAD"]);
    let synced = world.sync_as(&bare, &world.task)?;
    assert_eq!(synced.code, Some(1), "{synced}");
    let lacks = format!(".claude/agents is missing at {}: `co roles gen` writes it", &bare[..7]);
    assert!(synced.stdout.contains(&lacks), "{synced}");
    assert!(!synced.stdout.contains("holds the prompts"), "{synced}");
    assert!(!world.prompts(&bare).exists(), "{synced}");
    Ok(())
}

/// `co roles check` and `co roles gen` work on the checkout they are called in, though the main one's `bin/co` starts
/// them; outside the company's repository they take the main one. Break: read `CO_CHECKOUT` alone.
#[test]
fn check_and_gen_take_the_checkout_they_are_called_in() -> Outcome {
    let world = World::open()?;
    let first = world.sync()?;
    assert_eq!(first.code, Some(0), "{first}");
    let tree = fs::canonicalize(world.dir.path())?.join("branch");
    world
        .root
        .run(&["worktree", "add", "-q", "-b", "branch", &tree.display().to_string()]);
    let card = tree.join(".claude/agents/developer.md");
    let composed = fs::read_to_string(&card)?;
    write(&card, &format!("{composed}<<<<<<< a conflict mark\n"))?;

    let drifted = world.co_in(&tree.join("docs"), &["roles", "check"])?;
    assert_eq!(drifted.code, Some(3), "{drifted}");
    assert!(
        drifted
            .stdout
            .starts_with(&format!("company checkout: {}\n", tree.display())),
        "{drifted}"
    );
    assert!(drifted.stdout.contains("developer.md"), "{drifted}");

    let written = world.co_in(&tree, &["roles", "gen"])?;
    assert_eq!(written.code, Some(0), "{written}");
    assert_eq!(fs::read_to_string(&card)?, composed);
    let clean = world.co_in(&tree, &["roles", "check"])?;
    assert_eq!(clean.code, Some(0), "{clean}");

    write(&card, "drifted again\n")?;
    let outside = world.co_in(world.dir.path(), &["roles", "check"])?;
    assert_eq!(outside.code, Some(0), "{outside}");
    let main = format!("company checkout: {}\n", world.root.display());
    assert!(outside.stdout.starts_with(&main), "{outside}");
    Ok(())
}

/// `co roles show` reads the checkout of its `bin/co` and names it on standard error to a caller who stands in another
/// one, its output unchanged. Break: drop the line; the caller takes the file for its branch's.
#[test]
fn show_names_the_checkout_it_reads_to_a_caller_in_another() -> Outcome {
    let world = World::open()?;
    let tree = fs::canonicalize(world.dir.path())?.join("branch");
    world
        .root
        .run(&["worktree", "add", "-q", "-b", "branch", &tree.display().to_string()]);
    let show = ["roles", "show", "agents/developer.md"];
    let here = world.co(&show)?;
    assert_eq!((here.code, here.stderr.as_str()), (Some(0), ""), "{here}");
    let there = world.co_in(&tree, &show)?;
    assert_eq!((there.code, &there.stdout), (Some(0), &here.stdout), "{there}");
    let (read, own) = (world.root.display(), tree.display());
    let told = format!("co roles: this reads {read}; for {own}, where you stand, run {own}/bin/co\n");
    assert_eq!(there.stderr, told);
    Ok(())
}

/// Y1: the SessionStart hook is one call of the Rust binary, through the company's launcher, that starts no git when
/// nothing is new, and tells the session what is wrong without failing it. Break: point the hook at another command,
/// or run git in the launcher or the hook with nothing new.
#[test]
fn sessionstart_runs_its_own_line_on_the_rust_binary() -> Outcome {
    let world = World::open()?;
    let [line, ..] = &start_hooks();
    let first = world.sync()?;
    assert_eq!(first.code, Some(0), "{first}");
    world.forget_gits()?;
    let before = snapshot(&world.root)?;
    let quiet = world.session_start(line)?;
    assert_eq!(
        (quiet.code, quiet.stdout.as_str(), quiet.stderr.as_str()),
        (Some(0), "", ""),
        "{quiet}"
    );
    assert_eq!(world.gits()?, Vec::<String>::new());
    assert_eq!(snapshot(&world.root)?, before);
    let developer = world.root.join(".claude/agents/developer.md");
    fs::write(&developer, fs::read_to_string(&developer)? + "\nedited\n")?;
    let told = world.session_start(line)?;
    assert_eq!(told.code, Some(0), "{told}");
    let differs = "co roles check: .claude/agents/developer.md differs from the composed text. Stop and tell the \
                   manager.\n";
    assert_eq!(told.stdout, differs, "{told}");
    assert_eq!(world.gits()?, Vec::<String>::new());
    Ok(())
}

/// Y-h: a session's start with nothing new starts no process: every line SessionStart runs at a start, `co staff
/// card --hook` among them, which finds the main checkout from its files. The session is off the staff: a member's
/// card pins origin's main in the checkout the binary was built from, which a test cannot set, and
/// `a_cards_pin_is_read_from_the_ref_files_without_a_process` covers it. Break: ask git for the main checkout.
#[test]
fn a_session_start_with_nothing_new_starts_no_process() -> Outcome {
    let world = World::open()?;
    let first = world.sync()?;
    assert_eq!(first.code, Some(0), "{first}");
    world.forget_gits()?;
    for line in start_hooks() {
        let ran = world.session_start_of(&line, "visitor")?;
        assert_eq!(ran.code, Some(0), "{line}: {ran}");
    }
    assert_eq!(world.gits()?, Vec::<String>::new());
    Ok(())
}

/// Y-h: a card's pin is origin's main read from the main checkout's ref files, packed or not, with no process; git
/// answers only where the files hold none. Break: ask git first in `MainHead::pin`.
#[test]
fn a_cards_pin_is_read_from_the_ref_files_without_a_process() -> Outcome {
    let world = World::open()?;
    let env = world.env();
    assert_eq!(MainHead::of(&env, &world.root).pin()?, world.pin);
    world.root.run(&["pack-refs", "--all"]);
    assert_eq!(MainHead::of(&env, &world.root).pin()?, world.pin);
    assert_eq!(world.gits()?, Vec::<String>::new());
    world.root.run(&["update-ref", "-d", "refs/remotes/origin/main"]);
    assert_eq!(MainHead::of(&env, &world.root).pin()?, world.pin);
    let gits = world.gits()?;
    assert!(gits.iter().any(|line| line.starts_with("git fetch")), "{gits:?}");
    Ok(())
}

/// A file of origin's main is read from the newest commit there: an edit the main checkout's folder holds does not
/// count, nor a commit on a branch, and a file main does not hold is refused by its name. Break: read the folder in
/// `MainHead::file`, or leave out its fetch.
#[test]
fn a_file_of_main_is_read_from_its_newest_commit() -> Outcome {
    let world = World::open()?;
    let env = world.env();
    let (root, path) = (&world.root, "build/approvals.toml");
    let head = MainHead::of(&env, root);
    let absent = head.file(path).map_err(|refused| refused.to_string());
    assert!(absent.as_ref().is_err_and(|why| why.contains(path)), "{absent:?}");
    write(&root.join(path), "one\n")?;
    root.run(&["add", path]);
    root.run(&["commit", "-qm", "approvals"]);
    root.run(&["switch", "-qc", "topic"]);
    write(&root.join(path), "two\n")?;
    root.run(&["commit", "-qam", "another"]);
    write(&root.join(path), "three\n")?;
    assert_eq!(head.file(path)?, "one\n");
    Ok(())
}

/// What decides a merge, a pressed one too, is the gate main holds: neither the loaded one nor an edit in the main
/// checkout's folder. Break: answer the loaded config in `MainHead::gated`.
#[test]
fn a_merge_is_decided_by_the_gate_main_holds() -> Outcome {
    let world = World::open()?;
    let env = world.env();
    let (root, path) = (&world.root, "build/approvals.toml");
    let sample = Build::compiled();
    let (loaded, approvals) = (Config::load(&sample)?, sample.text("approvals.toml")?);
    let method = |asked: &str| {
        let row = r#""ada/company" = "squash""#;
        assert!(approvals.contains(row), "{row}");
        approvals.replace(row, &format!(r#""ada/company" = "{asked}""#))
    };
    write(&root.join(path), &method("merge"))?;
    root.run(&["add", path]);
    root.run(&["commit", "-qm", "approvals"]);
    write(&root.join(path), &method("rebase"))?;
    let gated = MainHead::of(&env, root).gated(&loaded)?;
    assert_eq!(
        gated.approvals.merge.method_of(&"ada/company".parse()?),
        AskedMethod::Merge
    );
    Ok(())
}

/// Many looks at once fetch main once, and a gate that main changed counts once the time is over, or right after a
/// forget, as before a press. A fetch that failed is not kept. Breaks, each in turn: fetch at every ask; keep it for
/// good; leave out what `forget` does.
#[test]
fn many_looks_fetch_the_gate_once_for_a_while() -> Outcome {
    let world = World::open()?;
    let (root, path) = (&world.root, "build/approvals.toml");
    let sample = Build::compiled();
    let (loaded, approvals) = (Config::load(&sample)?, sample.text("approvals.toml")?);
    let row = r#""ada/company" = "squash""#;
    assert!(approvals.contains(row), "{row}");
    let on_main = |asked: &str| -> Outcome {
        let text = approvals.replace(row, &format!(r#""ada/company" = "{asked}""#));
        write(&root.join(path), &text)?;
        root.run(&["add", path]);
        root.run(&["commit", "-qm", asked]);
        Ok(())
    };
    let now = Mutex::new("2026-05-04T12:00:00Z".parse::<Timestamp>()?);
    let gate = KeptGate::of(world.env(), root.clone(), loaded, Hand(&now));
    let method = || -> Outcome<AskedMethod> {
        let config = gate.config()?;
        Ok(config.approvals.merge.method_of(&"ada/company".parse()?))
    };
    assert!(gate.config().is_err(), "main holds no approvals yet");

    on_main("merge")?;
    let read = thread::scope(|scope| {
        let asks: Vec<_> = (0..4).map(|_| scope.spawn(|| gate.config().is_ok())).collect();
        asks.into_iter().all(|ask| ask.join().is_ok_and(|read| read))
    });
    assert!(read, "each look reads the gate");

    on_main("rebase")?;
    assert_eq!(method()?, AskedMethod::Merge, "one fetch serves for a while");
    *now.lock().unwrap_or_else(PoisonError::into_inner) += KeptGate::<Hand<'_>>::FOR;
    assert_eq!(method()?, AskedMethod::Rebase, "the time is over");

    on_main("squash")?;
    gate.forget();
    assert_eq!(method()?, AskedMethod::Squash, "nothing is kept past a forget");
    Ok(())
}

/// A clock that a test moves by hand.
struct Hand<'t>(&'t Mutex<Timestamp>);

impl Clock for Hand<'_> {
    fn now(&self) -> Timestamp {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Y-h: a member moved to a new pin drops its old one when nobody else names it, and keeps it while another member
/// does. Break: keep every pin a member synced, or drop a pin another member still names.
#[test]
fn a_member_moved_to_a_new_pin_drops_its_old_one_unless_another_member_keeps_it() -> Outcome {
    let world = World::open()?;
    world.hire("dev-1", "dev1")?;
    world.hire("dev-2", "dev2")?;
    let old = world.pin.clone();
    for name in ["dev-1", "dev-2"] {
        let ran = world.sync_as(&old, name)?;
        assert_eq!(ran.code, Some(0), "{ran}");
    }
    let new = world.commit_again()?;
    let moved = world.sync_as(&new, "dev-1")?;
    assert_eq!(moved.code, Some(0), "{moved}");
    assert_eq!(
        world.kept()?,
        [
            (old.clone(), vec!["dev-2".to_owned()]),
            (new.clone(), vec!["dev-1".to_owned()])
        ]
    );
    assert!(world.prompts(&old).join("developer.md").is_file(), "{moved}");
    let both = world.sync_as(&new, "dev-2")?;
    assert_eq!(both.code, Some(0), "{both}");
    assert_eq!(
        world.kept()?,
        [(new.clone(), vec!["dev-1".to_owned(), "dev-2".to_owned()])]
    );
    assert!(!world.prompts(&old).exists(), "{both}");
    assert!(world.prompts(&new).join("developer.md").is_file(), "{both}");
    Ok(())
}

/// Y1: pins no standing member or open task names are dropped. Break: keep every line the list holds.
#[test]
fn a_sync_drops_the_keep_lines_no_open_task_or_standing_member_names() -> Outcome {
    let world = World::open()?;
    Checkout(world.root.clone()).keep(&world.pin, "T-0999")?;
    let ran = world.sync()?;
    assert_eq!(ran.code, Some(0), "{ran}");
    assert!(
        ran.stdout
            .contains("dropped 1 keep lines no open task or standing member names"),
        "{ran}"
    );
    assert_eq!(world.kept()?, [(world.pin.clone(), vec![world.task.clone()])]);
    Ok(())
}

/// test_release_needs_a_flag
#[test]
fn release_needs_a_flag() -> Outcome {
    let world = World::open()?;
    let ran = world.co(&["roles", "release"])?;
    assert_eq!(ran.code, Some(2), "{ran}");
    assert!(ran.stderr.contains("--task") && ran.stderr.contains("--work"), "{ran}");
    Ok(())
}

/// test_brief_and_review_refuse_to_run_without_the_task_pin
#[test]
fn brief_and_review_refuse_to_run_without_the_task_pin() -> Outcome {
    let world = World::open()?;
    let pr = "https://github.com/ada/company/pull/5";
    for args in [
        &[
            "roles",
            "brief",
            "developer",
            "--task",
            "T-0001",
            "--name",
            "dev",
            "--manager",
            "local_abc",
        ][..],
        &["roles", "review", pr, "--name", "review-5", "--manager", "local_abc"],
    ] {
        let ran = world.co(args)?;
        assert_eq!(ran.code, Some(2), "{ran}");
        assert!(ran.stderr.contains("--pin"), "{ran}");
    }
    Ok(())
}
