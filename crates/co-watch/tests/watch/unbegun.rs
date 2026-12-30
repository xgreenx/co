//! Asks nobody began within ten minutes: which one moves and to whom, which one stays, and who is told.

use std::{
    collections::BTreeSet,
    sync::{
        Arc,
        Mutex,
    },
};

use co_core::{
    Body,
    CompanySession,
    Decision,
    Group,
    PrSettled,
    PrState,
    Presence,
    Refusal,
    StaffLimits,
    StaffRow,
    TEAM_LEAD,
    Verdict,
    WATCHER,
};
use co_fixtures::tasks::{
    URL,
    pull,
    session,
    verdict_of,
};
use co_messages::{
    answer::{
        Answer as _,
        Asking,
    },
    members::{
        KeptStaff,
        Reach,
        Staff,
    },
    messages::{
        mailroom::Mailroom,
        record::{
            Matter,
            MessageId,
            Read,
            Record,
            Sent,
            Teller,
            Wake,
        },
    },
    msg::{
        acted::AskedAct,
        begun::Begun,
        notices::WatcherSends,
    },
};
use co_watch::{
    alone::Alone as _,
    duty::Passed,
    unbegun::{
        Attendance,
        Clocks,
        MovesByHand,
        Unbegun,
    },
};

use crate::duties::Desk;

/// The staffed task (co-fixtures' `TaskFolder::staffed`), whose events are of the 17th at 10:00.
const TASK: &str = "T-0001";
const AUTHOR: &str = "local_developer";
const FIRST: &str = "local_peer";
const SECOND: &str = "local_second";
const LEAD: &str = "local_team-lead";
const ARCHITECT: &str = "local_architect";

/// What the members do, as a test sets it.
#[derive(Clone, Default)]
pub(crate) struct Rows(pub(crate) Arc<Mutex<Vec<StaffRow>>>);

impl Attendance for Rows {
    fn rows(&self) -> Result<Vec<StaffRow>, Refusal> {
        Ok(self.0.lock().unwrap().clone())
    }
}

/// The staff that sends the watcher's messages, which reads the whole store at each ask: a pass that looks for a free
/// reader asks it nothing. Break: ask it in `move_on`, and each test that finds an idle reader stops.
struct Unasked;

impl Staff for Unasked {
    fn reach(&self) -> Result<Reach, Refusal> {
        Err(Refusal::new("the pass read the whole store"))
    }
}

/// An ask as it stands in a queue: who holds it, who gets its answer, and whom it left.
type Holding = (String, String, Option<String>);

/// A desk with the staffed task, whose PR 9 [`AUTHOR`] wrote, and the duty over its room.
struct Asks {
    desk: Desk,
    rows: Rows,
    duty: Unbegun<Rows>,
}

impl Asks {
    /// A desk whose duty looked once, while no ask stood open.
    fn new() -> Asks {
        let mut asks = Asks::unlooked();
        assert_eq!(asks.told("2026-12-18T09:59:00Z"), Vec::<String>::new());
        asks
    }

    /// Every member idle, but for the author at work; [`SECOND`] is the one developer beside [`FIRST`].
    fn unlooked() -> Asks {
        let desk = Desk::planned(&[]);
        let rows = Rows::default();
        let sends = &desk.duties.sends;
        let duty = Unbegun {
            sends: WatcherSends {
                room: Arc::clone(&sends.room),
                staff: Arc::new(Unasked),
                clock: Arc::clone(&sends.clock),
                settings: sends.settings.clone(),
            },
            begun: Arc::new(Begun::default()),
            staff: Arc::new(KeptStaff::of(Arc::clone(desk.store.reading()))),
            attendance: rows.clone(),
            clocks: Clocks::default(),
        };
        let asks = Asks { desk, rows, duty };
        asks.member(AUTHOR, "developer", Presence::Working);
        for (member, role) in [
            (FIRST, "developer"),
            (SECOND, "developer"),
            (ARCHITECT, "architect"),
        ] {
            asks.desk.hire(member, &name(member), role);
            asks.member(member, role, Presence::Idle);
        }
        asks.member(LEAD, "team-lead", Presence::Idle);
        asks
    }

