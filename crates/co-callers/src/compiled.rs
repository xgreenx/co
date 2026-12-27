//! A repository compiled by a clippy of ours, so that each of its crates leaves its facts, in a folder that is kept from
//! one commit to the next: then only the crates that a change reaches compile again.

use crate::{
    BuildError,
    Index,
    Opened,
    Submodule,
    facts::Target,
    fence::Bounds,
    fenced::{
        Fenced,
        FencedError,
        Fencing,
        Left,
        Step,
        Toolchain,
        Written as _,
    },
    toolchain::{
        CLIPPY,
        Compiler,
    },
    workspaces::{
        NoWorkspace,
        Workspaces,
    },
};
use co_core::{
    Command,
    CommandRunner,
    Done,
    Env,
    IfThere as _,
    Refuses,
    RunError,
    Sha,
};
use co_facts::{
    ENDING,
    Facts,
    Kind,
};
use serde::Deserialize;
use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    ffi::OsStr,
    fs,
    io::{
        self,
        Read as _,
    },
    mem,
    path::{
        Path,
        PathBuf,
    },
    time::{
        Duration,
        Instant,
    },
};

/// How long the whole build may take.
const BUILD: Duration = Duration::from_secs(60 * 60);
/// How long git, or the compiler asked for its version, may take.
const ASK: Duration = Duration::from_secs(60);
/// What is compiled where all of it compiles. `--tests` alone leaves out a program whose own tests are off.
const TARGETS: [&str; 2] = ["--bins", "--tests"];
/// The same of a library. Cargo refuses it where no package has one.
const LIBRARY: &str = "--lib";

/// The variable by which cargo starts a program in the place of the compiler.
const WRAPPER: &str = "RUSTC_WORKSPACE_WRAPPER";

/// How many bytes the facts of one build may take together. Those of a workspace with 25 crates take a fifth of it.
const MOST_FACTS: u64 = 256 * 1024 * 1024;

