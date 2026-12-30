//! The mailroom as the daemon's answers share it: one lock around it, and every waiter woken after each change. A
//! daemon serves before its log is open; every answer waits until it is.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    process,
    sync::{
        Arc,
        Condvar,
        Mutex,
        MutexGuard,
        OnceLock,
        atomic::{
            AtomicBool,
            AtomicU64,
            Ordering,
        },
    },
    time::Instant,
};

use co_core::{
    At,
    Deadline as _,
    PullRequestRef,
    Refusal,
    RunRef,
    Sha,
    TaskId,
    Whole as _,
};
use co_github::RunStand;
use co_store::{
    Needed,
    Stands,
    raised::{
        TaskQuestions,
        TellsQuestions,
    },
    roster::Directory,
};

use crate::{
    envelope::Received,
    msg::decisions::LogEnd,
};

use super::{
    mailroom::{
        Mailroom,
        MailroomError,
        Runners,
        Tail,
    },
    record::{
        Ending,
        MessageId,
        Met,
        Record,
        Sent,
        Settling,
        Until,
    },
};

/// The daemon's [`Mailroom`], shared by every `msg.*` answer.
pub struct Room {
    mailroom: OnceLock<Opened>,
    changed: Condvar,
    /// The lock a wait for the open looks under, so none looks between the open and its wake and sleeps past it.
    opening: Mutex<()>,
    opened: Condvar,
    /// How many waits each member has parked now.
    waiting: Mutex<BTreeMap<String, usize>>,
    /// How many normal turn ends members' Stop hooks counted (`msg.ended`) since the daemon started: each says a
    /// session got an answer from its plan.
    served: AtomicU64,
    moves: Moves,
    /// Whether the changes outside the mailroom are heard no more, so the counts in `moves` stand still.
    deaf: AtomicBool,
    /// The pull requests that conflict with their base.
    mending: Mutex<BTreeMap<PullRequestRef, Mending>>,
}

/// Who mends a pull request's conflict with its base.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mending {
    /// The head that conflicts. At another one nobody has tried it yet.
    pub head: Sha,
    /// The member's name.
    pub by: String,
}

/// A part of the company's state that changes outside the mailroom.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Part {
    /// The tasks and the decisions.
    Store,
    /// The members' sessions.
    Staff,
    /// The pull requests, as GitHub tells of them.
    Prs,
    /// What the daemon keeps of the open requests, which each look at GitHub renews.
    Looks,
    /// Whose move an open request waits for.
    Movers,
    /// Which merges this program holds, as the daemon learns it.
    Served,
    /// Whose finished change waits for a place among the ready requests.
    Line,
    /// How the reviews of the open requests stand.
    Seats,
    /// Where the buttons of the owner's list stand.
    Buttons,
    /// Which pull requests conflict with their base, and who mends them.
    Conflicts,
    /// The owner's answers to the items of the list, and how far they read each talk.
    Answers,
    /// What the owner's page never shows.
    Unnamed,
    /// Whether this machine builds quietly.
    Quiet,
    /// The last look at the machine's disk.
    Disk,
    /// The deployments that go on.
    Deploys,
    /// The test runs: this machine's queue, and GitHub's checks as last read.
    Runs,
    /// What the threads of a chat are to hear.
    Chat,
}

/// How often each part changed since the daemon started.
#[derive(Default)]
struct Moves {
    store: AtomicU64,
    staff: AtomicU64,
    prs: AtomicU64,
    looks: AtomicU64,
    movers: AtomicU64,
    served: AtomicU64,
    line: AtomicU64,
    seats: AtomicU64,
    buttons: AtomicU64,
    conflicts: AtomicU64,
    answers: AtomicU64,
    unnamed: AtomicU64,
    quiet: AtomicU64,
    disk: AtomicU64,
    deploys: AtomicU64,
    runs: AtomicU64,
    chat: AtomicU64,
}

impl Moves {
    fn of(&self, part: Part) -> &AtomicU64 {
        match part {
            Part::Store => &self.store,
            Part::Staff => &self.staff,
            Part::Prs => &self.prs,
            Part::Looks => &self.looks,
            Part::Movers => &self.movers,
            Part::Served => &self.served,
            Part::Line => &self.line,
            Part::Seats => &self.seats,
            Part::Buttons => &self.buttons,
            Part::Conflicts => &self.conflicts,
            Part::Answers => &self.answers,
            Part::Unnamed => &self.unnamed,
            Part::Quiet => &self.quiet,
            Part::Disk => &self.disk,
            Part::Deploys => &self.deploys,
            Part::Runs => &self.runs,
            Part::Chat => &self.chat,
        }
    }
}

