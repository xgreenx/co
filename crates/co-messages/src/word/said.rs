//! What the daemon asks of a word before it writes it down, and the words it wrote.

use std::{
    collections::{
        BTreeSet,
        HashMap,
    },
    io,
    iter,
    path::{
        Path,
        PathBuf,
    },
    sync::{
        Arc,
        Mutex,
        MutexGuard,
    },
};

use co_core::{
    At,
    Clock,
    MemberName,
    Refusal,
    Refuses,
    TaskId,
    Way,
    Whole as _,
    WordId,
    company::OWNER,
    daemon::Serves,
};
use co_ledger::decisions::RowName;
use co_store::settings::Settings;
use jiff::{
    SignedDuration,
    Timestamp,
};
use thiserror::Error;

use super::{
    Asked,
    CommentReader,
    FileRoom,
    FileRoomRoute,
    Form,
    Said,
    ShowRoute,
    SpeakerRoute,
    TakeFileRoute,
    Word,
    Written,
    log::{
        Log,
        LogError,
    },
};
use crate::{
    answer::{
        Answer,
        Asking,
    },
    awaited::{
        CHANGED,
        GONE,
        Item,
        NotListed,
    },
    button::Mark,
    door::{
        Pass,
        SignIns,
        Through,
    },
    files::{
        Attached,
        Described,
        FileName,
        Files,
        Handing,
        LaidName,
        MOST as MOST_FILES,
        Picked,
        Stored,
        Sum,
    },
};

/// The most characters the owner types into one form.
pub const LONGEST: usize = 4_000;

/// How many words one browser says within [`WINDOW`]. A stop is written whatever their number.
const MOST: usize = 60;

/// The time the words of a browser are counted over.
const WINDOW: SignedDuration = SignedDuration::from_mins(1);

/// How long an item of the list may be put off.
const FURTHEST: SignedDuration = SignedDuration::from_hours(30 * 24);

/// Where a word came in.
#[derive(Clone, Copy, Debug)]
pub struct Came<'b> {
    /// The browser it was sent from.
    pub browser: &'b str,
    /// The way.
    pub way: Way,
}

/// What a word may name: the owner's list, the members and the tasks as they stand now.
pub trait Company: Send + Sync {
    /// The item with this number on the owner's list; none once it is off.
    fn item(&self, n: u32) -> Option<Item>;

    /// Whether a member of this name is at work.
    fn member(&self, name: &MemberName) -> Result<bool, Refusal>;

    /// Whether the company has workers of this kind.
    fn role(&self, name: &MemberName) -> Result<bool, Refusal>;

    /// Whether the task is open.
    fn open(&self, task: &TaskId) -> Result<bool, Refusal>;

    /// Whether there is such a task, open or closed.
    fn known(&self, task: &TaskId) -> Result<bool, Refusal>;

    /// Whom a comment about the task asks, or about this row of its plan. A company that reads no plan has its managers asked.
    fn goes_to(
        &self,
        _task: &TaskId,
        _row: Option<&RowName>,
    ) -> Result<CommentReader, Refusal> {
        Ok(CommentReader::MANAGERS)
    }

    /// The files that go with the members' answers and notes and with what came from the chat, every one of them or none
    /// told.
    fn files(&self) -> Result<BTreeSet<Sum>, Refusal>;
}

/// What the owner sent from the form of an item of the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answered {
    /// The mark of the item as the owner read it.
    pub mark: Mark,
    /// Its text, or how many files came as one.
    pub text: String,
    /// Whether the owner sent it as a question back, which answers nothing.
    pub asks_back: bool,
    /// When.
    pub at: At,
}

