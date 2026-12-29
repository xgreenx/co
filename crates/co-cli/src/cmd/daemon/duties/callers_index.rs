use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    sync::Arc,
};

use co_core::{
    Refusal,
    SystemClock,
};
use co_messages::msg::traffic::Works;
use co_watch::{
    callersindex::{
        CallersIndex,
        MadeWay,
        Reviewed,
    },
    mainnames::MainNames,
};

use super::Starting;
use crate::cmd::daemon::{
    common::Common,
    copies::CopyUse,
};

impl Starting<'_> {
    /// Starts [`CallersIndex`].
    pub(crate) fn callers_index(&mut self) -> Result<(), Refusal> {
        let Common {
            carry,
            daemon,
            staff,
            indexes_heard,
            compiler,
            ..
        } = self.common;
        let state = daemon.home.state_dir(&daemon.id);
        let runs = self.queue()?;
        self.start(CallersIndex {
            github: daemon.github(),
            compiler: Arc::clone(compiler),
            state,
            members: daemon.home.members_dir(&daemon.id),
            mirrors: daemon.mirrors(CopyUse::Callers),
            beside: daemon.mirrors(CopyUse::Names),
            newest: BTreeMap::new(),
            build: daemon.build.clone(),
            works: Arc::clone(staff) as Arc<dyn Works>,
            hooks: daemon.parts.hooks(),
            reviewed: Arc::clone(&self.common.open_changes) as Arc<dyn Reviewed>,
            here: daemon.here(),
            runs,
            heard: indexes_heard.clone(),
            mains: MainNames::default(),
            carry: Arc::clone(carry),
            fetched: BTreeMap::new(),
            looked: BTreeMap::new(),
            waits: BTreeMap::new(),
            clock: Arc::new(SystemClock),
            aside: BTreeSet::new(),
            made_way: MadeWay::default(),
            building: None,
            last_stranger: None,
        })
    }
}
