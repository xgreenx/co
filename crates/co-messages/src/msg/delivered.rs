//! What the daemon delivered to each calling session as a hook's text, until its conversation's transcript shows it: a
//! message counts as read once the model answered after its text, and one the model answered without, or whose request
//! the API refused, is delivered again. Held in the daemon's memory and whole in its state file, so a restart keeps it.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, DirBuilder, Permissions};
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use co_core::{At, CompanySession};
use co_session::session::SessionId;
use co_session::stood::{Fate, Since, Stood};
use co_session::transcript::Transcript;
use co_store::roster::Directory;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::envelope::Asking;
use crate::messages::record::{MessageId, Sent};
use crate::messages::room::Room;
use crate::msg::shown::Shown;

/// What one session was delivered and is not known to have read: the member it runs as, and its deliveries.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
struct Taken {
    member: CompanySession,
    /// Each message on its way, whole or named, with the moment it went.
    marks: BTreeMap<MessageId, At>,
    /// Those named as too long to carry, which only `co msg show` or the inbox reads; one stays here once its name
    /// landed.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    named: BTreeSet<MessageId>,
    /// The conversation the first of `marks` went to; none when its hook named none.
    #[serde(default)]
    conversation: Option<SessionId>,
    /// How that conversation's transcript stood before the first of `marks` went; none until it has one, as Claude
    /// Code writes a new conversation's first line after the hook of its first prompt.
    #[serde(default)]
    stood: Option<Stood>,
}

impl Taken {
    /// Whether the record keeps this session after `member`'s delivery: its ids are cut to `unread` when it runs as
    /// `member`, it goes when `roster` holds its member in no role, and it goes once it names no id.
    fn kept(&mut self, member: &CompanySession, unread: &BTreeSet<MessageId>, roster: &Directory) -> bool {
        if self.member == *member {
            self.forget(|id| !unread.contains(id));
        } else if !roster.roles.values().any(|held| held.contains(self.member.as_str())) {
            return false;
        }
        self.holds()
    }

    /// Drops the ids `gone` names.
    fn forget(&mut self, gone: impl Fn(&MessageId) -> bool) {
        self.marks.retain(|id, _| !gone(id));
        self.named.retain(|id| !gone(id));
        self.emptied();
    }

    /// Lets go of the transcript once nothing is on its way there.
    fn emptied(&mut self) {
        if self.marks.is_empty() {
            self.conversation = None;
            self.stood = None;
        }
    }

    /// Whether it names an id.
    fn holds(&self) -> bool {
        !self.marks.is_empty() || !self.named.is_empty()
    }
}

/// What became of a session's deliveries.
#[derive(Debug, Default)]
struct Settled {
    /// Those the model has read.
    read: Vec<MessageId>,
    /// Those that never reached the model.
    lost: Vec<MessageId>,
    /// Those that may still reach it.
    under_way: BTreeSet<MessageId>,
    /// Those of `under_way` its transcript holds.
    landed: BTreeSet<MessageId>,
}

/// What a caller learns of a session's deliveries.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Looked {
    /// Whether any was marked read.
    pub read: bool,
    /// Those the session's transcript holds, in a request the model has not answered yet.
    pub landed: BTreeSet<MessageId>,
    /// That transcript; none while the session has none, or nothing is on its way there.
    pub transcript: Option<PathBuf>,
}

/// From where a session's deliveries are looked at.
#[derive(Clone, Copy, Debug)]
pub enum Seen<'a> {
    /// During a turn, or between two; in the conversation the caller names, if it names one.
    In(Option<&'a SessionId>),
    /// At the end of a turn the model ended: it answered all the turn took, though its last line may not be written
    /// yet.
    Ended,
}

