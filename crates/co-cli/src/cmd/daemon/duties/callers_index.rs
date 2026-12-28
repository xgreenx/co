use std::{
    collections::BTreeMap,
    env,
    sync::{
        Arc,
        Mutex,
    },
};

use co_callers::Bounds;
use co_core::{
    Env,
    Refusal,
};
use co_messages::msg::traffic::Works;
use co_watch::{
    callersindex::{
        CallersIndex,
        Reviewed,
    },
    mainnames::MainNames,
};

use super::Starting;
use crate::cmd::{
    daemon::{
        common::Common,
        compiler::{
            Carried,
            LONGEST,
            OwnCompiler,
        },
        copies::CopyUse,
    },
    toolchain::OwnToolchains,
    update::BUILDS,
};

impl Starting<'_> {
    /// Starts [`CallersIndex`].
    pub(crate) fn callers_index(&mut self) -> Result<(), Refusal> {
        let Common {
            daemon,
            standings,
            staff,
            indexes_heard,
            ..
        } = self.common;
        let program = env::current_exe()
            .map_err(|error| Refusal::new(format!("this program: {error}")))?;
        let state = daemon.home.state_dir(&daemon.id);
        let runs = self.queue()?;
        self.start(CallersIndex {
            github: daemon.github(),
            compiler: Arc::new(OwnCompiler {
                folder: state.join("compiled"),
                program,
                clippy: Carried::OURS,
                toolchains: OwnToolchains::of(&daemon.home.work().join(BUILDS)),
                home: daemon.home.clone(),
                build: daemon.build.clone(),
                env: Env::current(),
                laying: Mutex::default(),
                longest: LONGEST,
                most: Bounds::default().folder,
            }),
            state,
            members: daemon.home.members_dir(&daemon.id),
            mirrors: daemon.mirrors(CopyUse::Callers),
            beside: daemon.mirrors(CopyUse::Names),
            newest: BTreeMap::new(),
            build: daemon.build.clone(),
            works: Arc::clone(staff) as Arc<dyn Works>,
            reviewed: Arc::clone(standings) as Arc<dyn Reviewed>,
            runs,
            heard: indexes_heard.clone(),
            mains: MainNames::default(),
            looked: BTreeMap::new(),
            waits: BTreeMap::new(),
            stranger_waits: None,
            building: None,
            last_stranger: None,
        })
    }
}