    fn member(&self, session: &str, role: &str, state: Presence) {
        let mut rows = self.rows.0.lock().unwrap();
        rows.retain(|row| row.session != session);
        rows.push(StaffRow {
            session: session.into(),
            name: name(session),
            role: role.into(),
            hired: "2026-12-01".into(),
            state,
            since: None,
            unread: 0,
            woke: None,
            limits: Vec::new(),
            older_settings: false,
        });
    }

    /// `sender` asks `to` with the words `text`.
    fn ask(&self, sender: &str, to: &[&str], text: &str) {
        let address = to
            .iter()
            .map(|member| name(member))
            .collect::<Vec<_>>()
            .join(",");
        self.asks_at(sender, to, &address, text);
    }

    /// The answer to `caller`'s `co msg move` of `id`.
    fn moves(&self, caller: &str, id: MessageId) -> Result<String, String> {
        let sends = &self.duty.sends;
        let by_hand = MovesByHand {
            sends: sends.clone(),
            begun: Arc::clone(&self.duty.begun),
            staff: Arc::clone(&self.duty.staff),
            attendance: self.rows.clone(),
        };
        let caller: CompanySession = caller.parse().unwrap();
        let asking = Asking {
            name: name(caller.as_str()).parse().unwrap(),
            member: caller.clone(),
            session: caller,
        };
        by_hand
            .answer(&asking, id)
            .map_err(|refused| refused.to_string())
    }

    /// `member` reads all it has.
    fn reads(&self, member: &str) {
        let room = &self.desk.duties.sends.room;
        let unread: Vec<_> = room.read(|mailroom| {
            mailroom
                .inbox(member)
                .unread()
                .map(|sent| sent.id)
                .collect()
        });
        let at = self.desk.duties.clock.now().into();
        let read = |id| {
            Record::Read(Read {
                id,
                reader: member.to_owned(),
                at,
            })
        };
        room.add(unread.into_iter().map(read).collect()).unwrap();
    }

    /// The same, sent to `address`, which gave it to `to`.
    fn asks_at(&self, sender: &str, to: &[&str], address: &str, text: &str) {
        self.asks_back(sender, (to, address), text, sender == WATCHER);
    }

    /// The same, answered by its reader's words where `in_words`.
    fn asks_back(
        &self,
        sender: &str,
        (to, address): (&[&str], &str),
        text: &str,
        in_words: bool,
    ) {
        let room = &self.desk.duties.sends.room;
        let ask = Sent {
            id: room.read(Mailroom::next_id),
            at: self.desk.duties.clock.now().into(),
            sender: sender.into(),
            name: name(sender),
            to: to.iter().map(|&member| member.to_owned()).collect(),
            address: address.to_owned(),
            text: text.into(),
            meeting: None,
            notice: false,
            no_deadline: false,
            answer: false,
            reply: None,
            moved_from: None,
            asks_back: in_words,
            // A call of the watcher's names the verdict that ends it.
            acts: match sender == WATCHER {
                true => vec![AskedAct::Verdict(pull(URL).into())],
                false => Vec::new(),
            },
            files: Vec::new(),
            follows: None,
            offer: false,
            wake: None,
            about: None,
            from: None,
            teller: None,
        };
        room.add(vec![Record::Sent(ask)]).unwrap();
    }

    /// `by`'s verdict on PR 9, which requires the groups `required`.
    fn verdict(&self, by: &str, role: &str, required: &[&str]) {
        let required: Vec<Group> = required
            .iter()
            .map(|role| vec![(*role).to_owned()])
            .collect();
        let verdict = Verdict {
            required: required.into(),
            ..verdict_of(role, Decision::Approve)
        };
        self.desk
            .tasks
            .append(TASK, &session(by), Body::from(verdict), None)
            .unwrap();
    }

    /// `member` makes a call that names pull request `number`.
    fn calls(&self, member: &str, number: u64) {
        let caller: CompanySession = member.parse().unwrap();
        self.desk.duties.sends.room.read(|mailroom| {
            self.duty.begun.mark(
                &mailroom.inbox(member),
                &caller,
                &BTreeSet::from([number]),
            );
        });
    }

