//! The tests of a commit of our own that run on macOS alone: those that start a fence, which starts in no other, and those that
//! no other system compiles. Their programs are built in a fence and started outside of it. Nothing that the build wrote is
//! started but the bytes answered here.
//!
//! The place of a test decides: it is one of these where it stands below one of the [`MAC_TESTS`] of a crate's test program.

use crate::{
    Files,
    LastBuild,
    LeftIn,
    Whose,
    apart::making::{
        MakeError,
        Making,
        io_at,
    },
    last_build::Part,
    toolchain::TESTED_CLIPPY,
};
use co_core::{
    Command,
    Env,
    Exited,
    MAC_TESTS,
    Refuses,
    RunError,
    SANDBOX_TESTS,
    StartsAlone as _,
};
use co_sys::{
    Bytes,
    NewSession as _,
    Session,
};
use serde::Deserialize;
use sha2::{
    Digest as _,
    Sha256,
};
use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    env,
    ffi::{
        OsStr,
        OsString,
    },
    fmt,
    fs::{
        self,
        File,
        OpenOptions,
    },
    io::{
        self,
        Read as _,
        Write as _,
    },
    os::unix::fs::{
        OpenOptionsExt as _,
        PermissionsExt as _,
        symlink,
    },
    path::{
        Path,
        PathBuf,
    },
    process::{
        Command as Process,
        Stdio,
    },
    slice,
    time::{
        Duration,
        Instant,
    },
};

/// The module in the first of them whose tests start `node`.
const SCRIPTS: &str = "node";
/// The most of what a test program says that is kept.
const SAID: u64 = 16 * 1024 * 1024;
/// The most that a program of the tests has: it is not optimised and keeps its symbols, so it is far larger than a version's.
const LARGEST: Bytes = Bytes(2 * Bytes::GB);
/// How long what a test program left has to go once it is killed.
const GONE: Duration = Duration::from_secs(10);
/// How long git may take to list the files of a commit.
const GIT: Duration = Duration::from_secs(60);
/// The folders of the system's own programs.
const SYSTEM: [&str; 4] = ["/usr/bin", "/bin", "/usr/sbin", "/sbin"];
/// The folder that a test's own files lie below: the path of a socket has room for 103 bytes.
const FILES: &str = "/tmp";

/// A test program with one of the [`MAC_TESTS`].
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
    /// Each with the path of its test program.
    pub starts: Vec<(Suite, PathBuf)>,
    /// Those, and the programs that the tests start: other targets, and what build scripts of the commit made.
    pub programs: Vec<Program>,
}

/// The suites of a commit, laid where no process of the build is left.
pub struct Laid {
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
    /// What starts the test program of a path.
    pub starts: &'o dyn Fn(&Path) -> Process,
    /// How long the tests of all programs may take together.
    pub time: Duration,
}

/// What came of the tests, each named by its package, its test program and its path in that.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Results {
    /// Those that failed, and failed again alone.
    pub red: BTreeSet<String>,
    /// Those that had not ended once [`Outside::time`] was over, and by its package and name alone each test program that had not
    /// begun by then.
    pub late: BTreeSet<String>,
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
    /// A test program has no test in one of the [`MAC_TESTS`].
    #[error("{0} has no test in a module {modules}", modules = MAC_TESTS.join(" or "))]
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
    /// It did not start, or its end is not known.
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

/// The tests of one start that did not pass.
struct Failing {
    red: BTreeSet<String>,
    /// Those without a result once the time was over.
    late: BTreeSet<String>,
}

/// What one start of a test program came to.
struct Heard {
    /// Its exit code; none for a signal, or where its time was over.
    code: Option<i32>,
    /// What it said.
    said: String,
    /// Whether it was ended, for its time was over.
    is_late: bool,
}

impl fmt::Display for Suite {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {}", self.package, self.test)
    }
}

impl Suite {
    /// The one that `file`, a path in the repository, puts tests of macOS alone into.
    pub fn of(file: &str) -> Option<Suite> {
        let mut parts = file.strip_suffix(".rs")?.split('/');
        let (Some("crates"), Some(package), Some("tests"), Some(test)) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            return None;
        };
        parts.any(|part| MAC_TESTS.contains(&part)).then(|| Suite {
            package: package.to_owned(),
            test: test.to_owned(),
        })
    }
}

