//! The messages log as the daemon keeps it: a folder it alone appends to, and what it folded from it, each member's
//! inbox and the last messages sent. The history it started from sits in `0001.jsonl` as the tasks branch held it; its
//! own file starts with the genesis line, and each of its lines carries a hash chained to the line before, so a line
//! edited, added or removed outside the daemon stops the next start at that line. The chain has no key: a writer that
//! recomputes it from the edited line on passes, and keeping other writers out of the folder is what stops one.

mod merging;
mod running;

pub use running::{
    AskedResearch,
    Runners,
};

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
        HashMap,
        HashSet,
    },
    fmt,
    fs::{
        self,
        File,
        OpenOptions,
    },
    io::{
        self,
        BufRead,
        BufReader,
        Read as _,
        Write as _,
    },
    iter,
    os::unix::fs::FileExt as _,
    path::{
        Path,
        PathBuf,
    },
    sync::{
        Arc,
        Mutex,
    },
};

use crate::{
    messages::{
        Came,
        TakenOff,
        WatcherNotice,
    },
    msg::acted::Named,
};
use co_core::{
    At,
    ChatTaskId,
    PullRequestRef,
    QuestionId,
    Refuses,
    RunRef,
    Sha,
    TaskId,
    WATCHER,
    WordId,
    details::Details,
};
use co_github::{
    Act,
    RunStand,
};
use co_store::{
    Need,
    action::Action,
    by_id::ById,
    order::Subtask,
    store::CURRENT,
};
use co_sys::{
    FileLock,
    OwnFolder as _,
};

use memchr::memmem::Finder;
use serde::{
    Deserialize,
    Serialize,
};
use sha2::{
    Digest,
    Sha256,
};
use thiserror::Error;

use super::{
    ended::{
        EndedBy,
        EndedItem,
    },
    inbox::{
        Ask,
        Inbox,
        Mail,
    },
    lately::Lately,
    lists::KeptList,
    orders::Orders,
    presses::{
        PressedAct,
        Presses,
    },
    questions::{
        Open,
        Questions,
    },
    recent::Recent,
    record::{
        Awaited,
        AwaitedDone,
        AwaitedJoined,
        AwaitedLater,
        AwaitedRunDone,
        Ending,
        Genesis,
        Imported,
        KindOf,
        MergeLine,
        Merged,
        MessageId,
        Met,
        OrderStarted,
        Parked,
        Read,
        Record,
        RunEnded,
        RunEnding,
        Sent,
        Settled,
        Settling,
        Switch,
        Until,
        Wake,
    },
    self_merges::SelfMerges,
    shown::{
        DecisionsShown,
        ShownTo,
        WideMark,
    },
    stops::Stops,
    taken::{
        Marks,
        Taken,
    },
    traffic::Traffic,
};
use crate::{
    awaited::{
        Item,
        NotListed,
    },
    envelope::Seq,
    files::Sum,
    msg::decisions::LogEnd,
    queue::ReviewAsk,
};

/// The genesis line, written whole before it becomes the daemon's file.
const GENESIS: &str = "genesis.jsonl";
/// The history the daemon started from, as the tasks branch held it.
const HISTORY: &str = "0001.jsonl";
/// The file two starts at once take turns on, so the second finds the first's log and is refused.
const START_LOCK: &str = "start.lock";
/// What ends each line of the daemon's own file before its closing brace: the chain's key, then its value in hex.
const CHAIN_KEY: &str = ", \"chain\": \"";
/// How long a chain's value is in hex.
const CHAIN_HEX: usize = 64;
/// How long the chain's part of a line is, from its key to the line's closing brace.
const CHAIN_PART: usize = CHAIN_KEY.len() + CHAIN_HEX + "\"}".len();
/// How much of a file a read from its end holds at a time, in bytes.
const BLOCK: u64 = 1 << 20;

/// The messages log and every member's part of it.
#[derive(Debug)]
pub struct Mailroom {
    /// The daemon's own file.
    own: LogFile,
    /// How much of that file is folded in: whole lines, each synced.
    end: u64,
    /// Where an append writes, under the writers' lock.
    tail: Arc<Mutex<Tail>>,
    index: Index,
    /// Whose chat runs each action now, as the staff log and the tasks say. No line of this log tells it.
    runners: Runners,
    /// The staff log as far as `runners` was read from it; none before the first reading that held all of them.
    staff: Option<LogEnd>,
    /// How often that changed for an action with mail that is unread or open.
    turns: u64,
}

/// The log the daemon starts from: the messages of the company's store, read in order, at one commit of its tasks
/// branch.
#[derive(Clone, Debug)]
pub struct History {
    /// The commit of the tasks branch they were read at.
    pub tasks: String,
    /// The log, as the store reads it: older files first, each line once.
    pub log: Vec<u8>,
}

/// A log the daemon cannot serve from.
#[derive(Debug, Error)]
pub enum MailroomError {
    /// Another process holds the mailroom's writer lock: a second daemon of the store.
    #[error("{path}: another co daemon writes this mailroom")]
    Held {
        /// The lock file.
        path: PathBuf,
    },
    /// A file of the log could not be read or written.
    #[error("{path}: {source}")]
    Io {
        /// The file.
        path: PathBuf,
        /// Why.
        source: io::Error,
    },
    /// A line is no record this co reads.
    #[error("{path} line {line}: {source}")]
    Line {
        /// The file.
        path: PathBuf,
        /// Its number, from 1.
        line: usize,
        /// Why.
        source: serde_json::Error,
    },
    /// A message's line is not the one the daemon read: some hand edited it or cut the file short since.
    #[error(
        "{path} line {line}: not the line the daemon read; a line was edited or cut outside the daemon"
    )]
    Rewritten {
        /// The file.
        path: PathBuf,
        /// Its number, from 1.
        line: usize,
    },
    /// A line's chain is not the hash of the line before it and itself: some hand edited, added or removed a line.
    #[error(
        "{path} line {line}: the hash chain breaks here; a line was edited, added or removed outside the daemon"
    )]
    Broken {
        /// The file.
        path: PathBuf,
        /// Its number, from 1.
        line: usize,
    },
    /// The daemon's file is not the length this mailroom wrote: a failed write it could not cut off, or another
    /// writer. A line appended now would join the torn one, so nothing is until a start moves the tail aside.
    #[error(
        "{path}: holds {found} bytes, not the {wrote} this daemon wrote; restart it to move the torn tail aside"
    )]
    Length {
        /// The file.
        path: PathBuf,
        /// The bytes this mailroom wrote.
        wrote: u64,
        /// The bytes the file holds.
        found: u64,
    },
    /// The daemon's file starts with no genesis line.
    #[error("{path}: the first line is no genesis line")]
    NoGenesis {
        /// The file.
        path: PathBuf,
    },
    /// The history differs from the one the genesis line names.
    #[error("{path}: the history differs from the one its genesis line names")]
    History {
        /// The history's file.
        path: PathBuf,
    },
    /// The daemon's folder already holds a log, which a start would overwrite.
    #[error("{path}: a log is already there")]
    Started {
        /// The folder.
        path: PathBuf,
    },
    /// A record could not be written as a line.
    #[error("a record is no line: {0}")]
    Json(#[from] serde_json::Error),
    /// A message the daemon appends under an id below [`MessageId::DAEMON`], the range of the lines Python logged.
    #[error(
        "message {id} is below {}, the daemon's first message id",
        MessageId::DAEMON
    )]
    BelowFloor {
        /// The id.
        id: MessageId,
    },
    /// A message the daemon appends under an id the mailroom holds already.
    #[error("message {id} is taken")]
    Taken {
        /// The id.
        id: MessageId,
    },
    /// A switch on of the ask gate while it stands.
    #[error("the ask gate stands since {since} already")]
    Gated {
        /// Since when.
        since: At,
    },
    /// A switch off of the ask gate while it does not stand.
    #[error("the ask gate does not stand")]
    Ungated,
    /// A record of a kind no append adds: a start writes the genesis line, and an earlier co the imported lines and
    /// the meetings.
    #[error("a {kind} record is not appended: only a start or an earlier co writes one")]
    NoAppend {
        /// The record's kind.
        kind: &'static str,
    },
    /// A line of the store's log is a kind only the daemon's own file holds.
    #[error("the store's log holds a {kind} line, which only the daemon writes")]
    ImportKind {
        /// The line's kind.
        kind: &'static str,
    },
}

impl Refuses for MailroomError {}

impl Mailroom {
    /// Starts the log in `folder` from `history`: the history's file, then the daemon's own file with its genesis line
    /// at `at`. Refused where a log is already. Each file is on disk before the next is written, and the daemon's
    /// file appears with its genesis line whole, so a start that stops anywhere leaves no log, or a log that opens.
    /// Starts take turns on the folder's lock, so two at once never mix their files.
    pub fn start(
        folder: &Path,
        history: &History,
        at: At,
    ) -> Result<Mailroom, MailroomError> {
        let started = || MailroomError::Started {
            path: folder.to_owned(),
        };
        let in_folder = |source| MailroomError::Io {
            path: folder.to_owned(),
            source,
        };
        folder.make_own().map_err(in_folder)?;
        let turn = FileLock::open(&folder.join(START_LOCK)).map_err(in_folder)?;
        let own = LogFile::of(folder, CURRENT);
        if own.path.exists() {
            return Err(started());
        }
        LogFile::of(folder, HISTORY).create(&history.log)?;
        let genesis = Record::Genesis(Genesis {
            at,
            tasks: history.tasks.clone(),
            history: hex::encode(Sha256::digest(&history.log)),
        });
        let (line, _) = Chain::START.seal(&genesis)?;
        let first = LogFile::of(folder, GENESIS);
        first.create(line.as_bytes())?;
        // A link, unlike a rename, refuses to replace a log another start put there meanwhile.
        match fs::hard_link(&first.path, &own.path) {
            Err(source) if source.kind() == io::ErrorKind::AlreadyExists => {
                return Err(started())
            }
            linked => linked.map_err(own.error())?,
        }
        fs::remove_file(&first.path).map_err(first.error())?;
        File::open(folder)
            .and_then(|dir| dir.sync_all())
            .map_err(in_folder)?;
        let room = Mailroom::open(folder);
        drop(turn);
        room
    }

    /// Whether a start in `folder` finished: its log is there to open. A start cut before then left files the next
    /// start writes anew.
    pub fn started(folder: &Path) -> bool {
        LogFile::of(folder, CURRENT).path.exists()
    }

    /// The file the daemon appends to: it grows with every record, a message or a read mark.
    pub fn file(&self) -> &Path {
        &self.own.path
    }

    /// How much of [`Mailroom::file`] is folded in.
    pub fn end(&self) -> u64 {
        self.end
    }

