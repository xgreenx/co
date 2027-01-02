//! A chat goes on with its next piece, a row or a review, in the conversation of that piece: its process ends, the conversation that it
//! ran goes to the store of conversations, the one of the piece takes its place under the same name, and a message starts
//! the chat again. Each file is moved, never copied, and never over another one.

use std::{
    cmp::Reverse,
    collections::{
        BTreeMap,
        BTreeSet,
    },
    ffi::OsStr,
    fmt,
    fs,
    io,
    ops::Not,
    os::unix::fs::MetadataExt as _,
    path::{
        Path,
        PathBuf,
    },
    slice,
    sync::Arc,
    time::{
        Duration,
        Instant,
    },
};

use co_core::{
    At,
    Build,
    ChangeName,
    CodeAt,
    CompanyRoles,
    Home,
    HookRoom,
    MANAGER,
    NamesChange as _,
    Refusal,
    Replace as _,
    Sha,
    TEAM_LEAD,
    daemon::StoreId,
};
use co_messages::{
    envelope::Received,
    messages::record::{
        EXCHANGE,
        MessageId,
        Wake,
    },
    msg::shown::{
        Shown,
        TooLongFor,
    },
};
use co_session::{
    session::SessionId,
    shown::{
        LineOf,
        ShownCall,
    },
    transcript::Transcript,
};
use co_store::{
    action::{
        Act,
        Action,
        Endings,
        UNNAMED,
    },
    assignments::Room,
    exchanges::Exchanges,
    fresh_reviews::Cache,
    roster::{
        Began,
        Change,
        Holding,
        Holds,
        Laid,
        Roster,
    },
    store::{
        ReadStore,
        Store,
    },
    task::{
        LoadError,
        Tasks as _,
    },
    worked_on::WorkedOn,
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
    de::DeserializeOwned,
};

use super::{
    Conversations,
    lending::Loan,
};
use crate::{
    cacheends::{
        Asked,
        Pause,
    },
    duty::{
        Duty,
        News,
        Tell,
        To,
        news::BellNews,
    },
};

/// The folder beside the conversations of a file for each chat whose exchange is under way, by its session.
pub(crate) const MOVES: &str = ".moves";
/// How soon a chat is looked at again that something keeps as it is whose end nobody tells.
const AGAIN: Duration = Duration::from_secs(60);
/// The room that the message which starts a chat keeps for its own words, among those that its last conversation read: a hook
/// carries it whole, each line of it quoted once more.
const OWN_WORDS: usize = 3_000;

/// A chat whose next piece of work begins.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Next {
    /// Its member's session.
    pub session: String,
    /// What it goes on with.
    pub action: Action,
    /// Which conversation it does so in.
    pub room: Room,
    /// The messages it read since it took that: no other conversation knows them.
    pub read: Vec<MessageId>,
}

/// What keeps a chat as it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kept {
    /// A turn, whose end rings.
    Turn,
    /// A command in its background, which may run for hours: its member alone can end it.
    Background,
    /// Anything else, in words: it passes, or a person ends it.
    Other(String),
}

impl fmt::Display for Kept {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Kept::Turn => "a turn runs in it",
            Kept::Background => "a command runs in its background",
            Kept::Other(why) => why,
        })
    }
}

/// What is told of chats, and the end of their processes.
pub trait Chats: Send + 'static {
    /// The chats whose next piece begins, where those of `going` are on their way to one, by session. `begins` tells of a session
    /// whether the exchange can begin with its chat now.
    fn next(
        &self,
        going: &BTreeMap<String, Action>,
        begins: &dyn Fn(&str) -> bool,
    ) -> Result<Vec<Next>, Refusal>;

    /// What keeps the chat of `session` as it is now, such as a turn that runs; none where nothing does. Where something does, the
    /// duty looks again as soon as a turn or a process of the chat ends, also one that ended since this looked.
    fn keeps(&self, session: &str) -> Result<Option<Kept>, Refusal>;

    /// Has the duty look again as soon as a turn or a process of the chat ends. What ended before this call rings nothing.
    fn awaits(&self, session: &str) -> Result<(), Refusal>;

    /// The conversation that the processes of the chat run; none where none runs, or they do not name one and the same.
    fn conversation(&self, session: &str) -> Result<Option<String>, Refusal>;

    /// The folder that the processes of the chat were started in; none where none runs, or they do not name one and the same.
    fn folder(&self, session: &str) -> Result<Option<String>, Refusal>;

    /// Whether a process of any chat names `conversation` as the one that it runs.
    fn is_live(&self, conversation: &str) -> Result<bool, Refusal>;

    /// The sessions of those of `roster` with no piece that they can go on with now.
    fn free(&self, roster: &Roster) -> Result<BTreeSet<String>, Refusal>;

    /// The messages that the chat read since `at`, but for what this duty told it.
    fn read_since(&self, session: &str, at: At) -> Result<Vec<MessageId>, Refusal>;

    /// The messages `ids` as a session receives them.
    fn messages(&self, ids: &[MessageId]) -> Result<Vec<Received>, Refusal>;

    /// Whether a process of the chat runs.
    fn runs(&self, session: &str) -> Result<bool, Refusal>;

    /// Ends the processes of the chat; refused where one still runs afterwards.
    fn end(&self, session: &str) -> Result<(), Refusal>;
}

/// A chat that came to the conversation of an action.
#[derive(Clone, Copy, Debug)]
pub struct Came<'c> {
    /// Its member's session.
    pub session: &'c str,
    /// The name of its conversation.
    pub conversation: &'c str,
    /// Its folder.
    pub folder: &'c str,
    /// The action.
    pub action: &'c Action,
}

/// Opens an action in the chat that came to its conversation, as its member would by a command.
pub trait Opens: Send + 'static {
    /// What opens the action of `came`.
    fn opens(&self, came: Came<'_>) -> Result<Opened, Refusal>;

    /// Writes down that the conversation of `came` holds the calls that `laid` tells of. Where they are not laid nobody calls it,
    /// and the member's own command prints all; behind a stop it is called again for the same ones.
    fn lands(&self, came: Came<'_>, laid: &LaidCalls) -> Result<(), Refusal>;
}

/// What is written down of the calls that open an action, once a chat holds them.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Marks {
    /// The mark of each part of a review.
    pub parts: Vec<String>,
    /// The rules whose texts the calls print, by name.
    pub rules: Vec<String>,
    /// The look at the change, in the form of who opened it.
    pub look: Option<String>,
    /// When the conversation began, for a chat that came there for a review that it took before.
    pub arrived: Option<At>,
    /// The commit of the pull request whose review they print; none where `co code` can't read it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub head: Option<Sha>,
    /// What prints the code of the files that a row names; none where it names none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
}

/// Calls that a transcript holds.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LaidCalls {
    /// What is written down of them.
    pub marks: Marks,
    /// How many bytes the transcript has with them.
    pub length: u64,
    /// Their commands.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub commands: Vec<String>,
    /// The commands that its member has still to run.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub left: Vec<String>,
    /// That the review does not fit into the conversation; none where it does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crowded: Option<Crowded>,
}

/// A review and the conversation that it is laid into, of which Claude Code shortens a part before the verdict.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Crowded {
    /// How long the review is.
    pub laid: Laying,
    /// The tokens that the conversation held before it, by its last call; none for one without a call, which begins with the
    /// texts of its role alone.
    pub held: Option<u64>,
    /// The tokens at which Claude Code shortens it.
    pub most: u64,
    /// What the review has of each kind, such as the callers, in hundredths of it, the largest first.
    pub kinds: Vec<(String, usize)>,
}

/// How long a review is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Laying {
    /// In tokens, as the API counted them.
    Tokens(u64),
    /// In characters, where nobody counted it.
    Characters(usize),
}