/// Why a repository gave no facts.
#[derive(Debug, thiserror::Error)]
pub enum CompileError {
    /// The code does not compile, or git or cargo gave no answer.
    #[error(transparent)]
    Run(#[from] RunError),
    /// The compiling of other people's code gave nothing. It ran by itself, so their code ended it, by a bound of the fence
    /// too.
    #[error(transparent)]
    Theirs(RunError),
    /// Cargo has nothing to compile there.
    #[error(transparent)]
    Nothing(#[from] NoWorkspace),
    /// The facts are there, and no index comes of them.
    #[error(transparent)]
    Index(#[from] BuildError),
    /// Cargo told the workspace's members in another form.
    #[error("the answer of `cargo metadata`: {0}")]
    Metadata(#[from] serde_json::Error),
    /// Cargo took a crate for built whose facts are not there. All is built anew the next time.
    #[error("no facts {} by the clippy of this program: its build is taken away, so run it again", .0.display())]
    NoFacts(PathBuf),
    /// The packages of other people's code were not fetched, and this machine reaches nothing itself.
    #[error("this machine has no network now, so the packages were not fetched")]
    NoNetwork,
    /// The facts take more than this program reads.
    #[error("the facts of its crates take more than {} MB", MOST_FACTS >> 20)]
    TooMuch,
    /// The code compiles in a fence alone, and there it does not.
    #[error(transparent)]
    Fenced(#[from] FencedError),
    /// A file did not read or write.
    #[error("{}: {source}", path.display())]
    Io {
        /// Which.
        path: PathBuf,
        /// Why.
        source: io::Error,
    },
}

impl Refuses for CompileError {}

impl CompileError {
    /// Why, in one line: of a compiler that refused the code, its first error and where.
    pub fn sentence(&self) -> String {
        let why = match self {
            CompileError::Run(refused) | CompileError::Theirs(refused) => {
                refused.first_error()
            }
            other => other.to_string(),
        };
        why.lines().next().unwrap_or_default().to_owned()
    }

    /// Whether the commit itself gives no index, whenever it is tried: the compiler refuses a place in its code, or cargo has
    /// nothing to compile. Anything else may pass, such as a network that fails or, where people of ours wrote the code, a
    /// bound of the fence. Another try at the code of others would let them keep this machine at work.
    pub fn lies_in_commit(&self) -> bool {
        match self {
            CompileError::Run(refused) => refused.names_a_place(),
            CompileError::Theirs(_) | CompileError::TooMuch => true,
            CompileError::Nothing(nothing) => !matches!(nothing, NoWorkspace::Run(_)),
            _ => false,
        }
    }
}

/// The way to other machines.
struct Network;

impl Network {
    /// Whether this machine reaches the registry of crates by itself.
    fn is_there(runner: &dyn CommandRunner) -> bool {
        let words = [
            "curl",
            "--silent",
            "--fail",
            "--max-time",
            "20",
            "https://index.crates.io/config.json",
        ];
        let asked = Command::new(words.map(str::to_owned), ASK);
        runner.run(&asked).is_ok_and(|done| done.succeeded())
    }
}

/// What cargo says of a crate that it built or found built, among the lines of its messages.
#[derive(Debug, Deserialize)]
struct Message {
    reason: String,
    package_id: Option<String>,
    manifest_path: Option<PathBuf>,
    target: Option<Built>,
    #[serde(default)]
    filenames: Vec<PathBuf>,
}

#[derive(Debug, Deserialize)]
struct Built {
    kind: Vec<String>,
    name: String,
    src_path: PathBuf,
}

impl Built {
    fn is_library(&self) -> bool {
        self.kind
            .iter()
            .any(|kind| kind.ends_with("lib") || kind == "proc-macro")
    }
}

/// What `cargo metadata` says of the checkout.
#[derive(Debug, Deserialize)]
struct Metadata {
    packages: Vec<Package>,
    workspace_members: Vec<String>,
    workspace_root: PathBuf,
}

#[derive(Debug, Deserialize)]
struct Package {
    targets: Vec<Built>,
}

/// A workspace of the checkout as cargo takes it.
struct Workspace {
    /// Its own folder.
    folder: PathBuf,
    /// The checkout's folder, by the path without links, as cargo names files.
    code: PathBuf,
    /// The packages whose crates cargo has the program compile, each by its id.
    members: Vec<String>,
    /// Whether one of them has a library.
    library: bool,
}

impl Workspace {
    /// Where in the checkout `file` lies.
    fn within<'f>(&self, file: &'f Path) -> Option<&'f str> {
        file.strip_prefix(&self.code).ok()?.to_str()
    }

    /// What `cargo check` of the `targets` says of each crate.
    fn check(
        &self,
        targets: &[&str],
        env: &Env,
        runner: &dyn CommandRunner,
    ) -> Result<String, RunError> {
        let words = [
            "cargo",
            "check",
            "--workspace",
            "--locked",
            "--message-format=json-render-diagnostics",
        ];
        let argv = words.iter().chain(targets).map(|word| (*word).to_owned());
        let command = Command::new(argv, BUILD).cwd(&self.folder).env(env.clone());
        let said = runner.run(&command)?.checked()?.stdout;
        Ok(String::from_utf8_lossy(&said).into_owned())
    }
}

/// Why a part of a commit was not read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Unread {
    /// The first error.
    pub(crate) why: String,
    /// Whether the compiler refused a place in its code, so that another try gives the same.
    pub(crate) by_code: bool,
}

impl From<&RunError> for Unread {
    fn from(refused: &RunError) -> Unread {
        Unread {
            why: refused.first_error(),
            by_code: refused.names_a_place(),
        }
    }
}

impl Unread {
    /// For a cause that may pass.
    fn for_now(why: String) -> Unread {
        Unread {
            why,
            by_code: false,
        }
    }
}

/// The facts of a repository at a commit.
#[derive(Debug, Default)]
pub struct Compiled {
    /// Those of each crate, by what it was compiled from.
    pub(crate) facts: BTreeMap<Target, Vec<Facts>>,
    /// The package of each crate without facts, by the crate's name: most are another repository's.
    pub(crate) packages: BTreeMap<String, String>,
    /// The packages in the repository that are no members of its workspace, by their folders: their crates have no facts.
    pub(crate) outside: BTreeMap<String, String>,
    /// The functions that a build script writes, by their paths: they stand in no file of the repository.
    pub(crate) written: BTreeSet<String>,
    /// Why no test was read, by the folder of each workspace whose tests do not compile.
    pub(crate) no_tests: BTreeMap<String, Unread>,
    /// Why nothing was read of a workspace, by its folder.
    pub(crate) unread: BTreeMap<String, Unread>,
    /// Whether other people wrote all of this.
    pub(crate) others: bool,
}

/// A build under way.
struct SoFar {
    /// When it began.
    began: Instant,
    /// The workspaces that are compiled, each by its folder.
    done: BTreeSet<PathBuf>,
    /// What the project said of cargo and of the compiler, which a fence leaves out of the checkout.
    left: Left,
    /// How many bytes of facts it may still read.
    room: u64,
    /// What they gave.
    compiled: Compiled,
}

/// Whose code is compiled, and where: its build scripts and macros run with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Whose {
    /// That of a repository whose changes are reviewed: it runs as any `cargo check` of it does.
    Ours,
    /// The same in a fence of the system, within these bounds.
    Fenced(Bounds),
    /// Other people's, in the same fence: what they wrote is told by our own words, and their names are cut.
    Others(Bounds),
}

impl Whose {
    /// The bounds of its fence; none where it needs none.
    fn bounds(self) -> Option<Bounds> {
        match self {
            Whose::Ours => None,
            Whose::Fenced(bounds) | Whose::Others(bounds) => Some(bounds),
        }
    }

