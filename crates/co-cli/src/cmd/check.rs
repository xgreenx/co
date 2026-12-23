//! `co check`: rustfmt, clippy and the tests of the Rust workspace of `co` in one call, in the lane every checkout's
//! cargo runs share. A change that adds a name or a record id of the company is refused before that. It prints what
//! failed, the hints of the Rust rules no lint tells, and one last line, and exits with the first failure's code.

use std::collections::{BTreeSet, HashSet};
use std::env;
use std::ffi::OsStr;
use std::fmt;
use std::fs;
use std::io;
use std::os::unix::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::{self, ExitCode};
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};

use cargo_metadata::Metadata;
use clap::Args;
use co_core::company::PROGRAM_REPOSITORY;
use co_core::{Build, Command, CommandRunner, Done, Env, Refusal, RunError, System};
use co_messages::queue::QueueCheck;
use jiff::SignedDuration;
use thiserror::Error;

use crate::{Checked, Command as CliCommand, Context};

pub mod names;
mod output;
pub mod rules;

use names::{Named, Names};
use output::{Counts, Output, Program};
use rules::{Added, Hint, Rules, UnreadHunk};

/// Where a checkout holds the Cargo workspace, from its root: in the company's folder of it, or the root itself.
const WORKSPACES: [&str; 2] = ["build/rust", ""];
/// The crate that tells the workspace from another repository's.
const OWN_CRATE: &str = "co-cli";
/// The script that runs cargo commands one checkout at a time, from the main checkout's root.
const LANE: &str = "build/lane/lane4.sh";
/// The variable the lane sets, and its value once a run holds the lane.
const LANE_HELD: (&str, &str) = ("LANE4_LOCKED", "2");
/// The variable the lane names the checkout by whose copy its commands run in.
const LANE_CHECKOUT: &str = "LANE4_WORKTREE";
/// The folder of a crate's tests, from its own: no other crate builds what lies there.
const TESTS: &str = "tests";
/// The branch whose merge base a changed file is told from.
const MAIN: &str = "origin/main";
/// The folder of each step's whole output, in the work tree's git folder.
const LOGS: &str = "co-check";
/// How long git and `cargo metadata` have to answer.
const ANSWER: Duration = Duration::from_secs(60);
/// How long one of a step's commands may hold the lane.
const STEP: Duration = Duration::from_secs(60 * 60);
/// How many test programs run at once, and with how many threads each: most of a program's time is one slow test.
const PROGRAMS: usize = 4;
const TEST_THREADS: &str = "6";

/// `co check [<crate>…]`: runs `cargo fmt --check`, `cargo clippy -D warnings` and every test over the named crates,
/// else over each crate with a file changed since origin/main and the crates that
/// depend on it. A crate whose tests alone
/// changed brings only those whose tests read a file of them.
///
/// It prints what failed, then one line, and exits with the first failure's code. Between them stands a hint for each
/// added line that breaks a Rust rule no lint tells; a hint fails nothing.
///
/// Nothing runs while an added line holds a word of the build folder's `company.words` or the id of a decision, a task
/// or a message: the code serves any company. A test's ids are made up and count as none.
///
/// It waits for the lane by itself. It builds and runs the checkout's code: check an outside author's commit only in the
/// credential-free container.
#[derive(Debug, Args)]
pub struct CheckArgs {
    /// Crates to check, and no other.
    #[arg(value_name = "CRATE")]
    crates: Vec<String>,
    /// Check every crate.
    #[arg(long, conflicts_with = "crates")]
    all: bool,
}

impl CliCommand for CheckArgs {
    /// It reads no store and writes none, so it never waits on a queue.
    fn queue(&self) -> QueueCheck {
        QueueCheck::Read
    }

