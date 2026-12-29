//! What the test programs of a run on another machine report of their tests. A script around each sends its report back as
//! it is, between marks in the output, and it is read here.

use std::{
    io::{
        self,
        Read as _,
    },
    sync::LazyLock,
};

use base64::{
    Engine as _,
    engine::general_purpose::STANDARD,
};
use co_core::{
    Sha,
    pattern,
};
use flate2::read::GzDecoder;
use regex::Regex;
use serde::{
    Deserialize,
    Serialize,
    de::IgnoredAny,
};

use crate::in_turn::Turns;

/// What the machine runs around a command.
const SCRIPT: &str = include_str!("report.sh");
/// The largest report that is read, in bytes; `report.sh` sends no larger one either. That of 10,000 tests has 2 MB.
const LARGEST: u64 = 16_000_000;

/// How cargo's own runner tells what it ran, as every pattern below: each number of a match counts. It has no stable report.
static CARGO: LazyLock<Regex> =
    pattern!(r"test result: .* ([0-9]+) passed; ([0-9]+) failed");
/// How vitest tells it, which starts behind a script of a package that takes no option for a report.
static VITEST: LazyLock<Regex> =
    pattern!(r"\bTests +(?:([0-9]+) failed(?: \| ([0-9]+) passed)?|([0-9]+) passed)");
/// How forge tells it: with its report it prints neither its text nor a trace.
static FORGE: LazyLock<Regex> = pattern!(
    r"^Ran .*: ([0-9]+) tests passed, ([0-9]+) failed|^No tests (?:found|match)"
);

/// The first tag of nextest's report, in the form of JUnit, which sums the tests up. No parser of XML reads it: that would be
/// a new package for one tag, and another machine builds no commit that brings a package.
static JUNIT: LazyLock<Regex> = pattern!(
    r#"^<\?xml [^>]*\?>\s*<testsuites [^>]*\btests="([0-9]+)" skipped="([0-9]+)""#
);
/// What a report in the form of JUnit holds as it was printed; all else in it is escaped.
static PRINTED: LazyLock<Regex> = pattern!(r"(?s)<!\[CDATA\[.*?\]\]>|<!--.*?-->");
/// A test of such a report, or that it was skipped. A file has suites within suites, whose own sums count a test twice. A test
/// that pytest expects to fail ran, though its report calls it skipped.
static CASE: LazyLock<Regex> =
    pattern!(r#"<skipped\s[^>]*\btype="pytest\.xfail"|<(?:(testcase)|(skipped))[\s/>]"#);
/// The code of nextest for a run that picked no test. By any other one its report may lie where the project's own settings put
/// it.
const NO_TESTS: i32 = 4;
/// What cargo and forge do without a test.
const UNTESTED: &[&str] = &[
    "build", "b", "check", "c", "clippy", "doc", "d", "fmt", "run", "r",
];

/// What is known of the tests of a run.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Tested {
    /// It started no test program.
    Nothing,
    /// A test program started, and how many tests it ran is not known.
    Unknown,
    /// So many tests ran: they passed or failed.
    Ran(u64),
}

impl Tested {
    /// What is known of both.
    fn and(self, other: Tested) -> Tested {
        match (self, other) {
            (Tested::Nothing, one) | (one, Tested::Nothing) => one,
            (Tested::Ran(one), Tested::Ran(other)) => {
                Tested::Ran(one.saturating_add(other))
            }
            _ => Tested::Unknown,
        }
    }

    /// The same in words, for a person; none where no test program started.
    pub fn told(self) -> Option<String> {
        Some(match self {
            Tested::Nothing => return None,
            Tested::Unknown => "how many tests ran is not known".to_owned(),
            Tested::Ran(0) => "no test ran".to_owned(),
            Tested::Ran(1) => "1 test ran".to_owned(),
            Tested::Ran(tests) => format!("{tests} tests ran"),
        })
    }
}

/// The form of a report that a program of the settings writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Form {
    /// That of JUnit, in XML.
    Junit,
    /// That of jest, in JSON.
    Jest,
}

/// `report` of a runner in the settings: the form, and the words that make the program write it, with [`PLACE`] for the
/// file.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Written {
    form: Form,
    words: Vec<String>,
}

/// How the words of the settings name the report's file.
const PLACE: &str = "{report}";

/// A test program that the settings name, and how it writes its report.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Reporter {
    name: Vec<String>,
    written: Written,
}

