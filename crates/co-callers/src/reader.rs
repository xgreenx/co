//! What makes the index of a commit, one for each language.

use crate::{
    Files,
    Index,
};
use co_core::Refusal;

/// Reads the code of one language.
pub trait Reader {
    /// Whether `paths`, those of a commit, hold code that it reads.
    fn reads(&self, paths: &[String]) -> bool;

    /// Whether it starts nothing of the project and is quick, so that it reads the head of each change whole. The changed
    /// files of another are held against the index of a commit before.
    fn heads_whole(&self) -> bool;

    /// The index of `at`, whose folder has the files of that commit with its submodules; else a sentence in our own words
    /// why there is none.
    fn index(&self, at: &Files<'_>) -> Result<Index, Refusal>;
}