    fn is_others(self) -> bool {
        matches!(self, Whose::Others(_))
    }
}

/// A clone and the folder that its build is kept in, beside a checkout of its own: the clone stays as it is, with its
/// edits and its own build, and git writes to the checkout only what differs from the commit before. By the times of its
/// files cargo then compiles what those reach.
#[derive(Clone, Copy, Debug)]
pub struct Build<'b> {
    /// The clone.
    pub clone: &'b Path,
    /// The folder, which holds nothing else.
    pub folder: &'b Path,
    /// The program that cargo starts in the compiler's place, which calls [`crate::hand_over`].
    pub program: &'b Path,
    /// The clippy that it hands over to.
    pub clippy: &'b Path,
    /// The compiler that it is of.
    pub compiler: Compiler,
    /// Whose code the clone holds.
    pub whose: Whose,
    /// The submodules to lay among the files. Another that the commit names stays an empty folder.
    pub submodules: &'b [Submodule],
    /// What of this machine it starts and reads in the fence.
    pub opened: Opened<'b>,
}

impl Build<'_> {
    /// Compiles `commit`, which the clone holds.
    pub fn run(
        &self,
        commit: &Sha,
        runner: &dyn CommandRunner,
    ) -> Result<Compiled, CompileError> {
        let Workspaces(folders) = Workspaces::of(self.clone, commit, runner)?;
        self.check_out(commit, runner)?;
        let mut so_far = SoFar {
            began: Instant::now(),
            done: BTreeSet::new(),
            left: Left::default(),
            room: MOST_FACTS,
            compiled: Compiled {
                others: self.whose.is_others(),
                ..Compiled::default()
            },
        };
        for folder in folders {
            if let Some(bounds) = self.whose.bounds()
                && so_far.began.elapsed() >= bounds.time
            {
                let over = "the time for all of it was over".to_owned();
                so_far.compiled.unread.insert(folder, Unread::for_now(over));
                continue;
            }
            // The outermost must compile. A later one that does not is told as missing.
            match self.compile(&folder, &mut so_far, runner) {
                Err(CompileError::Run(refused)) if !so_far.done.is_empty() => {
                    so_far.compiled.unread.insert(folder, (&refused).into());
                }
                Err(CompileError::Fenced(linked @ FencedError::Linked))
                    if !so_far.done.is_empty() =>
                {
                    let linked = Unread::for_now(linked.to_string());
                    so_far.compiled.unread.insert(folder, linked);
                }
                other => other?,
            }
        }
        let mut compiled = so_far.compiled;
        // What is outside of one workspace may be a member of another.
        let facts = &compiled.facts;
        compiled.outside.retain(|folder, package| {
            !facts.keys().any(|target| {
                target.package == *package && Path::new(&target.root).starts_with(folder)
            })
        });
        Ok(compiled)
    }

    /// The index of `commit`, which the clone holds.
    pub fn index(
        &self,
        commit: &Sha,
        runner: &dyn CommandRunner,
    ) -> Result<Index, CompileError> {
        let compiled = self.run(commit, runner)?;
        Ok(Index::of_compiled(
            self.clone,
            commit.clone(),
            &compiled,
            runner,
        )?)
    }

    /// Compiles the workspace of `folder` too; nothing where it is one of those done.
    fn compile(
        &self,
        folder: &str,
        so_far: &mut SoFar,
        runner: &dyn CommandRunner,
    ) -> Result<(), CompileError> {
        let at = self.code().join(folder);
        let fenced = self.fenced(folder, so_far, runner)?;
        let outer = runner;
        let compiles = fenced
            .as_ref()
            .map(|fenced| fenced.step(Step::Compile, outer));
        let runner = compiles
            .as_ref()
            .map_or(outer, |steps| steps as &dyn CommandRunner);
        let env = self.env(fenced.as_ref(), outer)?;
        let theirs = |error| match error {
            CompileError::Run(refused) if self.whose.is_others() => {
                CompileError::Theirs(refused)
            }
            other => other,
        };
        if let Some(fenced) = &fenced {
            let words = ["cargo", "fetch", "--locked"].map(str::to_owned);
            let mut bare = env.clone();
            // Cargo asks the compiler for its version through it, and in the fetch no program of ours starts.
            bare.0.remove(OsStr::new(WRAPPER));
            let fetch = Command::new(words, BUILD).cwd(&at).env(bare);
            let fetched = fenced.step(Step::Fetch, outer).run(&fetch);
            if let Err(refused) = fetched.and_then(Done::checked) {
                if self.whose.is_others() && !Network::is_there(outer) {
                    return Err(CompileError::NoNetwork);
                }
                return Err(theirs(refused.into()));
            }
        }
        let workspace = self.workspace(&at, &env, runner).map_err(theirs)?;
        if so_far.done.contains(&workspace.folder) {
            return Ok(());
        }
        let mut targets = TARGETS.to_vec();
        targets.extend(workspace.library.then_some(LIBRARY));
        let said = match workspace.check(&targets, &env, runner) {
            Ok(said) => said,
            Err(refused) => {
                let said = workspace
                    .check(&[], &env, runner)
                    .map_err(|refused| theirs(refused.into()))?;
                so_far
                    .compiled
                    .no_tests
                    .insert(folder.to_owned(), (&refused).into());
                said
            }
        };
        for message in said
            .lines()
            .filter_map(|line| serde_json::from_str::<Message>(line).ok())
        {
            self.take(message, &workspace, so_far)?;
        }
        so_far.done.insert(workspace.folder);
        Ok(())
    }

    /// Takes in the crate that `message` tells of.
    fn take(
        &self,
        message: Message,
        workspace: &Workspace,
        so_far: &mut SoFar,
    ) -> Result<(), CompileError> {
        let into = &mut so_far.compiled;
        let (Some(id), Some(built)) = (message.package_id, message.target) else {
            return Ok(());
        };
        if message.reason != "compiler-artifact"
            || built.kind.iter().any(|kind| kind == "custom-build")
        {
            return Ok(());
        }
        let (package, name) = (package(&id).to_owned(), built.name.replace('-', "_"));
        let root = workspace.within(&built.src_path);
        let Some(root) = root.filter(|_| workspace.members.contains(&id)) else {
            // A registry's package may lie in the repository too, copied by `cargo vendor`.
            let manifest = message.manifest_path.filter(|_| id.starts_with("path+"));
            let folder = manifest.as_deref().and_then(Path::parent);
            if let Some(folder) = folder.and_then(|folder| workspace.within(folder)) {
                into.outside.insert(folder.to_owned(), package.clone());
            }
            into.packages.insert(name, package);
            return Ok(());
        };
        // Beside `lib<crate>-<cargo's mark>.rmeta`, by the same name without `lib`.
        let made = message.filenames.first();
        let stem = made.and_then(|file| file.file_stem()?.to_str());
        let stem = stem.map(|stem| {
            stem.strip_prefix("lib")
                .filter(|stem| stem.starts_with(&name))
                .unwrap_or(stem)
        });
        let file = made
            .map_or(Path::new(""), |file| file.as_path())
            .with_file_name(format!("{}.{ENDING}", stem.unwrap_or(&name)));
        let mut text = Vec::new();
        if let Some(file) = file.open_below(self.folder) {
            file.take(so_far.room + 1)
                .read_to_end(&mut text)
                .map_err(io_at(self.folder))?;
        }
        so_far.room = so_far
            .room
            .checked_sub(text.len() as u64)
            .ok_or(CompileError::TooMuch)?;
        let facts = Facts::read(&text)
            .ok()
            .filter(|facts| facts.maker == co_facts::CODE);
        let Some(mut facts) = facts else {
            let built = self.target();
            fs::remove_dir_all(&built).map_err(io_at(&built))?;
            // The file is named by what the build says of itself.
            return Err(CompileError::NoFacts(match self.whose.is_others() {
                true => built,
                false => file,
            }));
        };
        // The compiler names files from the workspace's folder on.
        let within = |file: &mut String| {
            let ours = workspace
                .within(&workspace.folder.join(&*file))
                .map(str::to_owned);
            ours.map(|ours| *file = ours).is_some()
        };
        facts.files.retain_mut(within);
        facts.left_out.retain_mut(|item| within(&mut item.file));
        facts.finds.retain_mut(|find| within(&mut find.file));
        facts.stored.retain_mut(|of| within(&mut of.file));
        facts.shapes.retain_mut(|of| within(&mut of.file));
        facts.runs.retain_mut(|run| within(&mut run.file));
        // What a build script writes stands in no file of the repository.
        let items = mem::take(&mut facts.items);
        for mut item in items {
            if within(&mut item.file) {
                facts.items.push(item);
            } else if item.kind == Kind::Function && !item.uses.is_empty() {
                into.written
                    .extend(facts.path(item.path).map(str::to_owned));
            }
        }
        let target = Target {
            package,
            name,
            root: root.to_owned(),
            library: built.is_library(),
        };
        into.facts.entry(target).or_default().push(facts);
        Ok(())
    }

    /// The checkout.
    fn code(&self) -> PathBuf {
        self.folder.join("code")
    }

    fn target(&self) -> PathBuf {
        self.folder.join("target")
    }

    /// The fence around the build of the workspace in `folder`; none where it needs none.
    fn fenced(
        &self,
        folder: &str,
        so_far: &mut SoFar,
        runner: &dyn CommandRunner,
    ) -> Result<Option<Fenced>, FencedError> {
        let code = self.code();
        let fencing = self.whose.bounds().map(|bounds| Fencing {
            folder: self.folder,
            code: &code,
            workspace: folder,
            built: self.target(),
            compiler: self.compiler,
            program: self.program,
            clippy: self.clippy,
            others: self.whose.is_others(),
            opened: self.opened,
            bounds,
            began: so_far.began,
        });
        fencing
            .map(|fencing| fencing.stand(&mut so_far.left, runner))
            .transpose()
    }

    /// The environment of a build, by our compiler whatever the project names.
    fn env(
        &self,
        fenced: Option<&Fenced>,
        runner: &dyn CommandRunner,
    ) -> Result<Env, RunError> {
        let mut env = match fenced {
            Some(fenced) => fenced.env(),
            None => {
                // Cargo may name the compiler without its folder, in which the clippy finds its libraries.
                let toolchain = Toolchain::of(self.compiler, self.folder, runner)?;
                let mut env = Env::current().for_repo();
                env.0
                    .insert("RUSTC".into(), toolchain.program("rustc").into());
                env
            }
        };
        // Behind a link lies another path, and the fence lets only the program itself start.
        let [program, clippy] =
            fenced.map_or([self.program, self.clippy], Fenced::programs);
        env.0
            .insert("RUSTUP_TOOLCHAIN".into(), self.compiler.version().into());
        for (name, value) in [
            ("CARGO_TARGET_DIR", self.target().into_os_string()),
            (WRAPPER, program.as_os_str().to_owned()),
            (CLIPPY, clippy.as_os_str().to_owned()),
            (co_facts::MAKER, co_facts::CODE.into()),
            // Of a changed crate only what the change reaches is read again.
            ("CARGO_INCREMENTAL", "1".into()),
            ("CARGO_PROFILE_DEV_DEBUG", "0".into()),
            // The first error is found by how its line begins.
            ("CARGO_TERM_COLOR", "never".into()),
        ] {
            env.0.insert(name.into(), value);
        }
        if fenced.is_none() {
            // A cache of whole crates, which a machine may name for every build, refuses incremental ones.
            env.0.insert("RUSTC_WRAPPER".into(), "".into());
        }
        Ok(env)
    }

    fn workspace(
        &self,
        at: &Path,
        env: &Env,
        runner: &dyn CommandRunner,
    ) -> Result<Workspace, CompileError> {
        let words =
            ["cargo", "metadata", "--no-deps", "--format-version=1"].map(str::to_owned);
        let command = Command::new(words, ASK).cwd(at).env(env.clone());
        let told = runner.run(&command)?.checked()?.stdout;
        let told: Metadata = serde_json::from_slice(&told)?;
        Ok(Workspace {
            folder: told.workspace_root,
            code: self.code().canonicalize().map_err(io_at(&self.code()))?,
            members: told.workspace_members,
            library: told
                .packages
                .iter()
                .flat_map(|package| &package.targets)
                .any(Built::is_library),
        })
    }

    /// Brings the checkout to `commit`, and each submodule in it to its own.
    fn check_out(
        &self,
        commit: &Sha,
        runner: &dyn CommandRunner,
    ) -> Result<(), CompileError> {
        let code = self.code();
        // Git leaves the files of a submodule that the commit names no more, and cargo would find them.
        let laid = code.join(".git").join(LAID);
        let before = fs::read_to_string(&laid).if_there().map_err(io_at(&laid))?;
        let before = before.iter().flat_map(|paths| paths.lines());
        for path in before.filter(|path| Submodule::may_lie_at(path)) {
            let is_named = self.submodules.iter().any(|one| one.path() == path);
            if !is_named && !leads_away(&code, path).map_err(io_at(&code))? {
                let gone = code.join(path);
                fs::remove_dir_all(&gone).if_there().map_err(io_at(&gone))?;
            }
        }
        // A git hook hands on the names of its own repository, which would otherwise be the one written to.
        let env = Env::current().real().for_repo();
        let env = match self.whose.is_others() {
            false => env,
            // The files of others name filters, of which only this user's settings could make programs.
            true => env.own_git(),
        };
        Checkout {
            folder: &code,
            clone: self.clone,
            env,
            links: true,
        }
        .to(commit, runner)?;
        let paths = self
            .submodules
            .iter()
            .map(|one| format!("{}\n", one.path()));
        // Before their files, so that a build which is cut leaves none unknown.
        fs::write(&laid, paths.collect::<String>()).map_err(io_at(&laid))?;
        for one in self.submodules {
            let folder = code.join(one.path());
            if leads_away(&code, one.path()).map_err(io_at(&folder))? {
                let out = io::Error::other("a link of the commit leads out of its files");
                return Err(io_at(&folder)(out));
            }
            Checkout {
                folder: &folder,
                clone: &one.git_dir,
                env: Env::current().real().own_git(),
                links: false,
            }
            .to(&one.commit, runner)?;
        }
        Ok(())
    }
}

