//! `build/reader.toml`: the model that reads a note, what one reading may cost, and the clones it opens.

use std::{
    collections::BTreeMap,
    path::PathBuf,
};

use co_core::{
    Build,
    ConfigError,
    Home,
    Positions,
    Switches,
};
use co_ledger::decisions::{
    OrderToml,
    READER_FILE,
};
use jiff::{
    Timestamp,
    civil::Date,
};
use regex::Regex;
use serde::Deserialize;

use crate::programs::Programs;

/// The file's name in the build folder.
pub const FILE: &str = READER_FILE;

/// `build/reader.toml`.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReaderToml {
    /// The model, by its id in a model call.
    pub model: String,
    /// The most one reading may cost, in dollars at list price.
    pub dollars: f64,
    /// The most the readings that the daemon begins by itself may cost in a day of UTC; without it the daemon begins none.
    pub dollars_a_day: Option<f64>,
    /// Each repository's clone under the home, by `<owner>/<name>`.
    repositories: BTreeMap<String, PathBuf>,
    /// The programs whose help it reads beside the shipped ones, or in their place.
    program: Option<Programs>,
    /// The reading of each day; none without it.
    day: Option<DayToml>,
    /// The judging of the owner's decisions; none without it.
    pub decided: Option<DecidedToml>,
    /// The reading of rows against the owner's words; none without it.
    pub order: Option<OrderToml>,
}

/// `[decided]`: which of the owner's decisions are judged, each once it is done, on whether somebody can use it again.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DecidedToml {
    /// None that was recorded before this moment is judged.
    pub from: Timestamp,
    /// The most one judgement may cost, in dollars at list price, out of `dollars_a_day`.
    pub dollars: f64,
}

impl Switches for ReaderToml {
    fn switches(&self) -> Positions {
        let ReaderToml {
            day,
            model: _,
            dollars: _,
            dollars_a_day,
            repositories: _,
            program: _,
            decided,
            order,
        } = self;
        vec![
            ("day".to_owned(), day.is_some().into()),
            ("decided".to_owned(), decided.is_some().into()),
            ("dollars_a_day".to_owned(), dollars_a_day.is_some().into()),
            ("order".to_owned(), order.is_some().into()),
        ]
    }
}

impl ReaderToml {
    /// The model that reads the days, and how; none where the file has no `[day]`, or there is no file.
    pub fn days(build: &Build) -> Result<Option<(String, DayToml)>, ConfigError> {
        let file = build.read_if_there::<ReaderToml>(FILE)?;
        let Some((model, day)) = file.and_then(|file| Some((file.model, file.day?)))
        else {
            return Ok(None);
        };
        day.left_out()?;
        Ok(Some((model, day)))
    }
}

/// `[day]`: how what the company said in a day is read.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DayToml {
    /// The last day that is read.
    pub last: Date,
    /// The most its text may cost, in dollars at list price.
    pub dollars: f64,
    /// Where each day's list goes, under the home.
    folder: PathBuf,
    /// What keeps a turn out, beside what `page.toml` never shows: a pattern each.
    #[serde(default)]
    left_out: Vec<String>,
}

impl DayToml {
    /// The folder of the lists.
    pub fn folder(&self, home: &Home) -> PathBuf {
        home.path().join(&self.folder)
    }

    /// The patterns of what stays out.
    pub fn left_out(&self) -> Result<Vec<Regex>, ConfigError> {
        let patterns = self.left_out.iter().map(|pattern| Regex::new(pattern));
        patterns
            .collect::<Result<_, _>>()
            .map_err(|source| ConfigError::Pattern {
                place: format!("{FILE}: left_out under [day]"),
                source,
            })
    }
}

impl ReaderToml {
    /// The file in `build`.
    pub fn of(build: &Build) -> Result<ReaderToml, ConfigError> {
        build.read::<ReaderToml>(FILE)?.checked()
    }

    /// The file in `build`; none where there is no such file.
    pub fn if_there(build: &Build) -> Result<Option<ReaderToml>, ConfigError> {
        let file = build.read_if_there::<ReaderToml>(FILE)?;
        file.map(ReaderToml::checked).transpose()
    }

    /// This file, refused where its settings do not go together.
    fn checked(self) -> Result<ReaderToml, ConfigError> {
        self.day.as_ref().map(DayToml::left_out).transpose()?;
        if self.dollars_a_day.is_some_and(|day| day < self.dollars) {
            return Err(ConfigError::Short {
                place: format!("{FILE}: dollars_a_day"),
                part: "`dollars`, the most that one reading may cost",
            });
        }
        let day = self.dollars_a_day.unwrap_or_default();
        if self.decided.is_some_and(|judged| day < judged.dollars) {
            return Err(ConfigError::Short {
                place: format!("{FILE}: dollars_a_day"),
                part: "`dollars` under [decided], the most that one judgement may cost",
            });
        }
        if self.order.as_ref().is_some_and(|order| day < order.dollars) {
            return Err(ConfigError::Short {
                place: format!("{FILE}: dollars_a_day"),
                part: "`dollars` under [order], the most that one reading of a row may cost",
            });
        }
        Ok(self)
    }

    /// The programs whose help it reads.
    pub fn programs(&self) -> Programs {
        Programs::with(self.program.as_ref())
    }

    /// The repositories, each `<owner>/<name>`.
    pub fn repositories(&self) -> impl Iterator<Item = &str> {
        self.repositories.keys().map(String::as_str)
    }

    /// Each repository's clone, by `<owner>/<name>`.
    pub fn clones(&self, home: &Home) -> BTreeMap<String, PathBuf> {
        self.repositories
            .iter()
            .map(|(name, clone)| (name.clone(), home.path().join(clone)))
            .collect()
    }
}