    fn run(self, ctx: &mut Context<'_>, _checked: Checked<Self>) -> Result<ExitCode, Refusal> {
        let cwd = env::current_dir().map_err(|e| Refusal::new(format!("co check: no working folder: {e}")))?;
        let env = ctx.company.env();
        let of = env.0.get(OsStr::new(LANE_CHECKOUT)).filter(|_| Lane::is_held(env));
        let checkout = Checkout::of(of.map_or(cwd.as_path(), Path::new), &cwd, env)?;
        // Before the lane too, so a check of nothing is refused without a wait.
        let changed = checkout.changed(env)?;
        let scope = checkout.scope(&self.crates, self.all, changed.as_ref(), env)?;
        checkout.names_nobody(ctx.company.build(), changed.as_ref(), env)?;
        if !Lane::is_held(env)
            && let Some(lane) = Lane::of(&ctx.company.main_checkout()?)
        {
            let mut lane = lane.command(&checkout.root, &self.crates, self.all);
            return Err(Refusal::new(format!(
                "co check: {LANE} does not start: {}",
                lane.exec()
            )));
        }
        let report = checkout.check(scope, changed.as_ref(), env, ctx.out)?;
        writeln!(ctx.out, "{report}").map_err(|e| Refusal::new(format!("co check: {e}")))?;
        Ok(report.exit())
    }
}

/// The lane's script in co's own main checkout, never the checkout's under check: a branch cut before a change of the
/// script would wait on another lock.
pub struct Lane {
    script: PathBuf,
    co: PathBuf,
}

impl Lane {
    /// Whether a caller with this environment already runs in the lane.
    fn is_held(env: &Env) -> bool {
        let (name, held) = LANE_HELD;
        env.0.get(OsStr::new(name)).is_some_and(|value| value == held)
    }

    /// The lane of the main checkout at `main`; none where it has no script.
    pub fn of(main: &Path) -> Option<Lane> {
        let script = main.join(LANE);
        script.is_file().then(|| Lane {
            script,
            co: main.join("bin").join("co"),
        })
    }

    /// The check of the checkout at `root`, run again inside the lane by the launcher: a run may wait past the
    /// `co update` that removes this binary.
    pub fn command(&self, root: &Path, crates: &[String], all: bool) -> process::Command {
        let words = [self.co.display().to_string(), "check".to_owned()]
            .into_iter()
            .chain(all.then(|| "--all".to_owned()))
            .chain(crates.iter().cloned())
            .map(|word| Quoted(&word).to_string())
            .collect::<Vec<_>>();
        let mut lane = process::Command::new(&self.script);
        lane.arg(root).arg(format!("exec {}", words.join(" ")));
        lane
    }
}

/// A word as sh reads it back, whatever it holds.
struct Quoted<'w>(&'w str);

impl fmt::Display for Quoted<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "'{}'", self.0.replace('\'', r"'\''"))
    }
}

/// A checkout that holds the workspace: its root, its work tree's git folder, and the workspace's crates.
struct Checkout {
    root: PathBuf,
    git: PathBuf,
    /// The workspace, from the root; empty where it is the root.
    workspace: &'static str,
    /// The workspace the steps build: that of the lane's copy of the checkout, or of the checkout itself.
    built: PathBuf,
    members: Vec<Member>,
}

/// A crate of the workspace.
struct Member {
    name: String,
    /// Its folder, from the workspace.
    folder: PathBuf,
    /// The crates its manifest names, those of its tests and build script included.
    needs: BTreeSet<String>,
}

impl Member {
    /// The part of the crate that holds the file at `held`, from the workspace.
    fn part(&self, held: &Path) -> Part {
        if held.starts_with(self.folder.join(TESTS)) {
            Part::Tests
        } else {
            Part::Code
        }
    }
}

/// The part of the workspace a file is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// A crate's own `tests` folder. One of that name under `src` is code.
    Tests,
    /// Everything else.
    Code,
}

/// The files changed since the commit this branch shares with origin/main, from the checkout's root.
struct Changed {
    /// That commit.
    base: String,
    tracked: Vec<PathBuf>,
    /// Those git does not track.
    new: Vec<PathBuf>,
}

