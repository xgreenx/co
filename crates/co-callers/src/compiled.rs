//! A repository compiled by a clippy of ours, so that each of its crates leaves its facts, in a folder that is kept from
//! one commit to the next: then only the crates that a change reaches compile again.

use crate::{
    BuildError,
    Files,
    Index,
    LastBuild,
    NoPart,
    Opened,
    checkout::CheckoutError,
    copy::{
        CODE,
        Copy,
        Differing,
    },
    facts::{
        Made,
        Role,
        Target,
    },
    fence::{
        Bounds,
        Fence,
        LeftIn,
        Wall,
    },
    fenced::{
        Fenced,
        FencedError,
        Fencing,
        Left,
        STORE,
        Step,
        Toolchain,
        Written as _,
    },
    flows::{
        CrateFlow,
        Flows,
        Staging,
    },
    libraries::{
        Brought,
        Store,
    },
    links::Spoken,
    lints::Lock,
    read_by::{
        Feature,
        ReadBy,
    },
    remarks::Remarks,
    texts::{
        Ids,
        MOST_TEXT,
    },
    toolchain::{
        CLIPPY,
        Compiler,
    },
    workspaces::{
        NoWorkspace,
        Root,
        Workspaces,
    },
};
use co_core::{
    Command,
    CommandRunner,
    Done,
    Env,
    Refuses,
    RunError,
    Sha,
    Wording,
};
use co_facts::{
    ENDING,
    Facts,
    Kind,
    Parsed,
    flow,
};
use serde::Deserialize;
use serde_json::value::RawValue;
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
    iter,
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

mod parses;

/// How long git, or the compiler asked for its version, may take.
const ASK: Duration = Duration::from_secs(60);
/// What is compiled where all of it compiles. `--tests` alone leaves out a program whose own tests are off.
const TARGETS: [&str; 4] = ["--bins", "--tests", "--examples", "--benches"];
/// The same of a library. Cargo refuses it where no package has one.
const LIBRARY: &str = "--lib";

/// The files in which a project names its compiler. The one that goes first wins where both stand.
const TOOLCHAINS: [&str; 2] = ["rust-toolchain", "rust-toolchain.toml"];
/// How many bytes they may take together.
const MOST_NAMED: u64 = 64 * 1024;

/// The variable by which a stable compiler takes what is meant for a nightly one, and cargo too.
const UNSTABLE: &str = "RUSTC_BOOTSTRAP";

/// The variable by which cargo starts a program in the place of the compiler.
const WRAPPER: &str = "RUSTC_WORKSPACE_WRAPPER";

/// The file in which cargo writes down each package of a workspace.
const LOCK: &str = "Cargo.lock";
/// The most bytes of it that are read.
const MOST_LOCK: u64 = 16 * 1024 * 1024;
/// What is said of one of ours that lacks what a `Cargo.toml` asks for.
const BEHIND: &str = "error: its Cargo.lock is behind its Cargo.toml";
/// The file in a build's folder that stands while what is built there may come of files that a build script wrote into a copy
/// that is gone: cargo takes such a script for done, so all are to run again.
const AGAIN: &str = "again";

/// Why a repository gave no facts.
#[derive(Debug, thiserror::Error)]
pub enum CompileError {
    /// The code does not compile, or git or cargo gave no answer.
    #[error(transparent)]
    Run(Refused),
    /// The compiling of other people's code gave nothing. It ran by itself, so their code ended it, by a bound of the fence
    /// too.
    #[error(transparent)]
    Theirs(Refused),
    /// Cargo has nothing to compile there.
    #[error(transparent)]
    Nothing(#[from] NoWorkspace),
    /// The facts are there, and no index comes of them.
    #[error(transparent)]
    Index(#[from] BuildError),
    /// Cargo told the workspace's members in another form.
    #[error("the answer of `cargo metadata`: {0}")]
    Metadata(#[from] serde_json::Error),
    /// The parser was asked, or answered, in another form.
    #[error("what the parser says of the files that no crate names: {0}")]
    Parsed(#[source] serde_json::Error),
    /// The manifests, which tell the edition of what the parser reads, take more than this program reads.
    #[error("its manifests take more than {} MB", MOST_TEXT >> 20)]
    Manifests,
    /// Cargo took a crate for built whose facts are not there. All is built anew the next time.
    #[error("no facts {} by the clippy of this program: its build is taken away, so run it again", .0.display())]
    NoFacts(PathBuf),
    /// The facts take more than the settings let them.
    #[error(
        "the facts of its crates take more than {0} MB, the `facts_mb` of the settings"
    )]
    TooMuch(u64),
    /// The code compiles in a fence alone, and there it does not.
    #[error(transparent)]
    Fenced(#[from] FencedError),
    /// The submodules that the commit names gave no answer.
    #[error(transparent)]
    Submodules(#[from] NoPart),
    /// It does not compile as it was built here.
    #[error("{}; {how}", why.sentence())]
    Lacking {
        /// What was said of it.
        why: Box<CompileError>,
        /// What the build went without, or how it differs from the project's own.
        how: String,
    },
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

impl From<CheckoutError> for CompileError {
    fn from(error: CheckoutError) -> CompileError {
        match error {
            CheckoutError::Git(refused) => refused.into(),
            CheckoutError::Io { path, source } => CompileError::Io { path, source },
        }
    }
}

impl From<RunError> for CompileError {
    fn from(error: RunError) -> CompileError {
        CompileError::Run(error.into())
    }
}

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

    /// Why the workspace that it was said of is not read, where the others may be; none where it stops them too.
    fn of_one_workspace(&self) -> Option<NoPart> {
        match self {
            CompileError::Run(refused) | CompileError::Theirs(refused) => {
                Some(refused.no_part())
            }
            CompileError::Parsed(_) => Some(NoPart::ForNow(self.to_string())),
            CompileError::Manifests | CompileError::Fenced(FencedError::Linked) => {
                Some(NoPart::InCommit(self.to_string()))
            }
            _ => None,
        }
    }

    /// Whether it is an error of the compiler or of cargo at a line of a file.
    fn names_a_place(&self) -> bool {
        match self {
            CompileError::Run(refused) | CompileError::Theirs(refused) => {
                refused.names_a_place
            }
            _ => false,
        }
    }

    /// Whether a package did not come, or a submodule.
    pub(crate) fn is_away(&self) -> bool {
        match self {
            CompileError::Run(refused) | CompileError::Theirs(refused) => {
                refused.fault == Fault::Away
            }
            CompileError::Lacking { why, .. } => why.is_away(),
            _ => false,
        }
    }

    /// Whether the commit itself gives no index, whenever it is tried: cargo refuses its manifests or its code, has nothing
    /// to compile, or takes more memory or folder than the fence lets it. Anything else may pass, such as a network
    /// that fails or, where people of ours wrote the code, a build that ran out of time. Another try at the code of others
    /// would let them keep this machine at work.
    pub fn lies_in_commit(&self) -> bool {
        match self {
            CompileError::Nothing(NoWorkspace::Run(
                RunError::TooMuch { .. } | RunError::PastBound(_),
            )) => true,
            CompileError::Run(refused) | CompileError::Theirs(refused) => {
                !refused.may_pass()
            }
            CompileError::TooMuch(_) | CompileError::Manifests => true,
            CompileError::Lacking { why, .. } => why.lies_in_commit(),
            CompileError::Submodules(why) => matches!(why, NoPart::InCommit(_)),
            CompileError::Nothing(nothing) => !matches!(nothing, NoWorkspace::Run(_)),
            _ => false,
        }
    }
}

/// Whose fault it is that cargo refused, by the step that it was at and by its messages.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fault {
    /// The commit's, whenever it is tried.
    Commit,
    /// Nobody's: the commit's own `.gitignore` keeps out what it needs, whenever it is tried.
    Ignored,
    /// The commit's, which uses what only a nightly takes.
    Nightly,
    /// Nobody's that is known: a package did not come, which another try may get.
    Away,
    /// This machine's, which another try may find mended.
    Machine,
}

/// Why a step of a build gave nothing.
#[derive(Debug, thiserror::Error)]
#[error("{error}")]
pub struct Refused {
    /// What the program that ran it said.
    error: RunError,
    fault: Fault,
    /// Whether the compiler names a line of a file for its first error.
    names_a_place: bool,
}

/// A program that tells nothing of the code, such as git, or one that a bound ended.
impl From<RunError> for Refused {
    fn from(error: RunError) -> Refused {
        let fault = match error {
            RunError::TooMuch { .. } | RunError::PastBound(_) => Fault::Commit,
            _ => Fault::Machine,
        };
        Refused {
            error,
            fault,
            names_a_place: false,
        }
    }
}

impl Refused {
    /// Cargo's word for a package that asks for a login, which builds have none of.
    const NO_KEY: Wording = Wording::new(
        "failed to authenticate",
        "cargo ends with 101 for each package that it does not get",
    );

    /// Cargo's word for a package that did not come by ssh, which takes a key of everybody. Where no connection comes about, it
    /// never asks for one.
    const BY_SSH: Wording = Wording::new(
        "unable to update ssh://",
        "cargo ends with 101 for each package that it does not get",
    );

    /// How the system tells that the disk is full.
    const FULL: Wording = Wording::new(
        "No space left on device",
        "the compiler tells it as an error of its own, without a code",
    );

    /// A step of cargo that ended as `error`, by the `fault` that the step tells; one that a bound ended goes by that.
    fn of(error: RunError, fault: Fault) -> Refused {
        match error {
            RunError::Failed { .. } => Refused {
                error,
                fault,
                names_a_place: false,
            },
            error => error.into(),
        }
    }

    /// The compiling, where the packages are there already, of which the compiler tells the first `error`. Without one, and
    /// where no build script failed, something ended the compiler.
    fn compiling(
        refused: RunError,
        error: Option<&CodeError<'_>>,
        is_script: bool,
    ) -> Refused {
        let names_a_place = error.is_some_and(|error| error.names_a_place);
        let is_full = !names_a_place && Refused::FULL.is_in(&refused.to_string());
        let fault = match error {
            Some(error) if error.asks_for_nightly => Fault::Nightly,
            _ if is_full => Fault::Machine,
            None if !is_script => Fault::Machine,
            _ => Fault::Commit,
        };
        Refused {
            names_a_place,
            ..Refused::of(refused, fault)
        }
    }

    /// The same of code of others, which is compiled once: they choose what that costs. A fetch costs little.
    fn of_others(self) -> Refused {
        Refused {
            fault: match self.fault {
                Fault::Machine => Fault::Commit,
                fault => fault,
            },
            ..self
        }
    }

    /// Why the part that it was to read is missing.
    fn no_part(&self) -> NoPart {
        let why = self.first_error();
        match self.fault {
            Fault::Away | Fault::Machine => NoPart::ForNow(why),
            Fault::Ignored => NoPart::Ignored(why),
            Fault::Commit | Fault::Nightly => NoPart::InCommit(why),
        }
    }

    /// Whether the same commit may be read at another time.
    fn may_pass(&self) -> bool {
        matches!(self.fault, Fault::Away | Fault::Machine)
    }

    /// The first error that it wrote, with its place in the code or the last of its causes; else why there was no answer.
    fn first_error(&self) -> String {
        let RunError::Failed { stderr, .. } = &self.error else {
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
        let needs_key =
            |line: &&str| Refused::NO_KEY.is_in(line) || Refused::BY_SSH.is_in(line);
        if causes.iter().any(needs_key)
            && let Some(package) = error.split('`').nth(1)
        {
            return format!(
                "error: the package `{package}` needs a key, and builds here have none"
            );
        }
        // Of a program that failed, its own words say more than how it ended.
        match causes.of_script().or(causes.innermost()) {
            Some(cause) => format!("{error}: {}", cause.trim()),
            None => error.to_owned(),
        }
    }
}

/// What cargo says of a crate that it built or found built, among the lines of its messages.
#[derive(Debug, Deserialize)]
pub(crate) struct Message {
    reason: String,
    package_id: Option<String>,
    manifest_path: Option<PathBuf>,
    target: Option<Built>,
    profile: Option<Profile>,
    #[serde(default)]
    filenames: Vec<PathBuf>,
    /// Where a build script that ran writes what it makes.
    out_dir: Option<PathBuf>,
    /// What the compiler says of the crate.
    message: Option<Remark>,
}

#[derive(Debug, Deserialize)]
struct Remark {
    level: String,
    message: String,
    /// The lint or the error that it is of.
    code: Option<Code>,
    rendered: Option<String>,
    /// The places that it is about; an error in the code has one.
    #[serde(default)]
    spans: Vec<Span>,
    /// What it adds to that, a rewrite too.
    #[serde(default)]
    children: Vec<Beside>,
}

/// The name of a lint, or the number of an error.
#[derive(Debug, Deserialize)]
struct Code {
    code: String,
}

/// An error that the compiler finds in a crate.
#[derive(Clone, Copy, Debug)]
pub(crate) struct CodeError<'m> {
    /// The crate's first file.
    file: &'m Path,
    /// It as it is shown.
    shown: &'m str,
    /// Whether it names a line of a file.
    names_a_place: bool,
    /// Whether a stable compiler refuses there what a nightly takes.
    pub(crate) asks_for_nightly: bool,
}

/// A line's remark as the compiler wrote it. The line around it names the folder of the build, another one each time.
#[derive(Debug, Deserialize)]
struct Verbatim<'l> {
    #[serde(borrow)]
    message: &'l RawValue,
}

/// What the compiler adds to a remark.
#[derive(Debug, Deserialize)]
struct Beside {
    #[serde(default)]
    spans: Vec<Span>,
}

/// A place that it speaks of.
#[derive(Debug, Deserialize)]
struct Span {
    /// Its file.
    file_name: String,
    /// How sure the compiler is of the rewrite that it offers there.
    suggestion_applicability: Option<String>,
}

impl Message {
    /// The number of the error that a stable compiler gives for what only a nightly takes.
    const FOR_NIGHTLY: &str = "E0554";

    /// The error that the compiler finds in the crate.
    pub(crate) fn error(&self) -> Option<CodeError<'_>> {
        let remark = self.message.as_ref()?;
        let is_error = remark.level.starts_with("error");
        let shown = remark.rendered.as_deref().filter(|_| is_error)?;
        let code = remark.code.as_ref();
        Some(CodeError {
            file: &self.target.as_ref()?.src_path,
            shown,
            names_a_place: !remark.spans.is_empty(),
            asks_for_nightly: code.is_some_and(|code| code.code == Message::FOR_NIGHTLY),
        })
    }

    /// The packages of which cargo compiled the build script and has no message that it ran: it failed, or one that it waits
    /// for did.
    pub(crate) fn unrun(messages: &[Message]) -> BTreeSet<&str> {
        let built = messages.iter().filter(|one| one.is_script());
        let ran = messages
            .iter()
            .filter(|one| one.reason == "build-script-executed");
        let ran: BTreeSet<&str> =
            ran.filter_map(|one| one.package_id.as_deref()).collect();
        let built = built.filter_map(|one| one.package_id.as_deref());
        built.filter(|id| !ran.contains(id)).collect()
    }

    fn is_script(&self) -> bool {
        let built = self.target.as_ref();
        self.reason == "compiler-artifact"
            && built.is_some_and(|built| built.is("custom-build"))
    }

    /// What clippy says of the crate, as it is shown.
    fn remark(&self) -> Option<&str> {
        let remark = self.message.as_ref()?;
        let is_told = ["warning", "error"]
            .iter()
            .any(|level| remark.level.starts_with(level));
        let is_told = is_told && !remark.is_count();
        remark.rendered.as_deref().filter(|_| is_told)
    }

    /// Whether it is about a place in a file that `is` so.
    fn is_of_any(&self, is: impl Fn(&str) -> bool) -> bool {
        let mut spans = self.message.iter().flat_map(|remark| &remark.spans);
        spans.any(|span| is(&span.file_name))
    }

    /// The crate that it tells the end of, by its first file, and whether that was compiled with its tests.
    fn made(&self) -> Option<(&Path, bool)> {
        let built = self.target.as_ref()?;
        let made = self.reason == "compiler-artifact";
        let tests = self.profile.as_ref().is_some_and(|profile| profile.test);
        made.then_some((&*built.src_path, tests))
    }
}

impl Remark {
    /// Whether it counts those before it, which the compiler does at the end of a crate.
    fn is_count(&self) -> bool {
        self.code.is_none()
            && (self.message.ends_with(" emitted")
                || self.message.starts_with("aborting due to "))
    }