impl Reporter {
    /// Of the program `name`, with its word for tests where it does other things too.
    pub(crate) fn of(name: &str, written: Written) -> Reporter {
        Reporter {
            name: name.split_whitespace().map(str::to_owned).collect(),
            written,
        }
    }

    /// Whether its words say where the file goes.
    pub(crate) fn has_place(&self) -> bool {
        self.written.words.iter().any(|word| word.contains(PLACE))
    }

    /// Whether `command` starts it by itself, and certainly once: one that starts it in each of several packages hands each the
    /// same file, which would hold the last report alone, and `npm exec` keeps the options before `--` for itself. Behind any
    /// other words its text is counted.
    fn is_started_by(&self, command: &[String]) -> bool {
        let name: Vec<&str> = self.name.iter().map(String::as_str).collect();
        let own = command.iter().take_while(|word| *word != "--").count();
        let words: Vec<&str> = command[..own].iter().map(String::as_str).collect();
        let behind = match words.as_slice() {
            ["npx", started @ ..]
            | [_, "-m", started @ ..]
            | ["pnpm" | "yarn", "exec", started @ ..]
            | ["pnpm", "-C", _, "exec", started @ ..] => started,
            _ => &[],
        };
        let named = |started: &[&str]| {
            let (program, words) = started.split_first()?;
            let (first, rest) = name.split_first()?;
            let is_it = program.rsplit('/').next() == Some(*first);
            Some(is_it && words.starts_with(rest))
        };
        [words.as_slice(), behind]
            .into_iter()
            .any(|started| named(started) == Some(true))
    }

    /// Puts its words into `command`, before what that hands on behind `--`, with `file` for the report's file.
    fn asked_of(&self, command: &mut Vec<String>, file: &str) {
        let end = command.iter().position(|word| word == "--");
        let end = end.unwrap_or(command.len());
        let words = self.written.words.iter();
        let words = words.map(|word| word.replace(PLACE, file));
        command.splice(end..end, words);
    }
}

/// The test programs that the settings name and that write a report.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Reports(Vec<Reporter>);

impl Reports {
    pub(crate) fn of(reporters: impl Iterator<Item = Reporter>) -> Reports {
        Reports(reporters.collect())
    }

    /// The one that `command` starts by itself; none for a program that is known without the settings, or for a
    /// script, which may start it several times.
    fn started(&self, command: &[String]) -> Option<&Reporter> {
        if Program::of(command).is_some() || Report::is_script(command) {
            return None;
        }
        let mut reporters = self.0.iter();
        reporters.find(|reporter| reporter.is_started_by(command))
    }

    /// The program that `command` starts by itself and that tells its tests.
    fn program(&self, command: &[String]) -> Option<Program> {
        let named = || Some(Program::Named(self.started(command)?.written.form));
        Program::of(command).or_else(named)
    }
}

/// A test program, as the script is told of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Program {
    Nextest,
    /// The runner that cargo has itself.
    Cargo,
    Forge,
    Playwright,
    /// A forge that runs once for each of several words.
    Turn,
    /// One of the settings, by the form of its report.
    Named(Form),
}

impl Program {
    const ALL: [Program; 7] = [
        Program::Nextest,
        Program::Cargo,
        Program::Forge,
        Program::Playwright,
        Program::Turn,
        Program::Named(Form::Junit),
        Program::Named(Form::Jest),
    ];

    fn name(self) -> &'static str {
        match self {
            Program::Nextest => "nextest",
            Program::Cargo => "cargo",
            Program::Forge => "forge",
            Program::Playwright => "playwright",
            Program::Turn => "turn",
            Program::Named(Form::Junit) => "junit",
            Program::Named(Form::Jest) => "jest",
        }
    }

    /// The one that `command` starts by itself.
    fn of(command: &[String]) -> Option<Program> {
        let words: Vec<&str> = command.iter().map(String::as_str).collect();
        match words.as_slice() {
            ["cargo", "nextest", "run", ..] => Some(Program::Nextest),
            ["cargo", "test" | "t" | "llvm-cov", ..] => Some(Program::Cargo),
            ["cargo", toolchain, "test" | "t" | "llvm-cov", ..]
                if toolchain.starts_with('+') =>
            {
                Some(Program::Cargo)
            }
            ["forge", "test", ..] => Some(Program::Forge),
            words if words.contains(&"playwright") && words.contains(&"test") => {
                Some(Program::Playwright)
            }
            _ => None,
        }
    }

    /// How its text tells what it ran; none where its report does.
    fn text(self) -> Option<&'static Regex> {
        match self {
            Program::Cargo => Some(&CARGO),
            Program::Forge => Some(&FORGE),
            Program::Nextest
            | Program::Playwright
            | Program::Turn
            | Program::Named(_) => None,
        }
    }
}

