//! Cargo and rustc in a fence: those of our own compiler alone, whatever a project says of them.

use crate::{
    Lent,
    Opened,
    Started,
    compiled::Message,
    fence::{
        self,
        Bounds,
        Fence,
        FenceError,
        May,
        Runs,
        Wall,
    },
    toolchain::{
        CLIPPY,
        Compiler,
    },
};
use co_core::{
    Command,
    CommandRunner,
    Done,
    Env,
    RunError,
    Wording,
};
use co_facts::MAKER;
use co_sys::{
    OpenedFile as _,
    PlainFile as _,
};
use serde::Deserialize;
use std::{
    collections::{
        BTreeMap,
        btree_map::Entry,
    },
    fs::{
        self,
        File,
    },
    io::{
        self,
        Read as _,
    },
    os::unix::fs::symlink,
    path::{
        Path,
        PathBuf,
    },
    time::{
        Duration,
        Instant,
    },
};

/// How the system tells of what a fence refuses.
const NOT_PERMITTED: Wording = Wording::new(
    "Operation not permitted",
    "of a script that failed cargo hands on what it wrote alone",
);

/// How long rustc may take to say where it lies.
const ASK: Duration = Duration::from_secs(60);

/// The folder in a build's own that is its cargo home.
pub(crate) const STORE: &str = "store";
/// The variables that name the parts of the toolchain, beside those of every fence: cargo's own folder, and the programs.
const VARIABLES: [&str; 4] = ["CARGO_HOME", "CARGO", "RUSTC", "RUSTDOC"];
/// The one that names Apple's SDK.
const SDK: &str = "SDKROOT";
/// Where the compiler and git lie on a system that is not Apple's.
const USUAL_PROGRAMS: &str = "/usr/bin";
/// The one that names the oldest macOS to build for. A build script that compiles C asks `xcrun` where it is not set, for
/// tens of seconds in the fence.
const OLDEST: &str = "MACOSX_DEPLOYMENT_TARGET";
/// How the names of others begin by which cargo, rustup, the compiler or the system's loader changes what it does.
const LEADS: [&str; 4] = ["CARGO", "DYLD_", "RUSTC_", "RUSTUP_"];

/// How many bytes of a project's settings of cargo are read.
const MOST_SETTINGS: u64 = 1024 * 1024;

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
pub(crate) struct Toolchain(PathBuf);

impl Toolchain {
    /// That of `compiler`: the folder `laid`, else where rustup has it, which is asked for in `folder`, where nothing of the
    /// project's lies.
    pub(crate) fn of(
        compiler: Compiler,
        laid: Option<&Path>,
        folder: &Path,
        runner: &dyn CommandRunner,
    ) -> Result<Toolchain, RunError> {
        if let Some(laid) = laid {
            return Ok(Toolchain(laid.to_owned()));
        }
        let mut env = Env::current();
        // Rustup would fetch a toolchain that is not there.
        env.0.insert("RUSTUP_AUTO_INSTALL".into(), "0".into());
        env.0
            .insert("RUSTUP_TOOLCHAIN".into(), compiler.version().into());
        let words = ["rustc", "--print", "sysroot"].map(str::to_owned);
        let asked = Command::new(words, ASK).cwd(folder).env(env);
        let told = runner.run(&asked)?.checked()?.stdout;
        let folder = PathBuf::from(String::from_utf8_lossy(&told).trim());
        Ok(Toolchain(folder.canonicalize().unwrap_or(folder)))
    }

    fn programs(&self) -> PathBuf {
        self.0.join("bin")
    }

    pub(crate) fn program(&self, name: &str) -> PathBuf {
        self.programs().join(name)
    }
}

/// The compiler that links what a build starts. On macOS it is Apple's, with the SDK it needs: the programs of that name in
/// `/usr/bin` look both up at each start, and refuse to in the fence.
struct Linker {
    /// The folder of its programs.
    programs: PathBuf,
    /// None on a system that is not Apple's.
    apple: Option<Apple>,
}

/// What Apple's compiler builds with and for.
struct Apple {
    sdk: PathBuf,
    /// The value of [`OLDEST`].
    oldest: String,
}

