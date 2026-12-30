//! A chat goes on with its next piece, a row or a review, in the conversation of that piece: its process ends, the conversation that it
//! ran goes to the store of conversations, the one of the piece takes its place under the same name, and a message starts
//! the chat again. Each file is moved, never copied, and never over another one.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    ffi::OsStr,
    fs,
    io,
    ops::Not,
    path::{
        Path,
        PathBuf,
    },
    slice,
    sync::Arc,
    time::Duration,
};

use co_core::{
    At,
    Build,
    ChangeName,
    ConfigError,
    ForWhom,
    Home,
    MANAGER,
    Positions,
    Refusal,
    Replace as _,
    Switches,
    TEAM_LEAD,
    daemon::StoreId,
};
use co_messages::messages::record::Wake;
use co_session::transcript::Transcript;
use co_store::{
    action::{
        Act,
        Action,
        UNNAMED,
    },
    fresh_reviews::Cache,
    roster::{
        Began,
        Change,
        Holds,
        Roster,
    },
    settings::SettingsSet,
    store::Store,
};
use jiff::Timestamp;
use rustix::fs::{
    CWD,
    RenameFlags,
    renameat_with,
};
use serde::{
    Deserialize,
    Serialize,
    de::IgnoredAny,
};
use thiserror::Error;

use super::Conversations;
use crate::duty::{
    Duty,
    News,
    Tell,
    news::BellNews,
};

/// The folder beside the conversations of a file for each chat whose exchange is under way, by its session.
const MOVES: &str = ".moves";
/// What stands for the conversation's name in the file that a new one begins as.
const CONVERSATION: &str = "{conversation}";
/// How the app names the chats it starts: a message starts no other session again.
const OF_THE_APP: &str = "local_";
/// How soon a chat is looked at again that something keeps as it is.
const AGAIN: Duration = Duration::from_secs(60);

/// `exchange.toml`: whose chats change their conversation by an exchange of its content.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Exchanges {
    /// Whose.
    #[serde(rename = "for")]
    pub members: ForWhom,
    /// The file beside the settings that a new conversation begins as. `{conversation}` stands for its name there, `{at}`
    /// for the moment. A chat does not start on every file: this one has to be tried.
    pub begins: PathBuf,
}

impl Exchanges {
    /// The file's name.
    pub const FILE: &'static str = "exchange.toml";

    /// The rule of the company's settings; none where they hold no such file.
    pub fn of(build: &Build) -> Result<Option<Exchanges>, ConfigError> {
        build.read_if_there(Exchanges::FILE)
    }

    /// The sessions of `roster` whose chats go on with their next piece in the conversation of that piece, by the settings
    /// `set`: of those that begin anew at all the ones that this names, whose conversation the staff log tells. A team lead
    /// and the manager keep one conversation for all they do.
    pub fn chats(
        set: &SettingsSet,
        roster: &Roster,
    ) -> Result<BTreeSet<String>, ConfigError> {
        let Some(exchanges) = Exchanges::of(&set.build)? else {
            return Ok(BTreeSet::new());
        };
        let fresh = &set.config.routing.fresh_start;
        let served = roster.members().iter().filter(|member| {
            [&exchanges.members, fresh]
                .iter()
                .all(|named| named.serves(&member.name, &member.role))
                && ![MANAGER, TEAM_LEAD].contains(&member.role.as_str())
                && Next::starts(&member.session)
                && roster.running.contains_key(&member.session)
        });
        Ok(served.map(|member| member.session.clone()).collect())
    }

    /// The text that a new conversation begins as, from the file beside those of `build`; refused where no chat could read it.
    pub fn beginning(&self, build: &Build) -> Result<String, BeginsError> {
        let path = build.path().join(&self.begins);
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(source) => return Err(BeginsError::Unread { path, source }),
        };
        for (line, one) in text.lines().enumerate() {
            let read = serde_json::from_str::<BTreeMap<String, IgnoredAny>>(one);
            if let Err(source) = read {
                let line = line + 1;
                return Err(BeginsError::Line { path, line, source });
            }
        }
        match text.contains(CONVERSATION) {
            true => Ok(text),
            false => Err(BeginsError::Nameless(path)),
        }
    }
}

