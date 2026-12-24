//! Asks nobody has begun: ten minutes after a member got one, a first read of a pull request moves to a free member of
//! the same role. Any that stays is told once: a review to its reader, and each to its asker, with what the member
//! does now. One that stood open when the daemon started, that is older than a day, or whose pull request merged or
//! closed is no news.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::io;
use std::sync::Arc;
use std::time::{Duration, Instant};

use co_core::{Presence, PullRequestRef, Refusal, StaffRow, TEAM_LEAD, Work};
use co_github::NoCarry;
use co_messages::envelope::{MessageId, Seq};
use co_messages::members::KeptStaff;
use co_messages::messages::record::{Sent, Wake};
use co_messages::messages::room::Room;
use co_messages::msg::begun::Begun;
use co_messages::msg::moved::Move;
use co_messages::msg::notices::{NoticeError, WatcherSends};
use co_store::index::Index;
use co_store::roster::Directory;
use co_store::task::{Cast, Task};
use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::duty::{Duty, News, Tell};

/// How long a member has to begin an ask.
pub const BEGIN: SignedDuration = SignedDuration::from_mins(10);
/// How long an ask, or the turn it waited for, is news.
const FRESH: SignedDuration = SignedDuration::from_hours(24);
/// The most asks one pass tells of. More that run out together are a fault of the count, not of their readers.
const MOST: usize = 10;
/// How long the duty sleeps while no ask's time runs: the room's news wakes it.
const IDLE: Duration = Duration::from_secs(24 * 60 * 60);

/// Where the duty reads what each standing member does now.
pub trait Attendance: Send + 'static {
    /// A row for each standing member.
    fn rows(&self) -> Result<Vec<StaffRow>, Refusal>;
}

/// An open ask: the member that holds it, and its message.
type Held = (String, MessageId);

/// The duty, over the asks in the members' queues.
pub struct Unbegun<A> {
    /// The room the asks stand in, the staff, and what no member takes.
    pub sends: WatcherSends,
    /// Which asks their members have begun.
    pub begun: Arc<Begun>,
    /// The tasks, which hold each pull request's author and verdicts.
    pub staff: Arc<KeptStaff>,
    /// What each member does now.
    pub attendance: A,
    /// When each ask's time began to run, in the daemon's memory alone: a restart begins it anew.
    pub clocks: Clocks,
}

/// When each open ask's time began to run.
#[derive(Debug, Default)]
pub struct Clocks {
    began: BTreeMap<Held, Timestamp>,
    /// The open asks that get no time: those of the first look, those that are no news, and those that ran out with
    /// too many others. None before that look.
    passed_over: Option<BTreeSet<Held>>,
}

impl Clocks {
    /// Begins the time of each of `open` that has none at `now`, but for those passed over, begins anew one that ran
    /// into a hold that began at `held`, and forgets every other ask.
    fn run(&mut self, open: &BTreeSet<Held>, held: Option<Timestamp>, now: Timestamp) {
        self.began.retain(|ask, _| open.contains(ask));
        let passed_over = self.passed_over.get_or_insert_with(|| open.clone());
        passed_over.retain(|ask| open.contains(ask));
        for ask in open.difference(passed_over) {
            let began = self.began.entry(ask.clone()).or_insert(now);
            if held.is_some_and(|held| held > *began) {
                *began = now;
            }
        }
    }

    /// Takes the time from `asks`, until each leaves its queue.
    fn pass_over(&mut self, asks: Vec<Held>) {
        self.began.retain(|ask, _| !asks.contains(ask));
        self.passed_over.get_or_insert_default().extend(asks);
    }

    /// The asks whose time is over at `now`.
    fn over(&self, now: Timestamp) -> Vec<Held> {
        let over = |began: &Timestamp| *began + BEGIN <= now;
        self.began
            .iter()
            .filter(|(_, began)| over(began))
            .map(|(ask, _)| ask.clone())
            .collect()
    }

