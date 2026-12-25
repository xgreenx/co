//! `update`: fetches the program GitHub built of the commit of co's own repository that the main checkout pins, or
//! builds that commit where the pin holds no checksum of one, or the committed `build/rust` where it pins none, into
//! `bin/co-<tree>`, turns the symlink `bin/co-current` to it once it answers the `--help` of every command it lists,
//! puts the company's acts and the page its settings name beside it, and restarts the launchd jobs that run it, as it
//! does when the settings they read at their start changed and still read; `commands`, that list; and the ask by which
//! the daemon tells the managers what stopped an update.

use std::convert::Infallible;
use std::env;
use std::ffi::OsString;
use std::fmt;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::symlink;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{self, ExitCode};
use std::str::FromStr;
use std::time::Duration;

use cargo_metadata::Message;
use clap::{Args, CommandFactory};
use co_core::company::{LAUNCHD_PREFIX, Settings, SettingsError};
use co_core::daemon::{NoSocket, Route, Socket, StoreId, StoreKind, ask};
use co_core::{
    Acts, ActsError, Build, Command, CommandRunner, Done, Env, Hex as _, IfThere as _, ORIGIN_MAIN, Refusal, Replace,
    RunError, Sha, System,
};
use co_github::{Ancestry, Commit, GitHub, Holds};
use co_messages::queue::QueueCheck;
use co_store::store::Store;
use co_sys::{Bytes, FileLock, FreeSpace as _};
use co_web::{PageSocket, Served};
use rustix::process::getuid;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;

use crate::{Checked, Cli, Command as CliCommand, Context};
use beside::{ACTS, APP, Folder, Listed, NoFile};
use fetch::{FetchError, Program};
use pin::{FOLDER, PIN, Pin, PinError};
pub use web::Page;
use web::WEB;

mod beside;
mod fetch;
pub mod live;
mod pin;
mod web;

/// The symlink that names the binary serving now.
pub(crate) const CURRENT: &str = "co-current";
/// The workspace of a checkout that pins no commit.
const WORKSPACE: &str = "build/rust";
/// The folder of the work folder where a pinned commit is built.
const BUILDS: &str = "co-update";
/// The company's settings, which stand beside its binary as `bin/co-<tree>.toml`.
const SETTINGS: &str = "build/company.toml";
/// The file updates take turns on with a `flock`.
const LOCK: &str = ".co-update.lock";
/// The file of `bin` that names the settings the jobs were last restarted for.
const SETTLED: &str = ".co-settings";
/// The command by which a binary reads the acts in a folder.
const CHECK: [&str; 2] = ["settings", "acts"];
/// 43 GB: under it the current binary keeps serving.
const MIN_FREE: u64 = 43 * Bytes::GB;
/// How long a git read may take.
const GIT: Duration = Duration::from_secs(30);
/// How long the release build may take.
const BUILD: Duration = Duration::from_secs(60 * 60);
/// How long each of the new binary's `--help` and its `commands`, and each `launchctl`, may take.
const START: Duration = Duration::from_secs(30);
/// How long the daemon has to answer `update.failed`.
const ANSWER: Duration = Duration::from_secs(30);

/// `co update`: builds the co that main names into `bin/co-current`; it takes no arguments.
#[derive(Debug, Args)]
pub struct UpdateArgs {}

impl UpdateArgs {
    /// Starts this update again with the company's settings, once it wrote them to `missing`, the file the program
    /// lacks beside it: they are those of origin's main, as the checkout around the program last saw it. Answers only
    /// why it did not.
    pub fn restored(missing: PathBuf) -> Refusal {
        let refused = |why: &dyn fmt::Display| {
            let e = SettingsError::Missing(missing.clone());
            Refusal::new(format!("{e}, and `co update` did not write it: {why}"))
        };
        let Some(checkout) = missing.parent().and_then(Path::parent) else {
            return refused(&"it has no folder");
        };
        let show = ["git", "show", &format!("{ORIGIN_MAIN}:{SETTINGS}")].map(str::to_owned);
        let written = System::default()
            .run(&Command::new(show, START).cwd(checkout))
            .and_then(Done::checked);
        let written = match written {
            Ok(shown) => missing.replace_with(&shown.stdout),
            Err(e) => return refused(&e),
        };
        if let Err(e) = written {
            return refused(&e);
        }
        match env::current_exe() {
            Ok(program) => refused(&process::Command::new(program).arg("update").exec()),
            Err(e) => refused(&e),
        }
    }
}

impl CliCommand for UpdateArgs {
    /// The post-merge hook runs it for whoever merged, so it never waits on a queue.
    fn queue(&self) -> QueueCheck {
        QueueCheck::Read
    }

    /// Updates the binary of the main checkout of the context's build folder, telling the managers through that
    /// checkout's daemon what stops it.
    fn run(self, ctx: &mut Context<'_>, _checked: Checked<Self>) -> Result<ExitCode, Refusal> {
        let main = ctx.company.main_checkout()?;
        let tell = CompanyDaemon {
            tasks: Store::company_folder(&main),
        };
        let github = ctx.company.github()?;
        let builds = ctx.company.home()?.work().join(BUILDS);
        let update = Update {
            checkout: main,
            builds,
            github: &github,
            env: ctx.company.env(),
            tell: &tell,
            page: &tell,
            min_free: MIN_FREE,
        };
        Ok(match update.run(ctx.out, &mut io::stderr()) {
            Ok(()) => ExitCode::SUCCESS,
            Err(_) => ExitCode::FAILURE,
        })
    }
}

/// `co commands`: every command this binary serves below the root, one a line, as `co update` asks a new binary.
#[derive(Debug, Args)]
pub struct CommandsArgs {}

impl CliCommand for CommandsArgs {
    /// It reads only the binary's own command line, so it never waits on a queue.
    fn queue(&self) -> QueueCheck {
        QueueCheck::Read
    }

