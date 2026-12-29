//! `co roles` on the binary: SessionStart's own line through a launcher, which starts no git when nothing
//! is new, and every line a session's start runs, which start no process then; a second sync at a pin already served,
//! which starts no git and writes nothing; the keep lines a sync drops, a member's earlier pin among them; and what its
//! command line refuses. A `git`, `gh` and `python3` first on PATH log every one co starts.

use std::{
    collections::BTreeMap,
    error::Error,
    fs,
    io::ErrorKind,
    os::unix::fs::{
        MetadataExt,
        symlink,
    },
    path::{
        Path,
        PathBuf,
    },
    process::Command,
    slice,
};

use co_cli::main_head::{
    MainHead,
    MainSettings,
};
use co_core::{
    AskedMethod,
    Assigned,
    At,
    Build,
    Changed,
    Config,
    Env,
    Headed as _,
    Ruling,
    company::{
        CHECKOUT,
        REPOSITORY,
    },
};
use co_fixtures::{
    Prepared,
    Program,
    github::Repo,
    roles::{
        ORG,
        REVIEWER,
        ROLES,
        THINKING,
    },
    tasks::{
        TaskFolder,
        commit_id,
        session,
    },
};
use co_page::merges::MergesAlone as _;
use co_roles::roles::{
    Catalog,
    Checkout,
    Compose,
    EXPORT,
    PROMPTS,
    Personality,
};
use co_store::{
    log::LogRow as _,
    origin::NAMED,
    roster::{
        Change,
        FOLDER,
    },
    settings::{
        Settings,
        SettingsSet,
    },
};
use tempfile::TempDir;