/// Why no chat can start on the file that a new conversation begins as.
#[derive(Debug, Error)]
pub enum BeginsError {
    /// It does not read.
    #[error("{} does not read: {source}", path.display())]
    Unread {
        /// The file.
        path: PathBuf,
        /// Why.
        source: io::Error,
    },
    /// A line is no object of JSON.
    #[error("{}:{line} is no object of JSON: {source}", path.display())]
    Line {
        /// The file.
        path: PathBuf,
        /// The line's number.
        line: usize,
        /// Why.
        source: serde_json::Error,
    },
    /// It does not say where the conversation's name goes.
    #[error("{} names the conversation nowhere: write `{CONVERSATION}` where its name goes", .0.display())]
    Nameless(PathBuf),
}

impl Switches for Exchanges {
    fn switches(&self) -> Positions {
        let Exchanges { members, begins: _ } = self;
        [("for".to_owned(), members.is_anybody().into())].into()
    }
}

/// A chat whose next piece of work begins.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Next {
    /// Its member's session.
    pub session: String,
    /// What it goes on with.
    pub action: Action,
    /// Whether it does so in no conversation that knows anything else: who wrote a change reviews it apart from the work.
    pub apart: bool,
}

impl Next {
    /// Whether a message starts the chat of `session` again once its process ended.
    pub fn starts(session: &str) -> bool {
        session.starts_with(OF_THE_APP)
    }
}

/// What is told of chats, and the end of their processes.
pub trait Chats: Send + 'static {
    /// The chats whose next piece begins.
    fn next(&self) -> Result<Vec<Next>, Refusal>;

    /// What keeps the chat of `session` as it is now, such as a turn that runs; none where nothing does.
    fn keeps(&self, session: &str) -> Result<Option<String>, Refusal>;

    /// Whether a process of the chat runs.
    fn runs(&self, session: &str) -> Result<bool, Refusal>;

    /// Ends the processes of the chat; refused where one still runs afterwards.
    fn end(&self, session: &str) -> Result<(), Refusal>;
}

/// An exchange under way. It stands from before the first move until the message that starts the chat is out.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Move {
    /// When it began.
    at: At,
    /// The name of the chat's conversation.
    conversation: String,
    /// The transcript of that name. While none lies there nothing else tells in which folder it belongs.
    file: PathBuf,
    /// The action that keeps the conversation which the chat ran; none where that was given none.
    kept_by: Option<Action>,
    /// The action that the chat goes on with.
    action: Action,
    /// Whether it goes on in no conversation that knows anything else.
    #[serde(default, skip_serializing_if = "Not::not")]
    apart: bool,
}

impl Move {
    /// Whether the chat can go on in the content that `first` keeps.
    fn fits(&self, roster: &Roster, first: &Action) -> bool {
        let (known, begun) = roster.content(first);
        !self.apart || (begun && known == slice::from_ref(&self.action))
    }
}

/// What the duty told.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Told {
    /// The exchanges whose chats were started, by session, each by the moment it began.
    started: BTreeMap<String, At>,
    /// Why an exchange does not go on, by session.
    stuck: BTreeMap<String, String>,
}

/// The duty that exchanges the conversations of chats.
pub struct Exchange<C> {
    /// The staff log and the tasks.
    pub store: Arc<Store>,
    /// The home with the transcripts.
    pub home: Home,
    /// The store's id, which names the folder of the conversations that no chat holds.
    pub id: StoreId,
    /// The settings.
    pub build: Build,
    /// The chats.
    pub chats: C,
    /// The folders in the home's cache that hold a file or a folder for each conversation, by its name: what the hooks know of
    /// it. That moves with the conversation, or the next one would pass for having read what this one did.
    pub noted: Vec<&'static str>,
    /// Rings when a chat's next piece begins.
    pub rung: BellNews,
    /// Whether the last pass left a chat that something keeps as it is.
    pub waits: bool,
}

/// A file or folder that a conversation lies in.
trait Moves {
    /// Moves it to `to`, which must not exist.
    fn move_to(&self, to: &Path) -> Result<(), Refusal>;
    /// Moves what lies here to a name of its own beside it, by the moment `now`; nothing where nothing does.
    fn step_aside(&self, now: Timestamp) -> Result<(), Refusal>;
}

