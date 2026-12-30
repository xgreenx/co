//! `co run show`: the end of a run as the message to its owner tells it.

use clap::Args;
use co_core::Refusal;
use co_watch::runends::RunEnd;

use super::{
    ListArgs,
    Queue,
};

/// `co run show`.
#[derive(Debug, Args)]
pub struct ShowArgs {
    /// The numbers of the runs.
    #[arg(value_name = "ID", required = true)]
    ids: Vec<u64>,
}

impl ShowArgs {
    /// The end of each run that is over, then the line of the list for each that is not.
    pub(super) fn run(self, queue: &Queue<'_, '_>) -> Result<String, Refusal> {
        let (mut said, mut open) = (String::new(), Vec::new());
        for id in self.ids {
            let seen = queue.runs.one(id)?;
            if seen.state.open() {
                open.push(id);
                continue;
            }
            let end = RunEnd {
                runs: &queue.runs,
                build: queue.company.build(),
                seen: &seen,
            };
            said.push_str(&end.text());
            said.push('\n');
        }
        if !open.is_empty() {
            let open = ListArgs {
                ids: open,
                all: false,
            };
            said.push_str(&open.run(queue)?);
        }
        Ok(said)
    }
}
