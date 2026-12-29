//! A version of which GitHub has no program: when this machine builds one, and its build in the company's queue.

use std::{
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
        Child,
        Command as Process,
        Stdio,
    },
};

use co_callers::{
    Compiler,
    LeftIn,
    MakeError,
    Results,
    Tested,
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
};
use co_run::What;
use co_sys::FileLock;
use co_watch::train::End;
use jiff::Timestamp;
use serde::{
    Deserialize,
    Serialize,
};

use super::{
    fetch::Version,
    here::{
        Built,
        Here,
    },
    next::Out,
    proofs::Proofs,
    stepsback::StepsBack,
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
};

/// The folder of the builds in that of the version.
const FOLDER: &str = "build";
/// The words by which the queue names a build.
const WORDS: [&str; 5] = ["co", "version", "next", "--by-itself", "--builds"];
/// Those by which it names a run of the tests that start a fence.
const FENCE_TESTS: [&str; 5] = ["co", "version", "next", "--by-itself", "--fence-tests"];
/// Those by which it names a run of the whole suite.
const WHOLE_SUITE: [&str; 5] = ["co", "version", "next", "--by-itself", "--whole-suite"];
/// What a build holds until its end, in the folder of the versions, and what it says, beside it.
const LOCK: &str = "build.lock";
const LOG: &str = "build.log";
/// The builds that were put off since a version serves and since the last program or fault of the code: a [`PutOff`].
const MISSED: &str = "build-missed";
/// As many builds put off in a row are told, as with the calls of the daemon that miss a step.
const TOLD_AT: u32 = 2;
/// How far main was when the next build could begin first: a [`Reached`].
const REACHED: &str = "build-reached";
/// When a build ended last, which the daemon follows.
const BUILT: &str = "built";
/// The file in which a commit names its compiler.
const COMPILER: &str = "rust-toolchain.toml";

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

/// The newest commit of main when a build could begin first. One waits for the checks of the commits up to it, and for no
/// later one's, which would put it off for as long as main moves on.
#[derive(Serialize, Deserialize)]
struct Reached {
    /// The version that main named then.
    named: Sha,
    tip: Sha,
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
    /// It runs these tests.
    Tests(Tested),
}

