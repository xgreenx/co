//! A version of which GitHub has no program: when this machine builds one, and its build in the company's queue.

use std::{
    cell::OnceCell,
    env,
    fmt,
    fs::{
        self,
        File,
    },
    io::{
        self,
        Write,
    },
    os::unix::process::CommandExt as _,
    path::{
        Path,
        PathBuf,
    },
    process::{
        self,
        Child,
        Command as Process,
        Stdio,
    },
    time::Duration,
};

use co_callers::{
    Compiler,
    LeftIn,
    MakeError,
    Results,
};
use co_core::{
    Env,
    IfThere as _,
    Refusal,
    Refuses,
    Replace as _,
    Repo,
    RunError,
    Sha,
    StartsAlone as _,
    System,
};
use co_github::{
    Checked,
    Commit,
    GitHub,
    Standing,
};
use co_run::{
    KeptBuild,
    What,
};
use co_sys::{
    FileLock,
    Process as Running,
    Session,
};
use co_watch::train::End;
use jiff::Timestamp;
use serde::{
    Deserialize,
    Serialize,
    de::DeserializeOwned,
};

use super::{
    fencetests,
    fetch::Version,
    here::{
        Built,
        Here,
    },
    next::Out,
    proofs::Proofs,
    version::{
        At as _,
        Halt,
        Stage,
        Tail,
        Way,
    },
};
use crate::{
    cmd::{
        daemon::compiler::Carried,
        msg::Print as _,
        run::Queue,
        toolchain::OwnToolchains,
    },
    git_in::GitIn,
    unwound::Unwound,
};

/// The folder of the builds, beside those of the versions: at one path cargo takes what the build before compiled.
const FOLDER: &str = "build";
/// The words by which the queue names a build.
const WORDS: [&str; 5] = ["co", "version", "next", "--by-itself", "--builds"];
/// Those by which it names a run of the tests that macOS alone runs.
const TESTS: [&str; 5] = ["co", "version", "next", "--by-itself", "--fence-tests"];
/// What a build holds until its end, in the folder of the versions, and what it says, beside it.
const LOCK: &str = "build.lock";
const LOG: &str = "build.log";
/// The builds that were put off since a version serves and since the last program or fault of the code: a [`PutOff`].
const MISSED: &str = "build-missed";
/// As many builds put off in a row are told, as with the calls of the daemon that miss a step.
const TOLD_AT: u32 = 2;
/// The commit that is built, from the turn of its build in the queue to its end.
const BUILDING: &str = "build-commit";
/// The build that failed at a commit whose checks went on: an [`Unproven`].
const UNPROVEN: &str = "build-unproven";
/// When a build ended last, which the daemon follows.
const BUILT: &str = "built";
/// How long the tests that are ended have to go: less than the queue gives a run that it takes out.
const GONE: Duration = Duration::from_secs(5);
/// The file in which a commit names its compiler.
pub(crate) const COMPILER: &str = "rust-toolchain.toml";

/// The builds in a row that gave no program, with nothing that says that the code was at fault.
#[derive(Serialize, Deserialize)]
struct PutOff {
    /// The version that main named meanwhile: another one ends the standstill, whoever built it.
    named: Sha,
    times: u32,
    /// What ended the last one, or the one that is told: other words would be told anew.
    why: String,
    /// Whether this program lacks the compiler: none of them began then.
    #[serde(default)]
    elsewhere: bool,
}

/// A build that failed by its code. It stops the way only where the checks of that code pass.
#[derive(Serialize, Deserialize)]
struct Unproven {
    commit: Sha,
    why: String,
}

/// A version that this machine builds.
pub struct Wanted {
    /// Its commit.
    pub commit: Commit,
    /// The repository that holds the commit.
    pub history: PathBuf,
    /// The folder below which it is built.
    pub folder: PathBuf,
}

/// What this machine does with a commit of ours in its turn in the queue.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Work {
    /// It builds the program.
    Build,
    /// It runs the tests that macOS alone runs.
    Tests,
}

