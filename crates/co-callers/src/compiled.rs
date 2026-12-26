//! A repository compiled so that each of its crates leaves the list of its calls, in a folder that is kept from one
//! commit to the next: then only the crates that a change reaches compile again.

use crate::lists::{COMPILER, ENDING, FOLDER, List};
use crate::source::Target;
use co_core::{Command, CommandRunner, Env, Refuses, RunError, Sha};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// How long the whole build may take.
const BUILD: Duration = Duration::from_secs(60 * 60);
/// How long git, or the compiler asked for its version, may take.
const ASK: Duration = Duration::from_secs(60);
/// The time of a file that is as it was: older than any build.
const OLD: Duration = Duration::from_secs(1_000_000_000);
/// What is compiled where all of it compiles. `--tests` alone leaves out a program whose own tests are off.
const TARGETS: [&str; 3] = ["--lib", "--bins", "--tests"];
/// The file that names the commit of a build that passed.
const PASSED: &str = "commit";

/// Why a repository gave no lists.
#[derive(Debug, thiserror::Error)]
pub enum CompileError {
    /// The code does not compile, or git or cargo gave no answer.
    #[error(transparent)]
    Run(#[from] RunError),
    /// The clone does not stand at the commit.
    #[error("the clone is at {at}, not at {asked}")]
    Elsewhere {
        /// Where it stands.
        at: String,
        /// The commit that was asked for.
        asked: Sha,
    },
    /// Cargo took a crate for built whose list is not there. All is built anew the next time.
    #[error("no list {} of this form: its build is taken away, so run it again", .0.display())]
    NoList(PathBuf),
    /// A file did not read or write.
    #[error("{}: {source}", path.display())]
    Io {
        /// Which.
        path: PathBuf,
        /// Why.
        source: io::Error,
    },
}

impl Refuses for CompileError {}

/// What cargo says of a crate that it built or found built, among the lines of its messages.
#[derive(Debug, Deserialize)]
struct Message {
    reason: String,
    package_id: Option<String>,
    target: Option<Built>,
    #[serde(default)]
    filenames: Vec<PathBuf>,
}

#[derive(Debug, Deserialize)]
struct Built {
    kind: Vec<String>,
    name: String,
    src_path: PathBuf,
}

/// The lists of a repository at a commit.
#[derive(Debug, Default)]
pub struct Compiled {
    /// The text of each list, by what it was compiled from.
    pub(crate) lists: BTreeMap<Target, Vec<String>>,
    /// The package of each crate that is another repository's, by the crate's name.
    pub(crate) packages: BTreeMap<String, String>,
    /// Whether the tests compiled too.
    pub(crate) tests: bool,
}

/// A clone and the folder that its build is kept in.
#[derive(Clone, Copy, Debug)]
pub struct Build<'b> {
    /// The clone.
    pub clone: &'b Path,
    /// The folder, which holds nothing else.
    pub folder: &'b Path,
    /// The program that writes the lists: `co-callers` itself.
    pub program: &'b Path,
}

