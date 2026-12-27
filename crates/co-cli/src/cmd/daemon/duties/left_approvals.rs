use co_core::Refusal;

use super::Starting;
use crate::cmd::daemon::{
    common::Common,
    serves::Serves,
};

impl Starting<'_> {
    /// Starts what takes back an approval that a dead run left, for the company's daemon alone.
    pub(crate) fn left_approvals(&mut self) -> Result<(), Refusal> {
        let Common { daemon, .. } = self.common;
        if daemon.serves == Serves::Company {
            match daemon.left_approvals() {
                Ok(Some(left)) => self.start(left)?,
                Ok(None) => {}
                Err(error) => {
                    tracing::error!(%error, "co daemon: no approval that a dead run left is taken back")
                }
            }
        }
        Ok(())
    }
}