    /// The log in `folder`, its chain checked line by line from the genesis line. A last line without its end, which
    /// the daemon was writing when it stopped and never acknowledged, is moved to a `torn-<length>.txt` file beside the
    /// log, named in a warning, and cut off. A line of a kind this co does not know keeps its place in the chain and
    /// folds into nothing; one warning names each such kind and how many lines it has.
    pub fn open(folder: &Path) -> Result<Mailroom, MailroomError> {
        let mut index = Index::default();
        let history = index.history(&LogFile::of(folder, HISTORY))?;
        let own = LogFile::of(folder, CURRENT);
        let (mut chain, mut lines, mut start) = (Chain::START, 0, 0);
        let end = own.lines(|line, number| {
            chain = chain.follow(line).ok_or_else(|| own.broken(number))?;
            // A record reads no key it does not know, the chain's among them.
            let record = own.record(line, number)?;
            let at = LineAt::of(Part::Own, start, number, line);
            (lines, start) = (number, start + line.len() as u64 + 1);
            if number == 1 {
                match &record {
                    Record::Genesis(genesis) if genesis.history == history => {}
                    Record::Genesis(_) => {
                        return Err(MailroomError::History {
                            path: folder.join(HISTORY),
                        });
                    }
                    _ => return Err(own.no_genesis()),
                }
            }
            match &record {
                Record::Unknown => index.skips(own.kind(line, number)?),
                Record::Imported(imported) => match own.imported(imported, number)? {
                    Record::Unknown => {
                        index.skips(own.kind(imported.line.as_bytes(), number)?)
                    }
                    inner => index.add(&inner, at),
                },
                _ => index.add(&record, at),
            }
            Ok(())
        })?;
        if end == 0 {
            return Err(own.no_genesis());
        }
        if !index.unknown.kinds.is_empty() {
            tracing::warn!(folder = %folder.display(), kinds = %index.unknown, "co daemon: the log holds lines this co skips");
        }
        let file = OpenOptions::new()
            .append(true)
            .open(&own.path)
            .map_err(own.error())?;
        Ok(Mailroom {
            tail: Arc::new(Mutex::new(Tail {
                own: own.clone(),
                file,
                end,
                lines,
                chain,
                #[cfg(feature = "test-helpers")]
                held: None,
            })),
            own,
            end,
            index,
            runners: Runners::default(),
            staff: None,
            turns: 0,
        })
    }

    /// The mailroom with `sync` in place of the file's, for a test that holds an append there.
    #[cfg(feature = "test-helpers")]
    pub fn syncing(
        self,
        sync: impl Fn(&File) -> io::Result<()> + Send + Sync + 'static,
    ) -> Mailroom {
        use co_core::Whole as _;

        let mut tail = self.tail.lock().whole();
        tail.held = Some(HeldSync(Box::new(sync)));
        drop(tail);
        self
    }

