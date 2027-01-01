//! The daemon's tally: every member's logs read as they grow and kept, so an answer reads only what grew since the
//! last and attributes the kept turns to tasks as the store names them then.

mod attribution;
mod listing;

#[cfg(feature = "test-helpers")]
use std::sync::atomic::{
    AtomicUsize,
    Ordering,
};
use std::{
    collections::{
        BTreeMap,
        BTreeSet,
        HashMap,
    },
    convert::Infallible,
    fs,
    mem,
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
    Build,
    Home,
    Live,
    SessionRecords,
    Sessions,
    Whole as _,
    company::USAGE_HISTORY_TASK,
    daemon::Serves,
};
use co_store::{
    action::STORED,
    store::Store,
    task::TaskFile,
};
use jiff::{
    SignedDuration,
    Timestamp,
};

use crate::{
    document::{
        Ask,
        Document,
        UsageRoute,
    },
    job::Jobs,
    kept::{
        Kept,
        Loaded,
    },
    lines::Reader,
    live::Meta,
    log::{
        Cursor,
        Entry,
        Grown,
        Kind,
        Log,
        LogReader,
        PIECE,
    },
    mail::Mail,
    prices::Prices,
    refs::Words,
    reviews::Verdicts,
};
use listing::{
    Folders,
    Listing,
};

/// How long one answer serves every ask equal to its own: each session that draws the board asks once a minute.
const SERVED_FOR: SignedDuration = SignedDuration::from_secs(60);

/// The last answer the route gave, what it was asked and when.
struct Served {
    ask: Ask,
    at: Timestamp,
    document: Document,
}

/// Where the tally reads and keeps.
#[derive(Clone, Debug)]
pub struct Places {
    /// Claude Code's transcripts, `~/.claude/projects`.
    pub projects: PathBuf,
    /// The transcripts of the conversations that no chat holds, by the key of the action of each.
    pub stored: PathBuf,
    /// Claude Code's records of its running processes, `~/.claude/sessions`.
    pub sessions: SessionRecords,
    /// The harness launchers' folders, `~/.cache/co-harness`: Kimi Code's session logs and the launchers' records.
    pub harness: PathBuf,
    /// What each session's `co agent` jobs spent.
    pub jobs: Jobs,
    /// `co`'s message log, the daemon's mailroom folder.
    pub messages: PathBuf,
    /// The company's build folder, whose `roles.toml` names the roles on a company brief.
    pub build: Build,
    /// What a member in a vendor's CLI spent before its launcher recorded it, counted from the CLI's own store.
    pub history: PathBuf,
    /// Where the tally keeps its reads.
    pub kept: PathBuf,
}

impl Places {
    /// The places of a daemon with `home`, its main checkout `main`, its mailroom `messages`, its state folder
    /// and the folder of what `members` keep.
    pub fn of(
        home: &Home,
        main: &Path,
        messages: PathBuf,
        state: &Path,
        members: &Path,
    ) -> Places {
        Places {
            projects: home.claude_projects(),
            stored: state.join(STORED),
            sessions: SessionRecords(home.claude_sessions()),
            harness: home.launchers(),
            jobs: Jobs::of(members, state),
            messages,
            build: Build::at(main.join("build")),
            history: Store::company_file(main, &USAGE_HISTORY_TASK, TaskFile::ApiHistory),
            kept: state.join("usage"),
        }
    }
}

/// Where the reads are: the first pass after the start has not begun, runs, or ended.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Phase {
    #[default]
    Unloaded,
    Reading,
    Ready,
}

/// A log the tally holds, with the length of its kept entries and what a save has not kept yet.
struct Held {
    log: Log,
    entries: u64,
    unsaved: Vec<Entry>,
}

impl Held {
    fn new(kind: Kind) -> Held {
        Held {
            log: Log::new(kind),
            entries: 0,
            unsaved: Vec::new(),
        }
    }

    /// The Claude id of the session whose transcript lies at `path`: one that no chat holds has the name of its action, and
    /// is of the session that wrote in it last. None for any other log.
    fn session<'h>(&'h self, path: &'h Path, stored: &Path) -> Option<&'h str> {
        let Cursor::Session { read, .. } = &self.log.cursor else {
            return None;
        };
        match path.starts_with(stored) {
            true => read.session.as_deref(),
            false => path.file_stem()?.to_str(),
        }
    }
}

