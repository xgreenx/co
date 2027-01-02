//! `update`: fetches the program GitHub built of the commit of co's own repository that the main checkout pins, or
//! builds that commit where the pin names no release of it, or the committed `build/rust` where it pins none, into
//! `bin/co-<tree>`, turns the symlink `bin/co-current` to it once it answers the `--help` of every command it lists,
//! puts the company's acts and the page its settings name beside it, and restarts the launchd jobs that run it, as it
//! does when the settings they read at their start changed and still read; `commands`, that list; and the ask by which
//! the daemon tells the managers what stopped an update.

use std::{
    convert::Infallible,
    env,
    fmt,
    fs,
    io::{
        self,
        Write,
    },
    os::unix::process::CommandExt,
    path::{
        self,
        Path,
        PathBuf,
    },
    process::{
        self,
        ExitCode,
    },
    str::FromStr,
    time::Duration,
};

use clap::{
    Args,
    CommandFactory,
    Subcommand,
};
use co_core::{
    Acts,
    Ancestry,
    Command,
    CommandRunner,
    DefaultBranch,
    Done,
    Env,
    GitDir,
    Hex as _,
    Holds,
    NamedBy,
    ORIGIN_UNTOLD,
    Refusal,
    Replace,
    RunError,
    Sha,
    System,
    company::{
        MAIN,
        PROGRAM_REPOSITORY,
        Settings,
        SettingsError,
        USUAL_MAIN,
        main_ref,
    },
};
use co_github::{
    Commit,
    GitHub,
};
use co_messages::queue::QueueCheck;
use co_store::store::Store;
use co_sys::FileLock;
use co_watch::diskspace::Room;
use serde::{
    Deserialize,
    Serialize,
};
use sha2::{
    Digest,
    Sha256,
};

use crate::{
    Checked,
    Cli,
    Command as CliCommand,
    Context,
    cmd::{
        settings::Read,
        toolchain::{
            OwnToolchain,
            OwnToolchains,
        },
    },
    provenance::Provenance,
};
use beside::{
    ACTS,
    APP,
    CONTENT,
    Listed,
    NoFile,
};
use checked::Unfit;
use fetch::{
    Release,
    Version,
};
pub use noted::{
    Found,
    Noted,
    Source,
};
use pin::{
    FOLDER,
    PIN,
    Pin,
    PinError,
};
use stopped::{
    CompanyDaemon,
    Stop,
};
pub use stopped::{
    Failed,
    FailedRoute,
    Serving,
    Step,
    TakeSettingsRoute,
    Tell,
    Told,
    Took,
};
pub use swapped::Job;
use trial::{
    Samples,
    Trial,
    Tries as _,
};
use unpinned::{
    Own,
    Takes,
};
pub use web::Page;

pub(crate) mod beside;
mod checked;
pub mod duties;
pub mod faults;
mod fencetests;
pub mod fetch;
pub mod here;
pub mod live;
mod made;
mod next;
mod noted;
pub mod notes;
pub mod own;
pub(crate) mod pin;
pub mod proofs;
mod stopped;
pub(crate) mod swapped;
pub mod trial;
pub mod turn;
pub mod unpinned;
pub mod version;
pub mod waited;
pub(crate) mod web;

/// The symlink that names the binary serving now.
pub(crate) const CURRENT: &str = "co-current";
/// The workspace of a checkout that pins no commit.
const WORKSPACE: &str = "build/rust";
/// The folder of the work folder where a pinned commit is built.
pub(crate) const BUILDS: &str = "co-update";
/// The company's settings, which stand beside its binary as `bin/co-<tree>.toml`.
const SETTINGS: &str = "build/company.toml";
/// The file updates take turns on with a `flock`.
const LOCK: &str = ".co-update.lock";
/// The command by which a binary reads the acts in a folder.
const CHECK: [&str; 2] = ["settings", "acts"];
/// How long a git read may take.
const GIT: Duration = Duration::from_secs(30);
/// How long the release build may take.
const BUILD: Duration = Duration::from_secs(60 * 60);

