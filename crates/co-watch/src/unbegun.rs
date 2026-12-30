//! Asks nobody has begun: ten minutes after a member got one, a first read of a pull request or an ask to a role moves to
//! a free member of the same role. Any that stays is told once: a review to its reader, and each to its asker, with what the member
//! does now. One that stood open when the daemon started, that is older than a day, or whose pull request merged or
//! closed is no news.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt,
    io,
    sync::Arc,
    time::Duration,
};

use co_core::{
    DecisionId,
    MANAGER,
    Presence,
    PullRequestRef,
    Refusal,
    StaffRow,
    TEAM_LEAD,
    WATCHER,
    Work,
};
use co_messages::{
    answer::{
        Answer,
        Asking,
    },
    envelope::{
        MessageId,
        Seq,
    },
    members::KeptStaff,
    messages::{
        mailroom::Mailroom,
        record::{
            Matter,
            Sent,
            Wake,
        },
        room::Room,
    },
    msg::{
        begun::Begun,
        moved::{
            Move,
            MoveRoute,
        },
        notices::{
            NoticeError,
            WatcherSends,
        },
    },
};
use co_store::{
    index::Index,
    roster::Directory,
};
use jiff::{
    SignedDuration,
    Timestamp,
};
use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    alone::Alone as _,
    duty::{
        Duty,
        News,
        PassError,
        Tell,
        To,
        news::CountNews,
    },
};

/// How long a member has to begin an ask.
pub const BEGIN: SignedDuration = SignedDuration::from_mins(10);
/// How long an ask is news.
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

/// A pull request as the task that links it tells of a review its author asks.
struct Review {
    pr: PullRequestRef,
    /// The session of the member that linked it.
    author: String,
    /// The members with a verdict on it, its author's own included.
    judged: BTreeSet<String>,
}

impl Review {
    /// The review `ask` asks; none where it asks for more or for none, or for one of a pull request that neither its author nor the
    /// watcher asks about.
    fn of(index: &Index, ask: &Sent) -> Option<Review> {
        let pr = ask.sole_verdict()?;
        let subject = (&pr).into();
        let task = index.task_of(&subject).ok().flatten()?;
        let author = task.member_id(task.prs.get(&pr)?).to_owned();
        if ask.sender != WATCHER && author != task.member_id(&ask.sender) {
            return None;
        }
        let judged = task
            .thread(&subject)
            .iter()
            .filter(|entry| entry.verdict().is_some())
            .map(|entry| task.member_id(&entry.event.session).to_owned())
            .collect();
        Some(Review { pr, author, judged })
    }

    /// Who gets the answer to the watcher's call of `reader`: the author. None where it asks the author itself, or one
    /// whose seat no other member takes.
    fn author_of_call(&self, reader: &StaffRow) -> Option<&str> {
        let alone = [TEAM_LEAD, MANAGER].contains(&reader.role.as_str());
        (!alone && reader.session != self.author).then_some(&self.author)
    }
}

/// What a member does now, as its asker is told.
struct Doing(Presence);

impl fmt::Display for Doing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self.0 {
            Presence::Working => "at work",
            Presence::Idle => "waiting",
            Presence::Stuck => "stuck at a question in its window",
            Presence::Headless | Presence::Down => "asleep",
            Presence::Off => "off",
        })
    }
}

/// An ask whose time is over, as its member holds it.
struct Over {
    ask: Sent,
    /// Whether the member parked it before: it said when it comes back to it.
    kept: bool,
    /// Whether the member read it.
    read: bool,
}

impl Over {
    /// Whether the one pull request whose verdict answers it merged or closed.
    fn settled(&self, index: &Index) -> bool {
        self.ask
            .sole_verdict()
            .is_some_and(|pr| index.tasks().any(|task| task.settled.contains_key(&pr)))
    }

    /// Whether no move takes it from `reader`: it went to several, moved before or names a decision of the owner's, or the
    /// reader parked it, judged the pull request it asks a review of, or read it and may be writing the
    /// answer: it works, or a wake runs it.
    fn stays(&self, review: Option<&Review>, reader: &StaffRow) -> bool {
        self.kept
            || self.ask.to.len() != 1
            || self.ask.moved_from.is_some()
            || DecisionId::named_in(&self.ask.text).next().is_some()
            || match review {
                Some(review) => review.judged.contains(&reader.session),
                None => {
                    self.read
                        && matches!(reader.state, Presence::Working | Presence::Headless)
                }
            }
    }
}

/// The staff as a pass reads it, once.
struct Staffed<'a> {
    /// What each standing member does now.
    rows: &'a [StaffRow],
    /// The members' names.
    directory: &'a Directory,
}

