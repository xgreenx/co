//! The conversations whose cache is about to end while what they know is unfinished: each is asked once for a summary of it,
//! at the price of a cached call, so that whoever goes on later need not read the whole conversation again.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt,
    io,
    sync::Arc,
    time::Duration,
};

use co_core::{
    At,
    Build,
    Home,
    Refusal,
    daemon::StoreId,
};
use co_messages::messages::record::Wake;
use co_store::{
    action::{
        Act,
        Action,
    },
    fresh_reviews::{
        Cache,
        FreshReviews,
    },
    store::{
        ReadStore,
        Store,
    },
};
use jiff::Timestamp;
use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    conversations::{
        Conversations,
        HeldAction,
        KnownBy,
        LastRead,
        Place,
    },
    duty::{
        Duty,
        PassError,
        Tell,
    },
};

/// How soon a chat is looked at again that was at work: nothing tells of a turn's end.
const LOOK: Duration = Duration::from_secs(60);

/// Which chats can be asked something now.
pub trait Idling: Send + Sync + 'static {
    /// Those of `sessions` that run no turn and that nobody stopped or put to sleep.
    fn idle(&self, sessions: &BTreeSet<&str>) -> Result<BTreeSet<String>, Refusal>;
}

/// The duty.
pub struct CacheEnds<C> {
    /// Tells which chats idle.
    pub chats: Arc<C>,
    /// The tasks and the staff log.
    pub store: Arc<Store>,
    /// The home with the transcripts.
    pub home: Home,
    /// The store's id, which names the folder of the conversations that no chat holds.
    pub id: StoreId,
    /// The company's settings.
    pub build: Build,
    /// When the next conversation has to be asked, as the last pass saw it.
    pub next: Option<Timestamp>,
}

/// The conversations that were asked, by name, each with when.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CacheEndsTold(BTreeMap<String, Timestamp>);

/// A conversation that its chat runs now, with the unfinished actions that were given to it last.
struct Running {
    session: String,
    last: LastRead,
    actions: Vec<Action>,
}

/// What a chat is asked.
struct SumUp<'r> {
    actions: &'r [Action],
    end: At,
}

impl fmt::Display for SumUp<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let SumUp { actions, end } = self;
        write!(
            f,
            "The cache of this conversation ends at {end}, and what you have in it is not finished. Write now how far each of \
             these is:"
        )?;
        for action in *actions {
            write!(f, "\n- `co summary {action} --body-file -`")?;
        }
        f.write_str(
            "\nWhoever goes on with one, you included, may know its task, its talk and that text alone. Into it go what is \
             done and where, what is left with the next step first, what was tried and failed, what you promised and to whom, \
             and every limit that holds for it, by whom and until when; of a review also what you read, what you found and \
             what you still doubt. The code of the change stays out: it is printed again. Everybody on the task reads it: of \
             what was told by message alone it names the message's id, never the finding; one by which anybody takes funds \
             stands there as `see my message to the team lead`. Read and start nothing else for it, and end your turn then.",
        )
    }
}

impl Running {
    /// Those of `open`, by the name of the conversation, as far as a task of `store` can keep a summary of them.
    fn all(
        open: Vec<HeldAction>,
        store: &ReadStore,
    ) -> Result<BTreeMap<String, Running>, PassError> {
        let mut running: BTreeMap<String, Running> = BTreeMap::new();
        for held in open {
            let HeldAction {
                action,
                over,
                known_by,
            } = held;
            // Any other act has no end that the tasks tell, or is not for others to read.
            let lasts = matches!(
                action.act,
                Act::Work(_) | Act::Review { .. } | Act::Cover(_)
            );
            if !lasts || over != Some(false) {
                continue;
            }
            if let Some(KnownBy {
                place:
                    Place::Chat {
                        conversation,
                        session,
                        name: Some(_),
                        runs: true,
                        ..
                    },
                last: Some(last),
            }) = known_by.into_iter().next()
                && action.task(store)?.is_some()
            {
                let one = running.entry(conversation).or_insert_with(|| Running {
                    session,
                    last,
                    actions: Vec::new(),
                });
                one.actions.push(action);
            }
        }
        Ok(running)
    }