/// Why the rules did not read a file.
#[derive(Debug, Error)]
enum Unread {
    #[error(transparent)]
    Git(#[from] RunError),
    #[error(transparent)]
    Hunk(#[from] UnreadHunk),
    #[error(transparent)]
    Text(#[from] io::Error),
}

/// Which crates a check covers.
enum Scope {
    /// The caller named them.
    Named(BTreeSet<String>),
    /// Those with a changed file and those that depend on them or read their tests; `outside` changed files lie
    /// outside the workspace.
    Changed { crates: BTreeSet<String>, outside: Outside },
    /// The whole workspace, and why.
    Whole(Whole),
}

/// Why a check covers every crate.
enum Whole {
    /// The caller asked for it.
    Asked,
    /// This file of the workspace belongs to no crate.
    Shared(PathBuf),
    /// Git names no commit this branch shares with origin/main.
    NoBase,
}

impl Checkout {
    /// The checkout that holds `folder`, its steps run on the files of the one that holds `built`.
    fn of(folder: &Path, built: &Path, env: &Env) -> Result<Checkout, Refusal> {
        let answer = |folder: &Path, question: &str| {
            git(folder, env, &["rev-parse", question])
                .map(|answer| PathBuf::from(answer.trim_end_matches('\n')))
                .map_err(|e| Refusal::new(format!("co check: {} is in no checkout: {e}", folder.display())))
        };
        let root = answer(folder, "--show-toplevel")?;
        let git = answer(folder, "--absolute-git-dir")?;
        let built = answer(built, "--show-toplevel")?;
        let foreign = || {
            Refusal::new(format!(
                "co check: {} holds no workspace of co, the one it knows the checks of: nothing ran",
                root.display()
            ))
        };
        let workspace = Checkout::workspace(&root).ok_or_else(foreign)?;
        let built = built.join(Checkout::workspace(&built).ok_or_else(foreign)?);
        let crates_root = root.join(workspace);
        let argv = ["cargo", "metadata", "--no-deps", "--format-version=1"].map(str::to_owned);
        let done = System::default()
            .run(&Command::new(argv, ANSWER).cwd(&crates_root).env(env.clone()))
            .and_then(Done::checked)
            .map_err(|e| Refusal::new(format!("co check: {e}")))?;
        let metadata: Metadata = serde_json::from_slice(&done.stdout)
            .map_err(|e| Refusal::new(format!("co check: cargo metadata's answer: {e}")))?;
        let members = metadata
            .packages
            .into_iter()
            .map(|package| {
                let folder = package
                    .manifest_path
                    .parent()
                    .map_or(Path::new(""), |folder| folder.as_std_path());
                Ok(Member {
                    folder: folder.strip_prefix(&crates_root).map_err(|_| foreign())?.to_path_buf(),
                    name: package.name.to_string(),
                    needs: package.dependencies.into_iter().map(|needed| needed.name).collect(),
                })
            })
            .collect::<Result<Vec<_>, Refusal>>()?;
        if !members.iter().any(|member| member.name == OWN_CRATE) {
            return Err(foreign());
        }
        Ok(Checkout {
            root,
            git,
            workspace,
            built,
            members,
        })
    }

    /// Where the checkout at `root` holds a Cargo workspace; none where it holds none.
    fn workspace(root: &Path) -> Option<&'static str> {
        WORKSPACES
            .into_iter()
            .find(|folder| root.join(folder).join("Cargo.toml").is_file())
    }

    /// The files changed since origin/main; none where git names no commit the branch shares with it.
    fn changed(&self, env: &Env) -> Result<Option<Changed>, Refusal> {
        let Ok(base) = git(&self.root, env, &["merge-base", MAIN, "HEAD"]) else {
            return Ok(None);
        };
        let base = base.trim().to_owned();
        let files = |args: &[&str]| {
            let files =
                git(&self.root, env, args).map_err(|e| Refusal::new(format!("co check: the changed files: {e}")))?;
            let files = files.split('\0').filter(|file| !file.is_empty());
            Ok::<_, Refusal>(files.map(PathBuf::from).collect())
        };
        Ok(Some(Changed {
            tracked: files(&["diff", "--name-only", "--no-renames", "-z", &base])?,
            new: files(&["ls-files", "--others", "--exclude-standard", "-z"])?,
            base,
        }))
    }

    /// Refused while a line the change adds to the workspace names the company or a record of its; every line counts
    /// where git names no commit the branch shares with origin/main.
    fn names_nobody(&self, build: &Build, changed: Option<&Changed>, env: &Env) -> Result<(), Refusal> {
        let unread = |e: &dyn fmt::Display| Refusal::new(format!("co check: the company's names: {e}, nothing ran"));
        let words = build.text(names::FILE).map_err(|e| unread(&e))?;
        let names = Names::of(&words, PROGRAM_REPOSITORY).map_err(|e| unread(&e))?;
        let mut found: Vec<Named> = Vec::new();
        let mut read = |file: &Path, added: Result<Added, Unread>| -> Result<(), Refusal> {
            let told = |e: Unread| unread(&format!("{}: {e}", file.display()));
            let added = added.map_err(told)?;
            if !file.starts_with(self.workspace) {
                return Ok(());
            }
            match fs::read(self.root.join(file)) {
                // A new file that is empty or binary adds no line, and its path may still hold a name.
                Ok(text) => found.extend(names.read(file, self.part(file), &String::from_utf8_lossy(&text), &added)),
                // Deleted, or another repository's folder, of which git lists the folder alone.
                Err(e) if matches!(e.kind(), io::ErrorKind::NotFound | io::ErrorKind::IsADirectory) => {}
                Err(e) => return Err(told(e.into())),
            }
            Ok(())
        };
        match changed {
            Some(changed) => {
                for file in &changed.tracked {
                    read(file, self.added(file, &changed.base, env))?;
                }
                for file in &changed.new {
                    read(file, Ok(Added::Every))?;
                }
            }
            None => {
                let args = ["ls-files", "--cached", "--others", "--exclude-standard", "-z"];
                let files = git(&self.root, env, &args).map_err(|e| unread(&e))?;
                for file in files.split('\0').filter(|file| !file.is_empty()) {
                    read(Path::new(file), Ok(Added::Every))?;
                }
            }
        }
        if found.is_empty() {
            return Ok(());
        }
        let found = found.iter().map(|named| format!("  {named}\n")).collect::<String>();
        Err(Refusal::new(format!(
            "co check: this change names the company or one of its records, nothing ran:\n{found}A name belongs in the \
             company's settings, an id in the company's own records."
        )))
    }

    /// What to check: the crates the caller named, or all of them, else those the files changed since origin/main
    /// touch. Refused when a name is no crate's, and when nothing changed: a check that ran nothing is no pass.
    fn scope(&self, named: &[String], all: bool, changed: Option<&Changed>, env: &Env) -> Result<Scope, Refusal> {
        if all {
            return Ok(Scope::Whole(Whole::Asked));
        }
        if !named.is_empty() {
            let known: BTreeSet<&str> = self.members.iter().map(|member| member.name.as_str()).collect();
            if let Some(unknown) = named.iter().find(|name| !known.contains(name.as_str())) {
                let known = known.into_iter().collect::<Vec<_>>().join(" ");
                return Err(Refusal::new(format!(
                    "co check: no crate {unknown} in the workspace: {known}"
                )));
            }
            return Ok(Scope::Named(named.iter().cloned().collect()));
        }
        let Some(changed) = changed else {
            return Ok(Scope::Whole(Whole::NoBase));
        };
        let mut touched = BTreeSet::new();
        let mut tested = BTreeSet::new();
        let mut outside = Outside(0);
        for file in changed.tracked.iter().chain(&changed.new) {
            let Ok(held) = file.strip_prefix(self.workspace) else {
                outside.0 += 1;
                continue;
            };
            match self.member(file) {
                Some(member) => {
                    let crates = match member.part(held) {
                        Part::Tests => &mut tested,
                        Part::Code => &mut touched,
                    };
                    crates.insert(member.name.clone());
                }
                None => return Ok(Scope::Whole(Whole::Shared(file.clone()))),
            }
        }
        if touched.is_empty() && tested.is_empty() {
            return Err(Refusal::new(format!(
                "co check: no crate changed since {MAIN}, nothing ran{outside}; name crates, or --all"
            )));
        }
        let mut crates = self.with_dependents(touched);
        if !tested.is_empty() {
            let unread = |e: RunError| Refusal::new(format!("co check: the crates that read the changed tests: {e}"));
            crates.extend(self.with_readers(tested, env).map_err(unread)?);
        }
        Ok(Scope::Changed { crates, outside })
    }

    /// `crates`, whose tests changed, and each crate whose code names a file of those tests.
    fn with_readers(&self, mut crates: BTreeSet<String>, env: &Env) -> Result<BTreeSet<String>, RunError> {
        let folders = self
            .members
            .iter()
            .filter(|member| crates.contains(&member.name))
            .filter_map(|member| member.folder.file_name())
            .flat_map(|folder| ["-e".to_owned(), format!("/{}/{TESTS}/", folder.to_string_lossy())]);
        let search = ["grep", "-lz", "--untracked", "-F"].map(str::to_owned);
        let args: Vec<String> = search
            .into_iter()
            .chain(folders)
            .chain(["--", "*.rs"].map(str::to_owned))
            .collect();
        let readers = match git(&self.root, env, &args.iter().map(String::as_str).collect::<Vec<_>>()) {
            // No file names one.
            Err(RunError::Failed { code: Some(1), .. }) => return Ok(crates),
            read => read?,
        };
        let readers = readers.split('\0').filter_map(|file| self.member(Path::new(file)));
        crates.extend(readers.map(|member| member.name.clone()));
        Ok(crates)
    }

    /// The part of the workspace that holds the file at `path`, from the root.
    fn part(&self, path: &Path) -> Part {
        match (path.strip_prefix(self.workspace), self.member(path)) {
            (Ok(held), Some(member)) => member.part(held),
            _ => Part::Code,
        }
    }

    /// The crate that holds the file at `path`, from the root.
    fn member(&self, path: &Path) -> Option<&Member> {
        let held = path.strip_prefix(self.workspace).ok()?;
        self.members.iter().find(|member| held.starts_with(&member.folder))
    }

    /// `crates` and each crate that depends on one of them, at any depth.
    fn with_dependents(&self, mut crates: BTreeSet<String>) -> BTreeSet<String> {
        loop {
            let more: Vec<String> = self
                .members
                .iter()
                .filter(|member| !crates.contains(&member.name) && !member.needs.is_disjoint(&crates))
                .map(|member| member.name.clone())
                .collect();
            if more.is_empty() {
                return crates;
            }
            crates.extend(more);
        }
    }

    /// Runs the steps over `scope`, each whatever an earlier one found, and prints to `out` what each found as it ends.
    /// Each step's whole output replaces its last one in the logs' folder. One that gave no answer ends the steps. What
    /// the rules say of the lines `changed` adds comes last.
    fn check(
        &self,
        scope: Scope,
        changed: Option<&Changed>,
        env: &Env,
        out: &mut dyn io::Write,
    ) -> Result<Report, Refusal> {
        let logs = self.git.join(LOGS);
        fs::create_dir_all(&logs).map_err(|e| Refusal::new(format!("co check: {}: {e}", logs.display())))?;
        let started = Instant::now();
        let mut told = HashSet::new();
        let mut steps = Vec::new();
        for step in Step::ALL {
            let (ended, log) = match step.run(self, &scope, env) {
                Ok(ended) => ended,
                Err(e) => {
                    steps.push(Ended {
                        step,
                        texts: Vec::new(),
                        words: e.to_string(),
                        failed: Some(1),
                    });
                    break;
                }
            };
            let path = logs.join(format!("{step}.log"));
            fs::write(&path, log).map_err(|e| Refusal::new(format!("co check: {}: {e}", path.display())))?;
            for text in &ended.texts {
                if told.insert(text.clone()) {
                    writeln!(out, "{}\n", text.trim_end()).map_err(|e| Refusal::new(format!("co check: {e}")))?;
                }
            }
            steps.push(ended);
        }
        let hints = changed.map_or_else(Vec::new, |changed| self.hints(&scope, changed, env));
        for hint in &hints {
            writeln!(out, "hint: {hint}").map_err(|e| Refusal::new(format!("co check: {e}")))?;
        }
        Ok(Report {
            steps,
            hints: hints.len(),
            scope,
            took: started.elapsed(),
            logs,
        })
    }

    /// What the rules say of each line `changed` adds in the crates of `scope`, and each file they could not read.
    fn hints(&self, scope: &Scope, changed: &Changed, env: &Env) -> Vec<String> {
        let rules = Rules::of(self.members.iter().map(|member| member.name.as_str()));
        let covered = |file: &Path| {
            file.extension().is_some_and(|kind| kind == "rs")
                && self.member(file).is_some_and(|member| match scope {
                    Scope::Named(crates) => crates.contains(&member.name),
                    Scope::Changed { .. } | Scope::Whole(_) => true,
                })
        };
        let read = |file: &PathBuf, added: Result<Added, Unread>| match added
            .and_then(|added| self.read(&rules, file, &added))
        {
            Ok(hints) => hints.iter().map(Hint::to_string).collect(),
            Err(e) => vec![format!("{}: no rule read this file: {e}", file.display())],
        };
        let tracked = changed.tracked.iter().filter(|file| covered(file));
        let tracked = tracked.flat_map(|file| read(file, self.added(file, &changed.base, env)));
        let new = changed.new.iter().filter(|file| covered(file));
        tracked
            .chain(new.flat_map(|file| read(file, Ok(Added::Every))))
            .collect()
    }

    /// The lines added to `file` since `base`.
    fn added(&self, file: &Path, base: &str, env: &Env) -> Result<Added, Unread> {
        let file = file.to_string_lossy();
        let options = ["diff", "-U0", "--no-renames", "--no-color", "--no-ext-diff"];
        let diff: Vec<&str> = options.into_iter().chain([base, "--", &file]).collect();
        Ok(git(&self.root, env, &diff)?.parse()?)
    }

    /// The hints on the lines `added` to `file`; a deleted one adds none.
    fn read(&self, rules: &Rules, file: &Path, added: &Added) -> Result<Vec<Hint>, Unread> {
        if added.is_empty() {
            return Ok(Vec::new());
        }
        Ok(rules.read(file, self.part(file), &fs::read_to_string(self.root.join(file))?, added))
    }

    /// Runs `cargo <args>` over `scope` in the workspace, `rest` its last arguments.
    fn cargo(&self, args: &[&str], scope: &Scope, rest: &[&str], env: &Env) -> Result<Output, RunError> {
        let argv = ["cargo"].iter().chain(args).map(|word| (*word).to_owned());
        let argv = argv
            .chain(scope.packages())
            .chain(rest.iter().map(|word| (*word).to_owned()));
        let command = Command::new(argv, STEP).cwd(&self.built).env(env.clone());
        System::default().run(&command).map(|done| Output::of(&done))
    }

    /// Runs each test program cargo built, in its crate's folder as cargo does, some at once. Their order is cargo's.
    fn programs(&self, output: &Output, env: &Env) -> Result<Vec<Program>, RunError> {
        let left = Mutex::new(output.programs.iter().enumerate());
        let one = || -> Result<Vec<(usize, Program)>, RunError> {
            let mut ran = Vec::new();
            loop {
                let next = left.lock().unwrap_or_else(|e| e.into_inner()).next();
                let Some((at, built)) = next else {
                    return Ok(ran);
                };
                let folder = built.manifest.parent().unwrap_or(&self.built);
                let mut env = env.clone();
                env.0.insert("CARGO_MANIFEST_DIR".into(), folder.into());
                env.0.insert("RUST_TEST_THREADS".into(), TEST_THREADS.into());
                let command = Command::new([built.path.clone()], STEP).cwd(folder).env(env);
                let done = System::default().run(&command)?;
                let of = folder.strip_prefix(&self.built).ok();
                let member = self.members.iter().find(|member| Some(member.folder.as_path()) == of);
                let name = member.map_or("?", |member| member.name.as_str());
                ran.push((at, Program::of(format!("-p {name} {}", built.target), &done)));
            }
        };
        let mut ran = thread::scope(|scope| {
            let threads: Vec<_> = (0..PROGRAMS).map(|_| scope.spawn(one)).collect();
            let mut ran = Vec::new();
            for thread in threads {
                ran.extend(thread.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic))?);
            }
            Ok::<_, RunError>(ran)
        })?;
        ran.sort_by_key(|(at, _)| *at);
        Ok(ran.into_iter().map(|(_, program)| program).collect())
    }
}

