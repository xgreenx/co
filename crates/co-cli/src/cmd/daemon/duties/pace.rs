use co_core::Refusal;
use co_watch::pace::{Budget, Pace};

use super::Starting;
use crate::cmd::daemon::common::Common;
use crate::cmd::daemon::spent::TallySpending;

impl Starting<'_> {
    /// Starts [`Pace`], where the settings name the file of the accounts.
    pub(crate) fn pace(&mut self) -> Result<(), Refusal> {
        let Common {
            daemon, room, tally, ..
        } = self.common;
        if let Budget {
            accounts: Some(file),
            counted,
        } = daemon.parts.budget.clone()
        {
            let limits = daemon.limits()?;
            let spending = TallySpending {
                tally: tally.clone(),
                standings: daemon.standings(room, limits.clone()),
                limits,
            };
            let pace = Pace {
                file: daemon.home.path().join(file),
                counted: counted.map(|counted| daemon.home.path().join(counted)),
                spending,
            };
            self.start(pace)?;
        }
        Ok(())
    }
}
