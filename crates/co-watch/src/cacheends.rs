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
use co_session::turns::Begun;
use co_store::{
    action::{
        Act,
        Action,
        Endings,
    },
    fresh_reviews::{
        Cache,
        FreshReviews,
    },
    roster::Roster,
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
        To,
    },
};

/// How soon a chat is looked at again that was at work: nothing tells of a turn's end.
const LOOK: Duration = Duration::from_secs(60);
const SECOND: Duration = Duration::from_secs(1);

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

/// The conversations that were asked, by name.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CacheEndsTold(BTreeMap<String, Asked>);

/// An ask that a conversation got.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Asked {
    pub(crate) at: Timestamp,
    /// The unfinished actions of the conversation then: those that it named, and those whose summaries stood.
    pub(crate) actions: BTreeSet<Action>,
}

/// A conversation at rest, with the unfinished actions that it knows best.
pub(crate) struct Pause {
    pub(crate) last: LastRead,
    pub(crate) actions: Vec<Action>,
}

/// One that its chat runs now.
struct Running {
    session: String,
    pause: Pause,
}

/// What a chat is asked.
pub(crate) struct SumUp<'r> {
    pub(crate) actions: &'r [Action],
    pub(crate) end: At,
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
            "\nOf one that this conversation knows nothing of, write nothing. Whoever goes on with one, you included, may know \
             its task, its talk and that text alone. Into it go what is done and where, what is left with the next step first, what was tried and failed, what you promised and to whom, \
             and every limit that holds for it, by whom and until when; of a review also what you read, what you found and \
             what you still doubt. The code of the change stays out: it is printed again. Everybody on the task reads it: of \
             what was told by message alone it names the message's id, never the finding; one by which anybody takes funds \
             stands there as `see my message to the team lead`. Read and start nothing else for it, and end your turn \
             then: `--last` on the last of these commands does it, with no words behind it.",
        )
    }
}

impl Running {
    /// Those of `open`, by the name of the conversation, as far as a task of `store` can keep a summary of them and the member
    /// of the chat may write it, as `roster` tells.
    fn all(
        open: Vec<HeldAction>,
        (store, roster): (&ReadStore, &Roster),
    ) -> Result<BTreeMap<String, Running>, PassError> {
        let mut running: BTreeMap<String, Running> = BTreeMap::new();
        let mut endings = Endings::of(store);
        for held in open {
            let HeldAction {
                action, known_by, ..
            } = held;
            if !Pause::lasts(&action) {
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
                // Nobody asks a member at rest for a summary.
                && !roster
                    .by_session(&session)
                    .is_some_and(|member| roster.rest_of(&member.name).is_some())
                // Another conversation lies there for now.
                && !roster.lent.contains_key(&session)
                && let Some(task) = action.task(store)?
                && endings.lets_sum_up(
                    (roster, (&session, &conversation)),
                    &task,
                    &action,
                )?
            {
                let one = running.entry(conversation).or_insert_with(|| Running {
                    session,
                    pause: Pause {
                        last,
                        actions: Vec::new(),
                    },
                });
                one.pause.actions.push(action);
            }
        }
        Ok(running)
    }
}

impl Pause {
    /// Whether a task tells the end of `action`, and others read how far it is.
    pub(crate) fn lasts(action: &Action) -> bool {
        matches!(
            action.act,
            Act::Work(_) | Act::Review { .. } | Act::Cover(_)
        )
    }

    /// Those of its actions that the conversation worked on since their summaries, where `begun` tells what began in it after a
    /// moment. Where it has only been `asked` since, none that it had then: the turn that the ask began ends within `before`.
    pub(crate) fn unsummed(
        &self,
        (asked, before): (Option<&Asked>, Duration),
        store: &ReadStore,
        begun: impl FnOnce(Timestamp) -> io::Result<Begun>,
    ) -> Result<Vec<Action>, PassError> {
        let mut summed = BTreeMap::new();
        for action in &self.actions {
            let task = action.task(store)?;
            let summary = task.as_ref().and_then(|task| task.summary_of(action));
            if let Some(summary) = summary {
                // The log holds whole seconds.
                let at = Timestamp::from(summary.at) + SECOND;
                summed.insert(action, at);
            }
        }
        let moments = summed.values().copied().chain(asked.map(|asked| asked.at));
        let Some(first) = moments.min() else {
            return Ok(self.actions.clone());
        };
        let begun = begun(first).map_err(Refusal::of)?;
        let after = |all: &[Timestamp], since: Timestamp| {
            all.iter().filter(|at| **at > since).count()
        };
        let written: Vec<Timestamp> = summed.values().copied().collect();
        // The call that writes a summary begins before it, so behind each stand those alone that wrote the later ones.
        let ends = |at: Timestamp| after(&begun.calls, at) <= after(&written, at);
        let stands = |action: &Action| {
            summed.get(action).is_some_and(|at| {
                let mut later = written.iter().filter(|one| *one >= at);
                after(&begun.prompts, *at) == 0 && later.all(|at| ends(*at))
            })
        };
        let left_out = |action: &Action| {
            asked.is_some_and(|asked| {
                asked.actions.contains(action)
                    // The ask itself is a prompt.
                    && after(&begun.prompts, asked.at) <= 1
                    && Timestamp::from(self.last.at) <= asked.at + before
            })
        };
        let own = self.actions.iter();
        let unsummed = own.filter(|action| !stands(action) && !left_out(action));
        Ok(unsummed.cloned().collect())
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
        let running =
            Running::all(conversations.open(store, &roster)?, (store, &roster))?;
        asked.retain(|name, _| running.contains_key(name));
        // A call from now on keeps its conversation in the cache for longer than that.
        let mut next = now + rest.cached.saturating_sub(before).max(LOOK);
        if !roster.lent.is_empty() {
            // The own conversation of such a chat is back in a moment, and its cache may end soon.
            next = next.min(now + LOOK);
        }
        let mut due = Vec::new();
        for (name, one) in &running {
            let Some(Cache::Until(end)) = one.pause.last.cache else {
                continue;
            };
            let ends = Timestamp::from(end);
            let from = ends.checked_sub(before).unwrap_or(Timestamp::MIN);
            if from > now {
                next = next.min(from);
            } else if ends > now {
                let last = (asked.get(name), before);
                let begun = |since| conversations.begun_after(name, since);
                match one.pause.unsummed(last, store, begun) {
                    Ok(actions) if actions.is_empty() => {}
                    Ok(actions) => due.push((name, &one.session, actions, end)),
                    Err(error) => {
                        tracing::warn!(%error, conversation = name, "co_watch::cacheends: a conversation is not asked for its summary");
                    }
                }
            }
        }
        let sessions: BTreeSet<&str> = due
            .iter()
            .map(|(_, session, ..)| session.as_str())
            .collect();
        let idle = match sessions.is_empty() {
            true => BTreeSet::new(),
            false => self.chats.idle(&sessions)?,
        };
        let mut tells = Vec::new();
        for (name, session, actions, end) in due {
            if !idle.contains(session) {
                next = next.min(now + LOOK);
                continue;
            }
            let text = SumUp {
                actions: &actions,
                end,
            };
            let to = match actions.first() {
                Some(action) => To::called(session, action.clone()),
                None => To::chat(session),
            };
            tells.push(Tell::act(to, text.to_string(), Wake::Now));
            let actions = running
                .get(name)
                .into_iter()
                .flat_map(|one| &one.pause.actions);
            let actions = actions.cloned().collect();
            asked.insert(name.clone(), Asked { at: now, actions });
        }
        self.next = Some(next);
        Ok(tells)
    }
}
