//! `msg.traffic` through its served route: who waits for whom and who wrote to whom, without a word of a message, and
//! without a trace of one that names what the page never shows.

use std::{
    collections::BTreeMap,
    sync::{
        Arc,
        Mutex,
    },
    time::Duration,
};

use co_core::{
    At,
    Build,
    Clock,
    Config,
    PullRequestRef,
    Refusal,
    Repo,
    TaskId,
    daemon::{
        Caller,
        Handler,
        Reply,
        Route,
    },
};
use co_messages::{
    envelope::{
        Kind,
        MessageId,
    },
    members::{
        Reach,
        Staff,
    },
    messages::{
        mailroom::{
            History,
            Mailroom,
        },
        record::{
            Parked,
            Read,
            Record,
            Sent,
            Switch,
        },
        room::Room,
    },
    msg::{
        press::judged::Judges,
        traffic::{
            Carried,
            Works,
        },
    },
    traffic::{
        Moves,
        Start,
        TrafficRoute,
        Waits,
    },
};
use co_shown::{
    PageList,
    PageScreen,
    Screens,
    Stored,
};
use co_store::roster::Directory;
use jiff::Timestamp;
use serde_json::value::to_raw_value;
use tempfile::TempDir;

const DEV: &str = "local_dev";
const PEER: &str = "local_peer";
/// The sample list's task, which the page never shows.
pub(crate) const HIDDEN: &str = "T-0008";
/// A task the page shows, whose repository has the pull request the hidden one links.
const SHOWN: &str = "T-0001";
const LINKED: &str = "https://github.com/acme/site/pull/41";

/// The staff, and the repository its shown task works in.
struct Fixed {
    /// The peer's name.
    peer: Mutex<&'static str>,
    repo: Mutex<&'static str>,
}

impl Staff for Fixed {
    fn reach(&self) -> Result<Reach, Refusal> {
        let names = [(DEV, "dev"), (PEER, *self.peer.lock().expect("the name"))];
        let directory = Directory {
            names: names
                .map(|(id, name)| (id.to_owned(), name.to_owned()))
                .into(),
            ..Directory::default()
        };
        Ok(Reach {
            directory: Arc::new(directory),
        })
    }
}

impl Works for Fixed {
    fn repos(&self) -> Result<BTreeMap<TaskId, Vec<Repo>>, Refusal> {
        let repo = self.repo.lock().expect("the repo").parse().expect("a repo");
        Ok([(SHOWN.parse().expect("an id"), vec![repo])].into())
    }
}

/// The judge of the sample's list, made anew as the test changes what the hidden task links; none refuses.
pub(crate) struct Screened(Mutex<Option<Arc<PageScreen>>>);

impl Screened {
    /// The judge as the list stands, the hidden task linking nothing.
    pub(crate) fn sample() -> Screened {
        Screened(Mutex::new(Some(Screened::linking(&[]))))
    }

    /// What judges the answers to presses by it.
    pub(crate) fn judges(self: &Arc<Screened>) -> Judges {
        Judges {
            screens: self.clone(),
            works: Arc::new(Fixed {
                peer: Mutex::new("peer"),
                repo: Mutex::new("acme/site"),
            }),
        }
    }

    fn linking(prs: &[&str]) -> Arc<PageScreen> {
        let build = Build::compiled();
        let approvals = Config::load(&build).expect("the sample loads").approvals;
        let prs: Vec<PullRequestRef> =
            prs.iter().map(|pr| pr.parse().expect("a link")).collect();
        let held = Stored {
            prs,
            ..Stored::default()
        };
        let stored = [(HIDDEN.parse().expect("an id"), held)].into();
        let list = PageList::of(&build).expect("the list reads");
        Arc::new(list.screen(&stored, approvals).expect("a judge"))
    }

    pub(crate) fn now(&self, screen: Option<Arc<PageScreen>>) {
        *self.0.lock().expect("the judge") = screen;
    }
}

impl Screens for Screened {
    fn screen(&self) -> Result<Arc<PageScreen>, Refusal> {
        let screen = self.0.lock().expect("the judge").clone();
        screen.ok_or_else(|| Refusal::new("no list"))
    }
}