    /// One turn at `now`: what it sent.
    fn sends(&mut self, now: &str) -> Vec<Sent> {
        self.desk.at(now);
        let passed = Arc::clone(&self.desk.duties).turn(&mut self.duty);
        let Passed::Told(ids) = passed else {
            panic!("the turn did not run: {passed:?}")
        };
        ids.into_iter()
            .map(|id| self.desk.room.logged(id))
            .collect()
    }

    /// The same: whom it told, how it reaches each, and the words.
    fn turn(&mut self, now: &str) -> Vec<(String, Option<Wake>, String)> {
        let sent = self.sends(now).into_iter();
        sent.map(|sent| (sent.to.join(" "), sent.wake, sent.text))
            .collect()
    }

    /// Whom a turn told.
    fn told(&mut self, now: &str) -> Vec<String> {
        self.turn(now).into_iter().map(|(to, _, _)| to).collect()
    }

    /// Every ask in a queue, by member.
    fn queues(&self) -> Vec<Holding> {
        self.desk.duties.sends.room.read(|mailroom| {
            let queues = mailroom.queues().into_iter();
            queues
                .flat_map(|(member, asks)| {
                    asks.into_iter().map(move |ask| {
                        (
                            member.to_owned(),
                            ask.sender.clone(),
                            ask.moved_from.clone(),
                        )
                    })
                })
                .collect()
        })
    }
}

fn name(session: &str) -> String {
    session.replace("local_", "dry-")
}

/// An ask in `member`'s queue whose answer goes to `asker`, and whom it left.
fn holding(member: &str, asker: &str, left: Option<&str>) -> Holding {
    (member.into(), asker.into(), left.map(str::to_owned))
}

fn review() -> String {
    format!("Please review {URL}.")
}

/// Break: count from the first look less than ten minutes, or send the ask with the watcher as its sender.
#[test]
fn a_first_read_nobody_began_moves_to_a_free_member_of_the_role() {
    let mut asks = Asks::new();
    asks.ask(AUTHOR, &[FIRST], &review());
    assert_eq!(asks.told("2026-12-18T10:00:00Z"), Vec::<String>::new());
    assert_eq!(asks.told("2026-12-18T10:09:59Z"), Vec::<String>::new());
    assert_eq!(asks.queues(), vec![holding(FIRST, AUTHOR, None)]);
    let before = asks.desk.messages();
    asks.told("2026-12-18T10:10:00Z");
    assert_eq!(asks.queues(), vec![holding(SECOND, AUTHOR, Some(FIRST))]);
    assert_eq!(
        asks.desk.messages() - before,
        3,
        "the ask, and a word to each of the two"
    );
}

/// Break: count who was put to rest among the free, and the ask wakes it.
#[test]
fn an_ask_nobody_began_passes_over_who_was_put_to_rest() {
    let mut asks = Asks::new();
    asks.desk.rests(&name(SECOND));
    asks.ask(AUTHOR, &[FIRST], &review());
    asks.told("2026-12-18T10:00:00Z");
    asks.told("2026-12-18T10:10:00Z");
    assert_eq!(asks.queues(), vec![holding(FIRST, AUTHOR, None)]);
}

/// Break: let a moved ask move again, and it goes back to the first member.
#[test]
fn what_moved_once_stays_and_is_told_once() {
    let mut asks = Asks::new();
    asks.ask(AUTHOR, &[FIRST], &review());
    asks.told("2026-12-18T10:00:00Z");
    asks.told("2026-12-18T10:10:00Z");
    asks.told("2026-12-18T10:11:00Z");
    assert_eq!(asks.told("2026-12-18T10:21:00Z"), [SECOND, AUTHOR]);
    assert_eq!(asks.told("2026-12-18T11:21:00Z"), Vec::<String>::new());
    assert_eq!(asks.queues(), vec![holding(SECOND, AUTHOR, Some(FIRST))]);
}

/// Break: forget the calls, or read any number as the ask's.
#[test]
fn a_call_that_names_the_request_keeps_the_ask() {
    let mut asks = Asks::new();
    asks.ask(AUTHOR, &[FIRST], &review());
    asks.told("2026-12-18T10:00:00Z");
    asks.calls(FIRST, 9);
    assert_eq!(asks.told("2026-12-18T10:30:00Z"), Vec::<String>::new());
    assert_eq!(asks.queues(), vec![holding(FIRST, AUTHOR, None)]);

    let mut asks = Asks::new();
    asks.ask(AUTHOR, &[FIRST], &review());
    asks.told("2026-12-18T10:00:00Z");
    asks.calls(FIRST, 90);
    asks.told("2026-12-18T10:30:00Z");
    assert_eq!(asks.queues(), vec![holding(SECOND, AUTHOR, Some(FIRST))]);
}

