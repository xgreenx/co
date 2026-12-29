//! The tests of a commit of our own, all of them or those that start a fence: a fence starts in no other, so the test
//! programs are built in one and started outside of it. Nothing that the build wrote is started but the bytes answered here.
//!
//! The place of a test decides whether it starts a fence: it does where it stands below a module [`SANDBOX_TESTS`] of a
//! crate's test program.

use crate::{
    Files,
    Whose,
    making::{
        MakeError,
        Making,
        io_at,
    },
    toolchain::TESTED_CLIPPY,
};
use co_core::{
    Command,
    CommandRunner,
    Env,
    Refuses,
    RunError,
    SANDBOX_TESTS,
};
use serde::Deserialize;
use sha2::{
    Digest as _,
    Sha256,
};
use std::{
    collections::BTreeSet,
    env,
    ffi::{
        OsStr,
        OsString,
    },
    fmt,
    fs::{
        self,
        OpenOptions,
    },
    io::{
        self,
        Write as _,
    },
    os::unix::fs::{
        OpenOptionsExt as _,
        symlink,
    },
    path::{
        Path,
        PathBuf,
    },
    slice,
    time::{
        Duration,
        Instant,
    },
};

/// The module in that one whose tests start `node`.
const SCRIPTS: &str = "node";
/// The most of what a test program says that is kept.
const SAID: u64 = 16 * 1024 * 1024;
/// How long one start of a test program may take with the tests that start a fence.
const FENCED_TIME: Duration = Duration::from_secs(30 * 60);
/// How long with all of its tests, on [`THREADS`]: that of `co-cli` takes 15 minutes on ten.
const WHOLE_TIME: Duration = Duration::from_secs(3 * 60 * 60);
/// How many tests of a program run at a time where all of them do: the machine has other work.
const THREADS: &str = "3";
/// How long git may take to list the files of a commit.
const GIT: Duration = Duration::from_secs(60);
/// The folders of the system's own programs.
const SYSTEM: [&str; 4] = ["/usr/bin", "/bin", "/usr/sbin", "/sbin"];
/// The folder that a test's own files lie below: the path of a socket has room for 103 bytes.
const FILES: &str = "/tmp";

/// Which tests of a commit run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tested {
    /// Those in a module [`SANDBOX_TESTS`], which start a fence.
    Fenced,
    /// Each one, slowly.
    All,
}

impl Tested {
    /// How long one start of a test program may take.
    fn time(self) -> Duration {
        match self {
            Tested::Fenced => FENCED_TIME,
            Tested::All => WHOLE_TIME,
        }
    }

    /// Whether `test`, by its path in its program, is one.
    fn has(self, test: &str) -> bool {
        let modules = || test.rsplit_once("::").map(|(modules, _)| modules);
        match self {
            Tested::Fenced => modules()
                .is_some_and(|all| all.split("::").any(|one| one == SANDBOX_TESTS)),
            Tested::All => true,
        }
    }
}

/// A test program of a crate.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Suite {
    /// Its package, whose folder has the same name.
    pub package: String,
    /// Its test target, whose folder has the same name.
    pub test: String,
}

/// A program that the build gave.
pub struct Program {
    /// The path that the tests know it by.
    pub path: PathBuf,
    /// Its bytes, read once.
    pub bytes: Vec<u8>,
}

/// The suites of a commit with their programs, as the build in the fence gave them.
pub struct Suites {
    /// Which of their tests run.
    pub tested: Tested,
    /// Each with the path of its test program.
    pub starts: Vec<(Suite, PathBuf)>,
    /// Those, and the programs that the tests start.
    pub programs: Vec<Program>,
}

/// The suites of a commit, laid where no process of the build is left.
pub struct Laid {
    tested: Tested,
    starts: Vec<(Suite, PathBuf)>,
    /// The SHA-256 of each program.
    sums: Vec<(PathBuf, [u8; 32])>,
    /// The build's folder, with the checkout in it.
    folder: PathBuf,
}

/// What the tests find outside.
#[derive(Clone, Copy)]
pub struct Outside<'o> {
    /// The folder with the programs of the compiler.
    pub compiler: &'o Path,
    /// The folder of `node` and of the compiler of TypeScript, as [`crate::ScriptPrograms::place`] tells it.
    pub scripts: &'o Path,
    /// What starts the test programs.
    pub runner: &'o dyn CommandRunner,
}

/// What came of the tests, each named by its package, its test program and its path in that.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Results {
    /// Those that failed, and failed again alone.
    pub red: BTreeSet<String>,
    /// Those that did not run, for this machine has no `node` where [`Outside::scripts`] says.
    pub left: BTreeSet<String>,
    /// What the test programs said.
    pub said: String,
}