/// The checkout's folder of the company's settings, which the jobs read.
const BUILT: &str = "build";
/// How long each answer of the new binary but its first one may take.
const START: Duration = Duration::from_secs(30);
/// How long each `launchctl` may take: launchd starts a job that began a moment ago only after 30 seconds more, and gives
/// its process time to end.
const LAUNCH: Duration = Duration::from_secs(60);
/// How long a shell that starts a job's program takes to become it, on a busy machine.
const BEGINS: Duration = Duration::from_secs(5);
/// How long a program may take from its first start on: on a busy machine a new one starts slowly.
const FIRST: Duration = Duration::from_secs(120);
/// How long the daemon has to answer a question of an update.
const ANSWER: Duration = Duration::from_secs(30);

/// `co update`: installs the co that main names as `bin/co-current`.
#[derive(Debug, Default, Args)]
#[command(args_conflicts_with_subcommands = true)]
pub struct UpdateArgs {
    /// What it does in place of an update.
    #[command(subcommand)]
    pub only: Option<Only>,
    /// Install this version, such as 0.3.0, be it an older one. Where the company pins its version in `build/co/Cargo.toml`,
    /// change it there.
    #[arg(long, value_name = "VERSION", conflicts_with = "keep")]
    pub to: Option<Version>,
    /// Keep the version that serves, and take the company's settings of now, as git's hook does after a merge. Without it a
    /// company that pins no version takes the newest.
    #[arg(long)]
    pub keep: bool,
}

/// What `co update` does without a change to what is installed.
#[derive(Debug, Subcommand)]
pub enum Only {
    /// Fetch the program GitHub built of a version that no pin names yet, check its signed record, and print the lines
    /// that name it in `build/co/Cargo.toml`.
    Fetch {
        /// The version, such as 0.3.0 or main-1a2b3c4d.
        version: Version,
        /// The commit it was built of.
        commit: Sha,
        /// Where the program goes: a path where nothing stands.
        file: PathBuf,
    },
    /// Have a program run the watcher's duties for about 13 minutes over a copy of the store and the messages, in a
    /// sandbox with no network, and print a flood, a thing told twice, a duty that never began or a daemon that finds no
    /// rest. No version waits for it.
    Duties {
        /// The program, which reads the settings beside it and the tables in `build` beside its folder.
        program: PathBuf,
    },
    /// Try another program of co as `co version` tries one, on a store of its own under the home folder, which stays where
    /// a step fails. The program lies in `bin` of a checkout of the company, with its settings beside it.
    Try {
        /// The program, such as bin/co of a checkout.
        program: PathBuf,
        /// What answers it for GitHub: `crates/co-cli/src/cmd/update/trial/gh.sh` of another version, in place of the
        /// program's own.
        #[arg(long, value_name = "FILE")]
        github: Option<PathBuf>,
    },
    /// Write what `co version` gives this program while it tries it, such as the plan of the trial's task, into a folder. The
    /// version that serves asks it of the one it tries.
    #[command(hide = true)]
    Samples {
        /// The folder, made where it is not there.
        folder: PathBuf,
    },
}

