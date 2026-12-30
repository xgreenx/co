//! Members whose session lacks the tools of a server that each member is given: a team lead hears of a server once, with
//! every member that still lacks its tools a pass later and with what the server answered, and once more only after no
//! member lacked them. A server answers seconds after a session began, so what the first pass misses may only be late.
//!
//! A session at rest lists what it had when it stopped. While one that lacked the tools rests, a server that was mended
//! and fails again is not told anew.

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

use co_core::{
    IfThere as _,
    TEAM_LEAD,
};
use co_messages::messages::record::Wake;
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

/// Each member and server whose tools a pass missed, with whether a lead heard of that server since all had its tools.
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
        let before = mem::take(&mut told.0);
        let last = mem::take(&mut self.read);
        let members = self.staff.transcripts();
        let mut tells = Vec::new();
        for server in self.given.servers() {
            let missed =
                |member: &str| before.get(member).and_then(|kept| kept.get(&server));
            let mut lacking = Vec::new();
            for (member, transcript) in &members {
                let has = self.read.has(&last, transcript, &server).unwrap_or_else(|error| {
                    tracing::warn!(%error, path = %transcript.path().display(), "co daemon: a transcript's tools do not read");
                    None
                });
                if !has.unwrap_or(missed(member).is_none()) {
                    lacking.push((member, transcript));
                }
            }
            let mut heard = before.values().any(|kept| kept.get(&server) == Some(&true));
            let still: Vec<(&str, &Transcript)> = lacking
                .iter()
                .filter(|(member, _)| missed(member).is_some())
                .map(|(member, transcript)| (member.as_str(), *transcript))
                .collect();
            if !heard && !still.is_empty() {
                tells.push(lacks(&server, &still));
                heard = true;
            }
            for (member, _) in lacking {
                told.0
                    .entry(member.clone())
                    .or_default()
                    .insert(server.clone(), heard);
            }
        }
        Ok(tells)
    }
}

/// The word that `members` lack the tools of `server`, with the answer of the last of their sessions that names one.
fn lacks(server: &str, members: &[(&str, &Transcript)]) -> Tell {
    let answer = members.iter().rev().find_map(|(_, transcript)| {
        transcript.failure_of(server).unwrap_or_else(|error| {
            tracing::warn!(%error, path = %transcript.path().display(), "co daemon: a server's answer does not read");
            None
        })
    });
    let names: Vec<&str> = members.iter().map(|(member, _)| *member).collect();
    let why = answer.map_or_else(
        || "Their transcripts name no error of it".to_owned(),
        |answer| format!("It answered: `{}`", answer.replace('`', "'")),
    );
    Tell::act(
        TEAM_LEAD,
        format!(
            "**No tool of `{server}` in the sessions of {}**, which `wake.toml` gives each member. {why}. Mend the \
             server: a session reaches it again by itself or at its next start. You hear of it again only after every \
             session had its tools.",
            names.join(", ")
        ),
        Wake::Now,
    )
}