impl Work {
    /// The words by which the queue names it.
    fn words(self) -> &'static [&'static str] {
        match self {
            Work::Build => &WORDS,
            Work::Tests => &TESTS,
        }
    }

    /// Its run at the commit of `wanted`. The queue starts no two runs of one clone at once, so a build takes a free place
    /// beside the tests.
    pub fn run(self, wanted: &Wanted) -> What {
        let clone = match self {
            Work::Build => &wanted.history,
            Work::Tests => &wanted.folder,
        };
        What::by_itself(
            (&wanted.commit.repo, clone, &wanted.commit.rev),
            self.words().iter().map(|word| (*word).to_owned()).collect(),
        )
    }
}

/// A process of this program that outlives the one that starts it.
pub(crate) struct Beside<'b> {
    /// The main checkout, in which it starts.
    pub(crate) main: &'b Path,
    /// The file that takes what it says.
    pub(crate) log: &'b Path,
}

impl Beside<'_> {
    /// Starts it with `words`, in a group of its own: whoever takes it out of the queue ends that group, and an update that
    /// it brings starts the daemon anew.
    pub(crate) fn start(&self, words: &[&str]) -> io::Result<Child> {
        if let Some(folder) = self.log.parent() {
            fs::create_dir_all(folder)?;
        }
        let says = File::create(self.log)?;
        Process::new(env::current_exe()?)
            .args(words)
            .current_dir(self.main)
            .process_group(0)
            .stdin(Stdio::null())
            .stdout(says.try_clone()?)
            .stderr(says)
            .start_alone()
    }
}

/// Builds the program of a version on this machine.
pub trait Builds {
    /// Has [`Way::builds_own`] go on in a process of its own, which outlives this one.
    fn start(&self) -> Result<(), Refusal>;

    /// The program of `wanted`. Once the build's turn has come, `newer` gives the version that takes its place, if one did
    /// since, and `wanted` is that one then.
    fn build(
        &self,
        wanted: &mut Wanted,
        newer: &dyn Fn(&Commit) -> Result<Option<Wanted>, Unbuilt>,
    ) -> Result<Built, Unbuilt>;

    /// Ends the build that goes on, for `why`.
    fn stop(&self, why: &str) -> Result<(), Refusal>;

    /// What came of the tests of `wanted` that macOS alone runs. `newer` as with [`Builds::build`]. They begin beside no
    /// build of a version, and one that has to wait for a place ends them.
    fn tests(
        &self,
        wanted: &mut Wanted,
        newer: &dyn Fn(&Commit) -> Result<Option<Wanted>, Unbuilt>,
    ) -> Result<Results, Unbuilt>;
}

/// Why no program came of a version.
#[derive(Debug, thiserror::Error)]
pub enum Unbuilt {
    /// Another compiler builds it than those that this program brings: GitHub's program of it is waited for.
    #[error(
        "this machine does not build it, and GitHub's program of it is waited for: {0}"
    )]
    Elsewhere(MakeError),
    /// Nothing says that its code is at fault: a later call builds it.
    #[error("{0}")]
    Later(Refusal),
    /// Its checks failed before its turn came, or a version came out meanwhile, and nothing else is to be built.
    #[error("nothing is to be built any more")]
    Dropped,
    /// A version is built first: the tests begin at a later call.
    #[error("the build of a version goes first")]
    GivesWay,
    /// It does not compile, takes more than a build may, or its program is not what it has to be.
    #[error("{0}")]
    Faulty(MakeError),
}

impl Refuses for Unbuilt {}