impl TellsQuestions for Room {
    fn of(&self, tasks: &[TaskId]) -> Result<TaskQuestions, Refusal> {
        Ok(self.read(|mailroom| mailroom.told_of(tasks)))
    }
}

impl Room {
    /// `mailroom`, shared, answering at once.
    #[cfg(feature = "test-helpers")]
    pub fn of(mailroom: Mailroom) -> Room {
        let room = Room::opening();
        room.open(mailroom);
        room
    }

    /// A room whose mailroom is still to open: every answer waits for [`Room::open`].
    pub fn opening() -> Room {
        Room {
            mailroom: OnceLock::new(),
            changed: Condvar::new(),
            opening: Mutex::default(),
            opened: Condvar::new(),
            waiting: Mutex::default(),
            served: AtomicU64::new(0),
            moves: Moves::default(),
            deaf: AtomicBool::new(false),
            mending: Mutex::default(),
        }
    }

    /// Puts the opened `mailroom` in the room, and wakes every answer waiting for it. A room holds one mailroom: a
    /// second is dropped.
    pub fn open(&self, mailroom: Mailroom) {
        let opened = Opened {
            tail: mailroom.tail(),
            mailroom: Mutex::new(mailroom),
        };
        // Set under the lock the waiters look under, so none looks between the set and the wake and sleeps past it.
        let looking = self.opening.lock().unwrap_or_else(|_| Room::poisoned());
        if self.mailroom.set(opened).is_err() {
            tracing::warn!(
                "co daemon: a second mailroom was opened into the room and dropped"
            );
        }
        self.opened.notify_all();
        drop(looking);
    }

    /// Whether `member` may open `sent`: its sender, whom it reached, and of an answer who asked, wherever it lies.
    pub(crate) fn opens(&self, member: &str, sent: &Sent) -> Result<bool, Refusal> {
        let reached = |mailroom: &Mailroom| mailroom.reached(member, sent.id);
        if sent.opens_to(member) || self.read(reached) {
            return Ok(true);
        }
        let asked = sent.reply.filter(|_| sent.answer);
        let asked = asked.map(|id| self.message(id)).transpose()?.flatten();
        Ok(asked.is_some_and(|asked| asked.sender == member))
    }

    /// Takes which member's chat runs each action from now on. Where mail changed hands with it, every waiter looks again.
    /// `staff` is how far the staff log was read for it; none while the seats of the reviews are not known yet.
    pub fn run(&self, runners: Runners, staff: Option<LogEnd>) {
        let moved = self.lock().run(runners, staff);
        if moved {
            self.changed.notify_all();
        }
    }

    /// Counts a member's normal turn end, and wakes every waiter to look again.
    pub fn serve(&self) {
        self.served.fetch_add(1, Ordering::SeqCst);
        self.wake();
    }

    /// Counts a change of `part`, and wakes every waiter to look again.
    pub fn moved(&self, part: Part) {
        self.moves.of(part).fetch_add(1, Ordering::SeqCst);
        self.wake();
    }

    /// How many changes of `part` [`Room::moved`] counted.
    pub fn moves(&self, part: Part) -> u64 {
        self.moves.of(part).load(Ordering::SeqCst)
    }

    /// Takes `found` for every pull request that conflicts with its base now. Another answer than the last is
    /// a change.
    pub fn conflicts(&self, found: BTreeMap<PullRequestRef, Mending>) {
        let mut mending = self.mending.lock().whole();
        let news = *mending != found;
        *mending = found;
        drop(mending);
        if news {
            self.moved(Part::Conflicts);
        }
    }

    /// Who mends the conflict that `pr` has at `head`; none where none is known.
    pub fn mended_by(&self, pr: &PullRequestRef, head: &Sha) -> Option<String> {
        let mending = self.mending.lock().whole();
        mending
            .get(pr)
            .filter(|mending| mending.head == *head)
            .map(|mending| mending.by.clone())
    }

    /// Records that no change outside the mailroom is counted from now on, and wakes every waiter to look again.
    pub fn deafen(&self) {
        self.deaf.store(true, Ordering::SeqCst);
        self.wake();
    }

    /// Whether [`Room::deafen`] said that such changes go uncounted.
    pub fn deaf(&self) -> bool {
        self.deaf.load(Ordering::SeqCst)
    }

    /// Wakes every waiter to look at what changed outside the mailroom. Before the open nobody waits here, and the
    /// caller goes on: whoever waits for the open looks after it.
    pub fn wake(&self) {
        let opening = self.opening.lock().unwrap_or_else(|_| Room::poisoned());
        let opened = self.mailroom.get();
        drop(opening);
        if let Some(opened) = opened {
            // Taken and let go so no waiter looks between the change and the wake and sleeps past it.
            drop(opened.lock());
            self.changed.notify_all();
        }
    }