/// What the tally holds behind its lock.
#[derive(Default)]
pub(crate) struct Inner {
    phase: Phase,
    logs: BTreeMap<PathBuf, Held>,
    /// The folders as the last listing left them.
    folders: Folders,
    /// The subagents' meta files, by their session's name.
    metas: HashMap<String, Vec<Meta>>,
    mail: Mail,
    /// The refs the logs' turns name.
    words: Words,
    /// Each app id's Claude ids as process records showed them, kept for good.
    seen: BTreeMap<String, BTreeSet<String>>,
    /// The logs the first pass has not read to their end.
    pending: BTreeSet<PathBuf>,
    /// What the tokens of its logs are counted at.
    prices: Arc<Prices>,
    /// The logs' folders and files the last listing could not read.
    unlisted: usize,
    /// Whether the message log did not read at the last look.
    mail_unread: bool,
    /// The last answer that had read every log, kept, whose totals answer while the first pass reads every log again
    /// after another build's reads went.
    answered: Option<Document>,
}

/// The tally: every log's reads, the message log folded, and the sessions seen running.
pub struct Tally {
    places: Places,
    /// Who tells which turns were reviews.
    verdicts: Arc<dyn Verdicts>,
    /// What tokens cost now.
    prices: Live<Prices>,
    kept: Kept,
    piece: u64,
    inner: Mutex<Inner>,
    /// Held by the one pass that runs.
    passing: Mutex<()>,
    reader: Mutex<Reader>,
    /// Taken before the state's lock, so that an ask arriving during a read waits for its answer.
    served: Mutex<Option<Served>>,
    #[cfg(feature = "test-helpers")]
    opened: AtomicUsize,
    #[cfg(feature = "test-helpers")]
    folders_read: AtomicUsize,
}

impl Tally {
    /// A tally reading and keeping in `places`, with the reviews that `verdicts` tells and at `prices`, a log `PIECE` bytes at
    /// a time; it reads nothing until its first pass or answer.
    pub fn new(
        places: Places,
        verdicts: Arc<dyn Verdicts>,
        prices: Live<Prices>,
    ) -> Tally {
        Tally::reading(places, verdicts, prices, PIECE)
    }

    /// [`Tally::new`] reading `piece` bytes at a time.
    pub fn reading(
        places: Places,
        verdicts: Arc<dyn Verdicts>,
        prices: Live<Prices>,
        piece: u64,
    ) -> Tally {
        Tally {
            kept: Kept::at(places.kept.clone()),
            places,
            verdicts,
            prices,
            piece,
            inner: Mutex::new(Inner::default()),
            passing: Mutex::new(()),
            reader: Mutex::new(Reader::default()),
            served: Mutex::new(None),
            #[cfg(feature = "test-helpers")]
            opened: AtomicUsize::new(0),
            #[cfg(feature = "test-helpers")]
            folders_read: AtomicUsize::new(0),
        }
    }

    /// How many reads of a log it has made.
    #[cfg(feature = "test-helpers")]
    pub fn opened(&self) -> usize {
        self.opened.load(Ordering::Relaxed)
    }

    /// How many times it read which entries a folder has.
    #[cfg(feature = "test-helpers")]
    pub fn folders_read(&self) -> usize {
        self.folders_read.load(Ordering::Relaxed)
    }

    /// Counts `_reads` of a log, for the suites that ask how many there were.
    fn count(&self, _reads: usize) {
        #[cfg(feature = "test-helpers")]
        self.opened.fetch_add(_reads, Ordering::Relaxed);
    }

    /// Counts `_read` folders, for the suites that ask how many there were.
    fn count_folders(&self, _read: usize) {
        #[cfg(feature = "test-helpers")]
        self.folders_read.fetch_add(_read, Ordering::Relaxed);
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().whole()
    }

    /// The bytes its read buffer holds: none between answers once the first pass ended.
    #[cfg(feature = "test-helpers")]
    pub fn buffered(&self) -> usize {
        self.reader().capacity()
    }

