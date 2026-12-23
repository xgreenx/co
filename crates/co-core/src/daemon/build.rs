//! What a request line carries beside its route and ask. The build of co that sent it: a daemon answers only a client
//! of its own build, since the two read and write one wire and one log, and a change to either is a new build. And how
//! long its caller waits for the answer, so the daemon names an answer that came after it.

use super::Request;
use crate::company::{LAUNCHD_PREFIX, SAMPLE};
use serde::{Deserialize, Serialize};
use std::time::Duration;

/// The name of the sources and settings this binary was built from, which `co update`
/// passes to cargo as `CO_TREE`; none in a
/// build of cargo's own, such as a test's or `cargo run`'s.
pub const BUILD: Option<&str> = match option_env!("CO_TREE") {
    Some(tree) if tree.is_empty() => None,
    tree => tree,
};
/// `co update` installs no binary of the sample's settings, which would refuse the company's store to every member.
const _: () = assert!(!SAMPLE || BUILD.is_none(), "CO_SETTINGS names the sample");

/// A request line as a client sends it: the request, the build of the binary that sent it and how long it waits.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Stamped<Q> {
    /// The request.
    #[serde(flatten)]
    pub request: Request<Q>,
    /// The sender's [`BUILD`], left out when it has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub build: Option<String>,
    /// How long the sender waits for the answer from when it connected.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deadline: Option<Duration>,
}

impl<Q> Stamped<Q> {
    /// `request`, stamped with this binary's [`BUILD`] and the `deadline` its sender waits.
    pub fn of(request: Request<Q>, deadline: Duration) -> Self {
        Stamped {
            request,
            build: BUILD.map(str::to_owned),
            deadline: Some(deadline),
        }
    }
}

/// The build and deadline a request line names, read apart from its route and ask, so a client whose request no
/// longer parses still learns that its build is the reason.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
pub struct Stamp {
    /// The sender's build; none from a client of a build of cargo's own.
    #[serde(default)]
    pub build: Option<String>,
    /// How long the sender waits for the answer; none from a client that names no deadline.
    #[serde(default)]
    pub deadline: Option<Duration>,
}

/// A client and a daemon of two builds. Its text is the reason the member reads, naming both trees and what restarts
/// either side: the command itself, such as a `msg wait` started before the last `co update`, the daemon, or a
/// launcher.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error(
    "this co is build {client} and co daemon is build {daemon}: if this command started before the last \
     `co update`, run it again; otherwise restart the one started before it, co daemon \
     (`launchctl kickstart -k gui/$(id -u)/{prefix}.daemon`) or this member's launcher (`bin/co harness reload <member>`)",
    prefix = LAUNCHD_PREFIX
)]
pub struct OtherBuild {
    /// The client's tree.
    pub client: String,
    /// The daemon's tree.
    pub daemon: String,
}

impl Stamp {
    /// Whether the daemon built from `daemon` may answer: both builds are one tree, or either has none, as a test's
    /// or `cargo run`'s has.
    pub fn check(&self, daemon: Option<&str>) -> Result<(), OtherBuild> {
        match (self.build.as_deref(), daemon) {
            (Some(client), Some(daemon)) if client != daemon => Err(OtherBuild {
                client: client.to_owned(),
                daemon: daemon.to_owned(),
            }),
            _ => Ok(()),
        }
    }
}
