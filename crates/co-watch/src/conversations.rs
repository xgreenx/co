//! `action.held`: where the conversation of an action lies, how long it is, and until when the cache holds it.

use std::{
    cmp::Reverse,
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt,
    fs,
    io,
    os::unix::fs::MetadataExt as _,
    path::PathBuf,
    slice,
};

use co_core::{
    At,
    Build,
    ConfigError,
    Home,
    Refusal,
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
        STORED,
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
mod lending;
mod old;
pub mod research;
pub mod stirs;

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

/// Where the conversation lies that was begun for one action alone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LiesAt {
    /// No conversation was given the action.
    Nowhere,
    /// The one that was given it knows more than that, or may.
    WithOthers,
    /// No transcript lies where it belongs.
    Gone,
    /// Here.
    Here(Lying),
}

/// A conversation where it lies. Of two looks that find the same, no other one lay there between them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lying {
    /// Its transcript.
    pub file: PathBuf,
    /// What the disk knows that by.
    pub inode: u64,
    /// The chat that was the last to go on in it, by its member's session.
    pub session: String,
    /// Since when that chat runs it; none while none does.
    pub runs: Option<At>,
    /// When the daemon last laid a conversation in that chat.
    pub laid: Option<At>,
    /// When it began empty; none where the staff log does not tell it.
    pub began: Option<At>,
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

    /// Where the conversation lies that the daemon began for one action alone, by the staff log of `roster`: a review has several
    /// `names`, and of two conversations the one that began last counts. Refused while it or the chat that runs it is lent, or on
    /// its way to another conversation: the files tell that before the log does.
    pub fn alone(&self, roster: &Roster, names: &[Action]) -> Result<LiesAt, Refusal> {
        let holding = names.iter().flat_map(|name| roster.holding(name));
        let mut holding: Vec<Holding<'_>> = holding.collect();
        holding.sort_by_key(|one| Reverse(one.since));
        let keepers = names.iter().flat_map(|name| roster.kept_by(name));
        let Some(keeper) = keepers.max_by_key(|keeper| roster.began(keeper)) else {
            return Ok(match holding.is_empty() {
                true => LiesAt::Nowhere,
                false => LiesAt::WithOthers,
            });
        };
        // Where a chat has it by the log, what the store has under the same key is an older one.
        let (last_in, began) = (roster.last_in(keeper), roster.began(keeper));
        let chat = holding.iter().find(|one| {
            last_in == Some(one.session)
                || roster.conversation_began(one.conversation) == began
        });
        // Also where its member left the staff and so runs nothing: a lent one may lie there still.
        let there = chat.map(|one| one.session);
        let mut moves = there.is_some_and(|chat| roster.lent.contains_key(chat));
        for action in names.iter().chain([keeper]) {
            moves |= self.is_moving(action, there)? || self.is_lent(action, there)?;
        }
        if moves {
            return Err(Refusal::new(
                "the conversation is on its way to another place; ask again",
            ));
        }
        let alone = (slice::from_ref(keeper), true);
        let is_alone =
            |one: &Holding<'_>| roster.told_of(one.session, one.conversation) == alone;
        if !names.contains(keeper)
            || roster.content(keeper) != alone
            || chat.is_some_and(|one| !is_alone(one))
            || holding.iter().any(|one| one.runs && !is_alone(one))
        {
            return Ok(LiesAt::WithOthers);
        }
        let file = match chat {
            Some(one) => {
                let id: SessionId = one.conversation.parse().map_err(Refusal::of)?;
                let found = Transcript::of_session(&self.home.claude_projects(), &id);
                let found = found.map_err(Refusal::of)?;
                found.map(|found| found.path().to_owned())
            }
            None => Some(self.stored(keeper)),
        };
        let inode = file.as_deref().map(fs::metadata).transpose();
        let (file, inode) = match (file, inode) {
            (Some(file), Ok(Some(found))) => (file, found.ino()),
            (_, Err(error)) if error.kind() != io::ErrorKind::NotFound => {
                return Err(Refusal::of(error));
            }
            _ => return Ok(LiesAt::Gone),
        };
        let session = chat.map(|one| one.session).or(last_in).unwrap_or_default();
        Ok(LiesAt::Here(Lying {
            file,
            inode,
            session: session.to_owned(),
            runs: chat.filter(|one| one.runs).map(|one| one.since),
            laid: roster.laid.get(session).copied(),
            began,
        }))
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
            is_compacted: call.is_compacted,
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