    /// Whether it offers a rewrite that is right as it is.
    fn is_offer(&self) -> bool {
        let mut spans = self.children.iter().flat_map(|beside| &beside.spans);
        spans.any(|span| {
            span.suggestion_applicability.as_deref() == Some("MachineApplicable")
        })
    }
}

#[derive(Debug, Deserialize)]
struct Profile {
    test: bool,
}

#[derive(Debug, Deserialize)]
struct Built {
    kind: Vec<String>,
    name: String,
    src_path: PathBuf,
    /// Whether cargo compiles it with its tests too.
    #[serde(default)]
    test: bool,
    /// The features without which cargo passes over it.
    #[serde(default, rename = "required-features")]
    needs: Vec<String>,
}

impl Built {
    fn is_library(&self) -> bool {
        self.kind
            .iter()
            .any(|kind| kind.ends_with("lib") || kind == "proc-macro")
    }

    fn made(&self) -> Made {
        let name = self.name.clone();
        match self {
            _ if self.is_library() => Made::Library,
            _ if self.is("test") => Made::Test(name),
            _ if self.is("example") => Made::Example(name),
            _ if self.is("bench") => Made::Bench(name),
            _ => Made::Program(name),
        }
    }

    fn is(&self, what: &str) -> bool {
        self.kind.iter().any(|kind| kind == what)
    }

    fn role(&self) -> Role {
        let is_beside = self.gives(Part::Beside) && !self.test;
        match self.is_library() {
            true => Role::Library,
            false if self.is("bin") => Role::Program,
            false if is_beside => Role::Beside,
            false => Role::Tests,
        }
    }

    /// Whether it gives `part` where cargo compiles it.
    fn gives(&self, part: Part) -> bool {
        match part {
            Part::Code => self.is_library() || self.is("bin"),
            Part::Tests => self.test && !self.is("custom-build") && !self.is("bench"),
            Part::Beside => self.is("example") || self.is("bench"),
        }
    }

    /// How [`Message::made`] tells of its `part`: cargo compiles a bench as a test.
    fn told(&self, part: Part) -> (&Path, bool) {
        let tests = part == Part::Tests || part == Part::Beside && self.is("bench");
        (&self.src_path, tests)
    }
}

/// What a crate gives to an index.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Part {
    /// The code of a library or a program.
    Code,
    /// The tests of one, or a test program.
    Tests,
    /// An example or a bench: no test run starts it.
    Beside,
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
    id: String,
    name: String,
    manifest_path: PathBuf,
    targets: Vec<Built>,
    /// What each of its features turns on.
    #[serde(default)]
    features: BTreeMap<String, Vec<String>>,
    /// Those of them that the settings turn on.
    #[serde(skip)]
    on: BTreeSet<String>,
    #[serde(default)]
    dependencies: Vec<Dependency>,
}

/// A package that another one uses.
#[derive(Debug, Deserialize)]
struct Dependency {
    /// Its folder, where it lies on this machine.
    path: Option<PathBuf>,
}

impl Metadata {
    /// What cargo says of the workspace of the folder `at`, asked with `words` too.
    fn of(
        at: &Path,
        words: &[&str],
        env: &Env,
        runner: &dyn CommandRunner,
    ) -> Result<Metadata, CompileError> {
        let asked = ["cargo", "metadata", "--format-version=1"];
        let words = asked.iter().chain(words).map(|word| (*word).to_owned());
        let command = Command::new(words, ASK).cwd(at).env(env.clone());
        let told = runner.run(&command)?.checked()?.stdout;
        Ok(serde_json::from_slice(&told)?)
    }
}

