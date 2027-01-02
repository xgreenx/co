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
    shown::ShownCall,
    transcript::Transcript,
};
use co_store::{
    action::{
        Act,
        Endings,
    },
    settings::Settings,
    store::Store,
};
use co_watch::conversations::exchange::{
    Came,
    Crowded,
};
use serde_json::value::RawValue;

use super::exchanging::ChatProcesses;
use crate::cmd::hook::seen::SeenPart;

/// Prints the review of a chat that is compacted now.
pub trait LaysAgain: Send + Sync {
    /// The review of `came`, whose chat keeps the parts of reviews with the marks `stays`: its calls, and whether they tell only
    /// what is new to who has those. That the chat holds them nobody writes down: its transcript shows it.
    fn lays_again(
        &self,
        came: Came<'_>,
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
    /// Whether `calls` leave room for the review itself in a conversation that holds `held` tokens without them.
    fn holds(&self, held: u64, calls: &[ShownCall]) -> bool {
        let laid = calls.iter().map(|call| call.printed.len()).sum();
        let all = held.saturating_add(self.length.tokens_in(laid));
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
        let mut endings = Endings::of(store);
        let mut open = None;
        for action in roster.known_to(session, conversation) {
            if let Act::Review { change, .. } = &action.act
                && !endings.is_over(action).map_err(Refusal::of)?
            {
                open = Some((action, change));
            }
        }
        let Some((action, change)) = open else {
            return Ok(None);
        };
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
            action,
        };
        let build = &self.settings.now().build;
        let room = Room {
            size: build.compaction(Some(&member.role))?,
            length: build.review_length()?,
        };
        let laid = |calls: Vec<ShownCall>| -> Vec<RelaidCall> {
            let one = |ShownCall { command, printed }| RelaidCall { command, printed };
            calls.into_iter().map(one).collect()
        };
        let stays = SeenPart::marks_of(view.opening());
        let begins = view.begins.zip(view.opening().last());
        if let Some((begins, last)) = begins.filter(|_| !stays.is_empty()) {
            let (calls, rests) = self.opens.lays_again(came, &stays)?;
            if rests && room.holds(begins, &calls) {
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
        let (calls, _) = self.opens.lays_again(came, &BTreeSet::new())?;
        let kind = match change {
            ChangeName::PullRequest(_) => "pr",
            ChangeName::Number(_) => "change",
        };
        let is_laid = !calls.is_empty() && room.holds(Crowded::BEGINS, &calls);
        Ok(Some(match is_laid {
            true => Relaid {
                says: format!(
                    "This conversation was compacted. `co` laid your review of {change} into it again: it stands whole behind this, as \
                     at its start. Go on with the review from the summary."
                ),
                keeps: None,
                calls: laid(calls),
            },
            false => Relaid {
                says: format!(
                    "This conversation was compacted, and your review of {change} does not stand in it any more. Run `co {kind} take \
                     {change}` before your next step: no verdict is taken before you have read it again."
                ),
                keeps: None,
                calls: Vec::new(),
            },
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
