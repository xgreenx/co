//! What the looks found for one conversation, on its way there: a file for each look, which lives on without the member's process
//! and the daemon's. A hook hands it over, and it goes once the transcript holds it.

use std::{
    ffi::OsStr,
    fs::{
        self,
        File,
    },
    io::{
        self,
        BufRead as _,
        BufReader,
        Seek as _,
        SeekFrom,
    },
    path::{
        Path,
        PathBuf,
    },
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
    Found,
    Logged,
    Memory,
    Outcome,
    Step,
};

/// The folder in the home's cache of one folder per Claude conversation: what was found for it.
pub const FOUND: &str = "co/found";
/// What the name of a file that waits ends with.
const FILE: &str = "json";
/// What it ends with while a hook has it, before that hook's process id.
const TAKEN: &str = "taken-";
/// How often one is handed over at most: a transcript that never holds it must not bring it for ever.
const TIMES: usize = 3;
/// What a transcript's line holds for each tool call. A text that quotes it has its quotes escaped.
const CALL: &str = r#""type":"tool_use""#;
/// What the line holds that tells what a hook printed: it stands there also where the model got none of it.
const PRINTED: &str = r#""type":"hook_success""#;

/// What one look found.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Kept {
    thread: Thread,
    member: CompanySession,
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
}

/// What a transcript tells of one look.
#[derive(Debug, Default)]
struct Since {
    /// The calls that began behind the step, up to what was found where that is there.
    calls: usize,
    /// Whether it holds what was found.
    holds: bool,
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

impl Kept {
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
        // A shorter one is another file, as after a move to another chat.
        if file.metadata()?.len() >= self.length {
            file.seek(SeekFrom::Start(self.length))?;
        }
        let (mark, own) = (self.mark(), self.call.as_ref());
        for line in BufReader::new(file).split(b'\n') {
            let line = line?;
            let line = String::from_utf8_lossy(&line);
            if line.contains(&mark) && !line.contains(PRINTED) {
                since.holds = true;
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
        let listed = memories.iter().map(|Memory { id, text }| {
            let text = text.trim().replace('\n', "\n  ");
            format!("\n- {id}: {text}")
        });
        format!(
            "From the company's memory, to {}{ago} ({}). Tips, no permission; the code and the owner's decisions win:{}",
            self.step,
            self.mark(),
            listed.collect::<String>()
        )
    }
}

/// What a hook hands over, and to whom.
pub trait Hands {
    /// Whether the looks are on for `member` now.
    fn is_on(&self, member: &CompanySession) -> bool;

    /// Whether the reader has the memory `id` in view still.
    fn has(&self, id: &str) -> bool;

    /// Adds `text` to what the hook prints, where it has the room.
    fn add(&mut self, text: String) -> bool;

    /// The reader has the memories `ids` from now on.
    fn read(&mut self, ids: &[String]);
}

/// What was found for one conversation and its subagents.
pub struct Waiting {
    folder: PathBuf,
    home: Home,
    conversation: SessionId,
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

    /// Keeps what was `found` for `step` at `end`.
    pub fn keep(&self, step: &Step, found: Found, end: Timestamp) -> io::Result<()> {
        let kept = Kept {
            thread: step.thread.clone(),
            member: step.member.clone(),
            call: step.about.call().cloned(),
            step: step.about.name(),
            start: step.at,
            end,
            length: step.length,
            found,
            handed: Vec::new(),
        };
        // In the order of their names they are in that of the steps.
        let name = format!("{:020}.{FILE}", step.at.as_nanosecond());
        self.folder.make_own()?;
        Waiting::write(&self.folder.join(name), &kept)
    }

    /// Hands over to `thread` at `now` what waits for it, by `hands`. What the transcript holds already is done with, and what it
    /// still lacks though the model spoke since goes again. Of several hooks at once one alone hands a look over. A file that
    /// does not read keeps none of the others back.
    pub fn hand(
        &self,
        thread: &Thread,
        now: Timestamp,
        hands: &mut impl Hands,
    ) -> io::Result<()> {
        let files = self.files()?;
        if files.is_empty() {
            return Ok(());
        }
        let transcript =
            Transcript::of_session(&self.home.claude_projects(), &self.conversation)?
                .and_then(|transcript| transcript.of_thread(thread));
        let transcript = transcript.as_ref().map(Transcript::path);
        for file in files {
            if let Err(error) = self.one(&file, (thread, transcript), now, hands) {
                tracing::warn!(%error, file = %file.display(), "co memory: what a look found is not handed over");
            }
        }
        Ok(())
    }

    /// Hands over what `file` holds, where it is for `thread` and due.
    fn one(
        &self,
        file: &Path,
        (thread, transcript): (&Thread, Option<&Path>),
        now: Timestamp,
        hands: &mut impl Hands,
    ) -> io::Result<()> {
        if Waiting::read(file)?.is_none_or(|kept| kept.thread != *thread) {
            return Ok(());
        }
        // Of the hooks that run at once one alone can rename it.
        let taken = file.with_extension(format!("{TAKEN}{}", Pid::own().0));
        if fs::rename(file, &taken).if_there()?.is_none() {
            return Ok(());
        }
        // Since it was read, another hook may have handed it over and put it back.
        let Some(mut kept) = Waiting::read(&taken)? else {
            return Ok(());
        };
        let since = match transcript {
            Some(transcript) => kept.since(transcript)?,
            None => Since::default(),
        };
        let handed = !kept.handed.is_empty();
        let ended = if since.holds {
            hands.read(&kept.ids());
            Some((Outcome::Shown, Some(since.calls)))
        } else if !hands.is_on(&kept.member) {
            Some((Outcome::Off, None))
        } else if handed && !since.spoke {
            // It may be on its way still.
            None
        } else if kept.handed.len() >= TIMES {
            Some((Outcome::Lost, None))
        } else {
            let new = kept.found.memories.iter().filter(|one| !hands.has(&one.id));
            let new: Vec<&Memory> = new.collect();
            if new.is_empty() {
                Some((Outcome::InView, None))
            } else {
                if hands.add(kept.text(&new, since.calls)) {
                    kept.handed.push(now);
                }
                None
            }
        };
        match ended {
            Some((outcome, later)) => {
                self.logged(&kept, outcome, later).write(&self.home)
            }
            None => Waiting::write(&file.with_extension(FILE), &kept)?,
        }
        fs::remove_file(taken)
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
        }
    }

    /// The files of what waits, the oldest first, with those whose hook ended before it was through.
    fn files(&self) -> io::Result<Vec<PathBuf>> {
        let listed = fs::read_dir(&self.folder).if_there()?;
        let paths = listed.into_iter().flatten().map(|one| Ok(one?.path()));
        let mut paths = paths.collect::<io::Result<Vec<PathBuf>>>()?;
        paths.retain(|path| {
            let end = path.extension().and_then(OsStr::to_str).unwrap_or_default();
            let by = end.strip_prefix(TAKEN).and_then(|by| by.parse().ok());
            end == FILE || by.is_some_and(|by| Pid(by).read().is_none())
        });
        paths.sort();
        Ok(paths)
    }

    /// What `path` holds; none once another hook took it.
    fn read(path: &Path) -> io::Result<Option<Kept>> {
        let text = fs::read(path).if_there()?;
        let read = text.map(|text| serde_json::from_slice(&text));
        read.transpose().map_err(io::Error::other)
    }

    fn write(path: &Path, kept: &Kept) -> io::Result<()> {
        path.replace_with(&serde_json::to_vec(kept).map_err(io::Error::other)?)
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
