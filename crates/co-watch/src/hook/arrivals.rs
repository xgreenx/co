//! What hears GitHub's events before the route that tells them: the board's PRs, and what waits for the next event, as
//! each delivery the listener hands on proves the network is up.

use crate::event::GitHubEvent;
use crate::hook::notices::Notices;
use crate::prs::Hears;
use co_core::daemon::{Caller, Handler, Reply};
use serde_json::value::RawValue;
use std::sync::Arc;
use std::sync::mpsc::SyncSender;

/// The `watch.github` route, handing each event it is asked to take to `prs` and announcing it on a channel of one
/// place, so events nobody waits for yet are heard as one.
pub struct Arrivals<H = Notices> {
    /// What takes the events.
    pub route: H,
    /// The PRs an event may move.
    pub prs: Arc<dyn Hears>,
    /// Where each is announced.
    pub arrived: SyncSender<()>,
}

impl<H: Handler> Handler for Arrivals<H> {
    fn routes(&self) -> &'static [&'static str] {
        self.route.routes()
    }

    fn handle(&self, caller: &Caller, route: &str, ask: &RawValue) -> Reply<Box<RawValue>> {
        // A full channel already says that one came; a closed one has nobody waiting.
        let _ = self.arrived.try_send(());
        // The route refuses an ask that is no event.
        if let Ok(event) = serde_json::from_str::<GitHubEvent>(ask.get()) {
            self.prs.hear(&event);
        }
        self.route.handle(caller, route, ask)
    }
}