impl fmt::Display for Crowded {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Crowded {
            laid,
            held,
            most,
            kinds,
        } = self;
        let before = held.unwrap_or_default();
        let beside = match held {
            Some(held) => format!(", beside {held} tokens that stood in the chat before"),
            None => ", beside what each chat begins with".to_owned(),
        };
        match laid {
            Laying::Tokens(tokens) => {
                write!(f, "The review takes {tokens} tokens{beside}. ")?;
                let why = match (tokens >= most, tokens.saturating_add(before) >= *most) {
                    (true, _) => "It is too large by itself",
                    (false, true) => {
                        "It would fit alone, and the chat is full of earlier text"
                    }
                    (false, false) => "Together they leave almost no room",
                };
                write!(
                    f,
                    "{why}: Claude Code shortens a chat before it holds {most}."
                )?;
            }
            Laying::Characters(characters) => write!(
                f,
                "The review takes {characters} characters{beside}. How many tokens those are was not counted, so it may not fit: \
                 Claude Code shortens a chat before it holds {most} tokens."
            )?,
        }
        let kinds: Vec<String> = kinds
            .iter()
            .map(|(kind, part)| format!("{kind} ({part}%)"))
            .collect();
        match kinds.is_empty() {
            true => Ok(()),
            false => write!(f, " The most of it: {}.", kinds.join("; ")),
        }
    }
}

/// What opens an action in a chat.
#[derive(Default)]
pub struct Opened {
    /// The commands, each with what it printed; none where its member has to open it.
    pub calls: Vec<ShownCall>,
    /// The commands of what is not known here, which the chat has still to run.
    pub left: Vec<String>,
    /// What is written down once the conversation holds them.
    pub marks: Marks,
    /// The bytes that a review has of each kind, such as the callers.
    pub kinds: Vec<(String, usize)>,
    /// That a review does not fit into the conversation; none where it does.
    pub crowded: Option<Crowded>,
}

/// An exchange under way. It stands from before the end of the chat's process until the message that starts the chat is out.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Move {
    /// When it began.
    at: At,
    /// The name of the chat's conversation.
    conversation: String,
    /// The chat's folder, which a new conversation names: another member's one that came into the chat names another folder.
    folder: String,
    /// The transcript of that name. While none lies there nothing else tells in which folder it belongs.
    file: PathBuf,
    /// What the disk knows that transcript by, whichever name it has.
    inode: u64,
    /// The action that keeps the conversation which the chat ran; none where that was given none.
    kept_by: Option<Action>,
    /// What that conversation knows by the logs of the tasks, where it was given nothing: read once, since the store holds it by
    /// the first of these.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    worked: Vec<Action>,
    /// The action that the chat goes on with.
    action: Action,
    /// Which conversation it goes on in.
    #[serde(flatten)]
    room: Room,
    /// The messages that the conversation which the chat ran read last.
    read: Vec<MessageId>,
    /// The calls that open the action, from right before the transcript is written with them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    laid: Option<LaidCalls>,
    /// Whether the daemon reads now what opens the action, which takes some seconds: a chat that starts meanwhile goes without it.
    #[serde(default, skip_serializing_if = "Not::not")]
    opens: bool,
}

impl Move {
    /// Whether the chat can go on in a conversation that has all this `known`, which the daemon `begun`.
    fn fits(&self, (known, begun): (&[Action], bool)) -> bool {
        match self.room {
            Room::Any => true,
            Room::Apart => begun && known == slice::from_ref(&self.action),
            // Its member may have done something else in it since.
            Room::Own => Action::keeper(known) == Some(&self.action),
        }
    }

    /// What keeps the conversation of the chat of `session`, which has all this `known` of its own, where the chat goes on in
    /// that one.
    fn stays<'k>(
        &self,
        roster: &Roster,
        session: &str,
        known: &'k [Action],
    ) -> Option<&'k Action> {
        let keeper = Action::keeper(known).filter(|_| known.contains(&self.action))?;
        let told = roster.told_of(session, &self.conversation);
        self.fits(told).then_some(keeper)
    }

    /// Whether the daemon opens it, for which it reads what may take long.
    fn is_opened(&self) -> bool {
        matches!(self.action.act, Act::Review { .. } | Act::Work(_))
    }

    /// Whether it goes on in a review, which is laid also in a conversation that the chat stays in.
    fn is_review(&self) -> bool {
        matches!(self.action.act, Act::Review { .. })
    }

    /// Whether the conversation that the chat ran lies there still, and no other one that came up there.
    fn lies(&self) -> bool {
        fs::metadata(&self.file).is_ok_and(|file| file.ino() == self.inode)
    }

    /// Refuses a file that came up under the chat's name while no conversation lay there.
    fn is_clear(&self) -> Result<(), Refusal> {
        match self.file.exists() {
            true => Err(Refusal::new(format!(
                "another conversation came up at {}",
                self.file.display()
            ))),
            false => Ok(()),
        }
    }

    /// Whether the staff log has it: the conversation before it lies in the store then, or it goes on itself, and nothing was
    /// laid in the chat.
    fn is_written(&self, session: &str, roster: &Roster) -> bool {
        let goes_on = roster.running.get(session).is_some_and(|running| {
            running.since == self.at && running.conversation == self.conversation
        });
        let known = roster.known_to(session, &self.conversation);
        roster.laid.get(session) == Some(&self.at)
            || (goes_on && known.contains(&self.action))
    }
}

/// What the duty told.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Told {
    /// The exchanges whose chats were started, by session, each by the moment it began.
    started: BTreeMap<String, At>,
    /// What the lead was told of an exchange that does not go on, by session.
    pub(crate) stuck: BTreeMap<String, String>,
    /// The chats that were asked for the summary of a lent conversation, by session, each by the moment it was lent.
    #[serde(default)]
    pub(crate) lent: BTreeMap<String, At>,
    /// The chats that have their own conversation back and were told what they read meanwhile, each by the moment of its loan.
    #[serde(default)]
    pub(crate) back: BTreeMap<String, At>,
    /// The stored conversations that were asked, by the actions that keep them.
    #[serde(default)]
    pub(crate) asked: BTreeMap<Action, Asked>,
    /// When old stored conversations were looked for last.
    #[serde(default)]
    pub(crate) looked: Option<Timestamp>,
    /// The question that the member of each kept chat heard of, by session.
    #[serde(default)]
    offered: BTreeMap<String, Action>,
}

impl Told {
    /// What the member of `session` hears of the question at `action`, to which its chat does not go while a command runs in its
    /// background; none where something else keeps the chat, or where it heard so already.
    fn offers(&mut self, session: &str, action: &Action, keeps: &Kept) -> Option<Tell> {
        if *keeps != Kept::Background
            || !matches!(action.act, Act::Research(_))
            || self.offered.get(session) == Some(action)
        {
            return None;
        }
        self.offered.insert(session.to_owned(), action.clone());
        let text = format!(
            "A question waits at {action}, and nobody works on it. This chat goes there by itself once nothing runs in its \
             background. Where what runs there has to go on, `co take {action}` takes the question on in this conversation."
        );
        let to = To::called(session, action.clone());
        Some(Tell::notice(to, text, Wake::Now))
    }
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
    /// What opens an action in the chat that comes to it.
    pub opens: Box<dyn Opens>,
    /// The folders in the home's cache that hold a file or a folder for each conversation, by its name: what the hooks know of
    /// it. That moves with the conversation, or the next one would pass for having read what this one did.
    pub noted: Vec<&'static str>,
    /// Rings when a chat's next piece begins.
    pub rung: BellNews,
    /// Whether the last pass left a chat that something keeps as it is.
    pub waits: bool,
    /// When it looks again, as the last pass saw it: the cache of a stored conversation is about to end, or a chat waits for its
    /// turn.
    pub looks_at: Option<Timestamp>,
}

/// The conversation that a chat runs.
pub(crate) struct Ran {
    /// Its name.
    pub(crate) conversation: String,
    /// The chat's folder.
    pub(crate) folder: String,
    /// Its transcript.
    pub(crate) file: PathBuf,
    /// What the disk knows that by.
    pub(crate) inode: u64,
}

