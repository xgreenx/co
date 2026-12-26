use std::{
    env,
    sync::Arc,
};

use co_core::Refusal;
use co_watch::lastmerge::LastMerge;

use super::Starting;
use crate::cmd::{
    daemon::{
        common::Common,
        copies::CopyUse,
        live::Live,
    },
    update::web::WEB,
};

impl Starting<'_> {
    /// Starts [`LastMerge`].
    pub(crate) fn last_merge(&mut self) -> Result<(), Refusal> {
        let Common {
            daemon,
            staff,
            program,
            room,
            ripe,
            ..
        } = self.common;
        let binary = env::current_exe()
            .map_err(|e| Refusal::new(format!("co daemon: this binary's path: {e}")))?;
        let copies = daemon.mirrors(CopyUse::Programs);
        let live = Live::of(program.clone(), binary, daemon.main.join(WEB), copies)?;
        let last = LastMerge::new(
            Arc::clone(staff),
            self.duties.sends.clone(),
            daemon.github(),
            Arc::new(live),
            daemon.offers(room, staff),
        )
        .leaving(Arc::clone(ripe));
        self.start(last)
    }
}