    /// The read buffer. Taken after the state's lock when both are held, never before it.
    fn reader(&self) -> MutexGuard<'_, Reader> {
        self.reader.lock().whole()
    }

    /// Reads every log to its end the first time, a piece at a time, each piece kept as it is read: answers meanwhile
    /// come from what is read, with the logs left counted as `pending`, and a restart goes on from the kept pieces. The
    /// read buffer, a piece long, goes when it ends. Called again it does nothing, but where the prices are others than
    /// its logs are counted at: every log is then read again at those.
    pub fn first_pass(&self) {
        let passing = self.passing.lock().whole();
        let (todo, prices): (Vec<PathBuf>, _) = {
            let mut served = self.served.lock().whole();
            let mut inner = self.lock();
            if inner.phase != Phase::Unloaded && inner.prices != self.prices.now() {
                *inner = Inner::default();
                *served = None;
            }
            self.begin(&mut inner, Timestamp::now());
            (
                inner.pending.iter().cloned().collect(),
                Arc::clone(&inner.prices),
            )
        };
        for path in todo {
            loop {
                let Some(cursor) = self
                    .lock()
                    .logs
                    .get(&path)
                    .map(|held| held.log.cursor.clone())
                else {
                    break;
                };
                let grown = self.grow(&path, &cursor, &prices);
                let done = grown.done;
                let mut locked = self.lock();
                let inner = &mut *locked;
                if let Some(held) = inner.logs.get_mut(&path) {
                    self.apply(&path, held, grown, &mut inner.words);
                }
                if done {
                    inner.pending.remove(&path);
                    break;
                }
            }
        }
        self.reader().release();
        let mut inner = self.lock();
        inner.phase = Phase::Ready;
        inner.answered = None;
        drop(inner);
        drop(passing);
    }

    /// The document for `ask` at `now`: once the first pass ended, every log that grew is read on first, and the
    /// message log too, and the read buffer goes after them, and an answer whose listing read every place is kept.
    /// While the first pass reads every log again after another build's reads went, the totals are the last answer
    /// kept, with when it was answered. An answer that counts from a day on is never kept, nor stood in for: its
    /// `pending` says that logs are left to read.
    pub fn answer(&self, ask: &Ask, now: Timestamp) -> Document {
        let mut inner = self.lock();
        self.begin(&mut inner, now);
        if inner.phase == Phase::Ready {
            self.read_on(&mut inner, now);
        } else {
            self.listed(&mut inner, now);
        }
        let mut document = self.attribute(&mut inner, ask, now);
        if ask.since.is_some() {
            return document;
        }
        if inner.phase == Phase::Ready {
            if document.pending == 0
                && document.unlisted == 0
                && let Err(error) = self.kept.keep_answered(&document, now)
            {
                tracing::warn!(path = %self.places.kept.display(), %error, "co usage: the full answer stays unkept");
            }
        } else if let Some(kept) = &inner.answered {
            document.tasks = kept.tasks.clone();
            document.untied = kept.untied.clone();
            document.jobs = kept.jobs.clone();
            document.days = kept.days.clone();
            document.kept = kept.kept;
        }
        document
    }

    /// [`Tally::answer`], or the last answer while it is younger than a minute and was asked the same: every board asks
    /// with the same tasks and staff, so one read of the logs serves them all, its live states up to a minute old. An
    /// answer with logs left to read or places not read is not kept, so the next ask reads again.
    pub fn served(&self, ask: &Ask, now: Timestamp) -> Document {
        let mut served = self.served.lock().whole();
        let fresh = |last: &&Served| {
            ask.answered_by(&last.ask)
                && (SignedDuration::ZERO..SERVED_FOR)
                    .contains(&now.duration_since(last.at))
        };
        if let Some(last) = served.as_ref().filter(fresh) {
            return last.document.clone();
        }
        let document = self.answer(ask, now);
        *served = (document.pending == 0 && document.unlisted == 0).then(|| Served {
            ask: ask.clone(),
            at: now,
            document: document.clone(),
        });
        document
    }

    /// Reads on every log that grew and the message log, then lets the read buffer go.
    fn read_on(&self, inner: &mut Inner, at: Timestamp) {
        for path in self.look(inner, at) {
            self.read_whole(inner, &path);
        }
        self.read_mail(inner);
        self.reader().release();
    }

    /// Reads on the message log; a folder of it that does not list counts among the places not read.
    fn read_mail(&self, inner: &mut Inner) {
        let grew = inner.mail.grow(&self.places.messages, &mut self.reader());
        inner.mail_unread = grew.is_err();
        self.count(usize::from(grew.unwrap_or_default()));
    }

    /// Loads the kept reads and lists the logs, once: what grew since is left for the first pass.
    fn begin(&self, inner: &mut Inner, at: Timestamp) {
        if inner.phase != Phase::Unloaded {
            return;
        }
        inner.prices = self.prices.now();
        match self.kept.load(&inner.prices, &mut inner.words) {
            Loaded::Reads(reads) => {
                for (path, kept) in reads {
                    inner.logs.insert(
                        path,
                        Held {
                            log: kept.log,
                            entries: kept.entries,
                            unsaved: Vec::new(),
                        },
                    );
                }
            }
            Loaded::Dropped => inner.answered = self.kept.answered(),
        }
        inner.seen = self.kept.seen();
        let todo = self.look(inner, at);
        inner.pending = todo.into_iter().collect();
        self.read_mail(inner);
        inner.phase = Phase::Reading;
    }

    /// Lists the logs and takes the subagents it found, with those under a folder it could not read as last listed, and
    /// how many places it could not read.
    fn listed(&self, inner: &mut Inner, at: Timestamp) -> Listing {
        let mut listing = Listing::of(&self.places, &mut inner.folders, at);
        self.count_folders(listing.read);
        for (session, metas) in mem::take(&mut inner.metas) {
            let stand: Vec<Meta> = metas
                .into_iter()
                .filter(|meta| listing.missed(&meta.path))
                .collect();
            if !stand.is_empty() {
                listing.metas.entry(session).or_default().extend(stand);
            }
        }
        inner.metas = mem::take(&mut listing.metas);
        inner.unlisted = listing.unread.len();
        listing
    }

    /// Lists the logs: a log gone is forgotten, a new one held, a shorter one or another file read from its start; one under a
    /// folder or file the listing could not read stands as last read. Returns those with bytes past what was read, and
    /// the new ones.
    fn look(&self, inner: &mut Inner, at: Timestamp) -> Vec<PathBuf> {
        let listing = self.listed(inner, at);
        let present: BTreeSet<&Path> = listing
            .found
            .iter()
            .map(|found| found.path.as_path())
            .collect();
        let gone: Vec<PathBuf> = inner
            .logs
            .keys()
            .filter(|path| !present.contains(path.as_path()) && !listing.missed(path))
            .cloned()
            .collect();
        for path in gone {
            inner.logs.remove(&path);
            inner.pending.remove(&path);
            self.kept.forget(&path);
        }
        let mut todo = Vec::new();
        for found in listing.found {
            let held = inner.logs.entry(found.path.clone()).or_insert_with(|| {
                todo.push(found.path.clone());
                Held::new(found.kind)
            });
            let another = held.log.file.is_some_and(|file| file != found.file);
            if another || found.size < held.log.cursor.offset() {
                *held = Held::new(found.kind);
            }
            held.log.file = Some(found.file);
            held.log.changed = found.changed;
            if (another || found.size != held.log.cursor.offset())
                && todo.last() != Some(&found.path)
            {
                todo.push(found.path);
            }
        }
        todo
    }

    /// Reads one piece of `path` past `cursor`.
    fn grow(&self, path: &Path, cursor: &Cursor, prices: &Prices) -> Grown {
        let size = fs::symlink_metadata(path).map_or(0, |meta| meta.len());
        self.count(1);
        cursor.grow(
            path,
            size,
            LogReader {
                reader: &mut self.reader(),
                piece: self.piece,
                prices,
                launchers: &self.places.harness,
            },
        )
    }

    /// Reads `path` to its end, a piece at a time, keeping each piece's read.
    fn read_whole(&self, inner: &mut Inner, path: &Path) {
        loop {
            let Some(held) = inner.logs.get_mut(path) else {
                return;
            };
            let grown = self.grow(path, &held.log.cursor, &inner.prices);
            let done = grown.done;
            self.apply(path, held, grown, &mut inner.words);
            if done {
                return;
            }
        }
    }

    /// Takes a piece's read and keeps it.
    fn apply(&self, path: &Path, held: &mut Held, grown: Grown, words: &mut Words) {
        held.log.cursor = grown.cursor;
        held.log.add(&grown.entries, words);
        let mut unsaved = mem::take(&mut held.unsaved);
        unsaved.extend(grown.entries);
        match self.kept.save(path, &held.log, held.entries, &unsaved) {
            Ok(entries) => held.entries = entries,
            Err(error) => {
                held.unsaved = unsaved;
                tracing::warn!(
                    path = %self.places.kept.display(),
                    %error,
                    "co usage: kept at the next read that moves it"
                );
            }
        }
    }

    /// Adds the Claude ids the live ones of `records` name to those seen before, keeping them when they grew.
    fn see(&self, inner: &mut Inner, records: &Sessions) {
        let mut grew = false;
        for record in records.0.iter().filter(|record| record.alive()) {
            let Some(host) = record
                .host_session_id
                .as_ref()
                .filter(|host| !host.is_empty())
            else {
                continue;
            };
            for id in record.conversations() {
                grew |= inner
                    .seen
                    .entry(host.clone())
                    .or_default()
                    .insert(id.to_owned());
            }
        }
        if grew && let Err(error) = self.kept.keep_seen(&inner.seen) {
            tracing::warn!(path = %self.places.kept.display(), %error, "co usage: the sessions seen stay unkept");
        }
    }
}

/// `usage.read`, answered from the tally at the time of the ask.
impl Serves for Tally {
    type Route = UsageRoute;
    type Error = Infallible;

    fn serve(&self, ask: Ask) -> Result<Document, Infallible> {
        Ok(self.served(&ask, Timestamp::now()))
    }
}
