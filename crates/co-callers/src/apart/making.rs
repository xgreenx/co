//! The program of a version made from its commit, for this machine: the clippy that it carries in one fence, the program in
//! another, each from a checkout and with packages of its own.

use crate::{
    Bounds,
    CLIPPY,
    Compiler,
    FenceError,
    FencedError,
    Files,
    LastBuild,
    LeftIn,
    Lent,
    Opened,
    Started,
    Whose,
    checkout::{
        CheckoutError,
        GIT,
    },
    fence::Wall,
    fenced::{
        AppleGit as _,
        Fenced,
        Fencing,
        Step,
        Variables,
        Written as _,
    },
    opened::NoFolder,
};
use co_core::{
    Command,
    CommandRunner,
    Done,
    Env,
    IfThere as _,
    MAC_TESTS,
    Refuses,
    RunError,
    Sha,
};
use co_sys::{
    Bytes,
    OwnFolder as _,
    Size,
};
use flate2::{
    Compression,
    read::GzDecoder,
    write::GzEncoder,
};
use serde::Deserialize;
use std::{
    fs::{
        self,
        OpenOptions,
    },
    io::{
        self,
        Read as _,
        Write as _,
    },
    os::unix::fs::OpenOptionsExt as _,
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
use toml::de::Error as TomlError;

/// How long cargo may take for a step; the bounds of the fence end it before.
const BUILD: Duration = Duration::from_secs(60 * 60);
/// How long a program may take to answer.
const ASK: Duration = Duration::from_secs(60);
/// The oldest macOS that a version runs on, as `release.yml` sets it.
const OLDEST: &str = "11.0";
/// The most that a program of a version has.
const LARGEST: Bytes = Bytes(500_000_000);
/// What cargo does for a version.
const RELEASE: [&str; 2] = ["build", "--release"];
/// The profile of the program.
const PROFILE: &str = "work";
/// In a build's folder: the checkout, what cargo compiled, and its packages.
const CODE: &str = "code";
const TARGET: &str = "target";
const STORE: &str = "store";
/// Beside them, the compiler that they are of.
const BUILT_BY: &str = "compiler";
/// Clippy's own source in the checkout, which `clippy/fetch.sh` brings and which no commit holds.
const SOURCES: &str = "/clippy/*/source/";
/// Where what cargo compiled lies while the tests of a commit run.
const ASIDE: &str = "aside";
/// What stays of cargo's own folder: the packages, and none of its settings.
const PACKAGES: [&str; 2] = ["registry", "git"];
/// Names the packed clippy to the build script of the program.
const PACKED: &str = "CO_CLIPPY_PACKED";

/// Why no program came of it.
#[derive(Debug, thiserror::Error)]
pub enum MakeError {
    /// The commit names another compiler than those that this program has the parts of, or than the one that was given.
    #[error("it is built by Rust {named}, which this program does not bring")]
    OtherCompiler {
        /// The one that it names.
        named: String,
    },
    /// It names none.
    #[error("its rust-toolchain.toml does not read: {0}")]
    NoCompiler(#[from] TomlError),
    /// What the build needs of other machines did not come.
    #[error("what it is built from was not fetched: {0}")]
    Unfetched(RunError),
    /// A program gave no answer, or the code does not compile.
    #[error(transparent)]
    Run(#[from] RunError),
    /// There is no fence.
    #[error(transparent)]
    Fenced(#[from] FencedError),
    /// The files of the commit do not lie there.
    #[error("the files of the commit were not laid: {0}")]
    Checkout(String),
    /// A folder that the fence is given has no path of the form it takes.
    #[error(transparent)]
    Folder(#[from] NoFolder),
    /// None of its test programs has a module whose tests run on macOS alone.
    #[error("no test program of it has a module {}", MAC_TESTS.join(" or "))]
    NoSuite,
    /// The build left no plain file there, or an empty one.
    #[error("the build left no program at {}", .0.display())]
    NoProgram(PathBuf),
    /// A built program is larger than one may be.
    #[error("the built program {} has {size}, and {most} is the most that is taken", path.display())]
    TooLarge {
        /// Which.
        path: PathBuf,
        /// What it has.
        size: Bytes,
        /// What it may have.
        most: Bytes,
    },
    /// The program is there and is not the one that was asked for.
    #[error("the built program is not taken: {0}")]
    Refused(String),
    /// A file or folder did not read, write or go.
    #[error("{}: {source}", path.display())]
    Io {
        /// Which.
        path: PathBuf,
        /// Why.
        source: io::Error,
    },
}

impl Refuses for MakeError {}

impl From<FenceError> for MakeError {
    fn from(error: FenceError) -> MakeError {
        MakeError::Fenced(error.into())
    }
}

impl From<CheckoutError> for MakeError {
    fn from(error: CheckoutError) -> MakeError {
        MakeError::Checkout(error.to_string())
    }
}

/// One of the two builds of a version.
#[derive(Clone, Copy)]
pub struct Making<'m> {
    /// The clone that holds the commit.
    pub clone: &'m Path,
    /// The commit.
    pub commit: &'m Sha,
    /// The build's own folder. The checkout, what cargo compiled there and its packages stay from build to build.
    pub folder: &'m Path,
    /// The compiler that the commit names.
    pub compiler: Compiler,
    /// The compiler's folder, by its path without links.
    pub toolchain: &'m Path,
    /// How much it may take.
    pub bounds: Bounds,
    /// What starts programs.
    pub runner: &'m dyn CommandRunner,
}

/// The settings by which rustup chooses a compiler.
#[derive(Deserialize)]
struct Chosen {
    toolchain: Channel,
}

#[derive(Deserialize)]
struct Channel {
    channel: String,
}

impl Compiler {
    /// The one that `chosen`, the `rust-toolchain.toml` of a commit, names.
    pub fn named_in(chosen: &str) -> Result<Compiler, MakeError> {
        let Chosen { toolchain } = toml::from_str(chosen)?;
        let named = toolchain.channel;
        Compiler::KNOWN
            .into_iter()
            .find(|known| known.version() == named)
            .ok_or(MakeError::OtherCompiler { named })
    }
}

impl Making<'_> {
    /// Builds the clippy that the program carries, and answers it packed.
    pub fn clippy(&self) -> Result<Vec<u8>, MakeError> {
        let began = Instant::now();
        let folder = self.begun()?;
        let workspace = format!("clippy/{}", self.compiler.version());
        let fenced = self.fenced(&folder, &workspace, began, None)?;
        let at = folder.join(CODE).join(&workspace);
        let script = folder.join("code/clippy/fetch.sh");
        let script = script.to_string_lossy();
        let words = ["/bin/sh", &script, self.compiler.version()];
        let source = Command::new(words.map(str::to_owned), BUILD)
            .cwd(&at)
            .env(fenced.env().own_git());
        fenced
            .step(Step::Source, self.runner)
            .run(&source)
            .and_then(Done::checked)
            .map_err(MakeError::Unfetched)?;
        // Its symbols take two thirds of it.
        let strip = [("CARGO_PROFILE_RELEASE_STRIP", "symbols")];
        self.cargo(&fenced, &at, &RELEASE, &strip)?;
        let built =
            Making::taken(&folder, &folder.join("target/release/co-clippy"), LARGEST)?;
        let mut packed = GzEncoder::new(Vec::new(), Compression::best());
        packed
            .write_all(&built)
            .and_then(|()| packed.finish())
            .map_err(io_at(&folder))
    }

    /// Builds the program, which carries the clippy `packed`, and answers it once it has shown what it is. Of what was compiled
    /// of the commit's own packages this build alone stays.
    pub fn program(&self, packed: &[u8]) -> Result<Vec<u8>, MakeError> {
        let began = Instant::now();
        let folder = self.begun()?;
        let fenced = self.fenced(&folder, "", began, Some(packed))?;
        // Incremental files take gigabytes, and all of it compiles from nothing in about the time of a build by them.
        let set = [("CO_OF_MAIN", "1"), ("CARGO_INCREMENTAL", "0")];
        let code = folder.join(CODE);
        let build = [
            "build",
            // What does not compile is told as without it.
            "--message-format=json-render-diagnostics",
            "--profile",
            PROFILE,
            "-p",
            "co-cli",
        ];
        let told = self.cargo(&fenced, &code, &build, &set)?;
        self.shows(&fenced, &folder)?;
        let target = folder.join(TARGET);
        let built = Making::taken(&folder, &target.join(PROFILE).join("co"), LARGEST)?;
        LeftIn(&folder).end()?;
        let last = LastBuild {
            target: &target,
            profile: PROFILE,
            told: &told.stdout,
        };
        last.stays_alone_or_tells();
        if !built.windows(packed.len()).any(|bytes| bytes == packed) {
            let lacks = "it does not carry the clippy it was given";
            return Err(MakeError::Refused(lacks.to_owned()));
        }
        Ok(built)
    }

    /// The build's folder, by its path without links, with nothing running in its fence. Of what a build before left there
    /// stay the checkout, what cargo compiled and its packages, and nothing where that was another compiler's. What cargo
    /// compiled goes too once all that stays nears the bound of the fence, which counts it with what a build writes.
    pub(crate) fn begun(&self) -> Result<PathBuf, MakeError> {
        fs::create_dir_all(self.folder).map_err(io_at(self.folder))?;
        let folder = self.folder.canonicalize().map_err(io_at(self.folder))?;
        LeftIn(&folder).end()?;
        let (built_by, compiler) = (folder.join(BUILT_BY), self.compiler.version());
        let before = fs::read_to_string(&built_by).if_there();
        if before.map_err(io_at(&built_by))?.as_deref() != Some(compiler) {
            folder.keep_only(&[]).map_err(io_at(&folder))?;
            fs::write(&built_by, compiler).map_err(io_at(&built_by))?;
        }
        let (target, aside) = (folder.join(TARGET), folder.join(ASIDE));
        if aside.exists() {
            target.leave().map_err(io_at(&target))?;
            fs::rename(&aside, &target).map_err(io_at(&aside))?;
        }
        folder
            .keep_only(&[CODE, TARGET, STORE, BUILT_BY])
            .map_err(io_at(&folder))?;
        let store = folder.join(STORE);
        store.keep_only(&PACKAGES).map_err(io_at(&store))?;
        let bound = self.bounds.folder;
        let stays = Size::of(slice::from_ref(&folder)).map_err(io_at(&folder))?;
        if stays > bound.0 / 3 * 2 {
            let stays = Bytes(stays);
            tracing::info!(folder = %folder.display(), %stays, %bound, "a build begins without what was compiled before: its folder neared the bound");
            target.leave().map_err(io_at(&target))?;
        }
        Ok(folder)
    }

    /// Puts what cargo compiled in `folder` aside: the next build finds it there, and nothing that runs meanwhile takes it
    /// for its own.
    pub(crate) fn puts_aside(folder: &Path) -> Result<(), MakeError> {
        let target = folder.join(TARGET);
        let gone = fs::rename(&target, folder.join(ASIDE)).if_there();
        gone.map(drop).map_err(io_at(&target))
    }

    /// The fence of the build that `began` then, around the commit's files, laid by a git without anybody's settings. It
    /// reads the clippy `packed` and starts it.
    pub(crate) fn fenced(
        &self,
        folder: &Path,
        workspace: &str,
        began: Instant,
        packed: Option<&[u8]>,
    ) -> Result<Fenced, MakeError> {
        let code = folder.join(CODE);
        let files = Files {
            clone: self.clone,
            commit: self.commit,
            runner: self.runner,
        };
        files.lay(&code, Whose::Others(self.bounds))?;
        // Cargo finds a test, or its own settings, by the name of a file, also of one that no commit holds. The sources stay:
        // files brought anew are newer than what cargo compiled of them, so it would compile them again.
        let clean = Command::git(["clean", "-ffdxq", "-e", SOURCES], GIT)
            .cwd(&code)
            .env(Env::current().real().for_repo().own_git());
        self.runner.run(&clean)?.checked()?;
        let named = code.join("rust-toolchain.toml");
        let named = fs::read_to_string(&named).map_err(io_at(&named))?;
        let named = Compiler::named_in(&named)?;
        if named != self.compiler {
            let named = named.version().to_owned();
            return Err(MakeError::OtherCompiler { named });
        }
        let git = self.runner.apple_git(folder).map_err(FencedError::from)?;
        let mut starts =
            vec![Started::at(git.parent().unwrap_or(&git).to_owned(), None)?];
        // The checkout reads its commit from the clone, and the program's build script asks for it.
        let objects = code.join(".git/objects/info/alternates");
        let objects = fs::read_to_string(&objects).map_err(io_at(&objects))?;
        let objects = PathBuf::from(objects.trim_end());
        let objects = objects.canonicalize().map_err(io_at(&objects))?;
        let mut reads = vec![Lent {
            variable: "GIT_ALTERNATE_OBJECT_DIRECTORIES".to_owned(),
            folder: objects,
        }];
        if let Some(packed) = packed {
            let file = folder.join("co-clippy.gz");
            fs::write(&file, packed).map_err(io_at(&file))?;
            reads.push(Lent {
                variable: PACKED.to_owned(),
                folder: file,
            });
            let clippy = Making::carried(folder);
            let carried = folder.join("carried");
            fs::create_dir(&carried).map_err(io_at(&carried))?;
            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o755)
                .open(&clippy)
                .map_err(io_at(&clippy))?;
            Making::unpacked(packed)
                .and_then(|clippy| file.write_all(&clippy))
                .map_err(io_at(&clippy))?;
            starts.push(Started::at(carried, None)?);
        }
        let fencing = Fencing {
            folder,
            code: &code,
            workspace,
            built: folder.join(TARGET),
            compiler: self.compiler,
            toolchain: Some(self.toolchain),
            wraps: None,
            others: false,
            in_a_copy: false,
            opened: Opened {
                starts: &starts,
                reads: &reads,
            },
            wall: Wall::Own,
            bounds: self.bounds,
            began,
        };
        // Cargo reads the commit's own settings: a file that is taken away would change the digest of the clippy.
        Ok(fencing.stand(Variables::default(), self.runner)?)
    }

    /// The clippy in the build's folder `folder`.
    pub(crate) fn carried(folder: &Path) -> PathBuf {
        folder.join("carried/co-clippy")
    }

    /// The clippy `packed`, as it starts.
    pub(crate) fn unpacked(packed: &[u8]) -> io::Result<Vec<u8>> {
        let mut clippy = Vec::new();
        GzDecoder::new(packed).read_to_end(&mut clippy)?;
        Ok(clippy)
    }

    /// Fetches the packages of the workspace `at`, then has cargo do `build` there without a network, with `set` in its
    /// environment, and gives what it told.
    pub(crate) fn cargo(
        &self,
        fenced: &Fenced,
        at: &Path,
        build: &[&str],
        set: &[(&str, &str)],
    ) -> Result<Done, MakeError> {
        let mut env = fenced.env().own_git();
        let built = fenced.built().as_os_str();
        env.0.insert("CARGO_TARGET_DIR".into(), built.to_owned());
        let set = set.iter().chain(&[("MACOSX_DEPLOYMENT_TARGET", OLDEST)]);
        env.0
            .extend(set.map(|(name, value)| (name.into(), value.into())));
        let cargo = |step: Step, words: &[&str]| -> Result<Done, RunError> {
            let words = ["cargo"].iter().chain(words);
            let words = words.map(|word| (*word).to_owned());
            let command = Command::new(words, BUILD).cwd(at).env(env.clone());
            fenced.step(step, self.runner).run(&command)?.checked()
        };
        cargo(Step::Fetch, &["fetch", "--locked"]).map_err(MakeError::Unfetched)?;
        let build = [build, &["--locked", "--offline"]].concat();
        Ok(cargo(Step::Compile, &build)?)
    }

    /// Starts the built program in the fence, as somebody who downloaded it would, and the clippy through it, as cargo does.
    fn shows(&self, fenced: &Fenced, folder: &Path) -> Result<(), MakeError> {
        let program = fenced.built().join(PROFILE).join("co");
        let program = program.to_string_lossy();
        let clippy = folder.join("carried/co-clippy");
        let rustc = self.toolchain.join("bin/rustc");
        let otool = fenced.of_apple("otool");
        let runs = fenced.step(Step::Compile, self.runner);
        let says = |words: &[&str], clippy: Option<&Path>| -> Result<String, RunError> {
            let mut env = fenced.env();
            env.0
                .extend(clippy.map(|clippy| (CLIPPY.into(), clippy.into())));
            let words = words.iter().map(|word| (*word).to_owned());
            let command = Command::new(words, ASK).cwd(folder).env(env);
            let said = runs.run(&command)?.checked()?.stdout;
            Ok(String::from_utf8_lossy(&said).into_owned())
        };
        let refused = |what: &str, said: &str| {
            Err(MakeError::Refused(format!("{what}: {}", said.trim())))
        };
        says(&[&program, "--help"], None)?;
        let version = says(&[&program, "--version"], None)?;
        let short: String = self.commit.as_str().chars().take(8).collect();
        if !version.contains(&format!("main at {short}")) {
            return refused("it names another commit", &version);
        }
        let by_clippy =
            says(&[&program, &rustc.to_string_lossy(), "-vV"], Some(&clippy))?;
        let release = format!("release: {}", self.compiler.version());
        if !by_clippy.lines().any(|line| line == release) {
            return refused("the clippy it carries does not start", &by_clippy);
        }
        let commands = says(&[&otool.to_string_lossy(), "-l", &program], None)?;
        let oldest = commands
            .lines()
            .find_map(|line| line.trim().strip_prefix("minos "));
        match oldest {
            Some(OLDEST) => Ok(()),
            other => refused("the oldest macOS it runs on", other.unwrap_or("none")),
        }
    }

    /// The bytes of the program `built` below `folder`, read once and only from a plain file that no link leads to and
    /// that has no more than `most`.
    pub(crate) fn taken(
        folder: &Path,
        built: &Path,
        most: Bytes,
    ) -> Result<Vec<u8>, MakeError> {
        let none = || MakeError::NoProgram(built.to_owned());
        let file = built.open_below(folder).ok_or_else(none)?;
        let size = Bytes(file.metadata().map_err(io_at(built))?.len());
        if size > most {
            let path = built.to_owned();
            return Err(MakeError::TooLarge { path, size, most });
        }
        let mut bytes = Vec::new();
        let read = file.take(most.0).read_to_end(&mut bytes);
        read.map_err(io_at(built))?;
        match bytes.is_empty() {
            true => Err(none()),
            false => Ok(bytes),
        }
    }
}

/// Of a path, the error that names it.
pub(crate) fn io_at(path: &Path) -> impl FnOnce(io::Error) -> MakeError + use<> {
    let path = path.to_owned();
    move |source| MakeError::Io { path, source }
}