/// Break: move a second read, and a member without the first findings reads it.
#[test]
fn a_read_after_the_readers_own_verdict_stays_and_both_are_told_once() {
    let mut asks = Asks::new();
    asks.verdict(FIRST, "developer", &["developer"]);
    asks.ask(AUTHOR, &[FIRST], &review());
    asks.told("2026-12-18T10:00:00Z");
    let told = asks.turn("2026-12-18T10:10:00Z");
    let id = asks
        .desk
        .duties
        .sends
        .room
        .read(|mailroom| mailroom.inbox(FIRST).queue().next().expect("the ask").id);
    let words = [
        (
            FIRST,
            Wake::Now,
            format!("{id} waits unbegun for ten minutes: {URL}."),
        ),
        (
            AUTHOR,
            Wake::Ride,
            format!("dry-peer has not begun {URL} after ten minutes and is waiting."),
        ),
    ];
    assert_eq!(
        told,
        words.map(|(to, wake, text)| (to.to_owned(), Some(wake), text))
    );
    assert_eq!(asks.told("2026-12-18T10:30:00Z"), Vec::<String>::new());
    assert_eq!(asks.queues(), vec![holding(FIRST, AUTHOR, None)]);
}

/// Break: leave out who is at work, who judged it, or that a member's queue makes it busy.
#[test]
fn nobody_at_work_or_with_a_verdict_or_an_ask_gets_it() {
    let still = |prepare: &dyn Fn(&Asks)| {
        let mut asks = Asks::new();
        prepare(&asks);
        asks.ask(AUTHOR, &[FIRST], &review());
        asks.told("2026-12-18T10:00:00Z");
        asks.told("2026-12-18T10:10:00Z");
        asks.queues().contains(&holding(FIRST, AUTHOR, None))
    };
    assert!(still(&|asks| asks.member(
        SECOND,
        "developer",
        Presence::Working
    )));
    assert!(still(&|asks| asks.member(
        SECOND,
        "developer",
        Presence::Stuck
    )));
    assert!(still(&|asks| asks.member(
        SECOND,
        "developer",
        Presence::Off
    )));
    assert!(still(&|asks| asks.verdict(
        SECOND,
        "developer",
        &["developer"]
    )));
    assert!(still(&|asks| asks.ask(
        LEAD,
        &[SECOND],
        "When does the drill run?"
    )));
    assert!(!still(&|asks| asks.member(
        SECOND,
        "developer",
        Presence::Down
    )));
}

/// Break: pick the member outside the write, and one free member gets both.
#[test]
fn one_free_member_gets_one_of_two() {
    let mut asks = Asks::new();
    asks.desk.hire("local_third", "dry-third", "developer");
    asks.member("local_third", "developer", Presence::Working);
    asks.ask(AUTHOR, &[FIRST], &review());
    asks.ask(AUTHOR, &["local_third"], &review());
    asks.member(FIRST, "developer", Presence::Working);
    asks.told("2026-12-18T10:00:00Z");
    asks.told("2026-12-18T10:10:00Z");
    let moved = asks
        .queues()
        .into_iter()
        .filter(|(member, _, _)| member == SECOND)
        .count();
    assert_eq!((moved, asks.queues().len()), (1, 2));
}

/// Break: drop the decision, or the several members, from what keeps an ask.
#[test]
fn an_ask_on_a_decision_or_to_several_stays() {
    let mut asks = Asks::new();
    asks.ask(
        AUTHOR,
        &[FIRST],
        &format!("Please review {URL}, yours by P-{:04}.", 42),
    );
    asks.told("2026-12-18T10:00:00Z");
    assert_eq!(asks.told("2026-12-18T10:10:00Z"), [FIRST, AUTHOR]);
    assert_eq!(asks.queues(), vec![holding(FIRST, AUTHOR, None)]);

    let mut asks = Asks::new();
    asks.ask(AUTHOR, &[FIRST, ARCHITECT], &review());
    asks.told("2026-12-18T10:00:00Z");
    asks.told("2026-12-18T10:10:00Z");
    assert_eq!(
        asks.queues(),
        vec![
            holding(ARCHITECT, AUTHOR, None),
            holding(FIRST, AUTHOR, None)
        ]
    );
}