impl Moves for Path {
    fn move_to(&self, to: &Path) -> Result<(), Refusal> {
        let moved = || -> io::Result<()> {
            if let Some(folder) = to.parent() {
                fs::create_dir_all(folder)?;
            }
            Ok(renameat_with(CWD, self, CWD, to, RenameFlags::NOREPLACE)?)
        };
        moved().map_err(|error| {
            Refusal::new(format!(
                "{} was not moved to {}: {error}",
                self.display(),
                to.display()
            ))
        })
    }

    fn step_aside(&self, now: Timestamp) -> Result<(), Refusal> {
        match self.exists() {
            true => {
                let names = (now.as_millisecond()..)
                    .map(|at| self.with_extension(format!("{at}.jsonl")));
                let mut free = names.filter(|name| !name.exists());
                free.next().map_or(Ok(()), |name| self.move_to(&name))
            }
            false => Ok(()),
        }
    }
}

impl Conversations {
    fn move_of(&self, session: &str) -> PathBuf {
        self.stored.join(MOVES).join(format!("{session}.json"))
    }

    /// The exchanges under way, by session.
    fn moves(&self) -> Result<BTreeMap<String, Move>, Refusal> {
        let folder = self.stored.join(MOVES);
        let unread = |path: &Path, why: &dyn std::fmt::Display| {
            Refusal::new(format!("{} does not read: {why}", path.display()))
        };
        let entries = match fs::read_dir(&folder) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Ok(BTreeMap::new());
            }
            entries => entries.map_err(|error| unread(&folder, &error))?,
        };
        let mut moves = BTreeMap::new();
        for entry in entries {
            let path = entry.map_err(|error| unread(&folder, &error))?.path();
            if path.extension() != Some(OsStr::new("json")) {
                continue;
            }
            let Some(session) = path.file_stem().and_then(OsStr::to_str) else {
                continue;
            };
            let text = fs::read(&path).map_err(|error| unread(&path, &error))?;
            let one =
                serde_json::from_slice(&text).map_err(|error| unread(&path, &error))?;
            moves.insert(session.to_owned(), one);
        }
        Ok(moves)
    }

    /// Forgets the exchange of the chat of `session`.
    fn end_move(&self, session: &str) -> Result<(), Refusal> {
        let path = self.move_of(session);
        fs::remove_file(&path)
            .map_err(|error| Refusal::new(format!("{} stays: {error}", path.display())))
    }

    fn write_move(&self, session: &str, one: &Move) -> Result<(), Refusal> {
        let path = self.move_of(session);
        let written = || -> io::Result<()> {
            fs::create_dir_all(self.stored.join(MOVES))?;
            path.replace_with(&serde_json::to_vec(one)?)
        };
        written().map_err(|error| {
            Refusal::new(format!("{} was not written: {error}", path.display()))
        })
    }

    /// Where the conversation goes that lies in the chat of `session`.
    fn place_of(&self, session: &str, one: &Move) -> PathBuf {
        match &one.kept_by {
            Some(action) => self.stored(action),
            None => {
                let began = Timestamp::from(one.at).as_millisecond();
                let folder = self.stored.join(UNNAMED).join(session);
                folder.join(format!("{began}.jsonl"))
            }
        }
    }

    /// Whether the cache holds the long conversation in `transcript` no more, so that a new one costs less.
    fn is_past(&self, transcript: &Transcript, now: Timestamp) -> bool {
        let known = self.rest.zip(self.last_call_in(transcript));
        known.is_some_and(|(rule, last)| {
            let gone = matches!(rule.cache(last), Cache::Until(end) if Timestamp::from(end) <= now);
            gone && last.tokens > rule.over
        })
    }

    /// Has the conversation that `one` goes on in lie in the store, where one is there, and says what it knows with the action
    /// of `one`, first what it is kept by, and whether the daemon began it.
    fn ready(
        &self,
        roster: &Roster,
        one: &Move,
        now: Timestamp,
    ) -> Result<(Vec<Action>, bool), Refusal> {
        let action = &one.action;
        // An action may stand in several: the one that was laid there last goes on.
        let kept = roster
            .kept_by(action)
            .filter(|first| one.fits(roster, first))
            .map(|first| (first, self.stored(first)));
        let kept = kept.filter(|(_, stored)| stored.is_file());
        let last = |(_, stored): &(&Action, PathBuf)| {
            fs::metadata(stored).and_then(|file| file.modified()).ok()
        };
        let (mut kept_by, mut stored) = kept
            .max_by_key(last)
            .unwrap_or_else(|| (action, self.stored(action)));
        if !stored.is_file() {
            // A chat that began an empty one left it under its former name.
            let left = roster.holding(action).into_iter().find(|one| !one.runs);
            if let Some(left) = left
                && let Some(first) =
                    roster.known_to(left.session, left.conversation).first()
                && one.fits(roster, first)
                && let Ok(id) = left.conversation.parse()
                && let Some(transcript) =
                    Transcript::of_session(&self.home.claude_projects(), &id)
                        .map_err(Refusal::of)?
            {
                (kept_by, stored) = (first, self.stored(first));
                transcript.path().move_to(&stored)?;
            }
        }
        if stored.is_file()
            && (!one.fits(roster, kept_by)
                || self.is_past(&Transcript::at(stored.clone()), now))
        {
            stored.step_aside(now)?;
        }
        if !stored.is_file() {
            return Ok((vec![action.clone()], true));
        }
        let (known, begun) = roster.content(kept_by);
        let mut known = known.to_vec();
        for one in [kept_by, action] {
            if !known.contains(one) {
                known.push(one.clone());
            }
        }
        Ok((known, begun))
    }

    /// Lays the conversation that `kept_by` keeps under the chat's name, else a new one that begins as `begins` says.
    fn lay(
        &self,
        session: &str,
        one: &Move,
        kept_by: &Action,
        begins: impl FnOnce() -> Result<String, Refusal>,
    ) -> Result<(), Refusal> {
        let stored = self.stored(kept_by);
        if stored.is_file() {
            return stored.move_to(&one.file);
        }
        // Whole before it lies where a chat reads it.
        let new = self.stored.join(MOVES).join(format!("{session}.jsonl"));
        let text = begins()?;
        new.replace_with(text.as_bytes()).map_err(|error| {
            Refusal::new(format!("{} was not written: {error}", new.display()))
        })?;
        new.move_to(&one.file)
    }
}