/// What git answers in `folder`.
fn git(folder: &Path, env: &Env, args: &[&str]) -> Result<String, RunError> {
    let argv = ["git"].iter().chain(args).map(|word| (*word).to_owned());
    let command = Command::new(argv, ANSWER)
        .cwd(folder)
        .env(env.clone().real().for_repo());
    let done = System::default().run(&command)?.checked()?;
    Ok(String::from_utf8_lossy(&done.stdout).into_owned())
}

/// A step of the check, in the order they run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Fmt,
    Clippy,
    Tests,
}

impl fmt::Display for Step {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Step::Fmt => "fmt",
            Step::Clippy => "clippy",
            Step::Tests => "tests",
        })
    }
}

impl Step {
    const ALL: [Step; 3] = [Step::Fmt, Step::Clippy, Step::Tests];

    /// Runs CI's command, `.github/workflows/tests.yml`, over `scope`, going on past a failure: what it found, and its
    /// whole output.
    fn run(self, checkout: &Checkout, scope: &Scope, env: &Env) -> Result<(Ended, String), RunError> {
        const JSON: &str = "--message-format=json";
        let output = match self {
            Step::Fmt => checkout.cargo(&["fmt", "--check"], scope, &["--", "-l"], env)?,
            Step::Clippy => {
                let args = ["clippy", "--all-targets", "--locked", "--keep-going", JSON];
                checkout.cargo(&args, scope, &["--", "-D", "warnings"], env)?
            }
            Step::Tests => {
                let args = ["test", "--no-run", "--locked", "--no-fail-fast", JSON];
                let built = checkout.cargo(&args, scope, &[], env)?;
                if built.failed.is_none() {
                    let programs = checkout.programs(&built, env)?;
                    let docs = checkout.cargo(&["test", "--doc", "--locked", "--no-fail-fast"], scope, &[], env)?;
                    return Ok(Step::tests(&built, &programs, &docs));
                }
                built
            }
        };
        let (texts, words) = match self {
            Step::Fmt => {
                let files: Vec<String> = output
                    .text
                    .lines()
                    .map(|file| Path::new(file).strip_prefix(&checkout.built).unwrap_or(Path::new(file)))
                    .map(|file| format!("not formatted: {}", file.display()))
                    .collect();
                let words = format!("{} files not formatted", files.len());
                (files, words)
            }
            Step::Clippy => (output.errors.clone(), format!("{} errors", output.errors.len())),
            Step::Tests => (output.errors.clone(), "they did not build".to_owned()),
        };
        // A failure this reads nothing from, such as a build script's, prints cargo's own words, so none is silent.
        let (texts, words) = match output.failed {
            None => (Vec::new(), words),
            Some(_) if texts.is_empty() => (vec![output.words()], "cargo's own words above".to_owned()),
            Some(_) => (texts, words),
        };
        let ended = Ended {
            step: self,
            texts,
            words,
            failed: output.failed,
        };
        Ok((ended, output.to_string()))
    }