struct Noon;

impl Clock for Noon {
    fn now(&self) -> Timestamp {
        "2026-12-18T12:00:00Z".parse().expect("a moment")
    }
}

fn ago(span: Duration) -> At {
    At::from(Noon.now()) - span
}

/// A mailroom and the judge of what its route answers.
struct Desk {
    room: Arc<Room>,
    judges: Arc<Screened>,
    staff: Arc<Fixed>,
    carried: Carried,
    _folder: TempDir,
}

impl Desk {
    fn open() -> Desk {
        let folder = tempfile::tempdir().expect("a folder");
        let history = History {
            tasks: "9a8b7c".into(),
            log: Vec::new(),
        };
        let start = ago(TrafficRoute::WINDOW * 2);
        let mailroom = Mailroom::start(&folder.path().join("messages"), &history, start)
            .expect("a start");
        let room = Arc::new(Room::of(mailroom));
        let judges = Arc::new(Screened::sample());
        let staff = Arc::new(Fixed {
            peer: Mutex::new("peer"),
            repo: Mutex::new("acme/site"),
        });
        Desk {
            carried: Desk::carried(&room, &judges, &staff),
            staff,
            room,
            judges,
            _folder: folder,
        }
    }

    fn carried(room: &Arc<Room>, judges: &Arc<Screened>, staff: &Arc<Fixed>) -> Carried {
        Carried {
            room: Arc::clone(room),
            staff: staff.clone(),
            works: staff.clone(),
            screens: judges.clone(),
            clock: Arc::new(Noon),
            judged: Mutex::default(),
        }
    }

    fn log(&self, records: impl FnOnce(&Mailroom) -> Vec<Record>) {
        self.room
            .append(
                |mailroom| Ok::<_, Refusal>((records(mailroom), ())),
                |_, ()| (),
            )
            .unwrap_or_else(|_| panic!("the log takes it"));
    }

    /// A message from the developer to its peer, `span` before noon, as `change` makes it; its id.
    fn send(
        &self,
        span: Duration,
        text: &str,
        change: impl FnOnce(&mut Sent),
    ) -> MessageId {
        let id = self.room.read(Mailroom::next_id);
        let mut sent = Sent {
            id,
            at: ago(span),
            sender: DEV.to_owned(),
            name: "dev".to_owned(),
            to: vec![PEER.to_owned()],
            address: "peer".to_owned(),
            text: text.to_owned(),
            meeting: None,
            notice: false,
            no_deadline: false,
            answer: false,
            reply: None,
            asks_back: false,
            files: Vec::new(),
            moved_from: None,
            follows: None,
            offer: false,
            wake: None,
        };
        change(&mut sent);
        self.log(|_| vec![Record::Sent(sent)]);
        id
    }

    /// What any caller of the socket gets.
    fn ask(&self, start: Start) -> Result<Moves, String> {
        let caller = Caller {
            pid: 4242,
            pid_version: 7,
        };
        match self.carried.handle(
            &caller,
            TrafficRoute::NAME,
            &to_raw_value(&start).expect("an ask"),
        ) {
            Reply::Answer(answer) => {
                Ok(serde_json::from_str(answer.get()).expect("an answer"))
            }
            Reply::Refused(reason) => Err(reason),
        }
    }

    /// The whole window.
    fn moves(&self) -> Moves {
        self.ask(Start::Since(ago(TrafficRoute::WINDOW)))
            .expect("an answer")
    }

    fn ids(moves: &Moves) -> Vec<MessageId> {
        moves.messages.iter().map(|moved| moved.id).collect()
    }
}

const MINUTE: Duration = Duration::from_secs(60);

