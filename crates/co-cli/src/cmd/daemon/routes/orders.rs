//! The managers' orders of acts on GitHub, which the company's daemon alone takes.

use std::{
    sync::Arc,
    thread,
};

use co_core::Acts;
use co_github::{
    AskAgain,
    Part,
};
use co_messages::{
    answer::Served,
    msg::{
        order::RunOrderRoute,
        run_order::RunOrders,
    },
};

use super::Handlers;
use crate::cmd::{
    daemon::{
        Serves,
        common::Common,
        copies::CopyUse,
    },
    doers::CompanyDoers,
};

impl Common<'_> {
    /// The handler of the orders on runs; none for a daemon over a copy of the store, which starts nothing on GitHub,
    /// and none where nobody can tell who does an act.
    pub fn orders(&self) -> Handlers {
        if self.daemon.serves != Serves::Company {
            return Vec::new();
        }
        match self.run_orders() {
            Ok(orders) => {
                // GitHub is read for the orders a stopped daemon left beside the start, which binds the socket
                // meanwhile; each order reads them again before it acts.
                let orders = Arc::new(orders);
                let settling = Arc::clone(&orders);
                if let Err(error) = thread::Builder::new()
                    .name("co open orders".to_owned())
                    .spawn(move || Part::here().does(|| settling.settle()))
                {
                    tracing::warn!(%error, "co daemon: the open orders are read at the next order");
                }
                vec![Arc::new(Served::<RunOrderRoute, _>::of(
                    orders,
                    self.identify.clone(),
                ))]
            }
            Err(error) => {
                tracing::error!(%error, "co daemon: no order on a run is taken");
                Vec::new()
            }
        }
    }

    fn run_orders(&self) -> Result<RunOrders, String> {
        let daemon = self.daemon;
        let folder = daemon.home.state_dir(&daemon.id);
        let doers = CompanyDoers::installed(
            &self.github,
            &daemon.build,
            &daemon.settings,
            &daemon.home,
            &folder,
        );
        let acts = Acts::installed(&daemon.build).map_err(|error| error.to_string())?;
        let deploys = daemon.parts.deploys.clone();
        let watched = daemon.parts.watched.clone();
        Ok(RunOrders {
            sending: self.sending(),
            staff: self.staff.clone(),
            github: Arc::clone(&self.github),
            acting: Arc::new(doers.map_err(|error| error.to_string())?),
            acts: Arc::new(acts),
            deploys: Arc::new(move || {
                let rows = deploys.now();
                let named = rows.as_ref().as_ref()?.iter();
                Some(
                    named
                        .map(|row| (row.repo.clone(), row.workflow.clone()))
                        .collect(),
                )
            }),
            stops: Arc::new(move || watched.now().stops.clone()),
            again: AskAgain::default(),
            copies: daemon.mirrors(CopyUse::Runs),
        })
    }
}
