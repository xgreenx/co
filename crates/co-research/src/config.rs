//! `build/research.toml`: where researches stand, and what they may cost.

use std::path::{
    Path,
    PathBuf,
};

use co_core::{
    Build,
    ConfigError,
    Home,
};
use serde::Deserialize;

/// `build/research.toml`. Each price is in dollars at list price.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResearchToml {
    /// The folder of the researches, under the home.
    folder: PathBuf,
    /// The most one round may cost before the manager says yes to it.
    pub round_dollars: f64,
    /// The most all rounds of one research may cost before the manager says yes to the next.
    pub research_dollars: f64,
    /// What one step of an answer costs with its share of the judges, until a round has told.
    pub step_dollars: f64,
}

impl ResearchToml {
    /// The file's name in the build folder.
    pub const FILE: &str = "research.toml";

    /// The file in `build`; none where the company has none.
    pub fn of(build: &Build) -> Result<Option<ResearchToml>, ConfigError> {
        build.read_if_there(ResearchToml::FILE)
    }

    /// The folder of the researches.
    pub fn folder(&self, home: &Home) -> PathBuf {
        home.path().join(Path::new(&self.folder))
    }
}
