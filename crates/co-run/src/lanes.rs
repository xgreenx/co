//! `lanes.toml`: what the machine's one queue of builds and tests may start, and how.

use std::{
    collections::BTreeMap,
    fmt,
    num::NonZeroUsize,
    path::{
        Path,
        PathBuf,
    },
};

use co_core::{
    Build,
    ConfigError,
    Positions,
    Refusal,
    Repo,
    Switches,
    TestCommand,
};
use jiff::SignedDuration;
use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    away::Leaves,
    copies::{
        Building,
        Copies,
    },
    entry::What,
    picked::GOES_ON,
    push::OfPush,
    quiet::{
        Quiet,
        Quietly,
    },
    runs::Runs,
    silent::Silent,
};

mod starts;
mod whole;

pub use starts::{
    Asked,
    ProgramName,
    Source,
    Start,
    Started,
};
pub use whole::WholeRun;

/// The words of a run of Clippy whose answer an index holds.
const OF_INDEX: [&str; 3] = ["--workspace", "--all-targets", "--locked"];
/// The file's name in the build folder.
const FILE: &str = "lanes.toml";
/// The program that records what each test runs, with the commit as its one word.
pub const RECORDER: &str = "co-recorder";

/// What the queue may start, which reasons go ahead of the others, and how each repository's runs start.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Lanes {
    /// What the queue starts beside each [`TestCommand`].
    #[serde(default)]
    programs: Vec<Program>,
    /// What a member may start past the queue all the same: programs of the queue, and scripts by their file's name.
    #[serde(default)]
    by_hand: Vec<Program>,
    /// How many runs of the main lane go at once.
    #[serde(default = "Lanes::one")]
    main: NonZeroUsize,
    /// How many runs another machine takes at once.
    #[serde(default = "Lanes::one")]
    away: NonZeroUsize,
    /// What another machine may run; without it the script of each repository alone says no.
    leaves: Option<Leaves>,
    /// With fewer GB free on the disk, a run here first removes the programs that ended runs built; never without it.
    programs_need_gb: Option<u64>,
    #[serde(default)]
    front: BTreeMap<String, Front>,
    /// What makes only this machine answer a run.
    #[serde(default)]
    mac: Mac,
    /// How the runs over a copy build.
    #[serde(default)]
    copies: Building,
    /// How a run goes while the machine is kept quiet.
    #[serde(default)]
    quiet: Quietly,
    /// When a run without output is ended; never without it.
    silent: Option<Silent>,
    /// How long the other machine may take none of a push's checks before the commit goes without them.
    push_waits: Option<SignedDuration>,
    /// How old what each test ran may get before it is recorded anew.
    record: Option<Renewal>,
    #[serde(default)]
    repo: BTreeMap<Repo, RepoRun>,
    /// The programs that `co <name>` starts, each in place of the shipped row of its name.
    #[serde(default)]
    start: BTreeMap<ProgramName, Start>,
    /// What those programs may not do, beside what co ships.
    #[serde(default)]
    guard: BTreeMap<String, starts::Guard>,
}

impl Switches for Lanes {
    fn switches(&self) -> Positions {
        let Lanes {
            programs_need_gb,
            silent,
            programs: _,
            by_hand: _,
            main: _,
            away: _,
            leaves: _,
            front: _,
            mac: _,
            copies: _,
            quiet: _,
            push_waits: _,
            record: _,
            repo: _,
            start: _,
            guard: _,
        } = self;
        [
            ("programs_need_gb", programs_need_gb.is_some()),
            ("silent", silent.is_some()),
        ]
        .map(|(key, is_on)| (key.to_owned(), is_on.into()))
        .into()
    }
}

/// How old the record of what each test ran may get. It is made anew once either is passed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Renewal {
    /// How many commits of the main branch may come after it.
    pub commits: usize,
    /// How long it stands. After that a recording goes to its end, whoever waits.
    pub after: SignedDuration,
}

impl Default for Renewal {
    fn default() -> Renewal {
        Renewal {
            commits: 20,
            after: SignedDuration::from_hours(24),
        }
    }
}

/// Why a run may stay here though GitHub's jobs would answer it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
struct Mac {
    /// The reasons; any text where there are none, and for a repository that the settings name nowhere.
    reasons: Vec<String>,
}

/// The reasons by which only this machine answers a run, on one line.
impl fmt::Display for Mac {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.reasons.is_empty() {
            true => f.write_str("a reason in your words"),
            false => f.write_str(&self.reasons.join(", ")),
        }
    }
}