    /// Prints each command's words; a list cut short fails, so an update never checks only part of it.
    fn run(self, ctx: &mut Context<'_>, _checked: Checked<Self>) -> Result<ExitCode, Refusal> {
        let listed: String = CommandPath::every().iter().map(|path| format!("{path}\n")).collect();
        ctx.out
            .write_all(listed.as_bytes())
            .map_err(|e| Refusal::new(format!("co commands: {e}")))?;
        Ok(ExitCode::SUCCESS)
    }
}

/// A command's words below `co`, as `co commands` prints them, one line each: `msg send`; the root has none.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct CommandPath(Vec<String>);

impl CommandPath {
    /// Every command of this binary's command line below the root whose `--help` prints its help, in order of their
    /// words. A command that takes `--help` as its own argument, as `gh-app gh` hands it to gh, is left out, so asking
    /// each for its help runs none.
    pub fn every() -> Vec<CommandPath> {
        let cli = Cli::command();
        let mut every = Vec::new();
        let mut open = vec![(CommandPath::default(), &cli)];
        while let Some((path, command)) = open.pop() {
            for sub in command.get_subcommands().filter(|sub| !sub.is_disable_help_flag_set()) {
                let mut words = path.0.clone();
                words.push(sub.get_name().to_owned());
                open.push((CommandPath(words.clone()), sub));
                every.push(CommandPath(words));
            }
        }
        every.sort();
        every
    }

    /// The arguments that ask this command for its help: its words, then `--help`.
    fn help(&self) -> Vec<String> {
        let mut argv = self.0.clone();
        argv.push("--help".to_owned());
        argv
    }
}

impl FromStr for CommandPath {
    type Err = Infallible;

    fn from_str(line: &str) -> Result<CommandPath, Infallible> {
        Ok(CommandPath(line.split_whitespace().map(str::to_owned).collect()))
    }
}

impl fmt::Display for CommandPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0.join(" "))
    }
}

/// The digest of the pinned commit and its program's checksum, or of `build/rust`'s git id, and of the git id of
/// [`SETTINGS`], which names the binary of both: `bin/co-<tree>`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Tree(String);

impl Tree {
    /// The binary built from it, a file of `bin`.
    fn binary(&self) -> String {
        format!("co-{}", self.0)
    }

    /// Its staging copy in `bin`, renamed to [`Tree::binary`] once whole.
    fn staged(&self) -> String {
        format!(".co-{}", self.0)
    }
}

co_core::checked_text!(Tree, |id| (40..=64).contains(&id.len()) && id.is_hex(), Refusal, |id| {
    Refusal::new(format!("{id:?} names no build"))
});

/// What an update writes in `bin`: a binary, its settings, its acts, the link to its page, or the staging copy a killed
/// update leaves.
enum Built {
    /// `co-<tree>`, and `co-<tree>.toml`, `co-<tree>.acts` and `co-<tree>.web` beside it.
    Binary,
    /// `.co-<tree>`, `.co-<tree>.acts` and `.co-<tree>.web`.
    Staged,
}

impl Built {
    /// What the file `name` of `bin` is; none for any other file, the symlink, the lock and the markers included.
    fn of(name: &str) -> Option<Built> {
        let (built, rest) = match name.strip_prefix('.') {
            Some(rest) => (Built::Staged, rest),
            None => (Built::Binary, name),
        };
        let tree = Built::binary(rest).strip_prefix("co-")?;
        tree.parse::<Tree>().ok().map(|_| built)
    }

    /// The binary that `name` belongs to: itself, or the one whose settings, acts or page it holds.
    fn binary(name: &str) -> &str {
        [".toml", ".acts", ".web"]
            .iter()
            .find_map(|suffix| name.strip_suffix(suffix))
            .unwrap_or(name)
    }
}

/// A launchd job that runs `bin/co-current`, restarted once the symlink moves, so it serves the new binary, and once
/// the settings it read at its start change.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Job {
    /// `co webhook`, which hands GitHub's deliveries to the daemon.
    Webhook,
    /// `co msg ring`, which rings members who are down.
    Ring,
    /// `co page`, the server of the owner's page.
    Page,
    /// `co slack`, the company's application in Slack.
    Slack,
    /// `co daemon`.
    Daemon,
}

impl Job {
    /// Every job, in restart order. The daemon answers only a client of its own tree, so it restarts last: the
    /// managers hear of another job's failed restart through the daemon the update started with.
    const ALL: [Job; 5] = [Job::Webhook, Job::Ring, Job::Page, Job::Slack, Job::Daemon];

    /// Its launchd label.
    fn label(self) -> String {
        let job = match self {
            Job::Webhook => "webhook",
            Job::Ring => "ring",
            Job::Page => "page",
            Job::Slack => "slack",
            Job::Daemon => "daemon",
        };
        format!("{LAUNCHD_PREFIX}.{job}")
    }

    /// Its restart marker in `bin`: written before the symlink moves or [`SETTLED`] names the changed settings, and
    /// removed once the job restarted or launchd has it unloaded, so a restart that a kill or a failed kickstart cut is
    /// tried by the next update. It names the job's plist while an update loads the job again.
    fn marker(self) -> &'static str {
        match self {
            Job::Webhook => ".co-restart-webhook",
            Job::Ring => ".co-restart-ring",
            Job::Page => ".co-restart-page",
            Job::Slack => ".co-restart-slack",
            Job::Daemon => ".co-restart-daemon",
        }
    }

    /// This user's GUI domain, where launchd loads the job.
    fn domain() -> String {
        format!("gui/{}", getuid().as_raw())
    }

    /// The job in this user's GUI domain, as `launchctl` names it.
    fn target(self) -> String {
        format!("{}/{}", Job::domain(), self.label())
    }
}

impl fmt::Display for Job {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.label())
    }
}

