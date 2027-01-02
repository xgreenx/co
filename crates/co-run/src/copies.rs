//! The copies of a repository's files that its runs go over, each with a build output of its own: the runs of one place
//! of a lane build over each other's output, and a member's clone changes for none of them.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    env::JoinPathsError,
    ffi::OsStr,
    fs::{
        self,
        OpenOptions,
    },
    io::{
        self,
        Write as _,
    },
    iter,
    num::NonZeroUsize,
    os::unix::fs::OpenOptionsExt as _,
    path::{
        Path,
        PathBuf,
    },
    process,
};

use base64::{
    Engine as _,
    prelude::BASE64_STANDARD,
};
use co_core::{
    Command,
    CommandRunner,
    Env,
    IfThere as _,
    NotBegun,
    Refuses,
    Replace as _,
    Repo,
    RunError,
    Sha,
    SteadyGit,
};
use flate2::read::GzDecoder;
use serde::Deserialize;
use sha2::{
    Digest as _,
    Sha256,
};
use toml::{
    Table,
    Value,
    ser::Error as NotToml,
};

use crate::{
    anew::Builds,
    away::{
        Made,
        Rows,
    },
    builds::{
        PastBuilds as _,
        VariableName as _,
    },
    cache::PORT,
    entry::What,
    folders::ProgramFolders,
    room::{
        Output,
        Room,
        RoomError,
    },
    runs::Runs,
    standing::{
        HOME,
        OfLine,
        PACKAGES,
        Standing,
    },
    tree::DEADLINE,
};

/// The folder of the copies, beside the queue's.
pub(crate) const FOLDER: &str = "copies";
/// How the name of the copy of a run of a commit ends.
pub(crate) const OF_COMMIT: &str = "-commit";
/// What cargo starts in the compiler's place: empty, it starts the compiler itself, whatever its settings name.
const WRAPPER: &str = "RUSTC_WRAPPER";
/// Where cargo keeps the packages that it fetched.
const CARGO: &str = "CARGO_HOME";
/// Where rustup keeps its toolchains.
const RUSTUP: &str = "RUSTUP_HOME";
/// Makes what a command needs, and starts it.
const MAKES: &str = include_str!("made.sh");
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
    pub(crate) room: Room,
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
    /// The folder of the commit's work does not begin.
    #[error("the folder of a run of a commit: {0}")]
    NotBegun(#[from] NotBegun),
    /// The settings for cargo are none.
    #[error("the settings of cargo in `[copies]`: {0}")]
    Cargo(#[from] NotToml),
    /// The folders of programs that a run of a commit looks in can't stand on PATH.
    #[error("the folders of programs of a run of a commit: {0}")]
    Path(#[from] JoinPathsError),
    /// None of those folders holds the program.
    #[error(
        "`{program}` is in no folder of programs that a run of a commit looks in: {path}"
    )]
    NoProgram {
        /// The program.
        program: String,
        /// The folders.
        path: String,
    },
}

impl CopyError {
    pub(crate) fn io(path: &Path) -> impl FnOnce(io::Error) -> CopyError {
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
    own: Option<Own>,
    rows: Option<Rows>,
}

/// What a run of a commit stands on in place of its caller's environment.
#[derive(Clone, Debug, PartialEq)]
struct Own {
    home: PathBuf,
    /// The folders where it looks for its programs, before those of macOS.
    programs: Vec<PathBuf>,
    /// Those where it does not look, each with why.
    left_out: Vec<LeftOut>,
}

impl Own {
    /// What the run gets of its caller's environment, with its own home and PATH.
    fn env(&self) -> Result<Env, JoinPathsError> {
        let env = Env::current().of_commit(&self.home, &self.programs)?;
        Ok(env.real())
    }
}

/// A folder of programs in which a run of a commit does not look.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum LeftOut {
    /// It is not there.
    #[error("{} is not there", .0.display())]
    Gone(PathBuf),
    /// A member's command could put another program there.
    #[error("{} is not kept whole by the lock", .0.display())]
    Open(PathBuf),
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
    building: Building,
    carried: Option<Carried>,
    output: Output,
    /// What a run of a commit stands on; none where a run takes its caller's environment.
    own: Option<Own>,
    /// What stands there before the command starts.
    made: Vec<Made>,
    /// The commit whose run has it for itself.
    commit: Option<Sha>,
    /// The folder of the work that the commit is of. Without one a run of a commit meets nothing that another run left.
    line: Option<OfLine>,
}