/// The conversation that a chat goes on in with an action.
struct Found {
    /// The action that it is kept by in the store, and what else it knows after that.
    knows: Vec<Action>,
    /// Whether the daemon began it.
    begun: bool,
    /// When it began empty; none for a new one, and where the log does not tell it.
    began: Option<At>,
    /// Where it lies; a new one begins where none lies, or one that the cache holds no more.
    lies: Option<PathBuf>,
    /// The one in the store that a new one begins in the place of.
    past: Option<PathBuf>,
}

/// What the staff log has to say of a chat's conversation.
struct Written {
    /// What it knows.
    knows: Vec<Action>,
    /// Whether the daemon began it.
    begun: bool,
    /// Whether it is another one than the chat ran: only then does a person's stop from before end.
    laid: bool,
    /// Whether that one begins empty.
    anew: bool,
    /// When it began, where it is a stored one; none where the log does not tell it.
    began: Option<At>,
    /// What the one that the chat ran knows and whether the daemon began it, where the log says something else of what the store
    /// has by the same action.
    left: Option<(Vec<Action>, bool)>,
}

/// A file or folder that belongs to a conversation.
pub(crate) trait Moves {
    /// Moves it to `to`, which must not exist.
    fn move_to(&self, to: &Path) -> Result<(), Refusal>;
    /// Moves it to `to` in the place of what lies there; nothing where nothing lies here.
    fn replaces(&self, to: &Path) -> Result<(), Refusal>;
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

    fn replaces(&self, to: &Path) -> Result<(), Refusal> {
        let moved = || -> io::Result<()> {
            if !self.exists() {
                return Ok(());
            }
            match fs::symlink_metadata(to) {
                Ok(old) if old.is_dir() => fs::remove_dir_all(to)?,
                Ok(_) => fs::remove_file(to)?,
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error),
            }
            if let Some(parent) = to.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::rename(self, to)
        };
        moved().map_err(|error| {
            Refusal::new(format!(
                "{} was not moved to {}: {error}",
                self.display(),
                to.display()
            ))
        })
    }
}

impl Conversations {
    /// Whether `path` lies in the store.
    fn keeps(&self, path: &Path) -> bool {
        path.starts_with(&self.stored)
    }

