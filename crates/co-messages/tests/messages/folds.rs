//! The daemon's mailroom, its log started from any history and appended in any batches, answers as the whole log
//! folded the plain way does: each member's unread messages and queue of asks from the genesis line on, the next id,
//! and the message a send repeats.

use std::{
    collections::{
        HashMap,
        HashSet,
    },
    path::PathBuf,
    time::Duration,
};

use co_core::At;
use co_messages::messages::{
    WATCHER,
    mailroom::{
        History,
        Mailroom,
    },
    record::{
        Called,
        Decided,
        MeetingId,
        MessageId,
        Met,
        Parked,
        Read,
        Record,
        Sent,
        Settling,
        Until,
        Wake,
    },
    room::Room,
};
use co_store::Stands;
use rand::{
    RngExt,
    SeedableRng,
    rngs::StdRng,
};
use tempfile::TempDir;

use crate::mailroom::id;

const MEMBERS: [&str; 4] = ["local_a", "local_b", "local_c", "local_d"];
const TEXTS: [&str; 3] = [
    "Which base?",
    "PR 9 is ready.",
    "text naming \"local_a\" in its words",
];
const PRS: [&str; 2] = [
    "https://github.com/o/r/pull/1",
    "https://github.com/o/r/pull/2",
];

fn meeting(n: u32) -> MeetingId {
    format!("G-{}", 200_000 + n).parse().expect("a meeting id")
}

/// A draw among the members.
trait PicksMember {
    /// One of [`MEMBERS`].
    fn member(&mut self) -> String;
}

impl PicksMember for StdRng {
    fn member(&mut self) -> String {
        MEMBERS[self.random_range(0..MEMBERS.len())].to_owned()
    }
}

/// A random log, as [`Log::of`] writes it.
struct Log {
    records: Vec<Record>,
    /// The moment of its last message.
    last: At,
}