impl Package {
    /// Whether its features that are on by themselves and by the settings are all that `built` needs.
    fn compiles(&self, built: &Built) -> bool {
        let mut on = BTreeSet::new();
        let mut open: Vec<&str> = self.on.iter().map(String::as_str).collect();
        open.push("default");
        while let Some(feature) = open.pop() {
            if on.insert(feature) {
                let more = self.features.get(feature).into_iter().flatten();
                open.extend(more.map(String::as_str));
            }
        }
        built.needs.iter().all(|need| on.contains(need.as_str()))
    }

    fn library(&self) -> Option<&Built> {
        self.targets.iter().find(|built| built.is_library())
    }

    /// Those of its crates that give `part` in a check of all and are not among the ones `made`: its folder where that is
    /// each of them, else the first file of each. An example is always told by itself.
    fn lacks(&self, made: &BTreeSet<(&Path, bool)>, part: Part) -> Vec<&Path> {
        let all = || {
            let each = self.targets.iter();
            each.filter(|built| built.gives(part) && self.compiles(built))
        };
        let missing: Vec<&Path> = all()
            .filter(|built| !made.contains(&built.told(part)))
            .map(|built| &*built.src_path)
            .collect();
        let whole = !missing.is_empty() && missing.len() == all().count();
        match self.manifest_path.parent() {
            Some(folder) if whole && part != Part::Beside => vec![folder],
            _ => missing,
        }
    }
}

/// Why cargo refused a workspace, crate by crate.
struct Faults<'f> {
    /// What it said of the whole.
    whole: &'f Refused,
    /// Whether other people wrote the code, so that nothing but that is told.
    others: bool,
    /// The first error of each crate, by its first file.
    each: BTreeMap<&'f Path, CodeError<'f>>,
    /// The crates that were compiled, as [`Message::made`] tells of them.
    made: &'f BTreeSet<(&'f Path, bool)>,
    packages: &'f [Package],
    /// Those of which a build script did not run, by cargo's ids.
    scripts: BTreeSet<&'f str>,
}

impl Faults<'_> {
    /// Why `part` of `package` is missing, its folder or the first file of a crate.
    fn why(&self, package: &Package, part: &Path) -> NoPart {
        let own = match self.others {
            true => None,
            false => self.of(package, part),
        };
        match (own, &self.whole.error) {
            (Some(own), RunError::Failed { program, code, .. }) => {
                let (shown, error) = match &own {
                    Own::Code(error) => (error.shown, Some(error)),
                    Own::Cargo(shown) => (*shown, None),
                };
                let refused = RunError::Failed {
                    program: program.clone(),
                    code: *code,
                    stderr: shown.to_owned(),
                };
                Refused::compiling(refused, error, self.scripts.contains(&*package.id))
                    .no_part()
            }
            _ => self.whole.no_part(),
        }
    }

    /// The error of the crate itself, else of what it needs; none where that is a package from elsewhere.
    fn of(&self, package: &Package, part: &Path) -> Option<Own<'_>> {
        let is_whole = package.manifest_path.parent() == Some(part);
        let targets = package.targets.iter();
        let mut code = targets.clone().filter(|built| built.gives(Part::Code));
        let own = match is_whole {
            true => code.find_map(|built| self.each.get(&*built.src_path)),
            false => self.each.get(part),
        };
        own.copied()
            .map(Own::Code)
            .or_else(|| self.ended(package))
            .or_else(|| self.of_needed(package))
            .or_else(|| {
                let mut targets = targets;
                let own = targets.find_map(|built| self.each.get(&*built.src_path));
                own.copied().map(Own::Code)
            })
    }

    /// The error of the first library that `package` needs, itself or through others, and that was not compiled.
    fn of_needed(&self, package: &Package) -> Option<Own<'_>> {
        let mut seen = BTreeSet::new();
        let mut open = vec![package];
        while let Some(package) = open.pop() {
            for folder in package
                .dependencies
                .iter()
                .filter_map(|one| one.path.as_ref())
            {
                let mut packages = self.packages.iter();
                let is_there =
                    |one: &&Package| one.manifest_path.parent() == Some(&**folder);
                let Some(needed) = packages.find(is_there) else {
                    continue;
                };
                let Some(library) = needed.library() else {
                    continue;
                };
                let is_made = self.made.contains(&(&*library.src_path, false));
                if is_made || !seen.insert(folder) {
                    continue;
                }
                let own = self.each.get(&*library.src_path).copied().map(Own::Code);
                if let Some(own) = own.or_else(|| self.ended(needed)) {
                    return Some(own);
                }
                open.push(needed);
            }
        }
        None
    }

    /// What cargo says of `package` where the compiler tells no error of it: its build script failed, or something ended the
    /// compiler.
    fn ended(&self, package: &Package) -> Option<Own<'_>> {
        let RunError::Failed { stderr, .. } = &self.whole.error else {
            return None;
        };
        let mut targets = package.targets.iter();
        if targets.any(|built| self.each.contains_key(&*built.src_path)) {
            return None;
        }
        stderr.error_of(&package.name).map(Own::Cargo)
    }
}

/// Why a crate was not compiled.
enum Own<'f> {
    /// The compiler finds an error in it, or in one that it needs.
    Code(CodeError<'f>),
    /// Cargo tells it.
    Cargo(&'f str),
}

/// A workspace of the checkout as cargo takes it.
struct Workspace {
    /// Its own folder.
    folder: PathBuf,
    /// The checkout's folder, by the path without links, as cargo names files.
    code: PathBuf,
    /// The packages whose crates cargo has the program compile, each by its id.
    members: Vec<String>,
    /// The same, with their crates.
    packages: Vec<Package>,
    /// What its build scripts wrote beside the sources.
    differing: Differing,
    /// How long a step may take.
    longest: Duration,
}

impl Workspace {
    /// Where in the checkout `file` lies.
    fn within<'f>(&self, file: &'f Path) -> Option<&'f str> {
        file.strip_prefix(&self.code).ok()?.to_str()
    }

    /// Whether `file` stands in the repository as it was compiled, and then names it from there on: the compiler names files
    /// from the workspace's folder on.
    fn is_ours(&self, file: &mut String) -> bool {
        let ours = self.within(&self.folder.join(&*file)).map(str::to_owned);
        let ours = ours.filter(|ours| !self.differing.holds(ours));
        ours.map(|ours| *file = ours).is_some()
    }

    /// The words that turn on for cargo what the settings do, each with its package: cargo refuses a feature that no member
    /// has, and an older resolver goes by a bare name for the package of the folder alone.
    fn features(&self) -> Vec<String> {
        let each = self.packages.iter().flat_map(|package| {
            let on = package.on.iter();
            on.map(|name| format!("--features={}/{name}", package.name))
        });
        each.collect()
    }

    /// Turns on those of `features` that a member has, and takes them out of the `unknown`.
    fn turn_on(&mut self, features: &BTreeSet<Feature>, unknown: &mut BTreeSet<Feature>) {
        for package in &mut self.packages {
            for name in package.features.keys() {
                for feature in features.iter().filter(|one| one.is(&package.name, name)) {
                    package.on.insert(name.clone());
                    unknown.remove(feature);
                }
            }
        }
    }

    /// The files of the build scripts that a compile here may run and that stand in the repository, those of packages outside
    /// the workspace too.
    fn scripts(
        &self,
        env: &Env,
        runner: &dyn CommandRunner,
    ) -> Result<Vec<String>, CompileError> {
        let features = self.features();
        let features = features.iter().map(String::as_str);
        let words: Vec<&str> = ["--locked"].into_iter().chain(features).collect();
        let told = Metadata::of(&self.folder, &words, env, runner)?;
        let built = told.packages.iter().flat_map(|package| &package.targets);
        let scripts = built.filter(|built| built.is("custom-build"));
        Ok(scripts
            .filter_map(|script| self.within(&script.src_path).map(str::to_owned))
            .collect())
    }

    /// Whether a build script wrote `file` anew, which the compiler names from the workspace's folder on.
    fn is_changed(&self, file: &str) -> bool {
        self.within(&self.folder.join(file))
            .is_some_and(|file| self.differing.holds(file))
    }

    /// A file of the commit that a build script wrote anew and of which `facts` tell; none where they tell of the commit's
    /// own text alone.
    fn changed_in(&self, facts: &Facts) -> Option<&str> {
        let mut files = facts.files.iter().filter_map(|file| {
            self.differing
                .changed
                .get(self.within(&self.folder.join(file))?)
        });
        files.next().map(String::as_str)
    }

    /// The build script of our package with cargo's `id`, with the package's folder, as if nothing were known of what it
    /// says and prints; none where that has none.
    fn script_of(&self, id: &str) -> Option<(String, Script)> {
        let package = self.packages.iter().find(|package| package.id == id)?;
        let built = package.targets.iter().find(|one| one.is("custom-build"))?;
        let folder = self.within(package.manifest_path.parent()?)?;
        let script = Script {
            package: package.name.clone(),
            file: self.within(&built.src_path)?.to_owned(),
            spoken: Spoken::default(),
            again: Again::Untold,
        };
        Some((folder.to_owned(), script))
    }

    /// Where `path`, which a script of the package in `folder` printed, leads in the repository; none outside of it.
    fn led(&self, folder: &str, path: &str) -> Option<String> {
        match Path::new(path).is_absolute() {
            true => Ids::led("", self.within(Path::new(path))?),
            false => Ids::led(folder, path),
        }
    }

    /// Leaves in `facts` only what stands in our files, but for its items.
    fn keeps_ours(&self, facts: &mut Facts) {
        let ours = |file: &mut String| self.is_ours(file);
        facts.files.retain_mut(ours);
        facts.left_out.retain_mut(|item| ours(&mut item.file));
        facts.finds.retain_mut(|find| ours(&mut find.file));
        facts.free.retain_mut(|free| ours(&mut free.file));
        facts.shapes.retain_mut(|of| ours(&mut of.file));
        facts.runs.retain_mut(|run| ours(&mut run.file));
        facts.values.retain_mut(|one| ours(&mut one.file));
    }

    /// Tells in `compiled` which crates were not made, each by its own of the `faults`; false where none was made.
    fn tell_missing(&self, faults: &Faults<'_>, compiled: &mut Compiled) -> bool {
        let made = faults.made;
        // A build script alone gives no code.
        let mut each = self
            .packages
            .iter()
            .flat_map(|package| &package.targets)
            .filter(|built| !built.is("custom-build"));
        if !each.any(|built| made.contains(&(&*built.src_path, false))) {
            return false;
        }
        for package in &self.packages {
            let code = package.lacks(made, Part::Code);
            let is_whole = code.first().copied() == package.manifest_path.parent();
            let rest = |part| match is_whole {
                // All else of it needs its code.
                true => Vec::new(),
                false => package.lacks(made, part),
            };
            let (tests, beside) = (rest(Part::Tests), rest(Part::Beside));
            for (parts, into) in [
                (code, &mut compiled.unread),
                (tests, &mut compiled.no_tests),
                (beside, &mut compiled.beside),
            ] {
                into.extend(parts.into_iter().filter_map(|part| {
                    let place = self.within(part)?.to_owned();
                    Some((place, faults.why(package, part)))
                }));
            }
        }
        true
    }

    /// The manifests that the commit lacks of packages that one of it needs, each to stand in a folder that it names.
    fn lacking(&self) -> Vec<PathBuf> {
        let needed = self.packages.iter().flat_map(|one| &one.dependencies);
        let manifests =
            needed.filter_map(|one| Some(one.path.as_ref()?.join("Cargo.toml")));
        manifests.filter(|manifest| !manifest.exists()).collect()
    }

    /// Whose fault it is that cargo did not get its packages, where `copy` is that of the commit.
    fn unfetched(
        &self,
        copy: &Copy,
        runner: &dyn CommandRunner,
    ) -> Result<Fault, RunError> {
        let lacking = self.lacking();
        if lacking.is_empty() {
            return Ok(Fault::Away);
        }
        // One outside of the repository is none that a `.gitignore` of it keeps out.
        let ours: Option<BTreeSet<&str>> = lacking
            .iter()
            .map(|manifest| self.within(manifest))
            .collect();
        let is_ignored = match ours {
            Some(ours) => copy.are_ignored(&ours, runner)?,
            None => false,
        };
        Ok(match is_ignored {
            true => Fault::Ignored,
            false => Fault::Commit,
        })
    }

    /// The folders of the packages that each package names as its own dependencies, by its folder; none of one that lies
    /// outside of the repository.
    fn uses(&self) -> BTreeMap<String, BTreeSet<String>> {
        let own = |folder: &Path| self.within(folder).map(str::to_owned);
        let packages = self.packages.iter().filter_map(|package| {
            let folder = own(package.manifest_path.parent()?)?;
            let uses = package.dependencies.iter();
            let uses = uses.filter_map(|one| own(one.path.as_deref()?));
            Some((folder, uses.collect()))
        });
        packages.collect()
    }

    /// Whether each library, program and test is among the ones `made`.
    fn is_all_but_beside(&self, made: &BTreeSet<(&Path, bool)>) -> bool {
        let parts = [Part::Code, Part::Tests];
        let mut each = self.packages.iter();
        each.all(|package| {
            parts
                .into_iter()
                .all(|part| package.lacks(made, part).is_empty())
        })
    }

    /// Those that cargo passed over for want of a feature, by their first files, each with the features.
    fn off(&self, made: &BTreeSet<(&Path, bool)>) -> BTreeMap<String, String> {
        let off = self.packages.iter().flat_map(|package| {
            let targets = package.targets.iter();
            targets.filter(|built| {
                let is_made = |tests| made.contains(&(&*built.src_path, tests));
                !package.compiles(built) && !is_made(true) && !is_made(false)
            })
        });
        off.filter_map(|built| {
            let needs: Vec<String> =
                built.needs.iter().map(|one| format!("`{one}`")).collect();
            Some((self.within(&built.src_path)?.to_owned(), needs.join(", ")))
        })
        .collect()
    }

    /// What `cargo check` of the `targets` says of each crate. One that does not compile leaves those that do without it.
    fn check(
        &self,
        targets: &[&str],
        env: &Env,
        runner: &dyn CommandRunner,
    ) -> Result<Done, RunError> {
        let words = [
            "cargo",
            "check",
            "--workspace",
            "--locked",
            "--keep-going",
            "--message-format=json",
        ];
        let argv = words.iter().chain(targets).map(|word| (*word).to_owned());
        let argv = argv.chain(self.features());
        let command = Command::new(argv, self.longest)
            .cwd(&self.folder)
            .env(env.clone());
        runner.run(&command)
    }
}

