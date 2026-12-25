//! A build or a test that a line starts past the queue, though the queue starts it.

use std::fmt::{self, Display, Formatter};
use std::iter;

use co_run::Lanes;
use co_usage::shell::Ran;

use crate::cmd::hook::heard::SHELLS;

/// The first command of a line that belongs into the queue.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PastQueue {
    /// Its program and arguments; none for the queue's own script, whose command stands in one of them.
    command: Option<Vec<String>>,
}

impl PastQueue {
    /// What `line` starts past the queue whose settings are `lanes`, a shell's own line in it included.
    pub fn of(lanes: &Lanes, line: &str) -> Option<PastQueue> {
        Ran::all(line).into_iter().find_map(|ran| {
            if SHELLS.contains(&ran.program.as_str()) {
                let given = ran
                    .args
                    .iter()
                    .skip_while(|arg| !arg.starts_with('-') || !arg.ends_with('c'));
                // It is a part of `line`, so this ends.
                return given.skip(1).find_map(|inner| PastQueue::of(lanes, inner));
            }
            let command: Vec<String> = iter::once(ran.program).chain(ran.args).collect();
            lanes.queued_only(&command).then(|| PastQueue {
                command: lanes.admits(&command).is_ok().then_some(command),
            })
        })
    }
}

impl Display for PastQueue {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.write_str("Builds and tests go through the queue here. In the same folder: `co run add --task <task> -- ")?;
        match &self.command {
            Some(command) => f.write_str(&shlex::try_join(command.iter().map(String::as_str)).unwrap_or_default())?,
            None => f.write_str("<command>")?,
        }
        f.write_str("`. It tells you when the run has ended.")
    }
}
