use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use co_core::Refusal;
use co_watch::callersindex::{CallersIndex, Reviewed};

use super::Starting;
use crate::cmd::daemon::common::Common;
use crate::cmd::daemon::copies::CopyUse;

impl Starting<'_> {
    /// Starts [`CallersIndex`].
    pub(crate) fn callers_index(&mut self) -> Result<(), Refusal> {
        let Common {
            daemon,
            standings,
            indexes_heard,
            ..
        } = self.common;
        self.start(CallersIndex {
            github: daemon.github(),
            state: daemon.home.state_dir(&daemon.id),
            mirrors: daemon.mirrors(CopyUse::Callers),
            beside: daemon.mirrors(CopyUse::Names),
            due: BTreeSet::new(),
            build: daemon.build.clone(),
            reviewed: Arc::clone(standings) as Arc<dyn Reviewed>,
            heard: indexes_heard.clone(),
            mains: BTreeMap::new(),
            looked: None,
            without: None,
        })
    }
}