impl Brought {
    /// `why` nothing of `whose` code was read, with the submodules that it was built without and the `other` compiler that
    /// the project names.
    fn lacking(
        &self,
        why: CompileError,
        whose: Whose,
        other: Option<String>,
    ) -> CompileError {
        if !matches!(why, CompileError::Run(_) | CompileError::Theirs(_)) {
            return why;
        }
        let without = self.without(whose.is_others());
        let how = without.map(|without| format!("it was built without {without}"));
        let how: Vec<String> = how.into_iter().chain(other).collect();
        match how.is_empty() {
            true => why,
            false => CompileError::Lacking {
                why: Box::new(why),
                how: how.join("; "),
            },
        }
    }
}

/// Where cargo keeps what a build script printed, beside the folder of what it made: as 1.100 lays it out, and as older ones do.
const PRINTED: [&str; 2] = ["run/stdout", "output"];

/// What cargo runs a build script again for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Again {
    /// Any file of its package: it printed nothing of that.
    ForItsPackage,
    /// The files and folders at these paths of the repository, which it printed; none where it named a variable alone.
    For(BTreeSet<String>),
    /// What it printed is not there.
    Untold,
}

/// The build script of a package.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Script {
    /// The package.
    pub(crate) package: String,
    /// Its file, by its path in the repository.
    pub(crate) file: String,
    /// What its code says.
    pub(crate) spoken: Spoken,
    /// What it runs again for.
    pub(crate) again: Again,
}

/// The facts of a repository at a commit.
#[derive(Debug, Default)]
pub struct Compiled {
    /// Those of each crate, by what it was compiled from.
    pub(crate) facts: BTreeMap<Target, Vec<Facts>>,
    /// Those of the build scripts, for the lints alone: each has a `main`, which is no entry point of its package.
    pub(crate) scripts: Vec<Facts>,
    /// The build script of each package that has one, by the package's folder.
    pub(crate) builds: BTreeMap<String, Script>,
    /// The package of each crate without facts, by the crate's name: most are another repository's.
    pub(crate) packages: BTreeMap<String, String>,
    /// The packages in the repository that are no members of its workspace, by their folders: their crates have no facts.
    pub(crate) outside: BTreeMap<String, String>,
    /// The crates of other people that lead to a socket, by what the `Cargo.lock` of each workspace says, under the
    /// workspace's folder.
    pub(crate) leads: BTreeMap<String, BTreeSet<String>>,
    /// The folders of the packages that each package names as its own dependencies, by its folder.
    pub(crate) uses: BTreeMap<String, BTreeSet<String>>,
    /// The functions that a build script writes, by their paths: they stand in no file of the repository.
    pub(crate) written: BTreeSet<String>,
    /// Why no test was read, by the folder of each package or workspace whose tests do not compile, or by the first file of
    /// one crate of them.
    pub(crate) no_tests: BTreeMap<String, NoPart>,
    /// Why nothing was read of a workspace or a package, by its folder, or of one crate, by its first file.
    pub(crate) unread: BTreeMap<String, NoPart>,
    /// The same of a workspace beside one that was read, by its folder.
    pub(crate) apart: BTreeMap<String, NoPart>,
    /// Why an example or a bench was not read, by its first file.
    pub(crate) beside: BTreeMap<String, NoPart>,
    /// What cargo passes over while a feature is off, by its first file, with the features that it needs.
    pub(crate) off: BTreeMap<String, String>,
    /// The features that the settings turn on and no package has; none where a workspace was not read, which may have them.
    pub(crate) unknown: BTreeSet<Feature>,
    /// What clippy says of the crates of its workspaces.
    pub(crate) said: Remarks,
    /// What it says of the workspace at the root alone, once that one was read.
    root: Option<Looked>,
    /// Which other compiler the project names, where a part was not read by this one.
    pub(crate) other_rust: Option<String>,
    /// What stands in the files that no crate names; none where each is named.
    pub(crate) parsed: Option<Parsed>,
    /// Why these were not read.
    pub(crate) unparsed: Option<NoPart>,
    /// The code of the functions of each crate.
    pub(crate) flows: Flows,
    /// The folder in which their files lie.
    pub(crate) staged: Option<PathBuf>,
    /// Whether other people wrote all of this.
    pub(crate) others: bool,
}

/// What clippy says of workspaces.
#[derive(Clone, Debug)]
struct Looked {
    said: Remarks,
    /// Whether nothing that may pass kept a part from being looked at.
    is_whole: bool,
}

impl Looked {
    /// The same, with why each of `parts` was not looked at.
    fn and(mut self, parts: &BTreeMap<String, NoPart>) -> Looked {
        for (place, why) in parts {
            match why {
                NoPart::InCommit(why) | NoPart::Ignored(why) => {
                    self.said.unread.insert(format!("`{place}`: {why}"));
                }
                _ => self.is_whole = false,
            }
        }
        self
    }
}

impl Compiled {
    /// What clippy says of the commit; none where other people wrote it, or where something that may pass kept a part from
    /// being looked at and nothing is said of the rest. `cargo clippy` at the root looks at the workspace there alone, so with
    /// that one read what is said of another one stands beside. One of which nothing was read is told there only by an error
    /// with a place in its files: else it may need what no commit holds, and the index names it as a gap.
    pub(crate) fn remarks(&self) -> Option<Remarks> {
        let Looked { said, is_whole } = match &self.root {
            Some(root) => Looked {
                said: root.said.clone().with_beside(self.looked().said),
                is_whole: root.is_whole,
            },
            None => self.looked().and(&self.apart),
        };
        (!self.others && (is_whole || !said.is_clean())).then_some(said)
    }

