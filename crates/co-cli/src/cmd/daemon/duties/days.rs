use std::{
    path::PathBuf,
    sync::Arc,
};

use co_core::{
    Env,
    Refusal,
    System,
};
use co_reader::DayReader;
use co_watch::dayreader::ReadDays;

use super::Starting;
use crate::cmd::daemon::{
    common::Common,
    staffed::StoreStaffed,
};

impl Starting<'_> {
    /// Starts [`ReadDays`], for the model that the settings name.
    pub(crate) fn days(&mut self) -> Result<(), Refusal> {
        let Common {
            daemon,
            room,
            staff,
            ..
        } = self.common;
        let (home, staff) = (daemon.home.clone(), Arc::clone(staff));
        let store = Arc::clone(daemon.store.reading());
        let (room, build) = (Arc::clone(room), daemon.build.clone());
        let settings = daemon.settings.clone();
        let prices = daemon.parts.prices.clone();
        self.start_live(&daemon.parts.days, move |days| {
            let (model, day) = days.clone()?;
            Some(ReadDays {
                staff: StoreStaffed::of(
                    &home,
                    Arc::clone(&staff),
                    settings.clone(),
                    Arc::clone(&store),
                ),
                store: Arc::clone(&store),
                room: Arc::clone(&room),
                build: build.clone(),
                home: home.clone(),
                model,
                day,
                reader: DayReader {
                    runner: Arc::new(System::default()),
                    program: home.claude(),
                    env: Env::current(),
                    folder: PathBuf::from("/"),
                    settings: settings.clone(),
                },
                prices: prices.clone(),
            })
        })
    }
}