/// What `launchctl print` says of a loaded job that decides its restart.
#[derive(Debug, PartialEq, Eq)]
struct Printed {
    /// launchd pinned a code requirement for the job's program that the binary now at its path no longer meets
    /// (`needs LWCR update` among its properties).
    stale: bool,
    /// The plist launchd loaded the job from.
    plist: Option<String>,
}

impl Printed {
    /// The print's text read for the job's own properties and path, its first of each.
    fn of(text: &str) -> Printed {
        let field = |name: &str| {
            text.lines()
                .find_map(|line| line.trim().strip_prefix(name)?.strip_prefix(" = "))
                .map(str::to_owned)
        };
        Printed {
            stale: field("properties")
                .is_some_and(|properties| properties.split(" | ").any(|property| property == "needs LWCR update")),
            plist: field("path"),
        }
    }
}

/// Why a job did not restart.
#[derive(Debug, Error)]
enum KickError {
    /// launchctl did not run, or refused.
    #[error(transparent)]
    Launchctl(#[from] RunError),
    /// The job's marker was not read or written.
    #[error("its marker: {0}")]
    Marker(#[from] io::Error),
}

/// The step of an update that stopped it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Step {
    /// The main checkout is on a branch other than `main`, or on none.
    OffMain,
    /// The sources, the pin or the settings have uncommitted changes in the main checkout.
    Uncommitted,
    /// The pin names no commit, or one GitHub did not say is on its repository's main with its checks passed.
    Unproven,
    /// The program GitHub built has another checksum than the pin holds, fetched twice.
    Checksum,
    /// The disk has under the free space a build needs.
    Disk,
    /// cargo built no `co`.
    Build,
    /// The built binary does not answer `commands`, or the `--help` of a command it lists.
    Serve,
    /// A file the services read at their start, or the acts' folder, does not read with the binary they would run.
    Settings,
    /// The page that the settings name is not proven, did not come, or does not read with the binary that would serve it.
    Page,
    /// The page's server did not answer with the page laid beside it, so the one before stands again.
    PutBack,
    /// The page's server did not answer with the page laid beside it, and the binary does not read the one before.
    Unanswered,
    /// A launchd job did not restart onto the new binary.
    Restart(Job),
    /// Anything else: a git read, a file of `bin`, the disk's free space unread.
    Other,
}

/// What stopped an update, the `update.failed` ask. It holds no words, so no caller writes the managers' message.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Failed {
    /// The tree it tried; none when the main checkout's could not be read.
    pub tree: Option<Tree>,
    /// The step that stopped it.
    pub step: Step,
}

impl fmt::Display for Failed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let tree = match &self.tree {
            Some(tree) => format!("co at {tree}"),
            None => "co".to_owned(),
        };
        match self.step {
            Step::OffMain => write!(
                f,
                "co update: the main checkout is not on main, so {tree} was not built"
            ),
            Step::Uncommitted => write!(
                f,
                "co update: the sources, pin or settings of co have uncommitted changes in the main checkout, so no \
                 binary names them"
            ),
            Step::Unproven => write!(
                f,
                "co update: {PIN} pins no commit that GitHub says is on main with its checks passed, so {tree} was \
                 not built"
            ),
            Step::Checksum => write!(
                f,
                "co update: the program fetched for {tree} is not the one whose checksum {PIN} holds, so it was not \
                 installed"
            ),
            Step::Disk => write!(
                f,
                "co update: the disk has under the free space a build of {tree} needs"
            ),
            Step::Build => write!(f, "co update: the build of {tree} failed"),
            Step::Serve => write!(
                f,
                "co update: the binary built from {tree} does not serve every command it lists"
            ),
            Step::Settings => write!(
                f,
                "co update: a file of build/ does not read with {tree}, so no service was restarted; those running \
                 keep the settings they started with"
            ),
            Step::Page => write!(f, "co update: the page that {WEB} names was not laid beside {tree}"),
            Step::PutBack => {
                return write!(
                    f,
                    "co update: the page that {WEB} names did not answer, so the page before it stands again until \
                     {WEB} names another commit"
                );
            }
            Step::Unanswered => {
                return write!(
                    f,
                    "co update: the page that {WEB} names did not answer, and {tree} does not read the page before it: \
                     the owner may have no page until {WEB} names one that answers"
                );
            }
            Step::Restart(job) => {
                return write!(
                    f,
                    "co update: {job} did not restart, so it serves the binary it started on; the next update tries \
                     again"
                );
            }
            Step::Other => write!(f, "co update: an update of {tree} failed"),
        }?;
        write!(f, "; {CURRENT} still serves")
    }
}

/// Where an update tells the managers what stopped it.
pub trait Tell {
    /// Tells them of `failed`.
    fn tell(&self, failed: &Failed) -> Result<Told, Refusal>;
}

/// The daemon of the main checkout's store, which tells them through [`FailedRoute`], and the page's server beside it.
struct CompanyDaemon {
    /// The store's folder.
    tasks: PathBuf,
}

/// The page's server beside it.
impl Page for CompanyDaemon {
    fn serves(&self, commit: &Sha, within: Duration) -> Result<Served, Refusal> {
        let home = StoreKind::Company.home().map_err(NoSocket::NoHome)?;
        let socket = PageSocket(home.page_socket(&StoreId::of(&self.tasks)?));
        let said = socket.serves(commit, within);
        said.map_err(|e| Refusal::new(format!("{}: {e}", socket.0.display())))
    }
}

impl Tell for CompanyDaemon {
    fn tell(&self, failed: &Failed) -> Result<Told, Refusal> {
        let id = StoreId::of(&self.tasks)?;
        let socket = Socket::of(&id, StoreKind::Company)?;
        Ok(ask::<FailedRoute>(&socket, failed, ANSWER)?)
    }
}

/// What stopped an update, and the line it writes for it.
pub(crate) struct Stop {
    /// What the managers are told.
    failed: Failed,
    /// The line, after `co update: `.
    reason: String,
}