impl Taken {
    /// What became at `now` of the deliveries that are still `unread`: read when the model answered after the message's
    /// text; done, and in none of the lists, when it answered after the name of one too long to carry; lost when a
    /// request ended without it, the API refused the one that carried it, the caller is in another conversation, or a
    /// conversation with no transcript had it for [`Deliveries::UNSEEN`].
    fn settled(&self, unread: &[Sent], seen: Seen<'_>, now: At) -> io::Result<Settled> {
        let mut settled = Settled::default();
        if unread.is_empty() {
            return Ok(settled);
        }
        let since = self.stood.as_ref().map(Stood::since).transpose()?;
        let elsewhere = match (&self.conversation, seen) {
            (Some(took), Seen::In(Some(conversation))) => took != conversation,
            _ => false,
        };
        for sent in unread {
            let named = self.named.contains(&sent.id);
            let fate = since.as_ref().and_then(|since| since.fate(sent, named));
            let read = match fate {
                Some(Fate::Answered) => true,
                Some(Fate::Pending) => matches!(seen, Seen::Ended),
                Some(Fate::Refused) | None => false,
            };
            if read {
                if !named {
                    settled.read.push(sent.id);
                }
                continue;
            }
            let over = match (fate, &since) {
                (Some(fate), _) => fate == Fate::Refused,
                (None, Some(since)) => since.over,
                (None, None) => self
                    .marks
                    .get(&sent.id)
                    .is_none_or(|at| Timestamp::from(*at + Deliveries::UNSEEN) <= Timestamp::from(now)),
            };
            if over || elsewhere {
                settled.lost.push(sent.id);
                continue;
            }
            settled.under_way.insert(sent.id);
            if fate.is_some() {
                settled.landed.insert(sent.id);
            }
        }
        Ok(settled)
    }
}

/// What a transcript says of a message.
trait Holds {
    /// The furthest `sent`'s text came there, or its name when it went `named`; none when it holds neither.
    fn fate(&self, sent: &Sent, named: bool) -> Option<Fate>;
}

impl Holds for Since {
    fn fate(&self, sent: &Sent, named: bool) -> Option<Fate> {
        let holds = |text: &str| match named {
            true => Shown::names(text, sent.id),
            false => Shown::carries(text, sent),
        };
        self.brought
            .iter()
            .filter(|brought| holds(&brought.text))
            .map(|brought| brought.fate)
            .max()
    }
}

/// One delivery to a conversation, as the record takes it.
#[derive(Clone, Copy, Debug)]
pub struct Delivered<'a> {
    /// The session it went to, and the member that session runs as.
    pub to: &'a Asking,
    /// The Claude conversation; none when its hook named none.
    pub conversation: Option<&'a SessionId>,
    /// What it carried.
    pub shown: &'a Shown,
    /// When it went.
    pub at: At,
}

/// What a session's record holds of its member's unread messages.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Underway {
    /// Those on their way, whole or named, with the moment each went.
    pub marks: BTreeMap<MessageId, At>,
    /// Those named as too long to carry.
    pub named: BTreeSet<MessageId>,
}

/// Why the record did not save.
#[derive(Debug, Error)]
pub enum DeliveredError {
    /// Its folder or file did not write.
    #[error("the delivered record {}: {error}", path.display())]
    Io {
        /// The folder or file.
        path: PathBuf,
        /// What failed.
        error: io::Error,
    },
    /// The record did not serialize.
    #[error("the delivered record {} did not serialize: {error}", path.display())]
    Json {
        /// The file.
        path: PathBuf,
        /// What failed.
        error: serde_json::Error,
    },
}

/// Every calling session's deliveries still on their way, held by the daemon and saved whole to its file after each
/// change.
#[derive(Debug)]
pub struct Deliveries {
    file: PathBuf,
    /// Claude Code's projects folder, which holds each conversation's transcript.
    projects: PathBuf,
    sessions: Mutex<BTreeMap<CompanySession, Taken>>,
}

impl Deliveries {
    /// The record's file name in the daemon's state folder.
    pub const FILE: &str = "delivered.json";

    /// How long a delivery to a conversation with no transcript stays on its way before it goes again.
    pub const UNSEEN: Duration = Duration::from_secs(30 * 60);