impl From<MakeError> for Unbuilt {
    fn from(error: MakeError) -> Unbuilt {
        match error {
            MakeError::OtherCompiler { .. } => Unbuilt::Elsewhere(error),
            MakeError::NoCompiler(_)
            | MakeError::NoProgram(_)
            | MakeError::TooLarge { .. }
            | MakeError::NoSuite
            | MakeError::Refused(_)
            | MakeError::Run(
                RunError::Failed { code: Some(_), .. } | RunError::PastBound(_),
            )
            | MakeError::Unfetched(RunError::PastBound(_)) => Unbuilt::Faulty(error),
            // Without an exit code its time was over, or a signal ended it: a busy machine is enough for that.
            MakeError::Run(_)
            | MakeError::Unfetched(_)
            | MakeError::Fenced(_)
            | MakeError::Checkout(_)
            | MakeError::Folder(_)
            | MakeError::Io { .. } => Unbuilt::Later(error.into()),
        }
    }
}

impl From<Refusal> for Unbuilt {
    fn from(why: Refusal) -> Unbuilt {
        Unbuilt::Later(why)
    }
}

/// What builds a version in its turn in the company's queue, by a compiler of the update's own.
pub(crate) struct InQueue<'q, 'c, 'e> {
    pub(crate) queue: &'q Queue<'c, 'e>,
    pub(crate) toolchains: Option<OwnToolchains>,
    pub(crate) env: &'q Env,
    /// The main checkout, in which the process of a build starts.
    pub(crate) main: &'q Path,
    /// The folder of the versions.
    pub(crate) versions: PathBuf,
    /// The folder of the programs that read scripts.
    pub(crate) scripts: PathBuf,
}

impl InQueue<'_, '_, '_> {
    /// The compiler that `wanted` names; refused where this program does not bring it.
    fn compiler(&self, wanted: &Wanted) -> Result<Compiler, Unbuilt> {
        let named = format!("{}:{COMPILER}", wanted.commit.rev);
        let named = GitIn::of(&wanted.history, self.env).git(&["show", &named])?;
        Ok(Compiler::named_in(&named)?)
    }

    /// Does `work` by `does` at the commit of `wanted` once the turn has come, or at that of what `newer` gives then.
    fn at<T>(
        &self,
        work: Work,
        wanted: &mut Wanted,
        newer: &dyn Fn(&Commit) -> Result<Option<Wanted>, Unbuilt>,
        does: impl FnOnce(&Here<'_>, &Sha) -> Result<T, Unbuilt>,
    ) -> Result<T, Unbuilt> {
        let toolchains = self.toolchains.as_ref().ok_or_else(|| {
            Refusal::new("this program names no compiler of its own for this system")
        })?;
        // Before the turn: a commit that waits for GitHub's program is met again at each call.
        let mut compiler = self.compiler(wanted)?;
        let makes_room = || {
            if work == Work::Build
                && let Err(error) = self.ends_tests()
            {
                tracing::warn!(%error, "co version: the tests for macOS alone go on before a build");
            }
        };
        self.queue.in_turn(work.run(wanted), makes_room, || {
            if let Some(newer) = newer(&wanted.commit)? {
                *wanted = newer;
                compiler = self.compiler(wanted)?;
            }
            self.queue.room()?;
            let runner = System::default();
            let toolchain = toolchains.with(compiler).laid(&runner);
            let toolchain = toolchain.map_err(Refusal::of)?;
            let here = Here {
                history: &wanted.history,
                folder: &wanted.folder,
                compiler,
                toolchain: toolchain.root(),
                carried: Carried::OURS,
                serves: Some(env!("CO_COMMIT")).filter(|commit| !commit.is_empty()),
                runner: &runner,
            };
            does(&here, &wanted.commit.rev)
        })
    }

    /// Ends the tests that go on, with what they build. A call that begins them meanwhile finds the build in the queue.
    fn ends_tests(&self) -> Result<(), Refusal> {
        let why = "the build of a version waits for its place";
        self.queue.ends_own(Work::Tests.words(), why)?;
        Way::ends_left(&self.versions.join(fencetests::FOLDER))
    }

    /// Ends the test program that this process started, with all that came of it, and what the build in `folder` left.
    fn ends_started(folder: &Path) -> Result<(), Refusal> {
        let started = Session::below(Running(process::id().cast_signed()));
        let ended = started
            .and_then(|all| all.into_iter().try_for_each(|tests| tests.end(GONE)))
            .map_err(Refusal::of);
        // Also where a test goes on.
        Way::ends_left(folder).and(ended)
    }
}

