//! The merge lines, the holds of requests and the switch of the merges without a hand.

use std::sync::{
    Arc,
    Mutex,
};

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
use co_review::{
    merge::local::LocalMergeRoute,
    tested::TestedRoute,
};

use super::Handlers;
use crate::cmd::daemon::{
    common::Common,
    headtests::TestedHeads,
    localmerge::LocalMerges,
    owners_yes::OwnersYeses,
};

impl Common<'_> {
    /// The handlers of the merge lines, the holds and the merges without a hand.
    pub fn merges(&self) -> Handlers {
        let identify = &self.identify;
        let sending = self.sending();
        let reading = self.reading();
        let looks = || {
            let staff = Arc::clone(&self.staff) as _;
            self.daemon.looks(&self.room, &self.github, staff)
        };
        let local = LocalMerges {
            looks: looks(),
            store: Arc::clone(&self.daemon.store),
            main: self.daemon.main.clone(),
            home: self.daemon.home.clone(),
            turns: Arc::clone(&self.turns),
            line: Mutex::default(),
        };
        vec![
            Arc::new(Served::<LocalMergeRoute, _>::of(local, identify.clone())),
            Arc::new(OwnersYeses {
                looks: looks(),
                callers: self.callers.clone(),
            }),
            Arc::new(Served::<TestedRoute, _>::of(
                TestedHeads(looks()),
                identify.clone(),
            )),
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