impl UpdateArgs {
    /// Starts this command again, with the words it was called with and the company's settings, once it wrote them to
    /// `missing`, the file the program lacks beside it: they are those of the company's main in the checkout around
    /// the program: origin's as last fetched, or the checkout's own where that names no repository and no `origin` is
    /// set. Where the checkout's own names none beside an `origin` that does, or whose main does not read, it takes
    /// neither. Answers only why it did not.
    pub fn restored(missing: PathBuf) -> Refusal {
        let refused = |why: &dyn fmt::Display| {
            let e = SettingsError::Missing(missing.clone());
            Refusal::new(format!("{e}, and `co update` did not write it: {why}"))
        };
        let Some(checkout) = missing.parent().and_then(Path::parent) else {
            return refused(&"it has no folder");
        };
        let held = |main: &str| {
            let show = ["show", &format!("{main}:{SETTINGS}")];
            System::default()
                .run(&Command::git(show, START).cwd(checkout))
                .and_then(Done::checked)
                .map(|shown| shown.stdout)
        };
        let read =
            |text: &[u8]| Settings::read(&missing, &String::from_utf8_lossy(text)).ok();
        let address = ["config", "--get", "remote.origin.url"];
        let address = System::default().run(&Command::git(address, START).cwd(checkout));
        // git exits with 1 where nothing sets it; where git did not say, there may be one.
        let has_origin = !address.is_ok_and(|asked| asked.code == Some(1));
        // The settings that name the branch are what is looked for: the clone was told origin's, and settings without a
        // repository count on the branch that they themselves name.
        let origins_main = GitDir::of(checkout).and_then(|clone| clone.origin_main());
        let is_told = origins_main.is_some();
        let origins_main = origins_main.map_or_else(
            || {
                let (name, by) = (USUAL_MAIN.to_owned(), NamedBy::Clone);
                DefaultBranch { name, by }.in_clone()
            },
            |main| main.in_clone(),
        );
        let origins = held(&origins_main);
        let on = ["symbolic-ref", "-q", "--short", "HEAD"];
        let on = System::default().run(&Command::git(on, START).cwd(checkout));
        let on = on.map(|asked| String::from_utf8_lossy(&asked.stdout).trim().to_owned());
        let own = [Some(USUAL_MAIN.to_owned()), on.ok()];
        let own = own.into_iter().flatten().find_map(|name| {
            let by = NamedBy::Settings;
            let main = DefaultBranch { name, by };
            let text = held(&main.in_clone()).ok()?;
            let settings = read(&text)?;
            (!settings.remote && settings.main == main.name).then_some((main.name, text))
        });
        // An `origin` left over from before and a commit that nobody reviewed look the same here.
        let origin_names_one = match &origins {
            Ok(text) => read(text).is_none_or(|settings| settings.remote),
            Err(_) => has_origin,
        };
        if let Some((main, _)) = &own
            && origin_names_one
        {
            return refused(&format!(
                "{main} names no repository, and {origins_main} does, or does not read. If the company left GitHub, run \
                 `git remote remove origin`; else run `git fetch origin`, or take the change out of {main}"
            ));
        }
        let own = own.filter(|_| !has_origin).map(|(_, text)| text);
        let written = match own.map_or(origins, Ok) {
            Ok(text) => missing.replace_with(&text),
            Err(e) if is_told => return refused(&e),
            Err(e) => return refused(&format!("{e}; {ORIGIN_UNTOLD}")),
        };
        if let Err(e) = written {
            return refused(&e);
        }
        match env::current_exe() {
            Ok(program) => refused(
                &process::Command::new(program)
                    .args(env::args_os().skip(1))
                    .exec(),
            ),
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
    fn run(
        self,
        ctx: &mut Context<'_>,
        _checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        if let Some(only) = self.only {
            let said = only.said(ctx)?;
            return match ctx.out.write_all(said.as_bytes()) {
                Ok(()) => Ok(ExitCode::SUCCESS),
                Err(e) => Err(Refusal::new(format!("co update: {e}"))),
            };
        }
        let takes = match (self.to, self.keep) {
            (Some(version), _) => Takes::Version(version),
            (None, true) => Takes::Served,
            (None, false) => Takes::Newest {
                than: match Provenance::here() {
                    Provenance::Version { number, .. } => number.parse().ok(),
                    Provenance::Development { .. } | Provenance::Main { .. } => None,
                },
            },
        };
        let main = ctx.company.main_checkout()?;
        let tell = CompanyDaemon {
            tasks: Store::company_folder(&main),
        };
        let github = ctx.company.owners_github()?;
        let builds = ctx.company.home()?.work().join(BUILDS);
        let update = Update {
            checkout: main,
            toolchains: OwnToolchains::of(&builds),
            builds,
            github: &github,
            env: ctx.company.env(),
            tell: &tell,
            page: &tell,
            min_free: Room::for_update(ctx.company.build(), &mut io::stderr()).update(),
            takes,
            waits: Waits::default(),
        };
        Ok(match update.run(ctx.out, &mut io::stderr()) {
            Ok(()) => ExitCode::SUCCESS,
            Err(_) => ExitCode::FAILURE,
        })
    }
}

impl Only {
    /// Does it, and answers what it prints.
    fn said(self, ctx: &Context<'_>) -> Result<String, Refusal> {
        match self {
            Only::Fetch {
                version,
                commit,
                file,
            } => {
                let commit = Commit {
                    repo: PROGRAM_REPOSITORY.parse()?,
                    rev: commit,
                };
                let github = ctx.company.owners_github()?;
                let release = Release::unpinned(
                    version,
                    &commit,
                    &github,
                    ctx.company.env(),
                    &file,
                );
                release
                    .map(|release| release.to_string())
                    .map_err(Refusal::of)
            }
            Only::Duties { program } => {
                let store = Store::company_folder(&ctx.company.main_checkout()?);
                let company = duties::Company {
                    home: ctx.company.home()?,
                    store: &store,
                    pace: duties::PACE,
                };
                let rehearsed = company.rehearse(&program)?;
                match rehearsed.faults.as_slice() {
                    [] => {
                        let seats = rehearsed.seats.map(|seats| format!(" and {seats}"));
                        Ok(format!(
                            "{} passed the rehearsal of its duties{}\n",
                            program.display(),
                            seats.unwrap_or_default()
                        ))
                    }
                    _ => Err(Refusal::of(rehearsed)),
                }
            }
            Only::Try { program, github } => {
                let at = |path: &Path, e: &io::Error| {
                    Refusal::new(format!("{}: {e}", path.display()))
                };
                let program = path::absolute(&program).map_err(|e| at(&program, &e))?;
                let mut trial =
                    Trial::at(ctx.company.home()?.clone(), &ctx.company.main_checkout()?);
                if let Some(github) = github {
                    let answers = fs::read_to_string(&github);
                    trial.github = Some(answers.map_err(|e| at(&github, &e))?);
                }
                let passed = trial.run(&program)?;
                Ok(format!(
                    "{} passed its trial and {passed}\n",
                    program.display()
                ))
            }
            Only::Samples { folder } => {
                let laid = Samples::lay(&folder);
                laid.map_err(|e| Refusal::new(format!("{}: {e}", folder.display())))?;
                Ok(String::new())
            }
        }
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
    fn run(
        self,
        ctx: &mut Context<'_>,
        _checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        let listed: String = CommandPath::every()
            .iter()
            .map(|path| format!("{path}\n"))
            .collect();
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
            for sub in command
                .get_subcommands()
                .filter(|sub| !sub.is_disable_help_flag_set())
            {
                let mut words = path.0.clone();
                words.push(sub.get_name().to_owned());
                open.push((CommandPath(words.clone()), sub));
                every.push(CommandPath(words));
            }
        }
        every.sort();
        every
    }

    /// The commands in `printed`, which a binary's `co commands` printed.
    fn listed(printed: &str) -> impl Iterator<Item = CommandPath> {
        printed.lines().map(|line| {
            let Ok(path) = line.parse::<CommandPath>();
            path
        })
    }

    /// Whether `printed`, which a binary's `co commands` printed, has the command of these `words`.
    fn is_listed(printed: &str, words: &[&str]) -> bool {
        CommandPath::listed(printed).any(|path| path.0 == words)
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
        Ok(CommandPath(
            line.split_whitespace().map(str::to_owned).collect(),
        ))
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
    /// That of the co whose pin or sources, and then its settings' git id, are `named`, each on its line.
    fn of(named: &str) -> Tree {
        Tree(hex::encode(Sha256::digest(named)))
    }

    /// That of the co that the files of `checkout` pin, committed or not.
    fn in_files(checkout: &Path) -> Result<Tree, Refusal> {
        let pin = checkout.join(PIN);
        let unread = |e| Refusal::new(format!("{}: {e}", pin.display()));
        let pinned =
            Pin::of(&fs::read_to_string(&pin).map_err(unread)?).map_err(Refusal::of)?;
        let Some(pinned) = pinned else {
            return Err(Refusal::new(format!("{} pins no commit", pin.display())));
        };
        let id = System::default()
            .run(&Command::git(["hash-object", "--", SETTINGS], GIT).cwd(checkout))
            .and_then(Done::checked)
            .map_err(Refusal::of)?;
        Ok(Tree::of(
            &(pinned.names() + &String::from_utf8_lossy(&id.stdout)),
        ))
    }

    /// The binary built from it, a file of `bin`.
    fn binary(&self) -> String {
        format!("co-{}", self.0)
    }

    /// Its staging copy in `bin`, renamed to [`Tree::binary`] once whole.
    fn staged(&self) -> String {
        format!(".co-{}", self.0)
    }
}

co_core::checked_text!(
    Tree,
    |id| (40..=64).contains(&id.len()) && id.is_hex(),
    Refusal,
    |id| { Refusal::new(format!("{id:?} names no build")) }
);

/// What a main checkout's HEAD says to build.
pub(crate) struct Sources {
    /// The commit HEAD named, which all of this is read from.
    commit: Sha,
    /// The name of its binary.
    tree: Tree,
    /// Where its program comes from.
    origin: Origin,
    /// The git id of the [`SETTINGS`] that `tree` names.
    settings: String,
    /// What stands beside its binary for the acts on GitHub.
    acts: Listed,
    /// The page that its binary serves; without one it serves none.
    page: Option<Commit>,
}

/// Where the program of a main checkout comes from.
pub(crate) enum Origin {
    /// The commit of co's own repository that its [`PIN`] names.
    Pinned(Pin),
    /// Its [`WORKSPACE`].
    Workspace,
    /// No file of the company names it.
    Own(Own),
}

impl Sources {
    /// The commit of co's own repository; none where no file pins one.
    fn pin(&self) -> Option<&Pin> {
        match &self.origin {
            Origin::Pinned(pin) => Some(pin),
            Origin::Workspace | Origin::Own(_) => None,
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
    /// Where the compiler lies that it starts; without it cargo is the one on PATH.
    pub toolchains: Option<OwnToolchains>,
    /// The server of the owner's page.
    pub page: &'a dyn Page,
    /// The free space, in bytes, a build needs on the checkout's disk: 43 GB for `co update`.
    pub min_free: u64,
    /// Which program it installs in a company whose files pin none.
    pub takes: Takes,
    /// How long a new program and launchd may take to answer.
    pub waits: Waits,
}

/// How long an update waits for an answer.
#[derive(Clone, Copy, Debug)]
pub struct Waits {
    /// The first one of a new program: macOS checks a program as it first starts, one after another, and a busy machine takes long.
    pub first: Duration,
    /// Each one of it after that.
    pub later: Duration,
    /// Each one of `launchctl`.
    pub launchd: Duration,
    /// How long a job's new process may take to become the program that serves, once `launchctl` ran out of its time.
    pub begins: Duration,
}

impl Default for Waits {
    fn default() -> Waits {
        Waits {
            first: FIRST,
            later: START,
            launchd: LAUNCH,
            begins: BEGINS,
        }
    }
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
        let unlocked = Stop::file(None, &path);
        let lock = match FileLock::try_open(&path).map_err(unlocked)? {
            Some(lock) => lock,
            None => {
                writeln!(out, "co update: waiting for the update that runs").ok();
                FileLock::open(&path).map_err(unlocked)?
            }
        };
        let own = self.own(&bin)?;
        if let Some((_, said)) = &own {
            writeln!(out, "co update: {said}").ok();
        }
        let own = own.map(|(own, _)| own);
        let mut sources = self.sources(own.as_ref())?;
        let mut tree = sources.tree.clone();
        let mut binary = bin.join(tree.binary());
        let mut fresh = !binary.exists();
        while !binary.exists() {
            if let Some(pin) = sources.pin() {
                pin.prove(self.github).map_err(|e| {
                    Stop::new(
                        Some(&tree),
                        Step::Unproven,
                        format!("{e}; {CURRENT} still serves"),
                    )
                })?;
            }
            let staged = bin.join(tree.staged());
            self.make(&sources, &staged, out, err)?;
            let unwritten = Stop::file(Some(&tree), &staged);
            sources = self.sources(own.as_ref())?;
            if sources.tree != tree {
                fs::remove_file(&staged).map_err(unwritten)?;
                tree = sources.tree.clone();
                binary = bin.join(tree.binary());
                fresh = !binary.exists();
                continue;
            }
            fs::rename(&staged, &binary).map_err(unwritten)?;
        }
        self.settle(&sources, &binary)?;
        let previous = match &sources.origin {
            Origin::Own(_) => self.before(&bin)?,
            Origin::Pinned(_) | Origin::Workspace => {
                fs::read_link(bin.join(CURRENT)).ok()
            }
        };
        let current = fs::read_link(bin.join(CURRENT)).ok();
        let moved = current.as_deref() != Some(Path::new(&tree.binary()));
        if moved {
            self.serves(&binary, &tree, fresh, err)?;
        }
        self.settings(&binary, &sources)?;
        self.place(&sources, &binary)?;
        let laid = self.lay(&sources, &binary)?;
        if moved {
            Update::swap(&bin, &tree)?;
            writeln!(out, "co update: {CURRENT} -> {}", tree.binary()).ok();
            if let (Origin::Own(own), Some(before)) = (&sources.origin, &previous)
                && own.is_new()
            {
                // Its own path: a new program that does not start can't lead back.
                let before = bin.join(before);
                writeln!(
                    out,
                    "co update: back again: `{0} update --to <version>`, with the version that `{0} --version` prints",
                    before.display()
                )
                .ok();
            }
        } else {
            let now = |source, path: &Path, found: &Found| {
                self.now(&sources.commit, source, path, found)
            };
            let mut unsettled = Vec::new();
            for job in Job::ALL {
                match job.unsettled(&bin, now) {
                    Some(job)
                        if job.read == Read::AsItRuns
                            && self.taken(&tree, out, err)? => {}
                    Some(job) => unsettled.push(job),
                    None => {}
                }
            }
            if !unsettled.is_empty() {
                let jobs: Vec<Job> =
                    unsettled.iter().map(|unsettled| unsettled.job).collect();
                Update::mark(&bin, &tree, &jobs)?;
                let named: Vec<String> = jobs.iter().map(Job::to_string).collect();
                writeln!(
                    out,
                    "co update: the settings {} read changed",
                    named.join(", ")
                )
                .ok();
                for why in &unsettled {
                    writeln!(out, "co update: {why}").ok();
                }
            }
        }
        self.hooks(&binary, err);
        let restarted = self.restart(&bin, &tree, out, err);
        let answered = match &laid {
            Some(laid) if restarted.contains(&Job::Page) => {
                self.answered(&tree, &binary, laid, err)
            }
            // launchd has no page's server to ask. One that did not restart keeps its marker, and is asked next time.
            Some(_) if !bin.join(Job::Page.marker()).exists() => {
                Update::settle_page(&bin, &tree)
            }
            _ => Ok(()),
        };
        if answered.is_err() {
            self.restart(&bin, &tree, out, err);
        }
        Update::prune(&bin, &tree, moved.then_some(previous.as_deref()), err);
        self.clear_builds(err);
        // One of launchd's that did not restart keeps its marker, and was told of.
        if !bin.join(Job::Daemon.marker()).exists() {
            self.left(&binary, out, err);
        }
        drop(lock);
        answered
    }

    /// git with `args` in the main checkout.
    fn command(&self, args: &[&str]) -> Command<'_> {
        let command = Command::git(args, GIT).cwd(&self.checkout);
        command.env(self.env.clone().real().for_repo())
    }

    /// Runs git with `args` in the main checkout.
    fn git(&self, args: &[&str]) -> Result<Done, Stop> {
        self.ran(args).map_err(|e| {
            Stop::new(
                None,
                Step::Other,
                format!("git {} does not run: {e}", args.join(" ")),
            )
        })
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

    /// What a job that read `path` from `source` would find there now, in the kind of `found`: a file of the checkout's
    /// `build` as `commit` or the company's main holds it, so a change nobody committed starts nothing, and any other file,
    /// such as the acts beside a binary, as it stands. None where git or the disk cannot tell.
    fn now(
        &self,
        commit: &Sha,
        source: Source,
        path: &Path,
        found: &Found,
    ) -> Option<Found> {
        let held = |rev: &str, path: &Path| {
            let path = path.strip_prefix(&self.checkout).ok()?.to_str()?;
            // A path that begins with `./` may go up again, as that of docs/org.md beside the settings does.
            let held = format!("{rev}:./{path}");
            let done = self.git(&["cat-file", "-e", &held]).ok()?;
            if !done.succeeded() {
                return Some(None);
            }
            self.printed(&["show", &held]).ok().map(Some)
        };
        match source {
            Source::Main => held(main_ref(), path).map(|text| found.of(text)),
            Source::Disk if path.starts_with(self.checkout.join(BUILT)) => {
                held(commit.as_str(), path).map(|text| found.of(text))
            }
            Source::Disk => found.again(path).ok(),
        }
    }

    /// The commit HEAD names now.
    fn head(&self) -> Result<Sha, Stop> {
        let named = self.printed(&["rev-parse", "--verify", "HEAD^{commit}"])?;
        String::from_utf8_lossy(&named)
            .trim()
            .parse::<Sha>()
            .map_err(|e| {
                Stop::new(
                    None,
                    Step::Other,
                    format!("git names no commit as HEAD: {e}"),
                )
            })
    }

    /// The commit that the [`PIN`] of `commit` names; none without that file, or where it names a folder of the
    /// checkout.
    fn pin(&self, commit: &Sha) -> Result<Option<Pin>, Stop> {
        if self
            .printed(&["ls-tree", commit.as_str(), "--", PIN])?
            .is_empty()
        {
            return Ok(None);
        }
        let manifest = self.printed(&["show", &format!("{commit}:{PIN}")])?;
        Pin::of(&String::from_utf8_lossy(&manifest)).map_err(|e: PinError| {
            Stop::new(None, Step::Unproven, format!("{e}; {CURRENT} still serves"))
        })
    }

    /// What the main checkout's HEAD builds: the commit it pins, its `build/rust`, or `own` where it has neither, with
    /// its [`SETTINGS`]; refused on
    /// another branch, at a commit the company's main does not hold, or with uncommitted changes to either. `git status`
    /// takes no optional lock, so a member's git in the main checkout never meets this one's index lock. HEAD is asked
    /// for its commit once, so a pull in between mixes no two commits.
    pub(crate) fn sources(&self, own: Option<&Own>) -> Result<Sources, Stop> {
        let commit = self.head()?;
        let origin = match (self.pin(&commit)?, own) {
            (Some(pin), _) => Origin::Pinned(pin),
            (None, Some(own)) if !self.has(&commit, WORKSPACE)? => {
                Origin::Own(own.clone())
            }
            (None, _) => Origin::Workspace,
        };
        let settings = format!("{commit}:{SETTINGS}");
        let settled = |names: String| {
            let settings = self.printed(&["rev-parse", &settings])?;
            Ok(names + &String::from_utf8_lossy(&settings))
        };
        let (folder, named) = match &origin {
            Origin::Pinned(pin) => (FOLDER, settled(pin.names())?),
            Origin::Own(own) => (SETTINGS, settled(own.names())?),
            Origin::Workspace => {
                let ids = self.printed(&[
                    "rev-parse",
                    &format!("{commit}:{WORKSPACE}"),
                    &settings,
                ])?;
                (WORKSPACE, String::from_utf8_lossy(&ids).into_owned())
            }
        };
        let tree = Tree::of(&named);
        // The settings' id is the last line of what the tree is named after.
        let settings = named.lines().last().unwrap_or_default().to_owned();
        let branch = self.git(&["symbolic-ref", "-q", "--short", "HEAD"])?;
        let branch = String::from_utf8_lossy(&branch.stdout);
        match branch.trim() {
            on if on == MAIN => {}
            "" => {
                return Err(Stop::new(
                    Some(&tree),
                    Step::OffMain,
                    format!("the main checkout is on a detached HEAD, not {MAIN}"),
                ));
            }
            other => {
                return Err(Stop::new(
                    Some(&tree),
                    Step::OffMain,
                    format!("the main checkout is on {other}, not {MAIN}"),
                ));
            }
        }
        if !self
            .printed(&[
                "--no-optional-locks",
                "status",
                "--porcelain",
                "--",
                folder,
                SETTINGS,
            ])?
            .is_empty()
        {
            return Err(Stop::new(
                Some(&tree),
                Step::Uncommitted,
                format!(
                    "{} has uncommitted changes, so no binary names them",
                    match folder {
                        SETTINGS => SETTINGS.to_owned(),
                        folder => format!("{folder} or {SETTINGS}"),
                    }
                ),
            ));
        }
        // Merged: beside a remote, what a member committed to main here alone is no reviewed code, nor are its settings.
        let main = main_ref();
        let held = self.holds(main, commit.as_str()).map_err(|e| {
            let reason = format!("git cannot tell whether HEAD is in {main}: {e}");
            Stop::new(Some(&tree), Step::Other, reason)
        })?;
        if held != Holds::Yes {
            return Err(Stop::new(
                Some(&tree),
                Step::OffMain,
                format!("the main checkout's HEAD is not in {main}"),
            ));
        }
        let page = self.page(&commit)?;
        let acts = format!("{ACTS}/");
        let acts = self.printed(&["ls-tree", "-z", commit.as_str(), "--", &acts, APP])?;
        let acts = Listed::of(&acts).map_err(|e: NoFile| {
            Stop::new(
                Some(&tree),
                Step::Settings,
                format!("{e}; {CURRENT} still serves"),
            )
        })?;
        Ok(Sources {
            commit,
            tree,
            origin,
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
            .map_err(Stop::file(Some(&sources.tree), &file))
    }

    /// Puts the acts of `sources` beside its `binary`, once `binary` read them from a staging folder; those that do not
    /// read are refused, and what stood there stays.
    fn place(&self, sources: &Sources, binary: &Path) -> Result<(), Stop> {
        let tree = &sources.tree;
        let folder = Acts::beside(binary);
        let staged = Acts::beside(&binary.with_file_name(tree.staged()));
        let unwritten = Stop::file(Some(tree), &folder);
        let unread = |why: String| {
            Stop::new(
                Some(tree),
                Step::Other,
                format!("{ACTS}: {why}; {CURRENT} still serves"),
            )
        };
        let command = self.command(&CONTENT).input(sources.acts.ids());
        let content = System::default().run(&command).and_then(Done::checked);
        let content = content.map_err(|e| unread(e.to_string()))?.stdout;
        let files = sources
            .acts
            .clone()
            .holding(&content)
            .map_err(|e| unread(e.to_string()))?;
        if files.stands(&folder).map_err(unwritten)? {
            return Ok(());
        }
        if !files.0.is_empty() {
            files.stage(&staged).map_err(unwritten)?;
            if let Err(fault) = self.reads(binary, &staged) {
                fs::remove_dir_all(&staged).map_err(unwritten)?;
                let why = format!(
                    "{ACTS} at HEAD {fault}; what stood beside the program stays"
                );
                return Err(Stop::new(Some(tree), Step::Settings, why));
            }
        }
        files.put(&staged, &folder).map_err(unwritten)
    }
}

impl Ancestry for Update<'_> {
    fn ran(&self, args: &[&str]) -> Result<Done, RunError> {
        System::default().run(&self.command(args))
    }
}