    /// How many normal turn ends [`Room::serve`] counted.
    pub fn served(&self) -> u64 {
        self.served.load(Ordering::SeqCst)
    }

    /// What `look` reads from the mailroom's index, under its lock. Every answer waits while it holds the lock, so
    /// `look` reads memory alone: no file, subprocess or network, and no formatting of the reply.
    pub fn read<T>(&self, look: impl FnOnce(&Mailroom) -> T) -> T {
        look(&self.lock())
    }

    /// The messages that `member` read at `at` or later, of the last ones it read, but for those that the watcher's `duty` sent
    /// since then.
    pub fn read_beside(
        &self,
        duty: &str,
        member: &str,
        at: At,
    ) -> Result<Vec<MessageId>, Refusal> {
        let mut beside = Vec::new();
        for id in self.read(|mailroom| mailroom.inbox(member).read_since(at)) {
            let sent = self.message(id)?;
            let is_of_duty = sent.is_some_and(|sent| {
                sent.at >= at && sent.teller.is_some_and(|teller| teller.duty == duty)
            });
            if !is_of_duty {
                beside.push(id);
            }
        }
        Ok(beside)
    }

    /// The messages `ids` as a session receives them, by the names of `directory`; without those that the log does not hold.
    pub fn received(
        &self,
        ids: &[MessageId],
        directory: &Directory,
    ) -> Result<Vec<Received>, Refusal> {
        let mut received = Vec::new();
        for id in ids {
            if let Some(sent) = self.message(*id)? {
                received.push(Received::of(&sent, directory).map_err(Refusal::of)?);
            }
        }
        Ok(received)
    }

    /// The message `id`, read from the log; none where it holds none.
    pub(crate) fn message(&self, id: MessageId) -> Result<Option<Sent>, Refusal> {
        self.read(|mailroom| mailroom.line(id))
            .map(|line| line.message())
            .transpose()
            .map_err(|e| Refusal::new(format!("the daemon's log cannot be read: {e}")))
    }

    /// What `publish` answers once the records `stage` picks are on disk and folded in. One append runs at a time,
    /// under the writers' lock. `stage` looks under the mailroom's lock and picks the records and what `publish`
    /// needs; they are written and synced without that lock, so answers read the mailroom meanwhile and none sees a
    /// line before it is synced; then they are folded in, `publish` looks under the mailroom's lock again, and every
    /// waiter looks again. A stage, or a check of its records, that refuses writes nothing. With the records goes the
    /// word to each member whose parked asks they return.
    pub fn append<S, T, E>(
        &self,
        stage: impl FnOnce(&Mailroom) -> Result<(Vec<Record>, S), E>,
        publish: impl FnOnce(&Mailroom, S) -> T,
    ) -> Result<T, Unappended<E>> {
        let told = |mailroom: &Mailroom| {
            let (mut records, staged) = stage(mailroom)?;
            records.extend(mailroom.returning(&records));
            Ok((records, staged))
        };
        self.append_alone(told, publish)
    }

    /// [`Room::append`] of the records `stage` picks and no other.
    fn append_alone<S, T, E>(
        &self,
        stage: impl FnOnce(&Mailroom) -> Result<(Vec<Record>, S), E>,
        publish: impl FnOnce(&Mailroom, S) -> T,
    ) -> Result<T, Unappended<E>> {
        let opened = self.after_open();
        let mut writing = opened.writing();
        let looked = opened.lock();
        let (records, staged) = stage(&looked).map_err(Unappended::Refused)?;
        looked.allows(&records).map_err(Unappended::Unlogged)?;
        drop(looked);
        let wrote = writing.write(&records).map_err(Unappended::Unlogged)?;
        let mut mailroom = opened.lock();
        mailroom.fold(&records, wrote);
        let answer = publish(&mailroom, staged);
        drop(mailroom);
        drop(writing);
        self.changed.notify_all();
        Ok(answer)
    }

    /// Marks read, in one append, each of `reader`'s unread messages that `ids` names, and answers them in the order
    /// logged. An id of another member's message, of one read already or of none marks nothing; with none to mark,
    /// nothing is appended.
    pub fn mark_read(
        &self,
        reader: &str,
        ids: &[MessageId],
        at: At,
    ) -> Result<Vec<MessageId>, MailroomError> {
        self.append(
            |mailroom| Ok(mailroom.marking_read(reader, ids, at)),
            |_, marked| marked,
        )
        .map_err(Unappended::flat)
    }