impl Staffed<'_> {
    /// Who may take `over` in `reader`'s place: a free member of its role that may get it.
    fn able(
        &self,
        sends: &WatcherSends,
        over: &Over,
        review: Option<&Review>,
        reader: &StaffRow,
    ) -> Vec<&str> {
        let (ask, set) = (&over.ask, sends.settings.now());
        let takes = |row: &&StaffRow| {
            row.role == reader.role
                && row.session != reader.session
                && row.session != ask.sender
                && review.is_none_or(|review| {
                    row.session != review.author && !review.judged.contains(&row.session)
                })
                && !matches!(
                    row.state,
                    Presence::Working | Presence::Stuck | Presence::Off
                )
                && set
                    .limits
                    .over(&row.name, Work::Message(&ask.text))
                    .is_none()
                && self.directory.resting(&row.session).is_none()
        };
        self.rows
            .iter()
            .filter(takes)
            .map(|row| row.session.as_str())
            .collect()
    }

    /// To whom its asker may give `over`; nobody where it stays with `reader`.
    fn by_hand(
        &self,
        sends: &WatcherSends,
        over: &Over,
        review: Option<&Review>,
        reader: &StaffRow,
    ) -> Vec<&str> {
        match over.stays(review, reader)
            || sends.settings.now().limits.alone(&over.ask.text)
            || reader.role == MANAGER
        {
            true => Vec::new(),
            false => self.able(sends, over, review, reader),
        }
    }

    /// The move of `over` from `reader` to one of `able`.
    fn moving<'m>(
        &'m self,
        over: &Over,
        review: Option<&'m Review>,
        reader: &'m StaffRow,
        able: &'m [&'m str],
    ) -> Move<'m> {
        Move {
            ask: over.ask.id,
            pr: review.map(|review| &review.pr),
            from: &reader.session,
            able,
            directory: self.directory,
        }
    }
}

/// The two members of an ask.
struct Between<'a> {
    /// Who holds it.
    reader: &'a StaffRow,
    /// Who gets its answer.
    asker: &'a StaffRow,
}

/// `msg.move`'s answer.
pub struct MovesByHand<A> {
    /// The room the asks stand in, the staff, and what no member takes.
    pub sends: WatcherSends,
    /// Which asks their members have begun.
    pub begun: Arc<Begun>,
    /// The members' names.
    pub staff: Arc<KeptStaff>,
    /// What each member does now.
    pub attendance: A,
}

impl<A: Attendance + Sync> Answer<MoveRoute> for MovesByHand<A> {
    /// Moves the caller's own ask in one write, so two members never answer it.
    fn answer(&self, asking: &Asking, id: MessageId) -> Result<String, Refusal> {
        let member = asking.member.as_str();
        let holder = self.sends.room.read(|mailroom| {
            let queues = mailroom.queues().into_iter();
            let mut held = queues.flat_map(|(member, asks)| {
                asks.into_iter().map(move |ask| (member.to_owned(), ask))
            });
            held.find(|(_, ask)| ask.id == id && ask.sender == member)
                .map(|(holder, _)| holder)
        });
        let holder = holder
            .ok_or_else(|| Refusal::new(format!("{id} is no open ask of yours")))?;
        let held = (holder, id);
        let begun = || {
            Refusal::new(format!(
                "{id} stays: its reader has begun it, or it waits for a merge"
            ))
        };
        let over = Over::of(&self.sends, &self.begun, &held).ok_or_else(begun)?;
        let (members, rows) = (self.staff.members()?, self.attendance.rows()?);
        let staff = Staffed {
            rows: &rows,
            directory: &members.directory,
        };
        let stays = || {
            Refusal::new(format!(
                "{id} stays: its reader works on it, parked it or alone may have it, it moved before, or nobody else is free"
            ))
        };
        let reader = rows
            .iter()
            .find(|row| row.session == held.0)
            .ok_or_else(stays)?;
        let review = self.staff.read(|index, _| Review::of(index, &over.ask))?;
        let able = staff.by_hand(&self.sends, &over, review.as_ref(), reader);
        let moving = staff.moving(&over, review.as_ref(), reader, &able);
        let to = self
            .sends
            .move_on(&moving, &self.begun)
            .map_err(Refusal::of)?;
        to.map(|to| members.directory.label(&to).to_owned())
            .ok_or_else(stays)
    }
}

impl Over {
    /// The ask `held` names, while its member has neither begun nor answered it; none for a merge line, which waits on
    /// its merge.
    fn of(sends: &WatcherSends, begun: &Begun, (member, id): &Held) -> Option<Over> {
        if begun.holds(member, *id) {
            return None;
        }
        sends.room.read(|mailroom| {
            if mailroom.merge_line(*id).is_some() {
                return None;
            }
            let inbox = mailroom.inbox(member);
            // One to an action goes with it, and is moved by nobody.
            let ask = inbox.ask(*id).filter(|ask| ask.action().is_none())?;
            Some(Over {
                ask: ask.clone(),
                kept: inbox.kept(*id),
                read: inbox.read_at(*id).is_some(),
            })
        })
    }
}