/// Break: send notices too, name a member by its session, or leave out what an answer answers.
#[test]
fn a_message_shows_who_wrote_to_whom_and_no_word_of_it() {
    let desk = Desk::open();
    let ask = desk.send(MINUTE * 5, "the lamp in T-0001 is out", |_| ());
    desk.send(MINUTE * 4, "a notice", |sent| sent.notice = true);
    let answer = desk.send(MINUTE * 3, "it burns", |sent| {
        (sent.sender, sent.name, sent.to) =
            (PEER.to_owned(), "peer".to_owned(), vec![DEV.to_owned()]);
        (sent.answer, sent.reply) = (true, Some(ask));
    });

    let moves = desk.moves();

    let read: Vec<_> = moves
        .messages
        .iter()
        .map(|moved| {
            (
                moved.id,
                moved.from.as_str(),
                moved.to[0].as_str(),
                moved.kind,
                moved.re,
            )
        })
        .collect();
    assert_eq!(
        read,
        [
            (ask, "dev", "peer", Kind::Ask, None),
            (answer, "peer", "dev", Kind::Answer, Some(ask))
        ]
    );
    assert_eq!(moves.messages[0].task, Some(SHOWN.parse().expect("an id")));
    assert!(moves.asks.is_empty() && !moves.more);
    let wire = serde_json::to_string(&moves).expect("it writes");
    assert!(!wire.contains("lamp") && !wire.contains("burns"), "{wire}");
}

/// An open ask shows however old it is, and a parked one as parked. Break: look for asks in the window alone.
#[test]
fn an_open_ask_shows_who_waits_for_whom() {
    let desk = Desk::open();
    let old = desk.send(TrafficRoute::WINDOW + MINUTE, "an old lamp", |_| ());
    let parked = desk.send(MINUTE, "a new lamp", |_| ());
    desk.log(|_| {
        vec![Record::Parked(Parked {
            id: parked,
            by: PEER.to_owned(),
            at: ago(Duration::ZERO),
            until: "run 128".parse().expect("a run"),
            reason: "the shop is shut".to_owned(),
        })]
    });

    let moves = desk.moves();

    let asks: Vec<_> = moves
        .asks
        .iter()
        .map(|ask| (ask.id, ask.to.as_str(), ask.state))
        .collect();
    assert_eq!(
        asks,
        [
            (old, "peer", Waits::Waiting),
            (parked, "peer", Waits::Parked)
        ]
    );
    assert_eq!(Desk::ids(&moves), [parked]);
}

/// Who holds the messages of an answer hears of the old asks by their number alone. Breaks: leave them out of the first
/// answer too; or count one that is parked.
#[test]
fn an_answer_that_follows_another_counts_the_old_asks_and_lists_the_others() {
    let desk = Desk::open();
    let old = desk.send(MINUTE * 9, "an old lamp", |_| ());
    let parked = desk.send(MINUTE * 8, "a lamp for later", |_| ());
    desk.log(|_| {
        vec![
            Record::Gated(Switch {
                by: DEV.to_owned(),
                at: ago(MINUTE * 7),
            }),
            Record::Parked(Parked {
                id: parked,
                by: PEER.to_owned(),
                at: ago(MINUTE * 6),
                until: "run 128".parse().expect("a run"),
                reason: "the shop is shut".to_owned(),
            }),
        ]
    });
    let new = desk.send(MINUTE, "a new lamp", |_| ());
    let stands = |moves: &Moves| {
        moves
            .asks
            .iter()
            .map(|ask| (ask.id, ask.state))
            .collect::<Vec<_>>()
    };

    let whole = desk.moves();
    assert_eq!(
        stands(&whole),
        [
            (old, Waits::Old),
            (parked, Waits::Parked),
            (new, Waits::Waiting)
        ]
    );
    assert_eq!(whole.older, None);

    let next = desk.ask(Start::After(parked)).expect("an answer");
    assert_eq!(
        stands(&next),
        [(parked, Waits::Parked), (new, Waits::Waiting)]
    );
    assert_eq!((next.older, Desk::ids(&next)), (Some(1), vec![new]));
}

/// Break: list the asks for a caller of the messages alone, or count the old ones.
#[test]
fn who_asks_for_the_messages_alone_gets_no_ask() {
    let desk = Desk::open();
    let first = desk.send(MINUTE * 2, "the lamp", |_| ());
    let second = desk.send(MINUTE, "another lamp", |_| ());

    let since = desk.ask(Start::MessagesSince(ago(MINUTE * 5)));
    let after = desk.ask(Start::MessagesAfter(first));
    for (moves, ids) in [(since, vec![first, second]), (after, vec![second])] {
        let moves = moves.expect("an answer");
        assert_eq!(Desk::ids(&moves), ids);
        assert_eq!((moves.asks, moves.older), (vec![], None));
    }
    assert_eq!(desk.moves().asks.len(), 2);
}

