//! A member's conversations: its current transcript and the earlier ones beside it that the app restarted it from.

use std::{
    collections::{
        HashMap,
        HashSet,
    },
    fs::{
        self,
        File,
    },
    io::{
        self,
        ErrorKind,
    },
    os::unix::fs::MetadataExt,
    path::{
        Path,
        PathBuf,
    },
    sync::{
        Arc,
        LazyLock,
        Mutex,
        TryLockError,
    },
    time::{
        Duration,
        SystemTime,
    },
};

use co_core::{
    IfThere as _,
    Replace as _,
    Whole as _,
    pattern,
};
use hex::FromHexError;
use regex::bytes::Regex;
use serde::{
    Deserialize,
    Deserializer,
    Serialize,
    Serializer,
    de,
};

use crate::{
    mark::{
        Mark,
        Marked,
    },
    place::{
        Forward,
        Place,
    },
    prompt::{
        Prompted,
        Said,
        Unparsed,
    },
    transcript::{
        Heard,
        Transcript,
    },
};

/// An entry's own id, as Claude Code writes it.
static UUID: LazyLock<Regex> = pattern!(bytes r#"(?-u)"uuid":"([0-9a-f-]{36})""#);

/// An entry id, a UUID by its 16 bytes: a daemon keeps those of every transcript it judges. Saved as 32 hex digits.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct EntryId([u8; 16]);

impl TryFrom<&[u8]> for EntryId {
    type Error = FromHexError;

    /// The id a text of 32 lowercase hex digits names, whatever dashes stand between them.
    fn try_from(id: &[u8]) -> Result<Self, Self::Error> {
        let digits: Vec<u8> = id.iter().copied().filter(|byte| *byte != b'-').collect();
        let mut bytes = [0; 16];
        hex::decode_to_slice(digits, &mut bytes)?;
        Ok(Self(bytes))
    }
}

impl Serialize for EntryId {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&hex::encode(self.0))
    }
}

impl<'de> Deserialize<'de> for EntryId {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let id = String::deserialize(deserializer)?;
        EntryId::try_from(id.as_bytes()).map_err(de::Error::custom)
    }
}

/// Why a member's conversations do not tell whether its turn was cut. It names a file and why, never a line's text.
#[derive(Clone, PartialEq, Eq, Debug, thiserror::Error)]
pub enum Unreadable {
    /// The session has written no transcript yet.
    #[error("no transcript of this session")]
    NoTranscript,
    /// A line that may be a marker or a prompt does not parse.
    #[error("{0}")]
    Line(Unparsed),
    /// A transcript could not be read.
    #[error("{name} cannot be read: {kind}")]
    Io {
        /// The transcript's file name.
        name: String,
        /// What the read failed on.
        kind: ErrorKind,
    },
}

impl Unreadable {
    /// A read of `path` that failed: its file name and the failure's kind.
    pub(crate) fn io(path: &Path, error: &io::Error) -> Self {
        Self::Io {
            name: path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            kind: error.kind(),
        }
    }
}

/// A member's conversations: its current transcript, and those beside it, written within [`Transcript::RETAIN`] or
/// holding marks an earlier read took, that share an entry with it, as one the app restarted does. Another session's
/// transcript in the same folder shares none.
pub struct Conversations {
    transcripts: Vec<Transcript>,
}

impl Conversations {
    /// The conversations whose current transcript is `current` at `now`, in the order of their paths; `kept` holds what
    /// earlier reads took of their entries' ids. A sibling silent past [`Transcript::RETAIN`] is left out unless an
    /// earlier read took marks of it: a restart that keeps the earlier transcript's tail re-emits its entries into the
    /// current one, but one that dropped the tail leaves a marker in the earlier transcript alone, and a stop that
    /// stands is read there whatever its age. The current transcript stays however long it is silent.
    pub fn of(
        current: &Transcript,
        kept: &Reads,
        now: SystemTime,
    ) -> Result<Self, Unreadable> {
        let since = Transcript::retain_since(now);
        let mut transcripts = Vec::new();
        for transcript in current
            .siblings()
            .map_err(|error| Unreadable::io(current.path(), &error))?
        {
            let written = transcript
                .written_since(since)
                .map_err(|error| Unreadable::io(transcript.path(), &error))?;
            let asked = transcript.path() == current.path()
                || written
                || kept.marked(transcript.path());
            if asked && kept.shares(current, &transcript)? {
                transcripts.push(transcript);
            }
        }
        Ok(Self { transcripts })
    }