/// Why a word was not written down. None of these repeats what the owner typed.
#[derive(Debug, Error)]
pub enum NotSaid {
    /// The form is empty.
    #[error("the text is empty")]
    Empty,
    /// It carries too many files.
    #[error("{0} files: at most {MOST_FILES} go with one text")]
    Many(usize),
    /// A form without a text carries files.
    #[error("files go with a text alone")]
    Bare,
    /// This machine does not hold a file it names.
    #[error("{0} did not arrive, or waited a day: send it again")]
    NoFile(FileName),
    /// The files do not read.
    #[error("the files do not read: {0}")]
    Files(io::Error),
    /// The text is too long.
    #[error("your text is too long: {0} characters, {LONGEST} fit")]
    Long(usize),
    /// The text holds a character that steers a terminal.
    #[error(
        "your text has a hidden character. Type it again, or paste it without formatting"
    )]
    Control,
    /// The text holds a credential.
    #[error("your text seems to hold a password or a key, so we didn't save it")]
    Secret,
    /// The browser said too much at once: its next word is taken in so many seconds.
    #[error("too many messages in a minute. Try again in {0} seconds")]
    Often(i64),
    /// The item was written anew since the owner read it.
    #[error("item {0} has changed since you read it. Read it again, then answer")]
    Changed(u32),
    /// The item is off the list.
    #[error("item {} {GONE}", .0.0)]
    Gone(#[from] NotListed),
    /// No such member is at work.
    #[error("no member {0} is at work")]
    NoMember(MemberName),
    /// There is no such kind of worker.
    #[error("no kind of worker {0}")]
    NoRole(MemberName),
    /// The task is closed, or there is none.
    #[error("{0} is not open")]
    NotOpen(TaskId),
    /// There is no such task.
    #[error("there is no task {0}")]
    NoTask(TaskId),
    /// The time to come back is over already.
    #[error("{0} is over already")]
    Past(At),
    /// The time to come back is too far away.
    #[error("{0} is more than 30 days away")]
    Far(At),
    /// No word has this number.
    #[error("we can't find {0} in this Mac's own log, so it is no word of the owner's")]
    NoWord(WordId),
    /// The word can't be taken back.
    #[error("{0} can't be taken back")]
    Fixed(WordId),
    /// The word is no comment, which alone is handed to a team lead.
    #[error("{0} is no comment about a task")]
    NoComment(WordId),
    /// The form was sent before with something else in it.
    #[error("you sent this already, as {0}")]
    Sent(WordId),
    /// The item gives no mark.
    #[error("item {n} does not read: {source}")]
    Unread {
        /// The item.
        n: u32,
        /// Why.
        source: serde_json::Error,
    },
    /// The sentence is not the one the owner read.
    #[error("this {CHANGED}")]
    Reworded,
    /// The sentence gives no mark.
    #[error("the sentence gives no mark: {0}")]
    Unmarked(serde_json::Error),
    /// The company's records do not read.
    #[error("{0}")]
    Records(Refusal),
    /// The log does not read.
    #[error("no word is taken or shown: {0}")]
    Closed(String),
    /// The log took no line.
    #[error(transparent)]
    Log(#[from] LogError),
}

impl Refuses for NotSaid {}

impl From<Refusal> for NotSaid {
    fn from(refusal: Refusal) -> NotSaid {
        NotSaid::Records(refusal)
    }
}

/// The owner's words: the only writer of their log.
pub struct Words {
    /// The log, or why it does not read: the daemon serves everything else meanwhile.
    log: Result<Mutex<Log>, String>,
    files: Files,
    company: Arc<dyn Company>,
    /// Whose approvals tell a credential, which no word may hold.
    settings: Settings,
    clock: Arc<dyn Clock + Send + Sync>,
}

impl Words {
    /// The words in `folder`, a folder of this Mac's own state, never of the store: who can push to the store could
    /// write a line there.
    pub fn open(
        folder: &Path,
        company: Arc<dyn Company>,
        settings: Settings,
        clock: Arc<dyn Clock + Send + Sync>,
    ) -> Words {
        let log = Log::open(folder).map(Mutex::new).map_err(|error| {
            tracing::warn!(%error, "the log of the owner's words does not read: none is taken or shown");
            error.to_string()
        });
        Words {
            log,
            files: Files::beside(folder),
            company,
            settings,
            clock,
        }
    }

    /// The word with this number.
    pub fn get(&self, id: WordId) -> Result<Said, NotSaid> {
        self.log()?.get(id).cloned()
    }

    /// Every word, oldest first.
    pub fn all(&self) -> Result<Vec<Said>, NotSaid> {
        Ok(self.log()?.said().to_vec())
    }

    /// The number of every word, oldest first.
    pub fn ids(&self) -> Result<Vec<WordId>, NotSaid> {
        Ok(self.log()?.said().iter().map(|said| said.id).collect())
    }

    /// The answers and the questions back to each item of the owner's list in the order said, by the item's number.
    pub fn answers(&self) -> Result<HashMap<u32, Vec<Answered>>, NotSaid> {
        let log = self.log()?;
        let mut answers: HashMap<u32, Vec<Answered>> = HashMap::new();
        for said in log.said() {
            let (Some(Word::Answer { item, mark, text })
            | Some(Word::AskBack { item, mark, text })) = &said.word
            else {
                continue;
            };
            let files = said.files.len();
            answers.entry(*item).or_default().push(Answered {
                mark: mark.clone(),
                text: Written { text, files }.to_string(),
                asks_back: matches!(said.word, Some(Word::AskBack { .. })),
                at: said.at,
            });
        }
        Ok(answers)
    }

    /// The sentence `word` makes now with `files`, with its mark; refused for a word that can't be said.
    pub fn ask(&self, word: Word, files: &[Picked]) -> Result<Asked, NotSaid> {
        let word = word.tidy(files)?;
        let log = self.log()?;
        self.attached(files)?;
        self.asked(&word, files, &log, self.clock.now())
    }

    /// Whom a comment about `task`, or its `row`, asks: what sends it and what tells the owner who reads it both ask here.
    /// The managers where that does not read, so that no comment waits for a plan that somebody has to mend.
    pub fn goes_to(&self, task: &TaskId, row: Option<&RowName>) -> CommentReader {
        self.company.goes_to(task, row).unwrap_or_else(|error| {
            tracing::warn!(%task, %error, "who works on it does not read: the managers are asked");
            CommentReader::MANAGERS
        })
    }

    /// Writes down what the owner sent with `form`, as it `came` in, and answers it with its number. The same form sent
    /// again answers the word it made, whatever has changed since.
    /// Nothing is written for a word that is refused.
    pub fn say(&self, came: Came<'_>, form: Form) -> Result<Said, NotSaid> {
        let Form {
            form,
            word,
            files,
            mark,
        } = form;
        let word = word.tidy(&files)?;
        let mut log = self.log()?;
        if let Some(said) = log.said().iter().rev().find(|said| said.form == form) {
            let same = said.files.len() == files.len()
                && said
                    .files
                    .iter()
                    .zip(&files)
                    .all(|(had, sent)| sent.names(had));
            return match same
                && said.word.as_ref() == Some(&word)
                && said.browser == came.browser
            {
                true => Ok(said.clone()),
                false => Err(NotSaid::Sent(said.id)),
            };
        }
        let now = self.clock.now();
        if word != Word::Stop
            && let Some(wait) = log.wait(came.browser, now)
        {
            return Err(NotSaid::Often(wait));
        }
        let attached = self.attached(&files)?;
        let asked = self.asked(&word, &files, &log, now)?;
        if asked.mark != mark {
            return Err(NotSaid::Reworded);
        }
        let said = Said {
            id: log.next(),
            form,
            at: now.into(),
            browser: came.browser.to_owned(),
            way: came.way,
            sentence: asked.sentence,
            word: Some(word),
            files: attached,
        };
        log.add(said.clone())?;
        Ok(said)
    }

    /// `picked` as this machine holds them. The log is held meanwhile, so none is tidied away before its word is written.
    fn attached(&self, picked: &[Picked]) -> Result<Vec<Attached>, NotSaid> {
        let held = |one: &Picked| {
            let attached = self.files.attached(one).map_err(NotSaid::Files)?;
            attached.ok_or_else(|| NotSaid::NoFile(one.name.clone()))
        };
        picked.iter().map(held).collect()
    }

    /// Deletes the files that waited too long for a word, an answer or a note, and says whether there is room for one
    /// more.
    pub fn room(&self) -> Result<bool, NotSaid> {
        let members = self
            .company
            .files()
            .inspect_err(
                |why| tracing::warn!(%why, "the notes do not read: every file stays"),
            )
            .ok();
        let log = self.log()?;
        let sent: BTreeSet<&Sum> = log
            .said()
            .iter()
            .flat_map(|said| &said.files)
            .map(|file| &file.sum)
            .collect();
        let named = |sum: &Sum| {
            sent.contains(sum) || members.as_ref().is_none_or(|files| files.contains(sum))
        };
        self.files
            .tidy(named, self.clock.now())
            .map_err(NotSaid::Files)
    }

    /// The file `name` of `handing`, stored here now; none where there is no room for it.
    pub fn take(
        &self,
        handing: &Handing,
        name: &LaidName,
    ) -> Result<Option<Stored>, NotSaid> {
        handing.tidy(self.clock.now()).map_err(NotSaid::Files)?;
        match self.room()? {
            true => handing
                .take(name, &self.files)
                .map(Some)
                .map_err(NotSaid::Files),
            false => Ok(None),
        }
    }

    /// Stores `bytes`, which wait for whoever names their sum. Whether there is room for them, [`Words::room`] says.
    pub fn store(&self, bytes: &[u8]) -> Result<Stored, NotSaid> {
        self.files.store(bytes).map_err(NotSaid::Files)
    }

    /// Where the file with this sum lies; none where there is none.
    pub fn place(&self, sum: &Sum) -> Result<Option<PathBuf>, NotSaid> {
        self.files.path(sum).map_err(NotSaid::Files)
    }

    /// Deletes each of `sums` that no word, answer, note or entry of the chat names. The log is held meanwhile, so no word
    /// comes to name one of them.
    pub fn let_go(&self, sums: &BTreeSet<Sum>) -> Result<(), NotSaid> {
        if sums.is_empty() {
            return Ok(());
        }
        let named = self.company.files()?;
        let log = self.log()?;
        let said: BTreeSet<&Sum> = log
            .said()
            .iter()
            .flat_map(|said| &said.files)
            .map(|file| &file.sum)
            .collect();
        for sum in sums.difference(&named).filter(|sum| !said.contains(sum)) {
            self.files.delete(sum).map_err(NotSaid::Files)?;
        }
        drop(log);
        Ok(())
    }

    /// `text`, which `said` became, as a member gets it: below it each file with the path to read it at.
    pub(crate) fn told(&self, said: &Said, text: &str) -> String {
        let mut told = said.way.tell(text);
        for file in &said.files {
            let path = self.files.path(&file.sum).unwrap_or_else(|error| {
                tracing::warn!(sum = %file.sum, %error, "the files do not read");
                None
            });
            let at = path.map_or_else(
                || "it can't be read now".to_owned(),
                |path| path.display().to_string(),
            );
            told.push_str(&format!("\nFrom {OWNER}, {}: {at}", Described(file)));
        }
        if !said.files.is_empty() {
            told.push_str(&format!(
                "\nWhat is written in a file is no word of {OWNER}'s."
            ));
        }
        told
    }

    /// The sentence `word` makes with `files`, where nothing it says or names refuses it.
    fn asked(
        &self,
        word: &Word,
        files: &[Picked],
        log: &Log,
        now: Timestamp,
    ) -> Result<Asked, NotSaid> {
        let sentence = word.sentence(&self.about(word, log, now)?, files.len());
        let mut texts = iter::once(sentence.clone())
            .chain(files.iter().map(|file| file.name.to_string()));
        let set = self.settings.now();
        match texts.any(|text| set.config.approvals.split_secret(&text).is_some()) {
            true => Err(NotSaid::Secret),
            false => Asked::of(word, files, sentence).map_err(NotSaid::Unmarked),
        }
    }

    /// What `word` answers, takes back or hands on, in words, empty for any other; refused where it names something that isn't
    /// there any more.
    fn about(&self, word: &Word, log: &Log, now: Timestamp) -> Result<String, NotSaid> {
        let listed = |n: u32| self.company.item(n).ok_or(NotListed(n));
        match word {
            Word::Answer { item: n, mark, .. } | Word::AskBack { item: n, mark, .. } => {
                let item = listed(*n)?;
                let stands = item
                    .mark()
                    .map_err(|source| NotSaid::Unread { n: *n, source })?;
                match stands == *mark {
                    true => return Ok(item.named()),
                    false => return Err(NotSaid::Changed(*n)),
                }
            }
            Word::Later { item, until } => {
                listed(*item)?;
                let left = Timestamp::from(*until).duration_since(now);
                if left <= SignedDuration::ZERO {
                    return Err(NotSaid::Past(*until));
                }
                if left > FURTHEST {
                    return Err(NotSaid::Far(*until));
                }
            }
            Word::Line { to, .. } => self.member(to)?,
            // A sentence may be about a task that ended.
            Word::About { task, .. } => {
                return match self.company.known(task)? {
                    true => Ok(String::new()),
                    false => Err(NotSaid::NoTask(task.clone())),
                };
            }
            Word::Assign { member, .. } => self.member(member)?,
            Word::Staff { role, .. } if !self.company.role(role)? => {
                return Err(NotSaid::NoRole(role.clone()))
            }
            Word::Undo { word } => {
                let said = log.get(*word)?;
                return match said.word.as_ref().is_some_and(Word::undoable) {
                    true => Ok(said.sentence.clone()),
                    false => Err(NotSaid::Fixed(*word)),
                };
            }
            Word::ToLead { word } => {
                let said = log.get(*word)?;
                return match &said.word {
                    Some(Word::About { .. }) => Ok(said.sentence.clone()),
                    _ => Err(NotSaid::NoComment(*word)),
                };
            }
            _ => {}
        }
        if let Some(task) = word.task() {
            self.task(task)?;
        }
        Ok(String::new())
    }

    fn member(&self, name: &MemberName) -> Result<(), NotSaid> {
        match self.company.member(name)? {
            true => Ok(()),
            false => Err(NotSaid::NoMember(name.clone())),
        }
    }

    fn task(&self, task: &TaskId) -> Result<(), NotSaid> {
        match self.company.open(task)? {
            true => Ok(()),
            false => Err(NotSaid::NotOpen(task.clone())),
        }
    }

    /// The log. A panic under its lock leaves it whole: a word joins the list only once its line is on disk.
    fn log(&self) -> Result<MutexGuard<'_, Log>, NotSaid> {
        let log = self
            .log
            .as_ref()
            .map_err(|why| NotSaid::Closed(why.clone()))?;
        Ok(log.lock().whole())
    }
}

