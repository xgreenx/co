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
    /// Starts [`ReadDays`], where the settings name a model.
    pub(crate) fn days(&mut self) -> Result<(), Refusal> {
        let Common {
            daemon,
            room,
            staff,
            ..
        } = self.common;
        if let Some((model, day)) = daemon.parts.days.clone() {
            let days = ReadDays {
                staff: StoreStaffed::of(
                    &daemon.home,
                    Arc::clone(staff),
                    Arc::clone(daemon.store.reading()),
                ),
                store: Arc::clone(daemon.store.reading()),
                room: Arc::clone(room),
                build: daemon.build.clone(),
                home: daemon.home.clone(),
                model,
                day,
                reader: DayReader {
                    runner: Arc::new(System::default()),
                    program: daemon.home.claude(),
                    env: Env::current(),
                    folder: PathBuf::from("/"),
                    settings: daemon.settings.clone(),
                },
            };
            self.start(days)?;
        }
        Ok(())
    }
}