impl Builds for InQueue<'_, '_, '_> {
    fn start(&self) -> Result<(), Refusal> {
        let log = self.versions.join(LOG);
        let beside = Beside {
            main: self.main,
            log: &log,
        };
        match beside.start(&WORDS[1..]) {
            Ok(_) => Ok(()),
            Err(e) => Err(Refusal::new(format!("{}: {e}", log.display()))),
        }
    }

    fn build(
        &self,
        wanted: &mut Wanted,
        newer: &dyn Fn(&Commit) -> Result<Option<Wanted>, Unbuilt>,
    ) -> Result<Built, Unbuilt> {
        self.at(Work::Build, wanted, newer, |here, commit| {
            here.build(commit).map_err(|error| match error.into() {
                // A compiler that finds no room fails as one that finds a fault does.
                Unbuilt::Faulty(error) => match self.queue.room() {
                    Ok(()) => Unbuilt::Faulty(error),
                    Err(full) => Unbuilt::Later(full),
                },
                other => other,
            })
        })
    }

    fn stop(&self, why: &str) -> Result<(), Refusal> {
        self.queue.ends_own(Work::Build.words(), why)
    }

    fn tests(
        &self,
        wanted: &mut Wanted,
        newer: &dyn Fn(&Commit) -> Result<Option<Wanted>, Unbuilt>,
    ) -> Result<Results, Unbuilt> {
        // At its turn: a build that is added later finds these tests in the queue.
        let newer = |than: &Commit| {
            let builds = self.queue.runs.added_by_co(Work::Build.words());
            match builds.map_err(Refusal::from)?.is_empty() {
                true => newer(than),
                false => Err(Unbuilt::GivesWay),
            }
        };
        let folder = self.versions.join(fencetests::FOLDER);
        self.at(Work::Tests, wanted, &newer, |here, commit| {
            // Whoever takes the run out of the queue tells its group alone to end, and the tests lead groups of their own.
            let unwound = Unwound::hold().map_err(Refusal::of)?;
            let taken_out = unwound.notify(move |signal| {
                if let Err(error) = InQueue::ends_started(&folder) {
                    tracing::warn!(%error, "co version: some of what the tests started goes on");
                }
                process::exit(128 + signal);
            });
            let results = here.tests(commit, &self.scripts);
            drop(taken_out);
            Ok(results?)
        })
    }
}

/// How the checks of a repository's main stand, which GitHub is asked at the first need, once.
pub(crate) struct OnMain<'c> {
    repo: &'c Repo,
    github: &'c dyn GitHub,
    read: OnceCell<Checked>,
}

impl OnMain<'_> {
    pub(crate) fn read(&self) -> Result<&Checked, Refusal> {
        if let Some(checked) = self.read.get() {
            return Ok(checked);
        }
        let checked =
            Commit::checked_on_main(self.repo, self.github).map_err(Refusal::of)?;
        Ok(self.read.get_or_init(|| checked))
    }
}

