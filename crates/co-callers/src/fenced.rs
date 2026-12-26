//! Cargo and rust-analyzer in a fence: programs of this machine's toolchains alone, whatever a project says of them.

use crate::{
    Files,
    compiled::Uncompiled,
    fence::{
        Bounds,
        Fence,
        FenceError,
        May,
        Runs,
    },
};
use co_core::{
    Command,
    CommandRunner,
    Done,
    Env,
    RunError,
};
use co_sys::PlainFile as _;
use serde::Deserialize;
use std::{
    fs,
    io::{
        self,
        Read as _,
    },
    path::{
        Path,
        PathBuf,
    },
    time::{
        Duration,
        Instant,
    },
};

/// How long rustc may take to say where it lies.
const ASK: Duration = Duration::from_secs(60);
/// The program that reads Rust as text.
pub(crate) const ANALYSER: &str = "rust-analyzer";

/// Why cargo does not start in a fence.
#[derive(Debug, thiserror::Error)]
pub(crate) enum FencedError {
    /// The machine's compiler gave no answer.
    #[error(transparent)]
    Run(#[from] RunError),
    /// There is no fence.
    #[error(transparent)]
    Fence(#[from] FenceError),
    /// A file or folder did not read, write or go.
    #[error("{}: {source}", path.display())]
    Io {
        /// Which.
        path: PathBuf,
        /// Why.
        source: io::Error,
    },
}

/// One toolchain of this machine, by its folder without links.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Toolchain(PathBuf);

impl Toolchain {
    /// The one that is installed for the version `named`; the machine's default where none is, or none is named. It is
    /// asked for in `folder`, which holds nothing of the project's.
    fn of(
        named: Option<&Channel>,
        folder: &Path,
        runner: &dyn CommandRunner,
    ) -> Result<Toolchain, RunError> {
        let named =
            named.and_then(|named| Toolchain::asked(Some(named), folder, runner).ok());
        match named.filter(|found| found.program("cargo").is_file()) {
            Some(found) => Ok(found),
            None => Toolchain::asked(None, folder, runner),
        }
    }

    fn asked(
        named: Option<&Channel>,
        folder: &Path,
        runner: &dyn CommandRunner,
    ) -> Result<Toolchain, RunError> {
        let mut env = Env::current();
        // Rustup would fetch a toolchain that is not there.
        env.0.insert("RUSTUP_AUTO_INSTALL".into(), "0".into());
        if let Some(Channel(named)) = named {
            env.0.insert("RUSTUP_TOOLCHAIN".into(), named.into());
        }
        let words = ["rustc", "--print", "sysroot"].map(str::to_owned);
        let asked = Command::new(words, ASK).cwd(folder).env(env);
        let told = runner.run(&asked)?.checked()?.stdout;
        let folder = PathBuf::from(String::from_utf8_lossy(&told).trim());
        Ok(Toolchain(folder.canonicalize().unwrap_or(folder)))
    }

    fn programs(&self) -> PathBuf {
        self.0.join("bin")
    }

    fn program(&self, name: &str) -> PathBuf {
        self.programs().join(name)
    }

    /// The toolchain whose rust-analyzer reads the code: this one, else the last by name of those beside it that have one.
    fn with_analyser(&self) -> Option<Toolchain> {
        let has = |one: &Toolchain| one.program(ANALYSER).is_file();
        if has(self) {
            return Some(self.clone());
        }
        let beside = fs::read_dir(self.0.parent()?).ok()?.flatten();
        let beside = beside.map(|entry| Toolchain(entry.path()));
        beside.filter(has).max_by(|one, other| one.0.cmp(&other.0))
    }
}

/// What cargo or rust-analyzer does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    /// Gets the packages from other machines. No program but the toolchain's starts.
    Fetch,
    /// Compiles, and so runs what the project says, without a network.
    Compile,
    /// Reads the code as text. No program but the toolchains' starts, and there is no network.
    Read,
}

impl Step {
    /// What is said of one that failed, in the form in which cargo tells an error. The project's own code writes what cargo
    /// says, so none of that is told.
    fn failed(self) -> &'static str {
        match self {
            Step::Fetch => {
                "error: a package of it is not to be had: only what everybody may fetch by https is"
            }
            Step::Compile => "error: the code does not compile here, without a network",
            Step::Read => "error: rust-analyzer does not read the code",
        }
    }
}