    /// What clippy says of all its workspaces but those `apart`.
    fn looked(&self) -> Looked {
        let looked = Looked {
            said: self.said.clone(),
            is_whole: true,
        };
        let parts = [&self.unread, &self.no_tests, &self.beside];
        parts.into_iter().fold(looked, Looked::and)
    }

    /// Of how many crates it has the facts.
    fn crates(&self) -> usize {
        self.facts.values().map(Vec::len).sum()
    }

    /// Takes in those of another workspace.
    fn join(&mut self, more: Compiled) {
        for (target, facts) in more.facts {
            self.facts.entry(target).or_default().extend(facts);
        }
        self.scripts.extend(more.scripts);
        self.builds.extend(more.builds);
        self.packages.extend(more.packages);
        self.outside.extend(more.outside);
        self.leads.extend(more.leads);
        self.uses.extend(more.uses);
        self.written.extend(more.written);
        self.no_tests.extend(more.no_tests);
        self.unread.extend(more.unread);
        self.beside.extend(more.beside);
        self.off.extend(more.off);
        self.flows.extend(more.flows);
        self.said.join(more.said);
    }
}

/// What one try at a workspace gave.
struct Read {
    /// The workspace's own folder.
    folder: PathBuf,
    compiled: Compiled,
    /// How many bytes of facts may still be read after it.
    room: u64,
    /// Whether some of it asks for a nightly and was not read.
    asks_for_nightly: bool,
    /// The incremental folders that it names.
    kept: Kept,
}

/// A build under way.
pub(crate) struct SoFar {
    /// When it began.
    began: Instant,
    /// The workspaces that are compiled, each by its folder.
    done: BTreeSet<PathBuf>,
    /// What the project said of cargo and of the compiler, which a fence leaves out of the checkout.
    left: Left,
    /// How many bytes of facts it may still read.
    room: u64,
    /// Where it lays the code of functions; none where that is not asked for.
    staging: Option<Staging>,
    /// The features of the settings that no package has yet.
    unknown: BTreeSet<Feature>,
    /// The incremental folders that the next build takes up.
    kept: Kept,
    /// The copy in which it compiles.
    copy: Copy,
    /// Whether all build scripts are to run again.
    again: bool,
    /// Whether one wrote beside its sources in this build.
    differed: bool,
    /// Whether a workspace was passed over, whose scripts may not have run.
    passed_over: bool,
    /// What they gave.
    compiled: Compiled,
}

/// The folders below a build's `incremental` that the next one takes up. Cargo names a crate anew where the clippy, the
/// compiler, a package that it uses or a setting is another one, and leaves the folder of the name before.
#[derive(Default)]
struct Kept {
    /// They, as the crates' facts name them.
    folders: BTreeSet<String>,
    /// The crates whose folders' names nothing tells: their facts name none, or no clippy read them.
    untold: BTreeSet<String>,
    /// The crates of each workspace that was not read whole, by its folder: what did not compile now may with the next commit.
    broken: BTreeMap<PathBuf, BTreeSet<String>>,
    /// The folder of each workspace of which nothing was read, and whether it may be at another time.
    passed_over: BTreeMap<String, bool>,
    /// What cargo told of each workspace, a line for each part that it took.
    told: String,
}

impl Kept {
    /// Whether it is the folder `name`, which is `<crate>-<the compiler's mark>`.
    fn holds(&self, name: &str) -> bool {
        self.folders.contains(name)
            || name.rsplit_once('-').is_none_or(|(of, _)| {
                self.untold.contains(of)
                    || self.broken.values().any(|crates| crates.contains(of))
            })
    }
}

impl SoFar {
    /// Tells that nothing was read of the workspace of `folder`, and `why`. Before one was read it may be the one whose
    /// tests are run.
    fn leaves(&mut self, folder: String, why: NoPart) {
        self.kept.passed_over.insert(folder.clone(), why.may_pass());
        let into = match self.done.is_empty() {
            true => &mut self.compiled.unread,
            false => &mut self.compiled.apart,
        };
        into.insert(folder, why);
        self.passed_over = true;
    }
}

/// Whose code is compiled, and where: its build scripts and macros run with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Whose {
    /// A test's own, without a fence: not every system that runs the suites has one.
    #[cfg(feature = "test-helpers")]
    Ours,
    /// That of a repository whose changes are reviewed, in a fence of the system, within these bounds.
    Fenced(Bounds),
    /// The same where this program stands in a fence of its caller's, which is the only one around the build.
    Within(Bounds),
    /// Other people's, in the same fence: what they wrote is told by our own words, and their names are cut.
    Others(Bounds),
}

impl Whose {
    /// The bounds of its fence; none for a test's own code.
    pub(crate) fn bounds(self) -> Option<Bounds> {
        match self {
            #[cfg(feature = "test-helpers")]
            Whose::Ours => None,
            Whose::Fenced(bounds) | Whose::Within(bounds) | Whose::Others(bounds) => {
                Some(bounds)
            }
        }
    }

    /// Who keeps its programs from the rest of the machine.
    pub(crate) fn wall(self) -> Wall {
        match self {
            Whose::Within(_) => Wall::Callers,
            _ => Wall::Own,
        }
    }

    pub(crate) fn is_others(self) -> bool {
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
    /// The folder of that compiler, by its path without links, so that no program is looked up by its name to find it. Without
    /// it rustup is asked, by the rustc that `PATH` names.
    pub toolchain: Option<&'b Path>,
    /// The folder of the programs that read scripts, as [`crate::ScriptPrograms::place`] tells it.
    pub typescript: &'b Path,
    /// Whose code the clone holds.
    pub whose: Whose,
    /// What of this machine it starts and reads in the fence.
    pub opened: Opened<'b>,
    /// What the settings say of the repository's index.
    pub read_by: &'b ReadBy,
}

impl Build<'_> {
    /// Compiles `commit`, which the clone holds.
    pub fn run(
        &self,
        commit: &Sha,
        runner: &dyn CommandRunner,
    ) -> Result<Compiled, CompileError> {
        let compiled = self.run_in_copies(commit, runner);
        // The next build lays none before this one is away.
        if let Err(error) = Copy::of(self.folder).leave() {
            tracing::warn!(%error, "the copy that was compiled stays");
        }
        compiled
    }

    fn run_in_copies(
        &self,
        commit: &Sha,
        runner: &dyn CommandRunner,
    ) -> Result<Compiled, CompileError> {
        let Workspaces { each, linked } = Workspaces::of(self.clone, commit, runner)?;
        let began = Instant::now();
        let files = Files {
            clone: self.clone,
            commit,
            runner,
        };
        let brought = match linked {
            true => self.brought(&files, began)?,
            false => Brought::default(),
        };
        let copy = Copy::of(self.folder);
        if self.whose.bounds().is_some() {
            // What a build left running that was cut would write on in its copy.
            let folder = self.folder.canonicalize().map_err(io_at(self.folder))?;
            LeftIn(&folder).end().map_err(FencedError::from)?;
        }
        // Before git lays the next commit: that copy came from what the checkout holds now.
        copy.renew_changed(&copy.differing()?)?;
        files.lay_with(copy.checkout(), self.whose, &brought.held)?;
        let again = self.folder.join(AGAIN);
        let was_cut = again.try_exists().map_err(io_at(&again))?;
        fs::write(&again, "").map_err(io_at(&again))?;
        let mut so_far = SoFar {
            began,
            done: BTreeSet::new(),
            left: Left::default(),
            room: self.read_by.limits.facts(),
            staging: self
                .read_by
                .functions
                .then(|| Staging::fresh(self.folder, self.read_by.limits.facts()))
                .transpose()
                .map_err(io_at(self.folder))?,
            unknown: self.read_by.features.clone(),
            kept: Kept::default(),
            copy,
            again: was_cut,
            differed: false,
            passed_over: false,
            compiled: Compiled {
                others: self.whose.is_others(),
                ..Compiled::default()
            },
        };
        let mut first = None;
        for Root { folder, locked } in each {
            if let Some(bounds) = self.whose.bounds()
                && so_far.began.elapsed() >= bounds.time
            {
                let over = "the time for its Rust was over, the `part` of the settings"
                    .to_owned();
                // What is built of ours stays, and the next try goes on from there.
                let why = match self.whose.is_others() {
                    true => NoPart::InCommit(over),
                    false => NoPart::ForNow(over),
                };
                so_far.leaves(folder, why);
                continue;
            }
            // One that is not read is told as missing beside the others.
            let Err(why) = self.compile(&folder, locked, &mut so_far, runner) else {
                continue;
            };
            let Some(unread) = why.of_one_workspace() else {
                return Err(why);
            };
            // Another try may give the outermost, which holds the most.
            if so_far.done.is_empty()
                && first.is_none()
                && !why.lies_in_commit()
                && !why.is_away()
            {
                return Err(brought.lacking(why, self.whose, self.other_rust(&files)));
            }
            if !so_far.done.is_empty()
                && let NoPart::InCommit(told) = &unread
                && why.names_a_place()
            {
                let told = format!("`{folder}`: {told}");
                so_far.compiled.said.unread.insert(told);
            }
            first.get_or_insert_with(|| (folder.clone(), why));
            so_far.leaves(folder, unread);
        }
        if so_far.done.is_empty()
            && let Some((folder, why)) = first
        {
            if !why.lies_in_commit() {
                return Err(brought.lacking(why, self.whose, self.other_rust(&files)));
            }
            let why = brought.lacking(why, self.whose, None).sentence();
            so_far.compiled.unread.insert(folder, NoPart::InCommit(why));
        }
        match self.parse(&files, &mut so_far, runner) {
            Ok(parsed) => so_far.compiled.parsed = parsed,
            Err(why) => match why.of_one_workspace() {
                Some(unread) => so_far.compiled.unparsed = Some(unread),
                None => return Err(why),
            },
        }
        // Where a script writes beside its sources, or has not run since a build was cut, all run again the next time.
        if !so_far.again || was_cut && !so_far.differed && !so_far.passed_over {
            fs::remove_file(&again).map_err(io_at(&again))?;
        }
        let mut compiled = so_far.compiled;
        compiled.staged = so_far.staging.map(Staging::into_folder);
        if !so_far.passed_over {
            compiled.unknown = so_far.unknown;
        }
        // Where none was read, the commit that mends it takes up each folder.
        if !so_far.done.is_empty() {
            let locks = self.unread_locks(&so_far.kept, so_far.copy.checkout());
            let mut unread = compiled.unread.values().chain(compiled.apart.values());
            // Of a workspace that may be read at another time it is not known which incremental folders are its own.
            let is_settled = !unread.any(NoPart::may_pass);
            let kept =
                self.keep_packages(&so_far.kept, locks)
                    .and_then(|()| match is_settled {
                        true => self.keep_incremental(&so_far.kept),
                        false => Ok(()),
                    });
            if let Err(error) = kept {
                tracing::warn!(%error, "what no build takes up stays");
            }
        }
        let missing = [&compiled.unread, &compiled.apart, &compiled.no_tests];
        if missing.iter().any(|parts| !parts.is_empty()) {
            compiled.other_rust = self.other_rust(&files);
        }
        let facts = &compiled.facts;
        for leads in compiled.leads.values_mut() {
            leads.retain(|crate_name| {
                !facts.keys().any(|target| target.name == *crate_name)
            });
        }
        // What is outside of one workspace may be a member of another.
        compiled.outside.retain(|folder, package| {
            !facts.keys().any(|target| {
                target.package == *package && Path::new(&target.root).starts_with(folder)
            })
        });
        Ok(compiled)
    }