/// Why nothing is known of the tests.
#[derive(Debug, thiserror::Error)]
pub enum SuiteError {
    /// A program is another than the build gave.
    #[error("{} is not the program that was built", .0.display())]
    Changed(PathBuf),
    /// A test program has none of the tests that it was built for.
    #[error("{0} has none of the tests that it was built for")]
    NoTests(Suite),
    /// A test program ended without a result for each test.
    #[error("{suite} ended with {code:?} and without a result of each test: {said}")]
    Unfinished {
        /// Which.
        suite: Suite,
        /// Its exit code; none for a signal.
        code: Option<i32>,
        /// The end of what it said.
        said: String,
    },
    /// A file or folder did not read or write.
    #[error("{}: {source}", path.display())]
    Io {
        /// Which.
        path: PathBuf,
        /// Why.
        source: io::Error,
    },
    /// It did not start, or its time was over.
    #[error(transparent)]
    Run(#[from] RunError),
}

impl Refuses for SuiteError {}

/// A line of what cargo tells of a build.
#[derive(Deserialize)]
struct Told {
    executable: Option<PathBuf>,
    target: Target,
}

#[derive(Deserialize)]
struct Target {
    name: String,
    kind: Vec<String>,
}

/// What a test program says at its end.
struct Ended {
    /// How many tests ran.
    ran: usize,
    /// How many did not, for they are marked `ignore`: the list of a program's tests holds them too.
    ignored: usize,
    /// The names of those that failed.
    red: BTreeSet<String>,
}

impl fmt::Display for Suite {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {}", self.package, self.test)
    }
}

impl Suite {
    /// The one that `file`, a path in the repository, puts tests of `tested` into.
    pub fn of(file: &str, tested: Tested) -> Option<Suite> {
        let mut parts = file.strip_suffix(".rs")?.split('/');
        let (Some("crates"), Some(package), Some("tests"), Some(test)) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            return None;
        };
        let holds = match tested {
            Tested::Fenced => parts.any(|part| part == SANDBOX_TESTS),
            // The program's root: the file itself, or `main.rs` in the folder of its name.
            Tested::All => {
                matches!((parts.next(), parts.next()), (None | Some("main"), None))
            }
        };
        holds.then(|| Suite {
            package: package.to_owned(),
            test: test.to_owned(),
        })
    }
}

impl Making<'_> {
    /// Builds the test programs of the commit that hold tests of `tested`, and the programs that they start. The tests read
    /// their code with the clippy `packed`, which they find where it is laid.
    pub fn suites(&self, packed: &[u8], tested: Tested) -> Result<Suites, MakeError> {
        let began = Instant::now();
        let folder = self.emptied()?;
        let fenced = self.fenced(&folder, "", began, Some(packed))?;
        let suites = self.named(tested)?;
        let clippy = Making::carried(&folder);
        let clippy = clippy.to_string_lossy();
        let mut build = vec!["test", "--no-run", "--message-format=json"];
        for Suite { package, test } in &suites {
            build.extend(["-p", package, "--test", test]);
        }
        let set = [(TESTED_CLIPPY, &*clippy)];
        let told = self.cargo(&fenced, &folder.join("code"), &build, &set)?;
        let built = Told::programs(&told.stdout).filter(|(target, _)| {
            target.is("bin")
                || target.is("test") && suites.iter().any(|one| one.test == target.name)
        });
        let mut starts = Vec::new();
        let mut programs = vec![Program {
            path: Making::carried(&folder),
            bytes: Making::unpacked(packed).map_err(io_at(&folder))?,
        }];
        let below = folder.join("target");
        for (target, path) in built {
            if programs.iter().any(|program| program.path == path) {
                continue;
            }
            // The build wrote the path as well, and below its target folder alone nothing of the checkout lies.
            let bytes = Making::taken(&below, &path)?;
            if target.is("test") {
                let own = suites.iter().find(|one| one.test == target.name);
                starts.extend(own.map(|suite| (suite.clone(), path.clone())));
            }
            programs.push(Program { path, bytes });
        }
        match suites
            .iter()
            .find(|suite| starts.iter().all(|(one, _)| one != *suite))
        {
            Some(none) => Err(MakeError::NoProgram(below.join(&none.test))),
            None => Ok(Suites {
                tested,
                starts,
                programs,
            }),
        }
    }

    /// The suites of the commit that hold tests of `tested`.
    fn named(&self, tested: Tested) -> Result<BTreeSet<Suite>, MakeError> {
        let words = [
            "ls-tree",
            "-r",
            "-z",
            "--name-only",
            self.commit.as_str(),
            "crates",
        ];
        let files = Command::git(words, GIT)
            .cwd(self.clone)
            .env(Env::current().real().for_repo().own_git());
        let files = self.runner.run(&files)?.checked()?.stdout;
        let files = String::from_utf8_lossy(&files);
        let suites: BTreeSet<Suite> = files
            .split('\0')
            .filter_map(|file| Suite::of(file, tested))
            .collect();
        match suites.is_empty() {
            true => Err(MakeError::NoSuite),
            false => Ok(suites),
        }
    }

    /// Lays `suites` anew. All that the build left goes first, its processes too: both the checkout and the programs stand
    /// at the paths that they had, which are compiled into the tests.
    pub fn lay(&self, suites: Suites) -> Result<Laid, MakeError> {
        let folder = self.emptied()?;
        let files = Files {
            clone: self.clone,
            commit: self.commit,
            runner: self.runner,
        };
        files.lay(&folder.join("code"), Whose::Others(self.bounds))?;
        suites.laid(folder)
    }
}