    /// When the next ask's time ends after `now`.
    fn next(&self, now: Timestamp) -> Option<Timestamp> {
        self.began
            .values()
            .map(|began| *began + BEGIN)
            .filter(|end| *end > now)
            .min()
    }
}

/// The asks told, each once.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct UnbegunTold(BTreeSet<Held>);

/// Why a pass stopped.
#[derive(Debug, Error)]
pub enum UnbegunError {
    /// The tasks, the roster or the members' states did not read.
    #[error(transparent)]
    Staff(#[from] Refusal),
    /// An ask's move was not logged.
    #[error(transparent)]
    Move(#[from] NoticeError),
}

/// A pull request as the task that links it tells of a review its author asks.
struct Review {
    pr: PullRequestRef,
    /// The members with a verdict on it, its author's own included.
    judged: BTreeSet<String>,
    /// When the reader's turn came; none where every reader's is there from the start.
    turn: Option<Turn>,
}

/// The turn of a reader that reads last, after other reviewers' approves.
enum Turn {
    /// Some of those approves are missing.
    Ahead,
    /// The last verdict before it was given then.
    Came(Timestamp),
}

impl Turn {
    /// When a review of this turn became its reader's: at the turn, else when it was asked.
    fn since(turn: Option<&Turn>, asked: Timestamp) -> Timestamp {
        match turn {
            Some(Turn::Came(at)) => asked.max(*at),
            Some(Turn::Ahead) | None => asked,
        }
    }
}

impl Review {
    /// The review `ask` asks of a member in the position `role`; none where it links no pull request, more than one,
    /// or one whose author did not send it.
    fn of(index: &Index, ask: &Sent, role: &str) -> Option<Review> {
        let pr = PullRequestRef::sole_link(&ask.text)?;
        let url = pr.to_string();
        let task = index.task_of(&url).ok().flatten()?;
        if task.prs.get(&url)? != task.member_id(&ask.sender) {
            return None;
        }
        let judged = task
            .thread(&url)
            .iter()
            .filter(|entry| entry.verdict().is_some())
            .map(|entry| task.member_id(&entry.event.session).to_owned())
            .collect();
        let turn = Turn::of(task, &url, role);
        Some(Review { pr, judged, turn })
    }
}

impl Turn {
    /// The turn on `url` of a member in the position `role`; none for a position that waits for no other.
    fn of(task: &Task, url: &str, role: &str) -> Option<Turn> {
        let thread = task.thread(url);
        let sha = Task::head(&thread);
        let required = task.required_at(url, &thread, sha);
        let last = |cast: &Cast<'_>| {
            cast.reads_last(&required)
                .iter()
                .any(|group| group.iter().any(|r| r == role))
        };
        if !last(&Cast::default()) {
            return None;
        }
        let Ok(reviews) = task.turns(&mut NoCarry).reviews(url, sha);
        if last(&Cast(reviews.into_values().collect())) {
            return Some(Turn::Ahead);
        }
        let given = thread.iter().filter(|entry| entry.verdict().is_some());
        given.map(|entry| entry.event.at.into()).max().map(Turn::Came)
    }
}

/// What a member does now, as its asker is told.
struct Doing(Presence);

impl fmt::Display for Doing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self.0 {
            Presence::Working => "at work",
            Presence::Idle => "waiting",
            Presence::Headless | Presence::Down => "asleep",
            Presence::Off => "off",
        })
    }
}

/// Whether `text` names a decision of the owner's, `P-` and its number: an ask that does is its reader's alone.
fn decided(text: &str) -> bool {
    text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
        .filter_map(|word| word.strip_prefix("P-"))
        .any(|number| !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()))
}

/// An ask whose time is over, as its member holds it.
struct Over {
    ask: Sent,
    /// Whether the member parked it before: it said when it comes back to it.
    kept: bool,
}

impl Over {
    /// Whether the one pull request it links merged or closed.
    fn settled(&self, index: &Index) -> bool {
        PullRequestRef::sole_link(&self.ask.text).is_some_and(|pr| {
            let url = pr.to_string();
            index.tasks().any(|task| task.settled.contains_key(&url))
        })
    }
}

