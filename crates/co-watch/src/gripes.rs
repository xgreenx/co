//! The gripes `co gripe` keeps: once a day the manager hears those that cost the most time and that nobody answered.

use std::{
    sync::Arc,
    time::Duration,
};

use co_core::{
    Build,
    MANAGER,
    Refusal,
};
use co_ledger::{
    Gripes,
    gripes::{
        Shown,
        Standing,
    },
};
use co_messages::messages::record::Wake;
use co_store::{
    stamp::UtcDay as _,
    store::ReadStore,
};
use jiff::Timestamp;
use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    day::{
        DAY,
        NextDay as _,
    },
    duty::{
        Duty,
        Tell,
    },
};

/// How many of them the notice shows.
const TOP: usize = 5;

/// The gripes duty: one pass as each UTC day starts. Its notice waits for the manager's next wake.
pub struct TopGripes {
    /// The store, whose gripes log and plans it reads.
    pub store: Arc<ReadStore>,
    /// The company's settings, which name the tasks that stay with their members.
    pub build: Build,
}

/// What the gripes duty keeps between passes.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct GripesTold {
    /// When the last pass ran.
    #[serde(default)]
    pub at: Option<Timestamp>,
}

impl Duty for TopGripes {
    const NAME: &'static str = "gripes";
    const EVERY: Duration = DAY;
    /// Its words go to leads and managers alone.
    const WAITS: bool = false;
    type Told = GripesTold;
    type Error = Refusal;

    /// When the next UTC day starts.
    fn next(&self, now: Timestamp) -> Option<Timestamp> {
        now.next_day()
    }

    fn pass(
        &mut self,
        told: &mut GripesTold,
        now: Timestamp,
    ) -> Result<Vec<Tell>, Refusal> {
        if told.at.is_some_and(|last| last.utc_day() >= now.utc_day()) {
            return Ok(Vec::new());
        }
        let closed = self.build.closed_tasks()?;
        let gripes = Gripes::of(&*self.store)?;
        let open = gripes.open(&*self.store)?;
        told.at = Some(now);
        let (shown, hidden): (Vec<_>, Vec<_>) = open
            .iter()
            .partition(|gripe| gripe.shows(|task| closed.named(task).is_none()));
        if open.is_empty() {
            return Ok(Vec::new());
        }
        let mut text = format!(
            "What costs the members time, {} open. End each with `co gripes end <id>` and `--subtask`, `--decision` or \
             `--no`; `co gripes` lists them all.\n",
            open.len()
        );
        for gripe in shown.into_iter().take(TOP) {
            let standing = Standing::Open;
            text.push_str(&Shown { gripe, standing }.to_string());
        }
        if !hidden.is_empty() {
            text.push_str(&format!(
                "{} more of tasks that stay with their members\n",
                hidden.len()
            ));
        }
        Ok(vec![Tell::notice(MANAGER, text.trim_end(), Wake::Ride)])
    }
}
