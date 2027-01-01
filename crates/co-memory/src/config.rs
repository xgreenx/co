//! `build/memory.toml`: where a member's note goes.

use co_core::{
    Build,
    ConfigError,
    Positions,
    Switches,
};
use serde::Deserialize;

use crate::Model;

/// The table in the build folder.
pub const FILE: &str = "memory.toml";

/// `build/memory.toml`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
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
}

impl Switches for MemoryToml {
    fn switches(&self) -> Positions {
        let MemoryToml {
            only_way,
            model: _,
            describes,
        } = self;
        vec![
            ("only_way".to_owned(), (*only_way).into()),
            ("describes".to_owned(), (*describes).into()),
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