impl Log {
    /// A log of `length` records from `seed`: messages between the members and from the watcher with every flag,
    /// the same few texts and addresses so some repeat, moments that mostly step on and now and then back; read marks
    /// by any member of any message and a few of the next one; replies to any message and the next; meetings called,
    /// each decided once, which only a start's history holds; parks of any message and the next, by any member, until
    /// an answer to any message, a moment either side of the log's, one of two pull requests or a row; and rows that end.
    fn of(seed: u64, length: u32) -> Log {
        let mut rng = StdRng::seed_from_u64(seed);
        let mut records = Vec::new();
        let (mut last, mut called) = (0, 0);
        let mut undecided: Vec<u32> = Vec::new();
        let mut at: At = "2026-12-17T10:00:00+00:00".parse().expect("a moment");
        let mut said = at;
        for _ in 0..length {
            at = if rng.random_bool(0.05) {
                at - Duration::from_secs(rng.random_range(1..=30))
            } else {
                at + Duration::from_secs(rng.random_range(0..=90))
            };
            let roll = rng.random_range(0..100);
            if last > 0 && roll < 25 {
                let ahead = rng.random_bool(0.05);
                records.push(Record::Read(Read {
                    id: id(if ahead {
                        last + 1
                    } else {
                        rng.random_range(1..=last)
                    }),
                    reader: rng.member(),
                    at,
                }));
                continue;
            }
            if roll < 29 {
                called += 1;
                undecided.push(called);
                records.push(Record::Meeting(Called {
                    id: meeting(called),
                    at,
                    topic: "Which base?".into(),
                    caller: rng.member(),
                    attendees: MEMBERS.iter().map(|m| m.to_string()).collect(),
                    task: None,
                }));
                continue;
            }
            if last > 0 && roll < 36 {
                let until = match rng.random_range(0..4) {
                    0 => Until::Answer(id(rng.random_range(1..=last + 1))),
                    1 => Until::Past("2026-12-31".to_owned()),
                    2 => "T-0002 Menu".parse().expect("a row"),
                    _ => Until::Settled(
                        PRS[rng.random_range(0..PRS.len())]
                            .parse()
                            .expect("a pull request"),
                    ),
                };
                records.push(Record::from(Parked {
                    id: id(rng.random_range(1..=last + 1)),
                    by: rng.member(),
                    at,
                    until,
                    reason: "Waits on the base.".into(),
                }));
                continue;
            }
            if roll == 36 {
                records.push(Record::Met(Met {
                    until: "T-0002 Menu".parse().expect("a row"),
                    at,
                    stands: Stands::Done,
                }));
                continue;
            }
            if roll < 39 && !undecided.is_empty() {
                let decided = undecided.swap_remove(rng.random_range(0..undecided.len()));
                records.push(Record::Decided(Decided {
                    id: meeting(decided),
                    at,
                    by: rng.member(),
                    decision: "Ship it.".into(),
                    owner: rng.member(),
                }));
                continue;
            }
            last += 1;
            said = at;
            let sender = if rng.random_bool(0.1) {
                WATCHER.to_owned()
            } else {
                rng.member()
            };
            let mut to: Vec<String> = MEMBERS
                .iter()
                .filter(|_| rng.random_bool(0.4))
                .map(|m| m.to_string())
                .collect();
            if to.is_empty() {
                to.push(rng.member());
            }
            records.push(Record::Sent(Sent {
                id: id(last),
                at,
                name: sender.clone(),
                sender,
                address: to[0].clone(),
                to,
                text: TEXTS[rng.random_range(0..TEXTS.len())].into(),
                meeting: rng
                    .random_bool(0.1)
                    .then(|| meeting(rng.random_range(1..=called + 1))),
                notice: rng.random_bool(0.3),
                no_deadline: rng.random_bool(0.05),
                answer: rng.random_bool(0.1),
                reply: (last > 1 && rng.random_bool(0.15))
                    .then(|| id(rng.random_range(1..=last + 1))),
                asks_back: false,
                acts: Vec::new(),
                files: Vec::new(),
                moved_from: None,
                follows: None,
                offer: rng.random_bool(0.1),
                wake: [None, Some(Wake::Now), Some(Wake::Ride)][rng.random_range(0..3)],
                about: None,
                from: None,
                teller: None,
            }));
        }
        Log {
            records,
            last: said,
        }
    }

    /// The log played through the daemon: the records before a random cut as the history its log starts from, the rest,
    /// but for the meetings, appended in random batches.
    fn played(&self, rng: &mut StdRng) -> Played {
        let cut = rng.random_range(0..=self.records.len());
        let history = History {
            tasks: "0f1e2d".into(),
            log: self.records[..cut]
                .iter()
                .map(|record| record.line().expect("a line") + "\n")
                .collect::<String>()
                .into_bytes(),
        };
        let folder = tempfile::tempdir().expect("a folder");
        let path = folder.path().join("messages");
        let room =
            Room::of(Mailroom::start(&path, &history, self.last).expect("a start"));
        let appended: Vec<Record> = self.records[cut..]
            .iter()
            .filter(|record| !matches!(record, Record::Meeting(_) | Record::Decided(_)))
            .cloned()
            .collect();
        let mut rest = appended.as_slice();
        while !rest.is_empty() {
            let (batch, after) = rest.split_at(rng.random_range(1..=rest.len()));
            room.add(batch.to_vec()).expect("an append");
            rest = after;
        }
        Played {
            _folder: folder,
            path,
            room,
            cut,
        }
    }
}

/// A log the daemon holds.
struct Played {
    _folder: TempDir,
    path: PathBuf,
    room: Room,
    /// How many of its records the history holds.
    cut: usize,
}

impl Played {
    /// The log opened again.
    fn reopened(&self) -> Room {
        Room::of(Mailroom::open(&self.path).expect("a reopen"))
    }
}