    /// What is under way by the files of `folder`, beside the conversations, by session.
    pub(crate) fn under_way<T: DeserializeOwned>(
        &self,
        folder: &str,
    ) -> Result<BTreeMap<String, T>, Refusal> {
        let folder = self.stored.join(folder);
        let unread = |path: &Path, why: &dyn fmt::Display| {
            Refusal::new(format!("{} does not read: {why}", path.display()))
        };
        let entries = match fs::read_dir(&folder) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Ok(BTreeMap::new());
            }
            entries => entries.map_err(|error| unread(&folder, &error))?,
        };
        let mut all = BTreeMap::new();
        for entry in entries {
            let path = entry.map_err(|error| unread(&folder, &error))?.path();
            if path.extension() != Some(OsStr::new("json")) {
                continue;
            }
            let Some(session) = path.file_stem().and_then(OsStr::to_str) else {
                continue;
            };
            let text = match fs::read(&path) {
                // It ended since the folder was listed.
                Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                text => text.map_err(|error| unread(&path, &error))?,
            };
            let one =
                serde_json::from_slice(&text).map_err(|error| unread(&path, &error))?;
            all.insert(session.to_owned(), one);
        }
        Ok(all)
    }

    fn file_of(&self, folder: &str, session: &str) -> PathBuf {
        self.stored.join(folder).join(format!("{session}.json"))
    }

    /// Forgets what `folder` has under way for the chat of `session`; nothing where it has none.
    pub(crate) fn end_under_way(
        &self,
        folder: &str,
        session: &str,
    ) -> Result<(), Refusal> {
        let path = self.file_of(folder, session);
        match fs::remove_file(&path) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => {
                Err(Refusal::new(format!("{} stays: {error}", path.display())))
            }
            _ => Ok(()),
        }
    }

    pub(crate) fn write_under_way(
        &self,
        folder: &str,
        session: &str,
        one: &impl Serialize,
    ) -> Result<(), Refusal> {
        let path = self.file_of(folder, session);
        let written = || -> io::Result<()> {
            fs::create_dir_all(self.stored.join(folder))?;
            path.replace_with(&serde_json::to_vec(one)?)
        };
        written().map_err(|error| {
            Refusal::new(format!("{} was not written: {error}", path.display()))
        })
    }

    /// The actions that chats are on their way to; one that arrived a moment ago may stand here still.
    pub fn going(&self) -> Result<BTreeSet<Action>, Refusal> {
        let moves: BTreeMap<String, Move> = self.under_way(MOVES)?;
        Ok(moves.into_values().map(|one| one.action).collect())
    }

    /// Whether a chat leaves the conversation of `action` or goes to it, or that of `session` goes to any.
    pub(crate) fn is_moving(
        &self,
        action: &Action,
        session: Option<&str>,
    ) -> Result<bool, Refusal> {
        let moves: BTreeMap<String, Move> = self.under_way(MOVES)?;
        Ok(moves.iter().any(|(chat, one)| {
            session == Some(chat)
                || one.action == *action
                || one.kept_by.as_ref() == Some(action)
        }))
    }

    /// Whether the exchange of the chat of `session` began, and the staff log of `roster` does not have it yet, no conversation
    /// lies in the chat or its action is being opened there: the log has the next one before that is laid. Where the chat itself asks, it does not end: the process
    /// that it ends came up again with the conversation that it was to leave.
    pub fn is_under_way(&self, roster: &Roster, session: &str) -> Result<bool, Refusal> {
        let moves: BTreeMap<String, Move> = self.under_way(MOVES)?;
        let one = moves.get(session);
        Ok(one.is_some_and(|one| {
            one.opens || !one.is_written(session, roster) || !one.file.exists()
        }))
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
            gone && !last.is_compacted && last.tokens > rule.over
        })
    }

    /// Whether whoever goes on with `known` reads how far each is, though not in `transcript`: a summary stands of all that was
    /// done for it there, or it is over, or no task keeps one.
    fn is_summed(
        &self,
        store: &ReadStore,
        known: &[Action],
        transcript: &Transcript,
    ) -> Result<bool, Refusal> {
        let Some(last) = self.last_call_in(transcript) else {
            return Ok(true);
        };
        let mut endings = Endings::of(store);
        let mut actions = Vec::new();
        for action in known.iter().filter(|action| Pause::lasts(action)) {
            let is_kept = match action.task(store) {
                Err(LoadError::NoTask { .. }) => false,
                task => task.map_err(Refusal::of)?.is_some(),
            };
            if is_kept && !endings.is_over(action).map_err(Refusal::of)? {
                actions.push(action.clone());
            }
        }
        let pause = Pause {
            last: self.read(last),
            actions,
        };
        let unsummed = pause.unsummed((None, Duration::ZERO), store, |since| {
            transcript.begun_after(since)
        });
        Ok(unsummed.map_err(Refusal::of)?.is_empty())
    }

    /// The conversation that `one` goes on in: one in the store, else the one that a chat `left` under its former name, else a new
    /// one. The one of the chat goes to `away`, or lies there already where `is_away` says so.
    fn finds(
        &self,
        (roster, store): (&Roster, &ReadStore),
        (one, left): (&Move, Option<Holding<'_>>),
        (away, is_away): (&Path, bool),
        now: Timestamp,
    ) -> Result<Found, Refusal> {
        let action = &one.action;
        // An action may stand in several: the one that was begun for it goes on, else the one that was laid there last.
        let kept = roster
            .kept_by(action)
            .filter(|first| one.fits(roster.content(first)))
            .map(|first| (first, self.stored(first)))
            .filter(|(_, stored)| stored.is_file() && !(is_away && stored == away))
            .max_by_key(|(first, stored)| {
                let laid = fs::metadata(stored).and_then(|file| file.modified());
                (*first == action, laid.ok())
            });
        // By its own key, where it can stay under the one that it has no more. What keeps the chat's conversation is left to that
        // one.
        let under_own = |known: &[Action]| -> Vec<Action> {
            let taken = one.kept_by.as_ref();
            let others = known.iter().filter(|one| *one != action);
            let others = others.filter(|one| Some(*one) != taken);
            [action].into_iter().chain(others).cloned().collect()
        };
        let own = self.stored(action);
        let mut found = Found {
            knows: vec![action.clone()],
            begun: false,
            began: roster.began(action),
            lies: (own.is_file() && one.fits(roster.content(action)))
                .then(|| own.clone()),
            past: None,
        };
        if let Some((first, stored)) = kept {
            let (known, begun) = roster.content(first);
            found.begun = begun;
            found.began = roster.began(first);
            // The chat's own one takes that place.
            found.knows = match stored == away {
                true => under_own(known),
                false => known.to_vec(),
            };
            found.lies = Some(stored);
        } else if let Some(left) = left {
            let (known, begun) = roster.told_of(left.session, left.conversation);
            let id = left.conversation.parse().map_err(Refusal::of)?;
            let lies = Transcript::of_session(&self.home.claude_projects(), &id);
            let lies = lies.map_err(Refusal::of)?;
            // It lies in its place already where a stop came after that move.
            found.lies = found.lies.or(lies.map(|lies| lies.path().to_owned()));
            found.knows = under_own(known);
            found.begun = begun && found.knows == known;
            found.began = roster.conversation_began(left.conversation);
        }
        if let Some(lies) = &found.lies {
            let transcript = Transcript::at(lies.clone());
            // What stands in no summary is known there alone.
            if one.room != Room::Own
                && self.is_past(&transcript, now)
                && self.is_summed(store, &found.knows, &transcript)?
            {
                found.past = found.lies.take();
            }
        }
        if found.lies.is_none() {
            (found.knows, found.begun) = (vec![action.clone()], true);
            found.began = None;
        }
        Ok(found)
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
pub(crate) enum Way {
    Away,
    Back,
}

impl<C: Chats> Exchange<C> {
    /// The extension that each of the [noted](Exchange::noted) has beside a conversation in the store.
    pub(crate) fn beside_stored(&self) -> impl Iterator<Item = String> {
        self.noted.iter().map(|folder| folder.replace('/', "-"))
    }

    /// Moves what the hooks know of `conversation`, which lies in a chat, beside the one in the store at `stored`, or back. It
    /// goes before the conversation, so after a stop in between too little is known of one, never what another one read.
    pub(crate) fn notes(
        &self,
        conversation: &str,
        stored: &Path,
        way: Way,
    ) -> Result<(), Refusal> {
        for folder in &self.noted {
            let here = self.home.cache(folder).join(conversation);
            let there = stored.with_extension(folder.replace('/', "-"));
            let (from, to) = match way {
                Way::Away => (here, there),
                Way::Back => (there, here),
            };
            from.replaces(&to)?;
        }
        Ok(())
    }

    /// Moves the conversation at `from` to `to`, and what the hooks know of it before: that lies beside a stored one, and in the
    /// cache under the former name of one that a chat left.
    fn carry(&self, from: &Path, to: &Path) -> Result<(), Refusal> {
        let is_left = from.starts_with(self.home.claude_projects());
        let left = from.file_stem().filter(|_| is_left);
        for folder in &self.noted {
            let noted = folder.replace('/', "-");
            let here = match left {
                Some(name) => self.home.cache(folder).join(name),
                None => from.with_extension(&noted),
            };
            here.replaces(&to.with_extension(noted))?;
        }
        from.move_to(to)
    }

    /// Moves the conversation in the store at `stored` to a name of its own beside it, by the moment `now`; nothing where none
    /// lies there.
    pub(crate) fn step_aside(
        &self,
        stored: &Path,
        now: Timestamp,
    ) -> Result<(), Refusal> {
        match stored.exists() {
            true => self.carry(stored, &Self::beside(stored, now)?),
            false => Ok(()),
        }
    }

    /// A free name beside the conversation in the store at `stored`, by the moment `now`.
    fn beside(stored: &Path, now: Timestamp) -> Result<PathBuf, Refusal> {
        let mut names = (now.as_millisecond()..)
            .map(|at| stored.with_extension(format!("{at}.jsonl")));
        let free = names.find(|name| !name.exists());
        free.ok_or_else(|| {
            Refusal::new(format!("no name is free beside {}", stored.display()))
        })
    }

    /// Whether the chat of another member than that of `session` runs `conversation`, by the staff log.
    fn is_of_other(roster: &Roster, session: &str, conversation: &str) -> bool {
        roster.running.iter().any(|(other, running)| {
            *other != session
                && running.conversation == conversation
                && roster.by_session(other).is_some()
        })
    }

    /// What `conversation` in the chat of `session` knows, but for the rows that another member took since: theirs is the
    /// one that is kept for those.
    fn own(
        &self,
        roster: &Roster,
        session: &str,
        conversation: &str,
    ) -> Result<Vec<Action>, Refusal> {
        let known = roster.known_to(session, conversation).to_vec();
        self.but_for_others(session, known)
    }

    /// What of `known` is no row that another member than that of `session` took last.
    fn but_for_others(
        &self,
        session: &str,
        known: Vec<Action>,
    ) -> Result<Vec<Action>, Refusal> {
        let mut own = Vec::new();
        for action in known {
            let anothers = action.is_anothers(&**self.store.reading(), session);
            if !anothers.map_err(Refusal::of)? {
                own.push(action);
            }
        }
        Ok(own)
    }

    /// The work on the rows that the member of `session` did something for in `conversation`, but for a row that it leaves this
    /// one for, and for one that it only took before this began and whose own conversation `conversations` holds. The first keeps
    /// the conversation: one that no stored conversation knows, and of several the newest.
    fn worked_on(
        &self,
        conversations: &Conversations,
        roster: &Roster,
        session: &str,
        conversation: &str,
    ) -> Result<Vec<Action>, Refusal> {
        let running = roster.running.get(session);
        let running = running.filter(|running| running.conversation == conversation);
        let Some((running, member)) = running.zip(roster.by_session(session)) else {
            return Ok(Vec::new());
        };
        let store = self.store.reading();
        let tasks = store.tasks()?.tasks;
        let has_own = |action: &Action| {
            let mut lent = roster.lent.values();
            lent.any(|lent| lent.actions.contains(action))
                || roster
                    .kept_by(action)
                    .any(|keeper| conversations.stored(keeper).is_file())
        };
        let position = CompanyRoles::position_of(&member.role);
        let mut work: Vec<(Action, At)> = Vec::new();
        for (row, at) in WorkedOn::since(&tasks, session, running).rows {
            let task = tasks.iter().find(|task| task.id == row.task.as_str());
            let Some(task) = task else {
                continue;
            };
            // Also one that was taken with the row that the chat leaves for.
            if task.leaves_for(&*store.plan(&task.id)?, &row.row, running) {
                continue;
            }
            let action = Action::work(position, row);
            // What was done in this conversation is later than its beginning.
            if at > running.since || !has_own(&action) {
                work.push((action, at));
            }
        }
        work.sort_by_key(|(action, at)| (roster.is_stored(action), Reverse(*at)));
        self.but_for_others(
            session,
            work.into_iter().map(|(action, _)| action).collect(),
        )
    }

    /// The transcript of `conversation`; none where none lies in a chat.
    fn transcript(&self, conversation: &str) -> Result<Option<Transcript>, Refusal> {
        let id = conversation.parse().map_err(Refusal::of)?;
        Transcript::of_session(&self.home.claude_projects(), &id).map_err(Refusal::of)
    }

    /// The conversation that knows the action of `one` and that a chat left under its former name as it began an empty one, for
    /// the chat of `session`. A member writes down itself what a conversation knows and which one its chat runs, so none that
    /// another member's chat runs by the log, that any process does, or that lies in the folder of another chat.
    fn left<'r>(
        &self,
        roster: &'r Roster,
        (session, one): (&str, &Move),
    ) -> Result<Option<Holding<'r>>, Refusal> {
        for left in roster.holding(&one.action) {
            if !left.runs
                && !Self::is_of_other(roster, session, left.conversation)
                && !self.chats.is_live(left.conversation)?
                && one.fits(roster.told_of(left.session, left.conversation))
                && self.is_at_home(&left, (session, one))?
            {
                return Ok(Some(left));
            }
        }
        Ok(None)
    }

    /// Whether `left` lies in the project folder of the chat that ran it last, or in none any more: a stop came after its move.
    /// That of `session` is the one of `one`; that of another chat is told by its process alone.
    fn is_at_home(
        &self,
        left: &Holding<'_>,
        (session, one): (&str, &Move),
    ) -> Result<bool, Refusal> {
        // A member may write down any text.
        if left.conversation.parse::<SessionId>().is_err() {
            return Ok(false);
        }
        let Some(lies) = self.transcript(left.conversation)? else {
            return Ok(true);
        };
        if left.session == session {
            return Ok(lies.path().parent() == one.file.parent());
        }
        let Some(runs) = self.chats.conversation(left.session)? else {
            return Ok(false);
        };
        let own = self.transcript(&runs)?;
        Ok(own.is_some_and(|own| own.path().parent() == lies.path().parent()))
    }

    /// Whether the processes of the chat of `session` run `conversation`. Where it has none, no other chat's may, and the staff
    /// log alone tells: nothing writes into it any more.
    fn names(&self, session: &str, conversation: &str) -> Result<bool, Refusal> {
        match self.chats.runs(session)? {
            true => {
                Ok(self.chats.conversation(session)?.as_deref() == Some(conversation))
            }
            false => Ok(!self.chats.is_live(conversation)?),
        }
    }

    /// Whether the chat of `session` runs `conversation` and no other member's does: a member writes down itself which one its
    /// chat runs.
    fn is_own(
        &self,
        roster: &Roster,
        session: &str,
        conversation: &str,
    ) -> Result<bool, Refusal> {
        let is_own = self.names(session, conversation)?
            && !Self::is_of_other(roster, session, conversation);
        if !is_own {
            tracing::warn!(
                session,
                conversation,
                "a chat does not run the conversation that its member wrote down, or another member's does: it is not exchanged"
            );
        }
        Ok(is_own)
    }

    /// The folder that the chat of `session` runs in: as its processes say, or where it has none, as the daemon last wrote it
    /// down, else the one that its `transcript` names, which nobody changed then.
    fn folder(
        &self,
        roster: &Roster,
        session: &str,
        transcript: &Transcript,
    ) -> Result<Option<String>, Refusal> {
        if self.chats.runs(session)? {
            return self.chats.folder(session);
        }
        match roster.folders.get(session) {
            Some(folder) => Ok(Some(folder.clone())),
            None => transcript.folder().map_err(|error| {
                let path = transcript.path().display();
                Refusal::new(format!("{path} does not read: {error}"))
            }),
        }
    }

    /// The conversation that the chat of `session` runs, and where; none where it said nothing yet, or where the staff log and
    /// its processes differ on it.
    pub(crate) fn ran(
        &self,
        roster: &Roster,
        session: &str,
    ) -> Result<Option<Ran>, Refusal> {
        let Some(running) = roster.running.get(session) else {
            return Ok(None);
        };
        let conversation = &running.conversation;
        if !self.is_own(roster, session, conversation)? {
            return Ok(None);
        }
        let Some(transcript) = self.transcript(conversation)? else {
            return Ok(None);
        };
        let Some(folder) = self.folder(roster, session, &transcript)? else {
            tracing::warn!(
                session,
                "nothing says in which folder a chat runs: it is not exchanged"
            );
            return Ok(None);
        };
        let path = transcript.path();
        let inode = fs::metadata(path).map_err(|error| {
            Refusal::new(format!("{} does not read: {error}", path.display()))
        })?;
        Ok(Some(Ran {
            conversation: conversation.clone(),
            folder,
            file: path.to_owned(),
            inode: inode.ino(),
        }))
    }

    /// The exchange of the chat of `next`, of which nothing is done yet; none where [`Exchange::ran`] tells none.
    fn begin(
        &self,
        conversations: &Conversations,
        roster: &Roster,
        next: &Next,
        now: Timestamp,
    ) -> Result<Option<Move>, Refusal> {
        let session = &next.session;
        let Some(ran) = self.ran(roster, session)? else {
            return Ok(None);
        };
        let mut known = self.own(roster, session, &ran.conversation)?;
        let mut worked = Vec::new();
        if roster.known_to(session, &ran.conversation).is_empty() {
            worked = self.worked_on(conversations, roster, session, &ran.conversation)?;
            known.clone_from(&worked);
        }
        let mut one = Move {
            at: now.into(),
            conversation: ran.conversation,
            folder: ran.folder,
            file: ran.file,
            inode: ran.inode,
            kept_by: Action::keeper(&known).cloned(),
            worked,
            action: next.action.clone(),
            room: next.room,
            read: next.read.clone(),
            laid: None,
            opens: false,
        };
        if one.stays(roster, session, &known).is_some() {
            one.read.clear();
        }
        Ok(Some(one))
    }

    /// The same. A chat that runs may name another conversation for a moment: it is awaited then, and looked at again after that,
    /// since what it corrected before rings nothing.
    fn begin_or_await(
        &self,
        conversations: &Conversations,
        roster: &Roster,
        next: &Next,
        now: Timestamp,
    ) -> Result<Option<Move>, Refusal> {
        let one = self.begin(conversations, roster, next, now)?;
        if one.is_some() || !self.chats.runs(&next.session)? {
            return Ok(one);
        }
        self.chats.awaits(&next.session)?;
        self.begin(conversations, roster, next, now)
    }

    /// Whether something keeps the chat of `session` as it is. The duty looks again as that ends.
    pub(crate) fn is_kept(&self, session: &str) -> Result<bool, Refusal> {
        Ok(self.kept(session)?.is_some())
    }

    /// The same, with what does.
    fn kept(&self, session: &str) -> Result<Option<Kept>, Refusal> {
        let why = self.chats.keeps(session)?;
        if let Some(why) = &why {
            tracing::debug!(session, %why, "a chat keeps its conversation for now");
        }
        Ok(why)
    }

    /// Ends a process of the chat of `session` that came up while no conversation lay there; true where something keeps it.
    pub(crate) fn ends_new(&self, session: &str) -> Result<bool, Refusal> {
        if self.chats.runs(session)? {
            if self.is_kept(session)? {
                return Ok(true);
            }
            self.chats.end(session)?;
        }
        Ok(false)
    }

    /// Writes `one` down as under way for the chat of `session`. Not so where another member took the questions at its research
    /// on since the exchange looked: a take looks for the moves within its write, so one of the two sees the other.
    fn goes_off(
        &self,
        conversations: &Conversations,
        (session, one): (&str, &Move),
    ) -> Result<bool, Refusal> {
        conversations.write_under_way(MOVES, session, one)?;
        if !matches!(one.action.act, Act::Research(_)) {
            return Ok(true);
        }
        let is_taken = self.store.write(|write| {
            let roster: Roster = Roster::of(write)?;
            Ok::<_, Refusal>(roster.other_answers(&one.action, session).is_some())
        })?;
        if is_taken {
            conversations.end_under_way(MOVES, session)?;
        }
        Ok(!is_taken)
    }

    /// Puts the conversation that the chat of `session` ran into the store, and says what the log has to have of the one that
    /// comes in its place. None where something keeps the chat as it is.
    fn put_away(
        &self,
        conversations: &Conversations,
        roster: &Roster,
        (session, one): (&str, &Move),
        now: Timestamp,
    ) -> Result<Option<Written>, Refusal> {
        let mut known = self.own(roster, session, &one.conversation)?;
        if roster.known_to(session, &one.conversation).is_empty() {
            known.clone_from(&one.worked);
        }
        let (all, begun) = roster.told_of(session, &one.conversation);
        let begun = begun && known == all;
        if let Some(kept_by) = one.stays(roster, session, &known) {
            // It goes on in the chat, and what lies in the store under its action is older.
            if self.is_kept(session)? {
                return Ok(None);
            }
            self.step_aside(&conversations.stored(kept_by), now)?;
            if !self.goes_off(conversations, (session, one))? {
                return Ok(None);
            }
            // A chat whose process runs reads nothing of a review that is laid in its file.
            if one.is_review() {
                self.chats.end(session)?;
            }
            return Ok(Some(Written {
                begun,
                knows: known,
                laid: false,
                anew: false,
                began: None,
                left: None,
            }));
        }
        let away = conversations.place_of(session, one);
        let lies = one.lies();
        if lies {
            // Read while the chat still has its conversation: what is wrong there leaves it as it is.
            self.begins(one, now)?;
        } else {
            one.is_clear()?;
        }
        let left = self.left(roster, (session, one))?;
        let found = conversations.finds(
            (roster, self.store.reading()),
            (one, left),
            (&away, !lies),
            now,
        )?;
        if lies {
            if self.is_kept(session)? {
                return Ok(None);
            }
            if !self.goes_off(conversations, (session, one))? {
                return Ok(None);
            }
            self.chats.end(session)?;
        }
        let place =
            conversations.stored(Action::keeper(&found.knows).unwrap_or(&one.action));
        match &found.lies {
            Some(lies) if *lies != place => {
                // An older one may be kept by the same action.
                self.step_aside(&place, now)?;
                self.carry(lies, &place)?;
            }
            Some(_) => {}
            // Nothing may lie where a new one begins; one under a former name of a chat stays there.
            None => {
                let past = found.past.filter(|past| conversations.keeps(past));
                for old in past.iter().chain([&place]) {
                    self.step_aside(old, now)?;
                }
            }
        }
        if lies {
            let away = if away == place {
                // The same action keeps the one that the chat goes on with, which has that place.
                Self::beside(&away, now)?
            } else {
                // One that lies there under the same action is older.
                self.step_aside(&away, now)?;
                away
            };
            self.notes(&one.conversation, &away, Way::Away)?;
            one.file.move_to(&away)?;
        }
        // Another one that the same action keeps may know the same: when each began tells them apart.
        let is_told_else = Action::keeper(&known).is_some_and(|keeper| {
            roster.content(keeper) != (&*known, begun)
                || roster.began(keeper) != roster.conversation_began(&one.conversation)
        });
        Ok(Some(Written {
            knows: found.knows,
            begun: found.begun,
            laid: true,
            anew: found.lies.is_none(),
            began: found.began,
            left: is_told_else.then_some((known, begun)),
        }))
    }

    /// Writes to the staff log which conversation the chat of `session` has now.
    fn write_down(
        &self,
        session: &str,
        one: &Move,
        written: Written,
    ) -> Result<(), Refusal> {
        let left = written.left.map(|(actions, begun)| {
            Change::Holds(Holds {
                at: one.at,
                session: session.to_owned(),
                conversation: one.conversation.clone(),
                actions,
                begun,
                given: Vec::new(),
            })
        });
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
            actions: written.knows,
            begun: written.begun,
            given: vec![one.action.clone()],
        });
        let laid = Change::Laid(Laid {
            at: one.at,
            session: session.to_owned(),
            folder: Some(one.folder.clone()),
            anew: written.anew,
            began: (!written.anew).then_some(written.began),
        });
        let laid = written.laid.then_some(laid);
        let exchanged = left.into_iter().chain([began, holds]).chain(laid);
        let exchanged: Vec<Change> = exchanged.collect();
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
    ) -> Result<Option<Vec<Tell>>, Refusal> {
        let roster = self.store.reading().roster()?;
        let written = one.is_written(session, &roster);
        let kept_by = if written {
            let known = roster.known_to(session, &one.conversation);
            Action::keeper(known).cloned()
        } else {
            let put = self.put_away(conversations, &roster, (session, one), now)?;
            let Some(written) = put else {
                return Ok(None);
            };
            let kept_by = Action::keeper(&written.knows).cloned();
            self.write_down(session, one, written)?;
            kept_by
        };
        let kept_by = kept_by.as_ref().unwrap_or(&one.action);
        if !one.file.exists() {
            if self.ends_new(session)? {
                return Ok(None);
            }
            let stored = conversations.stored(kept_by);
            if stored.is_file() {
                self.notes(&one.conversation, &stored, Way::Back)?;
            }
            conversations.lay(session, one, kept_by, || self.begins(one, now))?;
        } else if conversations.stored(kept_by).is_file() {
            return Err(Refusal::new(format!(
                "another conversation came up at {}, and the one of {kept_by} lies in the store still",
                one.file.display()
            )));
        }
        let opened = self.open(conversations, (session, one)).unwrap_or_else(|why| {
            tracing::warn!(session, action = %one.action, %why, "an action is not opened in the chat that came to it");
            None
        });
        let wakes = self.wakes(&roster, (session, one), opened.as_ref());
        let crowded = opened.as_ref().and_then(|laid| laid.crowded.as_ref());
        let lead = crowded.and_then(|crowded| {
            self.warns(&roster, (session, one), crowded)
                .unwrap_or_else(|why| {
                    tracing::warn!(session, action = %one.action, %why, "no lead hears that a review does not fit");
                    None
                })
        });
        Ok(Some([wakes].into_iter().chain(lead).collect()))
    }

    /// What the lead of the task hears of the review of `one` that is `crowded` in the chat of `session`; none for a review that
    /// they have themselves, and for one of no task.
    fn warns(
        &self,
        roster: &Roster,
        (session, one): (&str, &Move),
        crowded: &Crowded,
    ) -> Result<Option<Tell>, Refusal> {
        let Act::Review { change, .. } = &one.action.act else {
            return Ok(None);
        };
        let tasks = self.store.reading().tasks().map_err(Refusal::of)?;
        let Some(task) = tasks.task_of(&change.subject()) else {
            return Ok(None);
        };
        let gone = roster.gone(&self.build.limits().map_err(Refusal::of)?);
        let lead = task.lead(&gone).unwrap_or(MANAGER);
        let member = roster.by_session(session);
        let text = format!(
            "{}: the review of {change} as {} does not fit into the chat of {}. {crowded} Nothing was left out of it. Where the chat \
             is shortened before the verdict, the verdict says so.",
            task.id,
            one.action.role,
            member.map_or(session, |member| &member.name),
        );
        Ok((lead != session).then(|| Tell::notice(lead, text, Wake::Now)))
    }

    /// Opens the action of `one` in the conversation that was laid in the chat of `session`: the calls that this holds now; none
    /// where it holds none. A chat whose process runs reads nothing of what is written into its file.
    fn open(
        &self,
        conversations: &Conversations,
        (session, one): (&str, &Move),
    ) -> Result<Option<LaidCalls>, Refusal> {
        let waits = |laid: Option<LaidCalls>, opens| {
            let stored = Move {
                laid,
                opens,
                ..one.clone()
            };
            conversations.write_under_way(MOVES, session, &stored)
        };
        if one.opens {
            // The daemon stopped over it.
            waits(one.laid.clone(), false)?;
        }
        let roster = self.store.reading().roster()?;
        let is_laid = roster.laid.get(session) == Some(&one.at);
        // A review lies in the conversation that the chat stays in, too.
        let may_open = is_laid || (one.is_review() && one.is_written(session, &roster));
        if !may_open || self.chats.runs(session)? {
            return Ok(None);
        }
        let conversation = &one.conversation;
        // By the moment of the exchange, so that its lines are known again after a stop.
        let of = LineOf {
            conversation,
            folder: &one.folder,
            at: one.at.into(),
        };
        let came = Came {
            session,
            conversation,
            folder: &one.folder,
            action: &one.action,
        };
        let lands = |laid: &LaidCalls| {
            if let Err(why) = self.opens.lands(came, laid) {
                tracing::warn!(session, %why, "what a chat has of its action is not written down: its next take prints it again");
            }
        };
        let transcript = Transcript::at(one.file.clone());
        if transcript.has_calls(of).map_err(Refusal::of)? {
            // A stop may have come before they were written down.
            one.laid.iter().for_each(lands);
            return Ok(one.laid.clone());
        }
        waits(None, true)?;
        let laid = self.lay((session, one), (came, of), |laid| waits(Some(laid), true));
        waits(laid.as_ref().ok().cloned().flatten(), false)?;
        if let Ok(Some(laid)) = &laid {
            lands(laid);
        }
        laid
    }

    /// Writes the calls that open the action of `one` behind the conversation in the chat of `session`, which `came` to it, in lines
    /// of `of`: those that it holds now, none where there are none. `stores` has them right before they are written.
    fn lay(
        &self,
        (session, one): (&str, &Move),
        (came, of): (Came<'_>, LineOf<'_>),
        stores: impl FnOnce(LaidCalls) -> Result<(), Refusal>,
    ) -> Result<Option<LaidCalls>, Refusal> {
        let transcript = Transcript::at(one.file.clone());
        let stands = || -> Result<(u64, u64), Refusal> {
            let file = fs::metadata(&one.file).map_err(Refusal::of)?;
            Ok((file.ino(), file.len()))
        };
        let stood = stands()?;
        let began = Instant::now();
        let Opened {
            calls,
            left,
            marks,
            kinds: _,
            crowded,
        } = self.opens.opens(came)?;
        tracing::info!(session, action = %one.action, calls = calls.len(), took = ?began.elapsed(), "an action is opened for a chat");
        if calls.is_empty() {
            return Ok(None);
        }
        let text = transcript.with_calls(&calls, of);
        let Some(text) = text.map_err(Refusal::of)? else {
            return Err(Refusal::new("nothing can follow its last line"));
        };
        let length = u64::try_from(text.len()).map_err(Refusal::of)?;
        let laid = LaidCalls {
            marks,
            length,
            commands: calls.into_iter().map(|call| call.command).collect(),
            left,
            crowded,
        };
        stores(laid.clone())?;
        // One may have come up while the action was opened.
        if self.chats.runs(session)? || stands()? != stood {
            return Err(Refusal::new("the chat went on meanwhile"));
        }
        one.file.replace_with(&text).map_err(Refusal::of)?;
        Ok(Some(laid))
    }

    /// What the lead is told of the chat of `session`, which does not come to the conversation of `action`; none where it knows.
    pub(crate) fn stays(
        &mut self,
        roster: &Roster,
        told: &mut Told,
        (session, action): (&str, &Action),
        why: &Refusal,
    ) -> Option<Tell> {
        self.waits = true;
        tracing::warn!(
            session,
            %why,
            "the exchange of a chat's conversation does not go on"
        );
        let member = roster.by_session(session);
        let text = format!(
            "The chat of {} does not come to the conversation of {action}: {why}. Both conversations are kept, and it is tried \
             again each minute.",
            member.map_or(session, |member| &member.name),
        );
        if told.stuck.get(session) == Some(&text) {
            return None;
        }
        told.stuck.insert(session.to_owned(), text.clone());
        Some(Tell::act(TEAM_LEAD, text, Wake::Now))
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
        set.begins(&self.build, (&one.conversation, &one.folder), now)
            .map_err(Refusal::of)
    }

    /// What the message that starts the chat of `session` says of the messages `ids`, which the conversation before read last:
    /// the words of the oldest that fit, and the numbers of the others.
    fn read_last(&self, session: &str, ids: &[MessageId]) -> String {
        if ids.is_empty() {
            return String::new();
        }
        let received = self.chats.messages(ids).unwrap_or_else(|error| {
            tracing::warn!(session, %error, "what a chat read last does not read: it is told the numbers alone");
            Vec::new()
        });
        let room = HookRoom::hook().less(OWN_WORDS);
        let (shown, _) = Shown::fitting(received, room, room, TooLongFor::Now);
        let told: BTreeSet<MessageId> = shown.ids().collect();
        let others = ids.iter().filter(|id| !told.contains(id));
        let others: Vec<String> = others.map(MessageId::to_string).collect();
        let others = match others.is_empty() {
            true => String::new(),
            false => format!(
                " It read {} at its end: `co msg show <id>` prints each.",
                others.join(", ")
            ),
        };
        let below = match told.is_empty() {
            true => "",
            false => " What it read last stands below, in its senders' words.",
        };
        format!(
            " The conversation that you ran before this one read more after you took this.{others}{below}{}",
            shown.entries()
        )
    }

    /// The message that starts the chat of `session` again, whose conversation holds the calls `opened`. It holds
    /// nothing of what the action's commands print: a stranger may have written that, and a message is read as an order.
    fn wakes(
        &self,
        roster: &Roster,
        (session, one): (&str, &Move),
        opened: Option<&LaidCalls>,
    ) -> Tell {
        // The texts of its rules lie there too.
        let ran: Vec<&str> = opened
            .into_iter()
            .flat_map(|laid| &laid.commands)
            .map(String::as_str)
            .filter(|command| command.starts_with("co "))
            .collect();
        let who = roster
            .by_session(session)
            .map(|member| format!("You are {}, {}. ", member.name, member.role));
        let left = opened.map_or(&[][..], |laid| &laid.left);
        let left = match left.is_empty() {
            true => String::new(),
            false => format!(
                "What `{}` prints was not known here: run that first. ",
                left.join("`, `")
            ),
        };
        let code = opened.and_then(|laid| laid.marks.code.as_ref());
        let code = code.map(|code| format!(", first with the code of its files: {code}"));
        let code = code.unwrap_or_default();
        let action = &one.action;
        let next = match &action.act {
            Act::Work(row) => match !ran.is_empty() {
                true => format!(
                    "`{}` was run for you: what each prints now stands above, so run none of it again. Messages that nobody read \
                     come with your next step. {left}Go on from there{code}",
                    ran.join("`, `")
                ),
                false => format!(
                    "`co take {} {}` prints what it is, how far it is, what was decided of it and its steps",
                    row.task, row.row
                ),
            },
            Act::Review { change, .. } => {
                let kind = match change {
                    ChangeName::PullRequest(_) => "pr",
                    ChangeName::Number(_) => "change",
                };
                let head = opened.and_then(|laid| laid.marks.head.as_ref());
                let code = change.pull_request().zip(head).map(|(pr, commit)| {
                    let repo = &pr.repo;
                    format!("{} ", CodeAt { repo, commit })
                });
                let code = code.unwrap_or_default();
                match !ran.is_empty() {
                    true => format!(
                        "`co {kind} take {change}` was run for you, with each of its parts: all that it prints stands above, so \
                         run none of it again. {code}Review it now, and hand it in by the form that the last part names"
                    ),
                    false => format!(
                        "`co {kind} take {change}` prints what you read of it and how your review is handed in"
                    ),
                }
            }
            Act::Research(on) => format!(
                "The questions that wait there come to you as messages: answer each with `co msg send <who asks> --re <id>`. \
                 `co summary {} {}` prints how far the row of that name is, where the plan has one",
                on.task, on.row
            ),
            _ => format!("`co action {action}` prints where it stands"),
        };
        let crowded = opened.and_then(|laid| laid.crowded.as_ref());
        let crowded = crowded.map(|crowded| {
            format!(
                " **Claude Code may shorten this chat before you have judged the review.** {crowded} Nothing was left out. What a \
                 summary took from you, read again with `co code` before you judge it."
            )
        });
        let crowded = crowded.unwrap_or_default();
        let read = self.read_last(session, &one.read);
        let text = format!(
            "{}This chat goes on with {action} now. What stands above is all that was said of it in this conversation: it may \
             be nothing, or by another member before you. {next}; `co next` names what waits on you.{crowded}{read}",
            who.unwrap_or_default()
        );
        Tell::act(To::called(session, action.clone()), text, Wake::Now)
    }
}