    /// The transcripts.
    pub fn transcripts(&self) -> &[Transcript] {
        &self.transcripts
    }

    /// The prompts after a mark, oldest first, each once: sent after it, and before it in no transcript. A prompt
    /// queued in a turn is written when the turn takes it, which may be after the marker. A line that does not parse
    /// is `Unreadable` unless a lift came after it. `kept` holds what earlier reads took, so only what grew is read.
    pub(crate) fn prompts_after(
        &self,
        mark: &Mark,
        co: &str,
        lifted: Option<SystemTime>,
        kept: &Reads,
    ) -> Result<Vec<Prompted>, Unreadable> {
        let marker = match mark {
            Mark::Cut(cut) => Some(cut.uuid.as_str()),
            Mark::Unparsed(_) => None,
        };
        let mut found: HashMap<String, Prompted> = HashMap::new();
        let mut before: HashSet<String> = HashSet::new();
        for transcript in &self.transcripts {
            let Some(read) = kept.heard(transcript, co)? else {
                continue;
            };
            if let Some(standing) = read
                .unparsed()
                .find(|line| lifted.is_none_or(|lifted| lifted <= line.at))
            {
                return Err(Unreadable::Line(standing.clone()));
            }
            let said: Vec<&Said> = read.said().collect();
            let at = said
                .iter()
                .position(|said| Some(said.uuid()) == marker)
                .unwrap_or(0);
            before.extend(said[..at].iter().map(|said| said.uuid().to_owned()));
            for said in said {
                if let Said::Prompted(prompted) = said
                    && prompted.at > mark.at()
                {
                    found.insert(prompted.uuid.clone(), prompted.clone());
                }
            }
        }
        let mut after: Vec<Prompted> = found
            .into_values()
            .filter(|prompted| !before.contains(&prompted.uuid))
            .collect();
        after.sort_by(|one, other| (one.at, &one.uuid).cmp(&(other.at, &other.uuid)));
        Ok(after)
    }
}

impl Transcript {
    /// The marks in the conversations of the member whose current transcript this is, and their lines that may be one
    /// and do not parse, oldest first, each once. A line that does not parse, dated by the marker before it, sorts
    /// before that marker. `kept` holds what earlier reads took, so a sibling's marks are read from the file only the
    /// first time; a sibling that holds none is passed over before its ids are read, whatever its age, so a stop that
    /// stands only in a dropped tail is still found.
    pub fn marks(&self, co: &str, kept: &Reads) -> Result<Vec<Mark>, Unreadable> {
        let mut found: Vec<Mark> = Vec::new();
        for transcript in self
            .siblings()
            .map_err(|error| Unreadable::io(self.path(), &error))?
        {
            let marks = kept.marks(&transcript, co)?;
            if marks.is_empty() || !kept.shares(self, &transcript)? {
                continue;
            }
            for mark in marks {
                if !found.iter().any(|seen| seen.same(&mark)) {
                    found.push(mark);
                }
            }
        }
        found.sort_by_key(|mark| (mark.at(), matches!(mark, Mark::Cut(_))));
        Ok(found)
    }

    /// The transcripts in this one's folder, by path.
    fn siblings(&self) -> io::Result<Vec<Transcript>> {
        let Some(folder) = self.path().parent() else {
            return Ok(Vec::new());
        };
        let mut paths: Vec<PathBuf> = Vec::new();
        for found in fs::read_dir(folder)? {
            let path = found?.path();
            if path
                .extension()
                .is_some_and(|extension| extension == "jsonl")
            {
                paths.push(path);
            }
        }
        paths.sort();
        Ok(paths.into_iter().map(Transcript::at).collect())
    }

    /// Whether the transcript was last written at `since` or after; not when it is gone.
    fn written_since(&self, since: SystemTime) -> io::Result<bool> {
        let Some(metadata) = fs::metadata(self.path()).if_there()? else {
            return Ok(false);
        };
        Ok(metadata.modified()? >= since)
    }