impl Making<'_> {
    /// Builds the test programs of the commit that have one of the [`MAC_TESTS`], and the programs that they start, those among
    /// them that a build script of the commit made. The tests read their code with the clippy `packed`, which they find where it is laid.
    /// Of what was compiled of the commit's own packages this build alone stays.
    pub fn suites(&self, packed: &[u8]) -> Result<Suites, MakeError> {
        let began = Instant::now();
        let folder = self.begun()?;
        let fenced = self.fenced(&folder, "", began, Some(packed))?;
        let suites = self.named()?;
        let clippy = Making::carried(&folder);
        let clippy = clippy.to_string_lossy();
        let mut build = vec!["test", "--no-run", "--message-format=json"];
        for Suite { package, test } in &suites {
            build.extend(["-p", package, "--test", test]);
        }
        // Incremental files double what a build leaves here, and spare the next one a few seconds of a minute.
        let set = [(TESTED_CLIPPY, &*clippy), ("CARGO_INCREMENTAL", "0")];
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
            let bytes = Making::taken(&below, &path, LARGEST)?;
            if target.is("test") {
                let own = suites.iter().find(|one| one.test == target.name);
                starts.extend(own.map(|suite| (suite.clone(), path.clone())));
            }
            programs.push(Program { path, bytes });
        }
        for path in Told::written(&told.stdout)? {
            let bytes = Making::taken(&below, &path, LARGEST)?;
            programs.push(Program { path, bytes });
        }
        LeftIn(&folder).end()?;
        let last = LastBuild {
            target: &below,
            profile: "debug",
            told: &told.stdout,
        };
        last.stays_alone_or_tells();
        match suites
            .iter()
            .find(|suite| starts.iter().all(|(one, _)| one != *suite))
        {
            Some(none) => Err(MakeError::NoProgram(below.join(&none.test))),
            None => Ok(Suites { starts, programs }),
        }
    }

    /// The suites of the commit.
    fn named(&self) -> Result<BTreeSet<Suite>, MakeError> {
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
        let suites: BTreeSet<Suite> = files.split('\0').filter_map(Suite::of).collect();
        match suites.is_empty() {
            true => Err(MakeError::NoSuite),
            false => Ok(suites),
        }
    }

    /// Lays `suites` anew. What the build left running ends first, and what it compiled is put aside: both the checkout and
    /// the programs stand at the paths that they had, which are compiled into the tests.
    pub fn lay(&self, suites: Suites) -> Result<Laid, MakeError> {
        let folder = self.begun()?;
        Making::puts_aside(&folder)?;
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

    /// The programs that the build scripts wrote of which cargo's lines `told` tell, those of the checkout's own packages:
    /// a test knows them by their path alone.
    fn written(told: &[u8]) -> Result<BTreeSet<PathBuf>, MakeError> {
        let mut programs = BTreeSet::new();
        for at in Part::own(told).filter_map(|part| part.out_dir) {
            for file in fs::read_dir(&at).map_err(io_at(&at))? {
                let file = file.map_err(io_at(&at))?;
                // Of the file itself, not of what a link leads to.
                let of = file.metadata().map_err(io_at(&at))?;
                if of.is_file() && of.permissions().mode() & 0o111 != 0 {
                    programs.insert(file.path());
                }
            }
        }
        Ok(programs)
    }
}

impl Target {
    fn is(&self, kind: &str) -> bool {
        self.kind.iter().any(|one| one == kind)
    }
}

