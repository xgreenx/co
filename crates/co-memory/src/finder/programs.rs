//! The programs of the looks that run.

use std::path::Path;

use co_core::NotedPrograms;

/// The folder of the notes in the daemon's state folder.
const FOLDER: &str = "memory-looks";

/// The programs of one store's looks.
pub struct LookPrograms;

impl LookPrograms {
    /// Their notes below the daemon's state folder `state`.
    pub fn below(state: &Path) -> NotedPrograms {
        NotedPrograms::at(state.join(FOLDER))
    }
}