impl<A: Attendance> Unbegun<A> {
    /// Whether `over`, an ask for a review or to a role, moved to a free member in `reader`'s place.
    fn moved(
        &self,
        over: &Over,
        review: Option<&Review>,
        reader: &StaffRow,
        staff: &Staffed<'_>,
    ) -> Result<bool, NoticeError> {
        let address = &over.ask.address;
        let to_role = staff.directory.is_role(address) && address != MANAGER;
        if over.stays(review, reader) || (review.is_none() && !to_role) {
            return Ok(false);
        }
        let able = staff.able(&self.sends, over, review, reader);
        if able.is_empty() {
            return Ok(false);
        }
        let moving = staff.moving(over, review, reader, &able);
        Ok(self.sends.move_on(&moving, &self.begun)?.is_some())
    }

    /// The word to a review's reader, and to the asker of any ask, that `over` waits unbegun.
    fn tells(
        &self,
        over: &Over,
        review: Option<&Review>,
        Between { reader, asker }: &Between<'_>,
        staff: &Staffed<'_>,
    ) -> Vec<Tell> {
        let (first, doing, asked) = (&reader.name, Doing(reader.state), over.ask.id);
        let of = Matter::Message(asked);
        let Some(Review { pr, .. }) = review else {
            let able = staff.by_hand(&self.sends, over, None, reader);
            let moving = staff.moving(over, None, reader, &able);
            let next = self.sends.next_for(&moving, &self.begun);
            let way = next.map(|to| {
                let name = staff.directory.label(&to);
                format!(" {name} is free: `co msg move {asked}` gives it to them, where not {first} alone can answer.")
            });
            let text = format!(
                "{first} has not answered {asked} after ten minutes and is {doing}.{}",
                way.unwrap_or_default()
            );
            let to = match &over.ask.from {
                Some(from) => To::action(&asker.session, from.clone()),
                None => To::from(&asker.session),
            };
            return vec![Tell::notice(to, text, Wake::Ride).of(of)];
        };
        let load = self
            .sends
            .room
            .read(|mailroom| mailroom.inbox(&asker.session).load());
        let blocked = match asker.state != Presence::Working && load == 0 {
            true => format!("; {} has nothing else to do", asker.name),
            false => String::new(),
        };
        let waits = format!("{asked} waits unbegun for ten minutes: {pr}{blocked}.");
        let stands =
            format!("{first} has not begun {pr} after ten minutes and is {doing}.");
        let piece = |one: &StaffRow| To::piece(&one.session, [pr.clone()]);
        vec![
            Tell::notice(piece(reader), waits, Wake::Now).of(of.clone()),
            Tell::notice(piece(asker), stands, Wake::Ride).of(of),
        ]
    }
}

impl<A: Attendance> Duty for Unbegun<A> {
    const NAME: &'static str = "unbegun";
    const EVERY: Duration = IDLE;
    type Told = UnbegunTold;
    type Error = PassError;

    fn next(&self, now: Timestamp) -> Option<Timestamp> {
        self.clocks.next(now)
    }

    /// A record the room logged, or a turn that ended: an ask came or left, or a member became free.
    fn news(&self) -> io::Result<Option<Box<dyn News>>> {
        let count = |room: &Room, mailroom: &Mailroom| (mailroom.seq(), room.served());
        let first = Some((Seq::default(), 0));
        Ok(Some(Box::new(CountNews::since(
            first,
            &self.sends.room,
            count,
        ))))
    }

    fn pass(
        &mut self,
        told: &mut UnbegunTold,
        now: Timestamp,
    ) -> Result<Vec<Tell>, PassError> {
        let open: BTreeSet<Held> = self.sends.room.read(|mailroom| {
            let queues = mailroom.queues().into_iter();
            let open = queues
                .flat_map(|(member, asks)| {
                    asks.into_iter().map(|ask| (member.to_owned(), ask.id))
                })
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
            .filter_map(|held| {
                Over::of(&self.sends, &self.begun, &held).map(|over| (held, over))
            })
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
        let read: Vec<_> = self.staff.read(|index, _| {
            let read = |(held, over): (Held, Over)| {
                let review = Review::of(index, &over.ask);
                (over.settled(index), review, held, over)
            };
            waiting.into_iter().map(read).collect()
        })?;
        let (mut due, mut stale) = (Vec::new(), Vec::new());
        for (settled, review, held, over) in read {
            let asker = match over.ask.sender.as_str() {
                WATCHER => review
                    .as_ref()
                    .and_then(|review| review.author_of_call(row(&held.0)?)),
                sender => Some(sender),
            };
            let Some((reader, asker)) = row(&held.0).zip(asker.and_then(row)) else {
                continue;
            };
            if !settled && now.duration_since(over.ask.at.into()) <= FRESH {
                due.push((held, over, review, Between { reader, asker }));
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
            if self.moved(&over, review.as_ref(), between.reader, &staff)? {
                continue;
            }
            if told.0.insert(held) {
                tells.extend(self.tells(&over, review.as_ref(), &between, &staff));
            }
        }
        Ok(tells)
    }
}
