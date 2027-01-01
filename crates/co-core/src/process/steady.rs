//! Git over a clone whose settings others may have written, for reads of its objects.

use super::{
    Command,
    CommandRunner,
    Done,
    GitVersion,
    RunError,
    System,
};

/// The exit code of a git that can't read its arguments.
const MISREAD: i32 = 129;

/// Runs each git with the switches of [`Command::STEADY`], and has it fetch nothing that the clone lacks and replace no
/// object: a clone's settings can name the program that fetches, and its refs other files for a commit. A git too old for
/// the switches is [`RunError::OldGit`].
#[derive(Clone, Copy, Debug, Default)]
pub struct SteadyGit(System);

impl CommandRunner for SteadyGit {
    fn run(&self, command: &Command) -> Result<Done, RunError> {
        let done = self.0.run(&command.steadied())?;
        if done.code != Some(MISREAD) {
            return Ok(done);
        }
        // One that tells no version is not known to be old, so its first answer stands.
        let version = self.0.run(&command.asks_version()).ok();
        let found = version.and_then(|version| {
            String::from_utf8_lossy(&version.stdout).trim().parse().ok()
        });
        match found {
            Some(found) if found < GitVersion::OLDEST => Err(RunError::OldGit(found)),
            Some(_) | None => Ok(done),
        }
    }
}
