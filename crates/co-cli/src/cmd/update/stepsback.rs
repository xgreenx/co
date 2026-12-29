//! What starts the build of a version, which nobody waits for.

use co_core::{
    Command,
    CommandRunner,
    Done,
    RunError,
};
use co_sys::Behind;

/// Starts each program behind those that somebody waits for.
pub(crate) struct StepsBack<'r>(pub(crate) &'r dyn CommandRunner);

impl CommandRunner for StepsBack<'_> {
    fn run(&self, command: &Command) -> Result<Done, RunError> {
        let own = command.argv();
        let words = Behind::Awaited
            .words()
            .iter()
            .map(|word| (*word).to_owned());
        let behind = command.clone().with_argv(words.chain(own.iter().cloned()));
        // What fails is told by its own name.
        let program = own.first().cloned().unwrap_or_default();
        Ok(Done {
            program,
            ..self.0.run(&behind)?
        })
    }
}