impl<C: Chats> Duty for Exchange<C> {
    const NAME: &'static str = EXCHANGE;
    const EVERY: Duration = Duration::from_secs(10 * 60);
    /// A take waits for it. [`Chats::next`] gives what needs seats once they are read.
    const WAITS: bool = false;

    type Told = Told;
    type Error = Refusal;

    fn next(&self, now: Timestamp) -> Option<Timestamp> {
        let again = self.waits.then(|| now + AGAIN);
        again.into_iter().chain(self.looks_at).min()
    }

    fn news(&self) -> io::Result<Option<Box<dyn News>>> {
        Ok(self.rung.taken())
    }

    fn pass(&mut self, told: &mut Told, now: Timestamp) -> Result<Vec<Tell>, Refusal> {
        self.waits = false;
        self.looks_at = None;
        let conversations =
            Conversations::of(&self.home, &self.id, &self.build).map_err(Refusal::of)?;
        let mut moves = conversations.under_way::<Move>(MOVES)?;
        for (session, at) in &told.started {
            if moves.get(session).is_some_and(|one| one.at == *at) {
                conversations.end_under_way(MOVES, session)?;
                moves.remove(session);
            }
        }
        told.started.clear();
        let roster = self.store.reading().roster()?;
        // Those of which something was moved go to their end, also once nobody's chats are exchanged any more. The others are for
        // what comes next now: a member may give a row back, or a person clear the chat, while something keeps it.
        let mut loans = conversations.loans()?;
        for (session, at) in &told.back {
            if loans.get(session).is_some_and(|one| one.at == *at) {
                conversations.end_loan(session)?;
                loans.remove(session);
            }
        }
        told.back.clear();
        told.lent.retain(|session, _| loans.contains_key(session));
        let mut waiting = BTreeMap::new();
        moves.retain(|session, one| {
            let stays = one.is_written(session, &roster) || !one.lies();
            if !stays {
                waiting.insert(session.clone(), one.clone());
            }
            stays
        });
        let mut asleep: Vec<(String, Action)> = Vec::new();
        let mut kept: BTreeSet<String> = BTreeSet::new();
        let mut offers = Vec::new();
        if let Some(set) = Exchanges::of(&self.build).map_err(Refusal::of)?
            && set.members.is_anybody()
        {
            let going = moves.iter().chain(&waiting);
            let going = going.map(|(session, one)| (session.clone(), one.action.clone()));
            let begins = |session: &str| match self.ran(&roster, session) {
                Ok(ran) => ran.is_some(),
                Err(why) => {
                    tracing::warn!(session, %why, "what a chat runs does not read: it is not exchanged");
                    false
                }
            };
            let all = self.chats.next(&going.collect(), &begins)?;
            let mut wanted: BTreeMap<String, Action> = all
                .iter()
                .map(|next| (next.session.clone(), next.action.clone()))
                .collect();
            told.offered
                .retain(|session, action| wanted.get(session) == Some(action));
            for next in all {
                let Next {
                    session,
                    action,
                    room,
                    read: _,
                } = &next;
                let member = roster.by_session(session);
                let served = member.is_some_and(|member| set.may_keep(member));
                // Another chat that is on its way to a research answers there.
                let is_taken = matches!(action.act, Act::Research(_))
                    && moves.values().any(|one| one.action == *action);
                if !served || is_taken || moves.contains_key(session) {
                    continue;
                }
                // Its own conversation comes back first, and the one that it goes on in to the store.
                let is_lent = |one: &Loan| roster.content(&one.keeper).0.contains(action);
                if loans.contains_key(session) || loans.values().any(is_lent) {
                    self.waits = true;
                    continue;
                }
                // Its process may have ended for it already, which then names no conversation.
                let running = roster.running.get(session);
                let same = |one: &Move| {
                    one.action == *action
                        && one.room == *room
                        && running.is_some_and(|now| now.conversation == one.conversation)
                };
                let ended = match waiting.remove(session).filter(same) {
                    Some(one) if !self.chats.runs(session)? => Some(one),
                    _ => None,
                };
                // It may be kept past the end of the cache: until it is free another chat may sum up what it goes on in.
                // One of which that does not read is told of below, and holds up no other.
                let keeps = match ended {
                    Some(_) => None,
                    None => self.kept(session).unwrap_or_default(),
                };
                if let Some(keeps) = keeps {
                    self.waits = true;
                    wanted.remove(session);
                    offers.extend(told.offers(session, action, &keeps));
                    kept.insert(next.session);
                    continue;
                }
                let one = match ended {
                    Some(one) => Some(one),
                    None => self.begin_or_await(&conversations, &roster, &next, now)?,
                };
                match one {
                    Some(one) => {
                        moves.insert(next.session, one);
                    }
                    // It is awaited.
                    None if self.chats.runs(&next.session)? => {}
                    None => asleep.push((next.session, next.action)),
                }
            }
            let by = (&conversations, &set, &*roster);
            let moving = |session: &str| moves.contains_key(session);
            let lent = (&mut told.asked, &mut loans);
            // No other exchange waits for it.
            if let Err(why) = self.lends(by, lent, (&wanted, moving), now) {
                self.waits = true;
                tracing::warn!(%why, "no stored conversation is summed up before its cache ends");
            }
        }
        for session in waiting.keys() {
            conversations.end_under_way(MOVES, session)?;
        }
        // A chat without one has nothing that is stuck: the same fault at a later piece is a new one.
        told.stuck.retain(|session, _| {
            moves.contains_key(session)
                || loans.contains_key(session)
                || kept.contains(session)
                || asleep.iter().any(|(other, _)| other == session)
        });
        let mut tells = self.go_on_all(&conversations, (&roster, told), &mut loans, now);
        tells.extend(offers);
        for (session, action) in &asleep {
            let why = Refusal::new(
                "no process of the chat runs, and which conversation it ran or in which folder is not known",
            );
            tells.extend(self.stays(&roster, told, (session, action), &why));
        }
        // What a pass tells goes out at its end: a chat that is ready is started before another one's action is read.
        // A row goes before a review.
        let mut order: Vec<_> = moves.iter().collect();
        order.sort_by_key(|(_, one)| {
            let is_row = matches!(one.action.act, Act::Work(_));
            (one.is_opened(), !is_row)
        });
        for (session, one) in order {
            if one.is_opened() && !tells.is_empty() {
                self.looks_at = Some(now);
                break;
            }
            match self.go(&conversations, (session, one), now) {
                Ok(Some(told_now)) => {
                    tells.extend(told_now);
                    told.started.insert(session.clone(), one.at);
                    told.stuck.remove(session);
                }
                Ok(None) => self.waits = true,
                Err(why) => {
                    tells.extend(self.stays(&roster, told, (session, &one.action), &why));
                }
            }
        }
        // What an exchange has moved is not all in the staff log yet.
        if moves.is_empty()
            && let Err(why) = self.deletes_old(&conversations, (&roster, told), now)
        {
            tracing::warn!(%why, "old stored conversations are not looked for");
        }
        // The files of those that were started go at the next pass, which knows that the messages are out.
        self.waits |= !told.started.is_empty();
        Ok(tells)
    }
}