impl Linker {
    /// The one that is chosen on this machine for `toolchain`, asked for in `folder`, which holds nothing of the project's.
    fn of(
        toolchain: &Toolchain,
        folder: &Path,
        runner: &dyn CommandRunner,
    ) -> Result<Linker, RunError> {
        if !cfg!(target_os = "macos") {
            return Ok(Linker {
                programs: PathBuf::from(USUAL_PROGRAMS),
                apple: None,
            });
        }
        let asked = |words: &[&str]| -> Result<String, RunError> {
            let words = words.iter().map(|word| (*word).to_owned());
            let told = runner.run(&Command::new(words, ASK).cwd(folder))?;
            let told = told.checked()?.stdout;
            Ok(String::from_utf8_lossy(&told).trim().to_owned())
        };
        let xcrun = "/usr/bin/xcrun";
        let compiler = PathBuf::from(asked(&[xcrun, "--find", "cc"])?);
        let rustc = toolchain.program("rustc");
        // It says `MACOSX_DEPLOYMENT_TARGET=11.0`, with the number it builds for itself.
        let oldest = asked(&[&rustc.to_string_lossy(), "--print", "deployment-target"])?;
        let (_, value) = oldest.split_once('=').unwrap_or_default();
        Ok(Linker {
            programs: compiler.parent().unwrap_or(&compiler).to_owned(),
            apple: Some(Apple {
                sdk: PathBuf::from(asked(&[xcrun, "--show-sdk-path"])?),
                oldest: value.to_owned(),
            }),
        })
    }
}

/// Tells where git lies: on macOS the one of Apple's tools.
pub(crate) trait AppleGit {
    /// It, asked for in `folder`. The one in macOS's `/usr/bin` looks this one up at each start, and refuses to in a fence.
    fn apple_git(&self, folder: &Path) -> Result<PathBuf, RunError>;
}

impl AppleGit for dyn CommandRunner + '_ {
    fn apple_git(&self, folder: &Path) -> Result<PathBuf, RunError> {
        if !cfg!(target_os = "macos") {
            return Ok(Path::new(USUAL_PROGRAMS).join("git"));
        }
        let asked = ["/usr/bin/xcrun", "--find", "git"].map(str::to_owned);
        let told = self.run(&Command::new(asked, ASK).cwd(folder))?;
        let told = told.checked()?.stdout;
        Ok(PathBuf::from(String::from_utf8_lossy(&told).trim()))
    }
}

/// What cargo does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    /// Gets the packages from other machines. No program but the toolchain's starts.
    Fetch,
    /// Gets them too, and writes which versions it chose to the `Cargo.lock` that the commit lacks.
    Lock,
    /// Gets the source of clippy by the script of a commit of our own, which starts git.
    Source,
    /// Reads the manifests, without a network.
    Manifests,
    /// Compiles, and so runs what the project says, without a network.
    Compile,
}

impl Step {
    /// What is said of code of others that uses what a stable compiler refuses.
    const UNSTABLE: &str =
        "error: the code asks for a nightly Rust, and does not compile here";

    /// What is said of code of others whose build script did what a fence refuses. The system has the same words for a file
    /// and for a connection.
    const REFUSED: &str = "error: a build script that it needs was refused: here one writes to its `OUT_DIR` and beside its sources alone, and has no network";