    /// The `Cargo.lock` of each workspace in `checkout` that was not read whole; none where one does not read that may be built
    /// at another time.
    fn unread_locks(&self, kept: &Kept, checkout: &Path) -> Option<Vec<Lock>> {
        let broken = kept.broken.keys().map(|folder| self.lock(folder));
        let passed_over = kept.passed_over.iter().filter_map(|(folder, may_pass)| {
            let lock = self.lock(&checkout.join(folder));
            (lock.is_some() || *may_pass).then_some(lock)
        });
        broken.chain(passed_over).collect()
    }

    /// Removes what earlier builds compiled of packages that have another name by now, with the checkouts of those from git, but
    /// for what the lock files of the `unread` workspaces name. All of it stays where these are not known.
    fn keep_packages(&self, kept: &Kept, unread: Option<Vec<Lock>>) -> io::Result<()> {
        let Some(unread) = unread else {
            return Ok(());
        };
        let folder = self.folder.canonicalize()?;
        let last = LastBuild {
            target: &folder.join("target"),
            profile: "debug",
            told: kept.told.as_bytes(),
        };
        last.stays_of_commits(&unread.iter().flat_map(Lock::of_no_registry).collect())?;
        last.checkouts_stay(&folder.join(STORE), &unread)
    }

    /// Removes the incremental folders of earlier builds but for those `kept`.
    fn keep_incremental(&self, kept: &Kept) -> io::Result<()> {
        let folder = self.folder.canonicalize()?.join("target/debug/incremental");
        // The code that was compiled writes there too, and a link of its would lead out of the folder.
        if !folder.exists() || folder.canonicalize()? != folder {
            return Ok(());
        }
        for entry in fs::read_dir(&folder)? {
            let entry = entry?;
            let name = entry.file_name();
            if name.to_str().is_some_and(|name| !kept.holds(name)) {
                fs::remove_dir_all(entry.path())?;
            }
        }
        Ok(())
    }

    /// That the project names another compiler for itself than the one that reads it; none where it names none, or says so in
    /// no plain word.
    fn other_rust(&self, files: &Files<'_>) -> Option<String> {
        #[derive(Deserialize)]
        struct File {
            toolchain: Named,
        }
        #[derive(Deserialize)]
        struct Named {
            channel: String,
        }
        let texts = files.texts_within(TOOLCHAINS, MOST_NAMED).ok()??;
        let text = TOOLCHAINS.iter().find_map(|file| texts.get(*file))?;
        // The older form is the name alone.
        let named = toml::from_str::<File>(text).map(|file| file.toolchain.channel);
        let named = named.unwrap_or_else(|_| text.trim().to_owned());
        let plain =
            |letter: char| letter.is_ascii_alphanumeric() || ".-".contains(letter);
        let ours = self.compiler.version();
        let is_other =
            named != "stable" && !format!("{ours}.").starts_with(&format!("{named}."));
        (is_other && named.len() <= 40 && named.chars().all(plain)).then(|| {
            format!("the project names Rust `{named}`, and Rust {ours} reads it here")
        })
    }

