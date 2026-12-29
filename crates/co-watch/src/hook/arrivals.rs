//! What hears the listener beside the route that tells GitHub's events: the board's PRs, the owner's buttons, what waits for the next event,
//! as each delivery handed on proves the network is up, and what asks GitHub again for the deliveries that failed.

use crate::{
    event::{
        GitHubEvent,
        MissedRoute,
    },
    headchecks::HeadChecks,
    hook::notices::Notices,
    prs::Hears,
};
use co_core::daemon::{
    Caller,
    Handler,
    Reply,
    Serves,
};
use co_github::KeptCarry;
use serde_json::value::RawValue;
use std::{
    convert::Infallible,
    sync::{
        Arc,
        mpsc::SyncSender,
    },
};

/// The `watch.github` route, handing each event it is asked to take to `hears` and announcing it on a channel of one
/// place, so events nobody waits for yet are heard as one.
pub struct Arrivals<H = Notices> {
    /// What takes the events.
    pub route: H,
    /// What an event may move: the board's PRs, the buttons of the owner's list.
    pub hears: Vec<Arc<dyn Hears>>,
    /// Where each is announced.
    pub arrived: SyncSender<()>,
}

impl<H: Handler> Handler for Arrivals<H> {
    fn routes(&self) -> &'static [&'static str] {
        self.route.routes()
    }

    fn handle(
        &self,
        caller: &Caller,
        route: &str,
        ask: &RawValue,
    ) -> Reply<Box<RawValue>> {
        // A full channel already says that one came; a closed one has nobody waiting.
        let _ = self.arrived.try_send(());
        // The route refuses an ask that is no event.
        if let Ok(event) = serde_json::from_str::<GitHubEvent>(ask.get()) {
            self.hears.iter().for_each(|one| one.hear(&event));
        }
        self.route.handle(caller, route, ask)
    }
}

/// The `watch.missed` route, on a channel of one place, so what the listener tells while nobody waits for it is heard
/// as one; what was kept by the events that came stands no more.
pub struct Misses<G> {
    /// Where each is announced.
    pub missing: SyncSender<()>,
    /// Where it is announced as each event is, after `missing`: a missed delivery reached the listener too.
    pub arrived: SyncSender<()>,
    /// What keeps answers by the events that come.
    pub carry: Arc<KeptCarry>,
    /// The checks that stand longer where events come.
    pub checks: Arc<HeadChecks<G>>,
}

impl<G: Send + Sync> Serves for Misses<G> {
    type Route = MissedRoute;
    type Error = Infallible;

    fn serve(&self, (): ()) -> Result<(), Infallible> {
        self.carry.missed();
        self.checks.missed();
        // A full channel already says so; a closed one has nobody waiting.
        let _ = self.missing.try_send(());
        let _ = self.arrived.try_send(());
        Ok(())
    }
}