    /// What is said of a step that failed over code of others as `done` tells, in the form in which cargo tells an error.
    /// Their code writes what cargo says, so none of that is told.
    fn failed(self, done: &Done) -> &'static str {
        match self {
            Step::Fetch | Step::Lock | Step::Source => {
                return "error: a package of it is not to be had: only what everybody may fetch by https is";
            }
            Step::Manifests => return "error: cargo does not take its manifests",
            Step::Compile => {}
        }
        let said = String::from_utf8_lossy(&done.stdout);
        let messages: Vec<Message> = said
            .lines()
            .filter_map(|line| serde_json::from_str(line).ok())
            .collect();
        let errors: Vec<_> = messages.iter().filter_map(Message::error).collect();
        let told = String::from_utf8_lossy(&done.stderr);
        match errors.iter().any(|error| error.asks_for_nightly) {
            true => Step::UNSTABLE,
            false
                if errors.is_empty()
                    && !Message::unrun(&messages).is_empty()
                    && NOT_PERMITTED.is_in(&told) =>
            {
                Step::REFUSED
            }
            false => "error: the code does not compile here, without a network",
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
    pub(crate) built: PathBuf,
    /// The compiler that reads the code.
    pub(crate) compiler: Compiler,
    /// Its folder, where the caller names it.
    pub(crate) toolchain: Option<&'b Path>,
    /// The program that cargo starts in the compiler's place, and the clippy that it hands over to; none where the compiler
    /// itself is started.
    pub(crate) wraps: Option<[&'b Path; 2]>,
    /// Whether other people write what the programs say, so that none of it is told.
    pub(crate) others: bool,
    /// Whether `code` is a copy that goes after the compile, so that build scripts may write beside their sources.
    pub(crate) in_a_copy: bool,
    /// What else of this machine it starts and reads.
    pub(crate) opened: Opened<'b>,
    /// Who keeps its programs from the rest of the machine.
    pub(crate) wall: Wall,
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
    /// The workspace, by its folder there.
    workspace: PathBuf,
    /// The packages that cargo fetched for this build alone.
    store: PathBuf,
    built: PathBuf,
    /// The one that cargo starts in the compiler's place, and the clippy that it hands over to.
    programs: Option<[PathBuf; 2]>,
    others: bool,
    in_a_copy: bool,
    variables: Variables,
    starts: Vec<Started>,
    reads: Vec<Lent>,
}

impl Lent {
    /// Whether the sandbox, cargo or the system reads the variable `name`, so that no folder may take it.
    pub fn is_taken(name: &str) -> bool {
        let mut set = fence::VARIABLES
            .iter()
            .chain(&VARIABLES)
            .chain([&SDK, &OLDEST, &CLIPPY, &MAKER]);
        set.any(|own| *own == name) || LEADS.iter().any(|lead| name.starts_with(lead))
    }
}

impl Fencing<'_> {
    /// Its fence. Cargo sets `variables` for what it starts there.
    pub(crate) fn stand(
        self,
        variables: Variables,
        runner: &dyn CommandRunner,
    ) -> Result<Fenced, FencedError> {
        let real = |path: &Path| path.canonicalize().map_err(io_at(path));
        let (folder, code) = (real(self.folder)?, real(self.code)?);
        let workspace = code.join(self.workspace);
        let toolchain =
            Toolchain::of(self.compiler, self.toolchain, self.folder, runner)?;
        let store = folder.join(STORE);
        for made in [&self.built, &store] {
            fs::create_dir_all(made).map_err(io_at(made))?;
        }
        let built = real(&self.built)?;
        let fence = Fence::around(
            &folder,
            vec![toolchain.0.clone(), code.clone(), store.clone()],
            (self.wall, self.bounds, self.began),
            runner,
        )?;
        for started in self.opened.starts {
            // Programs look for others, and for their versions, in the home folder.
            if let Some(place) = started.in_home() {
                let link = fence.moment().join(place);
                let above = link.parent().unwrap_or(&link);
                fs::create_dir_all(above).map_err(io_at(above))?;
                symlink(&started.folder, &link).map_err(io_at(&link))?;
            }
        }
        Ok(Fenced {
            fence,
            linker: Linker::of(&toolchain, &folder, runner)?,
            toolchain,
            code,
            workspace,
            store,
            built,
            programs: match self.wraps {
                Some([program, clippy]) => Some([real(program)?, real(clippy)?]),
                None => None,
            },
            others: self.others,
            in_a_copy: self.in_a_copy,
            variables,
            starts: self.opened.starts.to_vec(),
            reads: self.opened.reads.to_vec(),
        })
    }
}

impl Fenced {
    /// The program that cargo starts in the compiler's place and the clippy, by their paths without links.
    pub(crate) fn programs(&self) -> Option<[&Path; 2]> {
        let programs = self.programs.as_ref()?;
        Some(programs.each_ref().map(PathBuf::as_path))
    }

    /// What the compiling writes to, by its path without links.
    pub(crate) fn built(&self) -> &Path {
        &self.built
    }

