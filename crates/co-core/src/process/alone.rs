//! The start of a program that waits its turn.

use std::{
    io,
    process::{
        Child,
        Command,
        Output,
        Stdio,
    },
    sync::Mutex,
};

use crate::Whole as _;

/// Held on macOS while a program starts. The standard library makes a pipe there and only then closes it to other
/// programs: one started in between keeps it open, and the input of the first ends once the second does.
static STARTS: Mutex<()> = Mutex::new(());

/// A program that starts while no other one of this process does.
pub trait StartsAlone {
    /// Starts it as `spawn` does. Whoever starts one past this may hand it a pipe of another, or its own to another.
    fn start_alone(&mut self) -> io::Result<Child>;

    /// Starts it so without an input, and waits for its end and all it says.
    fn output_alone(&mut self) -> io::Result<Output>;
}

impl StartsAlone for Command {
    fn start_alone(&mut self) -> io::Result<Child> {
        let alone = cfg!(target_os = "macos").then(|| STARTS.lock().whole());
        let started = self.spawn();
        drop(alone);
        started
    }

    fn output_alone(&mut self) -> io::Result<Output> {
        self.stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .start_alone()?
            .wait_with_output()
    }
}