    /// Logs that `pr` settled as `how` says, read from GitHub at `at`, which returns each ask parked until then to its
    /// member's queue and answers or ends each open merge line naming it; whether it logged. A pull request no ask
    /// waits on logs nothing.
    pub fn settle(
        &self,
        pr: &PullRequestRef,
        at: At,
        how: Settling,
    ) -> Result<bool, MailroomError> {
        self.settle_beside(pr, at, how, &BTreeSet::new())
    }

    /// The same, with no notice of the merge to those of `asked`, whom another message tells of it.
    pub fn settle_beside(
        &self,
        pr: &PullRequestRef,
        at: At,
        how: Settling,
        asked: &BTreeSet<String>,
    ) -> Result<bool, MailroomError> {
        self.append(
            |mailroom| {
                let records = mailroom.settling(pr, at, how, asked);
                let logged = !records.is_empty();
                Ok((records, logged))
            },
            |_, logged| logged,
        )
        .map_err(Unappended::flat)
    }

    /// Logs how each of `needs` stands that has come or never comes, as read at `at`, which returns each ask parked until
    /// it to its member's queue. One that no ask waits for, or that is still open, logs nothing.
    pub fn meet(&self, needs: &[Needed], at: At) -> Result<(), MailroomError> {
        let staged = |mailroom: &Mailroom| {
            let over = needs.iter().filter(|one| one.stands != Stands::Open);
            let waited =
                over.filter(|one| mailroom.needs().any(|need| *need == one.need));
            let met = waited.map(|one| {
                Record::Met(Met {
                    until: Until::Need(one.need.clone()),
                    at,
                    stands: one.stands,
                })
            });
            Ok((met.collect(), ()))
        };
        self.append(staged, |_, ()| ()).map_err(Unappended::flat)
    }

    /// Logs that `ending` of `pr` came at `at`, which takes each item waiting on it off the owner's list and tells the
    /// managers who added them. A pull request no item waits on logs nothing.
    pub fn end_items(
        &self,
        pr: &PullRequestRef,
        ending: &Ending,
        at: At,
    ) -> Result<(), MailroomError> {
        self.append(
            |mailroom| Ok((mailroom.ending(pr, ending, at), ())),
            |_, ()| (),
        )
        .map_err(Unappended::flat)
    }

    /// Logs what `run`, which stands as `now` at `at`, changes: the items it ends, off the owner's list, and its end after
    /// an approval, each told to the managers who added them. A run that changes none logs nothing.
    pub fn run_moved(
        &self,
        run: &RunRef,
        now: &RunStand,
        at: At,
    ) -> Result<(), MailroomError> {
        self.append(
            |mailroom| Ok((mailroom.run_moved(run, now, at), ())),
            |_, ()| (),
        )
        .map_err(Unappended::flat)
    }

    /// Appends `records` as they are.
    #[cfg(feature = "test-helpers")]
    pub fn add(&self, records: Vec<Record>) -> Result<(), MailroomError> {
        self.append_alone(|_| Ok((records, ())), |_, ()| ())
            .map_err(Unappended::flat)
    }

