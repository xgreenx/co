//! `disk.toml`: what may go from the machine's disk, because it can be built or fetched again.

use std::{
    io,
    path::{
        Path,
        PathBuf,
    },
};

use co_core::{
    Build,
    CommandRunner,
    ConfigError,
    Positions,
    Refusal,
    Repo,
    SwitchPosition,
    Switches,
};
use serde::Deserialize;

use crate::{
    finished::FinishedRules,
    unpressed::ByItself,
};

/// What may go. A folder named nowhere here stays. A path starts at the account's home.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DiskRules {
    /// The repositories whose clones' build folders may go.
    pub repos: Vec<Repo>,
    /// The folders that hold clones side by side, each clone's build folder at its own top. Who borrows from a
    /// clone is looked for in all that stands beside these folders too, but not beside one at the home's own top.
    pub clones: Vec<PathBuf>,
    /// The build folders that stand in no clone.
    #[serde(default)]
    pub builds: Vec<PathBuf>,
    /// The folders of what was fetched.
    #[serde(default)]
    pub caches: Vec<Cache>,
    /// The repositories of Docker's images that may go, as Docker prints them: their registry holds each image too.
    #[serde(default)]
    pub images: Vec<String>,
    /// What stays, with everything in it and every folder above it.
    #[serde(default)]
    pub keep: Vec<PathBuf>,
    /// When the disk is freed without a press; none where it waits for one.
    pub by_itself: Option<ByItself>,
    /// When a folder of work that is done goes; none where each stays.
    pub finished: Option<FinishedRules>,
}

impl Switches for DiskRules {
    fn switches(&self) -> Positions {
        let DiskRules {
            by_itself,
            finished,
            repos: _,
            clones: _,
            builds: _,
            caches: _,
            images: _,
            keep: _,
        } = self;
        let finished = match finished {
            None => SwitchPosition::Off,
            Some(rules) if rules.only_names => SwitchPosition::Told,
            Some(_) => SwitchPosition::On,
        };
        vec![
            ("by_itself".to_owned(), by_itself.is_some().into()),
            ("finished".to_owned(), finished),
        ]
    }
}

impl DiskRules {
    /// The file's name in the build folder.
    pub const FILE: &'static str = "disk.toml";

    /// The rules in `build`.
    pub fn of(build: &Build) -> Result<DiskRules, ConfigError> {
        build.read(DiskRules::FILE)
    }

    /// The rules as origin's main last held them: a line of the working tree alone lets nothing go.
    pub fn on_main(
        build: &Build,
        runner: &dyn CommandRunner,
    ) -> Result<DiskRules, Refusal> {
        build.read_on_main(DiskRules::FILE, runner)
    }

    /// What the settings keep and is not there below `home`, such as a folder that was removed or a misspelt one: it holds
    /// nothing back.
    pub fn lost(&self, home: &Path) -> Result<Vec<&Path>, KeepError> {
        let mut lost = Vec::new();
        for keep in &self.keep {
            let is_there = home.join(keep).try_exists();
            if !is_there.map_err(|source| KeepError {
                keep: keep.clone(),
                source,
            })? {
                lost.push(keep.as_path());
            }
        }
        Ok(lost)
    }

    /// That the settings keep what is not there below `home`, or what does not read, in a sentence; none where all is there.
    pub fn told_of_keep(&self, home: &Path) -> Option<String> {
        match self.lost(home) {
            Ok(lost) if lost.is_empty() => None,
            Ok(lost) => {
                let lost: Vec<_> =
                    lost.iter().map(|keep| keep.display().to_string()).collect();
                Some(format!(
                    "the settings keep what is not there, which holds nothing back: {}",
                    lost.join(", ")
                ))
            }
            Err(why) => Some(why.to_string()),
        }
    }
}

/// Why nothing goes: nobody can tell whether this is there, which the settings keep.
#[derive(Debug, thiserror::Error)]
#[error("nothing goes while the settings keep {}, which does not read: {source}", .keep.display())]
pub struct KeepError {
    /// What the settings keep.
    pub keep: PathBuf,
    /// What the system said.
    pub source: io::Error,
}

/// A folder of what a program fetched and fetches again.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cache {
    /// Where it stands.
    pub path: PathBuf,
    /// The files the program locks while it works in it.
    #[serde(default)]
    pub locks: Vec<PathBuf>,
    /// Whether it goes at a press alone.
    #[serde(default)]
    pub by_press: bool,
}