/// Break: drop the moment of a read, of one logged ahead of its message too, or take the last read for the first.
#[test]
fn an_open_ask_says_when_it_was_read() {
    let desk = Desk::open();
    let read = |id, minutes| {
        Record::Read(Read {
            id,
            reader: PEER.to_owned(),
            at: ago(MINUTE * minutes),
        })
    };
    let ask = desk.send(MINUTE * 9, "the lamp", |_| ());
    let of = |moves: Moves| {
        moves
            .asks
            .iter()
            .map(|ask| (ask.id, ask.read))
            .collect::<Vec<_>>()
    };
    assert_eq!(of(desk.moves()), [(ask, None)]);

    let ahead = ask.next();
    desk.log(|_| vec![read(ask, 8), read(ask, 7), read(ahead, 6)]);
    assert_eq!(desk.send(MINUTE * 5, "another lamp", |_| ()), ahead);

    assert_eq!(
        of(desk.moves()),
        [(ask, Some(ago(MINUTE * 8))), (ahead, Some(ago(MINUTE * 6)))]
    );
}

/// Break: judge a message by its own words alone, and what answers a hidden one shows.
#[test]
fn a_message_that_names_a_hidden_task_goes_with_all_that_comes_after_it() {
    let desk = Desk::open();
    let named = desk.send(MINUTE * 9, "T-0008 needs you", |_| ());
    let reply = desk.send(MINUTE * 8, "yes", |sent| {
        (sent.answer, sent.reply) = (true, Some(named))
    });
    let follows = desk.send(MINUTE * 7, "and now?", |sent| sent.follows = Some(reply));
    desk.send(MINUTE * 6, "a hand", |sent| sent.reply = Some(follows));
    let other = desk.send(MINUTE * 5, "the lamp", |_| ());

    let moves = desk.moves();

    assert_eq!(Desk::ids(&moves), [other]);
    assert_eq!(
        moves.asks.iter().map(|ask| ask.id).collect::<Vec<_>>(),
        [other]
    );
}

/// Break: keep what an earlier judge said, and the message about a pull request linked later shows.
#[test]
fn a_changed_judge_judges_the_messages_again() {
    let desk = Desk::open();
    let bare = desk.send(MINUTE * 3, "T-0001: #41 is ready", |_| ());
    let linked = desk.send(MINUTE * 2, LINKED, |_| ());
    let other = desk.send(MINUTE, "#41 of something", |_| ());
    assert_eq!(Desk::ids(&desk.moves()), [bare, linked, other]);

    desk.judges.now(Some(Screened::linking(&[LINKED])));
    assert_eq!(Desk::ids(&desk.moves()), [other]);

    desk.judges.now(None);
    assert!(desk.ask(Start::Since(ago(MINUTE))).is_err());
}

/// Break: keep what was judged while a task's repositories changed, and the bare number shows.
#[test]
fn a_task_s_new_repository_judges_the_messages_again() {
    let desk = Desk::open();
    desk.judges.now(Some(Screened::linking(&[LINKED])));
    *desk.staff.repo.lock().expect("the repo") = "acme/app";
    let bare = desk.send(MINUTE, "T-0001: #41 is ready", |_| ());
    assert_eq!(Desk::ids(&desk.moves()), [bare]);

    *desk.staff.repo.lock().expect("the repo") = "acme/site";

    let moves = desk.moves();
    assert!(
        moves.messages.is_empty() && moves.asks.is_empty(),
        "{moves:?}"
    );
}

/// A second answer reads no message of the window from the log, nor an open ask from before it. Break: let go of what
/// was judged at each ask.
#[test]
fn a_message_is_judged_once() {
    let desk = Desk::open();
    desk.send(TrafficRoute::WINDOW * 3 / 2, "an old lamp", |_| ());
    desk.send(MINUTE, "a new lamp", |_| ());
    let moves = desk.moves();
    assert_eq!((moves.asks.len(), moves.messages.len()), (2, 1));

    let log = desk.room.read(|mailroom| mailroom.file().to_owned());
    std::fs::write(log, "").expect("the log goes");

    assert_eq!(desk.moves(), moves);
}