    /// The submodules that `files` name, fetched in the fence of a build that `began` where it needs one.
    fn brought(
        &self,
        files: &Files<'_>,
        began: Instant,
    ) -> Result<Brought, CompileError> {
        let folder = self.folder.canonicalize().map_err(io_at(self.folder))?;
        let fence = match self.whose.bounds() {
            None => None,
            Some(bounds) => {
                let within = (self.whose.wall(), bounds, began);
                let fence = Fence::around(&folder, Vec::new(), within, files.runner);
                Some(fence.map_err(FencedError::from)?)
            }
        };
        let store = Store::in_folder(&folder, fence.as_ref(), files.runner)?;
        Ok(store.brought(files)?)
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

    /// Compiles the workspace of `folder` too; nothing where it is one of those done. Where the commit holds no `Cargo.lock`
    /// of it, it is not `locked`: cargo then writes one to our checkout alone. One that asks for a nightly is compiled as by
    /// one, with the same compiler; where that gives no more, what a stable one read stays.
    fn compile(
        &self,
        folder: &str,
        locked: bool,
        so_far: &mut SoFar,
        runner: &dyn CommandRunner,
    ) -> Result<(), CompileError> {
        let stable = self.compile_as(false, (folder, locked), so_far, runner);
        let asks_for_nightly = match &stable {
            Ok(read) => read.as_ref().is_some_and(|read| read.asks_for_nightly),
            Err(CompileError::Run(refused) | CompileError::Theirs(refused)) => {
                refused.fault == Fault::Nightly
            }
            Err(_) => false,
        };
        let read = match asks_for_nightly {
            false => stable?,
            true => {
                let nightly = self.compile_as(true, (folder, locked), so_far, runner);
                match (stable, nightly) {
                    (Ok(Some(stable)), Ok(Some(nightly)))
                        if nightly.compiled.crates() > stable.compiled.crates() =>
                    {
                        Some(nightly)
                    }
                    (Ok(Some(stable)), _) => Some(stable),
                    (_, nightly) => nightly?,
                }
            }
        };
        if let Some(read) = read {
            if read.compiled.unread.is_empty() && read.compiled.no_tests.is_empty() {
                so_far.kept.broken.remove(&read.folder);
            }
            so_far.done.insert(read.folder);
            so_far.room = read.room;
            if folder.is_empty() {
                so_far.compiled.root = Some(read.compiled.looked());
            }
            so_far.compiled.join(read.compiled);
        }
        Ok(())
    }

    /// What it gives as by a `nightly`, or by a stable compiler; none where it is one of those done.
    fn compile_as(
        &self,
        nightly: bool,
        (folder, locked): (&str, bool),
        so_far: &mut SoFar,
        runner: &dyn CommandRunner,
    ) -> Result<Option<Read>, CompileError> {
        let at = self.code().join(folder);
        // Cargo writes a lock file here, and no script ran yet.
        let fenced = self.fenced(folder, so_far, runner)?;
        let outer = runner;
        let compiles = fenced
            .as_ref()
            .map(|fenced| fenced.step(Step::Compile, outer));
        let runner = compiles
            .as_ref()
            .map_or(outer, |steps| steps as &dyn CommandRunner);
        let mut env = self.env(fenced.as_ref(), outer)?;
        if nightly {
            env.0.insert(UNSTABLE.into(), "1".into());
        }
        let theirs = |error: CompileError| match error {
            CompileError::Run(refused) if self.whose.is_others() => {
                CompileError::Theirs(refused.of_others())
            }
            other => other,
        };
        let reads = fenced
            .as_ref()
            .map(|fenced| fenced.step(Step::Manifests, outer));
        let reads = reads
            .as_ref()
            .map_or(outer, |steps| steps as &dyn CommandRunner);
        let mut workspace = self.workspace(&at, &env, nightly, reads).map_err(theirs)?;
        if so_far.done.contains(&workspace.folder) {
            return Ok(None);
        }
        workspace.turn_on(&self.read_by.features, &mut so_far.unknown);
        let mut bare = env.clone();
        // Cargo asks the compiler for its version through it, and in the fetch no program of ours starts.
        bare.0.remove(OsStr::new(WRAPPER));
        let before = self.lock(&workspace.folder);
        // Not `--locked`: cargo tells a lock file that lacks what a manifest asks for by its words alone, so what it writes to
        // our checkout tells it.
        let fetch = ["cargo", "fetch"].map(str::to_owned);
        let fetch = Command::new(fetch, workspace.longest).cwd(&at).env(bare);
        let fetches = fenced.as_ref().map(|fenced| fenced.step(Step::Lock, outer));
        let fetches = fetches
            .as_ref()
            .map_or(outer, |steps| steps as &dyn CommandRunner);
        if let Err(refused) = fetches.run(&fetch).and_then(Done::checked) {
            let fault = workspace.unfetched(&so_far.copy, outer)?;
            return Err(theirs(CompileError::Run(Refused::of(refused, fault))));
        }
        if locked && !self.whose.is_others() && self.lock(&workspace.folder) != before {
            let refused = RunError::Failed {
                program: "cargo".to_owned(),
                code: None,
                stderr: BEHIND.to_owned(),
            };
            return Err(CompileError::Run(Refused::of(refused, Fault::Commit)));
        }
        // Cargo writes it to the workspace's root, which a package below another folder may name.
        if let Some(root) = workspace.within(&workspace.folder) {
            so_far.copy.hand_on(root, LOCK, MOST_LOCK)?;
        }
        let others = self.whose.is_others();
        let mut read = Read {
            folder: workspace.folder.clone(),
            compiled: Compiled {
                others,
                ..Compiled::default()
            },
            room: so_far.room,
            asks_for_nightly: false,
            kept: Kept::default(),
        };
        let crates = workspace.packages.iter().flat_map(|one| &one.targets);
        let crates = crates.map(|built| built.name.replace('-', "_")).collect();
        so_far.kept.broken.insert(workspace.folder.clone(), crates);
        let mut targets = TARGETS.to_vec();
        let mut built = workspace.packages.iter().flat_map(|one| &one.targets);
        targets.extend(built.any(Built::is_library).then_some(LIBRARY));
        let checked = self.check(&mut workspace, &targets, (&env, runner), so_far);
        let mut done = match checked.map_err(theirs)? {
            Ok(done) => done,
            // Without the tests the time may do.
            Err(refused) => {
                let done = self
                    .check(&mut workspace, &[], (&env, runner), so_far)
                    .and_then(|done| Ok(done?))
                    .map_err(theirs)?;
                let why = Refused::from(refused);
                let why = match others {
                    true => why.of_others(),
                    false => why,
                };
                let why = why.no_part();
                read.compiled.no_tests.insert(folder.to_owned(), why);
                done
            }
        };
        let said = mem::take(&mut done.stdout);
        let said = String::from_utf8_lossy(&said);
        so_far.kept.told.push_str(&said);
        let (lines, messages): (Vec<&str>, Vec<Message>) = said
            .lines()
            .filter_map(|line| Some((line, serde_json::from_str(line).ok()?)))
            .unzip();
        let made = messages.iter().filter_map(Message::made).collect();
        read.compiled.off = workspace.off(&made);
        let mut each = BTreeMap::new();
        for error in messages.iter().filter_map(Message::error) {
            each.entry(error.file).or_insert(error);
        }
        if !others && !done.succeeded() {
            // Cargo tells after them which crates did not compile.
            let mut told = messages
                .iter()
                .filter_map(Message::error)
                .map(|error| error.shown)
                .collect::<Vec<_>>()
                .join("\n");
            told.push('\n');
            done.stderr.splice(..0, told.into_bytes());
        }
        if let Err(refused) = done.checked() {
            let mut errors = messages.iter().filter_map(Message::error);
            let first = errors.clone().next();
            let mut scripts = Message::unrun(&messages);
            // One that cargo had no time to start failed at nothing.
            if let RunError::Failed { stderr, .. } = &refused {
                scripts.retain(|id| stderr.error_of(package(id)).is_some());
            }
            let refused =
                Refused::compiling(refused, first.as_ref(), !scripts.is_empty());
            let refused = match others {
                true => refused.of_others(),
                false => refused,
            };
            let asks = errors.any(|error| error.asks_for_nightly);
            // For an example alone the rest is not compiled in another way.
            read.asks_for_nightly =
                !nightly && asks && !workspace.is_all_but_beside(&made);
            let faults = Faults {
                whole: &refused,
                others,
                each,
                made: &made,
                packages: &workspace.packages,
                scripts,
            };
            if !workspace.tell_missing(&faults, &mut read.compiled) {
                return Err(theirs(CompileError::Run(refused)));
            }
        }
        let top = workspace.within(&workspace.folder);
        for (line, message) in lines.into_iter().zip(&messages) {
            let id = message.package_id.as_ref();
            if id.is_some_and(|id| workspace.members.contains(id))
                && let Some(text) = message.remark()
                && !message.is_of_any(|file| workspace.is_changed(file))
            {
                let said = &mut read.compiled.said;
                said.hear(text);
                if message.message.as_ref().is_some_and(Remark::is_offer)
                    && let Some(top) = top
                    && let Ok(Verbatim { message }) = serde_json::from_str(line)
                {
                    said.offer(top.as_ref(), message.get());
                }
            }
        }
        for message in messages {
            self.take(message, &workspace, &mut read, so_far.staging.as_mut())?;
        }
        // The next build compiles it both ways again, whichever is taken.
        so_far.kept.folders.append(&mut read.kept.folders);
        so_far.kept.untold.append(&mut read.kept.untold);
        let own = workspace.within(&workspace.folder).unwrap_or_default();
        let leads = self.leads(&workspace.folder);
        read.compiled
            .leads
            .extend(leads.map(|leads| (own.to_owned(), leads)));
        read.compiled.uses = workspace.uses();
        Ok(Some(read))
    }

    /// What `cargo check` of the `targets` says in a copy where no script ran yet. What the scripts wrote there beside the
    /// sources is noted before anything else happens: the files of the commit that they changed are new to the next compile,
    /// and all of them run again before it, since their files go with the copy.
    fn check(
        &self,
        workspace: &mut Workspace,
        targets: &[&str],
        (env, runner): (&Env, &dyn CommandRunner),
        so_far: &mut SoFar,
    ) -> Result<Result<Done, RunError>, CompileError> {
        let copy = &mut so_far.copy;
        if copy.has_run() {
            copy.fresh()?;
        }
        if so_far.again {
            for script in workspace.scripts(env, runner)? {
                copy.renew(&script)?;
            }
            copy.fresh()?;
        }
        copy.runs();
        let done = workspace.check(targets, env, runner);
        let differing = copy.differing()?;
        copy.renew_changed(&differing)?;
        so_far.differed |= !differing.is_empty();
        so_far.again |= so_far.differed;
        workspace.differing.join(differing);
        Ok(done)
    }

    /// Takes in the crate that `message` tells of.
    fn take(
        &self,
        message: Message,
        workspace: &Workspace,
        read: &mut Read,
        staging: Option<&mut Staging>,
    ) -> Result<(), CompileError> {
        let Some(id) = message.package_id else {
            return Ok(());
        };
        if message.reason == "build-script-executed" {
            if let Some((folder, script)) = workspace.script_of(&id)
                && let Some(made) = message.out_dir
            {
                let told = self.printed(&made, read)?;
                let again = told.map_or(Again::Untold, |told| {
                    told.asks_again(|path| workspace.led(&folder, path))
                });
                let known = read.compiled.builds.entry(folder).or_insert(script);
                known.again = again;
            }
            return Ok(());
        }
        let Some(built) = message.target else {
            return Ok(());
        };
        if message.reason != "compiler-artifact" {
            return Ok(());
        }
        let package = package(&id).to_owned();
        let name = built.name.replace('-', "_");
        // Cargo compiles the packages of folders alone in increments.
        if id.starts_with("path+") && !workspace.members.contains(&id) {
            read.kept.untold.insert(name.clone());
        }
        if built.kind.iter().any(|kind| kind == "custom-build") {
            // Cargo runs the driver for its members alone: the script of another package has no facts.
            let (file, facts) = self.told(message.filenames.first(), &name, read)?;
            let Some(mut facts) = facts else {
                return Ok(());
            };
            if let Some(root) = workspace.within(&built.src_path) {
                let code =
                    self.code_of([&name, &package, root], (&file, &facts), staging);
                read.compiled.flows.extend(code);
            }
            if let Some((folder, script)) = workspace.script_of(&id) {
                let known = read.compiled.builds.entry(folder).or_insert(script);
                for item in &facts.items {
                    known.spoken.add(&facts, item);
                }
            }
            workspace.keeps_ours(&mut facts);
            read.compiled.scripts.push(facts);
            return Ok(());
        }
        let into = &mut read.compiled;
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
        let (file, facts) = self.told(message.filenames.first(), &name, read)?;
        let Some(mut facts) = facts else {
            let built = self.target();
            fs::remove_dir_all(&built).map_err(io_at(&built))?;
            // The file is named by what the build says of itself.
            return Err(CompileError::NoFacts(match self.whose.is_others() {
                true => built,
                false => file,
            }));
        };
        if let Some(changed) = workspace.changed_in(&facts) {
            let why = format!("a build script writes its file `{changed}` anew");
            let why = NoPart::InCommit(why);
            read.compiled.unread.insert(root.to_owned(), why);
            return Ok(());
        }
        let code = self.code_of([&name, &package, root], (&file, &facts), staging);
        read.compiled.flows.extend(code);
        workspace.keeps_ours(&mut facts);
        // What a build script writes stands in no file of the repository.
        let items = mem::take(&mut facts.items);
        for mut item in items {
            if workspace.is_ours(&mut item.file) {
                facts.items.push(item);
            } else if item.kind == Kind::Function && !item.uses.is_empty() {
                read.compiled
                    .written
                    .extend(facts.path(item.path).map(str::to_owned));
            }
        }
        let manifest = message.manifest_path.as_deref().and_then(Path::parent);
        let folder = |of: Option<&Path>| {
            let folder = of.and_then(|of| workspace.within(of));
            folder.unwrap_or_default().to_owned()
        };
        let target = Target {
            package,
            folder: folder(manifest),
            name,
            root: root.to_owned(),
            workspace: folder(Some(&workspace.folder)),
            role: built.role(),
            made: built.made(),
        };
        read.compiled.facts.entry(target).or_default().push(facts);
        Ok(())
    }

    /// The code of the functions of a crate, by its name, its package and its first file, whose `facts` lie in `file`; none where
    /// nobody asks for it.
    fn code_of(
        &self,
        [name, package, root]: [&str; 3],
        (file, facts): (&Path, &Facts),
        staging: Option<&mut Staging>,
    ) -> Option<CrateFlow> {
        let staging = staging?;
        let code = file.with_extension(flow::ENDING).open_below(self.folder);
        Some(CrateFlow {
            name: name.to_owned(),
            package: package.to_owned(),
            root: root.to_owned(),
            with_tests: facts.with_tests,
            code: staging.lay(facts, code),
        })
    }

    /// The file of the facts of the crate `name`, of which the build `made` a file, and what they are; none where the driver
    /// of this version wrote none.
    fn told(
        &self,
        made: Option<&PathBuf>,
        name: &str,
        read: &mut Read,
    ) -> Result<(PathBuf, Option<Facts>), CompileError> {
        // Beside `lib<crate>-<cargo's mark>.rmeta`, by the same name without `lib`.
        let stem = made.and_then(|file| file.file_stem()?.to_str());
        let stem = stem.map(|stem| {
            stem.strip_prefix("lib")
                .filter(|stem| stem.starts_with(name))
                .unwrap_or(stem)
        });
        let file = made
            .map_or(Path::new(""), |file| file.as_path())
            .with_file_name(format!("{}.{ENDING}", stem.unwrap_or(name)));
        let mut text = Vec::new();
        if let Some(file) = file.open_below(self.folder) {
            file.take(read.room + 1)
                .read_to_end(&mut text)
                .map_err(io_at(self.folder))?;
        }
        read.room = read
            .room
            .checked_sub(text.len() as u64)
            .ok_or(CompileError::TooMuch(self.read_by.limits.facts_mb))?;
        let facts = Facts::read(&text)
            .ok()
            .filter(|facts| facts.maker == co_facts::CODE);
        if let Some(facts) = &facts {
            match &facts.incremental {
                Some(folder) => read.kept.folders.insert(folder.clone()),
                None => read.kept.untold.insert(name.to_owned()),
            };
        }
        Ok((file, facts))
    }

    /// What the build script printed that makes its files in `made`; none where that is not there. Cargo keeps it beside that
    /// folder.
    fn printed(
        &self,
        made: &Path,
        read: &mut Read,
    ) -> Result<Option<String>, CompileError> {
        let mut places = PRINTED.iter().map(|place| made.with_file_name(place));
        let Some(file) = places.find_map(|place| place.open_below(self.folder)) else {
            return Ok(None);
        };
        let mut text = Vec::new();
        file.take(read.room + 1)
            .read_to_end(&mut text)
            .map_err(io_at(self.folder))?;
        read.room = read
            .room
            .checked_sub(text.len() as u64)
            .ok_or(CompileError::TooMuch(self.read_by.limits.facts_mb))?;
        Ok(Some(String::from_utf8_lossy(&text).into_owned()))
    }

    /// The crates that lead to a socket by the `Cargo.lock` in `workspace`; none where that does not read.
    fn leads(&self, workspace: &Path) -> Option<BTreeSet<String>> {
        self.lock(workspace).map(|lock| lock.leads())
    }

    /// The `Cargo.lock` in `workspace`; none where that does not read.
    fn lock(&self, workspace: &Path) -> Option<Lock> {
        let mut text = String::new();
        let file = workspace.join(LOCK).open_below(self.folder)?;
        file.take(MOST_LOCK).read_to_string(&mut text).ok()?;
        Lock::read(&text).ok()
    }

    /// The copy of the checkout in which cargo compiles.
    fn code(&self) -> PathBuf {
        self.folder.join(CODE)
    }

    fn target(&self) -> PathBuf {
        self.folder.join("target")
    }

    /// The fence around the build of the workspace in `folder`, with a new copy of the checkout; none where it needs none.
    fn fenced(
        &self,
        folder: &str,
        so_far: &mut SoFar,
        runner: &dyn CommandRunner,
    ) -> Result<Option<Fenced>, CompileError> {
        let code = self.code();
        let Some(bounds) = self.whose.bounds() else {
            so_far.copy.fresh()?;
            return Ok(None);
        };
        let checkout = so_far.copy.checkout();
        let variables = so_far.left.variables(checkout, &code, folder)?;
        so_far.copy.fresh()?;
        let fencing = Fencing {
            folder: self.folder,
            code: &code,
            workspace: folder,
            built: self.target(),
            compiler: self.compiler,
            toolchain: self.toolchain,
            wraps: Some([self.program, self.clippy]),
            others: self.whose.is_others(),
            in_a_copy: true,
            opened: self.opened,
            wall: self.whose.wall(),
            bounds,
            began: so_far.began,
        };
        Ok(Some(fencing.stand(variables, runner)?))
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
                let toolchain =
                    Toolchain::of(self.compiler, self.toolchain, self.folder, runner)?;
                let mut env = Env::current().for_repo();
                env.0
                    .insert("RUSTC".into(), toolchain.program("rustc").into());
                env
            }
        };
        // Behind a link lies another path, and the fence lets only the program itself start.
        let [program, clippy] = fenced
            .and_then(Fenced::programs)
            .unwrap_or([self.program, self.clippy]);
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
        // What this process was started with says nothing of it.
        env.0.remove(OsStr::new(flow::ASKED));
        if self.read_by.functions {
            env.0.insert(flow::ASKED.into(), "1".into());
        }
        if fenced.is_none() || self.whose.wall() == Wall::Callers {
            // A cache of whole crates, which a machine may name for every build, refuses incremental ones. Only our own fence
            // keeps the settings above the folder from cargo.
            env.0.insert("RUSTC_WRAPPER".into(), "".into());
        }
        Ok(env)
    }

    /// The workspace of the folder `at`. Cargo reads the manifests alone, so what it refuses lies in the commit. Where it
    /// takes them as a `nightly` does, that is what they ask for.
    fn workspace(
        &self,
        at: &Path,
        env: &Env,
        nightly: bool,
        runner: &dyn CommandRunner,
    ) -> Result<Workspace, CompileError> {
        let told = Metadata::of(at, &["--no-deps"], env, runner).map_err(|refused| {
            let CompileError::Run(Refused {
                error: error @ RunError::Failed { .. },
                ..
            }) = refused
            else {
                return refused;
            };
            let mut unstable = env.clone();
            unstable.0.insert(UNSTABLE.into(), "1".into());
            let is_nightly =
                !nightly && Metadata::of(at, &["--no-deps"], &unstable, runner).is_ok();
            let fault = match is_nightly {
                true => Fault::Nightly,
                false => Fault::Commit,
            };
            CompileError::Run(Refused::of(error, fault))
        })?;
        Ok(Workspace {
            folder: told.workspace_root,
            code: self.code().canonicalize().map_err(io_at(&self.code()))?,
            members: told.workspace_members,
            packages: told.packages,
            differing: Differing::default(),
            longest: self.read_by.limits.part,
        })
    }
}

