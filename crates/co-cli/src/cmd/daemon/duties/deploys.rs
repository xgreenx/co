use std::sync::Arc;

use co_core::Refusal;
use co_watch::deploys::Deploys;

use super::Starting;
use crate::cmd::daemon::{
    common::Common,
    staffed::StoreStaffed,
};

impl Starting<'_> {
    /// Starts [`Deploys`], for the workflows that deploy by the settings.
    pub(crate) fn deploys(&mut self) -> Result<(), Refusal> {
        let Common {
            daemon,
            staff,
            underway,
            runs_heard,
            ..
        } = self.common;
        let github = daemon.github();
        let (home, staff) = (daemon.home.clone(), Arc::clone(staff));
        let (store, settings) = (daemon.store.clone(), daemon.settings.clone());
        let (heard, underway) = (runs_heard.clone(), underway.clone());
        self.start_live(&daemon.parts.deploys, move |rows| {
            let rows = rows.as_ref().filter(|rows| !rows.is_empty())?;
            Some(Deploys {
                rows: rows.clone(),
                github: Arc::clone(&github),
                staffed: StoreStaffed::of(
                    &home,
                    Arc::clone(&staff),
                    settings.clone(),
                    Arc::clone(store.reading()),
                ),
                staff: Arc::clone(&staff),
                store: store.clone(),
                settings: settings.clone(),
                heard: heard.clone(),
                underway: underway.clone(),
                tried: Vec::new(),
            })
        })
    }
}