/// One way or the other between a chat and the store.
#[derive(Clone, Copy, Debug)]
enum Way {
    Away,
    Back,
}

impl<C: Chats> Exchange<C> {
    /// Moves what the hooks know of the conversation in the chat of `one` beside the one in the store at `stored`, or back. It
    /// goes before the conversation, so after a stop in between too little is known of one, never what another one read.
    fn notes(&self, one: &Move, stored: &Path, way: Way) -> Result<(), Refusal> {
        for folder in &self.noted {
            let here = self.home.cache(folder).join(&one.conversation);
            let there = stored.with_extension(folder.replace('/', "-"));
            let (from, to) = match way {
                Way::Away => (here, there),
                Way::Back => (there, here),
            };
            let moved = || -> io::Result<()> {
                if !from.exists() {
                    return Ok(());
                }
                match fs::symlink_metadata(&to) {
                    Ok(old) if old.is_dir() => fs::remove_dir_all(&to)?,
                    Ok(_) => fs::remove_file(&to)?,
                    Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                    Err(error) => return Err(error),
                }
                if let Some(parent) = to.parent() {
                    fs::create_dir_all(parent)?;
                }
                fs::rename(&from, &to)
            };
            moved().map_err(|error| {
                Refusal::new(format!(
                    "{} was not moved to {}: {error}",
                    from.display(),
                    to.display()
                ))
            })?;
        }
        Ok(())
    }

    /// Begins the exchange of the chat of `next`; none where its conversation knows the action already, or where it said nothing
    /// yet.
    fn begin(
        &self,
        conversations: &Conversations,
        roster: &Roster,
        next: &Next,
        now: Timestamp,
    ) -> Result<Option<Move>, Refusal> {
        let session = &next.session;
        let Some(running) = roster.running.get(session) else {
            return Ok(None);
        };
        let conversation = &running.conversation;
        let id = conversation.parse().map_err(Refusal::of)?;
        let found = Transcript::of_session(&self.home.claude_projects(), &id);
        let Some(transcript) = found.map_err(Refusal::of)? else {
            return Ok(None);
        };
        let one = Move {
            at: now.into(),
            conversation: conversation.clone(),
            file: transcript.path().to_owned(),
            kept_by: roster.known_to(session, conversation).first().cloned(),
            action: next.action.clone(),
            apart: next.apart,
        };
        conversations.write_move(session, &one)?;
        Ok(Some(one))
    }