    /// Each failed test's own output under the arguments that run its program again, and the counts of all the tests.
    fn tests(built: &Output, programs: &[Program], docs: &Output) -> (Ended, String) {
        let mut texts: Vec<String> = programs.iter().filter_map(Program::failure).collect();
        let mut all = Counts::in_all(&docs.text);
        for counts in programs.iter().filter_map(|program| program.counts.as_ref()) {
            all.add(counts);
        }
        let mut words = all.to_string();
        let died = programs.iter().filter(|program| program.counts.is_none()).count();
        if died > 0 {
            words += &format!(", {died} test programs died");
        }
        if docs.failed.is_some() {
            texts.push(format!(
                "doc tests failed:\n{}\n{}",
                output::unpassed(&docs.text),
                docs.words()
            ));
        }
        let ended = Ended {
            step: Step::Tests,
            texts,
            words,
            failed: programs.iter().find_map(|program| program.failed).or(docs.failed),
        };
        let log = programs.iter().map(Program::to_string).collect::<String>();
        (ended, format!("{built}{log}{docs}"))
    }
}

/// A step that ended.
struct Ended {
    step: Step,
    /// What it prints: each failure in full.
    texts: Vec<String>,
    /// Its words in the last line.
    words: String,
    /// The code it failed with; none when it passed.
    failed: Option<u8>,
}