/// The build that a fence goes around.
pub(crate) struct Fencing<'b> {
    /// Its own folder.
    pub(crate) folder: &'b Path,
    /// The checkout, and the workspace's folder there.
    pub(crate) at: &'b Files<'b>,
    /// The workspace, and whether the project has a lock file there.
    pub(crate) workspace: (&'b str, bool),
    /// What the compiling writes to, in the build's folder.
    pub(crate) built: [PathBuf; 2],
    /// The program that cargo starts in the compiler's place.
    pub(crate) program: &'b Path,
    /// How much it may take.
    pub(crate) bounds: Bounds,
    /// When it began.
    pub(crate) began: Instant,
}

/// The programs of a toolchain in the fence of one build.
pub(crate) struct Fenced {
    fence: Fence,
    toolchain: Toolchain,
    analyser: Option<Toolchain>,
    /// The checkout.
    code: PathBuf,
    /// The packages that cargo fetched for this build alone.
    store: PathBuf,
    /// The lock file that the fetch writes, where the project has none.
    lock: Option<PathBuf>,
    built: [PathBuf; 2],
    program: PathBuf,
}

impl Fencing<'_> {
    /// Its fence. What the project says of cargo and of the compiler leaves the checkout first: the version that it names
    /// is read as text.
    pub(crate) fn stand(self) -> Result<Fenced, FencedError> {
        let (workspace, locked) = self.workspace;
        let mut named = None;
        for above in Path::new(workspace).ancestors() {
            let above = self.at.clone.join(above);
            for file in ["rust-toolchain.toml", "rust-toolchain"] {
                let file = above.join(file);
                named = named.or_else(|| Channel::of(&file.text()?));
                file.leave().map_err(io_at(&file))?;
            }
            let settings = above.join(".cargo");
            settings.leave().map_err(io_at(&settings))?;
        }
        let toolchain = Toolchain::of(named.as_ref(), self.folder, self.at.runner)?;
        let real = |path: &Path| path.canonicalize().map_err(io_at(path));
        let (folder, code) = (real(self.folder)?, real(self.at.clone)?);
        let store = folder.join("store");
        for made in self.built.iter().chain([&store]) {
            fs::create_dir_all(made).map_err(io_at(made))?;
        }
        let built = [real(&self.built[0])?, real(&self.built[1])?];
        let fence = Fence::around(
            &folder,
            vec![toolchain.0.clone(), code.clone(), store.clone()],
            (self.bounds, self.began),
            self.at.runner,
        )?;
        Ok(Fenced {
            fence,
            analyser: toolchain.with_analyser(),
            toolchain,
            lock: (!locked).then(|| code.join(workspace).join("Cargo.lock")),
            code,
            store,
            built,
            program: real(self.program)?,
        })
    }
}

impl Fenced {
    /// The environment of a program.
    pub(crate) fn env(&self) -> Env {
        let mut env = self.fence.env(&[&self.toolchain.programs()]);
        let set = [
            ("CARGO_HOME", self.store.clone()),
            ("CARGO", self.toolchain.program("cargo")),
            ("RUSTC", self.toolchain.program("rustc")),
            ("RUSTDOC", self.toolchain.program("rustdoc")),
        ];
        env.0
            .extend(set.map(|(name, path)| (name.into(), path.into())));
        env
    }

    /// Where a program writes for a moment.
    pub(crate) fn moment(&self) -> &Path {
        self.fence.moment()
    }

    /// Whether a toolchain of this machine has [`ANALYSER`].
    pub(crate) fn reads(&self) -> bool {
        self.analyser.is_some()
    }

    /// What runs a command of `step`: cargo, rustc or [`ANALYSER`] by its bare name.
    pub(crate) fn step<'f>(
        &'f self,
        step: Step,
        runner: &'f dyn CommandRunner,
    ) -> Steps<'f> {
        let toolchain = self.toolchain.0.clone();
        let may = match step {
            Step::Fetch => May {
                starts: vec![toolchain],
                writes: vec![self.store.clone()],
                file: self.lock.clone(),
                outside: true,
                ..May::default()
            },
            // What it builds, it starts.
            Step::Compile => May {
                starts: [
                    toolchain,
                    self.code.clone(),
                    self.store.clone(),
                    self.program.clone(),
                ]
                .into_iter()
                .chain(self.built.clone())
                .chain([self.fence.moment().to_owned()])
                .collect(),
                system: true,
                writes: self.built.to_vec(),
                ..May::default()
            },
            Step::Read => May {
                starts: [toolchain]
                    .into_iter()
                    .chain(self.analyser.clone().map(|Toolchain(folder)| folder))
                    .collect(),
                ..May::default()
            },
        };
        Steps {
            fenced: self,
            step,
            runs: self.fence.lets(may, runner),
        }
    }

    /// The program `name` by its path.
    fn program(&self, name: &str) -> PathBuf {
        match &self.analyser {
            Some(analyser) if name == ANALYSER => analyser.program(name),
            _ => self.toolchain.program(name),
        }
    }
}

