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

impl Starting<'_> {
    /// Starts [`SiteAlerts`] and [`DailyLine`], for the source of alerts that the settings name.
    pub(crate) fn alerts(&mut self) -> Result<(), Refusal> {
        let part = &self.common.daemon.parts.alerts;
        let kube = || Kubectl {
            runner: Arc::new(System::default()),
        };
        self.start_live(part, move |source| {
            Some(SiteAlerts {
                source: Arc::new(source.clone()?),
                kube: kube(),
                tried: Vec::new(),
            })
        })?;
        self.start_live(part, move |source| {
            Some(DailyLine {
                source: Arc::new(source.clone()?),
                kube: kube(),
            })
        })
    }
}