impl Way<'_> {
    /// What each build writes at its end, in the update's folder `builds`.
    pub(crate) fn built_file(builds: &Path) -> PathBuf {
        Proofs::folder_in(builds).join(BUILT)
    }

    /// Where the versions and their tests for macOS alone are compiled, in the update's folder `builds`.
    pub(crate) fn kept_builds(builds: &Path) -> [KeptBuild; 2] {
        let folder = Proofs::folder_in(builds);
        [(fencetests::FOLDER, fencetests::LOCK), (FOLDER, LOCK)].map(|(build, lock)| {
            KeptBuild {
                folder: folder.join(build),
                lock: folder.join(lock),
            }
        })
    }

    /// Whether the settings have this machine build versions.
    pub(crate) fn builds_here(&self) -> Result<bool, Refusal> {
        Ok(self.daemon()?.is_some_and(|next| next.here))
    }

    /// How the checks of `repo`'s main stand.
    pub(crate) fn checked<'c>(&'c self, repo: &'c Repo) -> OnMain<'c> {
        OnMain {
            repo,
            github: self.update.github,
            read: OnceCell::new(),
        }
    }

    /// How the checks of `commit` stand, which `checked` need not name any more.
    pub(crate) fn standing(
        &self,
        commit: &Commit,
        checked: &OnMain<'_>,
    ) -> Result<Standing, Refusal> {
        let standing = checked.read()?.standing(commit, self.update.github);
        standing.map_err(Refusal::of)
    }

    /// `commit`, which passed its checks.
    pub(crate) fn proven(&self, commit: Commit) -> Result<Wanted, Refusal> {
        commit.prove(self.update.github).map_err(Refusal::of)?;
        self.wanted(commit)
    }

    /// `commit` of main, whose checks may go on.
    fn wanted(&self, commit: Commit) -> Result<Wanted, Refusal> {
        Ok(Wanted {
            history: self.history(&commit)?,
            folder: self.folder().join(FOLDER),
            commit,
        })
    }

    /// The newest version after `than` whose checks passed; none where the settings have this machine build none.
    pub(crate) fn passed_since(&self, than: &Commit) -> Result<Option<Wanted>, Refusal> {
        let Some(tip) = self.tip(than)? else {
            return Ok(None);
        };
        let github = self.update.github;
        let later = github.merged(&than.repo, tip.as_str(), Some(&than.rev));
        let later = later.map_err(Refusal::of)?;
        if later.is_empty() || !self.builds_here()? {
            return Ok(None);
        }
        let checked = self.checked(&than.repo);
        let checked = checked.read()?;
        let mut later = later.into_iter().map(|landed| landed.commit);
        let newest = later.find(|rev| checked.of(rev) == Some(Standing::Passed));
        let newest = newest.map(|rev| Commit {
            repo: than.repo.clone(),
            rev,
        });
        newest.map(|commit| self.proven(commit)).transpose()
    }

    /// Has this machine build `next` beside this call, which holds the turn of the versions, and says so. Once
    /// [`TOLD_AT`] builds in a row were put off, each call stops with the same words until a build ends well, though another
    /// one begins: the daemon tells them once.
    pub(crate) fn has_built(
        &self,
        (named, next): (&Commit, &Out),
        out: &mut dyn Write,
    ) -> Result<End, Halt> {
        let lock = self.locks_build().at(Stage::Fetch)?;
        if lock.is_some() {
            drop(lock);
            self.builds.start().at(Stage::Fetch)?;
        }
        out.print(format_args!(
            "GitHub has no program of {}: this machine builds it\n",
            next.version
        ))?;
        let put_off = self.put_off(named).at(Stage::Fetch)?;
        if put_off.times < TOLD_AT {
            return Ok(End::Newest);
        }
        let told = match put_off {
            PutOff {
                elsewhere: true,
                why,
                ..
            } => why,
            PutOff { why, .. } => format!(
                "{TOLD_AT} builds in a row gave no program, and another goes on: {why}"
            ),
        };
        Err(told).at(Stage::Build)
    }

    /// The builds that were put off since main names `named` and since the last one that ended well.
    fn put_off(&self, named: &Commit) -> Result<PutOff, Refusal> {
        let none = PutOff {
            named: named.rev.clone(),
            times: 0,
            why: String::new(),
            elsewhere: false,
        };
        let kept = self.reads::<PutOff>(MISSED)?;
        Ok(kept.filter(|kept| kept.named == none.named).unwrap_or(none))
    }

    /// Counts a build that ended with `why`: anew where only one of it and the one before lacked a
    /// compiler.
    fn puts_off(&self, named: &Commit, why: &Unbuilt) -> Result<(), Refusal> {
        let mut put_off = self.put_off(named)?;
        let elsewhere = matches!(why, Unbuilt::Elsewhere(_));
        if put_off.elsewhere != elsewhere {
            put_off.times = 0;
            put_off.elsewhere = elsewhere;
        }
        if put_off.times < TOLD_AT {
            put_off.why = Tail(&why.to_string()).to_string();
        }
        put_off.times = put_off.times.saturating_add(1);
        let text = serde_json::to_string(&put_off).map_err(Refusal::of)?;
        self.writes(MISSED, &text)
    }

    /// Ends the build that goes on where the checks of its commit ended without passing.
    pub(crate) fn ends_failed(&self, checked: &OnMain<'_>) -> Result<(), Refusal> {
        let Some(building) = self.reads::<Sha>(BUILDING)? else {
            return Ok(());
        };
        let standing = checked.read()?.of(&building);
        let ended = matches!(standing, Some(Standing::Failed | Standing::Dropped));
        if !ended || self.locks_build()?.is_some() {
            return Ok(());
        }
        self.builds
            .stop(&format!("the checks of {building} did not pass"))?;
        // Another call may have begun the next one.
        let Some(_lock) = self.locks_build()? else {
            return Ok(());
        };
        self.forgets(BUILDING)?;
        Way::ends_left(&self.folder().join(FOLDER))
    }

    /// What a build holds, none while one goes on.
    pub(crate) fn locks_build(&self) -> Result<Option<FileLock>, Refusal> {
        self.locks_free(LOCK)
    }

    /// The lock `name` of the folder, none while another holds it.
    pub(crate) fn locks_free(&self, name: &str) -> Result<Option<FileLock>, Refusal> {
        let lock = self.folder().join(name);
        FileLock::try_open(&lock)
            .map_err(|e| Refusal::new(format!("{}: {e}", lock.display())))
    }

    /// The commit at which a build failed while its checks went on.
    pub(crate) fn unproven(&self) -> Result<Option<Sha>, Refusal> {
        let unproven = self.reads::<Unproven>(UNPROVEN)?;
        Ok(unproven.map(|unproven| unproven.commit))
    }

    /// Why the version whose build failed is to be left, once its checks passed. One whose checks failed is forgotten, for its
    /// build said nothing new.
    pub(crate) fn proven_faulty(
        &self,
        named: &Commit,
        checked: &OnMain<'_>,
    ) -> Result<Option<(Sha, String)>, Refusal> {
        let Some(Unproven { commit, why }) = self.reads(UNPROVEN)? else {
            return Ok(None);
        };
        let commit = Commit {
            repo: named.repo.clone(),
            rev: commit,
        };
        Ok(match self.standing(&commit, checked)? {
            Standing::Passed => Some((commit.rev, why)),
            Standing::UnderWay => None,
            Standing::Failed | Standing::Dropped => {
                self.forgets(UNPROVEN)?;
                None
            }
        })
    }

    /// Forgets the build that failed, once its version was left.
    pub(crate) fn forgets_unproven(&self) -> Result<(), Refusal> {
        self.forgets(UNPROVEN)
    }

    /// Builds the version that comes next and keeps its program, unless another build goes on. A program that is there, or
    /// a fault of the code, has the daemon look at once; what was put off waits for its next look, else a full disk would have
    /// one build follow the other.
    pub fn builds_own(&self, out: &mut dyn Write) -> Result<(), Refusal> {
        let Some(_lock) = self.locks_build()? else {
            return Ok(());
        };
        // Of a build that was cut.
        self.forgets(BUILDING)?;
        if let Err(error) = Way::ends_left(&self.folder().join(FOLDER)) {
            tracing::warn!(%error, "co version: which builds were cut is not known");
        }
        let Some((named, mut next)) = self.next_own()? else {
            return Ok(());
        };
        let built = self.built(&mut next);
        self.forgets(BUILDING)?;
        match built {
            Ok(()) => out.print(format_args!("built {}\n", next.version))?,
            Err(why) => {
                out.print(format_args!("{}: {why}\n", next.version))?;
                match why {
                    Unbuilt::Dropped | Unbuilt::GivesWay => return Ok(()),
                    // The run's output in the queue holds all of it.
                    Unbuilt::Elsewhere(_) | Unbuilt::Later(_) => {
                        return self.puts_off(&named, &why);
                    }
                    Unbuilt::Faulty(why) => {
                        let why = Tail(&why.to_string()).to_string();
                        let unproven = Unproven {
                            commit: next.commit.rev.clone(),
                            why: format!("this machine does not build it: {why}"),
                        };
                        let text =
                            serde_json::to_string(&unproven).map_err(Refusal::of)?;
                        self.writes(UNPROVEN, &text)?;
                    }
                }
            }
        }
        self.forgets(MISSED)?;
        self.writes(BUILT, &Timestamp::now())
    }

    /// Ends what still runs in each fenced folder of `folder`, whose process was itself ended. None goes on there.
    fn ends_left(folder: &Path) -> Result<(), Refusal> {
        let unread = |e: io::Error| Refusal::new(format!("{}: {e}", folder.display()));
        let Some(fenced) = fs::read_dir(folder).if_there().map_err(unread)? else {
            return Ok(());
        };
        let mut left: Result<(), Refusal> = Ok(());
        for one in fenced {
            let one = one.and_then(|one| one.path().canonicalize());
            let ended = one.map_err(unread).and_then(|one| Ok(LeftIn(&one).end()?));
            left = match (left, ended) {
                (Err(before), Err(why)) => Err(before.and(why)),
                (before, ended) => before.and(ended),
            };
        }
        left
    }

    /// What the file `name` of the folder says; none where there is none.
    fn reads<T: DeserializeOwned>(&self, name: &str) -> Result<Option<T>, Refusal> {
        let file = self.folder().join(name);
        let unread = |e: io::Error| Refusal::new(format!("{}: {e}", file.display()));
        let text = fs::read(&file).if_there().map_err(unread)?;
        text.map(|text| serde_json::from_slice(&text).map_err(|e| unread(e.into())))
            .transpose()
    }

    /// Removes the file `name` of the folder, if it is there.
    fn forgets(&self, name: &str) -> Result<(), Refusal> {
        let file = self.folder().join(name);
        fs::remove_file(&file)
            .if_there()
            .map_err(|e| Refusal::new(format!("{}: {e}", file.display())))?;
        Ok(())
    }

    /// Builds the program of `next` and keeps it, or that of the one that comes next at its turn, which `next` is then.
    fn built(&self, next: &mut Out) -> Result<(), Unbuilt> {
        let mut wanted = self.wanted(next.commit.clone())?;
        let newer = |than: &Commit| {
            let (_, next) = self.next_own()?.ok_or(Unbuilt::Dropped)?;
            let text = serde_json::to_string(&next.commit.rev).map_err(Refusal::of)?;
            self.writes(BUILDING, &text)?;
            let other = (next.commit != *than).then(|| self.wanted(next.commit));
            Ok(other.transpose()?)
        };
        let built = self.builds.build(&mut wanted, &newer);
        let commit = wanted.commit;
        next.version = Version::of_main(&commit.rev);
        next.commit = commit;
        let proofs = self.proofs();
        Ok(proofs.versions().keep_built(&next.commit.rev, built?)?)
    }

    /// Writes `text` to the file `name` of the folder.
    pub(crate) fn writes(
        &self,
        name: &str,
        text: &dyn fmt::Display,
    ) -> Result<(), Refusal> {
        let file = self.folder().join(name);
        file.replace_with(text.to_string().as_bytes())
            .map_err(|e| Refusal::new(format!("{}: {e}", file.display())))
    }
}
