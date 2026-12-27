use co_core::{
    Refusal,
    SettingsReader,
};
use co_watch::passedkeys::PassedKeys;

use super::Starting;
use crate::cmd::{
    daemon::common::Common,
    settings::Setting,
};

impl Starting<'_> {
    /// Starts [`PassedKeys`].
    pub(crate) fn passed_keys(&mut self) -> Result<(), Refusal> {
        let Common { daemon, .. } = self.common;
        let keys = PassedKeys {
            build: daemon.build.clone(),
            files: Setting::ALL.map(Setting::file).to_vec(),
            reader: SettingsReader::here(),
        };
        self.start(keys)
    }
}