    /// Refuses `records` an append may not add: a kind only a start or an earlier co wrote, or an id below the
    /// daemon's range or taken.
    pub(crate) fn allows(&self, records: &[Record]) -> Result<(), MailroomError> {
        let mut ids = HashSet::new();
        for record in records {
            match record {
                Record::Genesis(_) => {
                    return Err(MailroomError::NoAppend { kind: "genesis" })
                }
                Record::Imported(_) => {
                    return Err(MailroomError::NoAppend { kind: "imported" })
                }
                Record::Meeting(_) => {
                    return Err(MailroomError::NoAppend { kind: "meeting" })
                }
                Record::Decided(_) => {
                    return Err(MailroomError::NoAppend { kind: "decided" })
                }
                Record::Unknown => {
                    return Err(MailroomError::NoAppend { kind: "unknown" })
                }
                Record::Sent(sent) if sent.id < MessageId::DAEMON => {
                    return Err(MailroomError::BelowFloor { id: sent.id });
                }
                Record::Sent(sent)
                    if self.index.sent.holds(sent.id) || !ids.insert(sent.id) =>
                {
                    return Err(MailroomError::Taken { id: sent.id });
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// Folds in `records`, which an append wrote and synced where `wrote` says.
    pub(crate) fn fold(&mut self, records: &[Record], wrote: Wrote) {
        for (record, at) in records.iter().zip(wrote.lines) {
            self.index.add(record, at);
        }
        self.end = wrote.end;
    }

    /// The lock one append writes under at a time, taken before the mailroom's.
    pub(crate) fn tail(&self) -> Arc<Mutex<Tail>> {
        Arc::clone(&self.tail)
    }

    /// The id the next message takes: after the highest logged, and never below [`MessageId::DAEMON`], so a log of
    /// Python's messages alone starts there.
    pub fn next_id(&self) -> MessageId {
        self.index
            .highest
            .map_or(MessageId::DAEMON, MessageId::next)
            .max(MessageId::DAEMON)
    }

    /// The ids that the next messages take, in their order.
    pub(crate) fn next_ids(&self) -> impl Iterator<Item = MessageId> + use<> {
        iter::successors(Some(self.next_id()), |id| Some(id.next()))
    }

    /// The messages that log `notices` in one append.
    pub(crate) fn numbered(
        &self,
        notices: impl Iterator<Item = WatcherNotice>,
    ) -> Vec<Record> {
        let numbered = notices.zip(self.next_ids());
        numbered
            .map(|(notice, id)| Record::Sent(notice.sent(id)))
            .collect()
    }

    /// The message `draft` repeats, which a send of it answers with in its place: its sender's latest one to the same
    /// address within [`RESENT`](super::RESENT) before it, as [`Sent::repeats`] tells one.
    pub fn repeated(&self, draft: &Sent) -> Option<&Sent> {
        self.index.recent.repeated(draft)
    }

    /// Every message's moment and id by its sender and its recipients, folded with the log.
    pub fn traffic(&self) -> &Traffic {
        &self.index.traffic
    }

    /// The files that messages name, but for those of a chat: its own record names them, until they are forgotten.
    pub fn files(&self) -> &BTreeSet<Sum> {
        &self.index.files
    }

    /// How many records the log holds, and how often an action with mail went to another chat: it rises with every
    /// record folded, whoever wrote it, and with each such turn.
    pub fn seq(&self) -> Seq {
        Seq(self.index.records + self.turns)
    }

    /// Each member that the log holds something for, itself or by an action that its chat runs, in their keys' order.
    fn members(&self) -> impl Iterator<Item = (&str, Mail<'_>)> {
        let addresses = self.index.inboxes.keys();
        let members: BTreeSet<&str> = addresses
            .filter_map(|address| self.reader(address))
            .collect();
        members
            .into_iter()
            .map(|member| (member, self.inbox(member)))
    }

    /// Each member with unread messages, by its key in the log, in the keys' order.
    pub fn unread(&self) -> Vec<(&str, Mail<'_>)> {
        self.members()
            .filter(|(_, mail)| mail.unread().next().is_some())
            .collect()
    }

    /// Whether the owner's word `word` went out as a message.
    pub fn sent_word(&self, word: WordId) -> bool {
        self.index.traffic.wrote(&word.to_string())
    }

    /// Whether what somebody wrote in a chat went out as the message of `task`.
    pub fn sent_chat(&self, task: ChatTaskId) -> bool {
        self.index.traffic.wrote(&task.to_string())
    }

    /// The highest number under which something from a chat went out as a message; 0 before the first.
    pub fn last_chat(&self) -> u32 {
        let numbers = self
            .index
            .traffic
            .senders()
            .filter_map(|sender| sender.parse().ok());
        numbers.map(|id: ChatTaskId| id.number()).max().unwrap_or(0)
    }

    /// The lines of the messages a word went out as, and of the answers to it.
    pub fn word_lines(&self, word: WordId) -> (Vec<Line>, Vec<Line>) {
        let word = word.to_string();
        let lines = |ids: &mut dyn Iterator<Item = MessageId>| {
            ids.filter_map(|id| self.line(id)).collect()
        };
        let traffic = &self.index.traffic;
        (
            lines(&mut traffic.sent(&word)),
            lines(&mut traffic.reached(&word).into_iter()),
        )
    }

    /// A member's mail: its own, and that of each action its chat runs. For an action's text, what waits there.
    pub fn inbox(&self, member: &str) -> Mail<'_> {
        let addresses = iter::once(member).chain(self.runners.places_of(member));
        let inboxes = addresses.filter_map(|address| self.index.inboxes.get(address));
        Mail(inboxes.collect())
    }

    /// What [`Room::mark_read`](super::room::Room::mark_read) appends: a read for each of `reader`'s unread messages
    /// that `ids` names, and those messages in the order logged. An id of another member's message, of one read already
    /// or of none marks nothing.
    pub(crate) fn marking_read(
        &self,
        reader: &str,
        ids: &[MessageId],
        at: At,
    ) -> (Vec<Record>, Vec<MessageId>) {
        let asked: HashSet<MessageId> = ids.iter().copied().collect();
        let marked: Vec<MessageId> = self
            .inbox(reader)
            .unread()
            .map(|sent| sent.id)
            .filter(|id| asked.contains(id))
            .collect();
        let reads: Vec<Record> = marked
            .iter()
            .map(|&id| {
                Record::Read(Read {
                    id,
                    reader: reader.to_owned(),
                    at,
                })
            })
            .collect();
        (reads, marked)
    }

    /// The log as written so far: what [`Written::messages`] and [`Written::told`] read once the mailroom's lock is
    /// let go. No write changes a byte before this end, so the read needs no lock.
    pub fn written(&self) -> Written {
        Written {
            history: LogFile {
                path: self.own.path.with_file_name(HISTORY),
            },
            own: LogFile {
                path: self.own.path.clone(),
            },
            end: self.end,
            mailed: HashMap::new(),
        }
    }

    /// [`Mailroom::written`], whose reads of `member`'s messages find those that reached it by an action too.
    pub fn written_for(&self, member: &str) -> Written {
        let mailed = self.index.mailed.iter();
        let mailed = mailed.filter(|(id, _)| self.reached(member, **id));
        Written {
            mailed: mailed.map(|(id, action)| (*id, action.clone())).collect(),
            ..self.written()
        }
    }

    /// Message `id`'s line, where the log holds it, read once the mailroom's lock is let go: what `co msg show`
    /// shows. No write changes a byte of it, so the read needs no lock.
    pub fn line(&self, id: MessageId) -> Option<Line> {
        let at = *self.index.sent.get(id)?;
        let path = match at.part {
            Part::History => self.own.path.with_file_name(HISTORY),
            Part::Own => self.own.path.clone(),
        };
        Some(Line {
            file: LogFile { path },
            at,
            id,
        })
    }

    /// The lines of what the watcher sent at `since` or later, each read once the mailroom's lock is let go.
    pub fn watcher_lines(&self, since: At) -> WatcherLines {
        let sent = self.index.traffic.sent_since(WATCHER, since);
        WatcherLines(sent.into_iter().filter_map(|id| self.line(id)).collect())
    }

    /// The marks `sender` is shown at `now` on its messages, in the order logged.
    pub(crate) fn taken(&self, sender: &str, now: At) -> Vec<Taken> {
        self.index.taken.of(sender, now).cloned().collect()
    }

    /// Whether the message `id` asks one of its recipients for an answer: only then can a park wait for its
    /// answer. A notice, an offer, an answer and a message from before the genesis line ask none.
    pub fn asks_answer(&self, id: MessageId) -> bool {
        self.index.asked.contains(&id)
    }

    /// Whether the log holds the message `id`.
    pub fn holds(&self, id: MessageId) -> bool {
        self.index.sent.holds(id)
    }

    /// Whether an ask waits for `pr` to merge or close: one parked until then, or an open merge line naming it.
    pub fn waits_on(&self, pr: &PullRequestRef) -> bool {
        self.index.waiting.contains_key(&Until::Settled(pr.clone()))
            || self.merge_lines(pr).next().is_some()
    }

    /// Each pull request an ask waits on to merge or close, in order, once each.
    pub fn waited(&self) -> Vec<PullRequestRef> {
        let parked = self.index.waiting.keys().filter_map(|until| match until {
            Until::Settled(pr) => Some(pr),
            Until::Answer(_) | Until::Past(_) | Until::Need(_) => None,
        });
        let merging = self
            .index
            .merging
            .keys()
            .filter(|pr| self.merge_lines(pr).next().is_some());
        let prs: BTreeSet<&PullRequestRef> = parked.chain(merging).collect();
        prs.into_iter().cloned().collect()
    }

    /// Whether the owner's list has or had a button that merges or approves `pr` at `head`, but for one that the watcher
    /// took off.
    pub fn was_offered(&self, pr: &PullRequestRef, head: &Sha) -> bool {
        self.index
            .offered
            .get(pr)
            .is_some_and(|heads| heads.contains(head))
    }

    /// The number of the next order of an act on GitHub.
    pub fn next_order(&self) -> u32 {
        self.index.orders.next()
    }

    /// The orders that have no end yet, the oldest first: a stop of the daemon left them so, or they go on now.
    pub fn open_orders(&self) -> impl Iterator<Item = &OrderStarted> {
        self.index.orders.open()
    }

    /// How far `member` was shown the owner's decisions the last time; none before the first.
    pub fn decisions_shown(&self, member: &str) -> Option<&DecisionsShown> {
        self.index.decisions_shown.last(member)
    }

    /// How far `member` was shown the owner's decisions wider than for one task in the conversation that `keeper` keeps; none
    /// where no line tells it.
    pub(crate) fn wide_shown_in(
        &self,
        member: &str,
        keeper: &Action,
    ) -> Option<WideMark> {
        self.index.decisions_shown.wide_in(member, keeper)
    }

    /// How far the conversation of `action`, which `keeper` keeps, holds the owner's decisions wider than for one task, for
    /// `member` who goes on in it; none where nothing was shown there.
    pub(crate) fn wide_shown_at(
        &self,
        member: &str,
        action: &Action,
        keeper: Option<&Action>,
    ) -> Option<WideMark> {
        self.index.decisions_shown.wide_at(member, action, keeper)
    }

    /// Each need an ask is parked until, once each: one that a plan's row can name too.
    pub fn needs(&self) -> impl Iterator<Item = &Need> {
        self.index.waiting.keys().filter_map(|until| match until {
            Until::Need(need) => Some(need),
            Until::Answer(_) | Until::Settled(_) | Until::Past(_) => None,
        })
    }

    /// The review `ask` asks for, by [`Sent::sole_verdict`]. None for an open merge line, which that
    /// pull request's merge answers.
    pub fn review_ask(&self, ask: &Sent) -> Option<ReviewAsk> {
        let pr = ask.sole_verdict()?;
        if self.merge_lines(&pr).any(|line| line.id == ask.id) {
            return None;
        }
        Some(ReviewAsk {
            pr,
            sender: ask.sender.clone(),
        })
    }

    /// What [`Room::settle`](super::room::Room::settle) appends as GitHub read `pr` settled as `how` says at `at`: the
    /// settle when an ask is parked until `pr`, which returns it to its member's queue, or when it closed with an open
    /// merge line naming it, which that ends; the merge, which answers each such line; and the notice that tells each
    /// line's author, of the newest line alone, but for those of `asked`, whom another message tells that the head their
    /// line named merged. Nothing when no ask waits on `pr`.
    pub(crate) fn settling(
        &self,
        pr: &PullRequestRef,
        at: At,
        how: Settling,
        asked: &BTreeSet<String>,
    ) -> Vec<Record> {
        let closed = how == Settling::Closed;
        let lines: BTreeMap<&str, &MergeLine> = self
            .merge_lines(pr)
            .map(|line| (line.by.as_str(), line))
            .collect();
        let mut lines: Vec<&MergeLine> = lines.into_values().collect();
        lines.sort_by_key(|line| line.id);
        let mut records = Vec::new();
        if self.index.waiting.contains_key(&Until::Settled(pr.clone()))
            || closed && !lines.is_empty()
        {
            let pr = pr.clone();
            records.push(Record::Settled(Settled { pr, at, closed }));
        }
        let merge = match how {
            Settling::Merged(Some(merge)) if !lines.is_empty() => merge,
            Settling::Merged(_) => return records,
            Settling::Closed => {
                records.extend(
                    self.numbered(
                        lines
                            .into_iter()
                            .map(|line| self.of_request(line.closed(at), &line.by, pr)),
                    ),
                );
                return records;
            }
        };
        lines.retain(|line| line.sha != merge.head || !asked.contains(&line.by));
        let notices = self.numbered(
            lines
                .into_iter()
                .map(|line| self.of_request(line.merged(&merge, at), &line.by, pr)),
        );
        records.push(Record::Merged(Merged {
            pr: pr.clone(),
            at,
            head: merge.head,
            commit: merge.commit,
        }));
        records.extend(notices);
        records
    }

    /// The word to each member whose parked asks `records` return, once they are folded in: one for all that one event
    /// returned to it, but for those that `records` end. None to a member that brought the event, or that a message
    /// among them reaches and prompts.
    pub(crate) fn returning(&self, records: &[Record]) -> Vec<Record> {
        if self.index.waiting.is_empty() {
            return Vec::new();
        }
        let told = |member: &str| {
            records.iter().any(|record| match record {
                Record::Sent(sent) => {
                    sent.answer
                        && (self.reader(member) == Some(sent.sender.as_str())
                            || sent.to.iter().any(|to| Action::place_of(to) == member)
                                && sent.prompts())
                }
                Record::Taken(taken) => self.reader(member) == Some(taken.by.as_str()),
                _ => false,
            })
        };
        let comes: Vec<(Came, At)> = records
            .iter()
            .flat_map(|record| self.index.comes(record))
            .collect();
        let ended =
            |ask: &MessageId| comes.iter().any(|(came, _)| *came == Came::Answered(*ask));
        let mut returned = BTreeMap::new();
        for (came, at) in &comes {
            let until = came.until();
            for member in self
                .index
                .waiting
                .get(&until)
                .into_iter()
                .flatten()
                .filter(|m| !told(m))
            {
                let mut asks = Mail(self.index.inboxes.get(member).into_iter().collect())
                    .until(&until);
                asks.retain(|ask| !ended(ask));
                returned.entry((member, came)).or_insert((asks, *at));
            }
        }
        let staged = records.iter().filter_map(|record| match record {
            Record::Sent(sent) => Some(sent.id),
            _ => None,
        });
        let last = staged.max();
        let ids = self
            .next_ids()
            .skip_while(|id| last.is_some_and(|last| *id <= last));
        let notices = returned
            .iter()
            .filter(|(_, (asks, _))| !asks.is_empty())
            .map(|((address, came), (asks, at))| {
                let notice = came.returned(&self.written_to(address, asks), asks, *at);
                let inbox = self.index.inboxes.get(*address);
                let ask = asks.first().and_then(|ask| inbox?.ask(*ask));
                let named = ask.map(|ask| match &ask.about {
                    Some(row) => BTreeSet::from([row.clone().into()]),
                    None => Named::in_text(&ask.text),
                });
                // It is back in the queue of that member, whom no lead can answer for.
                match self.piece_on(address, &named.unwrap_or_default(), &[]) {
                    Some(piece) => notice.at_piece(&piece),
                    None => notice,
                }
            });
        notices
            .zip(ids)
            .map(|(notice, id)| Record::Sent(notice.sent(id)))
            .collect()
    }

    /// The tasks' questions.
    pub fn questions(&self) -> &Questions {
        &self.index.questions
    }

    /// The open question that `ask` carries, handed on or not.
    pub fn question_of(&self, ask: MessageId) -> Option<QuestionId> {
        self.index.question_of(ask)
    }

    /// The items on the owner's list, in the order added.
    pub fn awaited_items(&self) -> impl Iterator<Item = &Awaited> {
        self.index.items.values()
    }

    /// The item `n` of the owner's list; none where it is not on it.
    pub fn awaited_item(&self, n: u32) -> Option<&Awaited> {
        self.index.items.get(&n)
    }

    /// The task that the item `n` of the owner's list belongs to, on the list still or not; none for one of the whole
    /// company.
    pub fn task_of_item(&self, n: u32) -> Option<&TaskId> {
        self.index.item_tasks.get(&n)
    }

    /// The items of `task` that left the owner's list, by their numbers.
    pub fn ended_items(&self, task: &TaskId) -> impl Iterator<Item = &EndedItem> {
        let of = move |ended: &&EndedItem| self.task_of_item(ended.item.n) == Some(task);
        self.index.ended.values().filter(of)
    }

    /// The owner's list as it is read, in the order added.
    pub fn items(&self) -> impl Iterator<Item = Item> {
        self.awaited_items().map(|item| self.item(item))
    }

    /// `item` as it is read, with the time it comes back at, where the owner put it off, and the question it asks. Every
    /// [`Item`] of a log is made here, so its mark is the same for whoever asks for it.
    pub fn item(&self, item: &Awaited) -> Item {
        Item {
            n: item.n,
            what: item.what.clone(),
            recommend: item.recommend.clone(),
            link: item.ends(),
            since: item.at,
            details: item.details.clone(),
            button: item.button.clone(),
            until: self.put_off(item.n).last().and_then(|later| later.until),
            question: self
                .questions()
                .on_item(item.n)
                .map(|open| open.question.id),
        }
    }

    /// Each time the owner put item `n` off or took it back, the last one the one that stands; empty for an item the
    /// owner never put off.
    pub fn put_off(&self, n: u32) -> &[AwaitedLater] {
        self.index.later.get(&n).map_or(&[], Vec::as_slice)
    }

    /// When the item `n` of the owner's list was last written, added or anew; none for one off the list.
    pub fn asked_at(&self, n: u32) -> Option<At> {
        let added = self.awaited_item(n)?.at;
        Some(self.index.rewritten.get(&n).copied().unwrap_or(added))
    }

    /// How often the owner's list changed since the log's start, or a hold that may close a button of it: it tells one
    /// state of the list from another, over a restart too.
    pub fn list_changes(&self) -> u64 {
        self.index.list_changes
    }

    /// How many messages went out as a word of the owner's or answer one: it tells one state of
    /// [`Mailroom::word_lines`] from another.
    pub fn word_changes(&self) -> u64 {
        self.index.word_changes
    }

    /// The last press of `item`'s button, as long as the item is on the list or more is to come of the press.
    pub fn press(&self, item: u32) -> Option<&PressedAct> {
        self.index.presses.of(item)
    }

    /// The presses that more is to come of, by their items' numbers.
    pub fn open_presses(&self) -> impl Iterator<Item = &PressedAct> {
        self.index.presses.open()
    }

    /// The lists of buttons that were pressed, in their order: each until it ended and another one is pressed, or one of
    /// its items alone.
    pub fn lists(&self) -> impl Iterator<Item = &KeptList> {
        self.index.lists.values()
    }

    /// The pressed list with the number `n`, as long as [`Mailroom::lists`] has it.
    pub(crate) fn list(&self, n: u32) -> Option<&KeptList> {
        self.index.lists.get(&n)
    }

    /// The number the next pressed list gets.
    pub(crate) fn next_list(&self) -> u32 {
        self.index.last_list.saturating_add(1)
    }

    /// The address of the manager who added `item`, while it is on the owner's list.
    pub(crate) fn adder(&self, item: u32) -> Option<&str> {
        self.awaited_item(item).map(|item| item.by.as_str())
    }

    /// The sessions that hear the answer to `item` beside those it names, while it is on the owner's list.
    pub(crate) fn joined(&self, item: u32) -> impl Iterator<Item = &str> {
        self.index
            .joined
            .get(&item)
            .into_iter()
            .flatten()
            .map(String::as_str)
    }

    /// The sessions that hear how `item` left the owner's list: who added it, then who joined it.
    pub(crate) fn hearers<'a>(
        &'a self,
        item: &'a Awaited,
    ) -> impl Iterator<Item = &'a str> {
        let joined = self.joined(item.n).filter(|member| *member != item.by);
        iter::once(item.by.as_str()).chain(joined)
    }

    /// `notice` of `items`, which one member hears of together, placed by the first of them.
    fn of_first(&self, notice: WatcherNotice, items: &[&Awaited]) -> WatcherNotice {
        match items.first() {
            Some(item) => self.of_item(notice, item),
            None => notice,
        }
    }

    /// The number the next item on the owner's list gets.
    pub(crate) fn next_item(&self) -> u32 {
        self.index.last_item.saturating_add(1)
    }

    /// Refused for the first of `numbers` that no item on the owner's list has.
    pub(crate) fn listed(
        &self,
        numbers: impl IntoIterator<Item = u32>,
    ) -> Result<(), NotListed> {
        match numbers
            .into_iter()
            .find(|n| !self.index.items.contains_key(n))
        {
            Some(n) => Err(NotListed(n)),
            None => Ok(()),
        }
    }

    /// The items on the owner's list that wait on `pr`, in the order added.
    pub fn items_on(&self, pr: &PullRequestRef) -> impl Iterator<Item = &Awaited> {
        self.awaited_items()
            .filter(move |item| item.link.as_ref() == Some(pr))
    }

    /// The members who read that `pr` merged from the end of their item on the owner's list.
    pub fn merge_told(&self, pr: &PullRequestRef) -> impl Iterator<Item = &str> {
        self.index
            .merge_told
            .get(pr)
            .into_iter()
            .flatten()
            .map(String::as_str)
    }

    /// Each workflow run an item on the owner's list waits on, or whose end the managers it was approved for wait to
    /// read.
    pub fn runs(&self) -> BTreeSet<&RunRef> {
        let listed = self
            .awaited_items()
            .filter_map(|item| Some(&item.run.as_ref()?.link));
        listed.chain(self.index.approved_runs.keys()).collect()
    }

    /// What `run`, which stands as `now` at `at`, appends: each item it ends taken off the owner's list, and one message
    /// to each manager who added one and each member who joined it; then, once the run ended, one to each manager who
    /// added an item that an approval took off. An approval's message rides, since the run goes on by itself; its end,
    /// or a rejection, wakes.
    pub(crate) fn run_moved(&self, run: &RunRef, now: &RunStand, at: At) -> Vec<Record> {
        let mut records = Vec::new();
        let mut told: BTreeMap<(&str, RunEnding), Vec<&Awaited>> = BTreeMap::new();
        let mut approved: BTreeSet<&str> = self
            .index
            .approved_runs
            .get(run)
            .into_iter()
            .flatten()
            .map(String::as_str)
            .collect();
        for item in self.awaited_items() {
            let Some(ending) = item
                .run
                .as_ref()
                .filter(|on| on.link == *run)
                .and_then(|on| on.ending(now))
            else {
                continue;
            };
            records.push(Record::AwaitedRunDone(AwaitedRunDone {
                n: item.n,
                at,
                ending: ending.clone(),
            }));
            if matches!(ending, RunEnding::Approved(_)) {
                approved.insert(&item.by);
            }
            for member in self.hearers(item) {
                told.entry((member, ending.clone())).or_default().push(item);
            }
        }
        let mut notices: Vec<WatcherNotice> = told
            .iter()
            .map(|((by, ending), items)| {
                let wake = match ending {
                    RunEnding::Approved(_) => Wake::Ride,
                    RunEnding::Rejected(_) | RunEnding::Ended(_) => Wake::Now,
                };
                let told = TakenOff { by, items }.off(
                    format!("{run} {ending}, seen at {at}"),
                    at,
                    wake,
                );
                self.of_first(told, items)
            })
            .collect();
        if let Some(how) = &now.ended
            && !approved.is_empty()
        {
            records.push(Record::RunEnded(RunEnded {
                run: run.clone(),
                at,
                how: how.to_string(),
            }));
            let by = match now.approved.last() {
                Some(login) => format!(" It {}.", RunEnding::Approved(login.clone())),
                None => String::new(),
            };
            let text = format!(
                "{run} {}, seen at {at}.{by}",
                RunEnding::Ended(how.to_string())
            );
            notices.extend(approved.iter().map(|by| {
                let notice = WatcherNotice::to_member(by, text.clone(), at, Wake::Now);
                self.placed(notice, &BTreeSet::new(), None)
            }));
        }
        records.extend(self.numbered(notices.into_iter()));
        records
    }

    /// What an `ending` of `pr`, which came at `at`, appends: each item waiting on it taken off the owner's list, and
    /// one message to each manager who added one and each member who joined it. An approval ends no item added after it,
    /// nor one whose button merges: that waits for the merge.
    pub(crate) fn ending(
        &self,
        pr: &PullRequestRef,
        ending: &Ending,
        at: At,
    ) -> Vec<Record> {
        let over = |item: &&Awaited| match ending {
            Ending::Approved(_) => {
                item.at <= at && !matches!(item.button, Some(Act::Merge { .. }))
            }
            Ending::Merged(_) | Ending::Closed | Ending::Removed(_) => true,
        };
        let mut records = Vec::new();
        let mut adders: BTreeMap<&str, Vec<&Awaited>> = BTreeMap::new();
        for item in self.items_on(pr).filter(over) {
            records.push(Record::AwaitedDone(AwaitedDone {
                n: item.n,
                at,
                ending: ending.clone(),
            }));
            for member in self.hearers(item) {
                adders.entry(member).or_default().push(item);
            }
        }
        let told = adders.iter().map(|(by, items)| {
            self.of_first(TakenOff { by, items }.ended(pr, ending, at), items)
        });
        records.extend(self.numbered(told));
        records
    }

    /// Each member with asks in its queue, and those asks in the order logged, by member.
    pub fn queues(&self) -> Vec<(&str, Vec<&Sent>)> {
        self.members()
            .map(|(member, mail)| (member, mail.queue().collect::<Vec<&Sent>>()))
            .filter(|(_, asks)| !asks.is_empty())
            .collect()
    }

    /// The asks of `asker`'s that somebody owes it an answer to, one that its reader handed on among them as it was sent;
    /// but for those that carry a question: it tells itself what it is about.
    pub fn awaits(&self, asker: &str) -> BTreeSet<OpenAsk> {
        let open = self.index.inboxes.values().flat_map(Inbox::open);
        open.filter(|ask| self.question_of(ask.sent.id).is_none())
            .filter_map(|ask| match self.index.firsts.get(&ask.sent.id) {
                Some(first) => (first.asker == asker).then(|| first.ask.clone()),
                None => (ask.sent.sender == asker).then(|| OpenAsk::of(&ask.sent)),
            })
            .collect()
    }

    /// Who sent `ask`: of one that its reader handed on, whoever sent it first.
    pub(crate) fn asker<'a>(&'a self, ask: &'a Ask) -> &'a str {
        let first = self.index.firsts.get(&ask.sent.id);
        first.map_or(&ask.sent.sender, |first| &first.asker)
    }

    /// The members whom the ask that carries `question` went to, and whoever works now on an action that it went to.
    pub(crate) fn got(&self, question: &Open) -> Vec<String> {
        let got = question.got.iter();
        got.flat_map(|address| self.reader(address).map(str::to_owned))
            .collect()
    }

    /// The asks of `asker`'s that nobody answered yet, those that lie at an action nobody works on among them, by their
    /// ids.
    pub(crate) fn unanswered(&self, asker: &str) -> BTreeSet<MessageId> {
        let open = self.index.inboxes.values().flat_map(Inbox::open);
        open.filter(|ask| ask.sent.sender == asker)
            .map(|ask| ask.sent.id)
            .collect()
    }

    /// Each open ask with the member that owes its answer, by member.
    pub(crate) fn open_asks(&self) -> Vec<(&str, &Ask)> {
        let mut asks: Vec<(&str, &Ask)> = self
            .members()
            .flat_map(|(member, mail)| mail.open().map(move |ask| (member, ask)))
            .collect();
        asks.sort_by_key(|(member, ask)| (*member, ask.sent.at));
        asks
    }

    /// Each ask that is in a member's hands, with the member and since when, by member and the time it was sent.
    pub fn in_hands(&self) -> impl Iterator<Item = (&str, &Sent, At)> {
        let open = self.open_asks().into_iter();
        open.filter_map(|(member, ask)| Some((member, &ask.sent, ask.in_hands()?)))
    }

    /// Each ask that its member has not read, with the member.
    pub(crate) fn unread_asks(&self) -> impl Iterator<Item = (&str, &Sent)> {
        let unread = self.open_asks().into_iter();
        let unread = unread.filter(|(_, ask)| ask.read.is_none());
        unread.map(|(member, ask)| (member, &ask.sent))
    }

    /// The messages at `since` or later, in the order logged, as far back as
    /// [`TrafficRoute::WINDOW`](crate::traffic::TrafficRoute::WINDOW) before the last one.
    pub(crate) fn lately(&self, since: At) -> Vec<MessageId> {
        self.index.lately.since(since)
    }

    /// Since when the ask gate stands, while it does.
    pub fn gated(&self) -> Option<At> {
        self.index.gate.as_ref().map(|gate| gate.since)
    }

    /// Whether the ask `id` keeps its member's turn from ending: logged while the ask gate stands, and none that rides.
    pub fn gates(&self, id: MessageId) -> bool {
        self.index
            .gate
            .as_ref()
            .is_some_and(|gate| gate.asks.contains(&id))
    }

    /// What turns the ask gate on from `at`, by the manager `by`: the switch, then `notices`, its list of each member's
    /// older asks; refused while it stands.
    pub(crate) fn gating(
        &self,
        by: &str,
        at: At,
        notices: Vec<Sent>,
    ) -> Result<Vec<Record>, MailroomError> {
        if let Some(since) = self.gated() {
            return Err(MailroomError::Gated { since });
        }
        let switch = Record::Gated(Switch {
            by: by.to_owned(),
            at,
        });
        Ok(iter::once(switch)
            .chain(notices.into_iter().map(Record::Sent))
            .collect())
    }

    /// What turns the ask gate off at `at`, by the manager `by`: the switch; refused while it does not stand.
    pub(crate) fn ungating(
        &self,
        by: &str,
        at: At,
    ) -> Result<Vec<Record>, MailroomError> {
        if self.index.gate.is_none() {
            return Err(MailroomError::Ungated);
        }
        Ok(vec![Record::Ungated(Switch {
            by: by.to_owned(),
            at,
        })])
    }

    /// The member of a role a new message goes to: a free one (nothing unread that prompts, nothing read in
    /// its queue) first, else the least loaded, ties to the one whose last message was logged first, by its place in
    /// the log. Ids cannot order them: a Python message imported after a daemon one holds the lower id. A free `spare`
    /// member stands in when none of `members` is free. None with no members.
    pub fn dispatch<'a>(
        &self,
        members: &[&'a str],
        spare: &[&'a str],
    ) -> Option<&'a str> {
        let load = |member: &'a str| {
            let inbox = self.inbox(member);
            (member, (inbox.load(), inbox.place()))
        };
        let free = |(_, (work, _)): &(&str, (usize, Option<u64>))| *work == 0;
        let mut pool: Vec<_> = members.iter().map(|m| load(m)).collect();
        if !pool.iter().any(free) {
            let spares: Vec<_> = spare.iter().map(|m| load(m)).filter(free).collect();
            if !spares.is_empty() {
                pool = spares;
            }
        }
        pool.into_iter()
            .min_by_key(|(_, load)| *load)
            .map(|(m, _)| m)
    }
}