/// How many runs go at once in the lanes that may take more than one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Places {
    /// The main lane's.
    pub main: NonZeroUsize,
    /// Those on another machine.
    pub away: NonZeroUsize,
}

impl Default for Places {
    /// One in each lane.
    fn default() -> Places {
        Places {
            main: NonZeroUsize::MIN,
            away: NonZeroUsize::MIN,
        }
    }
}

impl Places {
    /// How many runs of `lane` go at once.
    pub(crate) fn of(self, lane: Lane) -> NonZeroUsize {
        match lane {
            Lane::Short => NonZeroUsize::MIN,
            Lane::Main => self.main,
            Lane::Away => self.away,
            Lane::Clippy => NonZeroUsize::MAX,
        }
    }
}

/// A program the queue may start, with the first word after it where it needs one: `cargo test`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(from = "String")]
pub(crate) struct Program(Vec<String>);

impl From<String> for Program {
    fn from(listed: String) -> Program {
        Program(listed.split_whitespace().map(str::to_owned).collect())
    }
}

impl fmt::Display for Program {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0.join(" "))
    }
}

/// A reason to go ahead of the runs that wait.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Front {
    /// Whether nothing runs beside it.
    #[serde(default)]
    pub alone: bool,
    /// How long one that goes alone may take from its turn on; without it, as long as it needs.
    pub part: Option<SignedDuration>,
}

/// How a repository's runs start.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
struct RepoRun {
    /// The script that lays out the tree and runs the command, in the company's checkout.
    run: Option<PathBuf>,
    /// Whether its runs here go over a copy of the files that `co` keeps, and `run` is not asked.
    #[serde(default)]
    copy: bool,
    /// The script that has another machine run the command, in the company's checkout.
    away: Option<PathBuf>,
    /// The check on GitHub that answers some of its runs.
    ci: Option<Ci>,
    /// The toolchain of rustup that formats its code, such as `nightly-2026-08-10`; without it the one that builds it.
    format: Option<String>,
    /// What checks a commit before it is pushed: the runs of one step go side by side, and the next step starts once each of
    /// them is over, passed or not. Without it, what the manifest at the top of the clone asks for.
    push: Option<Vec<Vec<Program>>>,
    /// What a member starts by hand of the runs that a push makes by itself; all of them but Clippy without it.
    by_hand: Option<ByHand>,
    /// Which machine says what Clippy finds in a commit that is about to be pushed; the one of the other checks without it.
    clippy: Option<ClippyAt>,
    /// The variables of the environment that its tests need, such as the address of a database.
    #[serde(default)]
    needs: Vec<String>,
}

/// The machine that says what Clippy finds in a commit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum ClippyAt {
    /// This one, by the build that gives the commit's index. That build reads the commit as our own code.
    Here,
}

/// What a member may start of the runs that a push makes by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum ByHand {
    /// The tests that they name.
    Named,
}

/// What checks a commit before it is pushed where the settings say nothing, by the manifest at the top of the clone.
const PUSH: [(&str, &[&str]); 2] = [
    (
        "Cargo.toml",
        &[
            "cargo clippy --workspace --all-targets",
            "cargo test --workspace --no-fail-fast",
        ],
    ),
    ("foundry.toml", &["forge test"]),
];

/// The commands of [`PUSH`] for the manifests at the top of `clone`.
fn asked_by_manifest(clone: &Path) -> impl Iterator<Item = Vec<String>> {
    let there = |(manifest, _): &&(&str, _)| clone.join(manifest).is_file();
    let commands = PUSH
        .iter()
        .filter(there)
        .flat_map(|(_, commands)| *commands);
    commands.map(|command| Program::from((*command).to_owned()).0)
}

/// The jobs on GitHub that answer a repository's runs, and the programs whose runs they answer.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ci {
    /// The job that sums up the others.
    pub check: String,
    /// The job whose log lists each test with its result. Without it no command that names tests has an answer.
    pub tests: Option<String>,
    /// The commands whose runs the jobs answer. One with options answers those that begin with the same words.
    covers: Vec<Program>,
}

impl Program {
    pub(crate) fn starts(&self, command: &[String]) -> bool {
        !self.0.is_empty() && command.starts_with(&self.0)
    }
}

