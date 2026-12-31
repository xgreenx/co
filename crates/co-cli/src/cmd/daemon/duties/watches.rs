use co_core::{
    Env,
    Refusal,
    System,
};
use co_watch::watches::Watches;

use super::Starting;

impl Starting<'_> {
    /// Starts [`Watches`], for those that the settings name.
    pub(crate) fn watches(&mut self) -> Result<(), Refusal> {
        let daemon = self.common.daemon;
        let main = daemon.main.clone();
        let sends = self.duties.sends.clone();
        self.start_live(&daemon.parts.watches, move |watches| {
            (!watches.is_empty()).then(|| {
                Watches::new(
                    watches.clone(),
                    main.clone(),
                    System::default(),
                    Env::current(),
                    sends.clone(),
                )
            })
        })
    }
}
