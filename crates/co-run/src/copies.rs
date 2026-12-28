//! The copies of a repository's files that its runs go over, each with a build output of its own: the runs of one place
//! of a lane build over each other's output, and a member's clone changes for none of them.

use std::{
    collections::BTreeMap,
    ffi::OsStr,
    fs::{
        self,
        OpenOptions,
    },
    io,
    num::NonZeroUsize,
    os::unix::fs::OpenOptionsExt as _,
    path::{
        Path,
        PathBuf,
    },
    process,
};

use co_core::{
    Command,
    CommandRunner,
    Env,
    IfThere as _,
    Refuses,
    Replace as _,
    Repo,
    RunError,
    Sha,
    SteadyGit,
};
use flate2::read::GzDecoder;
use serde::Deserialize;
use toml::{
    Table,
    Value,
    ser::Error as NotToml,
};

use crate::{
    builds::PastBuilds as _,
    cache::PORT,
    entry::What,
    room::{
        Output,
        Room,
        RoomError,
    },
    runs::Runs,
    tree::DEADLINE,
};

/// The folder of the copies, beside the queue's.
const FOLDER: &str = "copies";
/// How far a run steps back from the programs of the machine's user.
const NICE: u8 = 5;
/// The same for a run beside the first one of its lane.
const NICE_BESIDE: u8 = 15;
/// What cargo starts in the compiler's place: empty, it starts the compiler itself, whatever its settings name.
const WRAPPER: &str = "RUSTC_WRAPPER";
/// Where cargo keeps the packages that it fetched.
const CARGO: &str = "CARGO_HOME";
/// What the caller may have set for cargo that a copy's own settings say. A name of each kind stands with its `_`.
const CALLERS: &[&str] = &[
    "CARGO_TARGET_DIR",
    "CARGO_INCREMENTAL",
    "CARGO_BUILD_",
    "CARGO_PROFILE_",
];

/// How a run over a copy builds.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Building {
    /// How many jobs cargo starts at once, and how many tests one program runs; half as many beside the first run of a
    /// lane. Without it cargo's own number.
    jobs: Option<NonZeroUsize>,
    /// Variables the command gets.
    #[serde(default)]
    env: BTreeMap<String, String>,
    /// Settings of cargo, as its `config.toml` has them.
    #[serde(default)]
    cargo: Table,
    /// What the build output leaves of the disk.
    #[serde(default)]
    room: Room,
}

