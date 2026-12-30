//! `action.held`: where the conversation of an action lies, how long it is, and until when the cache holds it.

use std::{
    cmp::Reverse,
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt,
    io,
    path::PathBuf,
};

use co_core::{
    At,
    Build,
    ConfigError,
    Home,
    daemon::{
        Route,
        StoreId,
    },
};
use co_session::{
    session::SessionId,
    transcript::Transcript,
    turns::Begun,
};
use co_store::{
    action::{
        Action,
        Endings,
        NamedAction,
    },
    fresh_reviews::{
        Cache,
        FreshRest,
        FreshReviews,
        LastCall,
    },
    roster::{
        Holding,
        Roster,
    },
    store::{
        ReadStore,
        StoreError,
    },
};
use jiff::Timestamp;
use serde::{
    Deserialize,
    Serialize,
};

use crate::pace::Budget;

pub mod exchange;

/// The folder of the daemon's own in which a conversation lies that no chat holds, by the key of its action.
const STORED: &str = "conversations";

/// `action.held`: what is known of actions.
pub struct ActionRoute;

impl Route for ActionRoute {
    const NAME: &'static str = "action.held";
    type Ask = Which;
    type Answer = Vec<HeldAction>;
    const WRITES: bool = false;
}

/// Of which actions.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Which {
    /// Those that this conversation of the caller's knows.
    Own(String),
    /// The one named.
    Named(NamedAction),
    /// All that a conversation was given and that are not over.
    Open,
}

/// An action, with the conversations that know it, the one that it was given to last first.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeldAction {
    /// The action.
    pub action: Action,
    /// Whether a task tells that it is over.
    pub over: bool,
    /// The conversations.
    pub known_by: Vec<KnownBy>,
}

/// A conversation that knows an action.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KnownBy {
    /// Where it lies.
    pub place: Place,
    /// Its last call; none before the first, and where its transcript does not read.
    pub last: Option<LastRead>,
}

/// Where a conversation lies.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Place {
    /// In the store of conversations, by the key of this action.
    Store(Action),
    /// In a chat.
    Chat {
        /// The conversation's name.
        conversation: String,
        /// The chat that ran it last, by its member's session.
        session: String,
        /// The member's name; none for one that left the staff.
        name: Option<String>,
        /// Since when the chat has the action in it.
        since: At,
        /// Whether the chat runs it now.
        runs: bool,
    },
}

/// What the last call of the model in a conversation tells of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LastRead {
    /// The tokens that the model read in it.
    pub tokens: u64,
    /// When it answered.
    pub at: At,
    /// How long the cache holds the conversation; none where the company does not say.
    pub cache: Option<Cache>,
}

/// The conversations of members: those in Claude Code's own folder, and those that no chat holds.
#[derive(Clone, Debug)]
pub struct Conversations {
    home: Home,
    /// The folder of those that no chat holds.
    stored: PathBuf,
    budget: Budget,
    rest: Option<FreshRest>,
}

impl Conversations {
    /// Those below `home`, for the store `id`, by the settings in `build`.
    pub fn of(
        home: &Home,
        id: &StoreId,
        build: &Build,
    ) -> Result<Conversations, ConfigError> {
        Ok(Conversations {
            home: home.clone(),
            stored: home.state_dir(id).join(STORED),
            budget: Budget::of(build)?,
            rest: FreshReviews::of(build)?.and_then(|rule| rule.rest),
        })
    }

    /// Where the conversation that is kept by `action` lies while no chat holds it.
    pub fn stored(&self, action: &Action) -> PathBuf {
        self.stored.join(format!("{action}.jsonl"))
    }

    /// The last call of the model in the conversation of that name; none before the first, or where its transcript does not
    /// read.
    pub fn last_call(&self, conversation: &str) -> Option<LastCall> {
        let id: SessionId = conversation.parse().ok()?;
        let found = Transcript::of_session(&self.home.claude_projects(), &id);
        let found = found.inspect_err(|error| {
            tracing::warn!(%error, conversation, "the transcript of a conversation was not found");
        });
        self.last_call_in(&found.ok()??)
    }

    /// What the conversation of that name began after `since`.
    pub fn begun_after(&self, conversation: &str, since: Timestamp) -> io::Result<Begun> {
        let id: SessionId = conversation.parse().map_err(io::Error::other)?;
        let found = Transcript::of_session(&self.home.claude_projects(), &id)?;
        found.map_or_else(|| Ok(Begun::default()), |found| found.begun_after(since))
    }

    fn last_call_in(&self, transcript: &Transcript) -> Option<LastCall> {
        let call = transcript.last_call();
        let call = call.inspect_err(|error| {
            let path = transcript.path().display();
            tracing::warn!(%error, %path, "the last call of a conversation was not read");
        });
        let call = call.ok().flatten()?;
        let at = call.at?;
        let limited = self.budget.limited_since(&self.home, at);
        let limited = limited.inspect_err(|error| {
            tracing::warn!(%error, "whether an account reached its limit was not read");
        });
        Some(LastCall {
            tokens: call.tokens,
            at,
            limited: limited.unwrap_or_default(),
        })
    }