    /// How long a sibling silent is still read and its ids kept: the one window past which [`Conversations::of`] skips a
    /// sibling without marks and [`Reads::forget_stale`] lets its ids go, so no id is dropped that is still asked for.
    /// [`Transcript::marks`] asks every sibling for its marks, whatever its age.
    pub(crate) const RETAIN: Duration = Duration::from_secs(2 * 24 * 60 * 60);

    /// The moment [`Transcript::RETAIN`] before `now`, never before co began reading transcripts: a sibling written
    /// since it is read, one older is left out.
    fn retain_since(now: SystemTime) -> SystemTime {
        now.checked_sub(Self::RETAIN)
            .unwrap_or(SystemTime::UNIX_EPOCH)
            .max(Self::since())
    }

    /// The ids of the transcript's entries: those `kept` holds and those of the lines past its place, or all of them
    /// when it no longer holds; none of a transcript removed before the read.
    fn ids(&self, kept: Option<Ids>) -> io::Result<Ids> {
        let Some(file) = File::open(self.path()).if_there()? else {
            return Ok(Ids::default());
        };
        let kept = kept.unwrap_or_default();
        let mut lines = Forward::open(file, kept.place.as_ref())?;
        let mut whole = if lines.began() > 0 {
            kept.whole.into_vec()
        } else {
            Vec::new()
        };
        let mut tail = Vec::new();
        while let Some(read) = lines.line()? {
            let into = if read.whole { &mut whole } else { &mut tail };
            into.extend(
                UUID.captures_iter(read.line)
                    .filter_map(|id| EntryId::try_from(id.get(1)?.as_bytes()).ok()),
            );
        }
        whole.sort_unstable();
        whole.dedup();
        Ok(Ids {
            place: Some(lines.place()),
            whole: whole.into(),
            tail: tail.into(),
        })
    }
}

/// What earlier reads took of each transcript: its marks, and its entries' ids, which tell the transcripts one the app
/// restarted from. A transcript that has not changed since is not opened; one that grew is read past its place. Each
/// transcript is read under a lock of its own, so reads of two transcripts run at once and two reads of one take turns.
/// Saved and read back, it lets a restarted daemon read a transcript it still looks at only where that grew. The ids of
/// a transcript silent past [`Transcript::RETAIN`] that holds no marks are let go by [`Reads::forget_stale`]: as a
/// sibling it is asked for its marks alone, so its ids are not read again. Only a member's current transcript, read
/// whatever its age, is read whole once after its ids are let go.
#[derive(Default, Serialize, Deserialize)]
pub struct Reads {
    marks: Grown<Marked>,
    ids: Grown<Ids>,
    heard: Grown<Heard>,
}

impl Reads {
    /// The name of what a transcript is read to: saved reads are read back only by a build that has the same. A change
    /// of what they take of a line, or of the form they are saved in, takes a new name, and every transcript is read
    /// again.
    const NAME: &str = "544d4d0d022b2db5c4dab466fb3c505513e11474ec00939810d7d188953233fd";

    /// The reads [`Reads::save`] wrote at `path`; none when there is no file there, or a build that reads
    /// transcripts otherwise wrote it.
    pub fn saved(path: &Path) -> io::Result<Reads> {
        let Some(text) = fs::read(path).if_there()? else {
            return Ok(Reads::default());
        };
        let Some(end) = memchr::memchr(b'\n', &text) else {
            return Err(io::Error::new(
                ErrorKind::InvalidData,
                "no line names what it holds",
            ));
        };
        let (name, reads) = text.split_at(end);
        if name != Self::NAME.as_bytes() {
            return Ok(Reads::default());
        }
        Ok(serde_json::from_slice(&reads[1..])?)
    }

    /// Lets go of the read-state a restarted daemon need not keep: the entry ids of a transcript removed, or silent past
    /// [`Transcript::RETAIN`] of `now` and holding no marks, and every trace of a removed one. The ids of such a silent
    /// one are safe to drop because [`Conversations::of`] skips a sibling silent that long and markless, and
    /// [`Transcript::marks`] asks for the ids of none without marks, so no read asks for them again; the ids of one that holds marks stay, so its stop is still linked to
    /// the current transcript. The marks and prompts of a transcript whose file still exists are kept, each small, so a
    /// judge of it reads nothing anew. A file's time is read now, so a chat silent this long is let go even where its
    /// time stood still; a read that fails keeps the state, to lose none over a passing fault. Marks and prompts are
    /// let go before ids, so a removed transcript, whose marks go, loses its ids as well.
    pub fn forget_stale(&self, now: SystemTime) {
        let here = |path: &Path| !matches!(Stat::of(path), Ok(None));
        let fresh = |path: &Path| match Stat::of(path) {
            Ok(Some(stat)) => now
                .duration_since(stat.modified)
                .map_or(true, |age| age <= Transcript::RETAIN),
            Ok(None) => false,
            Err(_) => true,
        };
        self.heard.forget(here);
        self.marks.forget(here);
        self.ids.forget(|path| fresh(path) || self.marked(path));
    }