impl Suites {
    /// Writes the programs, each at its path, beside the checkout that `folder` holds.
    pub fn laid(self, folder: PathBuf) -> Result<Laid, MakeError> {
        let mut sums = Vec::new();
        for Program { path, bytes } in self.programs {
            let at = path.parent().unwrap_or(&folder);
            fs::create_dir_all(at).map_err(io_at(at))?;
            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o555)
                .open(&path)
                .map_err(io_at(&path))?;
            file.write_all(&bytes).map_err(io_at(&path))?;
            sums.push((path, Sha256::digest(&bytes).into()));
        }
        Ok(Laid {
            tested: self.tested,
            starts: self.starts,
            sums,
            folder,
        })
    }
}

impl Told {
    /// The programs that cargo's lines `told` name, each with what it was built from.
    fn programs(told: &[u8]) -> impl Iterator<Item = (Target, PathBuf)> {
        told.split(|byte| *byte == b'\n').filter_map(|line| {
            let told: Told = serde_json::from_slice(line).ok()?;
            Some((told.target, told.executable?))
        })
    }
}

impl Target {
    fn is(&self, kind: &str) -> bool {
        self.kind.iter().any(|one| one == kind)
    }
}

impl Ended {
    /// What the end of `said`, all that a test program wrote, tells; none without a line of its results, or where that names
    /// not every test that failed.
    fn of(said: &str) -> Option<Ended> {
        let (_, results) = said.rsplit_once("\ntest result: ")?;
        let (_, counts) = results.lines().next()?.split_once(". ")?;
        let count = |what: &str| -> Option<usize> {
            let mut counts = counts.split("; ");
            counts.find_map(|one| one.strip_suffix(what)?.parse().ok())
        };
        let (passed, failed) = (count(" passed")?, count(" failed")?);
        let ignored = count(" ignored")?;
        let red: BTreeSet<String> = match said.rsplit_once("\nfailures:\n") {
            Some((_, names)) if failed > 0 => names
                .lines()
                .map_while(|line| line.strip_prefix("    "))
                .map(str::to_owned)
                .collect(),
            _ => BTreeSet::new(),
        };
        (red.len() == failed).then_some(Ended {
            ran: passed + failed,
            ignored,
            red,
        })
    }
}

impl Laid {
    /// Runs the tests, one program after the other. A test sees no variable of this process, an empty home and a folder for
    /// its files that go with it, and all that it starts ends with its program. One that fails runs once more, alone: a busy
    /// machine is enough to end a build that has a bound.
    pub fn run(&self, outside: Outside<'_>) -> Result<Results, SuiteError> {
        let links = self.folder.join("programs");
        fs::create_dir(&links).map_err(suite_io(&links))?;
        let node = outside.scripts.join("node").canonicalize().ok();
        if let Some(node) = &node {
            symlink(node, links.join("node")).map_err(suite_io(&links))?;
        }
        let found = [outside.compiler.to_owned(), links];
        let found = found.into_iter().chain(SYSTEM.map(PathBuf::from));
        let path = env::join_paths(found).unwrap_or_default();
        let mut results = Results::default();
        for (suite, program) in &self.starts {
            let start = Start {
                laid: self,
                outside,
                path: &path,
                suite,
                program,
            };
            let (left, tests): (Vec<String>, Vec<String>) = start
                .tests()?
                .into_iter()
                .partition(|test| node.is_none() && Start::is_of_scripts(test));
            let named = |test: String| format!("{suite} {test}");
            results.left.extend(left.into_iter().map(named));
            if tests.is_empty() {
                continue;
            }
            for test in start.fail(&tests, &mut results.said)? {
                let again = start.fail(slice::from_ref(&test), &mut results.said)?;
                results.red.extend(again.into_iter().map(named));
            }
        }
        Ok(results)
    }

