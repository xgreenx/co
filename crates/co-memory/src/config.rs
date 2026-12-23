//! `build/memory.toml`: the curator's intake.

use std::path::{Component, Path, PathBuf};

use co_core::{Build, ConfigError};
use serde::Deserialize;

use crate::intake::{CuratorIntake, MemoryFolders};
use crate::memory_queue::MemoryQueue;

/// The table in the build folder.
pub const FILE: &str = "memory.toml";

/// `build/memory.toml`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MemoryToml {
    /// The curator's intake; off when the table is missing.
    #[serde(default)]
    intake: IntakeToml,
}

/// `[intake]`: where the curator's candidates queue, and whether the company's writers send them there.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
struct IntakeToml {
    /// Whether `co memory propose`, `co memory flag`, `co decision add` and memory-file writes send
    /// their candidates; it waits for the owner's word.
    live: bool,
    /// Whether `co hook write` refuses a write into a Claude project's memory folder.
    #[serde(default)]
    only_way: bool,
    /// The queue's JSONL file, under the home.
    queue: PathBuf,
    /// The Claude projects whose memory files reach the curator, each a folder name under `~/.claude/projects`.
    projects: Vec<String>,
}

impl MemoryToml {
    /// The map in `build`, read live: a hook in a product clone reads the main checkout's file.
    pub fn of(build: &Build) -> Result<MemoryToml, ConfigError> {
        toml::from_str(&build.text(FILE)?).map_err(|source| ConfigError::Toml {
            name: FILE.to_owned(),
            source: Box::new(source),
        })
    }

    /// Whether a new note goes through `co memory propose` alone, so a write into Claude Code's own memory folders is
    /// refused.
    pub fn only_way(&self) -> bool {
        self.intake.only_way
    }

    /// The curator's queue and memory folders under `home` while the intake is live; none while it is off.
    pub fn intake(&self, home: &Path) -> Result<Option<CuratorIntake>, ConfigError> {
        let IntakeToml {
            live, queue, projects, ..
        } = &self.intake;
        if !live {
            return Ok(None);
        }
        if queue.as_os_str().is_empty() {
            return Err(ConfigError::Empty {
                place: format!("{FILE}'s live [intake] queue"),
            });
        }
        if let Some(project) = projects.iter().find(|project| {
            !matches!(
                Path::new(project).components().collect::<Vec<_>>()[..],
                [Component::Normal(_)]
            )
        }) {
            return Err(ConfigError::NoFolder {
                place: format!("{FILE}'s [intake] project"),
                named: project.clone(),
            });
        }
        Ok(Some(CuratorIntake {
            queue: MemoryQueue::at(home.join(queue)),
            folders: MemoryFolders::of(home, projects.clone()),
        }))
    }
}