/// Whether a link stands on the way from `code` to `path` below it, or at its end.
fn leads_away(code: &Path, path: &str) -> io::Result<bool> {
    let mut at = code.to_owned();
    for part in Path::new(path) {
        at.push(part);
        match fs::symlink_metadata(&at).if_there()? {
            Some(found) if found.is_symlink() => return Ok(true),
            Some(_) => {}
            None => break,
        }
    }
    Ok(false)
}

/// The file in the checkout's git folder that names the submodules laid in it, a line each.
const LAID: &str = "submodules-laid";

/// A folder with the files of a commit. It holds no commit itself: it reads them from a clone.
struct Checkout<'c> {
    folder: &'c Path,
    clone: &'c Path,
    env: Env,
    /// Whether a link of the commit is one on the disk too; else it is a file that holds where it leads.
    links: bool,
}

impl Checkout<'_> {
    /// Brings it to `commit`.
    fn to(&self, commit: &Sha, runner: &dyn CommandRunner) -> Result<(), CompileError> {
        let code = self.folder;
        fs::create_dir_all(code).map_err(io_at(code))?;
        // Whoever builds has the folder alone, so these are of a build that was cut while git wrote. A copy has them too.
        for lock in GIT_LOCKS {
            let lock = code.join(lock);
            fs::remove_file(&lock).if_there().map_err(io_at(&lock))?;
        }
        let links = format!("core.symlinks={}", self.links);
        let git = |args: &[&str], at: &Path| {
            let args = [&["-c", &links], args].concat();
            runner.run(&Command::git(&args, ASK).cwd(at).env(self.env.clone()))
        };
        let objects = [
            "rev-parse",
            "--path-format=absolute",
            "--git-path",
            "objects",
        ];
        let objects = git(&objects, self.clone)?.checked()?.stdout;
        git(&["init", "--quiet"], code)?.checked()?;
        let from = code.join(".git/objects/info/alternates");
        fs::write(&from, objects).map_err(io_at(&from))?;
        // It answers with a failure where a file differs, which the next one mends. Without it, git writes each file anew
        // in a folder that was copied, and all would compile again.
        git(&["update-index", "-q", "--refresh"], code)?;
        let commit = commit.to_string();
        git(&["read-tree", "--reset", "-u", &commit], code)?.checked()?;
        // For a build script that asks which commit it is.
        git(&["update-ref", "--no-deref", "HEAD", &commit], code)?.checked()?;
        Ok(())
    }
}