impl Build<'_> {
    /// Compiles `commit`, at which the clone stands.
    pub fn run(&self, commit: &Sha, runner: &dyn CommandRunner) -> Result<Compiled, CompileError> {
        let at = self.git(&["rev-parse", "HEAD"], runner)?;
        if at.trim() != commit.to_string() {
            return Err(CompileError::Elsewhere {
                at: at.trim().to_owned(),
                asked: commit.clone(),
            });
        }
        let lists = self.folder.join("lists");
        fs::create_dir_all(&lists).map_err(io_at(&lists))?;
        let passed = self.folder.join(PASSED);
        if let Ok(kept) = fs::read_to_string(&passed) {
            self.keep_times(kept.trim(), runner)?;
            // A build that breaks off leaves crates of this commit beside those of the last one.
            fs::remove_file(&passed).map_err(io_at(&passed))?;
        }
        let env = self.env(&lists, runner)?;
        let (said, tests) = match self.check(&TARGETS, &env, runner) {
            Ok(said) => (said, true),
            Err(_) => (self.check(&[], &env, runner)?, false),
        };
        let mut compiled = Compiled {
            tests,
            ..Compiled::default()
        };
        let clone = self.clone.canonicalize().map_err(io_at(self.clone))?;
        for message in said
            .lines()
            .filter_map(|line| serde_json::from_str::<Message>(line).ok())
        {
            self.take(message, &clone, &lists, &mut compiled)?;
        }
        fs::write(&passed, format!("{commit}\n")).map_err(io_at(&passed))?;
        Ok(compiled)
    }

    /// Takes in the crate that `message` tells of.
    fn take(&self, message: Message, clone: &Path, lists: &Path, into: &mut Compiled) -> Result<(), CompileError> {
        let (Some(id), Some(built)) = (message.package_id, message.target) else {
            return Ok(());
        };
        if message.reason != "compiler-artifact" || built.kind.iter().any(|kind| kind == "custom-build") {
            return Ok(());
        }
        let (package, name) = (package(&id).to_owned(), built.name.replace('-', "_"));
        let Some(root) = built.src_path.strip_prefix(clone).ok().and_then(Path::to_str) else {
            into.packages.insert(name, package);
            return Ok(());
        };
        let stem = message.filenames.iter().find_map(|file| file.file_stem()?.to_str());
        let stem = stem.map(|stem| {
            stem.strip_prefix("lib")
                .filter(|stem| stem.starts_with(&name))
                .unwrap_or(stem)
        });
        let file = lists.join(format!("{}{ENDING}", stem.unwrap_or(&name)));
        let text = fs::read_to_string(&file).ok().filter(|text| List::read(text).is_some());
        let Some(text) = text else {
            for folder in [lists, &self.target()] {
                fs::remove_dir_all(folder).map_err(io_at(folder))?;
            }
            return Err(CompileError::NoList(file));
        };
        let target = Target {
            package,
            name,
            root: root.to_owned(),
            library: built
                .kind
                .iter()
                .any(|kind| kind.ends_with("lib") || kind == "proc-macro"),
        };
        into.lists.entry(target).or_default().push(text);
        Ok(())
    }

    fn target(&self) -> PathBuf {
        self.folder.join("target")
    }

    fn env(&self, lists: &Path, runner: &dyn CommandRunner) -> Result<Env, CompileError> {
        let asked = Command::new(["rustc", "-vV"].map(str::to_owned), ASK).cwd(self.clone);
        let told = runner.run(&asked)?.checked()?.stdout;
        let told = String::from_utf8_lossy(&told);
        let compiler = told.lines().find_map(|line| line.strip_prefix("commit-hash: "));
        let mut env = Env::current();
        for (name, value) in [
            (COMPILER, compiler.unwrap_or("unknown").into()),
            (FOLDER, lists.as_os_str().to_owned()),
            ("CARGO_TARGET_DIR", self.target().into_os_string()),
            ("RUSTC_WORKSPACE_WRAPPER", self.program.as_os_str().to_owned()),
            // An incremental build looks at changed functions alone, and the others would be in no list.
            ("CARGO_INCREMENTAL", "0".into()),
            ("CARGO_PROFILE_DEV_DEBUG", "0".into()),
        ] {
            env.0.insert(name.into(), value);
        }
        Ok(env)
    }

    /// What `cargo check` of the `targets` says of each crate.
    fn check(&self, targets: &[&str], env: &Env, runner: &dyn CommandRunner) -> Result<String, RunError> {
        let words = [
            "cargo",
            "check",
            "--workspace",
            "--locked",
            "--message-format=json-render-diagnostics",
        ];
        let argv = words.iter().chain(targets).map(|word| (*word).to_owned());
        let command = Command::new(argv, BUILD).cwd(self.clone).env(env.clone());
        let said = runner.run(&command)?.checked()?.stdout;
        Ok(String::from_utf8_lossy(&said).into_owned())
    }

    fn git(&self, args: &[&str], runner: &dyn CommandRunner) -> Result<String, RunError> {
        let done = runner.run(&Command::git(args, ASK).cwd(self.clone))?.checked()?;
        Ok(String::from_utf8_lossy(&done.stdout).into_owned())
    }

    /// Gives an old time to each file that is as it was at the commit `kept`, and to each folder without a change below
    /// it, which a build script can watch. A new clone gives all of them its own time, and cargo compiles what is newer
    /// than its build. Where git does not know `kept`, all stay new.
    fn keep_times(&self, kept: &str, runner: &dyn CommandRunner) -> Result<(), CompileError> {
        let Ok(changed) = self.git(&["diff", "--name-only", "--no-renames", "-z", kept], runner) else {
            return Ok(());
        };
        let changed: BTreeSet<&Path> = changed.split('\0').map(Path::new).collect();
        let moved: BTreeSet<&Path> = changed.iter().flat_map(|file| file.ancestors()).collect();
        let files = self.git(&["ls-files", "-z"], runner)?;
        let same = files.split('\0').filter(|file| !file.is_empty()).map(Path::new);
        let same: BTreeSet<&Path> = same
            .flat_map(Path::ancestors)
            .filter(|path| !moved.contains(path))
            .collect();
        let old = SystemTime::UNIX_EPOCH + OLD;
        for path in same.into_iter().map(|path| self.clone.join(path)) {
            // A link's own time counts for nothing, and a file that is gone has none.
            if fs::symlink_metadata(&path).is_ok_and(|told| !told.is_symlink()) {
                File::open(&path)
                    .and_then(|file| file.set_modified(old))
                    .map_err(io_at(&path))?;
            }
        }
        Ok(())
    }
}

/// Of a path, the error that names it.
fn io_at(path: &Path) -> impl FnOnce(io::Error) -> CompileError + '_ {
    move |source| CompileError::Io {
        path: path.to_owned(),
        source,
    }
}

/// The package that cargo's `<where from>#<name>@<version>` names; without a name it is the folder's.
fn package(id: &str) -> &str {
    let (from, after) = id.rsplit_once('#').unwrap_or((id, ""));
    match after.split_once('@') {
        Some((name, _)) => name,
        None => from.rsplit('/').next().unwrap_or(from),
    }
}
