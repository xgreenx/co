//! A repository compiled so that each of its crates leaves the list of its calls, in a folder that is kept from one
//! commit to the next: then only the crates that a change reaches compile again.

use crate::{
    BuildError,
    Files,
    Index,
    Reader,
    Whose,
    fence::{
        Fence,
        FenceError,
        Fenced,
        Step,
        Toolchain,
    },
    lists::{
        COMPILER,
        ENDING,
        FOLDER,
        List,
    },
    source::Target,
};
use co_core::{
    Command,
    CommandRunner,
    Env,
    Refusal,
    Refuses,
    RunError,
};
use co_sys::PlainFile as _;
use serde::Deserialize;
use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt,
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

/// How long the whole build may take.
const BUILD: Duration = Duration::from_secs(60 * 60);
/// How long git, or the compiler asked for its version, may take.
const ASK: Duration = Duration::from_secs(60);
/// What is compiled where all of it compiles. `--tests` alone leaves out a program whose own tests are off.
const TARGETS: [&str; 2] = ["--bins", "--tests"];
/// The same of a library. Cargo refuses it where no package has one.
const LIBRARY: &str = "--lib";
/// How a line begins that names a crate which did not compile, and what parts its package from its target.
const REFUSED: &str = "error: could not compile `";

/// Why a repository gave no lists.
#[derive(Debug, thiserror::Error)]
pub(crate) enum CompileError {
    /// The code does not compile, or git or cargo gave no answer.
    #[error(transparent)]
    Run(#[from] RunError),
    /// The lists are there, and no index comes of them.
    #[error(transparent)]
    Index(#[from] BuildError),
    /// Cargo told the workspace's members in another form.
    #[error("the answer of `cargo metadata`: {0}")]
    Metadata(#[from] serde_json::Error),
    /// Cargo took a crate for built whose list is not there. All is built anew the next time.
    #[error("no list {} of this form: its build is taken away, so run it again", .0.display())]
    NoList(PathBuf),
    /// The code is of other people, and no fence stands around its build.
    #[error(transparent)]
    Fence(#[from] FenceError),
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
    /// Why, in one line: of a compiler that refused the code, its first error and where; none of the words of `others`.
    fn sentence(&self, others: bool) -> String {
        let why = match self {
            CompileError::Run(refused) => refused.first_error(),
            // The error quotes the file.
            CompileError::Index(BuildError::Rules(_)) if others => {
                "its callers.toml does not read".to_owned()
            }
            other => other.to_string(),
        };
        why.lines().next().unwrap_or_default().to_owned()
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
    /// Whether the commit holds its `Cargo.lock`; else cargo writes one here.
    locked: bool,
}

/// A crate that did not compile, as cargo tells it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Uncompiled<'l> {
    /// Its package.
    package: &'l str,
    /// Whether it is a test.
    tests: bool,
}

impl<'l> Uncompiled<'l> {
    /// The one that a line of cargo names.
    pub(crate) fn of(line: &'l str) -> Option<Uncompiled<'l>> {
        let (package, rest) = line.strip_prefix(REFUSED)?.split_once('`')?;
        let target = rest.trim_start().trim_start_matches('(');
        let target = target.split_once(')').map_or("", |(target, _)| target);
        Some(Uncompiled {
            package,
            tests: target.starts_with("test ") || target.ends_with(" test"),
        })
    }
}

impl Uncompiled<'_> {
    /// Whether its package has a name that cargo gives one, and none that is a text.
    pub(crate) fn is_named(&self) -> bool {
        let stands =
            |letter: char| letter.is_ascii_alphanumeric() || matches!(letter, '-' | '_');
        self.package.len() < 65 && self.package.chars().all(stands)
    }
}

impl fmt::Display for Uncompiled<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let target = match self.tests {
            true => "lib test",
            false => "lib",
        };
        write!(f, "{REFUSED}{}` ({target})", self.package)
    }
}

/// What `cargo check` said.
struct Checked {
    /// A line for each crate that it built or found built.
    messages: String,
    /// How it ended, where a crate did not compile.
    refused: Option<RunError>,
}

impl Workspace {
    /// Where in the checkout `file` lies.
    fn within<'f>(&self, file: &'f Path) -> Option<&'f str> {
        file.strip_prefix(&self.code).ok()?.to_str()
    }

