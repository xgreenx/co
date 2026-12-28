use std::sync::Arc;

use co_core::Refusal;
use co_watch::pace::{
    Budget,
    Pace,
};

use super::Starting;
use crate::cmd::daemon::{
    common::Common,
    spent::TallySpending,
};

impl Starting<'_> {
    /// Starts [`Pace`], for the file of the accounts that the settings name.
    pub(crate) fn pace(&mut self) -> Result<(), Refusal> {
        let Common {
            daemon,
            room,
            tally,
            ..
        } = self.common;
        let home = daemon.home.clone();
        let spending = TallySpending {
            tally: tally.clone(),
            standings: Arc::new(daemon.standings(room)),
        };
        self.start_live(&daemon.parts.budget, move |Budget { accounts, counted }| {
            Some(Pace {
                file: home.path().join(accounts.as_ref()?),
                counted: counted.as_ref().map(|counted| home.path().join(counted)),
                spending: spending.clone(),
            })
        })
    }
}