/// The lock one process holds while it writes a mailroom, so the daemon's log has one writer: taken before the
/// mailroom opens, let go when dropped or when the process ends.
#[derive(Debug)]
pub struct Writer {
    _lock: FileLock,
}

impl Writer {
    /// The name of the lock file in the mailroom's folder.
    const LOCK: &str = "writer.lock";

    /// The writer lock of the mailroom in `folder`, or [`MailroomError::Held`] while another process holds it.
    pub fn hold(folder: &Path) -> Result<Writer, MailroomError> {
        let path = folder.join(Self::LOCK);
        let io = |source| MailroomError::Io {
            path: path.clone(),
            source,
        };
        folder.make_own().map_err(io)?;
        match FileLock::try_open(&path).map_err(io)? {
            Some(lock) => Ok(Writer { _lock: lock }),
            None => Err(MailroomError::Held { path }),
        }
    }
}

/// The log's files up to the end the mailroom had written when it was taken, read with no lock held.
#[derive(Debug)]
pub struct Written {
    history: LogFile,
    own: LogFile,
    end: u64,
    /// The messages to actions that reached the member it is read for, each with its action.
    mailed: HashMap<MessageId, String>,
}

impl Written {
    /// Whether `sent` is from `member` or reached it.
    fn opens(&self, sent: &Sent, member: &str) -> bool {
        sent.opens_to(member) || self.mailed.contains_key(&sent.id)
    }

