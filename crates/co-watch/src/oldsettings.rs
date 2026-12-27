//! Members whose session goes on with older settings: a session takes a change over at its next call, so one that still
//! calls with another stamp ten minutes after the main checkout had the new settings keeps them until it starts anew. The
//! team lead hears of a member once for each stamp, of all that a pass finds in one message.

use std::{
    collections::BTreeSet,
    convert::Infallible,
    sync::Arc,
    time::Duration,
};

use co_core::{
    MemberName,
    SettingsStamp,
    TEAM_LEAD,
};
use co_messages::{
    messages::record::Wake,
    msg::stamps::Stamps,
};
use jiff::{
    SignedDuration,
    Timestamp,
};
use serde::{
    Deserialize,
    Serialize,
};

use crate::duty::{
    Duty,
    Tell,
};

/// How often the stamps are compared.
const EVERY: Duration = Duration::from_secs(5 * 60);
/// How long a session has to take new settings over.
const PATIENCE: SignedDuration = SignedDuration::from_mins(10);

/// The duty over what the members' sessions said.
pub struct OldSettings(pub Arc<Stamps>);

/// The main checkout's stamp, since when a pass finds it there, and the members told of beside it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Beside {
    stamp: SettingsStamp,
    since: Timestamp,
    told: BTreeSet<MemberName>,
}

impl Duty for OldSettings {
    const NAME: &'static str = "old-settings";
    const EVERY: Duration = EVERY;
    type Told = Option<Beside>;
    type Error = Infallible;

    fn pass(
        &mut self,
        told: &mut Option<Beside>,
        now: Timestamp,
    ) -> Result<Vec<Tell>, Infallible> {
        let OldSettings(stamps) = self;
        let Some(stamp) = stamps.now() else {
            return Ok(Vec::new());
        };
        if told.as_ref().is_none_or(|beside| beside.stamp != stamp) {
            *told = Some(Beside {
                stamp: stamp.clone(),
                since: now,
                told: BTreeSet::new(),
            });
        }
        let Some(beside) = told else {
            return Ok(Vec::new());
        };
        let behind: Vec<String> = stamps
            .others(&stamp)
            .into_iter()
            .filter(|(_, called)| called.duration_since(beside.since) >= PATIENCE)
            .filter(|(member, _)| beside.told.insert(member.clone()))
            .map(|(member, _)| member.to_string())
            .collect();
        if behind.is_empty() {
            return Ok(Vec::new());
        }
        Ok(vec![Tell::notice(
            TEAM_LEAD,
            format!(
                "**These sessions still run with older settings: {}.** Each called ten minutes or more after the main \
                 checkout had the new ones, so a hook or a refused command that changed does not hold there. Have each \
                 started anew once its turn ends; `co staff list` then no longer marks it.",
                behind.join(", ")
            ),
            Wake::Now,
        )])
    }
}