impl Ended {
    /// What the end of `said`, all that a test program wrote, tells; none without a line of its results, or where that names
    /// not every test that failed. Its words are read since a test program tells its results as JSON on a nightly compiler
    /// alone.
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

impl Failing {
    /// Of `tests`, by what their program `said` until it was ended: a line for each that came to an end.
    fn of_late(tests: &[String], said: &str) -> Failing {
        let ended: BTreeMap<&str, &str> = said
            .lines()
            .filter_map(|line| line.strip_prefix("test ")?.rsplit_once(" ... "))
            .map(|(test, result)| {
                // One that has to panic is named with that.
                (test.split(" - ").next().unwrap_or(test), result.trim())
            })
            .filter(|(_, result)| !result.is_empty())
            .collect();
        let of = |is: &dyn Fn(Option<&&str>) -> bool| {
            let those = tests.iter().filter(|test| is(ended.get(test.as_str())));
            those.cloned().collect()
        };
        Failing {
            red: of(&|result| result.is_some_and(|result| result.starts_with("FAILED"))),
            late: of(&|result| result.is_none()),
        }
    }
}

impl Laid {
    /// Runs the tests, one program after the other. A test sees no variable of this process, an empty home and a folder for
    /// its files that go with it, and all that it starts ends with its program. One that fails runs once more, alone: a busy
    /// machine is enough to end a build that has a bound. Once the time is over nothing more starts.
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
        let until = Instant::now() + outside.time;
        let mut results = Results::default();
        let mut starts = self.starts.iter();
        for (suite, program) in starts.by_ref() {
            let start = Start {
                laid: self,
                outside,
                path: &path,
                suite,
                program,
                until,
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
            let Failing { red, late } = start.fail(&tests, &mut results.said)?;
            if late.is_empty() {
                for test in red {
                    let again = start.fail(slice::from_ref(&test), &mut results.said)?;
                    results.red.extend(again.red.into_iter().map(named));
                    results.late.extend(again.late.into_iter().map(named));
                }
            } else {
                results.red.extend(red.into_iter().map(named));
                results.late.extend(late.into_iter().map(named));
            }
            if !results.late.is_empty() {
                break;
            }
        }
        if !results.late.is_empty() {
            let unbegun = starts.map(|(suite, _)| suite.to_string());
            results.late.extend(unbegun);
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
    /// When the time is over.
    until: Instant,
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

    /// The tests that stand in one of the [`MAC_TESTS`], of which one has to be there.
    fn tests(&self) -> Result<Vec<String>, SuiteError> {
        let listed = self.says(&["--list", "--format", "terse"])?;
        if listed.is_late {
            return Err(self.unfinished(&listed));
        }
        let tests = listed
            .said
            .lines()
            .filter_map(|line| line.strip_suffix(": test"));
        let tests: Vec<String> = tests
            .filter(|test| {
                let modules = test.rsplit_once("::").map(|(modules, _)| modules);
                modules.is_some_and(|all| {
                    all.split("::").any(|one| MAC_TESTS.contains(&one))
                })
            })
            .map(str::to_owned)
            .collect();
        match tests.is_empty() {
            true => Err(SuiteError::NoTests(self.suite.clone())),
            false => Ok(tests),
        }
    }

    /// Those of `tests` that do not pass. What the program says is added to `heard`.
    fn fail(&self, tests: &[String], heard: &mut String) -> Result<Failing, SuiteError> {
        let words: Vec<&str> = ["--exact"]
            .into_iter()
            .chain(tests.iter().map(String::as_str))
            .collect();
        let came = self.says(&words)?;
        heard.push_str(&came.said);
        match Ended::of(&came.said) {
            Some(ended)
                if ended.ran > 0
                    && ended.ran + ended.ignored == tests.len()
                    && ended.red.iter().all(|red| tests.contains(red))
                    && ended.red.is_empty() == (came.code == Some(0)) =>
            {
                Ok(Failing {
                    red: ended.red,
                    late: BTreeSet::new(),
                })
            }
            _ if came.is_late => Ok(Failing::of_late(tests, &came.said)),
            _ => Err(self.unfinished(&came)),
        }
    }

    fn unfinished(&self, came: &Heard) -> SuiteError {
        let said = &came.said;
        let from = said.floor_char_boundary(said.len().saturating_sub(Start::TAIL));
        SuiteError::Unfinished {
            suite: self.suite.clone(),
            code: came.code,
            said: said[from..].trim().to_owned(),
        }
    }

    /// What comes of the program started with `words`. It leads a session, by which all that it started is found and ended
    /// with it, and it writes to files, which tell what it said up to its end, whoever still holds them open.
    fn says(&self, words: &[&str]) -> Result<Heard, SuiteError> {
        self.laid.is_whole()?;
        let own = tempfile::Builder::new().prefix("co-").tempdir_in(FILES);
        let own = own.map_err(suite_io(FILES.as_ref()))?;
        let at = own.path().canonicalize().map_err(suite_io(own.path()))?;
        let [home, files] = ["home", "files"].map(|name| at.join(name));
        for folder in [&home, &files] {
            fs::create_dir(folder).map_err(suite_io(folder))?;
        }
        let variables: [(&str, OsString); 5] = [
            ("HOME", home.into()),
            ("TMPDIR", files.into()),
            ("PATH", self.path.to_owned()),
            ("LANG", "en_US.UTF-8".into()),
            ("CO_TYPESCRIPT", self.outside.scripts.into()),
        ];
        let [stdout, stderr] = ["stdout", "stderr"].map(|name| at.join(name));
        let program = || self.program.display().to_string();
        let mut child = (self.outside.starts)(self.program)
            .args(words)
            .current_dir(self.laid.folder.join("code"))
            .env_clear()
            .envs(variables)
            .stdin(Stdio::null())
            .stdout(File::create(&stdout).map_err(suite_io(&stdout))?)
            .stderr(File::create(&stderr).map_err(suite_io(&stderr))?)
            .new_session()
            .start_alone()
            .map_err(|source| RunError::Spawn {
                program: program(),
                source,
            })?;
        let left = self.until.saturating_duration_since(Instant::now());
        let exited = Exited::watch(&child).within(left);
        // Before the wait: the session's number is the child's until then.
        Session::of(&child)
            .end(GONE)
            .map_err(suite_io(self.program))?;
        let status = child.wait().map_err(|source| RunError::Wait {
            program: program(),
            source,
        })?;
        let is_late = exited.is_err();
        // What a test program writes to its standard error is no result: it goes first.
        let mut said = String::new();
        for path in [&stderr, &stdout] {
            let mut heard = Vec::new();
            File::open(path)
                .and_then(|file| file.take(SAID).read_to_end(&mut heard))
                .map_err(suite_io(path))?;
            said.push_str(&String::from_utf8_lossy(&heard));
        }
        Ok(Heard {
            code: status.code().filter(|_| !is_late),
            said,
            is_late,
        })
    }
}

/// Of a path, the error that names it.
fn suite_io(path: &Path) -> impl FnOnce(io::Error) -> SuiteError + use<> {
    let path = path.to_owned();
    move |source| SuiteError::Io { path, source }
}
