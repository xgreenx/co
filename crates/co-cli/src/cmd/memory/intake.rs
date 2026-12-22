//! The company's writers' path into the curator's queue. While `build/memory.toml`'s `[intake]` is live, each
//! lessons row `co lessons` writes, each decision `co decision add` records, each memory `co memory flag` flags, each
//! memory `co memory propose` sends and each memory file of the listed projects goes to the curator, with what it came
//! from: a session's Write or Edit sends its file, and `co memory propose --memory-files` sends every file whose text
//! the queue lacks. A send that fails never undoes the write it follows: its writer says so on standard error.

use std::fmt;
use std::fs;
use std::io::{self, Write as _};

use co_core::Refusal;
use co_core::company::OWNER;
use co_ledger::decisions::Decision;
use co_ledger::lessons::Lesson;
use co_memory::{
    Flag, Flagged, Memory, MemoryFile, MemoryFolders, MemoryQueue, MemoryToml, Origin, OriginKind, SourceRef,
    SourceTime, SourceTimeError,
};
use jiff::Timestamp;

use crate::Company;

/// The curator's queue while the intake is live, the memory folders whose files reach it, and the moment its sends are
/// queued at.
pub struct Intake {
    queue: MemoryQueue,
    folders: MemoryFolders,
    at: Timestamp,
}

impl Intake {
    /// The curator's queue while `company`'s build has the intake live; none while it is off.
    pub fn live(company: &Company<'_>) -> Result<Option<Intake>, Refusal> {
        let toml = MemoryToml::of(company.build()).map_err(|e| Refusal::new(e.to_string()))?;
        let intake = toml
            .intake(company.home()?.path())
            .map_err(|e| Refusal::new(e.to_string()))?;
        Ok(intake.map(|intake| Intake {
            queue: intake.queue,
            folders: intake.folders,
            at: company.now(),
        }))
    }

    /// The curator's queue for a member's own send, which refuses while the intake is off.
    pub fn on(company: &Company<'_>) -> Result<Intake, Refusal> {
        Intake::live(company)?.ok_or_else(|| {
            Refusal::new(format!(
                "the curator's intake is off until {OWNER}'s word: build/memory.toml's [intake] live = false"
            ))
        })
    }

    /// The moment its sends are queued at, as a source's time: when a text sent now was said.
    pub fn now(&self) -> SourceTime {
        SourceTime::from(self.at)
    }

    /// Sends `text` from `source` with its `origin`: whether it was queued, false when the queue holds that text of
    /// that source already.
    pub fn send(&self, source: String, text: &str, origin: Origin) -> Result<bool, Refusal> {
        Ok(self.queue.propose(Memory::of(source, text), origin, self.at)?)
    }

    /// Sends the lessons `added` to the task `task` by `co lessons` just now, each row found in `file`, its
    /// `lessons.md` as it reads now; a `none` row is no lesson. The number queued.
    pub fn lessons(&self, task: &str, file: &str, added: &[Lesson]) -> Result<usize, Refusal> {
        let lines: Vec<&str> = file.lines().collect();
        let mut queued = 0;
        for lesson in added.iter().filter(|lesson| !lesson.none()) {
            let row = lesson.to_string();
            let Some(at) = lines.iter().rposition(|line| line.trim() == row) else {
                return Err(Refusal::new(format!("{task}/lessons.md holds no row {row:?}")));
            };
            let source = SourceRef::Lesson {
                task: task.to_owned(),
                line: at + 1,
            };
            let text = format!(
                "Trigger: {}\nLesson: {}\nEvidence: {}",
                lesson.trigger, lesson.lesson, lesson.evidence
            );
            let mut origin = Origin::of(
                OriginKind::Lesson,
                Some(lesson.member.clone()),
                self.now(),
                vec![source.clone()],
            );
            origin.task = Some(task.to_owned());
            queued += usize::from(self.send(source.to_string(), &text, origin)?);
        }
        Ok(queued)
    }

    /// Sends one of the owner's decisions as `co decision add` recorded it, word for word: whether it was queued.
    pub fn decision(&self, decision: &Decision) -> Result<bool, Refusal> {
        let said: SourceTime = decision
            .said
            .to_string()
            .parse()
            .map_err(|e: SourceTimeError| Refusal::new(e.to_string()))?;
        let id = decision.id.to_string();
        let source = SourceRef::Decision(id.clone());
        let text = format!(
            "{id}, {OWNER}'s words: \"{}\"\nSettles: {}",
            decision.words, decision.settles
        );
        let mut origin = Origin::of(OriginKind::Decision, Some(OWNER.to_owned()), said, vec![source.clone()]);
        origin.task = decision.task.clone();
        origin.turn = Some(decision.source.to_string());
        self.send(source.to_string(), &text, origin)
    }

    /// Sends a memory a member flagged, named by its flagger and the moment flagged: a fact by its id, resting on the
    /// fact, else the flagged words, resting on nothing; each with the flag's reason. Whether it was queued.
    pub fn flag(&self, flag: &Flag) -> Result<bool, Refusal> {
        let said = SourceTime::from(flag.raised.at);
        let reason = &flag.raised.reason;
        let (text, sources) = match &flag.memory {
            Flagged::Fact(id) => (format!("Flagged: {id}\nReason: {reason}"), vec![SourceRef::Fact(*id)]),
            Flagged::Text(words) => (format!("Flagged: \"{words}\"\nReason: {reason}"), Vec::new()),
        };
        let origin = Origin::of(OriginKind::Flag, Some(flag.raised.by.clone()), said, sources);
        self.send(format!("flag:{}:{said}", flag.raised.by), &text, origin)
    }

    /// Sends the memory `file` as it reads now, said when it was last written: whether it was queued, false when its
    /// folder is none of the intake's or the queue last queued this text of it. A path that is no regular file, a
    /// link included, refuses, so no link carries another file's text to the curator.
    pub fn memory_file(&self, file: &MemoryFile, who: Option<String>) -> Result<bool, Refusal> {
        if !self.folders.holds(file) {
            return Ok(false);
        }
        let unread = |e: &dyn fmt::Display| Refusal::new(format!("{}: {e}", file.path.display()));
        let meta = fs::symlink_metadata(&file.path).map_err(|e| unread(&e))?;
        if !meta.is_file() {
            return Err(unread(&"no regular file, so the curator takes none of it"));
        }
        let text = fs::read_to_string(&file.path).map_err(|e| unread(&e))?;
        let written = meta.modified().map_err(|e| unread(&e))?;
        let said = Timestamp::try_from(written)
            .map(SourceTime::from)
            .map_err(|e| unread(&e))?;
        let origin = Origin::of(OriginKind::Memory, who, said, vec![file.source.clone()]);
        self.send(file.source.to_string(), &text, origin)
    }

    /// Sends each memory file of the intake's folders whose text the queue did not last queue, as `who`: the sources
    /// queued. It reaches the files a session writes by a tool other than Write or Edit.
    pub fn memory_files(&self, who: &str) -> Result<Vec<SourceRef>, Refusal> {
        let mut sent = Vec::new();
        for file in self.folders.files().map_err(|e| Refusal::new(e.to_string()))? {
            if self.memory_file(&file, Some(who.to_owned()))? {
                sent.push(file.source);
            }
        }
        Ok(sent)
    }

    /// Reports a send that failed on standard error, as `writer`, for the write it follows already landed.
    pub fn said(writer: &str, sent: Result<impl Sized, Refusal>) {
        if let Err(e) = sent {
            writeln!(io::stderr(), "co {writer}: the curator's queue: {e}").ok();
        }
    }
}
