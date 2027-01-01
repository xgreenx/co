//! What the looks found for one conversation, on its way there: a file for each look, which lives on without the member's process
//! and the daemon's. A hook hands it over, and it goes once the transcript holds it.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    ffi::OsStr,
    fs::{
        self,
        File,
        OpenOptions,
    },
    io::{
        self,
        BufRead as _,
        BufReader,
        Seek as _,
        SeekFrom,
        Write as _,
    },
    path::{
        Path,
        PathBuf,
    },
    time::Duration,
};

use co_core::{
    CompanySession,
    Home,
    IfThere as _,
    Pid,
    Replace as _,
    ToolUseId,
};
use co_session::{
    session::{
        SessionId,
        Thread,
    },
    transcript::Transcript,
};
use co_sys::OwnFolder as _;
use jiff::Timestamp;
use serde::{
    Deserialize,
    Serialize,
};

use super::{
    CALL,
    Found,
    Kind,
    Logged,
    Memory,
    Outcome,
    Remembered,
    Step,
};

/// The folder in the home's cache of one folder per Claude conversation: what was found for it.
pub const FOUND: &str = "co/found";
/// What the name of a file that waits ends with.
const FILE: &str = "json";
/// What it ends with while a hook has it, before that hook's process id.
const TAKEN: &str = "taken-";
/// What the name of the place ends with that a look has, until it found something.
const LOOKING: &str = "looking";
/// How long a place stays that no look ended, and what waits for a subagent, which may be over.
const STAYS: Duration = Duration::from_secs(24 * 60 * 60);
/// How often one is handed over at most: a transcript that never holds it must not bring it for ever.
const TIMES: usize = 3;
/// What the line holds that tells what a hook printed: it stands there also where the model got none of it.
const PRINTED: &str = r#""type":"hook_success""#;

/// What one look found.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Kept {
    thread: Thread,
    member: CompanySession,
    /// The session that the member sat in.
    session: CompanySession,
    call: Option<ToolUseId>,
    /// The words by which the member knows the step again.
    step: String,
    start: Timestamp,
    end: Timestamp,
    /// How long the transcript was at the step.
    length: u64,
    found: Found,
    /// When it was handed over, each time.
    handed: Vec<Timestamp>,
    /// The ids of the memories that the last time held.
    given: Vec<String>,
}

/// What a transcript tells of one look.
#[derive(Debug, Default)]
struct Since {
    /// The calls that began behind the step, up to what was found where that is there.
    calls: usize,
    /// Where the line begins that holds what was found; none where there is none.
    holds: Option<u64>,
    /// Whether the model spoke after the last time that was handed over.
    spoke: bool,
}

/// The fields of a transcript's line that tell who spoke, and when.
#[derive(Deserialize)]
struct Spoken {
    #[serde(rename = "type")]
    kind: Option<String>,
    timestamp: Option<Timestamp>,
}

impl Found {
    /// What the reader of `step` reads of it at once, the look having ended at `end`.
    pub(crate) fn told(self, step: &Step, end: Timestamp) -> Remembered {
        let kept = Kept::of(step, self, end);
        let memories: Vec<&Memory> = kept.found.memories.iter().collect();
        Remembered {
            text: kept.text(&memories, 0),
            ids: kept.ids(),
        }
    }
}

impl Kept {
    /// What was `found` for `step` at `end`, which nobody has yet.
    fn of(step: &Step, found: Found, end: Timestamp) -> Kept {
        Kept {
            thread: step.thread.clone(),
            member: step.who.member.clone(),
            session: step.who.session.clone(),
            call: step.about.call().cloned(),
            step: step.known_as.clone(),
            start: step.at,
            end,
            length: step.length,
            found,
            handed: Vec::new(),
            given: Vec::new(),
        }
    }

    /// The words by which the transcript shows that it holds this one: no other look has them.
    fn mark(&self) -> String {
        format!("look {}", self.start.as_nanosecond())
    }