/// The staff as a pass reads it, once.
struct Staffed<'a> {
    /// What each standing member does now.
    rows: &'a [StaffRow],
    /// The members' names.
    directory: &'a Directory,
}

/// The two members of an ask.
struct Between<'a> {
    /// Who holds it.
    reader: &'a StaffRow,
    /// Who gets its answer.
    asker: &'a StaffRow,
}

impl<A: Attendance> Unbegun<A> {
    /// The ask `held` names, while its member has neither begun nor answered it; none for a merge line, which waits on
    /// its merge.
    fn over(&self, (member, id): &Held) -> Option<Over> {
        if self.begun.holds(member, *id) {
            return None;
        }
        self.sends.room.read(|mailroom| {
            if mailroom.merge_line(*id).is_some() {
                return None;
            }
            let inbox = mailroom.inbox(member);
            Some(Over {
                ask: inbox.ask(*id)?.clone(),
                kept: inbox.kept(*id),
            })
        })
    }

    /// Whether `over` moved to a free one of `rows` in the reader's position: a first read asked of one member, which
    /// moved from none before, that no decision gives to its reader and its reader did not park.
    fn moved(&self, over: &Over, review: &Review, reader: &StaffRow, staff: &Staffed<'_>) -> Result<bool, NoticeError> {
        let ask = &over.ask;
        let stays = over.kept
            || ask.to.len() != 1
            || ask.moved_from.is_some()
            || decided(&ask.text)
            || review.judged.contains(&reader.session);
        if stays {
            return Ok(false);
        }
        let takes = |row: &&StaffRow| {
            row.role == reader.role
                && row.session != reader.session
                && row.session != ask.sender
                && !matches!(row.state, Presence::Working | Presence::Off)
                && !review.judged.contains(&row.session)
                && self.sends.limits.over(&row.name, Work::Message(&ask.text)).is_none()
        };
        let able: Vec<&str> = staff
            .rows
            .iter()
            .filter(takes)
            .map(|row| row.session.as_str())
            .collect();
        if able.is_empty() {
            return Ok(false);
        }
        let moving = Move {
            ask: ask.id,
            pr: &review.pr,
            from: &reader.session,
            able: &able,
            directory: staff.directory,
        };
        Ok(self.sends.move_on(&moving, &self.begun)?.is_some())
    }

    /// The word to a review's reader, and to the asker of any ask, that `over` waits unbegun.
    fn tells(
        &self,
        over: &Over,
        review: Option<&Review>,
        Between { reader, asker }: &Between<'_>,
        now: Timestamp,
    ) -> Vec<Tell> {
        let (first, doing, asked) = (&reader.name, Doing(reader.state), over.ask.id);
        let Some(Review { pr, .. }) = review else {
            let text = format!("{first} has not answered {asked} after ten minutes and is {doing}.");
            return vec![Tell::notice(&asker.session, text, Wake::Ride)];
        };
        let load = self
            .sends
            .room
            .read(|mailroom| mailroom.inbox(&asker.session).load(now.into()));
        let blocked = match asker.state != Presence::Working && load == 0 {
            true => format!("; {} has nothing else to do", asker.name),
            false => String::new(),
        };
        let waits = format!("{asked} waits unbegun for ten minutes: {pr}{blocked}.");
        let stands = format!("{first} has not begun {pr} after ten minutes and is {doing}.");
        vec![
            Tell::notice(&reader.session, waits, Wake::Now),
            Tell::notice(&asker.session, stands, Wake::Ride),
        ]
    }
}

impl<A: Attendance> Duty for Unbegun<A> {
    const NAME: &'static str = "unbegun";
    type Told = UnbegunTold;
    type Error = UnbegunError;

    fn every(&self, now: Timestamp) -> Duration {
        let next = self.clocks.next(now);
        next.map_or(IDLE, |next| now.duration_until(next).unsigned_abs())
    }

    fn news(&self) -> io::Result<Option<Box<dyn News>>> {
        Ok(Some(Box::new(Moved {
            room: Arc::clone(&self.sends.room),
            seen: (Seq::default(), 0),
        })))
    }

