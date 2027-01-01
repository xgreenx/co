//! The program in its three places: it starts the tests, and cargo starts it as the compiler and as the tests' starter.

use crate::{
    folder::Folder,
    list::List,
};
use co_callers::{
    Sent,
    Test,
};
use co_core::{
    Refusal,
    Sha,
};
use serde::Serialize;
use std::{
    collections::BTreeMap,
    env,
    ffi::{
        OsStr,
        OsString,
    },
    fs,
    io::{
        self,
        Write as _,
    },
    os::unix::{
        fs::symlink,
        process::{
            CommandExt as _,
            ExitStatusExt as _,
        },
    },
    path::{
        Path,
        PathBuf,
    },
    process::{
        Command,
        ExitCode,
        Stdio,
    },
};

/// The variable that names the folder of what the tests ran, for the starts by cargo.
const FOLDER: &str = "CO_RECORDER_FOLDER";
/// The variables by which nextest names the test that a program is started for.
const TEST: [&str; 2] = ["NEXTEST_BINARY_ID", "NEXTEST_TEST_NAME"];
/// The word by which cargo starts it for a test program.
const RUN: &str = "run";
/// What is linked into each counted program, beside the folder.
const NAME_O: &str = "name.o";
/// The link to this program, beside the folder, by which cargo starts it as the compiler.
const COMPILER: &str = "compiler";
/// The code by which nextest says that all tests came to their end and some failed: these get no record.
const TESTS_FAILED: i32 = 100;
/// The file by which a folder is a package or a workspace of cargo.
const MANIFEST: &str = "Cargo.toml";
/// By this file a project says that nextest runs its tests, side by side in a process each.
const SETTINGS: &str = ".config/nextest.toml";
/// How cargo calls the crate of a build script, which no test runs.
const SCRIPT: &str = "build_script_";

/// This program.
#[derive(Clone, Debug)]
pub struct Recorder {
    /// Its file.
    pub program: PathBuf,
}

/// The settings that cargo gets beside its own.
#[derive(Serialize)]
#[serde(rename_all = "kebab-case")]
struct Settings<'s> {
    build: BuildSettings<'s>,
    target: BTreeMap<&'s str, TargetSettings<'s>>,
}

#[derive(Serialize)]
#[serde(rename_all = "kebab-case")]
struct BuildSettings<'s> {
    rustc_workspace_wrapper: &'s Path,
}

#[derive(Serialize)]
struct TargetSettings<'s> {
    runner: (&'s Path, &'s str),
}

/// A command whose end counts.
trait Succeeds {
    /// What it printed; a refusal where it did not start or failed.
    fn succeed(&mut self) -> Result<Vec<u8>, Refusal>;
}

impl Succeeds for Command {
    fn succeed(&mut self) -> Result<Vec<u8>, Refusal> {
        let name = self.get_program().to_string_lossy().into_owned();
        let ended = self.stderr(Stdio::inherit()).output();
        let ended = ended.map_err(|error| Refusal::new(format!("{name}: {error}")))?;
        match ended.status.success() {
            true => Ok(ended.stdout),
            false => Err(Refusal::new(format!("{name} ended with {}", ended.status))),
        }
    }
}

impl Recorder {
    /// Does what `words`, its arguments, ask for.
    pub fn start(&self, words: &[OsString]) -> Result<ExitCode, Refusal> {
        match words {
            [word, command @ ..] if word == RUN => Recorder::run(command),
            [compiler, words @ ..]
                if Path::new(compiler).file_stem() == Some(OsStr::new("rustc")) =>
            {
                Recorder::compile(compiler, words)
            }
            [commit] => self.record(commit),
            _ => Err(Refusal::new("co-recorder <commit>")),
        }
    }

    fn folder() -> Result<Folder, Refusal> {
        let folder = env::var_os(FOLDER);
        let folder =
            folder.ok_or_else(|| Refusal::new(format!("{FOLDER} is not set")))?;
        Ok(Folder(folder.into()))
    }

    /// Starts `compiler` with `words` and a counter in each function, where it compiles a crate that tests run.
    fn compile(compiler: &OsStr, words: &[OsString]) -> Result<ExitCode, Refusal> {
        let mut command = Command::new(compiler);
        command.args(words);
        let name = words.iter().position(|word| word == "--crate-name");
        let name = name.and_then(|at| words.get(at + 1));
        if name.is_some_and(|name| !name.to_string_lossy().starts_with(SCRIPT)) {
            let Folder(folder) = Recorder::folder()?;
            let mut link = OsString::from("link-arg=");
            link.push(folder.with_file_name(NAME_O));
            command
                .args(["-C", "instrument-coverage"])
                .args(["-C", "llvm-args=-runtime-counter-relocation", "-C"])
                .arg(link);
        }
        Err(Refusal::of(command.exec()))
    }