/// Which runs take turns with each other.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Lane {
    /// Tests called by name in one crate or in the test programs of one name, the check of one crate, or what
    /// [`Files::lane`](crate::Files::lane) takes for small.
    Short,
    /// Every other run here.
    Main,
    /// A run on another machine, which takes nothing from those here. One that it does not take goes back to its lane.
    Away,
    /// What Clippy finds in a commit, by the build of its index: the run starts nothing itself and waits for no place. One
    /// that this machine does not answer goes to [`Lane::Away`].
    Clippy,
}

impl Lane {
    /// Whether its runs start their commands on this machine.
    pub fn is_here(self) -> bool {
        matches!(self, Lane::Short | Lane::Main)
    }
}

co_core::named!(Lane);

/// The options of `cargo` and of a test program whose value is the next word, or stands behind a `=`.
const VALUED: &[&str] = &[
    "-p",
    "--package",
    "--manifest-path",
    "--target-dir",
    "--lockfile-path",
    "--artifact-dir",
    "--exclude",
    "--test",
    "--bin",
    "--example",
    "--bench",
    "--features",
    "-F",
    "--target",
    "--profile",
    "-j",
    "--jobs",
    "--color",
    "--message-format",
    "--test-threads",
    "--skip",
    "--format",
    "--logfile",
    "--config",
    "-Z",
    "-C",
    "-D",
];

/// The options of `cargo test` that change neither which tests run nor what they do.
const QUIET: &[&str] = &[
    "--locked",
    "--offline",
    GOES_ON,
    "--nocapture",
    "-q",
    "--quiet",
];

/// The options of `cargo test` that build other programs beside the one `--test` names.
const WIDER: &[&str] = &[
    "--all-targets",
    "--benches",
    "--bench",
    "--bins",
    "--bin",
    "--doc",
    "--examples",
    "--example",
    "--lib",
    "--tests",
];

impl Lane {
    /// The lane of a command.
    pub fn of(command: &[String]) -> Lane {
        let short = Cargo::of(command).is_some_and(|cargo| match cargo.verb {
            "test" if cargo.names.is_empty() => false,
            "test" if cargo.whole => cargo.crates.is_empty() && cargo.one_suite(),
            "test" | "check" => !cargo.whole && cargo.crates.len() == 1,
            _ => false,
        });
        if short { Lane::Short } else { Lane::Main }
    }
}

/// A `cargo` command, read as far as the queue needs it.
#[derive(Debug)]
struct Cargo<'c> {
    verb: &'c str,
    /// Whether it names the whole workspace.
    whole: bool,
    crates: Vec<&'c str>,
    /// The words that are neither options nor an option's value: for a test, the names it looks for.
    names: Vec<&'c str>,
    /// Its other options, each with its value.
    options: Vec<(&'c str, Option<&'c str>)>,
}

/// A program's command line, read as cargo or forge reads it.
pub(crate) trait CommandLine {
    /// Where the program's own command stands: the first word after its name that is neither an option nor the value of
    /// one of cargo's options or of `valued`.
    fn verb_at(&self, valued: &[&str]) -> Option<usize>;
}

impl CommandLine for [String] {
    fn verb_at(&self, valued: &[&str]) -> Option<usize> {
        let mut at = 1;
        while let Some(word) = self.get(at) {
            if !word.starts_with('-') {
                return Some(at);
            }
            let takes =
                VALUED.contains(&word.as_str()) || valued.contains(&word.as_str());
            at += if takes { 2 } else { 1 };
        }
        None
    }
}

impl<'c> Cargo<'c> {
    fn of(command: &'c [String]) -> Option<Cargo<'c>> {
        if command.first().map(String::as_str) != Some("cargo") {
            return None;
        }
        let at = command.verb_at(&[])?;
        let (before, after) = command.split_at(at);
        let (verb, after) = after.split_first()?;
        let mut words = before[1..].iter().chain(after).map(String::as_str);
        let mut cargo = Cargo {
            verb,
            whole: false,
            crates: Vec::new(),
            names: Vec::new(),
            options: Vec::new(),
        };
        while let Some(word) = words.next() {
            if !word.starts_with('-') {
                cargo.names.push(word);
                continue;
            }
            let (option, value) = match word.split_once('=') {
                Some((option, value)) => (option, Some(value)),
                None if VALUED.contains(&word) => (word, words.next()),
                None => (word, None),
            };
            match option {
                "--workspace" | "--all" => cargo.whole = true,
                "-p" | "--package" => cargo.crates.extend(value),
                "--" => {}
                _ if let Some(named) = option.strip_prefix("-p") => {
                    cargo.crates.push(named)
                }
                _ => cargo.options.push((option, value)),
            }
        }
        Some(cargo)
    }

    /// Whether it builds the test programs of one name alone. Cargo reads `*`, `?` and `[` in that name as a pattern.
    fn one_suite(&self) -> bool {
        let mut suites = self
            .options
            .iter()
            .filter(|(option, _)| *option == "--test");
        let one = matches!((suites.next(), suites.next()), (Some((_, Some(suite))), None) if !suite.contains(['*', '?', '[']));
        one && !self
            .options
            .iter()
            .any(|(option, _)| WIDER.contains(option))
    }

    /// Whether no option but those of `known` changes which tests run or how.
    fn plain_beside(&self, known: &[(&str, Option<&str>)]) -> bool {
        self.options.iter().all(|option| {
            let (name, value) = option;
            QUIET.contains(name)
                || *name == "--test" && value.is_some()
                || known.contains(option)
        })
    }
}

/// A `cargo run` of a program: a build, and the start of what it made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProgramRun {
    /// The build in it.
    pub build: Vec<String>,
    /// The words the program gets.
    args: Vec<String>,
}