/// A log folded the plain way: every message and every read mark kept, each answer a walk of them all.
struct Plain {
    sent: Vec<Sent>,
    read: HashSet<(MessageId, String)>,
}

impl Plain {
    fn of(log: &Log) -> Plain {
        let mut plain = Plain {
            sent: Vec::new(),
            read: HashSet::new(),
        };
        for record in &log.records {
            match record {
                Record::Sent(sent) => plain.sent.push(sent.clone()),
                Record::Read(read) => {
                    plain.read.insert((read.id, read.reader.clone()));
                }
                _ => {}
            }
        }
        plain
    }

    fn unread(&self, member: &str) -> Vec<MessageId> {
        let mine = self
            .sent
            .iter()
            .filter(|m| m.to.iter().any(|to| to == member));
        ids(mine.filter(|m| !self.read.contains(&(m.id, member.to_owned()))))
    }
}

fn ids<'a>(messages: impl IntoIterator<Item = &'a Sent>) -> Vec<MessageId> {
    messages.into_iter().map(|m| m.id).collect()
}

#[test]
fn a_mailroom_finds_the_next_id_and_the_message_a_draft_repeats_as_a_walk_of_the_whole_log()
 {
    for seed in 0..60 {
        let log = Log::of(seed, 150);
        let plain = Plain::of(&log);
        let mut rng = StdRng::seed_from_u64(seed);
        let played = log.played(&mut rng);
        let next = plain
            .sent
            .iter()
            .map(|m| m.id)
            .max()
            .map_or(MessageId::DAEMON, MessageId::next);
        // Drafts from the last message's moment on, repeating the last messages or saying something new.
        let drafts: Vec<Sent> = plain
            .sent
            .iter()
            .rev()
            .take(20)
            .flat_map(|m| [m.text.as_str(), "Something new."].map(|text| (m, text)))
            .map(|(m, text)| Sent {
                at: log.last + Duration::from_secs(rng.random_range(0..=150)),
                text: text.into(),
                ..m.clone()
            })
            .collect();
        for (room, when) in [(&played.room, "appended"), (&played.reopened(), "reopened")]
        {
            let case = format!("seed {seed}, history of {}, {when}", played.cut);
            assert_eq!(room.read(Mailroom::next_id), next, "next id, {case}");
            for draft in &drafts {
                assert_eq!(
                    room.read(|mailroom| mailroom.repeated(draft).map(|m| m.id)),
                    draft.repeats(&plain.sent).map(|m| m.id),
                    "what {} repeats at {}, {case}",
                    draft.id,
                    draft.at
                );
            }
        }
    }
}

#[test]
fn a_mailroom_folds_each_inbox_as_the_whole_log_from_its_start_through_its_appends_and_when_reopened()
 {
    for seed in 0..60 {
        let log = Log::of(seed, 120);
        let plain = Plain::of(&log);
        let mut rng = StdRng::seed_from_u64(seed);
        let played = log.played(&mut rng);
        let mut queues = Queues::of(&log.records[played.cut..]);
        let settled: Vec<_> = PRS[..rng.random_range(0..=PRS.len())].to_vec();
        for pr in &settled {
            let pr = pr.parse().expect("a pull request");
            played
                .room
                .settle(&pr, log.last, Settling::Closed)
                .expect("a settle");
            queues.settled(&Until::Settled(pr));
        }
        let reopened = played.reopened();
        for member in MEMBERS.into_iter().chain([WATCHER]) {
            let case = format!(
                "{member}, seed {seed}, history of {}, {settled:?} settled",
                played.cut
            );
            played.room.read(|room| {
                let appended = room.inbox(member);
                // A settle adds the watcher's word to who parked until it.
                let logged = appended
                    .unread()
                    .filter(|sent| plain.sent.iter().any(|m| m.id == sent.id));
                assert_eq!(ids(logged), plain.unread(member), "unread, {case}");
                assert_eq!(ids(appended.queue()), queues.queue(member), "queue, {case}");
            });
            let same = played.room.read(|room| {
                reopened.read(|again| room.inbox(member) == again.inbox(member))
            });
            assert!(same, "reopened, {case}");
        }
    }
}