/// The mark by which the script's lines are told from those of the command, as that of [`Each`].
///
/// [`Each`]: crate::each::Each
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Report(String);

/// What a line of the script says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mark<'l> {
    /// What follows is of this program.
    Starts(Program),
    /// The next piece of its report.
    Piece(&'l str),
    /// It ended with this code.
    Ended(i32),
    /// What follows is of so many words in turn.
    Turns(usize),
    /// The build needs a package that is not there.
    Lacks,
}

impl Report {
    /// The mark of a job on `commit`.
    pub fn of(commit: &Sha) -> Report {
        Report(format!("report on {commit}:"))
    }

    /// Where `command` begins behind the words that lead to its folder.
    fn own(command: &[String]) -> usize {
        match command.first().map(String::as_str) {
            Some("env") => 3.min(command.len()),
            _ => 0,
        }
    }

    /// Whether `command` runs a script, which may start any program.
    fn is_script(command: &[String]) -> bool {
        let own = &command[Report::own(command)..];
        own.first().is_some_and(|word| word == "bash")
    }

    /// Whether the script stands around `command`, so that each test program it starts is told, one of `reports` too.
    fn covers(command: &[String], reports: &Reports) -> bool {
        let own = &command[Report::own(command)..];
        let first = own.first().map(String::as_str);
        matches!(first, Some("bash" | "cargo" | "forge"))
            || reports.program(own).is_some()
    }

    /// Whether `command` starts a program that is known or one of `reports`, or none at all.
    fn is_told(command: &[String], reports: &Reports) -> bool {
        let own = &command[Report::own(command)..];
        let mut words = own.iter().skip(1).map(String::as_str);
        let does = words.find(|word| !word.starts_with('+'));
        reports.program(own).is_some()
            || does.is_some_and(|word| UNTESTED.contains(&word))
    }

    /// The call that runs `command` and tells of its tests, by `reports` where they name its program; `command` itself where it
    /// may start a program of another kind.
    pub fn command(&self, mut command: Vec<String>, reports: &Reports) -> Vec<String> {
        if !Report::covers(&command, reports) {
            return command;
        }
        let mut own = command.split_off(Report::own(&command));
        let builds = own.iter().any(|word| word == "cargo");
        let kind = if builds { "builds" } else { "job" };
        let call = |kind: &str| {
            ["bash", "-c", SCRIPT, "report", &self.0, kind].map(str::to_owned)
        };
        command.extend(call(kind));
        if let Some(program) = reports.program(&own) {
            command.extend(call(program.name()));
        }
        if let Some(reporter) = reports.started(&own) {
            // The script puts the file's place there.
            reporter.asked_of(&mut own, &format!("{}file", self.0));
        }
        command.extend(own);
        command
    }

    /// What `line` of the job's output marks; none for a line of a command.
    pub(crate) fn read<'l>(&self, line: &'l str) -> Option<Mark<'l>> {
        let mut words = line.strip_prefix(&self.0)?.split_whitespace();
        let mark = match (words.next()?, words.next()) {
            ("starts", Some(name)) => {
                let mut programs = Program::ALL.into_iter();
                Mark::Starts(programs.find(|program| program.name() == name)?)
            }
            ("report", Some(piece)) => Mark::Piece(piece),
            ("ended", Some(code)) => Mark::Ended(code.parse().ok()?),
            ("turns", Some(many)) => Mark::Turns(many.parse().ok()?),
            ("lacks", None) => Mark::Lacks,
            _ => return None,
        };
        words.next().is_none().then_some(mark)
    }
}