impl ProgramRun {
    /// The one that `command` is.
    pub fn of(command: &[String]) -> Option<ProgramRun> {
        let words = command.strip_prefix(&["cargo".to_owned(), "run".to_owned()])?;
        let mut build = vec!["cargo".to_owned(), "build".to_owned()];
        let mut words = words.iter().peekable();
        // The first word that is none of cargo's own begins the program's.
        while let Some(word) =
            words.next_if(|word| word.starts_with('-') && *word != "--")
        {
            build.push(word.clone());
            if VALUED.contains(&word.as_str()) {
                build.extend(words.next().cloned());
            }
        }
        words.next_if(|word| *word == "--");
        let args = words.cloned().collect();
        Some(ProgramRun { build, args })
    }

    /// How the program is started once it is built.
    pub fn start(&self) -> String {
        let args =
            shlex::try_join(self.args.iter().map(String::as_str)).unwrap_or_default();
        format!(
            "The message of its end names the program's path. Start that in the background, as often as you like: `{}`. \
             Cargo's own variables, such as `CARGO_MANIFEST_DIR`, are not set there.",
            format!("<path> {args}").trim_end()
        )
    }
}

/// The tests that a command picks by their crate, their suite or a part of their names. A crate, a suite or a name that is mistyped,
/// or whose tests only one system has, picks nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NamedTests {
    /// The crates it names; none for all of them.
    pub packages: Vec<String>,
    /// The test programs it names; none for all of them.
    pub suites: Vec<String>,
    /// The parts of names it looks for; a test with any of them runs, and every one where it names none.
    pub names: Vec<String>,
}

impl NamedTests {
    /// The tests `command` picks; none when it runs all there are, or is no run of tests.
    pub fn of(command: &[String]) -> Option<NamedTests> {
        let cargo = Cargo::of(command)?;
        let names = match cargo.verb {
            "test" => &cargo.names[..],
            // Its first word is `run`.
            "nextest" => cargo.names.get(1..)?,
            _ => return None,
        };
        let owned = |words: &[&str]| {
            words
                .iter()
                .map(|&word| word.to_owned())
                .collect::<Vec<_>>()
        };
        let suites = cargo
            .options
            .iter()
            .filter(|(option, _)| *option == "--test");
        let named = NamedTests {
            // Beside `--workspace` a crate's name picks nothing.
            packages: if cargo.whole {
                Vec::new()
            } else {
                owned(&cargo.crates)
            },
            suites: suites
                .filter_map(|(_, suite)| *suite)
                .map(str::to_owned)
                .collect(),
            names: owned(names),
        };
        (!named.packages.is_empty() || !named.whole_crates()).then_some(named)
    }

    /// Every test, where `command` runs those of the whole workspace and asks for nothing else.
    pub fn every(command: &[String]) -> Option<NamedTests> {
        let cargo = Cargo::of(command)?;
        let picks = match cargo.verb {
            "test" => !cargo.names.is_empty(),
            "nextest" => cargo.names != ["run"],
            _ => true,
        };
        let plain = cargo.options.iter().all(|(name, _)| QUIET.contains(name));
        (cargo.whole && !picks && cargo.crates.is_empty() && plain).then(|| NamedTests {
            packages: Vec::new(),
            suites: Vec::new(),
            names: Vec::new(),
        })
    }