    /// What `cargo check` says of each crate. One that does not compile keeps those alone back that need it.
    fn check(&self, env: &Env, runner: &dyn CommandRunner) -> Result<Checked, RunError> {
        let words = [
            "cargo",
            "check",
            "--workspace",
            "--keep-going",
            "--message-format=json-render-diagnostics",
        ];
        let argv = words
            .iter()
            .chain(self.locked.then_some(&"--locked"))
            .chain(&TARGETS)
            .chain(self.library.then_some(&LIBRARY))
            .map(|word| (*word).to_owned());
        let command = Command::new(argv, BUILD).cwd(&self.folder).env(env.clone());
        let done = runner.run(&command)?;
        Ok(Checked {
            messages: String::from_utf8_lossy(&done.stdout).into_owned(),
            refused: done.checked().err(),
        })
    }

    /// What is missing after `refused`, a sentence for each package, where `read` are the packages with a list.
    fn missing(&self, refused: &RunError, read: &BTreeSet<&str>) -> Vec<String> {
        let RunError::Failed { stderr, .. } = refused else {
            return vec![format!("Not all crates were read: {refused}.")];
        };
        // Each package that did not compile, and whether that was so of its tests alone.
        let mut failed: BTreeMap<&str, bool> = BTreeMap::new();
        for Uncompiled { package, tests } in stderr.lines().filter_map(Uncompiled::of) {
            *failed.entry(package).or_insert(true) &= tests;
        }
        let why = refused.first_error();
        let mut said: Vec<String> = failed
            .iter()
            .map(|(name, tests)| match tests {
                true => format!("Not all tests of `{name}` were read: {why}."),
                false => format!("Not all code of `{name}` was read: {why}."),
            })
            .collect();
        let members: BTreeSet<&str> =
            self.members.iter().map(|member| package(member)).collect();
        said.extend(
            members
                .iter()
                .filter(|name| !read.contains(**name) && !failed.contains_key(**name))
                .map(|name| {
                    format!("The code of `{name}` was not read: it needs a crate that does not compile.")
                }),
        );
        said
    }
}

/// The lists of a repository at a commit.
#[derive(Debug, Default)]
pub(crate) struct Compiled {
    /// The text of each list, by what it was compiled from.
    pub(crate) lists: BTreeMap<Target, Vec<String>>,
    /// The package of each crate without a list, by the crate's name: most are another repository's.
    pub(crate) packages: BTreeMap<String, String>,
    /// The packages in the repository that are no members of its workspace, by their folders: their crates have no list.
    pub(crate) outside: BTreeMap<String, String>,
    /// What did not compile, a sentence each.
    pub(crate) missing: Vec<String>,
}

/// The folder that a repository's build is kept in, beside its checkout: git writes to that only what differs from the
/// commit before, so by the times of its files cargo compiles what those reach.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Build<'b> {
    /// The folder.
    pub folder: &'b Path,
    /// The program that writes the lists, which hands over to [`Compile::asked`](crate::lists::Compile::asked).
    pub program: &'b Path,
    /// Whose code it is.
    pub whose: Whose,
}

impl Reader for Build<'_> {
    fn reads(&self, paths: &[String]) -> bool {
        paths
            .iter()
            .any(|path| path == "Cargo.toml" || path.ends_with("/Cargo.toml"))
    }

    fn heads_whole(&self) -> bool {
        false
    }

    fn index(&self, at: &Files<'_>) -> Result<Index, Refusal> {
        let index = self.run(at).and_then(|compiled| {
            Ok(Index::of_compiled(
                at.clone,
                at.commit.clone(),
                &compiled,
                at.runner,
            )?)
        });
        index.map_err(|error| Refusal::new(error.sentence(self.whose != Whose::Ours)))
    }
}