/// Why a copy does not hold the files of a run.
#[derive(Debug, thiserror::Error)]
pub enum CopyError {
    /// Git did not lay the files.
    #[error(transparent)]
    Git(#[from] RunError),
    /// A file or a folder of the copy.
    #[error("{path}: {source}", path = .path.display())]
    Io {
        /// Where.
        path: PathBuf,
        /// Why.
        source: io::Error,
    },
    /// The disk has no room for the run.
    #[error(transparent)]
    Room(#[from] RoomError),
    /// The settings for cargo are none.
    #[error("the settings of cargo in `[copies]`: {0}")]
    Cargo(#[from] NotToml),
}

impl CopyError {
    fn io(path: &Path) -> impl FnOnce(io::Error) -> CopyError {
        let path = path.to_owned();
        move |source| CopyError::Io { path, source }
    }
}

impl Refuses for CopyError {}

/// The copies of one repository's files, one for each place of a lane.
#[derive(Clone, Debug, PartialEq)]
pub struct Copies {
    folder: PathBuf,
    repo: Repo,
    building: Building,
    carried: Option<Carried>,
}

/// A program that the copy of a run of a commit gets.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Carried {
    /// The variable by which the run finds it.
    named: &'static str,
    /// Its bytes, packed by gzip.
    packed: &'static [u8],
}

/// The copy at one place of a lane. The run whose turn it is there has it for itself.
#[derive(Debug)]
pub(crate) struct Copy {
    /// Holds the files, cargo's settings above them, and the build output.
    place: PathBuf,
    files: PathBuf,
    jobs: Option<NonZeroUsize>,
    nice: u8,
    building: Building,
    carried: Option<Carried>,
    output: Output,
    /// The commit whose run has it for itself: no other run's files, git or build output are ever in it.
    commit: Option<Sha>,
}

impl Copies {
    /// Those of `repo` beside the queue `runs`.
    pub(crate) fn of(runs: &Runs, repo: &Repo, building: Building) -> Copies {
        Copies {
            folder: runs.folder().with_file_name(FOLDER),
            repo: repo.clone(),
            building,
            carried: None,
        }
    }

    /// The same, where a run of a commit gets the program `packed` by gzip in its emptied place, and finds it by the
    /// variable `named`: a test that needs one takes none that a member built.
    pub fn carrying(self, named: &'static str, packed: &'static [u8]) -> Copies {
        Copies {
            carried: Some(Carried { named, packed }),
            ..self
        }
    }

    /// The port of the compiler's cache that the settings name for its runs.
    pub(crate) fn cache_port(&self) -> Option<u16> {
        self.building.env.get(PORT)?.parse().ok()
    }

    /// The one for `what` at `place` of its lane.
    pub(crate) fn at(&self, what: &What, place: usize) -> Copy {
        let (lane, beside) = (what.lane, place > 1);
        let commit = what.commit.clone().filter(|_| what.of_commit);
        let mut name = lane.to_string();
        if beside {
            name = format!("{name}-{place}");
        }
        if commit.is_some() {
            name.push_str("-commit");
        }
        let folder = self.folder.join(name);
        let half = |jobs: NonZeroUsize| {
            NonZeroUsize::new(jobs.get() / 2).unwrap_or(NonZeroUsize::MIN)
        };
        let output = self.building.room.output(&folder, lane, beside);
        Copy {
            files: folder.join("files").join(self.repo.to_string()),
            output: match commit {
                Some(_) => output.for_one_run(),
                None => output,
            },
            place: folder,
            jobs: self
                .building
                .jobs
                .map(|jobs| if beside { half(jobs) } else { jobs }),
            nice: if beside { NICE_BESIDE } else { NICE },
            building: self.building.clone(),
            carried: self.carried.filter(|_| commit.is_some()),
            commit,
        }
    }
}

impl Carried {
    /// Lays it in `place`, where nothing lies, and gives its path.
    fn lay(self, place: &Path) -> Result<PathBuf, CopyError> {
        let path = place.join("carried");
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o755)
            .open(&path)
            .map_err(CopyError::io(&path))?;
        io::copy(&mut GzDecoder::new(self.packed), &mut file)
            .map_err(CopyError::io(&path))?;
        Ok(path)
    }
}

impl Copy {
    /// Lays the files of `what` and gives the command that runs `words` over them.
    pub(crate) fn command(
        &self,
        what: &What,
        tree: &Sha,
        words: &[String],
    ) -> Result<process::Command, CopyError> {
        self.output.make_room()?;
        match &self.commit {
            Some(commit) => self.bring(&what.clone, commit),
            None => self.lay(&what.clone, tree),
        }?;
        self.set_cargo()?;
        let mut command = process::Command::new("nice");
        command.arg("-n").arg(self.nice.to_string()).args(words);
        let env = Env::current().real().for_repo().with_programs();
        let env = env
            .0
            .into_iter()
            .filter(|(name, _)| !Copy::is_callers(name));
        command.env_clear().envs(env).envs(&self.building.env);
        if let Some(jobs) = self.jobs {
            command.env("RUST_TEST_THREADS", jobs.to_string());
        }
        if self.commit.is_some() {
            // The compiler's cache holds what other runs built, and cargo's folder the sources that they unpacked, which
            // cargo compiles without another look at their checksums.
            command
                .env(WRAPPER, "")
                .env(CARGO, self.place.join("cargo"));
        }
        if let Some(carried) = &self.carried {
            command.env(carried.named, carried.lay(&self.place)?);
        }
        command.current_dir(self.files.join(&what.folder));
        Ok(command)
    }

    /// Its build output.
    pub(crate) fn into_output(self) -> Output {
        self.output
    }

    fn is_callers(name: &OsStr) -> bool {
        name.to_str().is_some_and(|name| {
            let is = |callers: &&str| {
                name == *callers || callers.ends_with('_') && name.starts_with(callers)
            };
            CALLERS.iter().any(is)
        })
    }

    /// Makes the copy hold the files of `tree`, a tree of `clone`, and no other. A file that is the same stays as it is,
    /// so cargo builds again only what changed.
    fn lay(&self, clone: &Path, tree: &Sha) -> Result<(), CopyError> {
        // A clone that is gone by now, or has the tree no more, says nothing of the copy.
        Copy::git(
            clone,
            &["rev-parse", "-q", "--verify", &format!("{tree}^{{tree}}")],
        )?;
        let objects = Copy::git(
            clone,
            &[
                "rev-parse",
                "--path-format=absolute",
                "--git-path",
                "objects",
            ],
        )?;
        let Err(error) = self.fill(&objects, tree) else {
            return Ok(());
        };
        // A command may have broken the copy's git, and one that was killed leaves its lock there.
        tracing::warn!(%error, copy = %self.files.display(), "co_run::copies::Copy::lay: the copy is made anew");
        fs::remove_dir_all(&self.files)
            .if_there()
            .map_err(CopyError::io(&self.files))?;
        self.fill(&objects, tree)
    }