    /// Every test, or every one of the crates and the test files that `command` names, where it asks for nothing else.
    pub fn by_files(command: &[String]) -> Option<NamedTests> {
        if let Some(every) = NamedTests::every(command) {
            return Some(every);
        }
        let cargo = Cargo::of(command)?;
        let picks = match cargo.verb {
            "test" => !cargo.names.is_empty(),
            "nextest" => cargo.names != ["run"],
            _ => true,
        };
        let is_plain = !picks && cargo.plain_beside(&[]);
        let named = is_plain.then(|| NamedTests::of(command)).flatten()?;
        // Cargo reads these in a name as a pattern.
        let is_exact = |name: &String| !name.contains(['*', '?', '[']);
        named
            .packages
            .iter()
            .chain(&named.suites)
            .all(is_exact)
            .then_some(named)
    }

    /// The first crate or test file that it names and that none of `programs` is, as nextest names them.
    pub fn lacking<'p>(
        &self,
        programs: impl Iterator<Item = &'p str> + Clone,
    ) -> Option<&str> {
        let is = |program: &str, package: Option<&String>, suite: Option<&String>| {
            let (own, file) = program.split_once("::").unwrap_or((program, ""));
            package.is_none_or(|package| own == package)
                && suite.is_none_or(|suite| file == suite)
        };
        let has = |package: Option<&String>, suite: Option<&String>| {
            programs.clone().any(|program| is(program, package, suite))
        };
        let among = |suite: &String| match self.packages.is_empty() {
            true => has(None, Some(suite)),
            false => self
                .packages
                .iter()
                .any(|package| has(Some(package), Some(suite))),
        };
        let packages = self
            .packages
            .iter()
            .find(|package| !has(Some(package), None));
        let lacking = packages.or_else(|| self.suites.iter().find(|suite| !among(suite)));
        lacking.map(String::as_str)
    }

    /// Whether the test `name` of `program`, as nextest names the two, is among those it picks.
    pub fn picks(&self, program: &str, name: &str) -> bool {
        let (package, suite) = match program.split_once("::") {
            Some((package, suite)) => (package, Some(suite)),
            None => (program, None),
        };
        let among = |named: &[String], one: Option<&str>| {
            named.is_empty() || named.iter().any(|own| Some(own.as_str()) == one)
        };
        among(&self.packages, Some(package))
            && among(&self.suites, suite)
            && (self.names.is_empty()
                || self.names.iter().any(|part| name.contains(part.as_str())))
    }

    /// The arguments of `co run add` that run the whole of the command `words`: one for every test, or for those of
    /// some files, keeps to those that a change can affect unless it is told `why`.
    pub fn whole_run(words: &str, why: &str) -> String {
        let command: Vec<String> = words.split_whitespace().map(str::to_owned).collect();
        match NamedTests::by_files(&command) {
            Some(_) => format!("--all \"{why}\" -- {words}"),
            None => format!("-- {words}"),
        }
    }

    /// Whether it picks every test of its crates.
    pub fn whole_crates(&self) -> bool {
        self.suites.is_empty() && self.names.is_empty()
    }
}

impl Lanes {
    /// The settings in `build`.
    pub fn of(build: &Build) -> Result<Lanes, ConfigError> {
        build.read(FILE)
    }

    /// The settings in `build`; none without the file.
    pub fn if_there(build: &Build) -> Result<Option<Lanes>, ConfigError> {
        build.read_if_there(FILE)
    }

    fn one() -> NonZeroUsize {
        NonZeroUsize::MIN
    }

    /// How many runs go at once in each lane; one where the settings say nothing.
    pub fn places(&self) -> Places {
        Places {
            main: self.main,
            away: self.away,
        }
    }

    /// How long a run of `command` may say nothing before it is ended; none for as long as it needs.
    pub fn silence(&self, command: &[String]) -> Option<SignedDuration> {
        self.silent.as_ref()?.of(command)
    }

    /// How long the other machine may take none of a push's checks; 15 minutes where the settings say nothing.
    pub fn push_waits(&self) -> SignedDuration {
        self.push_waits.unwrap_or(SignedDuration::from_mins(15))
    }

    /// How old what each test ran may get.
    pub fn renewal(&self) -> Renewal {
        self.record.unwrap_or_default()
    }

    /// Whether `programs` lacks [`RECORDER`] though `[record]` asks for recordings: each would end before its turn.
    pub fn lacks_recorder(&self) -> bool {
        self.record.is_some() && !self.starts(&[RECORDER.to_owned()])
    }