    /// The deliveries `file` holds: none while it is missing, and none, with a warning, when it does not read. A
    /// session's whose conversation it does not name could never be seen to land, so they are left out and go once
    /// more. The transcripts are read under `projects`.
    pub fn open(file: PathBuf, projects: PathBuf) -> Deliveries {
        let mut sessions: BTreeMap<CompanySession, Taken> = match fs::read(&file) {
            Ok(text) => serde_json::from_slice(&text).unwrap_or_else(|error| {
                tracing::warn!(
                    file = %file.display(),
                    %error,
                    "co daemon: the delivered record does not parse, so it starts empty"
                );
                BTreeMap::new()
            }),
            Err(error) if error.kind() == io::ErrorKind::NotFound => BTreeMap::new(),
            Err(error) => {
                tracing::warn!(
                    file = %file.display(),
                    %error,
                    "co daemon: the delivered record does not read, so it starts empty"
                );
                BTreeMap::new()
            }
        };
        sessions.retain(|_, taken| taken.marks.is_empty() || taken.conversation.is_some());
        Deliveries {
            file,
            projects,
            sessions: Mutex::new(sessions),
        }
    }

    /// What `session` was delivered and is not known to have read.
    pub fn of(&self, session: &CompanySession) -> Underway {
        self.sessions()
            .get(session)
            .map(|taken| Underway {
                marks: taken.marks.clone(),
                named: taken.named.clone(),
            })
            .unwrap_or_default()
    }

    /// Records `delivered` out of its member's `unread` ids, then saves the whole record; it runs before the text
    /// leaves the daemon, so the transcript stands as it did before the text. Every session of the member keeps only
    /// the ids still unread, a hold's hidden ones included; a session whose member `roster` holds in no role goes. The
    /// save runs under the record's lock, so no older record lands over a newer one; when it fails, memory keeps the
    /// change and the next save writes it.
    pub fn record(
        &self,
        delivered: Delivered<'_>,
        unread: &BTreeSet<MessageId>,
        roster: &Directory,
    ) -> Result<(), DeliveredError> {
        let Delivered { to, shown, at, .. } = delivered;
        let stands = delivered
            .conversation
            .and_then(|id| self.stood(id, |transcript| transcript.stands()));
        let mut sessions = self.sessions();
        let taken = sessions.entry(to.session.clone()).or_insert_with(|| Taken {
            member: to.member.clone(),
            marks: BTreeMap::new(),
            named: BTreeSet::new(),
            conversation: None,
            stood: None,
        });
        taken.member = to.member.clone();
        if taken.marks.is_empty() {
            taken.conversation = delivered.conversation.cloned();
            taken.stood = stands;
        }
        taken.marks.extend(shown.ids().map(|id| (id, at)));
        taken
            .named
            .extend(shown.named.iter().map(|received| received.message.envelope.id));
        sessions.retain(|_, taken| taken.kept(&to.member, unread, roster));
        self.save(&sessions)
    }

    /// How the transcript of `conversation` stood, by `at`; none while it has none, and none, with a warning, when it
    /// does not read.
    fn stood(&self, conversation: &SessionId, at: impl FnOnce(&Transcript) -> io::Result<Stood>) -> Option<Stood> {
        let stood = Transcript::of_session(&self.projects, conversation)
            .and_then(|transcript| transcript.as_ref().map(at).transpose());
        match stood {
            Ok(stood) => stood,
            Err(error) => {
                tracing::warn!(
                    %conversation,
                    %error,
                    "co daemon: a transcript does not read, so its deliveries are not seen to land"
                );
                None
            }
        }
    }