    /// The program `name` that came with Apple's compiler.
    pub(crate) fn of_apple(&self, name: &str) -> PathBuf {
        self.linker.programs.join(name)
    }

    /// The environment of a program.
    pub(crate) fn env(&self) -> Env {
        let toolchain = self.toolchain.programs();
        let mut folders = vec![toolchain.as_path(), &self.linker.programs];
        folders.extend(self.starts.iter().map(|one| one.folder.as_path()));
        let mut env = self.fence.env(&folders);
        let read = self.reads.iter();
        env.0
            .extend(read.map(|one| ((&one.variable).into(), (&one.folder).into())));
        let set = [
            self.store.clone(),
            self.toolchain.program("cargo"),
            self.toolchain.program("rustc"),
            self.toolchain.program("rustdoc"),
        ];
        let set = VARIABLES.into_iter().zip(set);
        env.0
            .extend(set.map(|(name, path)| (name.into(), path.into())));
        if let Some(Apple { sdk, oldest }) = &self.linker.apple {
            env.0.insert(SDK.into(), sdk.into());
            env.0.insert(OLDEST.into(), oldest.into());
        }
        env
    }

    /// What runs a command of `step`: cargo or rustc by its bare name, any other program by its path.
    pub(crate) fn step<'f>(
        &'f self,
        step: Step,
        runner: &'f dyn CommandRunner,
    ) -> Steps<'f> {
        let toolchain = self.toolchain.0.clone();
        let may = match step {
            Step::Fetch | Step::Lock => May {
                starts: vec![toolchain],
                writes: [self.store.clone()]
                    .into_iter()
                    .chain((step == Step::Lock).then(|| self.workspace.clone()))
                    .collect(),
                outside: true,
                ..May::default()
            },
            Step::Source => May {
                // The script removes the folder `source` there and makes it anew.
                writes: vec![self.workspace.clone()],
                system: true,
                outside: true,
                ..May::default()
            },
            // What it builds, it starts.
            Step::Manifests | Step::Compile => May {
                starts: [
                    toolchain,
                    self.code.clone(),
                    self.store.clone(),
                    self.built.clone(),
                ]
                .into_iter()
                .chain(self.programs.iter().flatten().cloned())
                .chain([self.fence.moment().to_owned()])
                .chain(self.starts.iter().map(|one| one.folder.clone()))
                .collect(),
                reads: self.reads.iter().map(|one| one.folder.clone()).collect(),
                system: true,
                // The build script of a package that git serves may write beside its own code.
                writes: [self.built.clone(), self.store.join("git/checkouts")]
                    .into_iter()
                    .chain(self.in_a_copy.then(|| self.code.clone()))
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
        // Where it fetches, no word of the project's reaches a program that has a network.
        let variables = (matches!(self.step, Step::Manifests | Step::Compile)
            && name == "cargo")
            .then(|| self.fenced.variables.words());
        let argv = [program]
            .into_iter()
            .chain(words.next())
            .chain(variables.into_iter().flatten())
            .chain(words);
        let done = self.runs.run(&command.clone().with_argv(argv))?;
        Ok(Done {
            stderr: match (self.fenced.others, done.succeeded()) {
                (false, _) => done.stderr,
                (true, true) => Vec::new(),
                (true, false) => self.step.failed(&done).into(),
            },
            program: name,
            ..done
        })
    }
}

/// What the folders of a checkout said of cargo and of the compiler before it was taken away, for the whole build: the
/// workspaces below a folder go by it too.
#[derive(Default)]
pub(crate) struct Left(BTreeMap<PathBuf, Option<String>>);

impl Left {
    /// The variables that the settings of the workspace in `checkout`, and of the folders above it there, name, for its copy in
    /// `code`. What they say of cargo and of the compiler leaves the checkout, and is read as text.
    pub(crate) fn variables(
        &mut self,
        checkout: &Path,
        code: &Path,
        workspace: &str,
    ) -> Result<Variables, FencedError> {
        let checkout = checkout.canonicalize().map_err(io_at(checkout))?;
        // Git keeps a folder `A` beside a link `a`. A disk that takes both for one name has the link in the folder's place,
        // and what is taken away below would go elsewhere.
        let at = checkout.join(workspace);
        if !at.canonicalize().is_ok_and(|real| real == at) {
            return Err(FencedError::Linked);
        }
        let mut variables = Variables::default();
        for above in Path::new(workspace).ancestors() {
            if let Some(text) = self.of(&checkout.join(above))? {
                variables.take(text, &code.join(above));
            }
        }
        Ok(variables)
    }