/// Break: name a sender, a recipient or who owes an ask by the session of one without a name.
#[test]
fn a_member_without_a_name_is_left_out() {
    let desk = Desk::open();
    let stranger = "local_stranger";
    desk.send(MINUTE * 3, "to nobody known", |sent| {
        sent.to = vec![stranger.to_owned()]
    });
    let both = desk.send(MINUTE * 2, "to two", |sent| {
        sent.to.push(stranger.to_owned())
    });
    desk.send(MINUTE, "from nobody known", |sent| {
        (sent.sender, sent.name) = (stranger.to_owned(), String::new());
    });

    let moves = desk.moves();

    assert_eq!(Desk::ids(&moves), [both]);
    assert_eq!(
        moves.asks.iter().map(|ask| ask.id).collect::<Vec<_>>(),
        [both]
    );
    let wire = serde_json::to_string(&moves).expect("it writes");
    assert!(!wire.contains(stranger), "{wire}");
}

/// Break: take a word's number for a member's name, and it flies over the page as one.
#[test]
fn the_owner_s_word_and_its_answer_are_no_member_s_messages() {
    let desk = Desk::open();
    let word = desk.send(MINUTE * 2, "is the oven off?", |sent| {
        (sent.sender, sent.name) = ("W-0001".to_owned(), "owner".to_owned());
    });
    desk.send(MINUTE, "it is", |sent| {
        sent.to = vec!["W-0001".to_owned()];
        sent.follows = Some(word);
    });

    let moves = desk.moves();

    assert_eq!(Desk::ids(&moves), []);
    assert!(moves.asks.is_empty(), "{:?}", moves.asks);
}

/// Each of the peer's messages goes by another address, a role or a meeting. Break: judge a recipient by its id alone, or
/// keep what was judged of a member that got a new name.
#[test]
fn a_recipient_named_for_a_hidden_task_hides_the_message() {
    let desk = Desk::open();
    let ask = desk.send(MINUTE * 2, "the lamp is out", |sent| {
        sent.address = "developer".to_owned();
        sent.to.push(DEV.to_owned());
    });
    let after = desk.send(MINUTE, "it burns", |sent| {
        (sent.to, sent.follows) = (vec![DEV.to_owned()], Some(ask));
    });
    assert_eq!(Desk::ids(&desk.moves()), [ask, after]);

    *desk.staff.peer.lock().expect("the name") = "t8-fix";

    let moves = desk.moves();
    assert!(
        moves.messages.is_empty() && moves.asks.is_empty(),
        "{moves:?}"
    );

    *desk.staff.peer.lock().expect("the name") = "lamp";
    assert_eq!(Desk::ids(&desk.moves()), [ask, after]);
}

/// Break: cut an answer without saying so, or begin the next with the message it ends with.
#[test]
fn a_long_window_comes_in_parts() {
    let desk = Desk::open();
    let first = desk.send(TrafficRoute::WINDOW + MINUTE, "too old", |sent| {
        sent.offer = true
    });
    desk.log(|mailroom| {
        let next = mailroom.next_id();
        let line = mailroom
            .line(first)
            .expect("the line")
            .message()
            .expect("a message");
        let ids = std::iter::successors(Some(next), |id| Some(id.next()));
        ids.take(TrafficRoute::MOST + 1)
            .map(|id| {
                Record::Sent(Sent {
                    id,
                    at: ago(MINUTE),
                    ..line.clone()
                })
            })
            .collect()
    });

    let moves = desk.moves();
    assert!(moves.more && moves.messages.len() == TrafficRoute::MOST);
    let last = moves.messages.last().expect("a message").id;

    let rest = desk.ask(Start::After(last)).expect("an answer");
    assert_eq!(Desk::ids(&rest), [last.next()]);
    assert!(!rest.more);
    let whole = desk.ask(Start::After(first)).expect("an answer");
    assert_eq!(whole.messages[0].id, moves.messages[0].id);
}