    /// Settles what is on its way to `asking`'s session at `now`, `seen` from where the caller stands: marks read in
    /// `room` each message the model answered after, and forgets each that never reached the model, which is then
    /// delivered again; so is one on its way to another conversation than the caller's. A transcript written only
    /// after a delivery is read from its first line. With nothing on its way it reads no file.
    pub fn settle(&self, asking: &Asking, seen: Seen<'_>, room: &Room, now: At) -> Looked {
        let Some(mut taken) = self
            .sessions()
            .get(&asking.session)
            .filter(|taken| !taken.marks.is_empty())
            .cloned()
        else {
            return Looked::default();
        };
        if taken.stood.is_none() {
            taken.stood = taken
                .conversation
                .as_ref()
                .and_then(|id| self.stood(id, |transcript| Ok(transcript.unwritten())));
        }
        let member = asking.member.as_str();
        let unread: Vec<Sent> = room.read(|mailroom| {
            let sent = mailroom.inbox(member).unread();
            sent.filter(|sent| taken.marks.contains_key(&sent.id))
                .cloned()
                .collect()
        });
        let settled = match taken.settled(&unread, seen, now) {
            Ok(settled) => settled,
            Err(error) => {
                tracing::warn!(
                    session = %asking.session,
                    %error,
                    "co daemon: a transcript does not read, so a session's deliveries stay on their way"
                );
                return Looked::default();
            }
        };
        if !settled.read.is_empty()
            && let Err(error) = room.mark_read(member, &settled.read, now)
        {
            tracing::warn!(
                session = %asking.session,
                %error,
                "co daemon: the read marks of a session's deliveries did not log"
            );
            return Looked::default();
        }
        if !settled.lost.is_empty() {
            let ids: Vec<String> = settled.lost.iter().map(MessageId::to_string).collect();
            tracing::warn!(
                session = %asking.session,
                ids = ids.join(" "),
                "co daemon: messages delivered to a session never reached its model, so they go again"
            );
        }
        let transcript = taken.stood.as_ref().map(|stood| stood.path().to_path_buf());
        let mut sessions = self.sessions();
        let mut moved = false;
        if let Some(held) = sessions.get_mut(&asking.session) {
            let before = held.clone();
            // An id another call recorded meanwhile is none this one looked at.
            held.marks
                .retain(|id, _| !taken.marks.contains_key(id) || settled.under_way.contains(id));
            held.named.retain(|id| !settled.lost.contains(id));
            if held.stood.is_none() && held.conversation == taken.conversation {
                held.stood = taken.stood;
            }
            held.emptied();
            moved = *held != before;
        }
        if moved {
            sessions.retain(|_, taken| taken.holds());
            if let Err(error) = self.save(&sessions) {
                tracing::warn!(
                    session = %asking.session,
                    %error,
                    "co daemon: the delivered record did not save; the daemon keeps it until a save lands"
                );
            }
        }
        drop(sessions);
        Looked {
            read: !settled.read.is_empty(),
            landed: settled.landed,
            transcript,
        }
    }

    /// Writes `sessions` whole: a new `0600` file in the record's `0700` folder, on disk before it is renamed over the
    /// record.
    fn save(&self, sessions: &BTreeMap<CompanySession, Taken>) -> Result<(), DeliveredError> {
        let folder = self.file.parent().unwrap_or(Path::new("."));
        DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(folder)
            .map_err(|error| DeliveredError::io(folder, error))?;
        let text = serde_json::to_vec(sessions).map_err(|error| DeliveredError::Json {
            path: self.file.clone(),
            error,
        })?;
        let mut spare = tempfile::Builder::new()
            .permissions(Permissions::from_mode(0o600))
            .tempfile_in(folder)
            .map_err(|error| DeliveredError::io(folder, error))?;
        spare
            .write_all(&text)
            .map_err(|error| DeliveredError::io(spare.path(), error))?;
        spare
            .as_file()
            .sync_all()
            .map_err(|error| DeliveredError::io(spare.path(), error))?;
        spare
            .persist(&self.file)
            .map_err(|error| DeliveredError::io(&self.file, error.error))?;
        Ok(())
    }

    /// The sessions' record, taken over a poisoned lock: each change leaves it whole.
    fn sessions(&self) -> MutexGuard<'_, BTreeMap<CompanySession, Taken>> {
        self.sessions.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl DeliveredError {
    fn io(path: &Path, error: io::Error) -> DeliveredError {
        DeliveredError::Io {
            path: path.to_path_buf(),
            error,
        }
    }
}
