use std::path::Path;

use co_core::{
    Command,
    CommandRunner,
    Done,
    RunError,
    System,
};

/// The system's processes, for clones that a test made itself: where the system has no sandbox, as on Linux, a command
/// that would start in one starts without it.
#[derive(Clone, Copy, Debug)]
pub struct AnySystem;

impl CommandRunner for AnySystem {
    fn run(&self, command: &Command) -> Result<Done, RunError> {
        let system = System::default();
        let [program, words @ ..] = command.argv() else {
            return system.run(command);
        };
        if !program.ends_with("/sandbox-exec") || Path::new(program).exists() {
            return system.run(command);
        }
        // What starts inside stands after the profile, which `-p` names.
        let inside = words
            .iter()
            .skip_while(|word| *word != "-p")
            .skip(2)
            .cloned();
        system.run(&command.clone().with_argv(inside))
    }
}
