use std::sync::Arc;

use co_core::Refusal;
use co_watch::selfmerge::Unmerged;

use super::Starting;
use crate::cmd::daemon::{
    common::Common,
    serves::Serves,
};

impl Starting<'_> {
    /// Starts what merges the complete lines, else [`Unmerged`], which says why none merges by itself; neither in a
    /// rehearsal.
    pub(crate) fn self_merge(&mut self) -> Result<(), Refusal> {
        let common = self.common;
        let Common {
            daemon,
            room,
            staff,
            merges,
            merge_looks,
            turns,
            ..
        } = common;
        // A rehearsal merges nothing, and that is no news.
        if matches!(daemon.serves, Serves::Rehearsal(_)) {
            return Ok(());
        }
        match daemon.self_merging(
            room,
            staff,
            common.sending(),
            (merges.clone(), merge_looks.clone(), Arc::clone(turns)),
        ) {
            Ok(merging) => self.start(merging)?,
            Err(error) => {
                tracing::error!(%error, "co daemon: no merge line merges by itself");
                let unmerged = Unmerged {
                    sending: common.sending(),
                    why: error.to_string(),
                    news: merges.clone(),
                };
                self.start(unmerged)?;
            }
        }
        Ok(())
    }
}