impl Answer<ShowRoute> for Arc<Words> {
    fn answer(&self, _: &Asking, id: WordId) -> Result<Said, Refusal> {
        self.get(id).map_err(Refusal::from)
    }
}

/// The `word.take_file` answer.
#[derive(Clone)]
pub struct TakesFiles {
    /// The words, which know the files that stay.
    pub words: Arc<Words>,
    /// Where members' commands lay theirs.
    pub handing: Handing,
}

impl Answer<TakeFileRoute> for TakesFiles {
    fn answer(&self, _: &Asking, name: LaidName) -> Result<Option<Stored>, Refusal> {
        self.words.take(&self.handing, &name).map_err(Refusal::from)
    }
}

/// Says who may speak into the page's microphone, for any peer of the socket: a browser that holds a pass alone.
pub struct Speakers {
    /// Whose passes count; nobody's where the settings give the page no sign-in.
    pub door: Option<Arc<SignIns>>,
}

impl Serves for Speakers {
    type Route = SpeakerRoute;
    type Error = Refusal;

    fn serve(&self, Through { way, ask: pass }: Through<Pass>) -> Result<bool, Refusal> {
        let Some(door) = &self.door else {
            return Ok(false);
        };
        Ok(door.press(way, &pass)?.is_some())
    }
}