    fn read(&self, last: LastCall) -> LastRead {
        LastRead {
            tokens: last.tokens,
            at: last.at.into(),
            cache: self.rest.map(|rule| rule.cache(last)),
        }
    }

    /// What is known of `action`, where `roster` tells who was given it.
    pub fn held(
        &self,
        roster: &Roster,
        endings: &mut Endings<'_>,
        action: &Action,
    ) -> Result<HeldAction, StoreError> {
        let shown = endings.shown(action)?;
        let names = Conversations::names(roster, endings)?.remove(&shown);
        let names = names.unwrap_or_default();
        let over = endings.is_over(&shown)?;
        Ok(self.held_as(roster, (shown, over), &names, |name| self.last_read(name)))
    }

    /// The names under which each action was given: a review keeps the one that it was taken by.
    fn names<'r>(
        roster: &'r Roster,
        endings: &mut Endings<'_>,
    ) -> Result<BTreeMap<Action, Vec<&'r Action>>, StoreError> {
        let mut names: BTreeMap<Action, Vec<&Action>> = BTreeMap::new();
        for name in roster.given() {
            names.entry(endings.shown(name)?).or_default().push(name);
        }
        Ok(names)
    }

    fn last_read(&self, conversation: &str) -> Option<LastRead> {
        self.last_call(conversation).map(|last| self.read(last))
    }

    /// The same of the action that was given by `names`, where `last` tells the last call of a conversation in a chat.
    fn held_as(
        &self,
        roster: &Roster,
        (action, over): (Action, bool),
        names: &[&Action],
        mut last: impl FnMut(&str) -> Option<LastRead>,
    ) -> HeldAction {
        let kept_by = names.iter().flat_map(|name| roster.kept_by(name));
        let kept_by: BTreeSet<&Action> = kept_by.collect();
        let stored = kept_by.into_iter().filter_map(|kept_by| {
            let stored = Transcript::at(self.stored(kept_by));
            stored.path().is_file().then(|| KnownBy {
                place: Place::Store(kept_by.clone()),
                last: self.last_call_in(&stored).map(|last| self.read(last)),
            })
        });
        let holding = names.iter().flat_map(|name| roster.holding(name));
        let mut holding: Vec<Holding<'_>> = holding.collect();
        // One that was given it by both names knows it since the first time.
        holding.sort_by_key(|one| one.since);
        let mut told = BTreeSet::new();
        holding.retain(|one| told.insert(one.conversation));
        holding.sort_by_key(|one| Reverse(one.since));
        let in_chats = holding.into_iter().map(|one| {
            let Holding {
                session,
                conversation,
                since,
                runs,
            } = one;
            KnownBy {
                place: Place::Chat {
                    conversation: conversation.to_owned(),
                    session: session.to_owned(),
                    name: roster.by_session(session).map(|member| member.name.clone()),
                    since,
                    runs,
                },
                last: last(conversation),
            }
        });
        HeldAction {
            action,
            over,
            known_by: stored.chain(in_chats).collect(),
        }
    }

    /// All actions that a conversation was given and that are not over, in the order of their keys.
    pub fn open(
        &self,
        store: &ReadStore,
        roster: &Roster,
    ) -> Result<Vec<HeldAction>, StoreError> {
        let mut endings = Endings::of(store);
        let mut open = Vec::new();
        // One conversation may know many actions, and its transcript is read once.
        let mut read = BTreeMap::new();
        let mut last = |name: &str| {
            let read = read.entry(name.to_owned());
            *read.or_insert_with(|| self.last_read(name))
        };
        for (action, names) in Conversations::names(roster, &mut endings)? {
            // The transcripts of those that are over are not read.
            if !endings.is_over(&action)? {
                open.push(self.held_as(roster, (action, false), &names, &mut last));
            }
        }
        Ok(open)
    }
}

impl fmt::Display for HeldAction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let HeldAction {
            action,
            over,
            known_by,
        } = self;
        let over = if *over { ", which is over" } else { "" };
        if known_by.is_empty() {
            return write!(f, "{action}{over}: no conversation knows it");
        }
        write!(f, "{action}{over}:")?;
        known_by.iter().try_for_each(|one| write!(f, "\n- {one}"))
    }
}

impl fmt::Display for KnownBy {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.place)?;
        let Some(LastRead { tokens, at, cache }) = &self.last else {
            return f.write_str("; its last call is not known");
        };
        write!(f, "; its last call read {tokens} tokens at {at}")?;
        match cache {
            Some(Cache::Until(end)) => write!(f, ", and the cache holds it until {end}"),
            Some(Cache::Limited) => f.write_str(
                ", and an account reached its limit since, so no cache may hold it",
            ),
            None => Ok(()),
        }
    }
}

impl fmt::Display for Place {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Place::Store(action) => write!(f, "in no chat, kept as {action}"),
            Place::Chat {
                conversation,
                session,
                name,
                since,
                runs,
            } => {
                let name = name.as_deref().unwrap_or(session);
                let runs = match runs {
                    true => "which runs it now",
                    false => "which does not run it now",
                };
                write!(
                    f,
                    "conversation {conversation}, in the chat of {name} since {since}, {runs}"
                )
            }
        }
    }
}
