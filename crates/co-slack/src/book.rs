//! What became of each message, in a file of the application's own: a line a step, each on the disk before what it
//! names is done. It keeps questions and answers for thirty days.

use std::collections::BTreeMap;
use std::fs::{self, File, TryLockError};
use std::io::{self, ErrorKind, Write as _};
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};

use co_core::{
    At, ChatMessage, ChatPerson, ChatRecord, ChatRecordError, ChatStep, Replace as _, SlackConversation, SlackTime,
};
use jiff::{SignedDuration, Timestamp};

use crate::event::Heard;

/// Its name in the application's folder.
const FILE: &str = "record.jsonl";
/// How long a message is kept, from when it was heard.
const KEPT: SignedDuration = SignedDuration::from_hours(30 * 24);

/// The record. One program holds it at a time.
#[derive(Debug)]
pub struct Book {
    path: PathBuf,
    file: File,
    /// The folder, locked as long as the record is open.
    _folder: File,
    messages: BTreeMap<ChatMessage, Vec<ChatRecord>>,
}

/// That what came with an event is written down, or that nothing of it has to be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Noted {
    fresh: bool,
}

impl Noted {
    /// Nothing has to be written.
    pub(crate) const NOTHING: Noted = Noted { fresh: false };

    /// Whether the message was heard for the first time, so that there is something to do.
    pub fn is_fresh(self) -> bool {
        self.fresh
    }
}

/// Why the record is not open, or not written.
#[derive(Debug, thiserror::Error)]
pub enum BookError {
    /// The disk refused.
    #[error("{}: {source}", .path.display())]
    Disk {
        /// The file or folder.
        path: PathBuf,
        /// Why.
        source: io::Error,
    },
    /// Another program holds it.
    #[error("{} is held by another run of the application", .0.display())]
    Held(PathBuf),
    /// A line that is no record.
    #[error("{} line {line}: {source}", .path.display())]
    Line {
        /// The file.
        path: PathBuf,
        /// The line, from 1.
        line: usize,
        /// Why.
        source: ChatRecordError,
    },
    /// A step of a message that was never heard, is forgotten, or is kept no more.
    #[error("the record holds no such message")]
    Unheard,
}

impl Book {
    /// The record in `folder`, without what is kept no more at `now`.
    pub fn open(folder: &Path, now: At) -> Result<Book, BookError> {
        let disk = |path: &Path| {
            let path = path.to_owned();
            move |source| BookError::Disk { path, source }
        };
        let held = File::open(folder).map_err(disk(folder))?;
        held.try_lock().map_err(|error| match error {
            TryLockError::WouldBlock => BookError::Held(folder.to_owned()),
            TryLockError::Error(source) => disk(folder)(source),
        })?;
        let path = folder.join(FILE);
        let text = match fs::read_to_string(&path) {
            Err(error) if error.kind() == ErrorKind::NotFound => String::new(),
            text => text.map_err(disk(&path))?,
        };
        // A death can leave a last line without its end. What it names was not done, so it goes.
        let whole = text.rfind('\n').map_or(0, |end| end + 1);
        let mut messages: BTreeMap<ChatMessage, Vec<ChatRecord>> = BTreeMap::new();
        for (at, line) in text[..whole].lines().enumerate() {
            let record: ChatRecord = line.parse().map_err(|source| BookError::Line {
                path: path.clone(),
                line: at + 1,
                source,
            })?;
            messages.entry(record.message.clone()).or_default().push(record);
        }
        let file = Book::appended(&path).map_err(disk(&path))?;
        file.set_len(whole as u64).map_err(disk(&path))?;
        let mut book = Book {
            path,
            file,
            _folder: held,
            messages,
        };
        book.expire(now)?;
        Ok(book)
    }

    fn appended(path: &Path) -> io::Result<File> {
        File::options().create(true).append(true).mode(0o600).open(path)
    }

    fn disk(&self, source: io::Error) -> BookError {
        BookError::Disk {
            path: self.path.clone(),
            source,
        }
    }