/// What a build script printed.
trait Printed {
    /// What cargo runs it again for, where `led` tells the path in the repository of one that it printed.
    fn asks_again(&self, led: impl Fn(&str) -> Option<String>) -> Again;
}

impl Printed for str {
    fn asks_again(&self, led: impl Fn(&str) -> Option<String>) -> Again {
        // One colon is the older form.
        let asked = self
            .lines()
            .filter_map(|line| line.strip_prefix("cargo:"))
            .map(|line| line.strip_prefix(':').unwrap_or(line))
            .filter_map(|line| line.strip_prefix("rerun-if-"));
        let mut is_told = false;
        let mut paths = BTreeSet::new();
        for asked in asked {
            is_told = true;
            let path = asked.strip_prefix("changed=").map(str::trim_end);
            paths.extend(path.and_then(&led));
        }
        match is_told {
            true => Again::For(paths),
            false => Again::ForItsPackage,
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

/// What stands above each cause that cargo tells.
const CAUSED: Wording = Wording::new(
    "Caused by:",
    "cargo writes why a package did not come as lines alone; they are quoted, and nothing goes by them",
);

/// The lines that cargo writes below an error.
trait Causes {
    /// What a build script wrote as it failed: what it panicked with, else its last line; none where no script wrote one.
    fn of_script(&self) -> Option<&str>;

    /// The last cause: what went wrong first.
    fn innermost(&self) -> Option<&str>;
}

impl Causes for [&str] {
    fn of_script(&self) -> Option<&str> {
        let begins = self.iter().position(|line| line.trim() == "--- stderr")?;
        // Cargo sets them in below its own.
        let wrote = self[begins + 1..]
            .iter()
            .copied()
            .take_while(|line| line.is_empty() || line.starts_with("  "))
            .filter(|line| !line.trim().is_empty());
        let mut panicked = wrote.clone().skip_while(|line| {
            !(line.starts_with("  thread '") && line.contains(" panicked at "))
        });
        panicked.nth(1).or_else(|| wrote.last())
    }

    fn innermost(&self) -> Option<&str> {
        let last = self.iter().rposition(|line| CAUSED.is_in(line))?;
        self.get(last + 1).copied()
    }
}

/// What the compiler or cargo wrote to standard error.
pub(crate) trait Said {
    /// Its lines from the first error on.
    fn since_first_error(&self) -> impl Iterator<Item = &str>;

    /// The place in the code that the first error names.
    fn place(&self) -> Option<&str>;

    /// Each error with the lines below it.
    fn errors(&self) -> impl Iterator<Item = &str>;

    /// The first that names `package` so: between two `\``, with a version behind it or without.
    fn error_of(&self, package: &str) -> Option<&str>;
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

    fn errors(&self) -> impl Iterator<Item = &str> {
        let ends = || self.match_indices("\nerror").map(|(at, _)| at);
        let begins = iter::once(0).chain(ends().map(|at| at + 1));
        let each = begins.zip(ends().chain([self.len()]));
        each.filter_map(|(begin, end)| self.get(begin..end))
    }

    fn error_of(&self, package: &str) -> Option<&str> {
        self.errors().find(|error| {
            let named = error.lines().next().and_then(|line| line.split('`').nth(1));
            named.and_then(|named| named.split(' ').next()) == Some(package)
        })
    }
}

/// The name of the package that cargo's `<where from>#<name>@<version>` names; without a name it is the
/// folder's or the git repository's, which stands before the `?rev=…`.
fn package(id: &str) -> &str {
    let (from, after) = id.rsplit_once('#').unwrap_or((id, ""));
    after.split_once('@').map_or_else(
        || {
            let from = from.split('?').next().unwrap_or(from);
            from.rsplit('/').next().unwrap_or(from)
        },
        |(name, _)| name,
    )
}