impl Stop {
    /// `step` stopped the update of `tree` for `reason`.
    fn new(tree: Option<&Tree>, step: Step, reason: impl Into<String>) -> Stop {
        Stop {
            failed: Failed {
                tree: tree.cloned(),
                step,
            },
            reason: reason.into(),
        }
    }
}

/// Why a new binary does not take over, said after its name.
#[derive(Debug, Error)]
enum Unfit {
    /// It does not answer a command.
    #[error("does not serve {asked} ({why})")]
    Unserved {
        /// The command, in backticks.
        asked: String,
        /// What it said, or how it ended.
        why: String,
    },
    /// The acts beside it do not read.
    #[error("does not read: {0}")]
    Unread(ActsError),
}

/// What a main checkout's HEAD says to build.
pub(crate) struct Sources {
    /// The commit HEAD named, which all of this is read from.
    commit: Sha,
    /// The name of its binary.
    tree: Tree,
    /// The commit of co's own repository; none builds the checkout's [`WORKSPACE`].
    pin: Option<Pin>,
    /// The git id of the [`SETTINGS`] that `tree` names.
    settings: String,
    /// What stands beside its binary for the acts on GitHub.
    acts: Listed,
    /// The page that its binary serves; without one it serves none.
    page: Option<Commit>,
}

/// The program an update installs.
enum Made {
    /// GitHub built it.
    Fetched(Program),
    /// cargo built it here, at this path.
    Built(PathBuf),
}

impl Made {
    /// Writes it to `staged`.
    fn write(&self, staged: &Path) -> io::Result<()> {
        match self {
            Made::Fetched(program) => program.write(staged),
            Made::Built(built) => fs::copy(built, staged).map(drop),
        }
    }
}

/// An update of a main checkout's binary.
pub struct Update<'a> {
    /// The main checkout: it names what is built, and its `bin` holds the binaries.
    pub checkout: PathBuf,
    /// The folder a pinned commit is built in.
    pub builds: PathBuf,
    /// Where a pinned commit's checks are read.
    pub github: &'a dyn GitHub,
    /// The environment git, cargo, the binary and launchctl run with.
    pub env: &'a Env,
    /// Where it tells the managers what stopped it.
    pub tell: &'a dyn Tell,
    /// The server of the owner's page.
    pub page: &'a dyn Page,
    /// The free space, in bytes, a build needs on the checkout's disk: 43 GB for `co update`.
    pub min_free: u64,
}

