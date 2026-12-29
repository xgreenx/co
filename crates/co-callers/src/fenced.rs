//! Cargo and rustc in a fence: those of our own compiler alone, whatever a project says of them.

use crate::{
    Lent,
    Opened,
    Started,
    compiled::{
        Message,
        Said as _,
    },
    fence::{
        Bounds,
        Fence,
        FenceError,
        May,
        Runs,
    },
    toolchain::Compiler,
};
use co_core::{
    Command,
    CommandRunner,
    Done,
    Env,
    RunError,
    Wording,
};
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

/// How cargo tells of a build script that failed.
const SCRIPT_FAILED: Wording = Wording::new(
    "failed to run custom build command",
    "cargo has a message of a build script that ran, and none of one that failed",
);

/// How the system tells of what a fence refuses.
const NOT_PERMITTED: Wording = Wording::new(
    "Operation not permitted",
    "of a script that failed cargo hands on what it wrote alone",
);

/// How long rustc may take to say where it lies.
const ASK: Duration = Duration::from_secs(60);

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

/// Apple's compiler, which links what a build starts, and the SDK it needs. The programs of that name in `/usr/bin` look
/// both up at each start, and refuse to in the fence.
struct Linker {
    /// The folder of its programs.
    programs: PathBuf,
    sdk: PathBuf,
    /// The variable that names the oldest macOS to build for, and its value. A build script that compiles C asks `xcrun`
    /// where it is not set, for tens of seconds in the fence.
    oldest: (String, String),
}

impl Linker {
    /// The one that is chosen on this machine for `toolchain`, asked for in `folder`, which holds nothing of the project's.
    fn of(
        toolchain: &Toolchain,
        folder: &Path,
        runner: &dyn CommandRunner,
    ) -> Result<Linker, RunError> {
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
        let (name, value) = oldest.split_once('=').unwrap_or((&oldest, ""));
        Ok(Linker {
            programs: compiler.parent().unwrap_or(&compiler).to_owned(),
            sdk: PathBuf::from(asked(&[xcrun, "--show-sdk-path"])?),
            oldest: (name.to_owned(), value.to_owned()),
        })
    }
}

/// Tells where the git of Apple's tools lies.
pub(crate) trait AppleGit {
    /// It, asked for in `folder`. The one in `/usr/bin` looks this one up at each start, and refuses to in a fence.
    fn apple_git(&self, folder: &Path) -> Result<PathBuf, RunError>;
}

impl AppleGit for dyn CommandRunner + '_ {
    fn apple_git(&self, folder: &Path) -> Result<PathBuf, RunError> {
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
    /// Compiles, and so runs what the project says, without a network.
    Compile,
}

impl Step {
    /// What is said of a fetch that failed over code of others since their `Cargo.lock` lacks what a `Cargo.toml` asks for.
    pub(crate) const BEHIND: &str = "error: its Cargo.lock is behind its Cargo.toml";

    /// The mark of the compiler's error where a stable one meets what only a nightly takes.
    const REFUSES_UNSTABLE: &str = "error[E0554]";

    /// What is said of code of others that uses what a stable compiler refuses.
    const UNSTABLE: &str =
        "error: the code asks for a nightly Rust, and does not compile here";

    /// What is said of code of others whose build script did what a fence refuses. The system has the same words for a file
    /// and for a connection.
    const REFUSED: &str = "error: a build script that it needs was refused: here one writes to its `OUT_DIR` and beside its sources alone, and has no network";

    /// Whether build scripts alone failed in what cargo has `done`, one of them as the system refused it something.
    fn is_refused_script(done: &Done) -> bool {
        let told = String::from_utf8_lossy(&done.stderr);
        let is_refused = told
            .errors()
            .any(|error| SCRIPT_FAILED.is_in(error) && NOT_PERMITTED.is_in(error));
        let said = String::from_utf8_lossy(&done.stdout);
        let mut messages = said
            .lines()
            .filter_map(|line| serde_json::from_str::<Message>(line).ok());
        is_refused && messages.all(|message| message.error().is_none())
    }

    /// Whether `told`, what cargo or the compiler says, is that a stable one refuses what a nightly takes.
    pub(crate) fn asks_for_nightly(told: &str) -> bool {
        const SIGNS: [&str; 4] = [
            Step::REFUSES_UNSTABLE,
            Step::UNSTABLE,
            // Cargo's own words of a manifest, and of an option.
            "requires a nightly version of Cargo",
            "only accepted on the nightly channel",
        ];
        SIGNS.iter().any(|sign| told.contains(sign))
    }

    /// What is said of a step that failed over code of others as `done` tells, in the form in which cargo tells an error.
    /// Their code writes what cargo says, so none of that is told.
    fn failed(self, done: &Done) -> &'static str {
        // The compiler's errors are among cargo's messages.
        let told = [&done.stderr, &done.stdout].map(|told| String::from_utf8_lossy(told));
        match self {
            Step::Fetch | Step::Lock | Step::Compile
                if told.iter().any(|told| Step::asks_for_nightly(told)) =>
            {
                Step::UNSTABLE
            }
            Step::Fetch if told[0].contains("--locked was passed") => Step::BEHIND,
            Step::Fetch | Step::Lock | Step::Source => {
                "error: a package of it is not to be had: only what everybody may fetch by https is"
            }
            Step::Compile if Step::is_refused_script(done) => Step::REFUSED,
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
        let store = folder.join("store");
        for made in [&self.built, &store] {
            fs::create_dir_all(made).map_err(io_at(made))?;
        }
        let built = real(&self.built)?;
        let fence = Fence::around(
            &folder,
            vec![toolchain.0.clone(), code.clone(), store.clone()],
            (self.bounds, self.began),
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
            ("SDKROOT", self.linker.sdk.clone()),
            ("CARGO_HOME", self.store.clone()),
            ("CARGO", self.toolchain.program("cargo")),
            ("RUSTC", self.toolchain.program("rustc")),
            ("RUSTDOC", self.toolchain.program("rustdoc")),
        ];
        env.0
            .extend(set.map(|(name, path)| (name.into(), path.into())));
        let (name, value) = &self.linker.oldest;
        env.0.insert(name.into(), value.into());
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
            Step::Compile => May {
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
        let variables = (self.step == Step::Compile && name == "cargo")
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
    /// The file below `root`, a folder of ours; none where it is no plain one or where a link leads to it.
    fn open_below(&self, root: &Path) -> Option<File>;

    /// Takes it away, whatever it is; a link goes alone.
    fn leave(&self) -> io::Result<()>;
}

impl Written for Path {
    fn open_below(&self, root: &Path) -> Option<File> {
        let own = root
            .canonicalize()
            .ok()?
            .join(self.strip_prefix(root).ok()?);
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
