//! A repository compiled so that each of its crates leaves the list of its calls, in a folder that is kept from one
//! commit to the next: then only the crates that a change reaches compile again.

use crate::{
    fence::{
        Bounds,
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
    texts::Files,
};
use co_core::{
    Command,
    CommandRunner,
    Env,
    Refuses,
    RunError,
    Sha,
};
use co_sys::PlainFile as _;
use serde::Deserialize;
use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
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

/// Why a repository gave no lists.
#[derive(Debug, thiserror::Error)]
pub enum CompileError {
    /// The code does not compile, or git or cargo gave no answer.
    #[error(transparent)]
    Run(#[from] RunError),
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

/// The lists of a repository at a commit.
#[derive(Debug, Default)]
pub struct Compiled {
    /// The text of each list, by what it was compiled from.
    pub(crate) lists: BTreeMap<Target, Vec<String>>,
    /// The package of each crate without a list, by the crate's name: most are another repository's.
    pub(crate) packages: BTreeMap<String, String>,
    /// The packages in the repository that are no members of its workspace, by their folders: their crates have no list.
    pub(crate) outside: BTreeMap<String, String>,
    /// Why no test was read, by the folder of each workspace whose tests do not compile.
    pub(crate) no_tests: BTreeMap<String, String>,
    /// Why nothing was read of a workspace, by its folder.
    pub(crate) unread: BTreeMap<String, String>,
    /// Whether other people wrote all of this.
    pub(crate) others: bool,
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

/// Whose code is compiled: its build scripts and macros run with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Whose {
    /// That of a repository whose changes are reviewed: it runs as any `cargo check` of it does.
    Ours,
    /// Other people's: it runs in a fence of the system, which these bounds end.
    Others(Bounds),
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
    /// The program that writes the lists: `co-callers` itself.
    pub program: &'b Path,
    /// Whose code the clone holds.
    pub whose: Whose,
}

impl Build<'_> {
    /// Compiles `commit`, which the clone holds.
    pub fn run(
        &self,
        commit: &Sha,
        runner: &dyn CommandRunner,
    ) -> Result<Compiled, CompileError> {
        let lists = self.lists();
        fs::create_dir_all(&lists).map_err(io_at(&lists))?;
        self.check_out(commit, runner)?;
        let mut so_far = SoFar {
            began: Instant::now(),
            done: BTreeSet::new(),
            compiled: Compiled {
                others: self.whose != Whose::Ours,
                ..Compiled::default()
            },
        };
        for folder in self.workspaces(commit, runner)? {
            if let Whose::Others(bounds) = self.whose
                && so_far.began.elapsed() >= bounds.time
            {
                let over = "the time for all of it was over".to_owned();
                so_far.compiled.unread.insert(folder, over);
                continue;
            }
            // The outermost must compile. A later one that does not is told as missing.
            match self.compile(&folder, &mut so_far, runner) {
                Err(CompileError::Run(refused)) if !so_far.done.is_empty() => {
                    so_far.compiled.unread.insert(folder, refused.first_error());
                }
                other => other?,
            }
        }
        let mut compiled = so_far.compiled;
        // What is outside of one workspace may be a member of another.
        let lists = &compiled.lists;
        compiled.outside.retain(|folder, package| {
            !lists.keys().any(|target| {
                target.package == *package && Path::new(&target.root).starts_with(folder)
            })
        });
        Ok(compiled)
    }

    /// The folder of each workspace that `commit` holds, the outermost first: cargo keeps a `Cargo.lock` beside its
    /// `Cargo.toml`, and builds none without. The top where git names none.
    fn workspaces(
        &self,
        commit: &Sha,
        runner: &dyn CommandRunner,
    ) -> Result<Vec<String>, RunError> {
        let files = Files {
            clone: self.clone,
            commit,
            runner,
        };
        let paths = files.paths()?;
        let paths: BTreeSet<&str> = paths.iter().map(String::as_str).collect();
        let locks = paths
            .iter()
            .filter_map(|path| path.strip_suffix("Cargo.lock"));
        let mut folders: Vec<String> = locks
            .filter(|folder| folder.is_empty() || folder.ends_with('/'))
            .filter(|folder| paths.contains(format!("{folder}Cargo.toml").as_str()))
            .map(str::to_owned)
            .collect();
        folders.sort_by_key(|folder| folder.matches('/').count());
        if folders.is_empty() {
            folders.push(String::new());
        }
        Ok(folders)
    }

    /// Compiles the workspace of `folder` too; nothing where it is one of those done.
    fn compile(
        &self,
        folder: &str,
        so_far: &mut SoFar,
        runner: &dyn CommandRunner,
    ) -> Result<(), CompileError> {
        let (at, lists) = (self.code().join(folder), self.lists());
        let fence = self.fence(folder, so_far.began, runner)?;
        let fetches = fence.as_ref().map(|fence| fence.step(Step::Fetch, runner));
        let compiles = fence
            .as_ref()
            .map(|fence| fence.step(Step::Compile, runner));
        let runner = compiles
            .as_ref()
            .map_or(runner, |fenced| fenced as &dyn CommandRunner);
        let env = self.env(&at, &lists, fence.as_ref(), runner)?;
        if let Some(fetches) = fetches {
            let words = ["cargo", "fetch", "--locked"].map(str::to_owned);
            let fetch = Command::new(words, BUILD).cwd(&at).env(env.clone());
            fetches.run(&fetch)?.checked()?;
        }
        let workspace = self.workspace(&at, &env, runner)?;
        if so_far.done.contains(&workspace.folder) {
            return Ok(());
        }
        let mut targets = TARGETS.to_vec();
        targets.extend(workspace.library.then_some(LIBRARY));
        let said = match workspace.check(&targets, &env, runner) {
            Ok(said) => said,
            Err(refused) => {
                let said = workspace.check(&[], &env, runner)?;
                so_far
                    .compiled
                    .no_tests
                    .insert(folder.to_owned(), refused.first_error());
                said
            }
        };
        for message in said
            .lines()
            .filter_map(|line| serde_json::from_str::<Message>(line).ok())
        {
            self.take(message, &workspace, &lists, &mut so_far.compiled)?;
        }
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

    /// The checkout.
    fn code(&self) -> PathBuf {
        self.folder.join("code")
    }

    fn lists(&self) -> PathBuf {
        self.folder.join("lists")
    }

    fn target(&self) -> PathBuf {
        self.folder.join("target")
    }

    /// The fence around the build of the workspace in `folder`; none around our own code. What the project says of cargo
    /// and of the compiler leaves the checkout first: the version that it names is read as text.
    fn fence(
        &self,
        folder: &str,
        began: Instant,
        runner: &dyn CommandRunner,
    ) -> Result<Option<Fence>, CompileError> {
        let Whose::Others(bounds) = self.whose else {
            return Ok(None);
        };
        let code = self.code();
        let mut named = None;
        for above in Path::new(folder).ancestors() {
            let above = code.join(above);
            for file in ["rust-toolchain.toml", "rust-toolchain"] {
                let file = above.join(file);
                named = named.or_else(|| Channel::of(&file.text()?));
                file.leave().map_err(io_at(&file))?;
            }
            let settings = above.join(".cargo");
            settings.leave().map_err(io_at(&settings))?;
        }
        let named = named.as_ref().map(|Channel(named)| named.as_str());
        let toolchain = Toolchain::of(named, self.folder, runner)?;
        let fenced = Fenced {
            folder: self.folder,
            built: [self.target(), self.lists()],
            program: self.program,
            toolchain,
            bounds,
            began,
        };
        Ok(Some(fenced.fence(runner)?))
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
            // The first error is found by how its line begins.
            ("CARGO_TERM_COLOR", "never".into()),
        ] {
            env.0.insert(name.into(), value);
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

    /// Brings the checkout to `commit`. It holds no commit itself: it reads them from the clone.
    fn check_out(
        &self,
        commit: &Sha,
        runner: &dyn CommandRunner,
    ) -> Result<(), CompileError> {
        let code = self.code();
        fs::create_dir_all(&code).map_err(io_at(&code))?;
        // A git hook hands on the names of its own repository, which would otherwise be the one written to.
        let env = Env::current().real().for_repo();
        let env = match self.whose {
            Whose::Ours => env,
            // The files of others name filters, of which only this user's settings could make programs.
            Whose::Others(_) => env.own_git(),
        };
        let git = |args: &[&str], at: &Path| {
            runner.run(&Command::git(args, ASK).cwd(at).env(env.clone()))
        };
        let objects = [
            "rev-parse",
            "--path-format=absolute",
            "--git-path",
            "objects",
        ];
        let objects = git(&objects, self.clone)?.checked()?.stdout;
        git(&["init", "--quiet"], &code)?.checked()?;
        let from = code.join(".git/objects/info/alternates");
        fs::write(&from, objects).map_err(io_at(&from))?;
        // It answers with a failure where a file differs, which the next one mends. Without it, git writes each file anew
        // in a folder that was copied, and all would compile again.
        git(&["update-index", "-q", "--refresh"], &code)?;
        let commit = commit.to_string();
        git(&["read-tree", "--reset", "-u", &commit], &code)?.checked()?;
        // For a build script that asks which commit it is.
        git(&["update-ref", "--no-deref", "HEAD", &commit], &code)?.checked()?;
        Ok(())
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
