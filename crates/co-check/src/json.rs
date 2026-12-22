//! Programs whose standard output is one JSON document.

use std::time::Duration;

use co_core::{Command, CommandRunner};
use serde::de::DeserializeOwned;

use crate::report::Unread;

/// How long one read may take.
const DEADLINE: Duration = Duration::from_secs(30);

/// Reads the JSON a program prints.
pub(crate) trait Json {
    /// The document `argv` prints.
    fn json<T: DeserializeOwned>(&self, argv: &[&str]) -> Result<T, Unread>;
}

impl Json for dyn CommandRunner + '_ {
    fn json<T: DeserializeOwned>(&self, argv: &[&str]) -> Result<T, Unread> {
        let command = Command::new(argv.iter().map(|&arg| arg.to_owned()), DEADLINE);
        let done = self.run(&command)?.checked()?;
        serde_json::from_slice(&done.stdout)
            .map_err(|e| Unread::new(format!("{} answered in another shape: {e}", done.program)))
    }
}