    /// Every message to or from `member`, oldest first: what `co msg inbox --all` shows. Read from the log's files,
    /// since the fold keeps only each member's unread messages.
    pub fn messages(&self, member: &str) -> Result<Vec<Sent>, MailroomError> {
        let mut found = Vec::new();
        self.each(|sent| {
            if self.opens(&sent, member) {
                found.push(sent);
            }
        })?;
        Ok(found)
    }

    /// Runs `each` on the messages to or from `member`, the newest first, one held at a time, until it returns false. It
    /// reads no older part of the log than it needs and checks no line: [`Mailroom::line`] reads one as the fold did.
    pub fn newest_of(
        &self,
        member: &str,
        mut each: impl FnMut(Sent) -> bool,
    ) -> Result<(), MailroomError> {
        let actions: BTreeSet<&str> = self.mailed.values().map(String::as_str).collect();
        let names: Vec<Finder<'_>> =
            iter::once(member).chain(actions).map(Finder::new).collect();
        for (file, end) in [(&self.own, Some(self.end)), (&self.history, None)] {
            let whole = file.back(end, |line| {
                // Most lines are other members', and reading a record costs far more than finding the name.
                if names.iter().all(|name| name.find(line).is_none()) {
                    return Ok(true);
                }
                Ok(match file.logged(line, 0)? {
                    Record::Sent(sent) if self.opens(&sent, member) => each(sent),
                    _ => true,
                })
            });
            match whole {
                Ok(true) => {}
                Ok(false) => break,
                // A read from the start says which line it is.
                Err(error) => return self.each(|_| {}).and(Err(error)),
            }
        }
        Ok(())
    }

    /// Who heard each text the watcher ever sent, from the whole log: whom it went to, each action it lies at, and who read
    /// it there. [`Mailroom::watcher_lines`] has those of late.
    pub fn told(&self) -> Result<HashMap<String, HashSet<String>>, MailroomError> {
        let mut told: HashMap<String, HashSet<String>> = HashMap::new();
        let mut at_actions: HashMap<MessageId, String> = HashMap::new();
        self.records(|record| match record {
            Record::Sent(sent) if sent.sender == WATCHER => {
                if sent.action().is_some() {
                    at_actions.insert(sent.id, sent.text.clone());
                }
                told.entry(sent.text).or_default().extend(sent.to);
            }
            Record::Read(read) => {
                if let Some(text) = at_actions.get(&read.id) {
                    told.entry(text.clone()).or_default().insert(read.reader);
                }
            }
            _ => {}
        })?;
        Ok(told)
    }

    /// Runs `each` on every message of the history, then of the daemon's own file up to `end`, as
    /// [`Written::records`] reads them.
    pub fn each(&self, mut each: impl FnMut(Sent)) -> Result<(), MailroomError> {
        self.records(|record| {
            if let Record::Sent(sent) = record {
                each(sent);
            }
        })
    }

    /// Runs `each` on every record of the history, then of the daemon's own file up to `end`.
    /// Both files are checked as a start checks them before any message is read: the own file's chain line by line,
    /// and the history against the hash its genesis line names, so a line rewritten in place refuses the read. Each
    /// file is read a line at a time, once to check it and once for its records.
    fn records(&self, mut each: impl FnMut(Record)) -> Result<(), MailroomError> {
        self.check()?;
        for (file, end) in [(&self.history, None), (&self.own, Some(self.end))] {
            let mut number = 0;
            file.scan(end, |line| {
                number += 1;
                let line = line.strip_suffix(b"\n").unwrap_or(line);
                if !line.trim_ascii().is_empty() {
                    each(file.logged(line, number)?);
                }
                Ok(true)
            })?;
        }
        Ok(())
    }

    /// Refuses the daemon's file up to `end` where it holds fewer bytes, where its chain breaks, or where its genesis
    /// line names another history than the history file's hash.
    fn check(&self) -> Result<(), MailroomError> {
        let mut chain = Chain::START;
        let mut number = 0;
        let mut named = None;
        let found = self.own.scan(Some(self.end), |line| {
            let line = line.strip_suffix(b"\n").unwrap_or(line);
            if line.is_empty() {
                return Ok(true);
            }
            number += 1;
            chain = chain.follow(line).ok_or_else(|| self.own.broken(number))?;
            if number == 1 {
                match self.own.record(line, number)? {
                    Record::Genesis(genesis) => named = Some(genesis.history),
                    _ => return Err(self.own.no_genesis()),
                }
            }
            Ok(true)
        })?;
        if found < self.end {
            return Err(MailroomError::Length {
                path: self.own.path.clone(),
                wrote: self.end,
                found,
            });
        }
        let Some(named) = named else {
            return Ok(());
        };
        let mut hash = Sha256::new();
        self.history.scan(None, |line| {
            hash.update(line);
            Ok(true)
        })?;
        if named == hex::encode(hash.finalize()) {
            Ok(())
        } else {
            Err(MailroomError::History {
                path: self.history.path.clone(),
            })
        }
    }
}

/// An ask that somebody owes its sender an answer to.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct OpenAsk {
    /// The ask.
    pub id: MessageId,
    /// When it was sent.
    pub at: At,
    /// The row that waits for the answer; none where the ask tells none.
    pub about: Option<Subtask>,
}

impl OpenAsk {
    fn of(sent: &Sent) -> OpenAsk {
        OpenAsk {
            id: sent.id,
            at: sent.at,
            about: sent.about.clone(),
        }
    }
}

/// An ask as it was sent, before its reader handed it on.
#[derive(Clone, Debug)]
struct FirstAsk {
    /// Who sent it.
    asker: String,
    ask: OpenAsk,
}

/// A message's line in the log, read alone: one read of its bytes, checked against the digest the fold took of them.
#[derive(Debug)]
pub struct Line {
    file: LogFile,
    at: LineAt,
    id: MessageId,
}

impl Line {
    /// The message the line holds. A line no longer as the fold read it, edited or cut short since, refuses the read.
    pub fn message(&self) -> Result<Sent, MailroomError> {
        let rewritten = || MailroomError::Rewritten {
            path: self.file.path.clone(),
            line: self.at.number as usize,
        };
        let mut line = vec![0; self.at.len as usize];
        match File::open(&self.file.path)
            .and_then(|file| file.read_exact_at(&mut line, self.at.start))
        {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => {
                return Err(rewritten())
            }
            Err(error) => return Err(self.file.error()(error)),
        }
        if LineAt::digest(&line) != self.at.digest {
            return Err(rewritten());
        }
        match self.file.logged(&line, self.at.number as usize)? {
            Record::Sent(sent) if sent.id == self.id => Ok(sent),
            _ => Err(rewritten()),
        }
    }
}

/// The lines of what the watcher sent since a moment, each read alone, whatever the log's length.
#[derive(Debug)]
pub struct WatcherLines(Vec<Line>);

impl WatcherLines {
    /// Who heard each text: whether a word of the owner was told, and to whom.
    pub fn heard(&self) -> Result<HashMap<String, HashSet<String>>, MailroomError> {
        let mut heard: HashMap<String, HashSet<String>> = HashMap::new();
        for line in &self.0 {
            let sent = line.message()?;
            heard.entry(sent.text).or_default().extend(sent.to);
        }
        Ok(heard)
    }