impl fmt::Display for Ended {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Ended { step, words, .. } = self;
        match (self.failed, step) {
            (Some(_), _) => write!(f, "{step} FAILED ({words})"),
            (None, Step::Tests) => write!(f, "{step} ok ({words})"),
            (None, _) => write!(f, "{step} ok"),
        }
    }
}

/// A whole check, which prints as its last line.
struct Report {
    steps: Vec<Ended>,
    /// How many hints it printed.
    hints: usize,
    scope: Scope,
    took: Duration,
    logs: PathBuf,
}

impl Report {
    /// The first failed step's code, 0 when each passed.
    fn exit(&self) -> ExitCode {
        ExitCode::from(self.steps.iter().find_map(|ended| ended.failed).unwrap_or(0))
    }
}

impl fmt::Display for Report {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let failed = self.steps.iter().any(|ended| ended.failed.is_some());
        let steps = self.steps.iter().map(Ended::to_string).collect::<Vec<_>>().join(", ");
        let took = SignedDuration::try_from(self.took).unwrap_or(SignedDuration::MAX);
        let took = SignedDuration::from_secs(took.as_secs());
        write!(
            f,
            "co check: {}: {steps}; {}; {took:#}",
            if failed { "FAILED" } else { "passed" },
            self.scope,
        )?;
        if self.hints > 0 {
            write!(f, "; {} hints above", self.hints)?;
        }
        match failed {
            true => write!(f, "; whole output: {}", self.logs.display()),
            false => Ok(()),
        }
    }
}

