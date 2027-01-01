//! `tests.toml`: how the runners of tests tell how many ran, and which failed.

use std::{
    ops::Deref,
    sync::{
        Arc,
        LazyLock,
    },
};

use co_core::{
    AsSeen as _,
    Build,
    ConfigError,
    EveryLine as _,
};
use regex::Regex;
use serde::Deserialize;

use crate::report::{
    Reporter,
    Tested,
    Written,
};

/// The settings' name in the build folder.
const FILE: &str = "tests.toml";
/// The options with which a run of tests runs none.
const RUNS_NONE: [&str; 3] = ["--no-run", "--list", "--help"];

/// The runners that co ships.
#[expect(
    clippy::expect_used,
    reason = "each test of a count reads the file, which no user can change"
)]
static SHIPPED: LazyLock<Vec<Runner>> = LazyLock::new(|| {
    let shipped: Rows = toml::from_str(include_str!("runners.toml"))
        .expect("the file of this folder reads");
    shipped.runner
});

/// The runners whose tests are counted: those of the settings, then those that co ships.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Runners(Arc<[Runner]>);

/// Those that co ships.
impl Default for Runners {
    fn default() -> Runners {
        Runners(SHIPPED.as_slice().into())
    }
}

/// A file of them.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Rows {
    #[serde(default)]
    runner: Vec<Runner>,
}

/// One runner.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(try_from = "Row")]
struct Runner {
    name: String,
    counts: Counts,
    /// A line that names a test that failed: its first group is the name.
    failed: Option<Pattern>,
    /// How it reports its tests, where a run on another machine starts it itself.
    reporter: Option<Reporter>,
}

/// A pattern of the settings: two are the same where they are written so.
#[derive(Clone, Debug)]
struct Pattern(Regex);

impl Pattern {
    fn new(written: &str) -> Result<Pattern, regex::Error> {
        Regex::new(written).map(Pattern)
    }
}

impl Deref for Pattern {
    type Target = Regex;

    fn deref(&self) -> &Regex {
        &self.0
    }
}

impl PartialEq for Pattern {
    fn eq(&self, other: &Pattern) -> bool {
        self.as_str() == other.as_str()
    }
}

impl Eq for Pattern {}

/// How its output tells the number of tests.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Counts {
    /// By a line that sums the run up: the first group of each match of `number` there is a count of tests.
    Summed { summary: Pattern, number: Pattern },
    /// By a line for each test.
    Each(Pattern),
}

/// A row as the file has it.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Row {
    name: String,
    summary: Option<String>,
    number: Option<String>,
    each: Option<String>,
    failed: Option<String>,
    report: Option<Written>,
}

/// Why a row tells no number of tests.
#[derive(Debug, thiserror::Error)]
enum RowError {
    #[error(
        "the runner {0:?} needs either `summary` and `number`, or `each`; one that co knows may have `failed` or `report` alone"
    )]
    Neither(String),
    #[error("the `{1}` of the runner {0:?} has no group that holds the {2}")]
    NoGroup(String, &'static str, &'static str),
    #[error(
        "no word of the `report` of the runner {0:?} holds `{{report}}`, the place of its file"
    )]
    NoPlace(String),
    #[error(transparent)]
    Pattern(#[from] regex::Error),
}

impl TryFrom<Row> for Runner {
    type Error = RowError;

    fn try_from(row: Row) -> Result<Runner, RowError> {
        let Row {
            name,
            summary,
            number,
            each,
            failed,
            report,
        } = row;
        let counts = match (summary, number, each) {
            (Some(summary), Some(number), None) => {
                let number = Pattern::new(&number)?;
                if number.captures_len() < 2 {
                    return Err(RowError::NoGroup(name, "number", "number"));
                }
                Counts::Summed {
                    summary: Pattern::new(&summary)?,
                    number,
                }
            }
            (None, None, Some(each)) => Counts::Each(Pattern::new(&each)?),
            (None, None, None) if report.is_some() || failed.is_some() => {
                let Some(known) = SHIPPED.iter().find(|known| known.name == name) else {
                    return Err(RowError::Neither(name));
                };
                known.counts.clone()
            }
            _ => return Err(RowError::Neither(name)),
        };
        let failed = failed.as_deref().map(Pattern::new).transpose()?;
        if failed
            .as_ref()
            .is_some_and(|failed| failed.captures_len() < 2)
        {
            return Err(RowError::NoGroup(name, "failed", "name"));
        }
        let reporter = report.map(|written| Reporter::of(&name, written));
        if reporter
            .as_ref()
            .is_some_and(|reporter| !reporter.has_place())
        {
            return Err(RowError::NoPlace(name));
        }
        Ok(Runner {
            name,
            counts,
            failed,
            reporter,
        })
    }
}

