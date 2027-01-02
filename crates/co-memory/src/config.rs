//! `build/memory.toml`: where a member's note goes.

use std::collections::BTreeSet;

use co_core::{
    Build,
    ConfigError,
    Positions,
    RowEnd,
    Switches,
};
use serde::Deserialize;

use crate::{
    Model,
    finder::fit::Way,
};

/// The table in the build folder.
pub const FILE: &str = co_core::MEMORY;

/// `build/memory.toml`.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MemoryToml {
    /// Whether `co hook write` refuses a write into a Claude project's memory folder. The file must say it: a slip in the
    /// key would switch the refusal off.
    only_way: bool,
    /// The model of the search by meaning.
    #[serde(default)]
    model: Model,
    /// Whether the daemon has a model say of each text when it matters, which costs money.
    #[serde(default)]
    describes: bool,
    /// The looks for what fits a member's step.
    #[serde(default)]
    looks: LooksToml,
    /// Whom the end of a row asks what the next one would meet too.
    #[serde(default)]
    row_end: RowEnd,
}

/// `[looks]`: how the daemon finds what fits a member's step. Each way costs money, and each is off where the file does not say
/// otherwise.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct LooksToml {
    /// Whether the members' notes alone are searched, and of them none whose source is a decision that is overturned.
    clean: bool,
    /// Whether the situations of the texts are held against what the member does.
    situations: bool,
    /// Whether a small model says in sentences what the member does and comes to next, for the situations to be held against.
    sentences: bool,
    /// Whether small models read the short form of every text.
    reader: bool,
    /// The model that keeps of what the ways found what bears on the step. Without it nobody judges: the best few are handed over.
    writer: Option<String>,
    /// The most dollars that the looks of a UTC day may cost; none begins without it.
    dollars_a_day: f64,
}

impl LooksToml {
    /// That of `build`, read at each look.
    pub fn of(build: &Build) -> Result<LooksToml, ConfigError> {
        let file = build.read_if_there::<MemoryToml>(FILE)?;
        Ok(file.map(|file| file.looks).unwrap_or_default())
    }

    /// Whether they search the members' notes alone.
    pub fn clean(&self) -> bool {
        self.clean
    }

    /// The ways that are on.
    pub fn ways(&self) -> BTreeSet<Way> {
        let ways = [
            (Way::Situations, self.situations),
            (Way::Sentences, self.sentences),
            (Way::Reader, self.reader),
        ];
        let on = ways.into_iter().filter(|(_, is_on)| *is_on);
        on.map(|(way, _)| way).collect()
    }

    /// The model that keeps what bears; none where nobody judges.
    pub fn writer(&self) -> Option<&str> {
        self.writer.as_deref()
    }

    /// The most dollars of a day.
    pub fn dollars_a_day(&self) -> f64 {
        self.dollars_a_day
    }
}

impl Switches for MemoryToml {
    fn switches(&self) -> Positions {
        let MemoryToml {
            only_way,
            model: _,
            describes,
            looks,
            row_end,
        } = self;
        vec![
            ("only_way".to_owned(), (*only_way).into()),
            ("describes".to_owned(), (*describes).into()),
            ("looks.clean".to_owned(), looks.clean.into()),
            ("looks.situations".to_owned(), looks.situations.into()),
            ("looks.sentences".to_owned(), looks.sentences.into()),
            ("looks.reader".to_owned(), looks.reader.into()),
            ("looks.writer".to_owned(), looks.writer.is_some().into()),
            ("row_end.asks".to_owned(), row_end.asks_anybody().into()),
            (
                "row_end.drafts".to_owned(),
                row_end.drafts_for_anybody().into(),
            ),
        ]
    }
}

impl Model {
    /// The one that `build` names for the search by meaning, or the one of a company that names none.
    pub fn of(build: &Build) -> Result<Model, ConfigError> {
        let file = build.read_if_there::<MemoryToml>(FILE)?;
        Ok(file.map(|file| file.model).unwrap_or_default())
    }
}

impl MemoryToml {
    /// The table in `build`, read live: a hook in a product clone reads the main checkout's file.
    pub fn of(build: &Build) -> Result<MemoryToml, ConfigError> {
        build.read(FILE)
    }

    /// Whether the company of `build` has its texts described; not where no file says so.
    pub fn describes(build: &Build) -> Result<bool, ConfigError> {
        let file = build.read_if_there::<MemoryToml>(FILE)?;
        Ok(file.is_some_and(|file| file.describes))
    }

    /// Whether a new note goes through `co memory propose` alone, so a write into Claude Code's own memory folders is
    /// refused.
    pub fn only_way(&self) -> bool {
        self.only_way
    }
}