/// Why a report tells nothing.
#[derive(Debug, thiserror::Error)]
enum Unread {
    #[error("it is larger than {LARGEST} bytes")]
    TooLarge,
    #[error("it is not whole: {0}")]
    Cut(#[from] base64::DecodeError),
    #[error("it is not whole: {0}")]
    Packed(#[from] io::Error),
    #[error("it does not read: {0}")]
    Json(#[from] serde_json::Error),
    #[error("it is none in the form of JUnit")]
    Junit,
}

/// A report as it comes, in pieces.
#[derive(Debug, Default)]
struct Pieces(String);

impl Pieces {
    /// One piece over the limit stays, by which the whole is too large.
    fn add(&mut self, piece: &str) {
        if self.0.len() as u64 <= LARGEST {
            self.0.push_str(piece);
        }
    }

    /// The report; none where the program gave none.
    fn whole(&self) -> Result<Option<Vec<u8>>, Unread> {
        if self.0.is_empty() {
            return Ok(None);
        }
        if self.0.len() as u64 > LARGEST {
            return Err(Unread::TooLarge);
        }
        let packed = STANDARD.decode(&self.0)?;
        let mut report = Vec::new();
        GzDecoder::new(packed.as_slice())
            .take(LARGEST + 1)
            .read_to_end(&mut report)?;
        match report.len() as u64 > LARGEST {
            true => Err(Unread::TooLarge),
            false => Ok(Some(report)),
        }
    }
}

/// What Playwright reports.
#[derive(Deserialize)]
struct Pages {
    stats: PageStats,
    /// What stopped it beside a test, such as a file that does not compile.
    #[serde(default)]
    errors: Vec<IgnoredAny>,
}

#[derive(Deserialize)]
struct PageStats {
    expected: u64,
    unexpected: u64,
    /// These passed at a later try.
    flaky: u64,
}

/// What jest reports, and vitest in the same form.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Suites {
    num_passed_tests: u64,
    num_failed_tests: u64,
    /// The files with a failure, also one that stopped its tests before the first.
    num_failed_test_suites: u64,
}

/// A test program that has begun and not ended.
#[derive(Debug)]
struct Started {
    program: Program,
    /// How many tests its text tells of; none where no line does.
    told: Option<u64>,
    pieces: Pieces,
}

/// What a command tells of its tests, as its output is read.
#[derive(Debug)]
pub(crate) struct Tests {
    /// Whether each test program of it is told by the script.
    covered: bool,
    now: Option<Started>,
    /// Of the programs that ended; none where the command says nothing of any.
    tested: Option<Tested>,
    turns: Option<Turns>,
    /// Whether cargo says that a package is missing.
    pub(crate) lacks: bool,
    /// Whether a program reports what stopped it beside its tests.
    pub(crate) broke: bool,
    /// Whether the browser tests ended without a report, so that they never began.
    pub(crate) unstarted: bool,
}

impl Tests {
    pub(crate) fn of(command: &[String], reports: &Reports) -> Tests {
        let covered = Report::covers(command, reports);
        // A program that is known tells of itself once it starts.
        let begins = match Report::is_told(command, reports) {
            true => Tested::Nothing,
            false => Tested::Unknown,
        };
        Tests {
            covered,
            now: None,
            // A script may start a program that nobody told of here, whose words alone tell it.
            tested: (covered && !Report::is_script(command)).then_some(begins),
            turns: None,
            lacks: false,
            broke: false,
            unstarted: false,
        }
    }

    /// What is known of its tests; none where no program is told and no line tells of any.
    pub(crate) fn tested(&self) -> Option<Tested> {
        let cut = self.now.as_ref().map(|_| Tested::Unknown);
        self.tested.into_iter().chain(cut).reduce(Tested::and)
    }

    /// Reads a line of the command itself.
    pub(crate) fn line(&mut self, line: &str) {
        let count = |pattern: &Regex| {
            let numbers = pattern.captures_iter(line).map(|found| {
                let numbers = found.iter().skip(1).flatten();
                let numbers =
                    numbers.filter_map(|number| number.as_str().parse::<u64>().ok());
                numbers.fold(0, u64::saturating_add)
            });
            numbers.reduce(u64::saturating_add)
        };
        if let Some(now) = &mut self.now {
            let told = now.program.text().and_then(count);
            now.told = now.told.into_iter().chain(told).reduce(u64::saturating_add);
        } else if !self.covered {
            let told = [&*CARGO, &*VITEST].into_iter().filter_map(count);
            self.tested = self
                .tested
                .into_iter()
                .chain(told.map(Tested::Ran))
                .reduce(Tested::and);
        }
    }

    /// Reads a line of the script, and gives what the log says for it.
    pub(crate) fn mark(&mut self, mark: Mark<'_>) -> Vec<String> {
        match mark {
            Mark::Starts(program) => {
                self.ends(None);
                self.now = Some(Started {
                    program,
                    told: None,
                    pieces: Pieces::default(),
                });
                Vec::new()
            }
            Mark::Piece(piece) => {
                if let Some(now) = &mut self.now {
                    now.pieces.add(piece);
                }
                Vec::new()
            }
            Mark::Ended(code) => self.ends(Some(code)),
            Mark::Turns(many) => {
                self.turns = Some(Turns::of(many));
                Vec::new()
            }
            Mark::Lacks => {
                self.lacks = true;
                Vec::new()
            }
        }
    }

    /// The program that goes on ended with `code`; none where it said no end.
    fn ends(&mut self, code: Option<i32>) -> Vec<String> {
        let Some(now) = self.now.take() else {
            return Vec::new();
        };
        let report = now.pieces.whole();
        let mut lines = Vec::new();
        let ran = match now.program {
            Program::Cargo | Program::Forge => Ok(now.told),
            Program::Nextest => Tests::nextest(code, report),
            Program::Playwright => self.pages(code, report),
            Program::Named(Form::Junit) => Tests::junit(report),
            Program::Named(Form::Jest) => self.suites(report),
            Program::Turn => {
                let Some(turns) = &mut self.turns else {
                    return lines;
                };
                let is_first = turns.is_new();
                let read = report.and_then(|report| {
                    let read = report.map(|report| serde_json::from_slice(&report));
                    Ok(read.transpose()?)
                });
                let (suites, why) = match read {
                    Ok(suites) => (suites, None),
                    Err(why) => (None, Some(why)),
                };
                lines = turns.next(suites);
                // The other words run the same tests again.
                if !is_first {
                    return lines;
                }
                why.map_or_else(|| Ok(turns.ran()), Err)
            }
        };
        let ran = ran.unwrap_or_else(|why| {
            tracing::warn!(program = now.program.name(), %why, "co run: a report of tests is not read");
            None
        });
        let tested = ran.map_or(Tested::Unknown, Tested::Ran);
        self.tested = Some(self.tested.map_or(tested, |before| before.and(tested)));
        lines
    }

    /// How many tests nextest ran; none where that is not known.
    fn nextest(
        code: Option<i32>,
        report: Result<Option<Vec<u8>>, Unread>,
    ) -> Result<Option<u64>, Unread> {
        let Some(report) = report? else {
            return Ok((code == Some(NO_TESTS)).then_some(0));
        };
        let report = String::from_utf8_lossy(&report);
        let sums = JUNIT.captures(&report).ok_or(Unread::Junit)?;
        let sum = |at: usize| sums[at].parse::<u64>().map_err(|_| Unread::Junit);
        Ok(Some(sum(1)?.saturating_sub(sum(2)?)))
    }

    /// The same of a report in the form of JUnit.
    fn junit(report: Result<Option<Vec<u8>>, Unread>) -> Result<Option<u64>, Unread> {
        let Some(report) = report? else {
            return Ok(None);
        };
        let report = String::from_utf8_lossy(&report);
        let report = PRINTED.replace_all(&report, "");
        if !report.contains("<testsuite") {
            return Err(Unread::Junit);
        }
        let (mut tests, mut skipped) = (0_u64, 0);
        for case in CASE.captures_iter(&report) {
            tests += u64::from(case.get(1).is_some());
            skipped += u64::from(case.get(2).is_some());
        }
        Ok(Some(tests.saturating_sub(skipped)))
    }

    /// The same of one in the form of jest, with whether a file stopped it.
    fn suites(
        &mut self,
        report: Result<Option<Vec<u8>>, Unread>,
    ) -> Result<Option<u64>, Unread> {
        let Some(report) = report? else {
            return Ok(None);
        };
        let suites: Suites = serde_json::from_slice(&report)?;
        self.broke |= suites.num_failed_test_suites > 0;
        let ran = suites.num_passed_tests;
        Ok(Some(ran.saturating_add(suites.num_failed_tests)))
    }

    /// The same of Playwright, with what else it says of them.
    fn pages(
        &mut self,
        code: Option<i32>,
        report: Result<Option<Vec<u8>>, Unread>,
    ) -> Result<Option<u64>, Unread> {
        let Some(report) = report? else {
            self.unstarted |= code.is_some_and(|code| code != 0);
            return Ok(None);
        };
        let Pages { stats, errors } = serde_json::from_slice(&report)?;
        self.broke |= !errors.is_empty();
        let ran = [stats.expected, stats.unexpected, stats.flaky];
        Ok(Some(ran.into_iter().fold(0, u64::saturating_add)))
    }
}