impl Counts {
    /// How many tests `line` tells of; none where it tells nothing of their number.
    fn told(&self, line: &str) -> Option<u64> {
        match self {
            Counts::Summed { summary, number } => summary.is_match(line).then(|| {
                let numbers = number.captures_iter(line);
                numbers
                    .filter_map(|found| found.get(1)?.as_str().parse::<u64>().ok())
                    .fold(0, u64::saturating_add)
            }),
            Counts::Each(each) => each.is_match(line).then_some(1),
        }
    }
}

impl Runners {
    /// The runners of `build`, before those that co ships.
    pub fn of(build: &Build) -> Result<Runners, ConfigError> {
        let rows: Option<Rows> = build.read_if_there(FILE)?;
        let mut runners = rows.unwrap_or_default().runner;
        let own = runners.len();
        for known in SHIPPED.iter() {
            let mut named = runners[..own].iter_mut();
            match named.find(|runner| runner.name == known.name) {
                // A row that says how it counts alone still names its failed tests as co knows.
                Some(row) if row.failed.is_none() => row.failed = known.failed.clone(),
                Some(_) => {}
                None => runners.push(known.clone()),
            }
        }
        Ok(Runners(runners.into()))
    }

    /// The same; those that co ships, with a warning, where the file does not read.
    pub fn readable(build: &Build) -> Runners {
        Runners::of(build).unwrap_or_else(|error| {
            tracing::warn!(%error, "co_run::runners::Runners::readable: the runners of tests do not read");
            Runners::default()
        })
    }

    /// How those that write a report do so.
    pub(crate) fn reporters(&self) -> impl Iterator<Item = &Reporter> {
        self.0.iter().filter_map(|runner| runner.reporter.as_ref())
    }

    /// How many tests `line` tells of, as the runner `name` prints it.
    pub(crate) fn told_by(&self, name: &str, line: &str) -> Option<u64> {
        let runner = self.0.iter().find(|runner| runner.name == name)?;
        runner.counts.told(&line.shown())
    }

    /// How many tests `line` tells of, by the first runner that prints such a one: it counts once.
    pub(crate) fn told(&self, line: &str) -> Option<u64> {
        let line = line.shown();
        self.0.iter().find_map(|runner| runner.counts.told(&line))
    }

    /// The test that `line` names as failed, by the first runner that prints such a one.
    pub fn failed<'l>(&self, line: &'l str) -> Option<&'l str> {
        let named = |runner: &Runner| runner.failed.as_ref()?.captures(line)?.get(1);
        self.0.iter().find_map(named).map(|name| name.as_str())
    }

    /// How many tests a run's `output` tells of, of every program that it started; none where no line does.
    pub fn ran(&self, output: &str) -> Option<u64> {
        let lines = output.every_line().into_iter();
        lines
            .filter_map(|line| self.told(line))
            .reduce(u64::saturating_add)
    }

    /// What the `output` of `command` tells of its tests; none where it tells of none and the command runs none.
    pub(crate) fn tested(&self, command: &[String], output: &str) -> Option<Tested> {
        let ran = self.ran(output).map(Tested::Ran);
        ran.or_else(|| self.run_by(command).then_some(Tested::Unknown))
    }

    /// Whether `command` runs tests: a word of it is `test` or the name of a runner.
    pub fn run_by(&self, command: &[String]) -> bool {
        let named = |word: &String| {
            let program = word.rsplit('/').next().unwrap_or(word);
            program == "test" || self.0.iter().any(|runner| runner.name == program)
        };
        command.iter().any(named)
            && !command
                .iter()
                .any(|word| RUNS_NONE.contains(&word.as_str()))
    }
}