    /// Ends the processes of the chat of `session`; false where something keeps it as it is.
    fn ends(&self, session: &str) -> Result<bool, Refusal> {
        if let Some(why) = self.chats.keeps(session)? {
            tracing::debug!(session, why, "a chat keeps its conversation for now");
            return Ok(false);
        }
        self.chats.end(session)?;
        Ok(true)
    }

    /// Puts the conversation that the chat of `session` ran into the store, and says what the one that comes in its place knows
    /// and whether the daemon began that. None where something keeps the chat as it is.
    fn put_away(
        &self,
        conversations: &Conversations,
        roster: &Roster,
        (session, one): (&str, &Move),
        now: Timestamp,
    ) -> Result<Option<(Vec<Action>, bool)>, Refusal> {
        let known = roster.known_to(session, &one.conversation);
        if let Some(kept_by) = known.first()
            && known.contains(&one.action)
            && one.fits(roster, kept_by)
        {
            // It goes on in the chat, and what lies in the store under its action is older.
            conversations.stored(kept_by).step_aside(now)?;
            return Ok(Some((known.to_vec(), roster.content(kept_by).1)));
        }
        if one.file.exists() {
            // Read while the chat still has its conversation: what is wrong there leaves it as it is.
            self.begins(one, now)?;
            if !self.ends(session)? {
                return Ok(None);
            }
            let stored = conversations.place_of(session, one);
            // One that lies there under the same action is older.
            stored.step_aside(now)?;
            self.notes(one, &stored, Way::Away)?;
            one.file.move_to(&stored)?;
        }
        conversations.ready(roster, one, now).map(Some)
    }

    /// Writes to the staff log that the chat of `session` has the conversation that knows `actions`.
    fn write_down(
        &self,
        session: &str,
        one: &Move,
        (actions, begun): (Vec<Action>, bool),
    ) -> Result<(), Refusal> {
        let began = Change::Began(Began {
            at: one.at,
            session: session.to_owned(),
            conversation: one.conversation.clone(),
            empty: true,
        });
        let holds = Change::Holds(Holds {
            at: one.at,
            session: session.to_owned(),
            conversation: one.conversation.clone(),
            actions,
            begun,
            given: vec![one.action.clone()],
        });
        let exchanged = [began, holds];
        self.store
            .write(|write| write.add_rows(&exchanged, "exchanged"))?;
        Ok(())
    }

    /// Takes the exchange from where it stands to its end. None where something keeps the chat as it is.
    fn go(
        &self,
        conversations: &Conversations,
        (session, one): (&str, &Move),
        now: Timestamp,
    ) -> Result<Option<Tell>, Refusal> {
        let roster = self.store.reading().roster()?;
        // Written down with the action: the conversation before it lies in the store, or it is the same one.
        let written = roster
            .running
            .get(session)
            .is_some_and(|running| running.since == one.at);
        let kept_by = if written {
            let known = roster.known_to(session, &one.conversation);
            known.first().cloned()
        } else {
            let put = self.put_away(conversations, &roster, (session, one), now)?;
            let Some((actions, begun)) = put else {
                return Ok(None);
            };
            let kept_by = actions.first().cloned();
            self.write_down(session, one, (actions, begun))?;
            kept_by
        };
        let kept_by = kept_by.as_ref().unwrap_or(&one.action);
        if !one.file.exists() {
            // One that came up while no conversation lay in the chat.
            if self.chats.runs(session)? && !self.ends(session)? {
                return Ok(None);
            }
            let stored = conversations.stored(kept_by);
            // What lies beside one that stepped aside is not of the new one.
            if stored.is_file() {
                self.notes(one, &stored, Way::Back)?;
            }
            conversations.lay(session, one, kept_by, || self.begins(one, now))?;
        } else if conversations.stored(kept_by).is_file() {
            return Err(Refusal::new(format!(
                "another conversation came up at {}, and the one of {kept_by} lies in the store still",
                one.file.display()
            )));
        }
        Ok(Some(self.wakes(&roster, session, one)))
    }

    /// The text of a new conversation.
    fn begins(&self, one: &Move, now: Timestamp) -> Result<String, Refusal> {
        let set = Exchanges::of(&self.build)
            .map_err(Refusal::of)?
            .ok_or_else(|| {
                Refusal::new(format!(
                    "{} is gone, which says how a new conversation begins",
                    Exchanges::FILE
                ))
            })?;
        let text = set.beginning(&self.build).map_err(Refusal::of)?;
        Ok(text
            .replace(CONVERSATION, &one.conversation)
            .replace("{at}", &format!("{now:.3}")))
    }

