use co_core::Refusal;

use super::Starting;
use crate::cmd::daemon::{
    common::Common,
    serves::Serves,
};

impl Starting<'_> {
    /// Starts what approves other people's pull requests from the App's account, for the company's daemon alone.
    pub(crate) fn app_approvals(&mut self) -> Result<(), Refusal> {
        let Common {
            daemon,
            room,
            staff,
            approvals,
            ..
        } = self.common;
        if daemon.serves == Serves::Company {
            match daemon.app_approvals(room, staff, approvals.clone()) {
                Ok(Some(approving)) => self.start(approving)?,
                Ok(None) => {}
                Err(error) => {
                    tracing::error!(%error, "co daemon: no pull request is approved from the application's account")
                }
            }
        }
        Ok(())
    }
}