    /// The calls of its reader behind the step, and what became of it, by `transcript`.
    fn since(&self, transcript: &Path) -> io::Result<Since> {
        let mut since = Since::default();
        let Some(mut file) = File::open(transcript).if_there()? else {
            return Ok(since);
        };
        // A shorter one was written anew.
        let mut at = match file.metadata()?.len() >= self.length {
            true => file.seek(SeekFrom::Start(self.length))?,
            false => 0,
        };
        let (mark, own) = (self.mark(), self.call.as_ref());
        for line in BufReader::new(file).split(b'\n') {
            let line = line?;
            let begins = at;
            at += line.len() as u64 + 1;
            let line = String::from_utf8_lossy(&line);
            if line.contains(&mark) && !line.contains(PRINTED) {
                since.holds = Some(begins);
                return Ok(since);
            }
            let calls = line.matches(CALL).count();
            let last = self.handed.last();
            if calls == 0 && last.is_none() {
                continue;
            }
            // A call stands in copies of the model's requests too.
            let Ok(Spoken { kind, timestamp }) = serde_json::from_str(&line) else {
                continue;
            };
            if kind.is_none_or(|kind| kind != "assistant") {
                continue;
            }
            // The step's own call may be written only behind its hook.
            if !own.is_some_and(|own| line.contains(&own.0)) {
                since.calls += calls;
            }
            since.spoke |=
                last.is_some_and(|last| timestamp.is_some_and(|at| at > *last));
        }
        Ok(since)
    }

    /// What its reader reads of `memories`, `calls` behind the step.
    fn text(&self, memories: &[&Memory], calls: usize) -> String {
        let ago = match calls {
            0 => String::new(),
            1 => ", one step ago".to_owned(),
            calls => format!(", {calls} steps ago"),
        };
        let listed = memories.iter().map(|one| {
            let Memory { id, kind, text, .. } = one;
            let reading = one.reading().map(|reading| format!("\n{reading}"));
            let text = text.trim().replace('\n', "\n  ");
            format!(
                "{}\n- {} {id}: {text}",
                reading.unwrap_or_default(),
                kind.word()
            )
        });
        let listed: Vec<String> = listed.collect();
        let kinds: BTreeSet<Kind> = memories.iter().map(|one| one.kind).collect();
        let weights: Vec<&str> = kinds.into_iter().map(Kind::weight).collect();
        format!(
            "From the company's memory, to {}{ago} ({}). {}{}",
            self.step,
            self.mark(),
            weights.join(" "),
            listed.join("\n")
        )
    }
}

/// What a hook hands over, and to whom.
pub trait Hands {
    /// The session whose hook it is; none where that is not known.
    fn session(&self) -> Option<CompanySession>;

    /// Whether the looks are on for `member` now.
    fn is_on(&self, member: &CompanySession) -> bool;

    /// Whether the reader has the memory `id` in view still.
    fn has(&self, id: &str) -> bool;

    /// Adds `text` to what the hook prints, where it has the room.
    fn add(&mut self, text: String) -> bool;

    /// The reader has the memories `ids`, by the line that begins at `place` in its transcript.
    fn read(&mut self, ids: &[String], place: u64);
}

/// What was found for one conversation and its subagents. The folder goes where the conversation goes, and another one that gets
/// the same id has a folder of its own.
pub struct Waiting {
    folder: PathBuf,
    home: Home,
    conversation: SessionId,
}

/// A file of what waits for one reader.
struct Waits {
    /// Its path now.
    path: PathBuf,
    /// Whether no other hook has it.
    is_free: bool,
}

impl Waiting {
    /// That of `conversation` under `home`.
    pub fn of(home: &Home, conversation: &SessionId) -> Waiting {
        Waiting {
            folder: home.cache(FOUND).join(conversation.to_string()),
            home: home.clone(),
            conversation: conversation.clone(),
        }
    }

