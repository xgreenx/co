use co_core::{Refusal, SettingsReader};
use co_watch::passedkeys::PassedKeys;

use crate::cmd::daemon::common::Common;
use crate::cmd::settings::Setting;

use super::Starting;

impl Starting<'_> {
    /// Starts [`PassedKeys`].
    pub fn passed_keys(&mut self) -> Result<(), Refusal> {
        let Common { daemon, .. } = self.common;
        let keys = PassedKeys {
            build: daemon.build.clone(),
            files: Setting::ALL.map(Setting::file).to_vec(),
            reader: SettingsReader::here(),
        };
        self.start(keys)
    }
}