use crate::done::Done;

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
            remote.commit_paths(&["."], "cards");
            Ok(())
        });
        let dir = TempDir::new()?;
        let remote = dir.path().join("personality");
        PERSONALITY.copy(&remote)?;
        let personality = remote.head();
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
        let address = format!("https://github.com/{REPOSITORY}.git");
        root.run(&["remote", "add", "origin", &address]);
        root.run(&[
            "config",
            &format!("url.{}.insteadOf", root.display()),
            &address,
        ]);
        let catalog = Catalog::load(&Build::at(root.join("build")))?;
        let personality = Personality::new(
            &root,
            catalog.texts.clone(),
            Some(remote.display().to_string()),
        )?;
        personality.sync()?;
        Compose {
            root: &root,
            catalog: &catalog,
        }
        .write(&personality)?;
        root.commit_paths(&["build", "docs", ".claude"], "cards");
        root.run(&["fetch", "-q", "origin"]);
        let pin = root.head();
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
        env.0.insert(NAMED.into(), self.root.clone().into());
        env
    }

    /// PATH with the logging tools first.
    fn path(&self) -> String {
        let shims = self.dir.path().join("shims");
        format!(
            "{}:{}",
            shims.display(),
            std::env::var("PATH").unwrap_or_default()
        )
    }

    /// `co <args>` as a member runs it in the company checkout on the task store.
    fn co(&self, args: &[&str]) -> Outcome<Done> {
        self.co_in(&self.root, args)
    }

    /// `co <args>` as the session `local_<key>` runs it in the company checkout.
    fn co_as(&self, key: &str, args: &[&str]) -> Outcome<Done> {
        self.co_of(key, &self.root, args)
    }

    /// `co <args>` of the company checkout as a member runs it in `folder`.
    fn co_in(&self, folder: &Path, args: &[&str]) -> Outcome<Done> {
        self.co_of("dev", folder, args)
    }

    /// `co <args>` of the company checkout as the session `local_<key>` runs it in `folder`.
    fn co_of(&self, key: &str, folder: &Path, args: &[&str]) -> Outcome<Done> {
        let output = Command::new(env!("CARGO_BIN_EXE_co"))
            .args(args)
            .env_clear()
            .env("PATH", self.path())
            .env("HOME", self.dir.path().join("home"))
            .env("CO_CHECKOUT", &self.root)
            .env("CO_STORE", self.tasks.root())
            .env(NAMED, &self.root)
            .env("CLAUDE_CODE_HOST_SESSION_ID", format!("local_{key}"))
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
        self.hire_as("developer", name, key)
    }

    /// The `role` `name`, hired with the session `local_<key>`.
    fn hire_as(&self, role: &str, name: &str, key: &str) -> Outcome {
        let hired = Change::Hired {
            at: "2026-12-18T10:00:00+00:00".parse::<At>()?,
            session: format!("local_{key}"),
            name: name.to_owned(),
            role: role.to_owned(),
            harness: "claude".to_owned(),
        };
        let line = hired.line()?;
        self.tasks.store().write(|write| {
            write.add_lines(FOLDER, slice::from_ref(&line), "staff hire")
        })?;
        Ok(())
    }

    /// A new commit on main, fetched as origin's: a newer pin.
    fn commit_again(&self) -> Outcome<String> {
        write(&self.root.join("docs/next.md"), "# Next\n")?;
        self.root.commit_paths(&["docs"], "next");
        self.root.run(&["fetch", "-q", "origin"]);
        Ok(self.root.head())
    }

    /// The folder holding the prompts of `pin`.
    fn prompts(&self, pin: &str) -> PathBuf {
        self.root.join(EXPORT).join(format!("{pin}{PROMPTS}"))
    }

    /// `line` run as Claude Code runs a SessionStart hook in the company checkout for the session `local_<key>`, its
    /// store the task folder.
    fn session_start_of(&self, line: &str, key: &str) -> Outcome<Done> {
        let mut hook = self.start_hook(line);
        hook.env("CO_STORE", self.tasks.root())
            .env("CLAUDE_CODE_HOST_SESSION_ID", format!("local_{key}"));
        Done::of(hook.output()?)
    }

    /// `line` run as Claude Code runs a SessionStart hook in the company checkout.
    fn session_start(&self, line: &str) -> Outcome<Done> {
        Done::of(self.start_hook(line).output()?)
    }

    /// `line` as Claude Code starts a SessionStart hook in the company checkout.
    fn start_hook(&self, line: &str) -> Command {
        let mut hook = Command::new("sh");
        hook.arg("-c")
            .arg(line)
            .env_clear()
            .env("PATH", self.path())
            .env("HOME", self.dir.path().join("home"))
            .env("CLAUDE_PROJECT_DIR", &self.root)
            .env(NAMED, &self.root)
            .current_dir(&self.root);
        hook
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
        let kept = Checkout(self.root.clone()).kept()?;
        Ok(kept
            .into_iter()
            .map(|(pin, tasks)| (pin.to_string(), tasks))
            .collect())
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
            let target = meta
                .is_symlink()
                .then(|| fs::read_link(&path))
                .transpose()?;
            if meta.is_dir() {
                folders.push(path.clone());
            }
            found.insert(
                path,
                (
                    meta.len(),
                    meta.mode(),
                    meta.mtime(),
                    meta.mtime_nsec(),
                    target,
                ),
            );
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
    let prompts = world
        .root
        .join(EXPORT)
        .join(format!("{}{PROMPTS}", world.pin));
    assert!(prompts.join("developer.md").is_file(), "{first}");
    assert!(
        !world.gits()?.is_empty(),
        "the first sync reads the pin's prompts from git"
    );
    assert_eq!(
        world.kept()?,
        [(world.pin.clone(), vec![world.task.clone()])]
    );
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

/// A standing member's card at main's head, served by its session alone: a newer head brings the newer card and lets the
/// earlier pin go. Breaks: take the pin the member kept before; answer a session of nobody on the staff.
#[test]
fn a_member_s_card_is_served_at_main_s_head_and_its_path_printed() -> Outcome {
    let world = World::open()?;
    let nobody = world.co(&["roles", "card"])?;
    assert_eq!(
        (nobody.code, nobody.stdout.as_str()),
        (Some(1), ""),
        "{nobody}"
    );
    assert!(nobody.stderr.contains("no standing member"), "{nobody}");
    world.hire("dev-1", "dev")?;
    for newer in [false, true] {
        let pin = match newer {
            true => world.commit_again()?,
            false => world.pin.clone(),
        };
        let served = world.co(&["roles", "card"])?;
        let card = world.prompts(&pin).join("developer.md");
        assert_eq!(served.stdout, format!("{}\n", card.display()), "{served}");
        assert!(card.is_file() && served.code == Some(0), "{served}");
        assert_eq!(world.kept()?, [(pin, vec!["dev-1".to_owned()])]);
    }
    Ok(())
}

/// Two members of one role are given the same bytes: the card without its head, and nothing of whose it is. Breaks: print
/// the head too; or the path before the text.
#[test]
fn a_role_s_text_is_the_same_for_each_of_its_members() -> Outcome {
    let world = World::open()?;
    world.hire("dev-1", "dev")?;
    world.hire("dev-2", "visitor")?;
    let texts = ["dev", "visitor"]
        .map(|key| world.co_as(key, &["roles", "card", "--text"]))
        .into_iter()
        .collect::<Result<Vec<_>, _>>()?;
    let card = fs::read_to_string(world.prompts(&world.pin).join("developer.md"))?;
    assert!(card.starts_with("---\n"), "{card}");
    for ran in &texts {
        assert_eq!(ran.code, Some(0), "{ran}");
        assert_eq!(ran.stdout, card.past_head(), "{ran}");
    }
    assert!(!texts[0].stdout.starts_with("---"), "{}", texts[0]);
    Ok(())
}

/// Main's head has no prompt for the member's role, then none at all. Breaks: print the path of a card that is not
/// there; or take a pin that did not serve for one that has the card.
#[test]
fn a_card_that_main_s_head_lacks_is_refused() -> Outcome {
    let world = World::open()?;
    world.hire_as("architect", "arch-1", "dev")?;
    let refused = |why: &str| -> Outcome {
        let ran = world.co(&["roles", "card"])?;
        assert_eq!((ran.code, ran.stdout.as_str()), (Some(1), ""), "{ran}");
        assert!(ran.stderr.contains(why), "{ran}");
        Ok(())
    };
    refused("has no .claude/agents/architect.md")?;
    world.root.run(&["rm", "-rq", "--cached", ".claude/agents"]);
    world.root.run(&["commit", "-qm", "no prompts"]);
    world.root.run(&["fetch", "-q", "origin"]);
    refused(&format!(
        ".claude/agents is missing at {}",
        &world.root.head()[..7]
    ))
}

/// A pin without role prompts serves none: the sync names what main lacks and says of no folder that it holds them.
/// Break: name every kept pin's folder.
#[test]
fn a_pin_without_role_prompts_is_named_and_never_as_served() -> Outcome {
    let world = World::open()?;
    world.root.run(&["rm", "-rq", "--cached", ".claude/agents"]);
    world.root.run(&["commit", "-qm", "no prompts"]);
    world.root.run(&["fetch", "-q", "origin"]);
    let bare = world.root.head();
    let synced = world.sync_as(&bare, &world.task)?;
    assert_eq!(synced.code, Some(1), "{synced}");
    let lacks = format!(
        ".claude/agents is missing at {}: `co roles gen` writes it",
        &bare[..7]
    );
    assert!(synced.stdout.contains(&lacks), "{synced}");
    assert!(!synced.stdout.contains("holds the prompts"), "{synced}");
    assert!(!world.prompts(&bare).exists(), "{synced}");
    Ok(())
}

/// A member whose role has no prompt at the pin is told so at each sync, by its name and by its task. Breaks, each in
/// turn: look only at the first sync; look the role up by the name alone.
#[test]
fn a_sync_fails_when_the_pin_lacks_the_member_s_card() -> Outcome {
    let world = World::open()?;
    world.hire("dev-1", "dev1")?;
    world.hire_as("architect", "arch-1", "arch1")?;
    let lacks = format!(
        "task pin {} has no .claude/agents/architect.md",
        &world.pin[..7]
    );
    let assigned = Assigned {
        role: "architect".to_owned(),
        member: "local_dev".to_owned(),
        name: "a-helper".to_owned(),
        repo: None,
        reviews: String::new(),
    };
    world
        .tasks
        .append(&world.task, &session("local_m"), assigned.into(), None)?;
    for name in ["arch-1", "arch-1", &world.task] {
        let synced = world.sync_as(&world.pin, name)?;
        assert_eq!(synced.code, Some(1), "{synced}");
        assert!(synced.stdout.contains(&lacks), "{synced}");
    }
    let synced = world.sync_as(&world.pin, "dev-1")?;
    assert_eq!(synced.code, Some(0), "{synced}");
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
    world.root.run(&[
        "worktree",
        "add",
        "-q",
        "-b",
        "branch",
        &tree.display().to_string(),
    ]);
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
    world.root.run(&[
        "worktree",
        "add",
        "-q",
        "-b",
        "branch",
        &tree.display().to_string(),
    ]);
    let show = ["roles", "show", "agents/developer.md"];
    let here = world.co(&show)?;
    assert_eq!((here.code, here.stderr.as_str()), (Some(0), ""), "{here}");
    let there = world.co_in(&tree, &show)?;
    assert_eq!(
        (there.code, &there.stdout),
        (Some(0), &here.stdout),
        "{there}"
    );
    let (read, own) = (world.root.display(), tree.display());
    let told = format!(
        "co roles: this reads {read}; for {own}, where you stand, run {own}/bin/co\n"
    );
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
    world
        .root
        .run(&["update-ref", "-d", "refs/remotes/origin/main"]);
    assert_eq!(MainHead::of(&env, &world.root).pin()?, world.pin);
    let gits = world.gits()?;
    assert!(
        gits.iter().any(|line| line.starts_with("git fetch")),
        "{gits:?}"
    );
    Ok(())
}

/// A file of origin's main is read from the newest commit there: an edit the main checkout's folder holds does not
/// count, nor a commit on a branch, and a file main does not hold is refused by its name. Break: read the folder in
/// `MainHead::file`, or leave out the fetch of `MainHead::newest`.
/// main is fetched from the company's repository alone: while origin names another, or a setting sends the fetch
/// elsewhere, nothing is fetched and the refusal says why.
/// Breaks: fetch by the word `origin`; or leave the settings out of the address in `MainHead::address`.
#[test]
fn main_is_fetched_from_the_companys_repository_alone() -> Outcome {
    let world = World::open()?;
    let env = world.env();
    let root = &world.root;
    let head = MainHead::of(&env, root);
    let company = format!("https://github.com/{REPOSITORY}.git");
    root.run(&[
        "remote",
        "set-url",
        "origin",
        "https://github.com/someone/else.git",
    ]);
    let elsewhere = head.newest().map_err(|refused| refused.to_string());
    assert!(
        elsewhere
            .as_ref()
            .is_err_and(|why| why.contains("someone/else")),
        "{elsewhere:?}"
    );
    root.run(&["remote", "set-url", "origin", &company]);
    let way = root.display().to_string();
    root.run(&["config", "url./elsewhere.git.insteadOf", &way]);
    let rewritten = head.newest().map_err(|refused| refused.to_string());
    assert!(
        rewritten
            .as_ref()
            .is_err_and(|why| why.contains("/elsewhere.git")),
        "{rewritten:?}"
    );
    root.run(&["config", "--unset", "url./elsewhere.git.insteadOf"]);
    head.newest()?;
    Ok(())
}

#[test]
fn a_file_of_main_is_read_from_its_newest_commit() -> Outcome {
    let world = World::open()?;
    let env = world.env();
    let (root, path) = (&world.root, "build/approvals.toml");
    let head = MainHead::of(&env, root);
    let absent = head
        .file(&head.newest()?, path)
        .map_err(|refused| refused.to_string());
    assert!(
        absent.as_ref().is_err_and(|why| why.contains(path)),
        "{absent:?}"
    );
    write(&root.join(path), "one\n")?;
    root.commit_paths(&[path], "approvals");
    root.run(&["switch", "-qc", "topic"]);
    write(&root.join(path), "two\n")?;
    root.run(&["commit", "-qam", "another"]);
    write(&root.join(path), "three\n")?;
    assert_eq!(head.file(&head.newest()?, path)?, "one\n");
    Ok(())
}

/// The page's list of the repositories that merge by themselves asks git once for each commit of origin's main and each
/// set of settings, and is that of the newest commit. Breaks, each in turn: keep nothing in `MainSettings::repos`; leave
/// the commit out of what is kept; or leave the settings out.
#[test]
fn the_repositories_that_merge_alone_are_read_once_for_each_commit() -> Outcome {
    let world = World::open()?;
    let (root, path) = (&world.root, "build/approvals.toml");
    let sample = Build::compiled();
    let approvals = sample.text("approvals.toml")?;
    write(
        &root.join("build/routing.toml"),
        &sample.text("routing.toml")?,
    )?;
    let names = |repo: &str| -> Outcome {
        let table = format!(
            "{approvals}\n[gate.merge.self]\nrepos = [{repo:?}]\nby_hand = [\"gate\"]\n\
             by_hand_paths = [\"**/Cargo.lock\"]\n"
        );
        write(&root.join(path), &table)?;
        root.commit_paths(&["build"], repo);
        MainHead::of(&world.env(), root).newest()?;
        Ok(())
    };
    names("acme/app")?;
    let settings = Settings::of(&sample)?;
    let alone = MainSettings::of(world.env(), root.clone(), settings.clone());
    let told = || -> Outcome<(Vec<String>, usize)> {
        world.forget_gits()?;
        let repos = alone.repos()?.iter().map(ToString::to_string).collect();
        Ok((repos, world.gits()?.len()))
    };
    let first = told()?;
    assert_eq!(first.0, ["acme/app"]);
    assert!(first.1 > 0, "{first:?}");
    assert_eq!(told()?, (vec!["acme/app".to_owned()], 0));
    names("acme/site")?;
    let next = told()?;
    assert_eq!(next.0, ["acme/site"]);
    assert!(next.1 > 0, "{next:?}");
    let build = TempDir::new()?;
    let copied = Command::new("cp")
        .arg("-R")
        .arg(format!("{}/.", sample.path().display()))
        .arg(build.path())
        .status()?;
    assert!(copied.success(), "{copied}");
    let limits = format!("# Read anew.\n{}", sample.text("limits.toml")?);
    write(&build.path().join("limits.toml"), &limits)?;
    settings.take(SettingsSet::of(&Build::at(build.path()))?)?;
    assert!(told()?.1 > 0, "the settings moved");
    assert_eq!(told()?.1, 0);
    Ok(())
}

/// What decides a merge is the gate main holds: neither the loaded one nor an edit in the main
/// checkout's folder, and so are the paths of an importance it names. Breaks, each in turn: answer the loaded config in
/// `MainHead::gated`; or take those paths from the loaded routing.
#[test]
fn a_merge_is_decided_by_the_gate_main_holds() -> Outcome {
    let world = World::open()?;
    let env = world.env();
    let (root, path) = (&world.root, "build/approvals.toml");
    let sample = Build::compiled();
    let (loaded, approvals) = (Config::load(&sample)?, sample.text("approvals.toml")?);
    let (paths, routing) = ("build/routing.toml", sample.text("routing.toml")?);
    let (row, gate) = (
        r#"globs = ["build/approvals.toml", "#,
        r#"globs = ["docs/gate.md", "#,
    );
    assert!(routing.contains(row), "{row}");
    let method = |asked: &str| {
        let row = r#""ada/company" = "squash""#;
        assert!(approvals.contains(row), "{row}");
        approvals.replace(row, &format!(r#""ada/company" = "{asked}""#))
    };
    write(&root.join(path), &method("merge"))?;
    write(&root.join(paths), &routing.replace(row, gate))?;
    root.commit_paths(&[path, paths], "the tables");
    write(&root.join(path), &method("rebase"))?;
    write(&root.join(paths), &routing)?;
    let gated = MainHead::of(&env, root).gated(&loaded)?;
    assert_eq!(
        gated.approvals.merge.method_of(&"ada/company".parse()?),
        AskedMethod::Merge
    );
    let file = Changed {
        path: "docs/gate.md",
        previous: None,
        lines: Some(vec!["a line"]),
    };
    let ruled = |config: &Config, checked: bool| {
        let table = &config.approvals.merge;
        table.ruling(
            &"ada/company".parse().expect("a repo"),
            slice::from_ref(&file),
            |_, _| checked,
        )
    };
    assert_eq!(ruled(&loaded, false), Ruling::Company);
    assert!(matches!(ruled(&gated, false), Ruling::Owner(_)));
    assert_eq!(ruled(&gated, true), Ruling::Company);
    Ok(())
}

/// Y-h: a member moved to a new pin drops its old one when nobody else names it, and keeps it while another member
/// does. Break: keep every pin a member synced, or drop a pin another member still names.
#[test]
fn a_member_moved_to_a_new_pin_drops_its_old_one_unless_another_member_keeps_it()
-> Outcome {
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
    assert!(
        world.prompts(&old).join("developer.md").is_file(),
        "{moved}"
    );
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
    Checkout(world.root.clone()).keep(&commit_id(&world.pin), "T-0999")?;
    let ran = world.sync()?;
    assert_eq!(ran.code, Some(0), "{ran}");
    assert!(
        ran.stdout
            .contains("dropped 1 keep lines no open task or standing member names"),
        "{ran}"
    );
    assert_eq!(
        world.kept()?,
        [(world.pin.clone(), vec![world.task.clone()])]
    );
    Ok(())
}

/// test_release_needs_a_flag
#[test]
fn release_needs_a_flag() -> Outcome {
    let world = World::open()?;
    let ran = world.co(&["roles", "release"])?;
    assert_eq!(ran.code, Some(2), "{ran}");
    assert!(
        ran.stderr.contains("--task") && ran.stderr.contains("--work"),
        "{ran}"
    );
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
        &[
            "roles",
            "review",
            pr,
            "--name",
            "review-5",
            "--manager",
            "local_abc",
        ],
    ] {
        let ran = world.co(args)?;
        assert_eq!(ran.code, Some(2), "{ran}");
        assert!(ran.stderr.contains("--pin"), "{ran}");
    }
    Ok(())
}
