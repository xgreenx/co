//! The merge lines, the holds of requests and the switch of the merges without a hand.

use std::sync::Arc;

use co_messages::{
    answer::Served,
    queue::{
        HoldRoute,
        HoldsRoute,
        LastMergeLinesRoute,
        MergeLinesRoute,
        MergeLookRoute,
        SelfMergeRoute,
        SelfMergeSwitchRoute,
        SelfMergesRoute,
        StandingLinesRoute,
        UnholdRoute,
    },
};

use super::Handlers;
use crate::cmd::daemon::common::Common;

impl Common<'_> {
    /// The handlers of the merge lines, the holds and the merges without a hand.
    pub fn merges(&self) -> Handlers {
        let identify = &self.identify;
        let sending = self.sending();
        let reading = self.reading();
        vec![
            Arc::new(Served::<SelfMergeSwitchRoute, _>::of(
                sending.clone(),
                identify.clone(),
            )),
            Arc::new(Served::<SelfMergeRoute, _>::of(
                sending.clone(),
                identify.clone(),
            )),
            Arc::new(Served::<SelfMergesRoute, _>::of(
                sending.clone(),
                identify.clone(),
            )),
            Arc::new(Served::<MergeLookRoute, _>::of(
                self.merge_looks.clone(),
                identify.clone(),
            )),
            Arc::new(Served::<HoldRoute, _>::of(
                sending.clone(),
                identify.clone(),
            )),
            Arc::new(Served::<UnholdRoute, _>::of(
                sending.clone(),
                identify.clone(),
            )),
            Arc::new(Served::<HoldsRoute, _>::of(sending, identify.clone())),
            Arc::new(Served::<MergeLinesRoute, _>::of(
                reading.clone(),
                identify.clone(),
            )),
            Arc::new(Served::<LastMergeLinesRoute, _>::of(
                reading.clone(),
                identify.clone(),
            )),
            Arc::new(Served::<StandingLinesRoute, _>::of(
                reading,
                identify.clone(),
            )),
        ]
    }
}