impl Update<'_> {
    /// Waits for the update before it, then builds the main checkout's tree when no binary names it, turns
    /// `bin/co-current` to that binary once it serves every command it lists, reads the settings and has the acts beside
    /// it, restarts each job whose marker stands, every job when the link moved or the settings changed, and removes
    /// staging copies and, when the link moved, binaries other than the current and the one before. What it did goes to
    /// `out`. What stopped it goes to `err`, then to the managers, and is answered; a job that did not restart is told of
    /// too, while the update stands.
    pub fn run(&self, out: &mut dyn Write, err: &mut dyn Write) -> Result<(), Failed> {
        self.locked(out, err).map_err(|stop| {
            // The log line comes first, so the managers' message, which carries the log's last lines, holds it.
            writeln!(err, "co update: {}", stop.reason).ok();
            self.told(&stop.failed, err);
            stop.failed
        })
    }

    /// The update, under the lock.
    fn locked(&self, out: &mut dyn Write, err: &mut dyn Write) -> Result<(), Stop> {
        let bin = self.checkout.join("bin");
        let path = bin.join(LOCK);
        let unlocked = |e: io::Error| Stop::new(None, Step::Other, format!("{}: {e}", path.display()));
        let lock = match FileLock::try_open(&path).map_err(unlocked)? {
            Some(lock) => lock,
            None => {
                writeln!(out, "co update: waiting for the update that runs").ok();
                FileLock::open(&path).map_err(unlocked)?
            }
        };
        let mut sources = self.sources()?;
        let mut tree = sources.tree.clone();
        let mut binary = bin.join(tree.binary());
        let mut fresh = !binary.exists();
        while !binary.exists() {
            if let Some(pin) = &sources.pin {
                let macos = pin
                    .prove(self.github)
                    .map_err(|e| Stop::new(Some(&tree), Step::Unproven, format!("{e}; {CURRENT} still serves")))?;
                if let Some(said) = macos {
                    writeln!(err, "co update: {said}").ok();
                }
            }
            let made = self.make(&sources, out, err)?;
            sources = self.sources()?;
            if sources.tree != tree {
                tree = sources.tree.clone();
                binary = bin.join(tree.binary());
                fresh = !binary.exists();
                continue;
            }
            let staged = bin.join(tree.staged());
            let unwritten = |e: io::Error| Stop::new(Some(&tree), Step::Other, format!("{}: {e}", binary.display()));
            made.write(&staged).map_err(unwritten)?;
            fs::rename(&staged, &binary).map_err(unwritten)?;
        }
        self.settle(&sources, &binary)?;
        let previous = fs::read_link(bin.join(CURRENT)).ok();
        let moved = previous.as_deref() != Some(Path::new(&tree.binary()));
        if moved {
            self.serves(&binary, &tree, fresh, err)?;
        }
        let settings = self.settings(&binary, &sources)?;
        self.place(&sources, &binary)?;
        let laid = self.lay(&sources, &binary)?;
        let settled = bin.join(SETTLED);
        if moved {
            Update::swap(&bin, &tree)?;
            writeln!(out, "co update: {CURRENT} -> {}", tree.binary()).ok();
        } else if let Some(settings) = &settings
            && fs::read_to_string(&settled).ok().as_ref() != Some(settings)
        {
            Update::mark(&bin, &tree, &Job::ALL)?;
            writeln!(out, "co update: the settings changed").ok();
        }
        if let Some(settings) = settings {
            fs::write(&settled, settings)
                .map_err(|e| Stop::new(Some(&tree), Step::Other, format!("{}: {e}", settled.display())))?;
        }
        let restarted = self.restart(&bin, &tree, out, err);
        let answered = match &laid {
            Some(laid) if restarted.contains(&Job::Page) => self.answered(&tree, &binary, laid, err),
            // launchd has no page's server to ask. One that did not restart keeps its marker, and is asked next time.
            Some(_) if !bin.join(Job::Page.marker()).exists() => Update::settle_page(&bin, &tree),
            _ => Ok(()),
        };
        if answered.is_err() {
            self.restart(&bin, &tree, out, err);
        }
        Update::prune(&bin, &tree, moved.then_some(previous.as_deref()), err);
        drop(lock);
        answered
    }

    /// Runs git with `args` in the main checkout.
    fn git(&self, args: &[&str]) -> Result<Done, Stop> {
        self.ran(args)
            .map_err(|e| Stop::new(None, Step::Other, format!("git {} does not run: {e}", args.join(" "))))
    }

    /// What git prints for `args`; refused when it fails.
    fn printed(&self, args: &[&str]) -> Result<Vec<u8>, Stop> {
        let done = self.git(args)?;
        if done.succeeded() {
            return Ok(done.stdout);
        }
        let stderr = String::from_utf8_lossy(&done.stderr);
        Err(Stop::new(
            None,
            Step::Other,
            format!("git {} failed: {}", args.join(" "), stderr.trim()),
        ))
    }

    /// The commit HEAD names now.
    fn head(&self) -> Result<Sha, Stop> {
        let named = self.printed(&["rev-parse", "--verify", "HEAD^{commit}"])?;
        String::from_utf8_lossy(&named)
            .trim()
            .parse::<Sha>()
            .map_err(|e| Stop::new(None, Step::Other, format!("git names no commit as HEAD: {e}")))
    }

    /// The commit that the [`PIN`] of `commit` names; none without that file, or where it names a folder of the
    /// checkout.
    fn pin(&self, commit: &Sha) -> Result<Option<Pin>, Stop> {
        if self.printed(&["ls-tree", commit.as_str(), "--", PIN])?.is_empty() {
            return Ok(None);
        }
        let manifest = self.printed(&["show", &format!("{commit}:{PIN}")])?;
        Pin::of(&String::from_utf8_lossy(&manifest))
            .map_err(|e: PinError| Stop::new(None, Step::Unproven, format!("{e}; {CURRENT} still serves")))
    }

    /// What the main checkout's HEAD builds: the commit it pins or its `build/rust`, with its [`SETTINGS`]; refused on
    /// another branch, at a commit origin's main does not hold, or with uncommitted changes to either. `git status`
    /// takes no optional lock, so a member's git in the main checkout never meets this one's index lock. HEAD is asked
    /// for its commit once, so a pull in between mixes no two commits.
    fn sources(&self) -> Result<Sources, Stop> {
        let commit = self.head()?;
        let pin = self.pin(&commit)?;
        let settings = format!("{commit}:{SETTINGS}");
        let (folder, named) = match &pin {
            Some(pin) => {
                let settings = self.printed(&["rev-parse", &settings])?;
                (FOLDER, [pin.names().as_bytes(), &settings].concat())
            }
            None => {
                let sources = format!("{commit}:{WORKSPACE}");
                (WORKSPACE, self.printed(&["rev-parse", &sources, &settings])?)
            }
        };
        let tree = Tree(hex::encode(Sha256::digest(&named)));
        // The settings' id is the last line of what the tree is named after.
        let named = String::from_utf8_lossy(&named);
        let settings = named.lines().last().unwrap_or_default().to_owned();
        let branch = self.git(&["symbolic-ref", "-q", "--short", "HEAD"])?;
        let branch = String::from_utf8_lossy(&branch.stdout);
        match branch.trim() {
            "main" => {}
            "" => {
                return Err(Stop::new(
                    Some(&tree),
                    Step::OffMain,
                    "the main checkout is on a detached HEAD, not main",
                ));
            }
            other => {
                return Err(Stop::new(
                    Some(&tree),
                    Step::OffMain,
                    format!("the main checkout is on {other}, not main"),
                ));
            }
        }
        if !self
            .printed(&["--no-optional-locks", "status", "--porcelain", "--", folder, SETTINGS])?
            .is_empty()
        {
            return Err(Stop::new(
                Some(&tree),
                Step::Uncommitted,
                format!("{folder} or {SETTINGS} has uncommitted changes, so no binary names them"),
            ));
        }
        // Merged: what a member committed to main here alone is no reviewed code, nor are its settings.
        let held = self.holds(ORIGIN_MAIN, commit.as_str()).map_err(|e| {
            let reason = format!("git cannot tell whether HEAD is in origin/main: {e}");
            Stop::new(Some(&tree), Step::Other, reason)
        })?;
        if held != Holds::Yes {
            return Err(Stop::new(
                Some(&tree),
                Step::OffMain,
                "the main checkout's HEAD is not in origin/main",
            ));
        }
        let page = self.page(&commit)?;
        let acts = format!("{ACTS}/");
        let acts = self.printed(&["ls-tree", "-z", commit.as_str(), "--", &acts, APP])?;
        let acts = Listed::of(&acts)
            .map_err(|e: NoFile| Stop::new(Some(&tree), Step::Settings, format!("{e}; {CURRENT} still serves")))?;
        Ok(Sources {
            commit,
            tree,
            pin,
            settings,
            acts,
            page,
        })
    }

    /// Writes the settings of `sources` beside its `binary`, which reads them at each start; those that stand there
    /// already are left alone.
    fn settle(&self, sources: &Sources, binary: &Path) -> Result<(), Stop> {
        let file = Settings::beside(binary);
        let committed = self.printed(&["cat-file", "blob", &sources.settings])?;
        if fs::read(&file).is_ok_and(|stands| stands == committed) {
            return Ok(());
        }
        file.replace_with(&committed)
            .map_err(|e| Stop::new(Some(&sources.tree), Step::Other, format!("{}: {e}", file.display())))
    }

    /// Puts the acts of `sources` beside its `binary`, once `binary` read them from a staging folder; those that do not
    /// read are refused, and what stood there stays.
    fn place(&self, sources: &Sources, binary: &Path) -> Result<(), Stop> {
        let tree = &sources.tree;
        let folder = Acts::beside(binary);
        let staged = Acts::beside(&binary.with_file_name(tree.staged()));
        let unwritten = |e: io::Error| Stop::new(Some(tree), Step::Other, format!("{}: {e}", folder.display()));
        let files = sources.acts.0.iter().map(|(name, held)| {
            let content = self.printed(&["cat-file", "blob", &held.id])?;
            Ok((name.clone(), (held.clone(), content)))
        });
        let files = Folder(files.collect::<Result<_, Stop>>()?);
        if files.stands(&folder).map_err(unwritten)? {
            return Ok(());
        }
        if !files.0.is_empty() {
            files.stage(&staged).map_err(unwritten)?;
            if let Err(fault) = self.reads(binary, &staged) {
                fs::remove_dir_all(&staged).map_err(unwritten)?;
                let why = format!("{ACTS} at HEAD {fault}; what stood beside the program stays");
                return Err(Stop::new(Some(tree), Step::Settings, why));
            }
        }
        files.put(&staged, &folder).map_err(unwritten)
    }

    /// Whether `binary` reads the acts in `staged`; this program reads them for one that has no command for it.
    fn reads(&self, binary: &Path, staged: &Path) -> Result<(), Unfit> {
        if self.lists(binary, &CHECK)? {
            let argv = CHECK
                .map(str::to_owned)
                .into_iter()
                .chain([staged.display().to_string()]);
            return self.asked(binary, argv.collect()).map(drop);
        }
        let build = Build::at(self.checkout.join("build"));
        Acts::of(staged, &build).map(drop).map_err(Unfit::Unread)
    }

    /// The program of `sources`: the one GitHub built, or, where there is none to fetch, one built here. A fetched one
    /// that is not the pin's ends the update, as nobody knows yet why it differs.
    fn make(&self, sources: &Sources, out: &mut dyn Write, err: &mut dyn Write) -> Result<Made, Stop> {
        match sources.pin.as_ref().and_then(|pin| pin.fetch(self.env)) {
            Some(Ok(program)) => {
                writeln!(out, "co update: fetched the program GitHub built").ok();
                return Ok(Made::Fetched(program));
            }
            Some(Err(e @ FetchError::Other { .. })) => {
                let why = format!("{e}; {CURRENT} still serves");
                return Err(Stop::new(Some(&sources.tree), Step::Checksum, why));
            }
            Some(Err(e)) => {
                writeln!(err, "co update: {e}; it is built here").ok();
            }
            None => {}
        }
        self.floor(&sources.tree, err)?;
        self.build(sources, err).map(Made::Built)
    }

    /// Refused when the checkout's disk has under [`Update::min_free`] bytes free.
    fn floor(&self, tree: &Tree, err: &mut dyn Write) -> Result<(), Stop> {
        let need = self.min_free;
        let free = self.checkout.free_space().map_err(|e| {
            Stop::new(
                Some(tree),
                Step::Other,
                format!("the free space of {} was not read: {e}", self.checkout.display()),
            )
        })?;
        if free >= need {
            return Ok(());
        }
        writeln!(err, "co update: {} free", Bytes(free)).ok();
        Err(Stop::new(
            Some(tree),
            Step::Disk,
            format!(
                "the disk has under the {} a build needs; {CURRENT} still serves",
                Bytes(need)
            ),
        ))
    }

    /// Builds `sources` with the settings and tables of the main checkout and answers the path of its `co`: the
    /// checkout's own workspace in its `target`, a pinned commit in the emptied `target` of [`Update::builds`],
    /// whatever the environment's target folder. cargo's diagnostics go to `err`.
    fn build(&self, sources: &Sources, err: &mut dyn Write) -> Result<PathBuf, Stop> {
        let tree = &sources.tree;
        let rust = self.checkout.join(WORKSPACE);
        let target = match sources.pin {
            Some(_) => self.builds.join("target"),
            None => rust.join("target"),
        };
        // Of two commits of one repository cargo takes the crates its target folder already holds for both.
        if sources.pin.is_some()
            && let Err(e) = fs::remove_dir_all(&target).if_there()
        {
            let why = format!("{} was not emptied: {e}; {CURRENT} still serves", target.display());
            return Err(Stop::new(Some(tree), Step::Other, why));
        }
        // From the commit, not from the checkout's file, which may change during the build.
        let settings = target.join("company.toml");
        let committed = self.printed(&["cat-file", "blob", &sources.settings])?;
        fs::create_dir_all(&target)
            .and_then(|()| fs::write(&settings, committed))
            .map_err(|e| Stop::new(Some(tree), Step::Other, format!("{}: {e}", settings.display())))?;
        let mut env = self.env.clone();
        for (name, value) in [
            ("CO_SETTINGS", settings.into_os_string()),
            ("CO_BUILD", self.checkout.join("build").into_os_string()),
            ("CO_TREE", OsString::from(tree.to_string())),
            ("CARGO_TARGET_DIR", target.into_os_string()),
            ("CARGO_INSTALL_ROOT", self.installed().into_os_string()),
        ] {
            env.0.insert(OsString::from(name), value);
        }
        let (argv, folder, what) = match &sources.pin {
            Some(pin) => (Update::install(pin), self.checkout.join(FOLDER), pin.to_string()),
            None => (Update::compile(), rust, WORKSPACE.to_owned()),
        };
        let failed = |why: String| Stop::new(Some(tree), Step::Build, why);
        let done = System::default()
            .run(&Command::new(argv, BUILD).cwd(&folder).env(env))
            .map_err(|e| failed(format!("cargo does not run ({e}); {CURRENT} still serves")))?;
        err.write_all(&done.stderr).ok();
        let built = match sources.pin {
            Some(_) => Some(self.installed().join("bin").join("co")),
            None => Update::compiled(&done.stdout),
        };
        match built {
            Some(co) if done.succeeded() => Ok(co),
            _ => Err(failed(format!(
                "the build of {what} at {tree} failed; {CURRENT} still serves"
            ))),
        }
    }

    /// The folder cargo installs a pinned commit's `co` into.
    fn installed(&self) -> PathBuf {
        self.builds.join("out")
    }

    /// cargo's build of the workspace it runs in.
    fn compile() -> Vec<String> {
        [
            "cargo",
            "build",
            "--release",
            "--locked",
            "-p",
            "co-cli",
            "--message-format=json-render-diagnostics",
        ]
        .map(str::to_owned)
        .into()
    }

    /// cargo's build of `pin` into [`Update::installed`], with the lock file of its commit.
    fn install(pin: &Pin) -> Vec<String> {
        let url = pin.url();
        [
            "cargo",
            "install",
            "--git",
            &url,
            "--rev",
            pin.rev(),
            "--locked",
            "--force",
            "co-cli",
        ]
        .map(str::to_owned)
        .into()
    }

    /// The last `co` cargo's messages name, under a target triple when one is configured.
    fn compiled(messages: &[u8]) -> Option<PathBuf> {
        Message::parse_stream(messages)
            .filter_map(Result::ok)
            .filter_map(|message| match message {
                Message::CompilerArtifact(artifact) => artifact.executable,
                _ => None,
            })
            .filter(|executable| executable.file_name() == Some("co"))
            .last()
            .map(Into::into)
    }

    /// Refused unless `binary` answers `--help`, `commands` and the `--help` of each command `commands` lists; a
    /// binary this update built is then removed, one an earlier update left stays for the next try.
    fn serves(&self, binary: &Path, tree: &Tree, fresh: bool, err: &mut dyn Write) -> Result<(), Stop> {
        let Err(fault) = self.answers(binary) else {
            return Ok(());
        };
        if fresh {
            for file in [binary, &Settings::beside(binary)] {
                if let Err(e) = fs::remove_file(file) {
                    writeln!(err, "co update: {}: {e}", file.display()).ok();
                }
            }
        }
        Err(Stop::new(
            Some(tree),
            Step::Serve,
            format!("{} {fault}; {CURRENT} still serves", tree.binary()),
        ))
    }

    /// The digest of the settings the services read at their start, as the commit of `sources` holds them, once `binary`
    /// read each from the checkout; refused when one does not read. None for a binary that has no `co settings`.
    fn settings(&self, binary: &Path, sources: &Sources) -> Result<Option<String>, Stop> {
        let Sources { commit, tree, .. } = sources;
        let stopped = |fault: Unfit| {
            Stop::new(
                Some(tree),
                Step::Settings,
                format!("no service restarts: {} {fault}", tree.binary()),
            )
        };
        if !self.lists(binary, &["settings"]).map_err(stopped)? {
            return Ok(None);
        }
        let read = self.asked(binary, vec!["settings".to_owned()]).map_err(stopped)?;
        let files: Vec<String> = String::from_utf8_lossy(&read.stdout)
            .lines()
            .map(|file| format!("build/{file}"))
            .collect();
        let named = ["ls-tree", commit.as_str(), "--"]
            .into_iter()
            .chain(files.iter().map(String::as_str));
        let held = self.printed(&named.collect::<Vec<_>>())?;
        Ok(Some(hex::encode(Sha256::digest(held))))
    }

    /// The first of `binary`'s `--help`, `commands` and each listed command's `--help` that it does not answer, as
    /// "does not serve `co msg send --help` (exit 2)".
    fn answers(&self, binary: &Path) -> Result<(), Unfit> {
        self.asked(binary, CommandPath::default().help())?;
        let listed = self.asked(binary, vec!["commands".to_owned()])?;
        for line in String::from_utf8_lossy(&listed.stdout).lines() {
            let Ok(path) = line.parse::<CommandPath>();
            self.asked(binary, path.help())?;
        }
        Ok(())
    }

    /// Whether `binary` has the command of these `words`.
    fn lists(&self, binary: &Path, words: &[&str]) -> Result<bool, Unfit> {
        let listed = self.asked(binary, vec!["commands".to_owned()])?;
        let words = words.join(" ");
        Ok(String::from_utf8_lossy(&listed.stdout)
            .lines()
            .any(|line| line == words))
    }

    /// What `binary` answers to `args`; its failure in words, as "does not serve `co commands` (exit 2)".
    fn asked(&self, binary: &Path, args: Vec<String>) -> Result<Done, Unfit> {
        let asked = format!("`co {}`", args.join(" "));
        let argv = [binary.display().to_string()].into_iter().chain(args);
        let why = match System::default().run(&Command::new(argv, START).env(self.env.clone())) {
            Ok(done) if done.succeeded() => return Ok(done),
            Ok(done) => {
                let stderr = done.said();
                match (stderr.is_empty(), done.code) {
                    (false, _) => stderr,
                    (true, Some(code)) => format!("exit {code}"),
                    (true, None) => format!("signal {}", done.signal.unwrap_or_default()),
                }
            }
            Err(e) => e.to_string(),
        };
        Err(Unfit::Unserved { asked, why })
    }

    /// Turns `bin/co-current` to `tree`'s binary with a rename, so no served binary is ever written over (macOS
    /// kills a signed executable rewritten in place), after writing every job's restart marker.
    fn swap(bin: &Path, tree: &Tree) -> Result<(), Stop> {
        let link = bin.join(format!(".{CURRENT}"));
        let unwritten = |path: &Path| {
            let path = path.display().to_string();
            move |e: io::Error| Stop::new(Some(tree), Step::Other, format!("{path}: {e}"))
        };
        fs::remove_file(&link).if_there().map_err(unwritten(&link))?;
        symlink(tree.binary(), &link).map_err(unwritten(&link))?;
        Update::mark(bin, tree, &Job::ALL)?;
        let current = bin.join(CURRENT);
        fs::rename(&link, &current).map_err(unwritten(&current))
    }

    /// Writes the restart marker of each of `jobs`; one that stands keeps the plist it names.
    fn mark(bin: &Path, tree: &Tree, jobs: &[Job]) -> Result<(), Stop> {
        for job in jobs {
            let marker = bin.join(job.marker());
            OpenOptions::new()
                .create(true)
                .append(true)
                .open(&marker)
                .map_err(|e| Stop::new(Some(tree), Step::Other, format!("{}: {e}", marker.display())))?;
        }
        Ok(())
    }

    /// Restarts each job whose marker stands and launchd has loaded, loads the one an update left unloaded, and
    /// removes the marker of each job restarted or not loaded. A job that did not restart keeps its marker for the next update, and the managers are told.
    /// Answers those it restarted.
    fn restart(&self, bin: &Path, tree: &Tree, out: &mut dyn Write, err: &mut dyn Write) -> Vec<Job> {
        let mut all = Vec::new();
        for job in Job::ALL {
            let marker = bin.join(job.marker());
            if !marker.exists() {
                continue;
            }
            let target = job.target();
            match self.kick(job, &marker) {
                Ok(restarted) => {
                    if let Err(e) = fs::remove_file(&marker) {
                        writeln!(
                            err,
                            "co update: {}: {e}; the next update restarts {job} again",
                            marker.display()
                        )
                        .ok();
                    }
                    if restarted {
                        all.push(job);
                        writeln!(out, "co update: restarted {target}").ok();
                    }
                }
                Err(e) => {
                    writeln!(
                        err,
                        "co update: {target} did not restart ({e}); the next update tries again"
                    )
                    .ok();
                    let failed = Failed {
                        tree: Some(tree.clone()),
                        step: Step::Restart(job),
                    };
                    self.told(&failed, err);
                }
            }
        }
        all
    }

    /// Restarts `job` if launchd has it loaded: whether it restarted. A job whose pinned code requirement is stale
    /// is loaded again from its plist, as a kickstart would spawn the new binary against the old requirement and
    /// launchd would refuse it with EX_CONFIG on every respawn. `marker` names that plist from before the job is
    /// unloaded, so the next update loads a job that this one left unloaded.
    fn kick(&self, job: Job, marker: &Path) -> Result<bool, KickError> {
        let launchctl = |args: &[&str]| {
            let argv = ["launchctl"].iter().chain(args).map(|arg| (*arg).to_owned());
            System::default().run(&Command::new(argv, START).env(self.env.clone()))
        };
        let target = job.target();
        let printed = launchctl(&["print", &target])?;
        if !printed.succeeded() {
            let plist = fs::read_to_string(marker)?;
            if plist.is_empty() {
                return Ok(false);
            }
            launchctl(&["bootstrap", &Job::domain(), &plist])?.checked()?;
            return Ok(true);
        }
        match Printed::of(&String::from_utf8_lossy(&printed.stdout)) {
            Printed {
                stale: true,
                plist: Some(plist),
            } => {
                fs::write(marker, &plist)?;
                launchctl(&["bootout", &target])?.checked()?;
                launchctl(&["bootstrap", &Job::domain(), &plist])?.checked()?;
            }
            Printed { .. } => {
                launchctl(&["kickstart", "-k", &target])?.checked()?;
            }
        }
        Ok(true)
    }

    /// Removes each staging copy and, when the link moved from `previous`, each binary other than `tree`'s and
    /// `previous`, with its settings, its acts and its link to a page; then each page that no link leads to.
    fn prune(bin: &Path, tree: &Tree, moved: Option<Option<&Path>>, err: &mut dyn Write) {
        let entries = match fs::read_dir(bin) {
            Ok(entries) => entries,
            Err(e) => {
                writeln!(err, "co update: {}: {e}", bin.display()).ok();
                return;
            }
        };
        let current = tree.binary();
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(name) = name.to_str() else {
                continue;
            };
            let stale = match (Built::of(name), moved) {
                (Some(Built::Staged), _) => true,
                (Some(Built::Binary), Some(previous)) => {
                    let binary = Built::binary(name);
                    binary != current && previous != Some(Path::new(binary))
                }
                (Some(Built::Binary), None) | (None, _) => false,
            };
            if !stale {
                continue;
            }
            let removed = match entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                true => fs::remove_dir_all(entry.path()),
                false => fs::remove_file(entry.path()),
            };
            if let Err(e) = removed {
                writeln!(err, "co update: {}: {e}", entry.path().display()).ok();
            }
        }
        if let Err(e) = Update::prune_pages(bin) {
            writeln!(err, "co update: an old page stays in {}: {e}", bin.display()).ok();
        }
    }

    /// Tells the managers of `failed`; when that fails, says so on `err`, and the log keeps the failure alone.
    fn told(&self, failed: &Failed, err: &mut dyn Write) {
        if let Err(e) = self.tell.tell(failed) {
            writeln!(err, "co update: the managers were not told ({e})").ok();
        }
    }
}

impl Ancestry for Update<'_> {
    fn ran(&self, args: &[&str]) -> Result<Done, RunError> {
        let argv = ["git"].iter().chain(args).map(|arg| (*arg).to_owned());
        let command = Command::new(argv, GIT)
            .cwd(&self.checkout)
            .env(self.env.clone().real().for_repo());
        System::default().run(&command)
    }
}

/// `update.failed`: what stopped an update, from which the daemon words its message to the managers.
pub struct FailedRoute;

impl Route for FailedRoute {
    const NAME: &'static str = "update.failed";
    type Ask = Failed;
    type Answer = Told;
}

/// What `update.failed` did.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Told {
    /// The managers were told now.
    Now,
    /// They were told of this failure last, so nothing was sent.
    Before,
}
