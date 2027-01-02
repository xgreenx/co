//! The co daemon's socket: the routes a command asks it, one JSON line each way, and how a request goes unanswered.
//!
//! Each crate defines its own routes beside the types they carry and implements [`Route`] for them; the daemon
//! dispatches a [`Request`] by its route's name to the [`Handler`] that owns it. A request names no sender: the
//! daemon takes the [`Caller`] from the socket's peer.

use crate::Refuses;
use serde::{
    Deserialize,
    Serialize,
    de::DeserializeOwned,
};
use serde_json::value::{
    RawValue,
    to_raw_value,
};
use std::{
    fmt,
    sync::Arc,
    time::Duration,
};

mod build;
mod held;
mod memory;
mod restart;
mod socket;
mod store_id;

pub use build::{
    OtherBuild,
    Stamp,
    Stamped,
    build,
};
pub use held::{
    AllWait,
    HeldAsk,
};
pub use memory::{
    CountsMemory,
    HeldMemory,
    MemoryKind,
    MemoryRoute,
    MemoryTable,
};
pub use restart::{
    Restart,
    SILENT,
};
pub use socket::{
    NoSocket,
    SOCKET_PATH_MAX,
    Socket,
    StoreKind,
};
pub use store_id::{
    BadStoreId,
    NoStoreId,
    StoreId,
};

/// One question the daemon answers: its name on the wire and the types it carries.
pub trait Route {
    /// The route's name on the wire, unique across the daemon.
    const NAME: &'static str;
    /// What the caller sends.
    type Ask: Serialize + DeserializeOwned;
    /// What the daemon answers.
    type Answer: Serialize + DeserializeOwned;
    /// Whether answering it may write. A call cut after its whole ask then refuses, since the daemon may have acted
    /// on it; one that writes nothing is asked again once the daemon is back, as a second ask changes nothing.
    const WRITES: bool = true;

    /// The reply to `ask` by `answer`, which sees the route's own types and no JSON: a line that is no ask of this
    /// route is refused before `answer` runs, and an error of `answer` is the reason its caller reads.
    fn reply<E: fmt::Display>(
        ask: &RawValue,
        answer: impl FnOnce(Self::Ask) -> Result<Self::Answer, E>,
    ) -> Reply<Box<RawValue>> {
        let ask = match serde_json::from_str(ask.get()) {
            Ok(ask) => ask,
            Err(error) => {
                return Reply::Refused(format!("no {} ask: {error}", Self::NAME))
            }
        };
        match answer(ask).map(|answer| to_raw_value(&answer)) {
            Ok(Ok(answer)) => Reply::Answer(answer),
            Ok(Err(error)) => {
                Reply::Refused(format!("no {} answer: {error}", Self::NAME))
            }
            Err(error) => Reply::Refused(error.to_string()),
        }
    }
}

/// How long a call waits for a restarting daemon to bind its socket again: it takes seconds, longer on a loaded
/// machine.
pub const RESTART: Duration = Duration::from_secs(60);

/// One request line: the route's name and its ask. It has no sender field; the daemon reads the caller itself.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Request<Q> {
    /// The [`Route::NAME`] it asks.
    pub route: String,
    /// The route's ask.
    pub ask: Q,
}

/// One reply line: the answer, or the daemon's refusal with the reason the member reads.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reply<A> {
    /// The route's answer.
    Answer(A),
    /// The daemon refused the request, an unknown route included.
    Refused(String),
}

/// Why a request got no answer.
#[derive(Debug, thiserror::Error)]
pub enum Unanswered {
    /// No socket, a refused connect, or a daemon that closed or reset the connection before it took the whole ask,
    /// so before it could act on it.
    #[error("co daemon not answering")]
    NotRunning,
    /// The daemon closed or reset the connection after the whole ask was sent and before a whole reply line: it may
    /// have acted on the ask, so the caller reads what it changed before it asks again.
    #[error(
        "co daemon closed the connection after the ask, before a whole answer: it may have acted on it"
    )]
    Lost,
    /// The caller's deadline passed before the daemon took the whole ask, so before it could act on it.
    #[error("co daemon did not take the ask within {0:?}")]
    Deadline(Duration),
    /// The caller's deadline passed after the whole ask was sent and before a whole reply line: the daemon may have
    /// acted on the ask, so the caller reads what it changed before it asks again.
    #[error("co daemon did not answer within {0:?}: it may have acted on the ask")]
    Late(Duration),
    /// The daemon's own refusal.
    #[error("{0}")]
    Refused(String),
    /// A reply line that is no [`Reply`] of the route's answer.
    #[error("co daemon's reply does not parse: {0}")]
    Garbled(#[from] serde_json::Error),
}