    /// Refused where one of the programs is another than the build gave.
    fn is_whole(&self) -> Result<(), SuiteError> {
        for (path, sum) in &self.sums {
            let bytes = fs::read(path).map_err(suite_io(path))?;
            if <[u8; 32]>::from(Sha256::digest(&bytes)) != *sum {
                return Err(SuiteError::Changed(path.clone()));
            }
        }
        Ok(())
    }
}

/// How one test program starts.
struct Start<'s> {
    laid: &'s Laid,
    outside: Outside<'s>,
    /// Where it finds programs by their names.
    path: &'s OsStr,
    suite: &'s Suite,
    program: &'s Path,
}

impl Start<'_> {
    /// The most of a program's words that say why it did not finish.
    const TAIL: usize = 2000;

    /// Whether `test` starts `node`.
    fn is_of_scripts(test: &str) -> bool {
        let modules: Vec<&str> = test.split("::").collect();
        modules
            .windows(2)
            .any(|pair| pair == [SANDBOX_TESTS, SCRIPTS])
    }

    /// The tests that run, of which one has to be there.
    fn tests(&self) -> Result<Vec<String>, SuiteError> {
        let (_, said) = self.says(&["--list", "--format", "terse"])?;
        let tests = said.lines().filter_map(|line| line.strip_suffix(": test"));
        let tests: Vec<String> = tests
            .filter(|test| self.laid.tested.has(test))
            .map(str::to_owned)
            .collect();
        match tests.is_empty() {
            true => Err(SuiteError::NoTests(self.suite.clone())),
            false => Ok(tests),
        }
    }

    /// Those of `tests` that fail. What the program says is added to `heard`.
    fn fail(
        &self,
        tests: &[String],
        heard: &mut String,
    ) -> Result<BTreeSet<String>, SuiteError> {
        let words: Vec<&str> = ["--exact"]
            .into_iter()
            .chain(tests.iter().map(String::as_str))
            .collect();
        let (code, said) = self.says(&words)?;
        heard.push_str(&said);
        match Ended::of(&said) {
            Some(ended)
                if ended.ran > 0
                    && ended.ran + ended.ignored == tests.len()
                    && ended.red.iter().all(|red| tests.contains(red))
                    && ended.red.is_empty() == (code == Some(0)) =>
            {
                Ok(ended.red)
            }
            _ => {
                let from =
                    said.floor_char_boundary(said.len().saturating_sub(Start::TAIL));
                Err(SuiteError::Unfinished {
                    suite: self.suite.clone(),
                    code,
                    said: said[from..].trim().to_owned(),
                })
            }
        }
    }

    /// The exit code of the program started with `words`, and what it says.
    fn says(&self, words: &[&str]) -> Result<(Option<i32>, String), SuiteError> {
        self.laid.is_whole()?;
        let own = tempfile::Builder::new().prefix("co-").tempdir_in(FILES);
        let own = own.map_err(suite_io(FILES.as_ref()))?;
        let at = own.path().canonicalize().map_err(suite_io(own.path()))?;
        let [home, files] = ["home", "files"].map(|name| at.join(name));
        for folder in [&home, &files] {
            fs::create_dir(folder).map_err(suite_io(folder))?;
        }
        let threads = match self.laid.tested {
            Tested::Fenced => None,
            Tested::All => Some(("RUST_TEST_THREADS", THREADS.into())),
        };
        let variables: [(&str, OsString); 5] = [
            ("HOME", home.into()),
            ("TMPDIR", files.into()),
            ("PATH", self.path.to_owned()),
            ("LANG", "en_US.UTF-8".into()),
            ("CO_TYPESCRIPT", self.outside.scripts.into()),
        ];
        let variables = variables.into_iter().chain(threads);
        let env = Env(variables
            .map(|(name, value)| (name.into(), value))
            .collect());
        let program = self.program.display().to_string();
        let words = words.iter().map(|word| (*word).to_owned());
        let command =
            Command::new([program].into_iter().chain(words), self.laid.tested.time())
                .cwd(self.laid.folder.join("code"))
                .env(env)
                .guest(SAID);
        let done = self.outside.runner.run(&command)?;
        let mut said = String::from_utf8_lossy(&done.stdout).into_owned();
        // What a test program writes there is no result: it goes first.
        said.insert_str(0, &String::from_utf8_lossy(&done.stderr));
        Ok((done.code, said))
    }
}

/// Of a path, the error that names it.
fn suite_io(path: &Path) -> impl FnOnce(io::Error) -> SuiteError + use<> {
    let path = path.to_owned();
    move |source| SuiteError::Io { path, source }
}