/// Break: begin the time of what stands open at the first look, and ten minutes later the review moves and the
/// question is told.
#[test]
fn what_stood_open_at_the_start_neither_moves_nor_is_told() {
    let mut asks = Asks::unlooked();
    asks.desk.at("2026-12-18T09:55:00Z");
    asks.ask(AUTHOR, &[FIRST], &review());
    asks.ask(AUTHOR, &[ARCHITECT], "Which port does the drill use?");
    asks.told("2026-12-18T10:00:00Z");
    assert_eq!(asks.told("2026-12-18T10:10:00Z"), Vec::<String>::new());
    assert!(asks.queues().contains(&holding(FIRST, AUTHOR, None)));
    asks.ask(AUTHOR, &[ARCHITECT], "And which host?");
    asks.told("2026-12-18T10:11:00Z");
    assert_eq!(
        asks.told("2026-12-18T10:21:00Z"),
        [AUTHOR],
        "what came since"
    );
}

/// Breaks: leave out the ask's age, or the state of its pull request; either is told, and moves to the free member.
#[test]
fn an_ask_older_than_a_day_or_of_a_merged_request_neither_moves_nor_is_told() {
    let mut asks = Asks::new();
    asks.desk.at("2026-12-11T10:00:00Z");
    asks.ask(AUTHOR, &[FIRST], &review());
    asks.told("2026-12-18T10:00:00Z");
    assert_eq!(asks.told("2026-12-18T10:10:00Z"), Vec::<String>::new());
    assert_eq!(asks.queues(), vec![holding(FIRST, AUTHOR, None)]);

    for state in [PrState::Merged, PrState::Closed] {
        let mut asks = Asks::new();
        let settled = PrSettled {
            url: pull(URL).into(),
            state,
        };
        asks.desk
            .tasks
            .append(TASK, &session(AUTHOR), Body::from(settled), None)
            .unwrap();
        asks.ask(AUTHOR, &[FIRST], &review());
        asks.told("2026-12-18T10:00:00Z");
        assert_eq!(
            asks.told("2026-12-18T10:10:00Z"),
            Vec::<String>::new(),
            "{state:?}"
        );
        assert_eq!(
            asks.queues(),
            vec![holding(FIRST, AUTHOR, None)],
            "{state:?}"
        );
    }
}

/// Break: go by the only link of its text, and a question that mentions a merged request is told to nobody.
#[test]
fn a_question_that_mentions_a_merged_request_is_told() {
    let mut asks = Asks::new();
    let settled = PrSettled {
        url: pull(URL).into(),
        state: PrState::Merged,
    };
    asks.desk
        .tasks
        .append(TASK, &session(AUTHOR), Body::from(settled), None)
        .unwrap();
    let text = format!("Which port does {URL} use?");
    asks.asks_back(AUTHOR, (&[ARCHITECT], ARCHITECT), &text, true);
    asks.told("2026-12-18T10:00:00Z");
    assert_eq!(asks.told("2026-12-18T10:10:00Z"), [AUTHOR]);
}

/// Breaks: tell each of more than ten; or leave their time running, and the next pass moves them.
#[test]
fn more_than_ten_at_once_are_one_word_to_a_team_lead_and_stay() {
    let at_once = |count: usize| {
        let mut asks = Asks::new();
        asks.desk.hire(LEAD, &name(LEAD), TEAM_LEAD);
        for n in 0..count {
            asks.ask(AUTHOR, &[FIRST], &format!("Question {n}?"));
        }
        asks.told("2026-12-18T10:00:00Z");
        let told = asks.told("2026-12-18T10:10:00Z");
        assert_eq!(asks.told("2026-12-18T10:30:00Z"), Vec::<String>::new());
        told
    };
    assert_eq!(at_once(10), [AUTHOR; 10]);
    assert_eq!(at_once(11), [LEAD]);

    let mut asks = Asks::new();
    asks.desk.hire(LEAD, &name(LEAD), TEAM_LEAD);
    for _ in 0..11 {
        asks.ask(AUTHOR, &[FIRST], &review());
    }
    asks.told("2026-12-18T10:00:00Z");
    assert_eq!(asks.told("2026-12-18T10:10:00Z"), [LEAD]);
    asks.told("2026-12-18T10:10:05Z");
    assert_eq!(asks.queues(), vec![holding(FIRST, AUTHOR, None); 11]);
}