    /// Whether what each test of `repo` runs is recorded: on the other machine alone.
    pub fn records(&self, repo: &Repo) -> bool {
        self.sends(repo).is_some() && self.starts(&[RECORDER.to_owned()])
    }

    /// The GB that stay free on the disk before any program that a run built.
    pub fn programs_need_gb(&self) -> Option<u64> {
        self.programs_need_gb
    }

    /// What another machine may run; none where the settings don't say it.
    pub fn leaving(&self) -> Option<&Leaves> {
        self.leaves.as_ref()
    }

    /// The folder of the other machine, below the home folder.
    pub fn machine(&self) -> Option<&Path> {
        self.leaves.as_ref()?.machine.as_deref()
    }

    /// The folder of the machine that takes the runs of `repo`, below the home folder, with what may leave: each goes that the
    /// settings do not keep here. None where a script sends them, or no other machine is named.
    pub fn sends(&self, repo: &Repo) -> Option<(&Leaves, Option<&Path>)> {
        let leaves = self.leaves.as_ref()?;
        let machine = leaves.machine.as_deref();
        let goes = !leaves.stays(repo)
            && self.script(repo, Lane::Away).is_none()
            && (machine.is_some() || leaves.whole(repo).is_some());
        goes.then_some((leaves, machine))
    }

    /// Whether the settings say anything of `repo`.
    fn names(&self, repo: &Repo) -> bool {
        self.repo.contains_key(repo) || self.keeps_here(repo)
    }

    /// Whether the list `here` keeps the runs of `repo` on this machine.
    pub fn keeps_here(&self, repo: &Repo) -> bool {
        let leaves = self.leaves.as_ref();
        leaves.is_some_and(|leaves| leaves.stays(repo))
    }

    /// The folder of the machine that reads the commits of `repo` for the lints, below the home folder, with what may leave;
    /// none where this one reads them. A script of the repository's own sends its runs alone.
    pub fn reads(&self, repo: &Repo) -> Option<(&Leaves, &Path)> {
        let leaves = self.leaves.as_ref()?;
        let machine = leaves.machine.as_deref()?;
        (!leaves.stays(repo)).then_some((leaves, machine))
    }

    /// Whether `what` asks another machine first: its repository's runs go to one, and nothing binds it to this machine. A
    /// program is built where it is started: on this one, unless the code may run on another alone. Files that may not go
    /// there are found at the turn.
    pub fn leaves(&self, what: &What) -> bool {
        let goes =
            |repo| self.sends(repo).is_some() || self.script(repo, Lane::Away).is_some();
        what.repo.as_ref().is_some_and(goes)
            && !what.alone
            && what.mac.is_none()
            && (what.server.is_some() || !what.builds())
    }

    /// Whether GitHub's Linux machines may run `what`: every test of a repository whose settings say so, and nothing binds
    /// the run to a machine of ours.
    pub fn shares_out(&self, what: &What) -> bool {
        let whole = |repo| self.sends(repo).and_then(|(leaves, _)| leaves.whole(repo));
        what.repo.as_ref().and_then(whole).is_some()
            && what.server.is_none()
            && what.in_turn.is_none()
            && self.leaves(what)
            && what.picked.is_none()
            && NamedTests::every(&what.command).is_some()
    }

    /// Refuses a command that the queue does not start, by its program and first word.
    pub fn admits(&self, command: &[String]) -> Result<(), Refusal> {
        if self.starts(command) {
            return Ok(());
        }
        if let Some(run) = ProgramRun::of(command).filter(|run| self.starts(&run.build)) {
            return Err(Refusal::new(format!(
                "the queue builds a program and you start it: `co run add --task <task> -- {}`. {}",
                shlex::try_join(run.build.iter().map(String::as_str)).unwrap_or_default(),
                run.start()
            )));
        }
        let own = self.programs.iter().map(Program::to_string);
        let mut known: Vec<String> =
            TestCommand::ALL.map(|one| one.words().to_owned()).into();
        known.extend(
            own.filter(|own| !TestCommand::ALL.iter().any(|one| one.words() == own)),
        );
        let asked = command
            .iter()
            .take(2)
            .map(String::as_str)
            .collect::<Vec<_>>()
            .join(" ");
        Err(Refusal::new(format!(
            "the queue does not start `{asked}`; it starts: {}. A program of the company's own starts once `programs` of \
             `build/{FILE}` names it",
            known.join(", ")
        )))
    }

