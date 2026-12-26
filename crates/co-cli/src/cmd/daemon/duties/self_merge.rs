use co_core::Refusal;
use co_watch::selfmerge::Unmerged;

use crate::cmd::daemon::common::Common;
use crate::cmd::daemon::serves::Serves;

use super::Starting;

impl Starting<'_> {
    /// Starts what merges the complete lines, else [`Unmerged`], which says why none merges by itself.
    pub fn self_merge(&mut self) -> Result<(), Refusal> {
        let common = self.common;
        let Common {
            daemon,
            room,
            staff,
            merges,
            ..
        } = common;
        let merging = match daemon.serves {
            Serves::Rehearsal(_) => Err("a rehearsal merges nothing".to_owned()),
            Serves::Company | Serves::Copy(_) => daemon
                .self_merging(room, staff, common.sending(), merges.clone())
                .map_err(|error| error.to_string()),
        };
        match merging {
            Ok(merging) => self.start(merging)?,
            Err(error) => {
                tracing::error!(%error, "co daemon: no merge line merges by itself");
                let unmerged = Unmerged {
                    sending: common.sending(),
                    why: error,
                    news: merges.clone(),
                };
                self.start(unmerged)?;
            }
        }
        Ok(())
    }
}
