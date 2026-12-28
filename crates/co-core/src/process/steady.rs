//! Git over a clone whose settings others may have written, for reads of its objects.

use super::{
    Command,
    CommandRunner,
    Done,
    RunError,
    System,
};

/// Runs each git with the switches of [`Command::STEADY`], and has it fetch nothing that the clone lacks and replace no
/// object: a clone's settings can name the program that fetches, and its refs other files for a commit.
#[derive(Clone, Copy, Debug, Default)]
pub struct SteadyGit(System);

impl CommandRunner for SteadyGit {
    fn run(&self, command: &Command) -> Result<Done, RunError> {
        self.0.run(&command.steadied())
    }
}
