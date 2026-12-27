use std::{
    collections::BTreeMap,
    env,
    sync::Arc,
};

use co_core::{
    Env,
    Refusal,
};
use co_watch::callersindex::{
    CallersIndex,
    Reviewed,
};

use super::Starting;
use crate::{
    Provenance,
    cmd::daemon::{
        common::Common,
        compiler::OwnCompiler,
        copies::CopyUse,
    },
};

impl Starting<'_> {
    /// Starts [`CallersIndex`].
    pub(crate) fn callers_index(&mut self) -> Result<(), Refusal> {
        let Common {
            daemon,
            standings,
            indexes_heard,
            ..
        } = self.common;
        let program = env::current_exe()
            .map_err(|error| Refusal::new(format!("this program: {error}")))?;
        let state = daemon.home.state_dir(&daemon.id);
        self.start(CallersIndex {
            github: daemon.github(),
            compiler: Box::new(OwnCompiler {
                folder: state.join("compiled"),
                program,
                home: daemon.home.clone(),
                build: daemon.build.clone(),
                env: Env::current(),
            }),
            version: Provenance::here().to_string(),
            state,
            mirrors: daemon.mirrors(CopyUse::Callers),
            beside: daemon.mirrors(CopyUse::Names),
            newest: BTreeMap::new(),
            build: daemon.build.clone(),
            reviewed: Arc::clone(standings) as Arc<dyn Reviewed>,
            heard: indexes_heard.clone(),
            mains: BTreeMap::new(),
            looked: BTreeMap::new(),
            waits: BTreeMap::new(),
            without: BTreeMap::new(),
        })
    }
}
