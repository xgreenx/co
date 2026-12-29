//! `tests.toml`: how the runners of tests tell how many ran.

use std::sync::LazyLock;

use co_core::{
    AsSeen as _,
    Build,
    ConfigError,
    EveryLine as _,
    pattern,
};
use regex::Regex;
use serde::Deserialize;

use crate::report::{
    Reporter,
    Reports,
    Tested,
    Written,
};

/// The settings' name in the build folder.
const FILE: &str = "tests.toml";
/// The options with which a run of tests runs none.
const RUNS_NONE: [&str; 3] = ["--no-run", "--list", "--help"];

/// How many tests ended, as cargo's own runner, nextest and Playwright sum them up.
static TALLY: LazyLock<Regex> = pattern!(
    r"^test result: \w+\. (\d+) passed; (\d+) failed;|^\s+Summary \[ *[\d.]+s\] (\d+) tests? run:|^  (\d+) (?:passed|failed|flaky)(?: \([\d.]+\w+\))?$"
);

/// The runners that the settings name.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Runners {
    #[serde(default)]
    runner: Vec<Runner>,
}

/// One runner.
#[derive(Debug, Deserialize)]
#[serde(try_from = "Row")]
struct Runner {
    name: String,
    counts: Counts,
    /// How it reports its tests, where a run on another machine starts it itself.
    reporter: Option<Reporter>,
}

/// How its output tells the number of tests.
#[derive(Debug)]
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
    report: Option<Written>,
}

/// Why a row tells no number of tests.
#[derive(Debug, thiserror::Error)]
enum RowError {
    #[error("the runner {0:?} needs either `summary` and `number`, or `each`")]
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
    /// The runners in `build`; none without the file.
    pub fn of(build: &Build) -> Result<Runners, ConfigError> {
        Ok(build.read_if_there(FILE)?.unwrap_or_default())
    }

    /// The same; none, with a warning, where the file does not read.
    pub fn readable(build: &Build) -> Runners {
        Runners::of(build).unwrap_or_else(|error| {
            tracing::warn!(%error, "co_run::runners::Runners::readable: the runners of tests do not read");
            Runners::default()
        })
    }

    /// How those that write a report do so.
    pub fn reports(&self) -> Reports {
        let reporters = self.runner.iter();
        Reports::of(reporters.filter_map(|runner| runner.reporter.clone()))
    }

    /// How many tests `line` of a run's output tells of; none where no runner prints such a line.
    fn told(&self, line: &str) -> Option<u64> {
        self.runner
            .iter()
            .find_map(|runner| runner.counts.told(line))
    }

    /// How many tests ended in all, as cargo, nextest, Playwright and each of these tell it in a run's `output`; none where
    /// none does. A line counts once.
    pub fn ran(&self, output: &str) -> Option<u64> {
        let lines = output.every_line().into_iter();
        let counts = lines.filter_map(|line| {
            let line = line.shown();
            Runners::tallied(&line).or_else(|| self.told(&line))
        });
        counts.reduce(u64::saturating_add)
    }

    /// How many tests `line` sums up, as cargo, nextest and Playwright do; none where it is no such line.
    fn tallied(line: &str) -> Option<u64> {
        let found = TALLY.captures(line)?;
        let counts = found.iter().skip(1).flatten();
        let counts = counts.filter_map(|count| count.as_str().parse::<u64>().ok());
        Some(counts.fold(0, u64::saturating_add))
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
            program == "test" || self.runner.iter().any(|runner| runner.name == program)
        };
        command.iter().any(named)
            && !command
                .iter()
                .any(|word| RUNS_NONE.contains(&word.as_str()))
    }
}