impl Work {
    /// The words by which the queue names it.
    fn words(self) -> &'static [&'static str] {
        match self {
            Work::Build => &WORDS,
            Work::Tests(Tested::Fenced) => &FENCE_TESTS,
            Work::Tests(Tested::All) => &WHOLE_SUITE,
        }
    }

    /// Its run at the commit of `wanted`. The queue starts no two runs of one clone at once: a build and the whole suite take
    /// the memory of the machine in turn, and the tests that start a fence, which a version waits for as it does for its
    /// build, go beside either.
    pub fn run(self, wanted: &Wanted) -> What {
        let clone = match self {
            Work::Build | Work::Tests(Tested::All) => &wanted.history,
            Work::Tests(Tested::Fenced) => &wanted.folder,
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
        newer: &dyn Fn(&Commit) -> Result<Option<Wanted>, Refusal>,
    ) -> Result<Built, Unbuilt>;

    /// What came of the tests of `wanted` that `tested` names. `newer` as with [`Builds::build`].
    fn tests(
        &self,
        tested: Tested,
        wanted: &mut Wanted,
        newer: &dyn Fn(&Commit) -> Result<Option<Wanted>, Refusal>,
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
        newer: &dyn Fn(&Commit) -> Result<Option<Wanted>, Refusal>,
        does: impl FnOnce(&Here<'_>, &Sha) -> Result<T, Unbuilt>,
    ) -> Result<T, Unbuilt> {
        let toolchains = self.toolchains.as_ref().ok_or_else(|| {
            Refusal::new("this program names no compiler of its own for this system")
        })?;
        // Before the turn: a commit that waits for GitHub's program is met again at each call.
        let mut compiler = self.compiler(wanted)?;
        self.queue.in_turn(work.run(wanted), || {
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
                runner: StepsBack::of(&runner),
            };
            does(&here, &wanted.commit.rev)
        })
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
        newer: &dyn Fn(&Commit) -> Result<Option<Wanted>, Refusal>,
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

    fn tests(
        &self,
        tested: Tested,
        wanted: &mut Wanted,
        newer: &dyn Fn(&Commit) -> Result<Option<Wanted>, Refusal>,
    ) -> Result<Results, Unbuilt> {
        self.at(Work::Tests(tested), wanted, newer, |here, commit| {
            Ok(here.tests(commit, tested, &self.scripts)?)
        })
    }
}

impl Way<'_> {
    /// What each build writes at its end, in the update's folder `builds`.
    pub(crate) fn built_file(builds: &Path) -> PathBuf {
        Proofs::folder_in(builds).join(BUILT)
    }

    /// The newest of `later`, the commits of `repo`'s main after a version, newest first, that this machine builds: its
    /// checks passed. None where the settings have it build none.
    fn own(&self, repo: &Repo, later: Vec<Sha>) -> Result<Option<Sha>, Refusal> {
        let checked = self.checked(repo, &later)?;
        Ok(later.into_iter().find(|rev| checked.passed.contains(rev)))
    }

    /// The one that a build of the version after `named` takes, by the same words; none too while the checks of a newer one
    /// go on that was there when it could begin first.
    pub(crate) fn own_next(
        &self,
        named: &Commit,
        later: Vec<Sha>,
    ) -> Result<Option<Sha>, Refusal> {
        let checked = self.checked(&named.repo, &later)?;
        let newest = later.iter().position(|rev| checked.passed.contains(rev));
        let (Some(newest), Some(tip)) = (newest, later.first()) else {
            return Ok(None);
        };
        let reached = self.reached(named, tip)?;
        let mut newer = later[..newest].iter().skip_while(|rev| **rev != reached);
        if newer.any(|rev| checked.under_way.contains(rev)) {
            return Ok(None);
        }
        Ok(later.into_iter().nth(newest))
    }

    /// How the checks of `later` stand; nothing of them where the settings have this machine build none.
    fn checked(&self, repo: &Repo, later: &[Sha]) -> Result<Checked, Refusal> {
        if later.is_empty() || !self.daemon()?.is_some_and(|next| next.here) {
            return Ok(Checked::default());
        }
        Commit::checked_on_main(repo, self.update.github).map_err(Refusal::of)
    }

    /// The newest commit of main when a build after `named` could begin first: `tip` where that is now.
    fn reached(&self, named: &Commit, tip: &Sha) -> Result<Sha, Refusal> {
        let file = self.folder().join(REACHED);
        let unread = |e: io::Error| Refusal::new(format!("{}: {e}", file.display()));
        if let Some(text) = fs::read(&file).if_there().map_err(unread)? {
            let kept: Reached =
                serde_json::from_slice(&text).map_err(|e| unread(e.into()))?;
            if kept.named == named.rev {
                return Ok(kept.tip);
            }
        }
        let now = Reached {
            named: named.rev.clone(),
            tip: tip.clone(),
        };
        let text = serde_json::to_string(&now).map_err(Refusal::of)?;
        self.writes(REACHED, &text)?;
        Ok(now.tip)
    }

    pub(crate) fn wanted(&self, commit: Commit) -> Result<Wanted, Refusal> {
        commit.prove(self.update.github).map_err(Refusal::of)?;
        Ok(Wanted {
            history: self.history(&commit)?,
            folder: self.proofs().own(&commit).join(FOLDER),
            commit,
        })
    }

    /// The newest version after `than` that this machine builds.
    pub(crate) fn passed_since(&self, than: &Commit) -> Result<Option<Wanted>, Refusal> {
        let Some(tip) = self.tip(than)? else {
            return Ok(None);
        };
        let github = self.update.github;
        let later = github.merged(&than.repo, tip.as_str(), Some(&than.rev));
        let later = later.map_err(Refusal::of)?;
        let later = later.into_iter().map(|landed| landed.commit).collect();
        let newest = self.own(&than.repo, later)?.map(|rev| Commit {
            repo: than.repo.clone(),
            rev,
        });
        newest.map(|commit| self.wanted(commit)).transpose()
    }

    /// Has this machine build `next` beside this call, which holds the turn of the versions, and says so. Once
    /// [`TOLD_AT`] builds in a row were put off, each call stops with the same words until a build ends well, though another
    /// one begins: the daemon tells them once.
    pub(crate) fn has_built(
        &self,
        (named, next): (&Commit, &Out),
        out: &mut dyn Write,
    ) -> Result<End, Halt> {
        let lock = FileLock::try_open(&self.folder().join(LOCK)).at(Stage::Fetch)?;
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
        let file = self.folder().join(MISSED);
        let unread = |e: io::Error| Refusal::new(format!("{}: {e}", file.display()));
        let Some(text) = fs::read(&file).if_there().map_err(unread)? else {
            return Ok(none);
        };
        let kept: PutOff = serde_json::from_slice(&text).map_err(|e| unread(e.into()))?;
        Ok(if kept.named == none.named { kept } else { none })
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

    /// Builds the version that comes next and keeps its program, unless another build goes on. A program that is there, or
    /// a fault of the code, has the daemon look at once; what was put off waits for its next look, else a full disk would have
    /// one build follow the other.
    pub fn builds_own(&self, out: &mut dyn Write) -> Result<(), Refusal> {
        let lock = self.folder().join(LOCK);
        let unlocked = |e| Refusal::new(format!("{}: {e}", lock.display()));
        let Some(_lock) = FileLock::try_open(&lock).map_err(unlocked)? else {
            return Ok(());
        };
        if let Err(error) = self.ends_left() {
            tracing::warn!(%error, "co version: which builds were cut is not known");
        }
        let Some((named, mut next)) = self.next_own()? else {
            return Ok(());
        };
        let built = self.built(&mut next);
        // Another build begins at a moment of its own.
        self.forgets(REACHED)?;
        match built {
            Ok(()) => out.print(format_args!("built {}\n", next.version))?,
            Err(why) => {
                out.print(format_args!("{}: {why}\n", next.version))?;
                match why {
                    // The run's output in the queue holds all of it.
                    Unbuilt::Elsewhere(_) | Unbuilt::Later(_) => {
                        return self.puts_off(&named, &why);
                    }
                    Unbuilt::Faulty(why) => {
                        let why = Tail(&why.to_string()).to_string();
                        let why = format!("this machine does not build it: {why}");
                        self.leaves_own(&next.commit.rev, why)?;
                    }
                }
            }
        }
        self.forgets(MISSED)?;
        self.writes(BUILT, &Timestamp::now())
    }

    /// Ends what still runs of a build whose process was itself ended, of whatever version, and removes its files: a build that
    /// comes to its end does so itself. One that stays keeps no other. The caller holds [`LOCK`], so none goes on.
    fn ends_left(&self) -> Result<(), Refusal> {
        let proofs = self.proofs();
        for rev in proofs.versions().commits()? {
            let folder = proofs.versions().folder(&rev).join(FOLDER);
            if let Err(error) = Self::ends_in(&folder) {
                tracing::warn!(%error, folder = %folder.display(), "co version: what a build that was cut left goes on or stays");
            }
        }
        Ok(())
    }

    /// Ends what runs in each fenced folder of the build in `folder`, and removes it once nothing does: a program that
    /// runs on is found by its folder.
    fn ends_in(folder: &Path) -> Result<(), Refusal> {
        let stays = |e: io::Error| Refusal::new(format!("{}: {e}", folder.display()));
        let Some(fenced) = fs::read_dir(folder).if_there().map_err(stays)? else {
            return Ok(());
        };
        let mut left: Result<(), Refusal> = Ok(());
        for one in fenced {
            let one = one.and_then(|one| one.path().canonicalize());
            let ended = one.map_err(stays).and_then(|one| Ok(LeftIn(&one).end()?));
            left = match (left, ended) {
                (Err(before), Err(why)) => Err(before.and(why)),
                (before, ended) => before.and(ended),
            };
        }
        left?;
        fs::remove_dir_all(folder).map_err(stays)
    }

    /// Removes the file `name` of the folder, if it is there.
    fn forgets(&self, name: &str) -> Result<(), Refusal> {
        let file = self.folder().join(name);
        fs::remove_file(&file)
            .if_there()
            .map_err(|e| Refusal::new(format!("{}: {e}", file.display())))?;
        Ok(())
    }

    /// Builds the program of `next` and keeps it, or that of a newer one, which `next` is then.
    fn built(&self, next: &mut Out) -> Result<(), Unbuilt> {
        let mut wanted = self.wanted(next.commit.clone())?;
        let newer = |than: &Commit| self.passed_since(than);
        let built = self.builds.build(&mut wanted, &newer);
        let Wanted { commit, folder, .. } = wanted;
        if let Err(error) = fs::remove_dir_all(&folder).if_there() {
            tracing::warn!(folder = %folder.display(), %error, "co version: the files of a build stay");
        }
        next.version = Version::of_main(&commit.rev);
        next.commit = commit;
        let proofs = self.proofs();
        Ok(proofs.versions().keep_built(&next.commit.rev, built?)?)
    }

    /// Writes `text` to the file `name` of the folder.
    fn writes(&self, name: &str, text: &dyn fmt::Display) -> Result<(), Refusal> {
        let file = self.folder().join(name);
        file.replace_with(text.to_string().as_bytes())
            .map_err(|e| Refusal::new(format!("{}: {e}", file.display())))
    }
}