    /// The last of its texts that `counts`, in the order logged.
    pub fn last(
        &self,
        counts: impl Fn(&str) -> bool,
    ) -> Result<Option<String>, MailroomError> {
        for line in self.0.iter().rev() {
            let sent = line.message()?;
            if counts(&sent.text) {
                return Ok(Some(sent.text));
            }
        }
        Ok(None)
    }
}

/// Which file of the log a line is in.
#[derive(Clone, Copy, Debug)]
enum Part {
    /// The history the daemon started from.
    History,
    /// The daemon's own file.
    Own,
}

/// Where a message's line sits in the log, and a digest of its bytes as the fold read them. The daemon holds one for
/// every message ever sent.
#[derive(Clone, Copy, Debug)]
pub(crate) struct LineAt {
    part: Part,
    /// Its first byte.
    start: u64,
    /// How many bytes it holds, without its end.
    len: u32,
    /// Its number in its file, from 1.
    number: u32,
    digest: [u8; 16],
}

impl LineAt {
    fn of(part: Part, start: u64, number: usize, line: &[u8]) -> LineAt {
        LineAt {
            part,
            start,
            len: line.len().try_into().unwrap_or(u32::MAX),
            number: number.try_into().unwrap_or(u32::MAX),
            digest: LineAt::digest(line),
        }
    }

    /// The first 16 bytes of the line's SHA-256: enough that nobody finds another line with the same ones.
    fn digest(line: &[u8]) -> [u8; 16] {
        let mut first = [0; 16];
        first.copy_from_slice(&Sha256::digest(line)[..16]);
        first
    }
}

/// The ask gate as the fold keeps it: since when it stands, and the asks logged after it, which alone hold forward
/// steps. Log order decides, never the moment, so an ask in the gate's own second still stays out when logged before.
#[derive(Debug)]
struct AskGate {
    since: At,
    asks: HashSet<MessageId>,
}

/// What the log folds to: the last messages sent, and the inbox of each member and action it names.
#[derive(Debug, Default)]
struct Index {
    recent: Recent,
    /// The messages of the last days, in the order logged.
    lately: Lately,
    /// What each address got: a member, by its session, or an action, by its place.
    inboxes: HashMap<String, Inbox>,
    /// The place of the action that each message to one went to.
    mailed: HashMap<MessageId, String>,
    /// Whether the fold is past the genesis line, from where messages ask.
    asking: bool,
    /// The messages answered.
    answered: HashSet<MessageId>,
    /// The messages a notice answered and left open, as it does a merge line, and the asks they were handed on as.
    noted: HashSet<MessageId>,
    /// The messages that ask one of their recipients for an answer.
    asked: HashSet<MessageId>,
    /// Each ask handed on, and the ask its hand logged: an answer to that one settles both.
    handed: HashMap<MessageId, MessageId>,
    /// The ask that a chain of hands began with, by the last ask it was passed on as, until that one is resolved.
    firsts: HashMap<MessageId, FirstAsk>,
    /// The members with asks parked until an event that has not come, by the event: an answer or a pull request's
    /// end. A park until a time waits for no line.
    waiting: HashMap<Until, Vec<String>>,
    /// The merge lines not yet answered by their pull request's merge, by that pull request.
    merging: HashMap<PullRequestRef, Vec<MergeLine>>,
    /// The heads whose merge or approval the owner's list ever had a button for, by their pull request, until it merged.
    offered: HashMap<PullRequestRef, BTreeSet<Sha>>,
    /// What keeps pull requests from merging.
    stops: Stops,
    /// The ask gate, while it stands.
    gate: Option<AskGate>,
    /// The merges the daemon started by itself.
    self_merges: SelfMerges,
    /// The managers' orders of acts on GitHub.
    orders: Orders,
    /// The items on the owner's list, by their numbers.
    items: BTreeMap<u32, Awaited>,
    /// The items of a task that left it, by their numbers.
    ended: BTreeMap<u32, EndedItem>,
    /// When each of them that was written anew was, the last time.
    rewritten: BTreeMap<u32, At>,
    /// The task of each item that ever stood on that list, by the item's number.
    item_tasks: BTreeMap<u32, TaskId>,
    /// Each time an item on it was put off or taken back, by its number.
    later: BTreeMap<u32, Vec<AwaitedLater>>,
    /// The sessions that joined each open item.
    joined: BTreeMap<u32, BTreeSet<String>>,
    /// The number of the last item put on the owner's list; 0 before the first.
    last_item: u32,
    /// The last press of each item's button.
    presses: Presses,
    /// The lists of buttons that were pressed, by their numbers.
    lists: BTreeMap<u32, KeptList>,
    /// The number of the last pressed list; 0 before the first.
    last_list: u32,
    /// How many records changed the owner's list or a hold.
    list_changes: u64,
    /// How many messages a word sent or got.
    word_changes: u64,
    /// The runs that took an item off the owner's list as they were approved and have not ended, each with the managers
    /// to tell of its end.
    approved_runs: BTreeMap<RunRef, BTreeSet<String>>,
    /// Who read that a pull request merged from the end of its item on the owner's list.
    merge_told: HashMap<PullRequestRef, BTreeSet<String>>,
    /// The tasks' questions.
    questions: Questions,
    /// How many messages are folded: the place in the log of the last one.
    places: u64,
    /// How many records are folded, of every kind: each append and each read mark moves it.
    records: u64,
    /// Every message's id, and where its line sits in the log.
    sent: ById<MessageId, LineAt>,
    /// The highest message id logged.
    highest: Option<MessageId>,
    /// Every message's moment and id by its sender and its recipients.
    traffic: Traffic,
    /// The files that messages name, but for those of a chat.
    files: BTreeSet<Sum>,
    /// How far each member was shown the owner's decisions the last time, by its session.
    decisions_shown: ShownTo,
    /// Which messages their readers have lately.
    taken: Marks,
    /// The lines of no kind this co knows, folded into nothing.
    unknown: Unknown,
}

impl Index {
    /// Folds a record, its line `at` there in the log, into the inbox of each member it names.
    fn add(&mut self, record: &Record, at: LineAt) {
        self.records += 1;
        let comes = self.comes(record);
        match record {
            Record::Sent(sent) => {
                self.highest = self.highest.max(Some(sent.id));
                self.recent.add(sent.clone());
                self.lately.add(sent);
                self.places += 1;
                let place = self.places;
                self.sent.put(sent.id, at);
                self.traffic.add(sent);
                let mut named = iter::once(&sent.sender).chain(&sent.to);
                if named.any(|name| name.parse::<WordId>().is_ok()) {
                    self.word_changes += 1;
                }
                if !sent.is_from_chat() {
                    self.files
                        .extend(sent.files.iter().map(|file| file.sum.clone()));
                }
                if let Some(reply) = sent.reply {
                    self.keeps_first(sent, reply);
                    let holder = sent.moved_from.as_ref().unwrap_or(&sent.sender);
                    self.inbox_of(reply, holder).resolved(reply);
                }
                let own = self.inbox(&sent.sender);
                if sent.reaches(&sent.sender) {
                    own.got(sent, place);
                }
                for (n, to) in sent.to.iter().enumerate() {
                    // A line folds once into each member it names, however often it names it.
                    // An answer to the owner's word is read on the page: no session has its inbox.
                    if *to != sent.sender
                        && !sent.to[..n].contains(to)
                        && to.parse::<WordId>().is_err()
                    {
                        let asks = self.asking && sent.asks(to);
                        if asks {
                            self.asked.insert(sent.id);
                        }
                        let address = Action::place_of(to);
                        if Action::is_named(to) {
                            self.mailed.insert(sent.id, address.clone());
                        }
                        let inbox = self.inbox(&address);
                        inbox.got(sent, place);
                        if asks {
                            inbox.add_ask(sent, place);
                            if let Some(gate) =
                                self.gate.as_mut().filter(|_| sent.prompts())
                            {
                                gate.asks.insert(sent.id);
                            }
                        }
                    }
                }
                self.answers(sent);
                let mut got = sent.to.iter().filter(|to| sent.asks(to)).peekable();
                if self.asking
                    && !sent.answer
                    && got.peek().is_some()
                    && let Some(question) = self.question_of(sent.id)
                {
                    self.questions
                        .reached(question, got.map(|to| Action::place_of(to)));
                }
            }
            Record::Read(Read { id, reader, at }) => {
                if self.mailed.contains_key(id) && reader != WATCHER {
                    self.traffic.reached_by(reader, *id);
                }
                self.inbox_of(*id, reader).read(*id, *at)
            }
            Record::Parked(parked) | Record::ParkedNeed(parked) => {
                let Parked {
                    id, by, until, at, ..
                } = parked;
                let until = match until {
                    Until::Answer(answered) => Until::Answer(self.latest(*answered)),
                    Until::Settled(_) | Until::Past(_) | Until::Need(_) => until.clone(),
                };
                self.inbox_of(*id, by).park(*id, &until);
                match &until {
                    Until::Answer(answered) if self.answered.contains(answered) => {
                        self.inbox_of(*id, by).returned(&until, *at)
                    }
                    Until::Answer(_) | Until::Settled(_) | Until::Need(_) => {
                        let address = self.address_of(*id, by).to_owned();
                        self.waiting.entry(until).or_default().push(address);
                    }
                    Until::Past(_) => {}
                }
            }
            Record::Settled(settled) if settled.closed => self.unmerged(&settled.pr),
            Record::Settled(_) | Record::Met(_) => {}
            Record::MergeLine(line) => self.asks_to_merge(line),
            Record::Merged(merged) => self.merged(merged),
            Record::Gated(Switch { at, .. }) => {
                self.gate = Some(AskGate {
                    since: *at,
                    asks: HashSet::new(),
                })
            }
            Record::Ungated(_) => self.gate = None,
            Record::SelfMergeOn(_)
            | Record::SelfMergeOff(_)
            | Record::PrHeld(_)
            | Record::PrUnheld(_) => {
                self.list_changes += 1;
                self.stops.add(record);
            }
            Record::SelfMergeStarted(start) => self.self_merges.started(start),
            Record::SelfMergeEnded(ended) => self.self_merges.ended(ended),
            Record::OrderStarted(start) => self.orders.started(start),
            Record::OrderEnded(ended) => self.orders.ended(ended),
            Record::Awaited(item) | Record::AwaitedChoice(item) => {
                self.last_item = self.last_item.max(item.n);
                self.list_changes += 1;
                self.items.insert(item.n, item.clone());
                self.offers(item.button.as_ref());
                self.places(item.n, item.details.as_ref());
            }
            Record::AwaitedEdited(edited) => {
                self.list_changes += 1;
                self.offers(edited.button.as_ref());
                if let Some(item) = self.items.get_mut(&edited.n) {
                    edited.write_on(item);
                    self.rewritten.insert(edited.n, edited.at);
                    self.places(edited.n, Some(&edited.details));
                }
                self.presses.edited(edited.n);
            }
            Record::AwaitedJoined(AwaitedJoined { n, members, .. }) => {
                if self.items.contains_key(n) {
                    self.joined
                        .entry(*n)
                        .or_default()
                        .extend(members.iter().cloned());
                }
            }
            Record::AwaitedLater(later) => {
                self.list_changes += 1;
                if self.items.contains_key(&later.n) {
                    self.later.entry(later.n).or_default().push(later.clone());
                }
            }
            Record::AwaitedDone(AwaitedDone { n, at, ending }) => {
                self.list_changes += 1;
                self.later.remove(n);
                let item = self.ends(*n, *at, EndedBy::Item(ending.clone()));
                match (item, ending) {
                    (
                        Some(Awaited {
                            by, link: Some(pr), ..
                        }),
                        Ending::Merged(_),
                    ) => {
                        self.merge_told.entry(pr).or_default().insert(by);
                    }
                    (Some(item), Ending::Removed(by)) if by == WATCHER => {
                        self.takes_back(item.button.as_ref());
                    }
                    _ => {}
                }
                self.presses.left(*n);
            }
            Record::AwaitedRunDone(AwaitedRunDone { n, at, ending }) => {
                self.list_changes += 1;
                self.later.remove(n);
                if let Some(Awaited {
                    by, run: Some(run), ..
                }) = self.ends(*n, *at, EndedBy::Run(ending.clone()))
                    && matches!(ending, RunEnding::Approved(_))
                {
                    self.approved_runs.entry(run.link).or_default().insert(by);
                }
                self.presses.left(*n);
            }
            Record::Pressed(step) => {
                self.list_changes += 1;
                let by = self.items.get(&step.n).map(|item| item.by.as_str());
                self.presses.started(step, by);
                self.lists.retain(|_, kept| {
                    !kept.list.is_ended() || kept.act(step.n).is_none()
                });
            }
            Record::PressSeen(read) => {
                self.list_changes += 1;
                let done = self
                    .presses
                    .seen(read)
                    .filter(|press| press.is_done())
                    .and_then(PressedAct::act);
                // A press that is done ends its item, whatever the item waits on, and its manager was told so.
                if let Some(act) = done
                    && let Some(Awaited { by, .. }) =
                        self.ends(read.n, read.at, EndedBy::Press(act.clone()))
                {
                    match act {
                        Act::Merge { pr, .. } => {
                            self.merge_told.entry(pr).or_default().insert(by);
                        }
                        Act::ApproveRun { run, .. } => {
                            self.approved_runs.entry(run).or_default().insert(by);
                        }
                        Act::Approve { .. }
                        | Act::StartWorkflow { .. }
                        | Act::Rerun { .. }
                        | Act::Cancel { .. }
                        | Act::PublishRelease { .. } => {}
                    }
                }
                if !self.items.contains_key(&read.n) {
                    self.presses.left(read.n);
                }
            }
            Record::PressedList(line) => {
                self.list_changes += 1;
                if line.n > self.last_list {
                    self.last_list = line.n;
                    self.lists.retain(|_, kept| !kept.list.is_ended());
                }
                match &line.kept {
                    Some(kept) => self.lists.insert(line.n, kept.clone()),
                    None => self.lists.remove(&line.n),
                };
            }
            Record::RunEnded(RunEnded { run, .. }) => {
                self.approved_runs.remove(run);
            }
            Record::QuestionAsked(asked) => self.questions.asked(asked),
            Record::QuestionPassed(passed) => {
                let ask = self.questions.passed(passed);
                self.moved_on(ask);
            }
            Record::QuestionPutToOwner(put) => {
                let ask = self.questions.put_to_owner(put);
                self.moved_on(ask);
            }
            Record::QuestionDecided(decided) => self.questions.decided(decided),
            Record::QuestionEnded(ended) => {
                if let Some(ask) = self.questions.end(ended) {
                    self.closed(ask);
                }
            }
            Record::DecisionsShown(shown) => {
                self.decisions_shown.take(shown);
            }
            Record::Taken(taken) if taken.by == WATCHER => {
                for inbox in self
                    .inboxes
                    .values_mut()
                    .filter(|inbox| inbox.ask(taken.id).is_some())
                {
                    inbox.withdrawn(taken.id);
                    self.answered.insert(taken.id);
                }
            }
            Record::Taken(taken) => {
                let inbox = self.inbox_of(taken.id, &taken.by);
                if inbox.ask(taken.id).is_some() {
                    inbox.resolved(taken.id);
                    self.answered.insert(taken.id);
                }
                self.taken.add(taken);
            }
            Record::Genesis(_) => self.asking = true,
            // `open` folds the record an imported line keeps; a meeting reached its members as the messages about it.
            Record::Imported(_)
            | Record::Meeting(_)
            | Record::Decided(_)
            | Record::Unknown => {}
        }
        for (came, at) in comes {
            self.came(&came.until(), at);
        }
    }