    /// The text of cargo's settings in the folder `at`, which is taken away from there the first time.
    fn of(&mut self, at: &Path) -> Result<&Option<String>, FencedError> {
        let entry = match self.0.entry(at.to_owned()) {
            Entry::Occupied(said) => return Ok(said.into_mut()),
            Entry::Vacant(entry) => entry,
        };
        for file in ["rust-toolchain.toml", "rust-toolchain"] {
            let file = at.join(file);
            file.leave().map_err(io_at(&file))?;
        }
        let folder = at.join(".cargo");
        // A link could lead to this user's own settings. Where both files stand, cargo reads the one without an ending.
        let settings = fs::symlink_metadata(&folder)
            .is_ok_and(|held| held.is_dir())
            .then(|| {
                let mut files = ["config", "config.toml"].iter();
                files.find_map(|file| {
                    let mut text = String::new();
                    let file = folder.join(file).open_below(at)?;
                    file.take(MOST_SETTINGS).read_to_string(&mut text).ok()?;
                    Some(text)
                })
            })
            .flatten();
        folder.leave().map_err(io_at(&folder))?;
        Ok(entry.insert(settings))
    }
}

/// The variables that the project's `.cargo/config.toml` sets for what a build starts, each with its value.
#[derive(Default)]
pub(crate) struct Variables(BTreeMap<String, String>);

impl Variables {
    /// Takes those of `text` too, the settings in the folder `at`, but for the names that it has: cargo goes by the
    /// innermost folder.
    fn take(&mut self, text: &str, at: &Path) {
        #[derive(Deserialize)]
        struct File {
            #[serde(default)]
            env: BTreeMap<String, Value>,
        }
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Value {
            Plain(String),
            // `force` changes nothing here: of the variables that are set already, each is the fence's own.
            Named {
                value: String,
                #[serde(default)]
                relative: bool,
            },
        }
        // Cargo would refuse a file of another form; here its variables are missing.
        let Ok(file) = toml::from_str::<File>(text) else {
            return;
        };
        for (name, value) in file.env {
            let value = match value {
                Value::Named {
                    value,
                    relative: true,
                } => at.join(value).to_string_lossy().into_owned(),
                Value::Plain(value) | Value::Named { value, .. } => value,
            };
            let plain = |letter: char| letter.is_ascii_alphanumeric() || letter == '_';
            if !name.is_empty() && name.chars().all(plain) {
                self.0.entry(name).or_insert(value);
            }
        }
    }

    /// The words that hand them to cargo: it sets them for what it starts and goes by none itself, and a variable that is
    /// set already wins.
    fn words(&self) -> impl Iterator<Item = String> {
        self.0.iter().flat_map(|(name, value)| {
            let value = toml::Value::from(value.as_str());
            ["--config".to_owned(), format!("env.{name}={value}")]
        })
    }
}

/// A path in a checkout or in what a build wrote: where others wrote it, it can lead anywhere.
pub(crate) trait Written {
    /// The file below `root`, a folder of ours that itself may stand behind a link; none where it is no plain one or where a
    /// link below `root` leads to it.
    fn open_below(&self, root: &Path) -> Option<File>;

    /// Takes it away, whatever it is; a link goes alone.
    fn leave(&self) -> io::Result<()>;
}

impl Written for Path {
    fn open_below(&self, root: &Path) -> Option<File> {
        let real = root.canonicalize().ok()?;
        // Cargo names a path without the links that lead to `root`.
        let below = self
            .strip_prefix(root)
            .or_else(|_| self.strip_prefix(&real));
        let own = real.join(below.ok()?);
        let file = self.open_plain().ok()??;
        // A folder on the way may be a link as well.
        (file.real_path().ok()? == own).then_some(file)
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
