use co_core::Refusal;
use co_watch::ownlogin::OwnLogin;

use super::Starting;
use crate::cmd::daemon::common::Common;

impl Starting<'_> {
    /// Starts [`OwnLogin`].
    pub(crate) fn own_login(&mut self) -> Result<(), Refusal> {
        let Common { daemon, .. } = self.common;
        self.start(OwnLogin {
            refused: daemon.refused.clone(),
        })
    }
}