    /// Writes the reads to `path`, after a line with the name of what they hold, and replaces the file whole. A
    /// transcript under a read now is left out, so the next daemon reads it from its start.
    pub fn save(&self, path: &Path) -> io::Result<()> {
        let mut text = format!("{}\n", Self::NAME).into_bytes();
        serde_json::to_writer(&mut text, self)?;
        path.replace_with(&text)
    }

    /// The transcript's marks in its order, its unfinished last line's last.
    fn marks(&self, transcript: &Transcript, co: &str) -> Result<Vec<Mark>, Unreadable> {
        let marked = self
            .marks
            .of(transcript.path(), |kept| {
                transcript.seen(co, kept.map(|marked| marked.seen))
            })
            .map_err(|error| Unreadable::io(transcript.path(), &error))?;
        Ok(marked
            .map(|marked| marked.marks().cloned().collect())
            .unwrap_or_default())
    }

    /// The transcript's markers and prompts; none once it is removed.
    fn heard(
        &self,
        transcript: &Transcript,
        co: &str,
    ) -> Result<Option<Arc<Heard>>, Unreadable> {
        self.heard
            .of(transcript.path(), |kept| transcript.heard(co, kept))
            .map_err(|error| Unreadable::io(transcript.path(), &error))
    }

    /// Whether `other` is the current transcript or shares an entry with it.
    fn shares(
        &self,
        current: &Transcript,
        other: &Transcript,
    ) -> Result<bool, Unreadable> {
        if other.path() == current.path() {
            return Ok(true);
        }
        let ids = |transcript: &Transcript| {
            self.ids
                .of(transcript.path(), |kept| transcript.ids(kept))
                .map_err(|error| Unreadable::io(transcript.path(), &error))
        };
        let (Some(own), Some(theirs)) = (ids(current)?, ids(other)?) else {
            return Ok(false);
        };
        Ok(theirs.all().any(|id| own.holds(id)))
    }

    /// Whether an earlier read took any mark of the transcript at `path`, by what is kept, without reading the file
    /// now: a sibling that holds one is still asked about however long it is silent, so a stop that stands only in it
    /// is never lost.
    fn marked(&self, path: &Path) -> bool {
        self.marks
            .kept_if(path, |marked| marked.marks().next().is_some())
    }
}

/// Values read from transcripts, each kept with the stat its file had before the read, in a slot of its own: the
/// map's lock is held only to find a transcript's slot, and the slot's lock through that transcript's read.
struct Grown<T>(Mutex<HashMap<PathBuf, Arc<Slot<T>>>>);

/// One transcript's kept value and the stat its file had before the read that took it; empty before a read and once
/// the file is removed.
type Slot<T> = Mutex<Option<(Stat, Arc<T>)>>;

impl<T> Default for Grown<T> {
    fn default() -> Self {
        Self(Mutex::default())
    }
}

impl<T: Clone> Grown<T> {
    /// The value of the file at `path`: the kept one while its stat is the same, else `read` from the kept one when
    /// the file grew, and from nothing when it did not, as only a rewrite leaves it no longer; none once it is
    /// removed.
    fn of(
        &self,
        path: &Path,
        read: impl FnOnce(Option<T>) -> io::Result<T>,
    ) -> io::Result<Option<Arc<T>>> {
        let slot = self.slot(path);
        let mut kept = slot.lock().whole();
        let Some(stat) = Stat::of(path)? else {
            *kept = None;
            return Ok(None);
        };
        let value = match kept.take() {
            Some((was, value)) if was == stat => value,
            Some((was, value)) if stat.len > was.len => {
                Arc::new(read(Some(Arc::unwrap_or_clone(value)))?)
            }
            _ => Arc::new(read(None)?),
        };
        *kept = Some((stat, Arc::clone(&value)));
        drop(kept);
        Ok(Some(value))
    }

