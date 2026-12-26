//! The managers' orders of acts on GitHub, which the company's daemon alone takes.

use std::sync::Arc;
use std::thread;

use co_core::Acts;
use co_github::{AskAgain, Mirrors, Source};
use co_messages::answer::Served;
use co_messages::msg::order::RunOrderRoute;
use co_messages::msg::run_order::RunOrders;
use co_watch::deploys::DeployRow;
use co_watch::runwatch::Watched;

use super::Handlers;
use crate::cmd::daemon::Serves;
use crate::cmd::daemon::common::Common;
use crate::cmd::doers::{CompanyDoers, FetchesAs as _};

/// The folder of the daemon's state that holds the copies in which a start again reads a run's workflows.
const HEADS: &str = "run-heads";

impl Common<'_> {
    /// The handler of the orders on runs; none for a daemon over a copy of the store, which starts nothing on GitHub,
    /// and none where nobody can tell who does an act or which workflows deploy.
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
                    .spawn(move || settling.settle())
                {
                    tracing::warn!(%error, "co daemon: the open orders are read at the next order");
                }
                vec![Arc::new(Served::<RunOrderRoute, _>::of(orders, self.identify.clone()))]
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
        let doers = CompanyDoers::installed(&self.github, &daemon.build, &daemon.settings, &daemon.home, &folder);
        let acts = Acts::installed(&daemon.build).map_err(|error| error.to_string())?;
        let deploys = DeployRow::all(&daemon.build).map_err(|error| error.to_string())?;
        let stops = Watched::stops(&daemon.build).map_err(|error| error.to_string())?;
        Ok(RunOrders {
            sending: self.sending(),
            staff: self.staff.clone(),
            github: Arc::clone(&self.github),
            acting: Arc::new(doers.map_err(|error| error.to_string())?),
            acts: Arc::new(acts),
            deploys: deploys.into_iter().map(|row| (row.repo, row.workflow)).collect(),
            stops,
            again: AskAgain::default(),
            copies: Mirrors {
                folder: folder.join(HEADS),
                source: Source::github(daemon.build.fetches_as()),
            },
        })
    }
}