/// Break: leave the ask out of the word to its asker, or out of those on a review.
#[test]
fn what_is_told_of_an_ask_names_the_duty_and_the_ask() {
    for (text, words) in [
        ("Which port does the drill use?".to_owned(), 1),
        (review(), 2),
    ] {
        let mut asks = Asks::new();
        asks.verdict(FIRST, "developer", &["developer"]);
        let id = asks.desk.duties.sends.room.read(Mailroom::next_id);
        asks.ask(AUTHOR, &[FIRST], &text);
        asks.told("2026-12-18T10:00:00Z");
        let sent = asks.sends("2026-12-18T10:10:00Z").into_iter();
        let tellers: Vec<_> = sent.map(|sent| sent.teller).collect();
        let teller = Teller {
            duty: "unbegun".to_owned(),
            of: Some(Matter::Message(id)),
        };
        assert_eq!(tellers, vec![Some(teller); words], "{text}");
    }
}

/// Break: tell the member asked too, or move the question.
#[test]
fn a_question_is_told_to_its_asker_alone() {
    let mut asks = Asks::new();
    asks.ask(AUTHOR, &[FIRST], "Which port does the drill use?");
    asks.told("2026-12-18T10:00:00Z");
    let told = asks.turn("2026-12-18T10:10:00Z");
    let [(to, wake, text)] = told.as_slice() else {
        panic!("one word: {told:?}")
    };
    assert_eq!((to.as_str(), *wake), (AUTHOR, Some(Wake::Ride)));
    assert!(
        text.contains(" after ten minutes and is waiting. "),
        "{text}"
    );
    assert_eq!(asks.queues(), vec![holding(FIRST, AUTHOR, None)]);
}

/// Breaks: read the author's asks alone, and a call waits for a reader who never begins; ask the watcher whether it
/// reads what the move says; or move the lead's call, whose seat is the lead's alone.
#[test]
fn a_call_of_the_watchers_moves_as_an_authors_ask_does_but_for_the_leads() {
    let mut asks = Asks::new();
    asks.ask(WATCHER, &[FIRST], &review());
    asks.ask(WATCHER, &[LEAD], &review());
    asks.told("2026-12-18T10:00:00Z");
    asks.told("2026-12-18T10:10:00Z");
    let held = asks.queues();
    assert!(
        held.contains(&holding(SECOND, WATCHER, Some(FIRST))),
        "{held:?}"
    );
    assert!(held.contains(&holding(LEAD, WATCHER, None)), "{held:?}");
    let unread = asks
        .desk
        .room
        .read(|mailroom| mailroom.inbox(WATCHER).unread().count());
    assert_eq!(unread, 0);
}

/// An ask to a role that nobody began moves as a read does, and one that its reader has read stays while that one works.
/// Break: move a member's own ask, or one whose reader may be writing the answer; or let the asker get its own.
#[test]
fn an_ask_to_a_role_moves_to_a_free_member_unless_its_reader_works_on_it() {
    let asked = |address: &str, reads: bool, state: Presence| {
        let mut asks = Asks::new();
        asks.member(FIRST, "developer", state);
        asks.asks_at(AUTHOR, &[FIRST], address, "Which key opens the menu?");
        asks.told("2026-12-18T10:00:00Z");
        if reads {
            asks.reads(FIRST);
        }
        let told = asks.told("2026-12-18T10:10:00Z");
        (told, asks.queues())
    };
    let moved = vec![holding(SECOND, AUTHOR, Some(FIRST))];
    let stays = vec![holding(FIRST, AUTHOR, None)];
    assert_eq!(asked("developer", true, Presence::Idle).1, moved);
    for state in [Presence::Working, Presence::Headless] {
        assert_eq!(asked("developer", false, state).1, moved);
        assert_eq!(
            asked("developer", true, state),
            (vec![AUTHOR.to_owned()], stays.clone())
        );
    }
    assert_eq!(asked(&name(FIRST), false, Presence::Working).1, stays);
}