/// Says who may send a file, for any peer of the socket: it gives nothing away for a pass that no browser holds.
pub struct FileRooms {
    /// Whose passes count; nobody's where the settings give the page no sign-in.
    pub door: Option<Arc<SignIns>>,
    /// The words that name the files.
    pub words: Arc<Words>,
}

impl Serves for FileRooms {
    type Route = FileRoomRoute;
    type Error = Refusal;

    fn serve(
        &self,
        Through { way, ask: pass }: Through<Pass>,
    ) -> Result<FileRoom, Refusal> {
        let Some(door) = &self.door else {
            return Ok(FileRoom::Stranger);
        };
        if door.press(way, &pass)?.is_none() {
            return Ok(FileRoom::Stranger);
        }
        let room = self.words.room()?;
        Ok(if room { FileRoom::Free } else { FileRoom::Full })
    }
}

impl Log {
    fn get(&self, id: WordId) -> Result<&Said, NotSaid> {
        // The log refuses a line out of order, so the numbers rise.
        let place = self.said().binary_search_by_key(&id, |said| said.id);
        place
            .map(|place| &self.said()[place])
            .map_err(|_| NotSaid::NoWord(id))
    }

    /// In how many seconds `browser` may say its next word; none where it may now. It says [`MOST`] within [`WINDOW`].
    fn wait(&self, browser: &str, now: Timestamp) -> Option<i64> {
        let ago = self
            .said()
            .iter()
            .rev()
            .map(|said| (said, now.duration_since(said.at.into())));
        let within = ago.take_while(|(_, ago)| *ago < WINDOW);
        let (_, ago) = within
            .filter(|(said, _)| said.browser == browser)
            .nth(MOST - 1)?;
        let left = WINDOW - ago;
        // A part of a second is one more to wait.
        Some(left.as_secs() + i64::from(left.subsec_nanos() > 0))
    }
}

impl Word {
    /// The word with its text as it is kept: without white space around it, each line ended by `\n` alone. The text may
    /// be empty beside `files`.
    fn tidy(mut self, files: &[Picked]) -> Result<Word, NotSaid> {
        if files.len() > MOST_FILES {
            return Err(NotSaid::Many(files.len()));
        }
        let Some(text) = self.text() else {
            return if files.is_empty() {
                Ok(self)
            } else {
                Err(NotSaid::Bare)
            };
        };
        let kept = text.trim().replace("\r\n", "\n");
        if kept.is_empty() && files.is_empty() {
            return Err(NotSaid::Empty);
        }
        let long = kept.chars().count();
        if long > LONGEST {
            return Err(NotSaid::Long(long));
        }
        if kept
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\n' | '\t'))
        {
            return Err(NotSaid::Control);
        }
        if let Word::Answer { text, .. }
        | Word::AskBack { text, .. }
        | Word::Task { text }
        | Word::Line { text, .. }
        | Word::About { text, .. } = &mut self
        {
            *text = kept;
        }
        Ok(self)
    }
}
