//! Cargo and rustc in a fence: those of this machine's toolchains alone, whatever a project says of them.

use crate::fence::{
    Bounds,
    Fence,
    FenceError,
    May,
    Runs,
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

/// Why cargo does not start in a fence.
#[derive(Debug, thiserror::Error)]
pub enum FencedError {
    /// The machine's compiler gave no answer.
    #[error(transparent)]
    Run(#[from] RunError),
    /// There is no fence.
    #[error(transparent)]
    Fence(#[from] FenceError),
    /// The way from the checkout to the workspace leaves it.
    #[error("its path passes a link")]
    Linked,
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
}

/// Apple's compiler, which links what a build starts, and the SDK it needs. The programs of that name in `/usr/bin` look
/// both up at each start, and refuse to in the fence.
struct Linker {
    /// The folder of its programs.
    programs: PathBuf,
    sdk: PathBuf,
}

impl Linker {
    /// The one that is chosen on this machine, asked for in `folder`, which holds nothing of the project's.
    fn of(folder: &Path, runner: &dyn CommandRunner) -> Result<Linker, RunError> {
        let asked = |words: &[&str]| -> Result<PathBuf, RunError> {
            let words = ["/usr/bin/xcrun"].iter().chain(words);
            let words = words.map(|word| (*word).to_owned());
            let told = runner.run(&Command::new(words, ASK).cwd(folder))?;
            let told = told.checked()?.stdout;
            Ok(PathBuf::from(String::from_utf8_lossy(&told).trim()))
        };
        let compiler = asked(&["--find", "cc"])?;
        Ok(Linker {
            programs: compiler.parent().unwrap_or(&compiler).to_owned(),
            sdk: asked(&["--show-sdk-path"])?,
        })
    }
}

/// What cargo does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    /// Gets the packages from other machines. No program but the toolchain's starts.
    Fetch,
    /// Compiles, and so runs what the project says, without a network.
    Compile,
}

impl Step {
    /// What is said of one that failed over code of others, in the form in which cargo tells an error. Their code writes what
    /// cargo says, so none of that is told.
    fn failed(self) -> &'static str {
        match self {
            Step::Fetch => {
                "error: a package of it is not to be had: only what everybody may fetch by https is"
            }
            Step::Compile => "error: the code does not compile here, without a network",
        }
    }
}

/// The build that a fence goes around.
pub(crate) struct Fencing<'b> {
    /// Its own folder.
    pub(crate) folder: &'b Path,
    /// The checkout.
    pub(crate) code: &'b Path,
    /// The workspace, by its folder there.
    pub(crate) workspace: &'b str,
    /// What the compiling writes to, in the build's folder.
    pub(crate) built: [PathBuf; 2],
    /// The program that cargo starts in the compiler's place.
    pub(crate) program: &'b Path,
    /// Whether other people write what the programs say, so that none of it is told.
    pub(crate) others: bool,
    /// How much it may take.
    pub(crate) bounds: Bounds,
    /// When it began.
    pub(crate) began: Instant,
}

/// The programs of a toolchain in the fence of one build.
pub(crate) struct Fenced {
    fence: Fence,
    toolchain: Toolchain,
    linker: Linker,
    /// The checkout.
    code: PathBuf,
    /// The packages that cargo fetched for this build alone.
    store: PathBuf,
    built: [PathBuf; 2],
    program: PathBuf,
    others: bool,
}

impl Fencing<'_> {
    /// Its fence. What the project says of cargo and of the compiler leaves the checkout first: the version that it names
    /// is read as text.
    pub(crate) fn stand(self, runner: &dyn CommandRunner) -> Result<Fenced, FencedError> {
        let real = |path: &Path| path.canonicalize().map_err(io_at(path));
        let (folder, code) = (real(self.folder)?, real(self.code)?);
        // Git keeps a folder `A` beside a link `a`. A disk that takes both for one name has the link in the folder's place,
        // and what is taken away below would go elsewhere.
        let workspace = code.join(self.workspace);
        if !real(&workspace).is_ok_and(|real| real == workspace) {
            return Err(FencedError::Linked);
        }
        let mut named = None;
        for above in Path::new(self.workspace).ancestors() {
            let above = code.join(above);
            for file in ["rust-toolchain.toml", "rust-toolchain"] {
                let file = above.join(file);
                named = named.or_else(|| Channel::of(&file.text()?));
                file.leave().map_err(io_at(&file))?;
            }
            let settings = above.join(".cargo");
            settings.leave().map_err(io_at(&settings))?;
        }
        let toolchain = Toolchain::of(named.as_ref(), self.folder, runner)?;
        let store = folder.join("store");
        for made in self.built.iter().chain([&store]) {
            fs::create_dir_all(made).map_err(io_at(made))?;
        }
        let built = [real(&self.built[0])?, real(&self.built[1])?];
        let fence = Fence::around(
            &folder,
            vec![toolchain.0.clone(), code.clone(), store.clone()],
            (self.bounds, self.began),
            runner,
        )?;
        Ok(Fenced {
            fence,
            toolchain,
            linker: Linker::of(&folder, runner)?,
            code,
            store,
            built,
            program: real(self.program)?,
            others: self.others,
        })
    }
}

impl Fenced {
    /// The environment of a program.
    pub(crate) fn env(&self) -> Env {
        let mut env = self
            .fence
            .env(&[&self.toolchain.programs(), &self.linker.programs]);
        let set = [
            ("SDKROOT", self.linker.sdk.clone()),
            ("CARGO_HOME", self.store.clone()),
            ("CARGO", self.toolchain.program("cargo")),
            ("RUSTC", self.toolchain.program("rustc")),
            ("RUSTDOC", self.toolchain.program("rustdoc")),
        ];
        env.0
            .extend(set.map(|(name, path)| (name.into(), path.into())));
        env
    }

    /// What runs a command of `step`: cargo or rustc by its bare name.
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
        };
        Steps {
            fenced: self,
            step,
            runs: self.fence.lets(may, runner),
        }
    }
}

/// What runs the commands of one step.
pub(crate) struct Steps<'f> {
    fenced: &'f Fenced,
    step: Step,
    runs: Runs<'f>,
}

impl CommandRunner for Steps<'_> {
    fn run(&self, command: &Command) -> Result<Done, RunError> {
        let mut words = command.argv().iter().cloned();
        let name = words.next().unwrap_or_default();
        let program = self
            .fenced
            .toolchain
            .program(&name)
            .to_string_lossy()
            .into_owned();
        let argv = [program].into_iter().chain(words);
        let done = self.runs.run(&command.clone().with_argv(argv))?;
        Ok(Done {
            stderr: match (self.fenced.others, done.succeeded()) {
                (false, _) => done.stderr,
                (true, true) => Vec::new(),
                (true, false) => self.step.failed().into(),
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