/// The asker hears who is free and moves its own ask there, once, and nobody else's. Break: let the command take an ask that
/// its reader works on, or one of another asker, and two members answer.
#[test]
fn an_asker_moves_an_ask_that_names_a_member() {
    let mut asks = Asks::new();
    asks.member(FIRST, "developer", Presence::Working);
    asks.ask(AUTHOR, &[FIRST], "Which key opens the menu?");
    asks.told("2026-12-18T10:00:00Z");
    let told = asks.turn("2026-12-18T10:10:00Z");
    let room = Arc::clone(&asks.desk.duties.sends.room);
    let id =
        room.read(|mailroom| mailroom.inbox(FIRST).queue().next().expect("the ask").id);
    let (first, second) = (name(FIRST), name(SECOND));
    let says = format!(
        "{first} has not answered {id} after ten minutes and is at work. {second} is free: `co msg move {id}` gives it to \
         them, where not {first} alone can answer."
    );
    assert_eq!(told, [(AUTHOR.to_owned(), Some(Wake::Ride), says)]);

    assert!(asks.moves(LEAD, id).is_err(), "it is not the lead's");
    asks.reads(FIRST);
    assert!(
        asks.moves(AUTHOR, id).is_err(),
        "its reader may be writing the answer"
    );
    asks.member(FIRST, "developer", Presence::Idle);
    assert_eq!(asks.moves(AUTHOR, id), Ok(second));
    assert_eq!(asks.queues(), vec![holding(SECOND, AUTHOR, Some(FIRST))]);
    assert!(asks.moves(AUTHOR, id).is_err(), "it moved");
}

/// Breaks: find a word inside another one, or keep the program's own words beside the company's.
#[test]
fn the_words_of_an_ask_for_its_reader_alone_are_the_companys_or_the_programs_own() {
    let own = StaffLimits::default();
    assert!(own.alone("Where do the Funds go?") && own.alone("the private-key, please"));
    assert!(!own.alone("a refunded lamp") && !own.alone("which key opens the menu"));
    let limits: StaffLimits =
        toml::from_str("alone = [\"Vault room\"]\n").expect("the table reads");
    assert!(limits.alone("who has the vault room?") && !limits.alone("the funds"));
}

/// Break: name somebody free for an ask on funds, or let the command move it.
#[test]
fn an_ask_on_funds_or_a_credential_is_its_readers_alone() {
    for text in [
        "Where do the Funds go?",
        "Where is the secret for the page?",
        "It waits by P-0007: why?",
    ] {
        let mut asks = Asks::new();
        asks.ask(AUTHOR, &[FIRST], text);
        asks.told("2026-12-18T10:00:00Z");
        let told = asks.turn("2026-12-18T10:10:00Z");
        let [(_, _, says)] = told.as_slice() else {
            panic!("one word: {told:?}")
        };
        assert!(
            says.ends_with(" after ten minutes and is waiting."),
            "{says}"
        );
        let room = Arc::clone(&asks.desk.duties.sends.room);
        let id = room
            .read(|mailroom| mailroom.inbox(FIRST).queue().next().expect("the ask").id);
        assert!(asks.moves(AUTHOR, id).is_err(), "{text}");
    }
}

/// Break: use up the one move while nobody is free.
#[test]
fn an_ask_to_a_role_waits_for_the_first_member_that_is_free() {
    let mut asks = Asks::new();
    asks.member(SECOND, "developer", Presence::Working);
    asks.asks_at(AUTHOR, &[FIRST], "developer", "Which key opens the menu?");
    asks.told("2026-12-18T10:00:00Z");
    asks.told("2026-12-18T10:10:00Z");
    assert_eq!(asks.queues(), vec![holding(FIRST, AUTHOR, None)]);
    asks.member(SECOND, "developer", Presence::Idle);
    asks.told("2026-12-18T10:20:00Z");
    assert_eq!(asks.queues(), vec![holding(SECOND, AUTHOR, Some(FIRST))]);
}
