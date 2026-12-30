//! The files of a run as they go to another machine.

use std::path::Path;

use co_core::{
    CommandRunner,
    Sha,
};

use super::{
    Pack,
    Stays,
};

/// What goes over with a job.
pub trait Carries {
    /// What a machine that holds the tree `held` lacks of them.
    fn pack(&self, held: Option<&Sha>) -> Result<Pack, Stays>;
}

/// The files of a tree.
pub(crate) struct Files<'a> {
    /// The clone that holds it.
    pub(crate) clone: &'a Path,
    pub(crate) tree: &'a Sha,
    /// The folder of [`Away::joined`](super::Away::joined).
    pub(crate) joined: &'a Path,
    /// Starts git.
    pub(crate) runner: &'a dyn CommandRunner,
}

impl Carries for Files<'_> {
    fn pack(&self, held: Option<&Sha>) -> Result<Pack, Stays> {
        Pack::of(self.clone, self.tree, held, self.joined, self.runner)
    }
}