    /// Whether the queue starts `command`: it runs tests, or the settings list it, as it is typed or without the options
    /// before the program's own command.
    fn starts(&self, command: &[String]) -> bool {
        let starts = |command: &[String]| {
            self.programs.iter().any(|program| program.starts(command))
        };
        self.tests(command)
            || starts(command)
            || self.without_options(command).any(|bare| starts(&bare))
    }

    /// Whether `command` runs tests, as it is typed or without the options before the program's own command.
    fn tests(&self, command: &[String]) -> bool {
        let tests =
            |command: &[String]| TestCommand::ALL.iter().any(|one| one.starts(command));
        tests(command) || self.without_options(command).any(|bare| tests(&bare))
    }

    /// Whether `command` goes into the queue: the queue starts it, or the build in it, and the settings don't leave it to
    /// be started by hand. One that asks for its help, its version or a list of its tests is free.
    pub fn queues(&self, command: &[String]) -> bool {
        let builds = |run: ProgramRun| self.starts(&run.build);
        let queued = self.starts(command) || ProgramRun::of(command).is_some_and(builds);
        queued && !self.free(command) && !self.asks(command)
    }

    /// Whether the settings leave `command`, a program or a script by its name, to be started by hand.
    pub fn free(&self, command: &[String]) -> bool {
        let free = |command: &[String]| {
            self.by_hand.iter().any(|program| program.starts(command))
        };
        free(command) || self.without_options(command).any(|bare| free(&bare))
    }

    /// How a run with this reason goes ahead of the others.
    pub fn front(&self, reason: &str) -> Result<Front, Refusal> {
        self.front.get(reason).copied().ok_or_else(|| {
            let known: Vec<&str> = self.front.keys().map(String::as_str).collect();
            Refusal::new(format!(
                "`{reason}` is no reason to go ahead; the reasons: {}",
                known.join(", ")
            ))
        })
    }

    /// Refuses a reason to run `repo` here that the settings do not list. They list those of the repositories they name:
    /// for another, any text is one.
    pub fn stays(&self, reason: &str, repo: Option<&Repo>) -> Result<(), Refusal> {
        let reasons = &self.mac.reasons;
        if reasons.is_empty()
            || repo.is_some_and(|repo| !self.names(repo))
            || reasons.iter().any(|listed| listed == reason)
        {
            return Ok(());
        }
        Err(Refusal::new(format!(
            "`{reason}` is no reason of `[mac]` in `{FILE}`; the reasons: {}",
            self.mac
        )))
    }

    /// Refuses `what`, which GitHub's jobs would answer and have not yet: `why` says what they lack. A run in front, a
    /// run on another machine and one that keeps to some tests, the step between two changes, start all the same.
    pub fn leaves_to_ci(&self, what: &What, why: &str) -> Result<(), Refusal> {
        let named = what.picked.is_some()
            || NamedTests::of(&what.command).is_some_and(|tests| !tests.whole_crates());
        if named || what.front.is_some() || what.lane == Lane::Away {
            return Ok(());
        }
        Err(Refusal::new(format!(
            "not queued: GitHub answers `{}`, and {why}. A test you name runs here at once, and so does all of it with \
             `--mac <reason>`: {}",
            what.command.join(" "),
            self.mac
        )))
    }

    /// The script that starts the runs of `repo` in `lane`, relative to the company's checkout. Without one the runs
    /// here start in their clone, and none leaves.
    pub fn script(&self, repo: &Repo, lane: Lane) -> Option<&PathBuf> {
        let scripts = self.repo.get(repo)?;
        match lane {
            Lane::Short | Lane::Main => scripts.run.as_ref().filter(|_| !scripts.copy),
            Lane::Away => scripts.away.as_ref(),
            Lane::Clippy => None,
        }
    }

    /// The copies that the runs of `repo` go over in `lane`, beside the queue `runs`; none where they go elsewhere.
    pub fn copies(&self, repo: &Repo, lane: Lane, runs: &Runs) -> Option<Copies> {
        let copied = lane.is_here() && self.repo.get(repo)?.copy;
        copied.then(|| self.copies_of_commits(repo, runs))
    }

    /// The copies that the runs of a commit of `repo` go over here, whatever the settings say of its other runs.
    pub fn copies_of_commits(&self, repo: &Repo, runs: &Runs) -> Copies {
        Copies::of(runs, repo, self.copies.clone())
    }

    /// How runs go quietly while `file` stands.
    pub fn quiet(&self, file: Option<PathBuf>) -> Quiet {
        Quiet::new(file, self.quiet.clone())
    }