    /// Starts `command`, a test program: for its list, or for the test that nextest names.
    fn run(command: &[OsString]) -> Result<ExitCode, Refusal> {
        let [Ok(program), Ok(name)] = TEST.map(env::var) else {
            let (program, words) = command
                .split_first()
                .ok_or_else(|| Refusal::new("no program"))?;
            return Err(Refusal::of(Command::new(program).args(words).exec()));
        };
        let ended = Recorder::folder()?.run(&Test { program, name }, command);
        let ended = ended.map_err(Refusal::of)?;
        let signal = || ended.signal().map_or(1, |signal| 128 + signal);
        let code = ended.code().unwrap_or_else(signal);
        Ok(u8::try_from(code).map_or(ExitCode::FAILURE, ExitCode::from))
    }

    /// The folder of the workspace in the repository at `root`: that one, or the only folder in it with a workspace.
    fn workspace(root: &Path) -> Result<PathBuf, Refusal> {
        if root.join(MANIFEST).is_file() {
            return Ok(root.to_owned());
        }
        let mut found = Vec::new();
        for entry in fs::read_dir(root).map_err(Refusal::of)? {
            let folder = entry.map_err(Refusal::of)?.path();
            if folder.join(MANIFEST).is_file() {
                found.push(folder);
            }
        }
        match found.as_slice() {
            [folder] => Ok(folder.clone()),
            _ => Err(Refusal::new(format!(
                "{} has no {MANIFEST}, and {} of its folders have one",
                root.display(),
                found.len()
            ))),
        }
    }

    /// Runs all tests and prints the record of `commit` below what they print.
    fn record(&self, commit: &OsStr) -> Result<ExitCode, Refusal> {
        let commit: Sha = commit.to_string_lossy().parse().map_err(Refusal::of)?;
        let root = env::current_dir().map_err(Refusal::of)?;
        let workspace = Recorder::workspace(&root)?;
        let work = tempfile::tempdir().map_err(Refusal::of)?;
        let folder = Folder(work.path().join("ran"));
        folder.prepare(&work.path().join(NAME_O))?;
        // The folder is compiled in. Cargo builds the workspace anew for a compiler at another path, and for nothing else here.
        let compiler = work.path().join(COMPILER);
        symlink(&self.program, &compiler).map_err(Refusal::of)?;
        let settings = work.path().join("counted.toml");
        let host = Command::new("rustc")
            .arg("-vV")
            .current_dir(&workspace)
            .succeed()?;
        let host = String::from_utf8_lossy(&host);
        let host = host.lines().find_map(|line| line.strip_prefix("host: "));
        let host = host.ok_or_else(|| Refusal::new("rustc names no host"))?;
        let text = toml::to_string(&Settings {
            build: BuildSettings {
                rustc_workspace_wrapper: &compiler,
            },
            target: [(
                host,
                TargetSettings {
                    runner: (&self.program, RUN),
                },
            )]
            .into(),
        });
        fs::write(&settings, text.map_err(Refusal::of)?).map_err(Refusal::of)?;
        let nextest = |word: &str| {
            let mut command = Command::new("cargo");
            command
                .args(["nextest", word, "--workspace", "--config"])
                .arg(&settings)
                .current_dir(&workspace)
                .env(FOLDER, &folder.0);
            command
        };
        // It takes in what each test and the programs it leaves behind print, so nothing comes after its end.
        let mut run = nextest("run");
        run.args(["--no-fail-fast", "--no-tests=pass"]);
        // Tests made for one process keep out of each other's way by its locks, which no other process sees.
        if !workspace.join(SETTINGS).is_file() {
            run.arg("--test-threads=1");
        }
        let ended = run.status().map_err(Refusal::of)?;
        if !ended.success() && ended.code() != Some(TESTS_FAILED) {
            return Err(Refusal::new(format!("cargo nextest ended with {ended}")));
        }
        let list = nextest("list")
            .args(["--message-format", "json"])
            .succeed()?;
        let list: List = serde_json::from_slice(&list).map_err(Refusal::of)?;
        let made = folder.record(&list, commit, &root.to_string_lossy());
        let made = made.map_err(Refusal::of)?;
        write!(io::stdout().lock(), "{}", Sent(&made)).map_err(Refusal::of)?;
        Ok(ExitCode::SUCCESS)
    }
}
