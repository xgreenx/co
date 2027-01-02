//! The review that stands in a reviewer's conversation again once Claude Code compacted it, as the daemon gives it.

use std::{
    collections::BTreeSet,
    sync::Arc,
};

use co_core::{
    ChangeName,
    Compaction,
    Home,
    Refusal,
    ReviewLength,
    daemon::{
        Caller,
        Handler,
        Reply,
        Route as _,
    },
};
use co_messages::answer::Identify;
use co_review::fresh::{
    Relaid,
    RelaidCall,
    RelaidRoute,
};
use co_session::{
    in_view::ToolAnswer,
    shown::ShownCall,
    transcript::Transcript,
};
use co_store::{
    exchanges::Exchanges,
    settings::Settings,
    store::Store,
};
use co_watch::{
    calls::Taken,
    conversations::exchange::{
        Came,
        Crowded,
    },
};
use serde_json::value::RawValue;

use super::exchanging::ChatProcesses;
use crate::cmd::hook::seen::SeenPart;

/// Prints the review of a chat that is compacted now.
pub trait LaysAgain: Send + Sync {
    /// The review that the member of `session` has the seat of now, in this `conversation`; none without one.
    fn reads(&self, session: &str, conversation: &str) -> Result<Option<Taken>, Refusal>;

    /// The review `taken`, for the chat of `came`, which keeps what has the marks `stays`: its calls, and whether they tell only
    /// what is new to who has that. That the chat holds them nobody notes: its transcript shows it.
    fn lays_again(
        &self,
        came: Came<'_>,
        taken: Taken,
        stays: &BTreeSet<String>,
    ) -> Result<(Vec<ShownCall>, bool), Refusal>;
}

/// Gives the review that a compaction takes from its reader.
pub struct Relaying {
    /// The tasks and the staff log.
    pub store: Arc<Store>,
    /// The settings, as they are now.
    pub settings: Settings,
    /// Which member asks.
    pub identify: Arc<dyn Identify>,
    /// The home with the transcripts.
    pub home: Home,
    /// The processes that run the members' chats.
    pub processes: ChatProcesses,
    /// What prints a review for a chat.
    pub opens: Box<dyn LaysAgain>,
}

/// What a conversation has room for.
struct Room {
    size: Option<Compaction>,
    length: ReviewLength,
}

impl Room {
    /// Whether `calls` and what the tools of `kept` answered leave room for the review itself in a conversation that holds `held`
    /// tokens without them.
    fn holds(&self, held: u64, kept: &[ToolAnswer], calls: &[ShownCall]) -> bool {
        let laid: usize = calls.iter().map(|call| call.printed.len()).sum();
        let stays: usize = kept.iter().map(|answer| answer.text.len()).sum();
        let all = held.saturating_add(self.length.tokens_in(laid + stays));
        !self.size.is_some_and(|size| size.is_near(all))
    }
}

impl Relaying {
    /// What stands beside the summary of `conversation`, which the member of `caller` runs: the start of it, where that holds a
    /// look at the review and leaves room, with what is new since; else the whole review behind the summary.
    fn relaid(
        &self,
        caller: &Caller,
        conversation: &str,
    ) -> Result<Option<Relaid>, Refusal> {
        let session = self.identify.asking(caller)?.member;
        let session = session.as_str();
        let store = self.store.reading();
        let roster = store.roster()?;
        let running = roster.running.get(session);
        let runs = running.is_some_and(|running| running.conversation == conversation);
        let Some(member) = roster.by_session(session).filter(|_| runs) else {
            return Ok(None);
        };
        let Some(taken) = self.opens.reads(session, conversation)? else {
            return Ok(None);
        };
        let Some(action) = taken.action.clone() else {
            return Ok(None);
        };
        let change = &taken.change;
        let id = conversation.parse().map_err(Refusal::of)?;
        let transcript = Transcript::of_session(&self.home.claude_projects(), &id);
        let view = transcript
            .and_then(|transcript| transcript.map(|one| one.in_view()).transpose())
            .map_err(Refusal::of)?
            .unwrap_or_default();
        let folder = self.processes.folder(session)?.unwrap_or_default();
        let came = Came {
            session,
            conversation,
            folder: &folder,
            action: &action,
        };
        let build = &self.settings.now().build;
        let room = Room {
            size: Exchanges::compaction(
                build,
                &roster,
                Some(&member.role),
                (session, conversation),
            )?,
            length: build.review_length()?,
        };
        let laid = |calls: Vec<ShownCall>| -> Vec<RelaidCall> {
            let one = |ShownCall { command, printed }| RelaidCall { command, printed };
            calls.into_iter().map(one).collect()
        };
        let stays = SeenPart::kept_in(view.opening());
        let begins = view.begins.zip(view.opening().last());
        if let Some((begins, last)) = begins.filter(|_| !stays.is_empty()) {
            let (calls, rests) = self.opens.lays_again(came, taken.clone(), &stays)?;
            // The mod keeps the model's first answer with the start where the prompt before it is hidden from mods.
            if rests && room.holds(begins, view.first(), &calls) {
                return Ok(Some(Relaid {
                    says: format!(
                        "This conversation was compacted, and its start stands before the summary still, whole and word for word, with \
                         your look at {change}. Behind this stands what `co` ran for you: what is new since that look. Go on with the \
                         review from there."
                    ),
                    keeps: Some(last.call.clone()),
                    calls: laid(calls),
                }));
            }
        }
        let (calls, _) = self
            .opens
            .lays_again(came, taken.clone(), &BTreeSet::new())?;
        let ChangeName::PullRequest(_) = change else {
            return Ok(Some(Relaid {
                says: format!(
                    "This conversation was compacted, and {change}, which you review, does not stand in it any more. `co pr diff \
                     {change}` prints it: read it again before your verdict."
                ),
                keeps: None,
                calls: laid(calls),
            }));
        };
        let has_room = room.holds(Crowded::BEGINS, &[], &calls);
        let (says, calls) = if calls.is_empty() {
            (
                format!(
                    "This conversation was compacted, and your review of {change} does not stand in it any more. Run `co pr take \
                     {change}` before your next step: no verdict is taken before you have read it again."
                ),
                Vec::new(),
            )
        } else if has_room {
            (
                format!(
                    "This conversation was compacted. `co` laid your review of {change} into it again: it stands whole behind this, as \
                     at its start. Go on with the review from the summary."
                ),
                laid(calls),
            )
        } else {
            (
                format!(
                    "This conversation was compacted, and your review of {change} is too huge for it: what `co pr take` prints, even \
                     shortened, leaves no room for the review itself. Do not run it again, and give no verdict: none is taken without \
                     the change. Tell the team lead, who decides how it is read."
                ),
                Vec::new(),
            )
        };
        Ok(Some(Relaid {
            says,
            keeps: None,
            calls,
        }))
    }
}

impl Handler for Relaying {
    fn routes(&self) -> &'static [&'static str] {
        &[RelaidRoute::NAME]
    }

    fn handle(
        &self,
        caller: &Caller,
        _route: &str,
        ask: &RawValue,
    ) -> Reply<Box<RawValue>> {
        RelaidRoute::reply(ask, |of: String| self.relaid(caller, &of))
    }
}