    /// When the first of the summaries of its actions was written; none where one has none.
    fn summed_at(&self, store: &ReadStore) -> Result<Option<At>, PassError> {
        let mut first: Option<At> = None;
        for action in &self.actions {
            let task = action.task(store)?;
            let summary = task.as_ref().and_then(|task| task.summary_of(action));
            let Some(summary) = summary else {
                return Ok(None);
            };
            first = Some(first.map_or(summary.at, |at| at.min(summary.at)));
        }
        Ok(first)
    }

    /// Whether `conversation`, this one, learned nothing since its summaries were written, or since it was `asked` for them.
    fn is_summed(
        &self,
        conversation: &str,
        asked: Option<Timestamp>,
        (store, conversations): (&ReadStore, &Conversations),
    ) -> Result<bool, PassError> {
        let prompts = |since: At| -> Result<usize, PassError> {
            let prompts = conversations.prompts_after(conversation, since);
            prompts.map_err(|error: io::Error| {
                Refusal::new(format!("{conversation} does not read: {error}")).into()
            })
        };
        // The ask itself is a prompt.
        if let Some(asked) = asked
            && prompts(asked.into())? <= 1
        {
            return Ok(true);
        }
        let summed = self.summed_at(store)?;
        summed.map_or(Ok(false), |at| Ok(prompts(at)? == 0))
    }
}

impl<C: Idling> Duty for CacheEnds<C> {
    const NAME: &'static str = "cache-ends";
    const EVERY: Duration = Duration::from_secs(60 * 60);
    type Told = CacheEndsTold;
    type Error = PassError;

    fn next(&self, _: Timestamp) -> Option<Timestamp> {
        self.next
    }

    fn pass(
        &mut self,
        CacheEndsTold(asked): &mut CacheEndsTold,
        now: Timestamp,
    ) -> Result<Vec<Tell>, PassError> {
        self.next = None;
        let rest = FreshReviews::of(&self.build)?.and_then(|rule| rule.rest);
        let Some((rest, before)) =
            rest.and_then(|rest| Some((rest, rest.summed_before?)))
        else {
            return Ok(Vec::new());
        };
        let store = self.store.reading();
        let conversations = Conversations::of(&self.home, &self.id, &self.build)?;
        let roster = store.roster()?;
        let running = Running::all(conversations.open(store, &roster)?, store)?;
        asked.retain(|name, _| running.contains_key(name));
        // A call from now on keeps its conversation in the cache for longer than that.
        let mut next = now + rest.cached.saturating_sub(before).max(LOOK);
        let mut due = Vec::new();
        for (name, one) in &running {
            let Some(Cache::Until(end)) = one.last.cache else {
                continue;
            };
            let ends = Timestamp::from(end);
            let from = ends.checked_sub(before).unwrap_or(Timestamp::MIN);
            if from > now {
                next = next.min(from);
            } else if ends > now && one.last.tokens > rest.over {
                let last = asked.get(name).copied();
                match one.is_summed(name, last, (store, &conversations)) {
                    Ok(true) => {}
                    Ok(false) => due.push((name, one, end)),
                    Err(error) => {
                        tracing::warn!(%error, "co_watch::cacheends: a conversation is not asked for its summary");
                    }
                }
            }
        }
        let sessions: BTreeSet<&str> =
            due.iter().map(|(_, one, _)| one.session.as_str()).collect();
        let idle = match sessions.is_empty() {
            true => BTreeSet::new(),
            false => self.chats.idle(&sessions)?,
        };
        let mut tells = Vec::new();
        for (
            name,
            Running {
                session, actions, ..
            },
            end,
        ) in due
        {
            if idle.contains(session) {
                asked.insert(name.clone(), now);
                let text = SumUp { actions, end }.to_string();
                tells.push(Tell::act(session, text, Wake::Now));
            } else {
                next = next.min(now + LOOK);
            }
        }
        self.next = Some(next);
        Ok(tells)
    }
}