    fn inbox(&mut self, address: &str) -> &mut Inbox {
        self.inboxes.entry(address.to_owned()).or_default()
    }

    /// Where the message `id` lies for `member`: at the action it was sent to, else with the member.
    fn address_of<'a>(&'a self, id: MessageId, member: &'a str) -> &'a str {
        self.mailed.get(&id).map_or(member, String::as_str)
    }

    /// The inbox there.
    fn inbox_of(&mut self, id: MessageId, member: &str) -> &mut Inbox {
        let address = self.address_of(id, member).to_owned();
        self.inbox(&address)
    }

    /// The open question that `ask` carries, handed on or not.
    fn question_of(&self, ask: MessageId) -> Option<QuestionId> {
        let carries = |open: &&Open| open.ask == ask || self.latest(open.ask) == ask;
        let open = self.questions.open().find(carries)?;
        Some(open.question.id)
    }

    /// Takes `ask`, which carried a question until it went on, out of every queue: whoever it reached has it no more.
    fn moved_on(&mut self, ask: Option<MessageId>) {
        let Some(ask) = ask else {
            return;
        };
        let ask = self.latest(ask);
        for inbox in self.inboxes.values_mut() {
            inbox.resolved(ask);
        }
    }

    /// What `record`, not folded in yet, brings that an ask can be parked until, each with when.
    fn comes(&self, record: &Record) -> Vec<(Came, At)> {
        let answered = |id| Came::Answered(self.latest(id));
        let lines = |pr| {
            self.merging
                .get(pr)
                .into_iter()
                .flatten()
                .map(|line| answered(line.id))
        };
        match record {
            Record::Sent(sent) if sent.answer => sent
                .reply
                .map(|id| (Came::Answered(id), sent.at))
                .into_iter()
                .collect(),
            Record::Settled(Settled { pr, at, closed }) => {
                let ended = lines(pr).filter(|_| *closed);
                let settled = Came::Settled {
                    pr: pr.clone(),
                    closed: *closed,
                };
                iter::once(settled)
                    .chain(ended)
                    .map(|came| (came, *at))
                    .collect()
            }
            Record::Met(Met { until, at, stands }) => {
                let met = Came::Met {
                    until: until.to_string(),
                    stands: *stands,
                };
                vec![(met, *at)]
            }
            Record::Merged(merged) => {
                lines(&merged.pr).map(|came| (came, merged.at)).collect()
            }
            Record::QuestionEnded(ended) => {
                let asked = self
                    .questions
                    .open()
                    .find(|open| open.question.id == ended.id);
                asked
                    .map(|open| (answered(open.ask), ended.at))
                    .into_iter()
                    .collect()
            }
            Record::Taken(taken)
                if self.inboxes.iter().any(|(address, inbox)| {
                    (address == self.address_of(taken.id, &taken.by)
                        || taken.by == WATCHER)
                        && inbox.ask(taken.id).is_some()
                }) =>
            {
                vec![(Came::Answered(taken.id), taken.at)]
            }
            _ => Vec::new(),
        }
    }

    /// Returns each ask parked until `event`, which came at `at`, to its member's queue.
    fn came(&mut self, event: &Until, at: At) {
        for member in self.waiting.remove(event).unwrap_or_default() {
            self.inbox(&member).returned(event, at);
        }
    }

    /// Parks each ask parked until `event` until `instead`: the event will not come, and `instead` stands for it.
    fn passed(&mut self, event: &Until, instead: Until) {
        for member in self.waiting.remove(event).unwrap_or_default() {
            self.inbox(&member).reparked(event, &instead);
            self.waiting
                .entry(instead.clone())
                .or_default()
                .push(member);
        }
    }

    /// Takes the item `n` off the owner's list, which `by` ended at `at`; none where it is off already. One of a task
    /// is kept for what was done in it.
    fn ends(&mut self, n: u32, at: At, by: EndedBy) -> Option<Awaited> {
        let item = self.items.remove(&n)?;
        self.rewritten.remove(&n);
        self.joined.remove(&n);
        self.questions.item_left(n);
        if self.item_tasks.contains_key(&n) {
            let item = item.clone();
            self.ended.insert(n, EndedItem { item, at, by });
        }
        Some(item)
    }

    /// Notes the head that `button` merges or approves.
    fn offers(&mut self, button: Option<&Act>) {
        if let Some(Act::Merge { pr, head, .. } | Act::Approve { pr, head }) = button {
            self.offered
                .entry(pr.clone())
                .or_default()
                .insert(head.clone());
        }
    }

    /// Forgets the head that `button` merges or approves, so that a merge at it may go onto the list anew.
    fn takes_back(&mut self, button: Option<&Act>) {
        if let Some(Act::Merge { pr, head, .. } | Act::Approve { pr, head }) = button
            && let Some(heads) = self.offered.get_mut(pr)
        {
            heads.remove(head);
        }
    }

    /// Notes the task that `details` puts the item `n` in.
    fn places(&mut self, n: u32, details: Option<&Details>) {
        match details.and_then(|details| details.task.clone()) {
            Some(task) => self.item_tasks.insert(n, task),
            None => self.item_tasks.remove(&n),
        };
    }

    /// Folds the history in, a line at a time, each that is not blank; its hash. It is read as it is: a start never
    /// changes it.
    fn history(&mut self, file: &LogFile) -> Result<String, MailroomError> {
        let mut hash = Sha256::new();
        let (mut number, mut start) = (0, 0);
        file.scan(None, |whole| {
            hash.update(whole);
            number += 1;
            let at = start;
            start += whole.len() as u64;
            let line = whole.strip_suffix(b"\n").unwrap_or(whole);
            if !line.trim_ascii().is_empty() {
                let record = file.record(line, number)?;
                match record {
                    Record::Unknown => self.skips(file.kind(line, number)?),
                    record => {
                        self.add(&record, LineAt::of(Part::History, at, number, line))
                    }
                }
            }
            Ok(true)
        })?;
        Ok(hex::encode(hash.finalize()))
    }
}

/// The end of the daemon's own file an append writes at: the file open to append, how long it is, always whole lines,
/// and the last line's chain. One append writes at a time, under the lock around it, which it takes before the
/// mailroom's: a write and its sync hold no answer that reads the mailroom.
#[derive(Debug)]
pub(crate) struct Tail {
    own: LogFile,
    file: File,
    end: u64,
    /// How many lines the file holds.
    lines: usize,
    chain: Chain,
    /// What a test runs in place of the file's sync.
    #[cfg(feature = "test-helpers")]
    held: Option<HeldSync>,
}