/// A build under way.
struct SoFar {
    /// When it began.
    began: Instant,
    /// The workspaces that are compiled, each by its folder.
    done: BTreeSet<PathBuf>,
    /// What they gave.
    compiled: Compiled,
}

impl SoFar {
    fn from_now() -> SoFar {
        SoFar {
            began: Instant::now(),
            done: BTreeSet::new(),
            compiled: Compiled::default(),
        }
    }
}

impl Build<'_> {
    /// Compiles each workspace of `at`, the checkout.
    fn run(&self, at: &Files<'_>) -> Result<Compiled, CompileError> {
        let lists = self.lists();
        fs::create_dir_all(&lists).map_err(io_at(&lists))?;
        let mut so_far = SoFar::from_now();
        let mut first = None;
        for (folder, locked) in Build::workspaces(at)? {
            if let Whose::Others(bounds) = self.whose
                && so_far.began.elapsed() >= bounds.time
            {
                so_far.compiled.missing.push(format!(
                    "The code below `{folder}` was not read: the time for all of it was over."
                ));
                continue;
            }
            match self.compile(at, (&folder, locked), &mut so_far) {
                Err(CompileError::Run(refused)) => {
                    let why = refused.first_error();
                    so_far.compiled.missing.push(match folder.as_str() {
                        "" => format!("The code at the top was not read: {why}."),
                        folder => {
                            format!("The code below `{folder}` was not read: {why}.")
                        }
                    });
                    first = first.or(Some(refused));
                }
                other => other?,
            }
        }
        let mut compiled = so_far.compiled;
        if let (true, Some(refused)) = (compiled.lists.is_empty(), first) {
            return Err(refused.into());
        }
        // What is outside of one workspace may be a member of another.
        let lists = &compiled.lists;
        compiled.outside.retain(|folder, package| {
            !lists.keys().any(|target| {
                target.package == *package && Path::new(&target.root).starts_with(folder)
            })
        });
        Ok(compiled)
    }

    /// The folder of each workspace that `at` holds, the outermost first, and whether a `Cargo.lock` stands there: beside
    /// one, and at each `Cargo.toml` with neither above it.
    fn workspaces(at: &Files<'_>) -> Result<Vec<(String, bool)>, RunError> {
        let paths = at.paths()?;
        let within = |name: &str| -> BTreeSet<&str> {
            let folders = paths.iter().filter_map(|path| path.strip_suffix(name));
            folders
                .filter(|folder| folder.is_empty() || folder.ends_with('/'))
                .collect()
        };
        let (locks, packages) = (within("Cargo.lock"), within("Cargo.toml"));
        let mut folders: Vec<(String, bool)> = packages
            .iter()
            .filter(|folder| {
                let above =
                    |other: &&&str| **other != **folder && folder.starts_with(**other);
                locks.contains(*folder)
                    || !packages.iter().chain(&locks).any(|other| above(&other))
            })
            .map(|folder| ((*folder).to_owned(), locks.contains(folder)))
            .collect();
        folders.sort_by_key(|(folder, _)| folder.matches('/').count());
        Ok(folders)
    }

    /// Compiles the workspace of `folder` too; nothing where it is one of those done.
    fn compile(
        &self,
        at: &Files<'_>,
        (folder, locked): (&str, bool),
        so_far: &mut SoFar,
    ) -> Result<(), CompileError> {
        let (code, lists) = (at.clone.join(folder), self.lists());
        let fence = self.fence(at, (folder, locked), so_far.began)?;
        let compiles = fence
            .as_ref()
            .map(|fence| fence.step(Step::Compile, at.runner));
        let runner = compiles
            .as_ref()
            .map_or(at.runner, |fenced| fenced as &dyn CommandRunner);
        let env = self.env(&code, &lists, fence.as_ref(), runner)?;
        if let Some(fence) = &fence {
            let words = ["cargo", "fetch"]
                .iter()
                .chain(locked.then_some(&"--locked"));
            let words = words.map(|word| (*word).to_owned());
            let fetch = Command::new(words, BUILD).cwd(&code).env(env.clone());
            fence.step(Step::Fetch, at.runner).run(&fetch)?.checked()?;
        }
        let at = &Files { runner, ..*at };
        let workspace = Build::workspace(at, (&code, locked), &env)?;
        if so_far.done.contains(&workspace.folder) {
            return Ok(());
        }
        let Checked { messages, refused } = workspace.check(&env, at.runner)?;
        let mut own = Compiled::default();
        for message in messages
            .lines()
            .filter_map(|line| serde_json::from_str::<Message>(line).ok())
        {
            self.take(message, &workspace, &lists, &mut own)?;
        }
        if let Some(refused) = refused {
            if own.lists.is_empty() {
                return Err(refused.into());
            }
            let read = own
                .lists
                .keys()
                .map(|target| target.package.as_str())
                .collect();
            so_far
                .compiled
                .missing
                .extend(workspace.missing(&refused, &read));
        }
        for (target, lists) in own.lists {
            so_far
                .compiled
                .lists
                .entry(target)
                .or_default()
                .extend(lists);
        }
        so_far.compiled.packages.extend(own.packages);
        so_far.compiled.outside.extend(own.outside);
        so_far.done.insert(workspace.folder);
        Ok(())
    }

    /// Takes in the crate that `message` tells of.
    fn take(
        &self,
        message: Message,
        workspace: &Workspace,
        lists: &Path,
        into: &mut Compiled,
    ) -> Result<(), CompileError> {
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
        let stem = message
            .filenames
            .iter()
            .find_map(|file| file.file_stem()?.to_str());
        let stem = stem.map(|stem| {
            stem.strip_prefix("lib")
                .filter(|stem| stem.starts_with(&name))
                .unwrap_or(stem)
        });
        let file = lists.join(format!("{}{ENDING}", stem.unwrap_or(&name)));
        let text = file.text().filter(|text| List::read(text).is_some());
        let Some(text) = text else {
            for folder in [lists, &self.target()] {
                fs::remove_dir_all(folder).map_err(io_at(folder))?;
            }
            // The file is named by what the build says of itself.
            return Err(CompileError::NoList(match self.whose {
                Whose::Ours => file,
                Whose::Others(_) => lists.to_owned(),
            }));
        };
        let target = Target {
            package,
            name,
            root: root.to_owned(),
            library: built.is_library(),
        };
        into.lists.entry(target).or_default().push(text);
        Ok(())
    }

    fn lists(&self) -> PathBuf {
        self.folder.join("lists")
    }

    fn target(&self) -> PathBuf {
        self.folder.join("target")
    }

    /// The fence around the build of the workspace in `folder` of `at`, which has a lock file or gets one there; none around
    /// our own code. What the project says of cargo and of the compiler leaves the checkout first: the version that it names
    /// is read as text.
    fn fence(
        &self,
        at: &Files<'_>,
        (folder, locked): (&str, bool),
        began: Instant,
    ) -> Result<Option<Fence>, CompileError> {
        let Whose::Others(bounds) = self.whose else {
            return Ok(None);
        };
        let mut named = None;
        for above in Path::new(folder).ancestors() {
            let above = at.clone.join(above);
            for file in ["rust-toolchain.toml", "rust-toolchain"] {
                let file = above.join(file);
                named = named.or_else(|| Channel::of(&file.text()?));
                file.leave().map_err(io_at(&file))?;
            }
            let settings = above.join(".cargo");
            settings.leave().map_err(io_at(&settings))?;
        }
        let named = named.as_ref().map(|Channel(named)| named.as_str());
        let lock = at.clone.join(folder).join("Cargo.lock");
        let fenced = Fenced {
            folder: self.folder,
            code: at.clone,
            lock: (!locked).then_some(lock),
            built: [self.target(), self.lists()],
            program: self.program,
            toolchain: Toolchain::of(named, self.folder, at.runner)?,
            bounds,
            began,
        };
        Ok(Some(fenced.fence(at.runner)?))
    }

    /// The environment of a build in the folder `at`, whose `rust-toolchain.toml` names the compiler where no `fence` does.
    fn env(
        &self,
        at: &Path,
        lists: &Path,
        fence: Option<&Fence>,
        runner: &dyn CommandRunner,
    ) -> Result<Env, CompileError> {
        let mut env = fence.map_or_else(|| Env::current().for_repo(), Fence::env);
        let words = ["rustc", "-vV"].map(str::to_owned);
        let asked = Command::new(words, ASK).cwd(at).env(env.clone());
        let told = runner.run(&asked)?.checked()?.stdout;
        let told = String::from_utf8_lossy(&told);
        let compiler = told
            .lines()
            .find_map(|line| line.strip_prefix("commit-hash: "));
        for (name, value) in [
            (COMPILER, compiler.unwrap_or("unknown").into()),
            (FOLDER, lists.as_os_str().to_owned()),
            ("CARGO_TARGET_DIR", self.target().into_os_string()),
            (
                "RUSTC_WORKSPACE_WRAPPER",
                self.program.as_os_str().to_owned(),
            ),
            // An incremental build looks at changed functions alone, and the others would be in no list.
            ("CARGO_INCREMENTAL", "0".into()),
            ("CARGO_PROFILE_DEV_DEBUG", "0".into()),
            // Its macros ask a database for the types otherwise.
            ("SQLX_OFFLINE", "true".into()),
            // The first error is found by how its line begins.
            ("CARGO_TERM_COLOR", "never".into()),
        ] {
            env.0.insert(name.into(), value);
        }
        Ok(env)
    }

    fn workspace(
        at: &Files<'_>,
        (folder, locked): (&Path, bool),
        env: &Env,
    ) -> Result<Workspace, CompileError> {
        let words =
            ["cargo", "metadata", "--no-deps", "--format-version=1"].map(str::to_owned);
        let command = Command::new(words, ASK).cwd(folder).env(env.clone());
        let told = at.runner.run(&command)?.checked()?.stdout;
        let told: Metadata = serde_json::from_slice(&told)?;
        Ok(Workspace {
            folder: told.workspace_root,
            code: at.clone.canonicalize().map_err(io_at(at.clone))?,
            locked,
            members: told.workspace_members,
            library: told
                .packages
                .iter()
                .flat_map(|package| &package.targets)
                .any(Built::is_library),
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
trait Written {
    /// The text of the file; none where it is no plain file of this very path.
    fn text(&self) -> Option<String>;

    /// Takes it away, whatever it is; a link goes alone.
    fn leave(&self) -> io::Result<()>;
}

impl Written for Path {
    fn text(&self) -> Option<String> {
        let mut text = String::new();
        self.open_plain().ok()??.read_to_string(&mut text).ok()?;
        Some(text)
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
fn io_at(path: &Path) -> impl FnOnce(io::Error) -> CompileError + '_ {
    move |source| CompileError::Io {
        path: path.to_owned(),
        source,
    }
}

/// What a refused run of the compiler or of cargo says of the code.
trait FirstError {
    /// The first error that it wrote, with its place in the code; else why there was no answer.
    fn first_error(&self) -> String;
}

impl FirstError for RunError {
    fn first_error(&self) -> String {
        let RunError::Failed { stderr, .. } = self else {
            return self.to_string();
        };
        let mut lines = stderr.lines().skip_while(|line| !line.starts_with("error"));
        let Some(error) = lines.next() else {
            return self.to_string();
        };
        match lines
            .next()
            .and_then(|line| line.trim_start().strip_prefix("--> "))
        {
            Some(place) => format!("{error}, at {place}"),
            None => error.to_owned(),
        }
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
