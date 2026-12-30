//! Members whose session lacks the tools of a server that each member is given: the leads hear of one once, as it still
//! lacks them a pass later, and once more only after it had them again. A server answers seconds after a session began,
//! so what the first pass misses may only be late.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    convert::Infallible,
    fs,
    io,
    mem,
    path::PathBuf,
    time::Duration,
};

use co_core::IfThere as _;
use co_session::transcript::Transcript;
use jiff::Timestamp;
use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    duty::{
        Duty,
        Tell,
    },
    safeguards::Staffed,
};

/// How often the transcripts are read.
const EVERY: Duration = Duration::from_secs(10 * 60);

/// The servers whose tools each member is given, by name, read anew at each pass.
pub trait Given {
    /// Their names; none where the settings do not read.
    fn servers(&self) -> BTreeSet<String>;
}

/// The duty over the members `staff` names.
pub struct Toolless<S, G> {
    /// The members and their transcripts.
    pub staff: S,
    /// The servers.
    pub given: G,
    /// What the last pass read.
    pub read: Read,
}

/// Each transcript a pass read, by its path: its length then, and what it said of each server.
#[derive(Clone, Debug, Default)]
pub struct Read(BTreeMap<PathBuf, (u64, BTreeMap<String, Option<bool>>)>);

impl Read {
    /// Whether the session of `transcript` has a tool of `server`; none where it does not say. One that did not grow
    /// since the read `before` says what it said then.
    fn has(
        &mut self,
        before: &Read,
        transcript: &Transcript,
        server: &str,
    ) -> io::Result<Option<bool>> {
        let path = transcript.path();
        let length = fs::metadata(path).if_there()?.map_or(0, |meta| meta.len());
        let said = before.0.get(path).filter(|(then, _)| *then == length);
        let has = match said.and_then(|(_, said)| said.get(server)) {
            Some(has) => *has,
            None => transcript.has_tool(&format!("mcp__{server}__"))?,
        };
        let (_, said) = self
            .0
            .entry(path.to_owned())
            .or_insert_with(|| (length, BTreeMap::new()));
        said.insert(server.to_owned(), has);
        Ok(has)
    }
}

/// Each member and server whose tools a pass missed, with whether the leads heard.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToollessTold(BTreeMap<String, BTreeMap<String, bool>>);

impl<S: Staffed + Send + 'static, G: Given + Send + 'static> Duty for Toolless<S, G> {
    const NAME: &'static str = "toolless";
    const EVERY: Duration = EVERY;
    /// Its words go to leads and managers alone.
    const WAITS: bool = false;
    type Told = ToollessTold;
    type Error = Infallible;

    /// A transcript that does not read, and one that lists no tools yet, leave what the pass before knew.
    fn pass(
        &mut self,
        told: &mut ToollessTold,
        _: Timestamp,
    ) -> Result<Vec<Tell>, Infallible> {
        let servers = self.given.servers();
        let mut before = mem::take(&mut told.0);
        let last = mem::take(&mut self.read);
        let mut tells = Vec::new();
        for (member, transcript) in self.staff.transcripts() {
            let mut kept = before.remove(&member).unwrap_or_default();
            kept.retain(|server, _| servers.contains(server));
            for server in &servers {
                let has = self.read.has(&last, &transcript, server).unwrap_or_else(|error| {
                    tracing::warn!(%error, path = %transcript.path().display(), "co daemon: a transcript's tools do not read");
                    None
                });
                match has {
                    None => {}
                    Some(true) => drop(kept.remove(server)),
                    Some(false) => match kept.get_mut(server) {
                        None => drop(kept.insert(server.clone(), false)),
                        Some(heard) if !*heard => {
                            *heard = true;
                            tells.extend(Tell::leads(&format!(
                                "**{member}'s session has no tool of `{server}`**, which `wake.toml` gives each member. \
                                 A session gets its tools as it starts: look whether the server answers, then start \
                                 the session anew."
                            )));
                        }
                        Some(_) => {}
                    },
                }
            }
            if !kept.is_empty() {
                told.0.insert(member, kept);
            }
        }
        Ok(tells)
    }
}