/// What runs the commands of one step.
pub(crate) struct Steps<'f> {
    fenced: &'f Fenced,
    step: Step,
    runs: Runs<'f>,
}

impl Steps<'_> {
    /// What is told of a failure where the program `said` something, a line each: our own words, then the crates that did
    /// not compile, by names that a package can have.
    fn failed(&self, said: &str) -> String {
        let uncompiled = said
            .lines()
            .filter_map(Uncompiled::of)
            .filter(Uncompiled::is_named);
        let uncompiled = uncompiled.map(|one| one.to_string());
        let lines = [self.step.failed().to_owned()]
            .into_iter()
            .chain(uncompiled);
        lines.collect::<Vec<_>>().join("\n")
    }
}

impl CommandRunner for Steps<'_> {
    fn run(&self, command: &Command) -> Result<Done, RunError> {
        let mut words = command.argv().iter().cloned();
        let name = words.next().unwrap_or_default();
        let program = self.fenced.program(&name).to_string_lossy().into_owned();
        let argv = [program].into_iter().chain(words);
        let done = self.runs.run(&command.clone().with_argv(argv))?;
        Ok(Done {
            stderr: match done.succeeded() {
                true => Vec::new(),
                false => self.failed(&done.said()).into(),
            },
            program: name,
            ..done
        })
    }
}

/// The version of the compiler that a `rust-toolchain.toml` names, as rustup knows its toolchains.
struct Channel(String);

impl Channel {
    /// The one that `text` names: in TOML, or as its only line. None where it is no plain name, as a path is none.
    fn of(text: &str) -> Option<Channel> {
        #[derive(Deserialize)]
        struct File {
            toolchain: Named,
        }
        #[derive(Deserialize)]
        struct Named {
            channel: Option<String>,
        }
        let named = match toml::from_str::<File>(text) {
            Ok(file) => file.toolchain.channel?,
            Err(_) => text.trim().to_owned(),
        };
        let plain = |letter: char| {
            letter.is_ascii_alphanumeric() || matches!(letter, '.' | '-' | '_')
        };
        let is_name = named.starts_with(|first: char| first.is_ascii_alphanumeric())
            && named.len() < 64
            && named.chars().all(plain);
        is_name.then_some(Channel(named))
    }
}

/// A path in a checkout or in what a build wrote: where others wrote it, it can lead anywhere.
pub(crate) trait Written {
    /// The text of the file; none where it is no plain file of this very path.
    fn text(&self) -> Option<String>;

    /// The bytes of the same.
    fn bytes(&self) -> Option<Vec<u8>>;

    /// Takes it away, whatever it is; a link goes alone.
    fn leave(&self) -> io::Result<()>;
}

impl Written for Path {
    fn text(&self) -> Option<String> {
        String::from_utf8(self.bytes()?).ok()
    }

    fn bytes(&self) -> Option<Vec<u8>> {
        let mut bytes = Vec::new();
        self.open_plain().ok()??.read_to_end(&mut bytes).ok()?;
        Some(bytes)
    }

    fn leave(&self) -> io::Result<()> {
        match fs::symlink_metadata(self) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            // Something above it is a file or leads nowhere, so nothing is read there either.
            Err(error) if error.kind() == io::ErrorKind::NotADirectory => Ok(()),
            Err(error) => Err(error),
            Ok(held) if held.is_dir() => fs::remove_dir_all(self),
            Ok(_) => fs::remove_file(self),
        }
    }
}

/// Of a path, the error that names it.
fn io_at(path: &Path) -> impl FnOnce(io::Error) -> FencedError + '_ {
    move |source| FencedError::Io {
        path: path.to_owned(),
        source,
    }
}
