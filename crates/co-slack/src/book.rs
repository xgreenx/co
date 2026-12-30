//! What became of each message, in a file of the application's own: a line a step, each on the disk before what it
//! names is done. It keeps questions and answers for thirty days.

use std::{
    collections::BTreeMap,
    fs::{
        self,
        File,
        OpenOptions,
    },
    io::{
        self,
        ErrorKind,
        Write as _,
    },
    os::unix::fs::OpenOptionsExt as _,
    path::{
        Path,
        PathBuf,
    },
};

use co_core::{
    At,
    ChatMessage,
    ChatPerson,
    IfThere as _,
    SlackConversation,
    SlackPerson,
    SlackTime,
};
use co_sys::FileLock;
use jiff::{
    SignedDuration,
    Timestamp,
};

use crate::{
    event::Heard,
    record::{
        ChatRecord,
        ChatRecordError,
        ChatStep,
    },
};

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
    folder: FileLock,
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
        let held = File::open(folder)
            .and_then(FileLock::try_of)
            .map_err(disk(folder))?;
        let held = held.ok_or_else(|| BookError::Held(folder.to_owned()))?;
        let path = folder.join(FILE);
        let mut written = fs::read(&path)
            .if_there()
            .map_err(disk(&path))?
            .unwrap_or_default();
        // A death can leave a last line without its end, cut even inside a letter. What it names was not done, so it
        // goes before the rest is read as text.
        let whole = written
            .iter()
            .rposition(|byte| *byte == b'\n')
            .map_or(0, |end| end + 1);
        written.truncate(whole);
        let text = String::from_utf8(written).map_err(|error| {
            disk(&path)(io::Error::new(ErrorKind::InvalidData, error))
        })?;
        let mut messages: BTreeMap<ChatMessage, Vec<ChatRecord>> = BTreeMap::new();
        for (at, line) in text.lines().enumerate() {
            let record: ChatRecord = line.parse().map_err(|source| BookError::Line {
                path: path.clone(),
                line: at + 1,
                source,
            })?;
            messages
                .entry(record.message.clone())
                .or_default()
                .push(record);
        }
        // A death while the file was written anew leaves the new one beside it.
        Book::cleared(&Book::spare(&path)).map_err(disk(&path))?;
        let file = Book::options()
            .create(true)
            .open(&path)
            .map_err(disk(&path))?;
        file.set_len(whole as u64)
            .and_then(|()| held.file().sync_all())
            .map_err(disk(&path))?;
        let mut book = Book {
            path,
            file,
            folder: held,
            messages,
        };
        book.expire(now)?;
        Ok(book)
    }

    fn options() -> OpenOptions {
        let mut options = File::options();
        options.append(true).mode(0o600);
        options
    }

    /// Where the file is written anew before it takes the place of `path`. Its name is always the same, so that one a power
    /// cut left behind is found at the next open, and goes: it holds what people wrote.
    fn spare(path: &Path) -> PathBuf {
        path.with_extension("new")
    }

    /// No file at `path`.
    fn cleared(path: &Path) -> io::Result<()> {
        fs::remove_file(path).if_there().map(drop)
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
    pub fn step(
        &mut self,
        message: &ChatMessage,
        step: ChatStep,
        at: At,
    ) -> Result<(), BookError> {
        match self.messages.get(message) {
            Some(steps) if !Book::is_forgotten(steps) => {
                self.write(ChatRecord::new(at, message.clone(), step))
            }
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
        self.messages
            .entry(record.message.clone())
            .or_default()
            .push(record);
        Ok(())
    }

    /// The steps of each message that is not done, in the order of the messages.
    pub fn unfinished(&self) -> impl Iterator<Item = &[ChatRecord]> {
        let steps = self.messages.values().map(Vec::as_slice);
        steps.filter(|steps| !steps.last().is_some_and(|last| last.step.is_last()))
    }

    /// What is written of `message`, in its order.
    pub fn steps(&self, message: &ChatMessage) -> &[ChatRecord] {
        self.messages.get(message).map_or(&[], Vec::as_slice)
    }

    /// Whether `message` was forgotten.
    pub(crate) fn forgot(&self, message: &ChatMessage) -> bool {
        let steps = self.steps(message);
        steps
            .iter()
            .any(|record| record.step == ChatStep::Forgotten)
    }

    /// The posts that answered `message`: the application's own, and the team's after it.
    pub(crate) fn answers(
        &self,
        message: &ChatMessage,
    ) -> impl Iterator<Item = &ChatMessage> {
        self.steps(message)
            .iter()
            .filter_map(|record| match &record.step {
                ChatStep::Done { answer } => answer.as_ref(),
                ChatStep::Brought { answer } => Some(answer),
                _ => None,
            })
    }

    /// Each message that is not done yet, the oldest first.
    pub(crate) fn waiting(&self) -> Vec<Heard> {
        self.unfinished().filter_map(Heard::again).collect()
    }

    /// Each thread in which something was answered, or waits for it, since `since`, with the time of the newest message
    /// heard there. A message outside every thread is the first of its own.
    pub(crate) fn threads(
        &self,
        since: Timestamp,
    ) -> BTreeMap<(SlackConversation, SlackTime), SlackTime> {
        let mut threads = BTreeMap::new();
        for steps in self.messages.values() {
            let is_silent = matches!(steps.last(), Some(last) if last.step == ChatStep::Done { answer: None });
            if let Some(heard) = Heard::again(steps)
                && Timestamp::from(heard.time) >= since
            {
                let (newest, is_ours) = threads
                    .entry((heard.conversation, heard.thread))
                    .or_insert((heard.time, false));
                *newest = heard.time.max(*newest);
                *is_ours |= !is_silent;
            }
        }
        let ours = threads.into_iter().filter(|(_, (_, is_ours))| *is_ours);
        ours.map(|(thread, (newest, _))| (thread, newest)).collect()
    }

    /// Each place in which something was heard, with the time of the newest message heard there. A forgotten one may never
    /// have been heard, so it counts only where the place has no other: the oldest then.
    pub(crate) fn places(&self) -> BTreeMap<SlackConversation, SlackTime> {
        let mut places: BTreeMap<SlackConversation, SlackTime> = BTreeMap::new();
        let mut forgotten = BTreeMap::new();
        for (ChatMessage::Slack { conversation, time }, steps) in &self.messages {
            if Book::is_forgotten(steps) {
                let oldest = forgotten.entry(conversation.clone()).or_insert(*time);
                *oldest = (*time).min(*oldest);
            } else {
                let newest = places.entry(conversation.clone()).or_insert(*time);
                *newest = (*time).max(*newest);
            }
        }
        for (conversation, oldest) in forgotten {
            places.entry(conversation).or_insert(oldest);
        }
        places
    }

    /// How many messages `person` wrote within the `span` that ends with `last`, itself among them.
    pub(crate) fn written_by(
        &self,
        person: &SlackPerson,
        last: SlackTime,
        span: SignedDuration,
    ) -> usize {
        let since = Timestamp::from(last) - span;
        let is_theirs = |heard: &Heard| {
            heard.from == *person
                && heard.time <= last
                && Timestamp::from(heard.time) > since
        };
        let heard = self
            .messages
            .values()
            .filter_map(|steps| Heard::again(steps));
        heard.filter(is_theirs).count()
    }

    /// Each message a model has read since `since`, by who wrote it.
    pub(crate) fn asked(&self, since: Timestamp) -> impl Iterator<Item = &ChatPerson> {
        self.messages.values().filter_map(move |steps| {
            let ChatStep::Taken { from, .. } = &steps.first()?.step else {
                return None;
            };
            let asked = |record: &ChatRecord| {
                record.step == ChatStep::Asked && Timestamp::from(record.at) >= since
            };
            steps.iter().any(asked).then_some(from)
        })
    }

    /// Whether something was answered in `conversation` since `since`.
    pub(crate) fn answered(
        &self,
        conversation: &SlackConversation,
        since: Timestamp,
    ) -> bool {
        self.messages.iter().any(|(message, steps)| {
            let ChatMessage::Slack {
                conversation: there,
                ..
            } = message;
            let is_answer = |record: &ChatRecord| {
                matches!(record.step, ChatStep::Done { answer: Some(_) })
                    && Timestamp::from(record.at) >= since
            };
            there == conversation && steps.iter().any(is_answer)
        })
    }

    /// The message that gave the newest task in the thread that began with `thread`.
    pub(crate) fn task_in(&self, thread: &ChatMessage) -> Option<&ChatMessage> {
        let mut handed = self.messages.iter().rev().filter(|(_, steps)| {
            let is_there =
                |record: &ChatRecord| matches!(&record.step, ChatStep::Taken { thread: there, .. } if there == thread);
            steps.first().is_some_and(is_there) && steps.iter().any(|record| record.step == ChatStep::Tasked)
        });
        handed.next().map(|(message, _)| message)
    }

    fn is_forgotten(steps: &[ChatRecord]) -> bool {
        matches!(steps, [record] if record.step == ChatStep::Forgotten)
    }

    /// Deletes who wrote `message`, what it says and what became of it. That it was heard stays as long as it would
    /// have. One that was never heard is written down by its name at `now`, so that it is not heard when it comes. Answers
    /// whether there was anything to delete.
    pub fn forget(&mut self, message: &ChatMessage, now: At) -> Result<bool, BookError> {
        let Some([heard, ..]) = self.messages.get(message).map(Vec::as_slice) else {
            let forgotten = ChatRecord::new(now, message.clone(), ChatStep::Forgotten);
            self.write(forgotten)?;
            return Ok(false);
        };
        if heard.step == ChatStep::Forgotten {
            return Ok(false);
        }
        let forgotten = ChatRecord::new(heard.at, message.clone(), ChatStep::Forgotten);
        let mut messages = self.messages.clone();
        messages.insert(message.clone(), vec![forgotten]);
        self.rewrite(messages)?;
        Ok(true)
    }

    /// Deletes what is kept no more at `now`.
    pub fn expire(&mut self, now: At) -> Result<(), BookError> {
        let is_kept = |steps: &[ChatRecord]| {
            steps.first().is_some_and(|heard| {
                Timestamp::from(now).duration_since(heard.at.into()) < KEPT
            })
        };
        if self.messages.values().all(|steps| is_kept(steps)) {
            return Ok(());
        }
        let kept = self.messages.iter().filter(|(_, steps)| is_kept(steps));
        let kept = kept
            .map(|(message, steps)| (message.clone(), steps.clone()))
            .collect();
        self.rewrite(kept)
    }

    /// Writes the file anew with `messages` alone, and holds them once it stands.
    fn rewrite(
        &mut self,
        messages: BTreeMap<ChatMessage, Vec<ChatRecord>>,
    ) -> Result<(), BookError> {
        // Whole messages in the order they were heard: a clock set back would part the steps of one.
        let mut whole: Vec<&Vec<ChatRecord>> = messages.values().collect();
        whole.sort_by_key(|steps| steps.first().map(|heard| heard.at));
        let write = || -> io::Result<File> {
            let mut text = String::new();
            for record in whole.into_iter().flatten() {
                text.push_str(&serde_json::to_string(record)?);
                text.push('\n');
            }
            let spare = Book::spare(&self.path);
            Book::cleared(&spare)?;
            let mut file = Book::options().create_new(true).open(&spare)?;
            file.write_all(text.as_bytes())
                .and_then(|()| file.sync_all())
                .and_then(|()| fs::rename(&spare, &self.path))
                .inspect_err(|_| drop(fs::remove_file(&spare)))?;
            Ok(file)
        };
        self.file = write().map_err(|source| self.disk(source))?;
        self.messages = messages;
        // Before this the old file can come back after a power cut.
        self.folder
            .file()
            .sync_all()
            .map_err(|source| self.disk(source))
    }
}
