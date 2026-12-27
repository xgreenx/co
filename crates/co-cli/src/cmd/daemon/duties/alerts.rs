use std::sync::Arc;

use co_core::{
    Refusal,
    System,
};
use co_watch::alertwatch::{
    DailyLine,
    Kubectl,
    SiteAlerts,
};

use super::Starting;
use crate::cmd::daemon::common::Common;

impl Starting<'_> {
    /// Starts [`SiteAlerts`] and [`DailyLine`], where the settings name a source of alerts.
    pub(crate) fn alerts(&mut self) -> Result<(), Refusal> {
        let Common { daemon, .. } = self.common;
        if let Some(source) = daemon.parts.alerts.clone() {
            let (source, kube) = (
                Arc::new(source),
                Kubectl {
                    runner: Arc::new(System::default()),
                },
            );
            let alerts = SiteAlerts {
                source: Arc::clone(&source),
                kube: kube.clone(),
                tried: Vec::new(),
            };
            self.start(alerts)?;
            self.start(DailyLine { source, kube })?;
        }
        Ok(())
    }
}