impl Copies {
    /// Those of `repo` beside the queue `runs`.
    pub(crate) fn of(runs: &Runs, repo: &Repo, building: Building) -> Copies {
        Copies {
            folder: runs.folder().with_file_name(FOLDER),
            repo: repo.clone(),
            building,
            carried: None,
            own: None,
            rows: None,
        }
    }

    /// The same, where `rows` say what is made from the files before a command starts. Such a run has a home folder of its
    /// own: what fetches packages reads its settings there, and starts programs that an earlier call left there.
    pub fn making(self, rows: Rows) -> Copies {
        Copies {
            rows: Some(rows),
            ..self
        }
    }

    /// The same for a run of a commit, which takes no variable of its caller that names a program or its settings: its home
    /// is `home`, and it looks for its programs in `programs` and the folders of macOS alone. Its log names those `left_out`.
    pub fn standing_alone(
        self,
        home: PathBuf,
        programs: Vec<PathBuf>,
        left_out: Vec<LeftOut>,
    ) -> Copies {
        Copies {
            own: Some(Own {
                home,
                programs,
                left_out,
            }),
            ..self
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
        let beside = place > 1;
        let commit = what.commit.clone().filter(|_| what.of_commit);
        let folder = self.folder.join(what.copy_name(place));
        let half = |jobs: NonZeroUsize| {
            NonZeroUsize::new(jobs.get() / 2).unwrap_or(NonZeroUsize::MIN)
        };
        let output = Output::of(&folder);
        let line = what.line.filter(|_| commit.is_some());
        Copy {
            files: folder.join("files").join(self.repo.to_string()),
            output: match (&commit, line) {
                (Some(_), None) => output.for_one_run(),
                _ => output,
            },
            line: line.map(|line| {
                Standing::of(&self.folder, &what.copy_name(place)).line(&self.repo, line)
            }),
            place: folder,
            jobs: self
                .building
                .jobs
                .map(|jobs| if beside { half(jobs) } else { jobs }),
            building: self.building.clone(),
            carried: self.carried.filter(|_| commit.is_some()),
            own: self.own.clone(),
            made: self.rows.as_ref().map_or_else(Vec::new, |rows| {
                let needed = iter::once(what.command.as_slice());
                rows.of(&self.repo).needed_by(needed).made
            }),
            commit,
        }
    }
}

impl What {
    /// The name of its copy at `place` of its lane.
    pub(crate) fn copy_name(&self, place: usize) -> String {
        let mut name = self.lane.to_string();
        if place > 1 {
            name = format!("{name}-{place}");
        }
        if self.of_commit {
            name.push_str(OF_COMMIT);
        }
        name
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
    /// Lays the files of `what` and gives the command that runs `words` over them, by the words `before` them.
    pub(crate) fn command(
        &self,
        what: &What,
        tree: &Sha,
        (before, words): (&[String], &[String]),
        folders: &ProgramFolders,
    ) -> Result<process::Command, CopyError> {
        let env = self.env(folders)?;
        if let (Some(_), Some(program)) = (&self.own, what.command.first())
            && !program.contains('/')
            && env.which_real(program, &self.place).is_none()
        {
            let path = env.0.get(OsStr::new("PATH")).cloned().unwrap_or_default();
            return Err(CopyError::NoProgram {
                program: program.clone(),
                path: path.to_string_lossy().into_owned(),
            });
        }
        self.has_room()?;
        if let Some(line) = &self.line {
            writeln!(io::stdout(), "{}", line.begin()?)
                .map_err(CopyError::io(&self.place))?;
        } else if self.commit.is_some() {
            // A run that was cut off left a kept folder there.
            let copies = self.place.parent().unwrap_or(&self.place);
            let name = self.place.file_name().unwrap_or_default().to_string_lossy();
            Standing::of(copies, &name)
                .leave()
                .map_err(CopyError::io(&self.place))?;
        }
        self.output.begin()?;
        match &self.commit {
            Some(commit) => self.bring(&what.clone, commit),
            None => self.lay(&what.clone, tree),
        }?;
        self.set_cargo()?;
        let mut command = self.starts(before, words);
        let var = |name: &str| env.0.get(OsStr::new(name)).map(PathBuf::from);
        let rustup = var(RUSTUP).or_else(|| var("HOME").map(|home| home.join(".rustup")));
        let env = env
            .0
            .into_iter()
            .filter(|(name, _)| !name.is_among(CALLERS));
        command.env_clear().envs(env).envs(&self.building.env);
        if let Some(jobs) = self.jobs {
            command.env("RUST_TEST_THREADS", jobs.to_string());
        }
        if self.commit.is_some() {
            // The compiler's cache holds what other runs built, and cargo's folder the sources that they unpacked, which
            // cargo compiles without another look at their checksums.
            command
                .env(WRAPPER, "")
                .env(CARGO, self.place.join(PACKAGES));
            // Its name is short: the path of a socket below it has room for about 100 characters.
            let temporary = self.place.join("t");
            fs::create_dir(&temporary).map_err(CopyError::io(&temporary))?;
            command.env("TMPDIR", temporary);
        }
        if !self.made.is_empty() {
            let own = self.place.join(HOME);
            fs::create_dir_all(&own).map_err(CopyError::io(&own))?;
            command.env("HOME", own);
            if let Some(rustup) = rustup {
                command.env(RUSTUP, rustup);
            }
        }
        if let Some(carried) = &self.carried {
            command.env(carried.named, carried.lay(&self.place)?);
        }
        command.current_dir(self.files.join(&what.folder));
        Ok(command)
    }

    /// What starts `words`, behind all that is made from the files that lie there, and all of it by the words `before`. What has
    /// none of its files is not made.
    fn starts(&self, before: &[String], words: &[String]) -> process::Command {
        let due = self.made.iter().filter(|made| {
            let mut from = made.from.iter();
            from.any(|from| self.files.join(from).exists())
        });
        let due: Vec<&OsStr> = due.map(|made| made.run.as_ref()).collect();
        let mut all: Vec<&OsStr> = before.iter().map(AsRef::as_ref).collect();
        if !due.is_empty() {
            all.extend(["/bin/bash", "-c", MAKES, "made"].map(OsStr::new));
            all.push(self.files.as_os_str());
            all.extend(due);
            all.push(OsStr::new("--"));
        }
        all.extend(words.iter().map(OsStr::new));
        let mut command = process::Command::new(all[0]);
        command.args(&all[1..]);
        command
    }

    /// What a run over it gets of its caller's environment, with the PATH where it finds its programs.
    fn env(&self, folders: &ProgramFolders) -> Result<Env, JoinPathsError> {
        let env = Env::current();
        Ok(match &self.own {
            Some(own) => own.env()?,
            None => env.for_repo().real().with_programs(folders),
        })
    }

    /// Where a run of a commit looks for its programs, and the names of its caller's variables that it does not get; none
    /// for another run.
    pub(crate) fn told(&self, command: &process::Command) -> Option<String> {
        let own = self.own.as_ref()?;
        let set: BTreeMap<_, _> = command.get_envs().collect();
        let path = set.get(OsStr::new("PATH")).copied().flatten();
        let left: Vec<String> = Env::current()
            .0
            .keys()
            .filter(|name| !set.contains_key(name.as_os_str()))
            .map(|name| name.to_string_lossy().into_owned())
            .collect();
        let left_out: String = own
            .left_out
            .iter()
            .map(|folder| {
                format!("it looks for none in a folder of `program_folders`: {folder}\n")
            })
            .collect();
        Some(format!(
            "it looks for its programs in {}\n{left_out}it does not get these variables of its caller: {}",
            path.unwrap_or_default().to_string_lossy(),
            left.join(", ")
        ))
    }

    /// Refused where the disk is short of what a run needs. What other runs compiled stays all the same.
    fn has_room(&self) -> Result<(), CopyError> {
        let copies = self.place.parent().unwrap_or(&self.place);
        fs::create_dir_all(copies).map_err(CopyError::io(copies))?;
        Ok(self.building.room.has(copies)?)
    }

    /// All that decides which packages of others the command of `words` compiles in `folder` there: the lock file, the
    /// manifests and cargo's settings, as git has them, the folder, which picks the workspace, the `toolchain` that was named
    /// and the settings of the queue. None where the command builds into a folder that it names.
    pub(crate) fn names_build(
        &self,
        (folder, words): (&Path, &[String]),
        toolchain: Option<&str>,
    ) -> Result<Option<String>, CopyError> {
        let deciding = Builds::deciding(words);
        if Builds::names_output(&deciding) {
            return Ok(None);
        }
        let files = [
            "*Cargo.toml",
            "*Cargo.lock",
            "*rust-toolchain*",
            "*.cargo/config*",
        ];
        let files = self.own_git(&[&["ls-files", "-s", "--"], &files[..]].concat())?;
        let mut all = Sha256::new();
        for part in [
            files,
            folder.to_string_lossy().into_owned(),
            deciding.join("\0"),
            toolchain.unwrap_or_default().to_owned(),
            toml::to_string(&self.building.cargo)?,
            format!("{:?} {:?}", self.building.env, self.jobs),
        ] {
            all.update(part);
            all.update([0]);
        }
        Ok(Some(BASE64_STANDARD.encode(all.finalize())))
    }

    /// The packages of others that the build `named` compiled again, as its log at `log` says.
    pub(crate) fn compiled_anew(
        &self,
        named: &str,
        log: &Path,
    ) -> Result<BTreeSet<String>, CopyError> {
        let target = self.output.folder();
        if !target.is_dir() {
            return Ok(BTreeSet::new());
        }
        Builds::over(&target).compiled_anew(named, log)
    }

    /// Leaves it once nothing of the run goes on: what the next run may find stays.
    pub(crate) fn leave(&self) {
        let left = match &self.line {
            Some(line) => line.end(),
            None => self.output.end().map_err(CopyError::from),
        };
        if let Err(error) = left {
            tracing::warn!(%error, "co run: what a run left stays where it ran");
        }
    }

    /// Makes the copy hold the files of `tree`, a tree of `clone`, and no other. A file that is the same stays as it is,
    /// so cargo builds again only what changed.
    fn lay(&self, clone: &Path, tree: &Sha) -> Result<(), CopyError> {
        // A clone that is gone by now, or has the tree no more, says nothing of the copy.
        self.git(
            clone,
            &["rev-parse", "-q", "--verify", &format!("{tree}^{{tree}}")],
        )?;
        let objects = self.git(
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

    /// Makes the copy hold the files of `commit`, and no other. Git fetches it from `clone`, and so computes the id of each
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
        // A file of the run before that is the same keeps its time, by which cargo knows it. Git reads what each holds: the
        // new index says nothing of any.
        self.own_git(&["read-tree", commit.as_str()])?;
        self.own_git(&["update-index", "-q", "--refresh"])?;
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
        self.git(&self.files, &["init", "-q", "-b", "main", "--template="])?;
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
        self.git(
            &self.files,
            &[&[git.as_str(), files.as_str()], args].concat(),
        )
    }

    /// What `git <args>` prints in `folder`. No hook that a command left there runs. The one of a run of a commit reads no
    /// settings of a user.
    fn git(&self, folder: &Path, args: &[&str]) -> Result<String, CopyError> {
        let own = ["-c", "user.name=co", "-c", "user.email=co@localhost"];
        let env = match &self.own {
            Some(own) => own.env()?.own_git(),
            None => Env::current().real().for_repo(),
        };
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
