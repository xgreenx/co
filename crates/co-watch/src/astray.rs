//! Members whose chat runs on another model or effort than its role's: the manager hears of one that nothing set back in
//! a while, once until it runs on something else again.

use std::{
    collections::BTreeMap,
    convert::Infallible,
    io,
    path::PathBuf,
    time::Duration,
};

use co_core::{
    MANAGER,
    Minute,
};
use co_messages::messages::record::Wake;
use co_session::{
    course::{
        Assigned,
        Before,
        RanOn,
    },
    transcript::Transcript,
};
use jiff::{
    SignedDuration,
    Timestamp,
};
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
const EVERY: Duration = Duration::from_secs(5 * 60);
/// How long a chat's calls run on something else before the manager hears of it. The plugin in the chat sets it back at
/// the end of its turn, so most are right again before.
const LET: SignedDuration = SignedDuration::from_mins(15);

/// How far back the calls of a chat are read before the manager hears of it.
const BACK: SignedDuration = SignedDuration::from_hours(24);

/// What each member's chat is to run on, read anew at each pass.
pub trait Assigns {
    /// The model and the effort of each member's role, by the member's name; none where the settings do not read.
    fn assigned(&self) -> BTreeMap<String, Assigned>;
}

/// The duty over the members `staff` names.
pub struct OffRole<S, A> {
    /// The members and their transcripts.
    pub staff: S,
    /// What their chats are to run on.
    pub assigns: A,
}

/// A chat that ran on something else at the last pass, or that the manager heard of.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Strayed {
    /// What it ran on.
    on: RanOn,
    /// When its first call on something else answered, in this conversation or one before it.
    since: Timestamp,
    /// When its last one did.
    last: Timestamp,
    /// How many calls its last conversation made on something else.
    calls: usize,
    /// What stood before that call, in words.
    before: String,
    /// The transcript of the conversation that it did so in last.
    of: PathBuf,
    /// Whether the manager heard of it.
    told: bool,
}

/// The chats that strayed, by the member's name.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OffRoleTold(BTreeMap<String, Strayed>);

impl<S: Staffed + Send + 'static, A: Assigns + Send + 'static> Duty for OffRole<S, A> {
    const NAME: &'static str = "off-role";
    const EVERY: Duration = EVERY;
    /// Its words go to the manager alone.
    const WAITS: bool = false;
    type Told = OffRoleTold;
    type Error = Infallible;

    /// A chat that was set back and falls back in the same conversation is not told again: what the manager heard of it is
    /// forgotten only once another conversation of its runs as assigned.
    fn pass(
        &mut self,
        told: &mut OffRoleTold,
        now: Timestamp,
    ) -> Result<Vec<Tell>, Infallible> {
        let assigned = self.assigns.assigned();
        let mut tells = Vec::new();
        for (member, transcript) in self.staff.transcripts() {
            let Some(assigned) = assigned.get(&member) else {
                continue;
            };
            let kept = told.0.remove(&member);
            let strayed = Strayed::after(kept.clone(), &transcript, assigned, now);
            let mut strayed = strayed.unwrap_or_else(|error| {
                tracing::warn!(%error, path = %transcript.path().display(), "co daemon: what a chat runs on does not read");
                kept
            });
            if let Some(strayed) = &mut strayed
                && !strayed.told
                && strayed.since.duration_until(strayed.last) >= LET
            {
                tells.push(Tell::notice(
                    MANAGER,
                    strayed.said(&member, assigned),
                    Wake::Now,
                ));
                strayed.told = true;
            }
            if let Some(strayed) = strayed {
                told.0.insert(member, strayed);
            }
        }
        Ok(tells)
    }
}

/// What stood before a chat's first call on something else, in words.
fn before(before: &Before) -> String {
    match before {
        Before::Refusal => {
            "Right before, the safeguards refused an answer and Claude Code changed the model".to_owned()
        }
        Before::Start(how) => format!("Right before, its session started ({how})"),
        Before::Earlier => "It ran so before that too, more than a day back".to_owned(),
        Before::Nothing => "Its transcript shows no cause right before".to_owned(),
    }
}

impl Strayed {
    /// What is known of a chat once its conversation `transcript` was read, `kept` before; none for one that runs as
    /// `assigned`. Its last call alone is read, but for one that strayed and that the manager has not heard of.
    fn after(
        kept: Option<Strayed>,
        transcript: &Transcript,
        assigned: &Assigned,
        now: Timestamp,
    ) -> io::Result<Option<Strayed>> {
        let path = transcript.path();
        let Some(on) = transcript.last_on()? else {
            // An empty conversation sets nothing back: what ran before it counts on.
            return Ok(kept);
        };
        if assigned.is(&on) {
            return Ok(kept.filter(|kept| kept.told && kept.of == path));
        }
        let kept = kept.filter(|kept| kept.on == on);
        if let Some(kept) = &kept
            && kept.told
        {
            let of = path.to_owned();
            return Ok(Some(Strayed { of, ..kept.clone() }));
        }
        let from = now.checked_sub(BACK).unwrap_or(Timestamp::MIN);
        let Some(astray) = transcript.astray(assigned, from)? else {
            return Ok(kept);
        };
        let (since, before) = kept.map_or_else(
            || (astray.since, before(&astray.before)),
            |kept| (kept.since, kept.before),
        );
        Ok(Some(Strayed {
            on,
            since,
            last: astray.last,
            calls: astray.calls,
            before,
            of: path.to_owned(),
            told: false,
        }))
    }

    /// The word on `member`'s chat, which is to run as `assigned`.
    fn said(&self, member: &str, assigned: &Assigned) -> String {
        let Strayed {
            on,
            since,
            calls,
            before,
            ..
        } = self;
        let effort = on
            .effort
            .as_ref()
            .map_or_else(String::new, |effort| format!(" at {effort} effort"));
        format!(
            "{member}: its chat runs on {}{effort}, and its role on {} at {} effort, since {} UTC: {calls} calls in its conversation now. {before}. It was not set back by itself: change it in the app. You hear of it again only once it runs on something else.",
            on.model,
            assigned.model,
            assigned.effort,
            Minute(*since),
        )
    }
}