impl Scope {
    /// Cargo's arguments that name its crates; none for every crate.
    fn packages(&self) -> Vec<String> {
        match self {
            Scope::Named(crates) | Scope::Changed { crates, .. } => {
                crates.iter().map(|name| format!("--package={name}")).collect()
            }
            Scope::Whole(_) => Vec::new(),
        }
    }
}

impl fmt::Display for Scope {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let list = |crates: &BTreeSet<String>| crates.iter().cloned().collect::<Vec<_>>().join(" ");
        match self {
            Scope::Named(crates) => write!(f, "crates {}", list(crates)),
            Scope::Changed { crates, outside } => write!(
                f,
                "crates changed since {MAIN} and those that depend on them: {}{outside}",
                list(crates)
            ),
            Scope::Whole(Whole::Asked) => f.write_str("every crate"),
            Scope::Whole(Whole::Shared(file)) => write!(f, "every crate, since {} changed", file.display()),
            Scope::Whole(Whole::NoBase) => write!(f, "every crate, since git names no merge base with {MAIN}"),
        }
    }
}

/// How many changed files lie outside the workspace, which no step checks.
#[derive(Clone, Copy)]
struct Outside(usize);

impl fmt::Display for Outside {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            0 => Ok(()),
            n => write!(f, "; {n} changed files outside the workspace not checked"),
        }
    }
}
