//! `tests.toml`: how the runners of tests tell how many ran.

use std::sync::{
    Arc,
    LazyLock,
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
#[derive(Clone, Debug)]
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
#[derive(Clone, Debug, Deserialize)]
#[serde(try_from = "Row")]
struct Runner {
    name: String,
    counts: Counts,
    /// Whether the lines of others count nothing beside its own.
    alone: bool,
    /// How it reports its tests, where a run on another machine starts it itself.
    reporter: Option<Reporter>,
}

/// How its output tells the number of tests.
#[derive(Clone, Debug)]
enum Counts {
    /// By a line that sums the run up: the first group of each match of `number` there is a count of tests.
    Summed { summary: Regex, number: Regex },
    /// By a line for each test.
    Each(Regex),
}

/// A row as the file has it.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Row {
    name: String,
    summary: Option<String>,
    number: Option<String>,
    each: Option<String>,
    #[serde(default)]
    alone: bool,
    report: Option<Written>,
}

/// Why a row tells no number of tests.
#[derive(Debug, thiserror::Error)]
enum RowError {
    #[error(
        "the runner {0:?} needs either `summary` and `number`, or `each`; one that co knows may have `report` alone"
    )]
    Neither(String),
    #[error("the `number` of the runner {0:?} has no group that holds the number")]
    NoGroup(String),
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
            mut alone,
            report,
        } = row;
        let counts = match (summary, number, each) {
            (Some(summary), Some(number), None) => {
                let number = Regex::new(&number)?;
                if number.captures_len() < 2 {
                    return Err(RowError::NoGroup(name));
                }
                Counts::Summed {
                    summary: Regex::new(&summary)?,
                    number,
                }
            }
            (None, None, Some(each)) => Counts::Each(Regex::new(&each)?),
            (None, None, None) if report.is_some() => {
                let Some(known) = SHIPPED.iter().find(|known| known.name == name) else {
                    return Err(RowError::Neither(name));
                };
                alone |= known.alone;
                known.counts.clone()
            }
            _ => return Err(RowError::Neither(name)),
        };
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
            alone,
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

/// How many tests the lines of an output tell of, as they are read.
#[derive(Debug, Default)]
pub(crate) struct Tally {
    /// By the runners that count alone; none where no line is of one.
    alone: Option<u64>,
    /// By the others.
    others: Option<u64>,
}

impl Tally {
    /// Reads `line`, by the first of `runners` that prints such a one.
    pub(crate) fn read(&mut self, runners: &Runners, line: &str) {
        let line = line.shown();
        let mut told = runners.0.iter().filter_map(|runner| {
            let told = runner.counts.told(&line)?;
            Some((runner.alone, told))
        });
        let Some((alone, told)) = told.next() else {
            return;
        };
        let sum = if alone {
            &mut self.alone
        } else {
            &mut self.others
        };
        *sum = Some(sum.unwrap_or(0).saturating_add(told));
    }

    /// The sum; none where no line told of tests.
    pub(crate) fn ran(&self) -> Option<u64> {
        self.alone.or(self.others)
    }
}

impl Runners {
    /// The runners of `build`, before those that co ships.
    pub fn of(build: &Build) -> Result<Runners, ConfigError> {
        let rows: Option<Rows> = build.read_if_there(FILE)?;
        let mut runners = rows.unwrap_or_default().runner;
        let own = runners.len();
        for known in SHIPPED.iter() {
            if !runners[..own]
                .iter()
                .any(|runner| runner.name == known.name)
            {
                runners.push(known.clone());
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

    /// How many tests a run's `output` tells of; none where no line does.
    pub fn ran(&self, output: &str) -> Option<u64> {
        let mut tally = Tally::default();
        for line in output.every_line() {
            tally.read(self, line);
        }
        tally.ran()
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