    /// The same, with git's folder of objects at `objects`.
    fn fill(&self, objects: &str, tree: &Sha) -> Result<(), CopyError> {
        let own = self.files.join(".git");
        // A command writes there too, and git's settings, its attributes or a link to another repository can name a
        // program. The index names none: it alone stays, by which the same files stay.
        let index = fs::read(own.join("index")).ok();
        self.begin()?;
        if let Some(index) = index {
            let kept = own.join("index");
            fs::write(&kept, index).map_err(CopyError::io(&kept))?;
        }
        // The objects stay the clone's: the copy reads them there, and none piles up here.
        let info = own.join("objects/info");
        fs::create_dir_all(&info).map_err(CopyError::io(&info))?;
        let borrowed = info.join("alternates");
        borrowed
            .replace_with(objects.as_bytes())
            .map_err(CopyError::io(&borrowed))?;
        self.hold(tree.as_str())
    }

    /// Makes the copy, an empty one, hold the files of `commit`. Git fetches it from `clone`, and so computes the id of each
    /// object from what it holds: one that lies there under the id of another comes under its own, and the commit lacks it.
    fn bring(&self, clone: &Path, commit: &Sha) -> Result<(), CopyError> {
        self.begin()?;
        let clone = clone.to_string_lossy();
        self.own_git(&[
            "fetch",
            "--quiet",
            "--no-tags",
            "--no-recurse-submodules",
            "--depth=1",
            &clone,
            commit.as_str(),
        ])?;
        self.hold(&format!("{commit}^{{tree}}"))
    }

    /// Gives the copy a new git, with nothing in it.
    fn begin(&self) -> Result<(), CopyError> {
        fs::create_dir_all(&self.files).map_err(CopyError::io(&self.files))?;
        let own = self.files.join(".git");
        match fs::symlink_metadata(&own)
            .if_there()
            .map_err(CopyError::io(&own))?
        {
            Some(at) if at.is_dir() => fs::remove_dir_all(&own),
            Some(_) => fs::remove_file(&own),
            None => Ok(()),
        }
        .map_err(CopyError::io(&own))?;
        Copy::git(&self.files, &["init", "-q", "-b", "main", "--template="])?;
        Ok(())
    }

    /// Lays the files of `tree`, which the copy's git reads, and no other, under a commit of its own.
    fn hold(&self, tree: &str) -> Result<(), CopyError> {
        let commit = self.own_git(&["commit-tree", "-m", "the files of a run", tree])?;
        let commit = commit.trim();
        self.own_git(&["clean", "-ffdxq"])?;
        // It writes a file again that a command changed, also where both trees hold the same one.
        self.own_git(&["read-tree", "--reset", "-u", commit])?;
        self.own_git(&["update-ref", "--no-deref", "HEAD", commit])?;
        Ok(())
    }

    /// What git prints of the copy. Its own repository is named: where a command spoilt that, git would take the one
    /// around the copy and write over its files.
    fn own_git(&self, args: &[&str]) -> Result<String, CopyError> {
        let git = format!("--git-dir={}", self.files.join(".git").display());
        let files = format!("--work-tree={}", self.files.display());
        Copy::git(
            &self.files,
            &[&[git.as_str(), files.as_str()], args].concat(),
        )
    }

    /// What `git <args>` prints in `folder`. No hook that a command left there runs.
    fn git(folder: &Path, args: &[&str]) -> Result<String, CopyError> {
        let own = ["-c", "user.name=co", "-c", "user.email=co@localhost"];
        let env = Env::current().real().for_repo();
        let done = SteadyGit::default()
            .run(
                &Command::git([&own, args].concat(), DEADLINE)
                    .cwd(folder)
                    .env(env),
            )?
            .checked()?;
        Ok(String::from_utf8_lossy(&done.stdout).into_owned())
    }

    /// Writes cargo's settings above the files, where it reads them beside those of the repository. As variables they
    /// would change the key under which a compiler's cache finds what another place built.
    fn set_cargo(&self) -> Result<(), CopyError> {
        let mut cargo = self.building.cargo.clone();
        let build = cargo
            .entry("build")
            .or_insert_with(|| Value::Table(Table::new()));
        if let Value::Table(build) = build {
            let target = self.output.folder().to_string_lossy().into_owned();
            build.insert("target-dir".to_owned(), Value::String(target));
            if let Some(jobs) = self.jobs {
                let jobs = i64::try_from(jobs.get()).unwrap_or(i64::MAX);
                build.insert("jobs".to_owned(), Value::Integer(jobs));
            }
        }
        let folder = self.place.join(".cargo");
        fs::create_dir_all(&folder).map_err(CopyError::io(&folder))?;
        let file = folder.join("config.toml");
        file.replace_with(toml::to_string(&cargo)?.as_bytes())
            .map_err(CopyError::io(&file))
    }
}