/// What git locks where [`Checkout::to`] has it write.
const GIT_LOCKS: [&str; 3] = [".git/config.lock", ".git/index.lock", ".git/HEAD.lock"];

/// Of a path, the error that names it.
fn io_at(path: &Path) -> impl FnOnce(io::Error) -> CompileError + '_ {
    move |source| CompileError::Io {
        path: path.to_owned(),
        source,
    }
}

/// What a refused run of the compiler or of cargo says of the code.
trait FirstError {
    /// The first error that it wrote, with its place in the code or the last of its causes; else why there was no answer.
    fn first_error(&self) -> String;

    /// Whether that error has a place in the code.
    fn names_a_place(&self) -> bool;
}

impl FirstError for RunError {
    fn first_error(&self) -> String {
        let RunError::Failed { stderr, .. } = self else {
            return self.to_string();
        };
        let mut lines = stderr.since_first_error();
        let Some(error) = lines.next() else {
            return self.to_string();
        };
        if let Some(place) = stderr.place() {
            return format!("{error}, at {place}");
        }
        // Cargo tells each cause below the one before, from the outermost to what went wrong.
        let causes = lines
            .take_while(|line| !line.starts_with("error"))
            .collect::<Vec<_>>();
        // What asks for a login says so, or goes by ssh, which needs one.
        let needs_key = causes.iter().any(|line| {
            line.contains("failed to authenticate") || line.contains("update ssh://")
        });
        if needs_key && let Some(package) = error.split('`').nth(1) {
            return format!(
                "error: the package `{package}` needs a key, and builds here have none"
            );
        }
        let last = causes.iter().rposition(|line| *line == "Caused by:");
        match last.and_then(|last| causes.get(last + 1)) {
            Some(cause) => format!("{error}: {}", cause.trim()),
            None => error.to_owned(),
        }
    }

    fn names_a_place(&self) -> bool {
        matches!(self, RunError::Failed { stderr, .. } if stderr.place().is_some())
    }
}

/// What the compiler or cargo wrote to standard error.
trait Said {
    /// Its lines from the first error on.
    fn since_first_error(&self) -> impl Iterator<Item = &str>;

    /// The place in the code that the first error names.
    fn place(&self) -> Option<&str>;
}

impl Said for str {
    fn since_first_error(&self) -> impl Iterator<Item = &str> {
        self.lines().skip_while(|line| !line.starts_with("error"))
    }

    fn place(&self) -> Option<&str> {
        self.since_first_error()
            .nth(1)?
            .trim_start()
            .strip_prefix("--> ")
    }
}

/// The package that cargo's `<where from>#<name>@<version>` names; without a name it is the folder's.
fn package(id: &str) -> &str {
    let (from, after) = id.rsplit_once('#').unwrap_or((id, ""));
    match after.split_once('@') {
        Some((name, _)) => name,
        None => from.rsplit('/').next().unwrap_or(from),
    }
}