    /// The message logged as `id`.
    #[cfg(feature = "test-helpers")]
    #[expect(
        clippy::panic,
        reason = "a test that reads a message nobody logged fails"
    )]
    pub fn logged(&self, id: MessageId) -> Sent {
        self.read(|mailroom| mailroom.line(id))
            .unwrap_or_else(|| panic!("{id} is not logged"))
            .message()
            .unwrap_or_else(|e| panic!("{e}"))
    }

    /// What `member` was sent, oldest first.
    #[cfg(feature = "test-helpers")]
    pub fn texts(&self, member: &str) -> Result<Vec<String>, MailroomError> {
        let sent = self.read(Mailroom::written).messages(member)?;
        Ok(sent.into_iter().map(|sent| sent.text).collect())
    }

    /// The first `Some` that `ready` finds, looking now and after each change, or `None` once `deadline` passes. The
    /// lock is let go while it waits, and `ready` runs under it. Every wait ends by its deadline, so a waiter whose
    /// caller hung up holds its thread no longer than that.
    pub fn wait<T>(
        &self,
        deadline: Instant,
        ready: impl FnMut(&Mailroom) -> Option<T>,
    ) -> Option<T> {
        self.wait_holding(deadline, ready, ())
    }

    /// [`Room::wait`] for `member`, which counts as waiting until it returns, so a send to it says its session took the
    /// ring. The count ends before the mailroom's lock is let go, so no send after the wait found sees it.
    pub fn wait_as<T>(
        &self,
        member: &str,
        deadline: Instant,
        ready: impl FnMut(&Mailroom) -> Option<T>,
    ) -> Option<T> {
        self.wait_holding(deadline, ready, ParkedWait::of(self, member))
    }

    /// [`Room::wait`], dropping `held` while it still holds the mailroom's lock: whatever `held` counts ends before
    /// any other answer looks at the mailroom again.
    pub fn wait_holding<T, H>(
        &self,
        deadline: Instant,
        mut ready: impl FnMut(&Mailroom) -> Option<T>,
        held: H,
    ) -> Option<T> {
        let mut mailroom = self.lock();
        let found = loop {
            if let Some(found) = ready(&mailroom) {
                break Some(found);
            }
            let Some(left) = deadline.left() else {
                break None;
            };
            mailroom = self
                .changed
                .wait_timeout(mailroom, left)
                .unwrap_or_else(|_| Room::poisoned())
                .0;
        };
        drop(held);
        drop(mailroom);
        found
    }

    /// Whether a wait of `member`'s is parked here. Asked in a [`Room::append`]'s publish, it is a wait the append's
    /// message wakes: a woken wait needs the mailroom's lock to leave, so none leaves before the publish ends.
    pub fn parked(&self, member: &str) -> bool {
        self.waits().contains_key(member)
    }

    fn waits(&self) -> MutexGuard<'_, BTreeMap<String, usize>> {
        self.waiting.lock().unwrap_or_else(|_| Room::poisoned())
    }

    /// The mailroom, once it opened: an answer before then waits for the open.
    fn lock(&self) -> MutexGuard<'_, Mailroom> {
        self.after_open().lock()
    }

    /// The opened mailroom, once it is.
    fn after_open(&self) -> &Opened {
        let mut opening = self.opening.lock().unwrap_or_else(|_| Room::poisoned());
        loop {
            if let Some(opened) = self.mailroom.get() {
                drop(opening);
                return opened;
            }
            opening = self
                .opened
                .wait(opening)
                .unwrap_or_else(|_| Room::poisoned());
        }
    }

    /// An answer panicked while it held the mailroom, which may be half folded. Serving on would answer from that
    /// state, so the daemon stops, and launchd starts it again from the log on disk. Only the room's locks stop it:
    /// what the daemon's other locks hold is put there whole or read again from its file, so an answer after a panic
    /// takes it as it stands.
    fn poisoned() -> ! {
        tracing::error!(
            "co daemon: an answer panicked holding the mailroom; stopping, to fold it again from the log"
        );
        process::abort()
    }
}

/// Why [`Room::append`] logged nothing: its stage refused, with its own error, or the log refused or failed to take
/// the records.
#[derive(Debug)]
pub enum Unappended<E> {
    /// The stage's refusal.
    Refused(E),
    /// The log's.
    Unlogged(MailroomError),
}

impl<E> Unappended<E> {
    /// The stage's error, or the one `unlogged` makes of the log's.
    pub fn or(self, unlogged: impl FnOnce(MailroomError) -> E) -> E {
        match self {
            Unappended::Refused(error) => error,
            Unappended::Unlogged(error) => unlogged(error),
        }
    }
}

impl Unappended<MailroomError> {
    /// The error, the stage's or the log's.
    pub fn flat(self) -> MailroomError {
        self.or(|error| error)
    }
}

/// An opened mailroom and the writers' lock its appends take first.
struct Opened {
    mailroom: Mutex<Mailroom>,
    tail: Arc<Mutex<Tail>>,
}

impl Opened {
    fn lock(&self) -> MutexGuard<'_, Mailroom> {
        self.mailroom.lock().unwrap_or_else(|_| Room::poisoned())
    }

    /// The writers' lock. A panic while one held it may have left a line half written: the daemon stops, as for the
    /// mailroom's.
    fn writing(&self) -> MutexGuard<'_, Tail> {
        self.tail.lock().unwrap_or_else(|_| Room::poisoned())
    }
}

/// A member's wait, counted in its room until dropped, a wait that unwinds included.
struct ParkedWait<'a> {
    room: &'a Room,
    member: &'a str,
}

impl<'a> ParkedWait<'a> {
    fn of(room: &'a Room, member: &'a str) -> ParkedWait<'a> {
        *room.waits().entry(member.to_owned()).or_default() += 1;
        ParkedWait { room, member }
    }
}

impl Drop for ParkedWait<'_> {
    fn drop(&mut self) {
        let mut waits = self.room.waits();
        if let Some(count) = waits.get_mut(self.member) {
            *count -= 1;
            if *count == 0 {
                waits.remove(self.member);
            }
        }
    }
}