    /// The slot of the file at `path`, an empty one when none was read yet.
    fn slot(&self, path: &Path) -> Arc<Slot<T>> {
        let mut slots = self.0.lock().whole();
        let slot = Arc::clone(slots.entry(path.to_owned()).or_default());
        drop(slots);
        slot
    }
}

impl<T> Grown<T> {
    /// Whether the value an earlier read took of the file at `path` satisfies `is`, without reading the file now;
    /// false when none was read or it is gone. It waits for a read of that file to end, which holds no lock that this
    /// one's caller has.
    fn kept_if(&self, path: &Path, is: impl Fn(&T) -> bool) -> bool {
        let slots = self.0.lock().whole();
        let Some(slot) = slots.get(path).map(Arc::clone) else {
            return false;
        };
        drop(slots);
        let held = slot.lock().whole();
        held.as_ref().is_some_and(|(_, value)| is(value))
    }

    /// Drops every transcript whose path `keep` refuses; a transcript under a read now is kept, since its slot cannot be
    /// read without waiting on that read.
    fn forget(&self, keep: impl Fn(&Path) -> bool) {
        let mut slots = self.0.lock().whole();
        slots.retain(|path, slot| match slot.try_lock() {
            Err(TryLockError::WouldBlock) => true,
            _ => keep(path),
        });
    }

    /// Each file's kept value and the stat it was taken at, in the order of the paths; a file under a read now is left out.
    fn kept(&self) -> Vec<(PathBuf, Stat, Arc<T>)> {
        let slots = self.0.lock().whole();
        let mut each: Vec<(PathBuf, Arc<Slot<T>>)> = slots
            .iter()
            .map(|(path, slot)| (path.clone(), Arc::clone(slot)))
            .collect();
        drop(slots);
        each.sort_unstable_by(|(one, _), (other, _)| one.cmp(other));
        each.into_iter()
            .filter_map(|(path, slot)| {
                let held = match slot.try_lock() {
                    Ok(held) => held,
                    Err(TryLockError::Poisoned(poisoned)) => Err(poisoned).whole(),
                    Err(TryLockError::WouldBlock) => return None,
                };
                let kept = held
                    .as_ref()
                    .map(|(stat, value)| (path, *stat, Arc::clone(value)));
                drop(held);
                kept
            })
            .collect()
    }
}

impl<T: Serialize> Serialize for Grown<T> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(
            self.kept()
                .iter()
                .map(|(path, stat, value)| (path, stat, &**value)),
        )
    }
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Grown<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let kept = Vec::<(PathBuf, Stat, T)>::deserialize(deserializer)?;
        Ok(Self(Mutex::new(
            kept.into_iter()
                .map(|(path, stat, value)| {
                    (path, Arc::new(Mutex::new(Some((stat, Arc::new(value))))))
                })
                .collect(),
        )))
    }
}

/// A file's inode, length and last write time: a write changes one of them.
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
struct Stat {
    ino: u64,
    len: u64,
    modified: SystemTime,
}

impl Stat {
    /// The stat of the file at `path`; none once it is removed.
    fn of(path: &Path) -> io::Result<Option<Self>> {
        let Some(metadata) = fs::metadata(path).if_there()? else {
            return Ok(None);
        };
        Ok(Some(Self {
            ino: metadata.ino(),
            len: metadata.len(),
            modified: metadata.modified()?,
        }))
    }
}

/// A transcript's entry ids: those of the whole lines before a place, and those of its unfinished last line, which
/// the next read reads again.
#[derive(Clone, Default, Serialize, Deserialize)]
struct Ids {
    place: Option<Place>,
    /// In order, each once: a daemon holds them for every transcript, and a set takes half as much room again.
    whole: Box<[EntryId]>,
    tail: Box<[EntryId]>,
}

impl Ids {
    /// Every id, the unfinished last line's too.
    fn all(&self) -> impl Iterator<Item = &EntryId> {
        self.whole.iter().chain(&self.tail)
    }

    /// Whether the transcript holds an entry with this id.
    fn holds(&self, id: &EntryId) -> bool {
        self.whole.binary_search(id).is_ok() || self.tail.contains(id)
    }
}