    /// The place that the look for `step` has. In the order of their names they are in that of the steps.
    fn place(&self, step: &Step) -> io::Result<PathBuf> {
        let reader = step.thread.file_stem().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "a subagent's id is no plain name",
            )
        })?;
        let name = format!("{:020}-{reader}.{LOOKING}", step.at.as_nanosecond());
        Ok(self.folder.join(name))
    }

    /// Makes a place for what the look for `step` will find. It goes with the conversation: where it is missing at the look's end,
    /// another conversation has the id.
    pub fn begin(&self, step: &Step) -> io::Result<()> {
        let place = self.place(step)?;
        self.folder.make_own()?;
        place.replace_with(b"")
    }

    /// Whether the place of `step` is there.
    pub(crate) fn is_begun(&self, step: &Step) -> bool {
        self.place(step).is_ok_and(|place| place.is_file())
    }

    /// Takes the place of `step` away: its look found nothing to hand over.
    pub(crate) fn give_up(&self, step: &Step) -> io::Result<()> {
        if let Ok(place) = self.place(step) {
            fs::remove_file(place).if_there()?;
        }
        Ok(())
    }

    /// Keeps what was `found` for `step` at `end`, in the place that [`Waiting::begin`] made. False where that is gone.
    pub fn keep(&self, step: &Step, found: Found, end: Timestamp) -> io::Result<bool> {
        let kept = Kept::of(step, found, end);
        let place = self.place(step)?;
        let text = serde_json::to_vec(&kept).map_err(io::Error::other)?;
        // Never made anew: the folder may be another conversation's by now.
        let open = OpenOptions::new().write(true).open(&place).if_there()?;
        let Some(mut file) = open else {
            return Ok(false);
        };
        file.write_all(&text)?;
        let waits = fs::rename(&place, place.with_extension(FILE)).if_there()?;
        Ok(waits.is_some())
    }

    /// The ids of the memories that wait at `now` to be handed over to `thread`.
    pub fn coming(
        &self,
        thread: &Thread,
        now: Timestamp,
    ) -> io::Result<BTreeSet<String>> {
        let mut coming = BTreeSet::new();
        for Waits { path, .. } in self.files(thread, now)? {
            coming.extend(Waiting::read(&path)?.iter().flat_map(Kept::ids));
        }
        Ok(coming)
    }

    /// Hands over to `thread` at `now` what waits for it, by `hands`. What the transcript holds already is done with, and what it
    /// still lacks though the model spoke since goes again. Of several hooks at once one alone hands a look over, and a memory that
    /// several looks found goes once.
    pub fn hand(
        &self,
        thread: &Thread,
        now: Timestamp,
        hands: &mut impl Hands,
    ) -> io::Result<()> {
        let files = self.files(thread, now)?;
        if files.is_empty() {
            return Ok(());
        }
        let Some(session) = hands.session() else {
            return Ok(());
        };
        let transcript =
            Transcript::of_session(&self.home.claude_projects(), &self.conversation)?
                .and_then(|transcript| transcript.of_thread(thread));
        let transcript = transcript.as_ref().map(Transcript::path);
        let mut free = Vec::new();
        // The memories on their way to the reader, by the file that brings them.
        let mut brought = BTreeMap::new();
        for Waits { path, is_free } in files {
            let Some(kept) = Waiting::read(&path)? else {
                continue;
            };
            let ids = if is_free {
                kept.given.clone()
            } else {
                kept.ids()
            };
            brought.insert(path.clone(), ids);
            // In a chat that another member has for a while it waits on.
            if is_free && kept.session == session {
                free.push(path);
            }
        }
        for path in free {
            brought.remove(&path);
            let coming: BTreeSet<&String> = brought.values().flatten().collect();
            match self.one(&path, (transcript, &coming), now, hands) {
                Ok(given) => {
                    brought.insert(path, given);
                }
                Err(error) => {
                    tracing::warn!(%error, file = %path.display(), "co memory: what a look found is not handed over");
                }
            }
        }
        Ok(())
    }

    /// Hands over what `file` holds, where it is due, without what is `coming` by another one. The ids that are on their way by it
    /// then.
    fn one(
        &self,
        file: &Path,
        (transcript, coming): (Option<&Path>, &BTreeSet<&String>),
        now: Timestamp,
        hands: &mut impl Hands,
    ) -> io::Result<Vec<String>> {
        // Of the hooks that run at once one alone can rename it.
        let taken = file.with_extension(format!("{TAKEN}{}", Pid::own().0));
        if fs::rename(file, &taken).if_there()?.is_none() {
            return Ok(Vec::new());
        }
        // Since it was read, another hook may have handed it over and put it back.
        let Some(mut kept) = Waiting::read(&taken)? else {
            return Ok(Vec::new());
        };
        let since = match transcript {
            Some(transcript) => kept.since(transcript)?,
            None => Since::default(),
        };
        let ended = if let Some(place) = since.holds {
            hands.read(&kept.given, place);
            Some((Outcome::Shown, Some(since.calls)))
        } else if !hands.is_on(&kept.member) {
            Some((Outcome::Off, None))
        } else if !kept.handed.is_empty() && !since.spoke {
            // It may be on its way still.
            None
        } else if kept.handed.len() >= TIMES {
            Some((Outcome::Lost, None))
        } else {
            let new = kept.found.memories.iter().filter(|one| !hands.has(&one.id));
            let new: Vec<&Memory> = new.collect();
            let due = new.iter().filter(|one| !coming.contains(&one.id));
            let due: Vec<&Memory> = due.copied().collect();
            kept.given = Vec::new();
            if new.is_empty() {
                Some((Outcome::InView, None))
            } else {
                // One that another look brings may be lost on its way, so this one waits for it.
                if !due.is_empty() && hands.add(kept.text(&due, since.calls)) {
                    kept.given = due.iter().map(|one| one.id.clone()).collect();
                    kept.handed.push(now);
                }
                None
            }
        };
        match ended {
            Some((outcome, later)) => {
                self.logged(&kept, outcome, later).write(&self.home);
                fs::remove_file(taken)?;
                Ok(Vec::new())
            }
            None => {
                let text = serde_json::to_vec(&kept).map_err(io::Error::other)?;
                taken.replace_with(&text)?;
                fs::rename(taken, file.with_extension(FILE))?;
                Ok(kept.given)
            }
        }
    }

    /// How the look for `kept` ended, `later` calls behind its step.
    fn logged(&self, kept: &Kept, outcome: Outcome, later: Option<usize>) -> Logged {
        Logged {
            conversation: self.conversation.clone(),
            thread: kept.thread.clone(),
            call: kept.call.clone(),
            start: kept.start,
            end: kept.end,
            outcome,
            memories: kept.ids(),
            dollars: kept.found.dollars,
            later,
            report: kept.found.report.clone(),
        }
    }

    /// The files of what waits for `thread`, the oldest first, with those whose hook ended before it was through. Others are not
    /// opened, and those that nobody comes for any more at `now` go.
    fn files(&self, thread: &Thread, now: Timestamp) -> io::Result<Vec<Waits>> {
        let Some(reader) = thread.file_stem() else {
            return Ok(Vec::new());
        };
        let mut files = Vec::new();
        for one in fs::read_dir(&self.folder).if_there()?.into_iter().flatten() {
            let path = one?.path();
            let end = path.extension().and_then(OsStr::to_str).unwrap_or_default();
            let name = path.file_stem().and_then(OsStr::to_str);
            let Some((since, whose)) = name.and_then(|name| name.split_once('-')) else {
                continue;
            };
            let by = end.strip_prefix(TAKEN).and_then(|by| by.parse().ok());
            let is_free = end == FILE || by.is_some_and(|by| Pid(by).read().is_none());
            let since = since.parse().ok();
            let since = since.and_then(|since| Timestamp::from_nanosecond(since).ok());
            let is_old = since.is_some_and(|since| since + STAYS < now);
            if end == LOOKING {
                if is_old {
                    fs::remove_file(path).if_there()?;
                }
            } else if whose == reader {
                files.push(Waits { path, is_free });
            } else if is_old
                && is_free
                && Thread::Main.file_stem().as_deref() != Some(whose)
            {
                if let Some(kept) = Waiting::read(&path)? {
                    self.logged(&kept, Outcome::Lost, None).write(&self.home);
                }
                fs::remove_file(path).if_there()?;
            }
        }
        files.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(files)
    }

    /// What `path` holds; none once another hook took it. One that no version of this type wrote goes, as it would be read at each
    /// hook for ever.
    fn read(path: &Path) -> io::Result<Option<Kept>> {
        let Some(text) = fs::read(path).if_there()? else {
            return Ok(None);
        };
        match serde_json::from_slice(&text) {
            Ok(kept) => Ok(Some(kept)),
            Err(error) => {
                tracing::warn!(%error, file = %path.display(), "co memory: what a look found does not read, so it goes");
                fs::remove_file(path).if_there()?;
                Ok(None)
            }
        }
    }
}

impl Kept {
    fn ids(&self) -> Vec<String> {
        self.found
            .memories
            .iter()
            .map(|one| one.id.clone())
            .collect()
    }
}