impl Refuses for Unanswered {}

/// The process on the other end of the socket, from the kernel's record of it: on macOS its audit token
/// (`LOCAL_PEERTOKEN`), on Linux its handle (`SO_PEERPIDFD`). The daemon walks it to a
/// session itself; a pid that exited or was reused since the connect refuses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Caller {
    /// The peer's pid.
    pub pid: i32,
    /// Its pid version, which changes when the pid is reused: the audit token's, or on Linux its start.
    pub pid_version: i32,
}

/// The client side of the socket.
pub trait Daemon {
    /// Sends one [`Request`] line for `route` and returns its [`Reply`] line, unparsed, within `deadline`.
    fn ask_line(
        &self,
        route: &str,
        ask: &RawValue,
        deadline: Duration,
    ) -> Result<Box<RawValue>, Unanswered>;

    /// The daemon's restart, watched from this call; none for a daemon no one restarts under its callers, such as a
    /// test's double, whose missing answer stands at once.
    fn restart(&self) -> Option<Restart> {
        None
    }
}

/// Asks `daemon` one route, typed: serializes its ask and reads its answer. A daemon that did not take the ask, as one
/// restarting, is asked again each time its socket's folder changes, for as long as its restart takes; so is one that
/// cut the call after the ask of a route that writes nothing.
pub fn ask<R: Route>(
    daemon: &dyn Daemon,
    ask: &R::Ask,
    deadline: Duration,
) -> Result<R::Answer, Unanswered> {
    let ask = to_raw_value(ask)?;
    let mut restart: Option<Restart> = None;
    let reply = loop {
        let unanswered = match daemon.ask_line(R::NAME, &ask, deadline) {
            Ok(reply) => break reply,
            Err(Unanswered::Lost) if R::WRITES => return Err(Unanswered::Lost),
            Err(unanswered @ (Unanswered::NotRunning | Unanswered::Lost)) => unanswered,
            Err(unanswered) => return Err(unanswered),
        };
        let again = match restart.as_mut() {
            Some(restart) => restart.wait(),
            // Watched from the first miss, then asked again at once: a bind between the two is not missed.
            None => {
                restart = daemon.restart();
                restart.is_some()
            }
        };
        if !again {
            return Err(unanswered);
        }
    };
    match serde_json::from_str(reply.get())? {
        Reply::Answer(answer) => Ok(answer),
        Reply::Refused(reason) => Err(Unanswered::Refused(reason)),
    }
}

/// The server side: the answer to one or more routes. The daemon holds every crate's handlers.
pub trait Handler: Send + Sync {
    /// The [`Route::NAME`]s this handler answers.
    fn routes(&self) -> &'static [&'static str];
    /// Answers one request of `caller`'s; `ask` is parsed as the named route's [`Route::Ask`].
    fn handle(
        &self,
        caller: &Caller,
        route: &str,
        ask: &RawValue,
    ) -> Reply<Box<RawValue>>;
    /// Its `answer` to an ask of `route` reached the caller while it still waited. What is true only of an answer that
    /// somebody read is recorded here; the caller waits for none of it.
    fn reached(&self, _route: &str, _answer: &RawValue) {}
}

/// One route's answer to any peer of the socket, in the route's own types; it is served as that route's [`Handler`].
pub trait Serves: Send + Sync {
    /// The route it answers.
    type Route: Route;
    /// Why it has no answer, as the caller reads it.
    type Error: fmt::Display;
    /// The answer to `ask`.
    fn serve(
        &self,
        ask: <Self::Route as Route>::Ask,
    ) -> Result<<Self::Route as Route>::Answer, Self::Error>;
}

impl<S: Serves> Serves for Arc<S> {
    type Route = S::Route;
    type Error = S::Error;

    fn serve(
        &self,
        ask: <Self::Route as Route>::Ask,
    ) -> Result<<Self::Route as Route>::Answer, Self::Error> {
        S::serve(self, ask)
    }
}

impl<S: Serves> Handler for S {
    fn routes(&self) -> &'static [&'static str] {
        const { &[<S::Route as Route>::NAME] }
    }

    fn handle(&self, _: &Caller, _: &str, ask: &RawValue) -> Reply<Box<RawValue>> {
        <S::Route as Route>::reply(ask, |ask| self.serve(ask))
    }
}
