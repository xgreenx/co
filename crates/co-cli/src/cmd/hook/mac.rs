//! What a hook knows of the Mac its call ran on.

use std::path::Path;

use co_core::{
    Home,
    Refusal,
    System,
    daemon::StoreId,
};
use co_watch::{
    duty::Records,
    power::{
        Pmset,
        Power,
        PowerTold,
    },
};

use crate::{
    Company,
    cmd::msg::Desk,
};

/// The Mac a call ran on.
pub struct Mac<'h> {
    /// A path on the disk whose free space counts.
    pub disk: &'h Path,
    /// Its power, as the daemon last read it; none when that is not known.
    pub power: Option<PowerTold>,
}

impl<'h> Mac<'h> {
    /// The Mac as the daemon of `company`'s store keeps it in `home`. A record that does not read leaves the power
    /// unknown, logged.
    pub fn of(company: &Company, home: &'h Home) -> Mac<'h> {
        let read = || -> Result<PowerTold, Refusal> {
            let id = StoreId::of(&Desk::tasks(company.env(), company.build())?)?;
            Records::of(home, &id)
                .told::<Power<Pmset<System>>>()
                .map_err(Refusal::from)
        };
        Mac {
            disk: home.path(),
            power: read()
                .inspect_err(|error| tracing::warn!(%error, "co hook: the Mac's power is not known"))
                .ok(),
        }
    }
}