    /// Writes down that `heard` was heard at `at`, unless it was before.
    pub fn take(&mut self, heard: &Heard, at: At) -> Result<Noted, BookError> {
        let message = heard.message();
        if self.messages.contains_key(&message) {
            return Ok(Noted::NOTHING);
        }
        let step = ChatStep::Taken {
            from: ChatPerson::Slack {
                person: heard.from.clone(),
            },
            thread: heard.thread(),
            words: heard.words.clone(),
            files: heard.files,
        };
        self.write(ChatRecord::new(at, message, step))?;
        Ok(Noted { fresh: true })
    }

    /// Writes down the next `step` of `message`.
    pub fn step(&mut self, message: &ChatMessage, step: ChatStep, at: At) -> Result<(), BookError> {
        match self.messages.get(message) {
            Some(steps) if !Book::is_forgotten(steps) => self.write(ChatRecord::new(at, message.clone(), step)),
            Some(_) | None => Err(BookError::Unheard),
        }
    }

    fn write(&mut self, record: ChatRecord) -> Result<(), BookError> {
        let write = |file: &mut File| -> io::Result<()> {
            let before = file.metadata()?.len();
            let line = format!("{}\n", serde_json::to_string(&record)?);
            // Part of a line would swallow the next one.
            file.write_all(line.as_bytes())
                .and_then(|()| file.sync_all())
                .inspect_err(|_| drop(file.set_len(before)))
        };
        write(&mut self.file).map_err(|source| self.disk(source))?;
        self.messages.entry(record.message.clone()).or_default().push(record);
        Ok(())
    }

    /// The steps of each message that is not done, in the order of the messages.
    pub fn unfinished(&self) -> impl Iterator<Item = &[ChatRecord]> {
        let steps = self.messages.values().map(Vec::as_slice);
        steps.filter(|steps| !steps.last().is_some_and(|last| last.step.is_last()))
    }

    fn is_forgotten(steps: &[ChatRecord]) -> bool {
        matches!(steps, [record] if record.step == ChatStep::Forgotten)
    }

    /// The last message heard in `conversation`.
    pub fn last_heard(&self, conversation: &SlackConversation) -> Option<SlackTime> {
        self.messages
            .keys()
            .filter_map(|message| match message {
                ChatMessage::Slack {
                    conversation: there,
                    time,
                } => (there == conversation).then_some(*time),
            })
            .max()
    }

    /// Deletes who wrote `message`, what it says and what became of it. That it was heard stays as long as it would
    /// have. Answers whether there was anything to delete.
    pub fn forget(&mut self, message: &ChatMessage) -> Result<bool, BookError> {
        let Some(steps) = self.messages.get_mut(message) else {
            return Ok(false);
        };
        let [heard, ..] = &steps[..] else { return Ok(false) };
        if Book::is_forgotten(steps) {
            return Ok(false);
        }
        *steps = vec![ChatRecord::new(heard.at, message.clone(), ChatStep::Forgotten)];
        self.rewrite()?;
        Ok(true)
    }

    /// Deletes what is kept no more at `now`.
    pub fn expire(&mut self, now: At) -> Result<(), BookError> {
        let held = self.messages.len();
        self.messages.retain(|_, steps| {
            steps
                .first()
                .is_some_and(|heard| Timestamp::from(now).duration_since(heard.at.into()) < KEPT)
        });
        match self.messages.len() == held {
            true => Ok(()),
            false => self.rewrite(),
        }
    }

    /// Writes the file anew from what is held.
    fn rewrite(&mut self) -> Result<(), BookError> {
        let mut records: Vec<&ChatRecord> = self.messages.values().flatten().collect();
        records.sort_by_key(|record| record.at);
        let write = || -> io::Result<File> {
            let mut text = String::new();
            for record in records {
                text.push_str(&serde_json::to_string(record)?);
                text.push('\n');
            }
            self.path.replace_with(text.as_bytes())?;
            Book::appended(&self.path)
        };
        self.file = write().map_err(|source| self.disk(source))?;
        Ok(())
    }
}