    fn pass(&mut self, told: &mut UnbegunTold, now: Timestamp) -> Result<Vec<Tell>, UnbegunError> {
        let open: BTreeSet<Held> = self.sends.room.read(|mailroom| {
            let queues = mailroom.queues(now.into()).into_iter();
            let open = queues
                .flat_map(|(member, asks)| asks.into_iter().map(|ask| (member.to_owned(), ask.id)))
                .collect();
            // Under the room's lock, as a call marks an ask: one that came since this look is not forgotten.
            self.begun.keep(&open);
            open
        });
        let members = self.staff.members()?;
        let held = members.roster.last_held().map(Timestamp::from);
        self.clocks.run(&open, held, now);
        told.0.retain(|ask| open.contains(ask));
        let over = self.clocks.over(now).into_iter();
        let waiting: Vec<(Held, Over)> = over
            .filter_map(|held| self.over(&held).map(|over| (held, over)))
            .collect();
        if waiting.is_empty() {
            return Ok(Vec::new());
        }
        let rows = &self.attendance.rows()?;
        let staff = Staffed {
            rows,
            directory: &members.directory,
        };
        let row = |member: &str| rows.iter().find(|row| row.session == member);
        let between = |(held, over): (Held, Over)| {
            let (reader, asker) = (row(&held.0)?, row(&over.ask.sender)?);
            Some((held, over, Between { reader, asker }))
        };
        let waiting: Vec<_> = waiting.into_iter().filter_map(between).collect();
        let reviews: Vec<_> = self.staff.read(|index, _| {
            let read = |(_, over, between): &(Held, Over, Between<'_>)| {
                (over.settled(index), Review::of(index, &over.ask, &between.reader.role))
            };
            waiting.iter().map(read).collect()
        })?;
        let (mut due, mut stale) = (Vec::new(), Vec::new());
        for ((held, over, between), (settled, review)) in waiting.into_iter().zip(reviews) {
            match review.as_ref().and_then(|review| review.turn.as_ref()) {
                Some(Turn::Ahead) => continue,
                Some(Turn::Came(at)) if *at + BEGIN > now => {
                    self.clocks.began.insert(held, *at);
                    continue;
                }
                Some(Turn::Came(_)) | None => {}
            }
            let turn = review.as_ref().and_then(|review| review.turn.as_ref());
            if !settled && now.duration_since(Turn::since(turn, over.ask.at.into())) <= FRESH {
                due.push((held, over, review, between));
            } else {
                stale.push(held);
            }
        }
        self.clocks.pass_over(stale);
        let new: Vec<Held> = due
            .iter()
            .map(|(held, ..)| held)
            .filter(|held| !told.0.contains(*held))
            .cloned()
            .collect();
        if new.len() > MOST {
            let text = format!(
                "{} asks ran ten minutes unbegun at once, so none of them is told.",
                new.len()
            );
            self.clocks.pass_over(new);
            return Ok(vec![Tell::notice(TEAM_LEAD, text, Wake::Ride)]);
        }
        let mut tells = Vec::new();
        for (held, over, review, between) in due {
            if let Some(review) = &review
                && self.moved(&over, review, between.reader, &staff)?
            {
                continue;
            }
            if told.0.insert(held) {
                tells.extend(self.tells(&over, review.as_ref(), &between, now));
            }
        }
        Ok(tells)
    }
}

/// A record the room logged, or a turn that ended: an ask came or left, or a member became free.
struct Moved {
    room: Arc<Room>,
    seen: (Seq, u64),
}

impl News for Moved {
    fn wait(&mut self) -> io::Result<()> {
        loop {
            let (room, seen) = (&self.room, self.seen);
            let now = room.wait(Instant::now() + IDLE, |mailroom| {
                Some((mailroom.seq(), room.served())).filter(|now| *now != seen)
            });
            if let Some(now) = now {
                self.seen = now;
                return Ok(());
            }
        }
    }
}