    /// The toolchain that formats the code of `repo`; none where the one that builds it does.
    pub fn formatter(&self, repo: &Repo) -> Option<&str> {
        self.repo.get(repo)?.format.as_deref()
    }

    /// The commands that check a commit of the clone at `clone` before it is pushed, step by step; none where nothing does.
    pub fn push(&self, clone: &Path, repo: Option<&Repo>) -> Vec<Vec<Vec<String>>> {
        let own = repo.and_then(|repo| self.repo.get(repo)?.push.as_ref());
        if let Some(steps) = own {
            let words = |step: &Vec<Program>| -> Vec<Vec<String>> {
                step.iter().map(|run| run.0.clone()).collect()
            };
            return steps.iter().map(words).collect();
        }
        asked_by_manifest(clone)
            .filter(|command| self.starts(command))
            .map(|command| vec![command])
            .collect()
    }

    /// The commands that the manifest of the clone at `clone` asks for before a push and that `programs` does not name.
    pub fn push_leaves(&self, clone: &Path, repo: Option<&Repo>) -> Vec<String> {
        if repo
            .is_some_and(|repo| self.repo.get(repo).is_some_and(|row| row.push.is_some()))
        {
            return Vec::new();
        }
        asked_by_manifest(clone)
            .filter(|command| !self.starts(command))
            .map(|command| command.join(" "))
            .collect()
    }

    /// Whether a member of `repo` starts by hand, of what a push runs by itself, the tests that they name alone.
    pub fn names_by_hand(&self, repo: &Repo) -> bool {
        let row = self.repo.get(repo);
        row.is_some_and(|row| row.by_hand == Some(ByHand::Named))
    }

    /// What the tests that `what` runs need and this machine lacks, by what it `has` in the environment; none for a run that
    /// no other machine takes, or that is no test.
    pub fn lacks(&self, what: &What, has: impl Fn(&str) -> bool) -> Option<&str> {
        let row = self.repo.get(what.repo.as_ref()?)?;
        let tests = self.tests(&what.command);
        let mut lacks = row.needs.iter().filter(|need| !has(need));
        lacks
            .next()
            .filter(|_| tests && self.leaves(what))
            .map(String::as_str)
    }

    /// Whether the daemon says of `what`, a check of a push that goes to another machine otherwise, what Clippy finds.
    pub fn says_here(&self, what: &What) -> bool {
        let is_clippy = what
            .command
            .starts_with(&["cargo", "clippy"].map(str::to_owned));
        is_clippy
            && what.lane == Lane::Away
            && matches!(what.push, Some(OfPush::Checks(_)))
            && what.repo.as_ref().is_some_and(|repo| {
                self.asks_clippy_here(repo)
                    || self.reads(repo).is_some() && Lanes::is_of_index(&what.command)
            })
    }

    /// Whether the index of a commit answers `command`, a run of Clippy: it is built of the whole workspace with the features
    /// that the settings turn on, and a warning refuses the push. Any other word asks for something else.
    fn is_of_index(command: &[String]) -> bool {
        let words: Vec<&str> = command.iter().skip(2).map(String::as_str).collect();
        words
            .strip_suffix(&["--", "-D", "warnings"])
            .is_some_and(|words| words.iter().all(|word| OF_INDEX.contains(word)))
    }

    /// Whether the daemon says what Clippy finds in a commit of `repo` that is about to be pushed: as it does of each
    /// that another machine reads, and else where the row of `repo` asks for it.
    pub fn has_clippy_here(&self, repo: &Repo) -> bool {
        self.reads(repo).is_some() || self.asks_clippy_here(repo)
    }

    /// Whether the row of `repo` asks this machine what Clippy finds, whatever the words of the command.
    pub fn asks_clippy_here(&self, repo: &Repo) -> bool {
        let row = self.repo.get(repo);
        row.is_some_and(|row| row.clippy == Some(ClippyAt::Here))
    }

    /// The jobs on GitHub that answer `command` for `repo`; none where only a run does.
    pub fn ci(&self, repo: &Repo, command: &[String]) -> Option<&Ci> {
        let ci = self.repo.get(repo)?.ci.as_ref()?;
        let cargo = Cargo::of(command);
        let covers = |program: &Program| {
            let known =
                Cargo::of(&program.0).map_or_else(Vec::new, |known| known.options);
            program.starts(command)
                && cargo
                    .as_ref()
                    .is_none_or(|cargo| cargo.plain_beside(&known))
        };
        ci.covers.iter().any(covers).then_some(ci)
    }
}