/// Each member's asks past the genesis line, folded the plain way: a message that asks a member joins its asks, the
/// member's own message naming one as its reply resolves it, and a park holds it out until its event.
#[derive(Default)]
struct Queues {
    asks: HashMap<String, Vec<(Sent, Option<Until>)>>,
    answered: HashSet<MessageId>,
}

impl Queues {
    fn of(records: &[Record]) -> Queues {
        let mut queues = Queues::default();
        for record in records {
            match record {
                Record::Sent(sent) => {
                    if let Some(reply) = sent.reply {
                        queues
                            .of_member(&sent.sender)
                            .retain(|(m, _)| m.id != reply);
                    }
                    let mut named = HashSet::new();
                    for to in &sent.to {
                        if named.insert(to) && sent.asks(to) {
                            queues.of_member(to).push((sent.clone(), None));
                        }
                    }
                    if let Some(reply) = sent.reply.filter(|_| sent.answer) {
                        queues.answered.insert(reply);
                        queues.settled(&Until::Answer(reply));
                    }
                }
                Record::Parked(park) | Record::ParkedNeed(park) => {
                    let answered = matches!(park.until, Until::Answer(id) if queues.answered.contains(&id));
                    let parked = (!answered).then(|| park.until.clone());
                    if let Some(ask) = queues
                        .of_member(&park.by)
                        .iter_mut()
                        .find(|(m, _)| m.id == park.id)
                    {
                        ask.1 = parked;
                    }
                }
                Record::Settled(settled) => {
                    queues.settled(&Until::Settled(settled.pr.clone()))
                }
                Record::Met(met) => queues.settled(&met.until),
                Record::Read(_)
                | Record::MergeLine(_)
                | Record::Merged(_)
                | Record::Meeting(_)
                | Record::Decided(_)
                | Record::DecisionsShown(_)
                | Record::Genesis(_)
                | Record::Imported(_)
                | Record::Unknown
                | Record::Gated(_)
                | Record::Ungated(_)
                | Record::SelfMergeOn(_)
                | Record::SelfMergeOff(_)
                | Record::SelfMergeStarted(_)
                | Record::SelfMergeEnded(_)
                | Record::OrderStarted(_)
                | Record::OrderEnded(_)
                | Record::Awaited(_)
                | Record::AwaitedChoice(_)
                | Record::AwaitedEdited(_)
                | Record::AwaitedJoined(_)
                | Record::AwaitedLater(_)
                | Record::AwaitedDone(_)
                | Record::AwaitedRunDone(_)
                | Record::Pressed(_)
                | Record::PressSeen(_)
                | Record::PressedList(_)
                | Record::RunEnded(_)
                | Record::Taken(_)
                | Record::PrHeld(_)
                | Record::PrUnheld(_)
                | Record::QuestionAsked(_)
                | Record::QuestionPassed(_)
                | Record::QuestionPutToOwner(_)
                | Record::QuestionDecided(_)
                | Record::QuestionEnded(_) => {}
            }
        }
        queues
    }

    fn of_member(&mut self, member: &str) -> &mut Vec<(Sent, Option<Until>)> {
        self.asks.entry(member.to_owned()).or_default()
    }

    fn settled(&mut self, event: &Until) {
        for (_, parked) in self.asks.values_mut().flatten() {
            if parked.as_ref() == Some(event) {
                *parked = None;
            }
        }
    }

    fn queue(&self, member: &str) -> Vec<MessageId> {
        let asks = self.asks.get(member).map(Vec::as_slice).unwrap_or_default();
        asks.iter()
            .filter(|(_, parked)| matches!(parked, None | Some(Until::Past(_))))
            .map(|(m, _)| m.id)
            .collect()
    }
}