    /// The message that starts the chat of `session` again.
    fn wakes(&self, roster: &Roster, session: &str, one: &Move) -> Tell {
        let who = roster
            .by_session(session)
            .map(|member| format!("You are {}, {}. ", member.name, member.role));
        let action = &one.action;
        let next = match &action.act {
            Act::Work(row) => format!(
                "`co take {} {}` prints what it is, how far it is, what was decided of it and its steps",
                row.task, row.row
            ),
            Act::Review { change, .. } => {
                let kind = match change {
                    ChangeName::PullRequest(_) => "pr",
                    ChangeName::Number(_) => "change",
                };
                format!(
                    "`co {kind} take {change}` prints what you read of it and how your review is handed in"
                )
            }
            _ => format!("`co action {action}` prints where it stands"),
        };
        let text = format!(
            "{}This chat goes on with {action} now. What stands above is all that was said of it in this conversation: it may \
             be nothing, or by another member before you. {next}; `co next` names what waits on you.",
            who.unwrap_or_default()
        );
        Tell::act(session, text, Wake::Now)
    }
}

impl<C: Chats> Duty for Exchange<C> {
    const NAME: &'static str = "exchange";
    const EVERY: Duration = Duration::from_secs(10 * 60);

    type Told = Told;
    type Error = Refusal;

    fn next(&self, now: Timestamp) -> Option<Timestamp> {
        self.waits.then(|| now + AGAIN)
    }

    fn news(&self) -> io::Result<Option<Box<dyn News>>> {
        Ok(self.rung.taken())
    }

    fn pass(&mut self, told: &mut Told, now: Timestamp) -> Result<Vec<Tell>, Refusal> {
        self.waits = false;
        let conversations =
            Conversations::of(&self.home, &self.id, &self.build).map_err(Refusal::of)?;
        let mut moves = conversations.moves()?;
        for (session, at) in &told.started {
            if moves.get(session).is_some_and(|one| one.at == *at) {
                conversations.end_move(session)?;
                moves.remove(session);
            }
        }
        told.started.clear();
        let roster = self.store.reading().roster()?;
        // A person cleared the chat while something kept it: it runs another conversation now, and nothing was moved yet.
        let left: Vec<String> = moves
            .iter()
            .filter(|(session, one)| {
                let running = roster.running.get(*session);
                one.file.exists()
                    && running.is_some_and(|now| now.conversation != one.conversation)
            })
            .map(|(session, _)| session.clone())
            .collect();
        for session in left {
            conversations.end_move(&session)?;
            moves.remove(&session);
        }
        // An exchange under way goes to its end, also once nobody's chats are exchanged any more.
        if let Some(set) = Exchanges::of(&self.build).map_err(Refusal::of)?
            && set.members.is_anybody()
        {
            for next in self.chats.next()? {
                let member = roster.by_session(&next.session);
                let served = member
                    .is_some_and(|member| set.members.serves(&member.name, &member.role));
                if !served || moves.contains_key(&next.session) {
                    continue;
                }
                if let Some(one) = self.begin(&conversations, &roster, &next, now)? {
                    moves.insert(next.session, one);
                }
            }
        }
        let mut tells = Vec::new();
        for (session, one) in &moves {
            match self.go(&conversations, (session, one), now) {
                Ok(Some(tell)) => {
                    tells.push(tell);
                    told.started.insert(session.clone(), one.at);
                    told.stuck.remove(session);
                }
                Ok(None) => self.waits = true,
                Err(why) => {
                    self.waits = true;
                    let why = why.to_string();
                    tracing::warn!(
                        session,
                        why,
                        "the exchange of a chat's conversation does not go on"
                    );
                    if told.stuck.get(session) != Some(&why) {
                        let text = format!(
                            "The chat {session} does not come to the conversation of {}: {why}. Both conversations are kept, \
                             and it is tried again each minute.",
                            one.action
                        );
                        tells.push(Tell::act(TEAM_LEAD, text, Wake::Now));
                        told.stuck.insert(session.clone(), why);
                    }
                }
            }
        }
        // The files of those that were started go at the next pass, which knows that the messages are out.
        self.waits |= !told.started.is_empty();
        Ok(tells)
    }
}