/// What an append wrote: how long the file is after it, and where the line of each record sits, in their order.
pub(crate) struct Wrote {
    end: u64,
    lines: Vec<LineAt>,
}

/// What a test runs for the log's sync.
#[cfg(feature = "test-helpers")]
type Syncs = dyn Fn(&File) -> io::Result<()> + Send + Sync;

/// A sync a test holds.
#[cfg(feature = "test-helpers")]
struct HeldSync(Box<Syncs>);

#[cfg(feature = "test-helpers")]
impl fmt::Debug for HeldSync {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("HeldSync")
    }
}

impl Tail {
    /// Writes `records`, each a line chained to the one before, synced before it returns; how long the file is after
    /// them, and where each line sits. A write that fails is cut off again.
    pub(crate) fn write(&mut self, records: &[Record]) -> Result<Wrote, MailroomError> {
        if records.is_empty() {
            return Ok(Wrote {
                end: self.end,
                lines: Vec::new(),
            });
        }
        let mut text = String::new();
        let mut chain = self.chain;
        let mut lines = Vec::with_capacity(records.len());
        for (n, record) in records.iter().enumerate() {
            let (line, next) = chain.seal(record)?;
            let body = line.strip_suffix('\n').unwrap_or(&line);
            lines.push(LineAt::of(
                Part::Own,
                self.end + text.len() as u64,
                self.lines + n + 1,
                body.as_bytes(),
            ));
            text.push_str(&line);
            chain = next;
        }
        let found = self.file.metadata().map_err(self.own.error())?.len();
        if found != self.end {
            return Err(MailroomError::Length {
                path: self.own.path.clone(),
                wrote: self.end,
                found,
            });
        }
        let written = self
            .file
            .write_all(text.as_bytes())
            .and_then(|()| self.sync());
        if let Err(source) = written {
            // Whole lines only. A cut that fails leaves the file longer than `end`, which the next append refuses.
            if let Err(cut) = self.file.set_len(self.end) {
                tracing::warn!(
                    file = %self.own.path.display(),
                    error = %cut,
                    "co daemon: a failed write could not be cut off"
                );
            }
            return Err(self.own.error()(source));
        }
        self.end += text.len() as u64;
        self.lines += records.len();
        self.chain = chain;
        Ok(Wrote {
            end: self.end,
            lines,
        })
    }

    /// Puts what was written on disk.
    fn sync(&self) -> io::Result<()> {
        #[cfg(feature = "test-helpers")]
        if let Some(HeldSync(sync)) = &self.held {
            return sync(&self.file);
        }
        self.file.sync_data()
    }
}

/// The kinds of line a log holds and this co does not know, each with how many.
#[derive(Debug, Default)]
struct Unknown {
    kinds: BTreeMap<String, usize>,
}

impl Unknown {
    fn count(&mut self, kind: String) {
        *self.kinds.entry(kind).or_default() += 1;
    }
}

impl fmt::Display for Unknown {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (n, (kind, count)) in self.kinds.iter().enumerate() {
            let comma = if n == 0 { "" } else { ", " };
            write!(f, "{comma}{kind} {count}")?;
        }
        Ok(())
    }
}

/// A file of the log, named by its path in what goes wrong with it.
#[derive(Clone, Debug)]
struct LogFile {
    path: PathBuf,
}

impl LogFile {
    /// The file `name` in `folder`.
    fn of(folder: &Path, name: &str) -> LogFile {
        LogFile {
            path: folder.join(name),
        }
    }

    /// Writes `bytes` as the whole file, new or emptied, on disk before it returns.
    fn create(&self, bytes: &[u8]) -> Result<(), MailroomError> {
        File::create(&self.path)
            .and_then(|mut file| {
                file.write_all(bytes)?;
                file.sync_all()
            })
            .map_err(self.error())
    }

    /// Runs `each` on every whole line, without its end, with its number from 1; how long the file is in whole lines.
    /// A last line without its end is moved aside and cut off.
    fn lines(
        &self,
        mut each: impl FnMut(&[u8], usize) -> Result<(), MailroomError>,
    ) -> Result<u64, MailroomError> {
        let mut reader = BufReader::new(File::open(&self.path).map_err(self.error())?);
        let mut line = Vec::new();
        let (mut end, mut number) = (0, 0);
        loop {
            line.clear();
            let read = reader.read_until(b'\n', &mut line).map_err(self.error())?;
            if read == 0 {
                return Ok(end);
            }
            let Some(whole) = line.strip_suffix(b"\n") else {
                self.cut(end, &line)?;
                return Ok(end);
            };
            number += 1;
            each(whole, number)?;
            end += read as u64;
        }
    }

    /// Runs `each` on every line of the file's first `end` bytes, or of all of it with no end, a line at a time: each
    /// with its end, the last one without where the file does not end in one. It stops where `each` returns false.
    /// How many bytes it read.
    fn scan(
        &self,
        end: Option<u64>,
        mut each: impl FnMut(&[u8]) -> Result<bool, MailroomError>,
    ) -> Result<u64, MailroomError> {
        let file = File::open(&self.path).map_err(self.error())?;
        let mut reader = BufReader::new(file.take(end.unwrap_or(u64::MAX)));
        let mut line = Vec::new();
        let mut found = 0;
        loop {
            line.clear();
            let read = reader.read_until(b'\n', &mut line).map_err(self.error())?;
            if read == 0 {
                return Ok(found);
            }
            found += read as u64;
            if !each(&line)? {
                return Ok(found);
            }
        }
    }

    /// Runs `each` on every line of the file's first `end` bytes, or of all of it with no end, without its end, from the
    /// last to the first, until it returns false. Whether it ran on all.
    fn back(
        &self,
        end: Option<u64>,
        mut each: impl FnMut(&[u8]) -> Result<bool, MailroomError>,
    ) -> Result<bool, MailroomError> {
        let file = File::open(&self.path).map_err(self.error())?;
        let mut start = match end {
            Some(end) => end,
            None => file.metadata().map_err(self.error())?.len(),
        };
        // The lines' part after `start` that begins before it.
        let mut rest = Vec::new();
        while start > 0 {
            let length = start.min(BLOCK);
            start -= length;
            let mut block = vec![0; length as usize];
            file.read_exact_at(&mut block, start)
                .map_err(self.error())?;
            block.append(&mut rest);
            let first = match block.iter().position(|byte| *byte == b'\n') {
                _ if start == 0 => 0,
                Some(end) => end + 1,
                None => block.len(),
            };
            for line in block[first..].rsplit(|byte| *byte == b'\n') {
                if !line.trim_ascii().is_empty() && !each(line)? {
                    return Ok(false);
                }
            }
            block.truncate(first);
            rest = block;
        }
        Ok(true)
    }

    /// Moves `tail`, a last line without its end, aside beside the file, and cuts the file back to `end`.
    fn cut(&self, end: u64, tail: &[u8]) -> Result<(), MailroomError> {
        let aside = LogFile {
            path: self.path.with_file_name(format!("torn-{end}.txt")),
        };
        aside.create(tail)?;
        OpenOptions::new()
            .write(true)
            .open(&self.path)
            .and_then(|file| file.set_len(end))
            .map_err(self.error())?;
        tracing::warn!(
            file = %self.path.display(),
            bytes = tail.len(),
            aside = %aside.path.display(),
            "co daemon: the log ended in a line cut short, now moved aside"
        );
        Ok(())
    }

    /// The record line `number` holds.
    fn record(&self, line: &[u8], number: usize) -> Result<Record, MailroomError> {
        serde_json::from_slice(line).map_err(|source| MailroomError::Line {
            path: self.path.clone(),
            line: number,
            source,
        })
    }

    /// The kind line `number` names, one this co knows or not.
    fn kind(&self, line: &[u8], number: usize) -> Result<String, MailroomError> {
        let read: KindOf =
            serde_json::from_slice(line).map_err(|source| MailroomError::Line {
                path: self.path.clone(),
                line: number,
                source,
            })?;
        Ok(read.kind)
    }

    /// The record line `number` holds; for an imported line, the one Python's co logged that it keeps.
    fn logged(&self, line: &[u8], number: usize) -> Result<Record, MailroomError> {
        match self.record(line, number)? {
            Record::Imported(imported) => self.imported(&imported, number),
            record => Ok(record),
        }
    }

    /// The record Python's co logged that `imported`, line `number`, keeps: refused when it is a genesis or another
    /// import, kinds only the daemon writes.
    fn imported(
        &self,
        imported: &Imported,
        number: usize,
    ) -> Result<Record, MailroomError> {
        match self.record(imported.line.as_bytes(), number)? {
            Record::Genesis(_) => Err(MailroomError::ImportKind { kind: "genesis" }),
            Record::Imported(_) => Err(MailroomError::ImportKind { kind: "imported" }),
            inner => Ok(inner),
        }
    }

    fn error(&self) -> impl Fn(io::Error) -> MailroomError + '_ {
        |source| MailroomError::Io {
            path: self.path.clone(),
            source,
        }
    }

    fn broken(&self, line: usize) -> MailroomError {
        MailroomError::Broken {
            path: self.path.clone(),
            line,
        }
    }

    fn no_genesis(&self) -> MailroomError {
        MailroomError::NoGenesis {
            path: self.path.clone(),
        }
    }
}

/// The hash that chains a line of the daemon's file to the lines before it: the SHA-256 of the line before's chain
/// and the line without its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Chain([u8; 32]);

impl Chain {
    /// What the genesis line chains to.
    const START: Chain = Chain([0; 32]);

    /// `record`'s line, ended, chained to the line before, whose chain is `self`; and its own chain.
    fn seal(self, record: &Record) -> Result<(String, Chain), serde_json::Error> {
        let chain = self.next(&[record.line()?.as_bytes()]);
        let line = record.chained(&hex::encode(chain.0))?;
        Ok((line + "\n", chain))
    }

    /// The chain `line`, without its end, carries where the daemon writes it, when it is the one that follows `self`.
    fn follow(self, line: &[u8]) -> Option<Chain> {
        let (open, part) = line.split_at(line.len().checked_sub(CHAIN_PART)?);
        let hex = part
            .strip_prefix(CHAIN_KEY.as_bytes())?
            .strip_suffix(b"\"}")?;
        let mut carried = [0; 32];
        hex::decode_to_slice(hex, &mut carried).ok()?;
        let next = self.next(&[open, b"}"]);
        (next.0 == carried).then_some(next)
    }

    /// The chain of the line that `parts` make up, without its own chain.
    fn next(self, parts: &[&[u8]]) -> Chain {
        let before = Sha256::new().chain_update(self.0);
        let hash = parts
            .iter()
            .fold(before, |hash, part| hash.chain_update(part));
        Chain(hash.finalize().into())
    }
}
