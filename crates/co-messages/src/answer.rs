//! How the daemon answers one route: a typed [`Answer`] for the member [`Identify`] names, served as that route's
//! [`Handler`] by [`Served`]. An answer sees neither JSON nor the socket's peer.

use std::{
    marker::PhantomData,
    sync::Arc,
};

use co_core::{
    Refusal,
    daemon::{
        Caller,
        Handler,
        Reply,
        Route,
    },
};
use co_store::roster::{
    Roster,
    TellsConversation,
};
use serde_json::value::RawValue;

pub use crate::envelope::Asking;

/// The daemon's one way from a request's caller to the member asking: by its process, the Claude session above
/// it and that session's member on the roster.
pub trait Identify: Send + Sync {
    /// The member `caller` asks for, or why the daemon answers it for none.
    fn asking(&self, caller: &Caller) -> Result<Asking, Refusal>;

    /// The conversation that `caller` asks from, as the processes above it name it and `roster` says that a `/clear` began one;
    /// none where that is not known.
    fn conversation(&self, _caller: &Caller, _roster: &Roster) -> Option<String> {
        None
    }
}

/// The conversation that a caller asks from.
pub struct Asks<'w> {
    /// Who names it.
    pub identify: &'w dyn Identify,
    /// The caller.
    pub caller: &'w Caller,
}

impl TellsConversation for Asks<'_> {
    fn conversation(&self, roster: &Roster) -> Option<String> {
        self.identify.conversation(self.caller, roster)
    }
}

/// One route's answer, in the route's own types.
pub trait Answer<R: Route>: Send + Sync {
    /// The answer to `ask` from `asking`, or why there is none.
    fn answer(&self, asking: &Asking, ask: R::Ask) -> Result<R::Answer, Refusal>;
}

/// An [`Answer`] served as the [`Handler`] of its one route.
pub struct Served<R, A> {
    answer: A,
    identify: Arc<dyn Identify>,
    route: PhantomData<fn() -> R>,
}

impl<R: Route, A: Answer<R>> Served<R, A> {
    const ROUTES: &'static [&'static str] = &[R::NAME];

    /// `answer`, given for the member `identify` names.
    pub fn of(answer: A, identify: Arc<dyn Identify>) -> Self {
        Served {
            answer,
            identify,
            route: PhantomData,
        }
    }
}

impl<R: Route, A: Answer<R>> Handler for Served<R, A> {
    fn routes(&self) -> &'static [&'static str] {
        Self::ROUTES
    }

    /// Parses the ask before naming its member, so a malformed line costs no walk of the caller's processes.
    fn handle(&self, caller: &Caller, _: &str, ask: &RawValue) -> Reply<Box<RawValue>> {
        R::reply(ask, |ask| {
            self.answer.answer(&self.identify.asking(caller)?, ask)
        })
    }
}
