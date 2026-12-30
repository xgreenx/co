//! `msg.handover`, `msg.sized` and `msg.unpublished` through their handler: the ringer's and the publisher's notices
//! from `co-watch`, written by the daemon from the facts it checks, as Python's watcher writes them; and the watcher's
//! own messages its timed duties send.

use std::{
    sync::{
        Arc,
        mpsc,
    },
    thread,
    time::{
        Duration,
        Instant,
    },
};

use co_core::{
    At,
    Clock,
    CompanySession,
    Limit,
    Minute,
    Never,
    StaffLimits,
    daemon::{
        Caller,
        Handler,
        Reply,
        Route,
    },
};
use co_fixtures::{
    member_name,
    settings::settings,
    staff::{
        NOON,
        rest,
    },
    store::{
        command,
        repository,
    },
    tasks::{
        HEAD,
        URL,
        pull,
    },
};
use co_messages::{
    envelope::{
        HandedOver,
        HandoverAsk,
        HandoverRoute,
        LimitedAsk,
        LimitedRoute,
        MergeAsk,
        MessageId,
        Recipient,
        SentTo,
        SizedAsk,
        SizedRoute,
        UncalledAsk,
        UncalledRoute,
        UnheardAsk,
        UnheardRoute,
        UnpublishedAsk,
        UnpublishedRoute,
        Unstarted,
        UnwokenAsk,
        UnwokenRoute,
        WOKEN_LIMIT,
    },
    members::Reach,
    messages::{
        WATCHER,
        mailroom::{
            History,
            Mailroom,
            MailroomError,
        },
        record::{
            ByItself,
            Record,
            Sent,
            Wake,
        },
        room::Room,
    },
    msg::notices::{
        NoticeError,
        WakeNotices,
        WatcherSends,
    },
};
use co_session::session::SessionId;
use co_store::{
    called::called,
    publish::{
        Logs,
        Stall,
    },
    roster::Directory,
    store::ReadStore,
};
use jiff::Timestamp;
use serde_json::value::to_raw_value;
use tempfile::TempDir;

use crate::{
    messages::numbered as id,
    resolve::Fixed,
};

const ME: &str = "local_me";
const LEAD: &str = "local_lead";
const BOSS: &str = "local_boss";
const STRANGER: &str = "local_stranger";
const CALLER: Caller = Caller {
    pid: 4242,
    pid_version: 7,
};
/// How long a test waits for what it expects before it fails.
const BOUND: Duration = Duration::from_secs(10);

/// The daemon's now.
fn now() -> At {
    "2026-12-18T04:00:00+00:00"
        .parse()
        .unwrap_or_else(|e| panic!("{e}"))
}

/// When the wake started: an hour before now.
fn since() -> At {
    now() - Duration::from_secs(3600)
}

/// When the wake a later watcher took over started: past the longest a wake runs, as Python's `take_over` hands over a
/// wake it stopped or one an earlier watcher left.
fn long_since() -> At {
    now() - Duration::from_secs(6 * 3600)
}

fn minutes(n: u64) -> Duration {
    Duration::from_secs(60 * n)
}

fn session(key: &str) -> CompanySession {
    key.parse().unwrap_or_else(|e| panic!("{e}"))
}

/// A developer, its lead and a manager, standing.
fn directory() -> Directory {
    let names = [(ME, "me"), (LEAD, "lead-1"), (BOSS, "manager")];
    Directory {
        names: names
            .iter()
            .map(|(id, name)| (id.to_string(), name.to_string()))
            .collect(),
        roles: [
            ("developer".to_owned(), [ME].map(str::to_owned).into()),
            ("manager".to_owned(), [BOSS].map(str::to_owned).into()),
        ]
        .into(),
        aliases: Default::default(),
        former: Default::default(),
        staff: [(ME, "developer"), (LEAD, "team-lead"), (BOSS, "manager")]
            .map(|(member, role)| (member.to_owned(), role.to_owned()))
            .into(),
        ..Directory::default()
    }
}

/// A clock that always reads [`now`].
struct Stopped;

impl Clock for Stopped {
    fn now(&self) -> Timestamp {
        now().into()
    }
}

fn sent(n: u32, sender: &str, to: &str, at: At) -> Sent {
    Sent {
        id: id(n),
        at,
        sender: sender.to_owned(),
        name: String::new(),
        to: vec![to.to_owned()],
        address: to.to_owned(),
        text: format!("message {n}"),
        meeting: None,
        notice: false,
        no_deadline: false,
        answer: false,
        reply: None,
        asks_back: false,
        acts: Vec::new(),
        files: Vec::new(),
        moved_from: None,
        follows: None,
        offer: false,
        wake: None,
        about: None,
        from: None,
        teller: None,
    }
}

/// The log around a wake of mine that started at [`since`], woken for M-0001 and M-0002:
/// - M-0001 and M-0002, the lead's messages to me before it;
/// - M-0003, mine to the lead before it;
/// - M-0004, the lead's message to me after it started.
fn history() -> Vec<Record> {
    vec![
        Record::Sent(sent(1, LEAD, ME, since() - minutes(60))),
        Record::Sent(sent(2, LEAD, ME, since() - minutes(20))),
        Record::Sent(sent(3, ME, LEAD, since() - minutes(10))),
        Record::Sent(sent(4, LEAD, ME, since() + minutes(15))),
    ]
}

/// A hand-over ask for `member`'s wake for `woken`, started at `since`.
fn ask(member: &str, woken: &[u32], since: At) -> HandoverAsk {
    HandoverAsk {
        member: session(member),
        woken: woken.iter().map(|&n| id(n)).collect(),
        since,
    }
}

/// Python's `HANDOVER` for a wake woken for M-0001 that sent M-0003 and M-0005.
const TAKEN_OVER: &str = "A headless wake of this session ran beside you for M-0001 and has ended. Its work is not in \
your conversation: it sent M-0003, M-0005 (`co msg inbox --all | tail -60`). Read your threads and branches before you \
redo or continue it.";

/// A mailroom whose history holds a log, and the notices' handler over it.
struct Desk {
    folder: TempDir,
    room: Arc<Room>,
    notices: WakeNotices,
}

impl Desk {
    fn new() -> Desk {
        Desk::of(history())
    }

    /// A desk whose history holds `records`.
    fn of(records: Vec<Record>) -> Desk {
        let folder = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let log: String = records
            .into_iter()
            .map(|record| record.line().unwrap_or_else(|e| panic!("{e}")) + "\n")
            .collect();
        Desk::started(folder, log)
    }

    /// The desk over `folder`'s mailroom, opened again: it folds its history and its own log at open.
    fn reopened(self) -> Desk {
        let Desk {
            folder,
            room,
            notices,
        } = self;
        drop(notices);
        drop(room);
        let mailroom = Mailroom::open(&folder.path().join("messages"))
            .unwrap_or_else(|e| panic!("{e}"));
        Desk::over(folder, mailroom)
    }

    /// The desk over a mailroom started in `folder` with `log` as its history.
    fn started(folder: TempDir, log: String) -> Desk {
        let history = History {
            tasks: "9a8b7c".into(),
            log: log.into_bytes(),
        };
        let mailroom =
            Mailroom::start(&folder.path().join("messages"), &history, since())
                .unwrap_or_else(|e| panic!("{e}"));
        Desk::over(folder, mailroom)
    }

    fn over(folder: TempDir, mailroom: Mailroom) -> Desk {
        let room = Arc::new(Room::of(mailroom));
        let notices = WakeNotices {
            room: Arc::clone(&room),
            staff: Arc::new(Fixed(Reach {
                directory: Arc::new(directory()),
            })),
            clock: Arc::new(Stopped),
            store: Arc::new(ReadStore::folder(folder.path().join("tasks"))),
            publish_logs: Logs {
                daemon: "/daemon.log".into(),
                commands: "/commands.log".into(),
            },
            told: Arc::default(),
        };
        Desk {
            folder,
            room,
            notices,
        }
    }

    /// The wake's own message to the lead, sent through the daemon after it started.
    fn reply(&self) -> MessageId {
        self.room
            .append(
                |mailroom| {
                    let reply = Sent {
                        id: mailroom.next_id(),
                        ..sent(0, ME, LEAD, since() + minutes(10))
                    };
                    Ok::<_, MailroomError>((vec![Record::Sent(reply.clone())], reply.id))
                },
                |_, id| id,
            )
            .unwrap_or_else(|e| panic!("{}", e.flat()))
    }

    /// A message from `sender` to me, logged now.
    fn owes(&self, sender: &str) -> MessageId {
        self.room
            .append(
                |mailroom| {
                    let sent = Sent {
                        id: mailroom.next_id(),
                        ..sent(0, sender, ME, now())
                    };
                    Ok::<_, MailroomError>((vec![Record::Sent(sent.clone())], sent.id))
                },
                |_, id| id,
            )
            .unwrap_or_else(|e| panic!("{}", e.flat()))
    }

    /// `route`'s answer to `ask` through the handler, as a peer asks it.
    fn wire<R: Route>(&self, ask: &R::Ask) -> Result<R::Answer, String> {
        let ask = to_raw_value(ask).unwrap_or_else(|e| panic!("{e}"));
        match self.notices.handle(&CALLER, R::NAME, &ask) {
            Reply::Answer(answer) => {
                Ok(serde_json::from_str(answer.get()).unwrap_or_else(|e| panic!("{e}")))
            }
            Reply::Refused(why) => Err(why),
        }
    }

    /// The seq of the mailroom: it rises with each record logged.
    fn seq(&self) -> u64 {
        self.room.read(|mailroom| mailroom.seq()).0
    }
}

fn recipient(key: &str, name: &str) -> Recipient {
    Recipient {
        name: member_name(name),
        session: session(key),
        rang: false,
        due: None,
        deaf: None,
    }
}

/// The notice names the messages the wake was woken for, as the ringer recorded them, and what I sent since it started
/// (the wake's reply, not M-0003 from before), in Python's HANDOVER words, logged from `co-watch` to me alone. Break:
/// `sent_since` ignoring `since` (M-0003 named).
#[test]
fn a_handover_names_the_woken_messages_and_what_the_member_sent_since() {
    let desk = Desk::new();
    let reply = desk.reply();
    let answer = desk
        .wire::<HandoverRoute>(&ask(ME, &[1, 2], since()))
        .unwrap_or_else(|why| panic!("{why}"));
    assert_eq!(answer.sent, [reply]);
    assert_eq!(answer.notice.to, [recipient(ME, "me")]);
    let notice = desk.room.logged(answer.notice.id);
    assert_eq!(
        notice.text,
        format!(
            "A headless wake of this session ran beside you for M-0001, M-0002 and has ended. Its work is not in your \
             conversation: it sent {reply} (`co msg inbox --all | tail -60`). Read your threads and branches before you \
             redo or continue it."
        )
    );
    assert_eq!(
        (
            notice.sender.as_str(),
            notice.name.as_str(),
            notice.address.as_str(),
            notice.notice
        ),
        (WATCHER, WATCHER, ME, true)
    );
    assert_eq!(notice.to, [ME]);
    assert_eq!(notice.at, now());
}

/// A wake that sent nothing is told so, in Python's words.
#[test]
fn a_handover_of_a_wake_that_sent_nothing_says_so() {
    let desk = Desk::new();
    let answer = desk
        .notices
        .handover(ask(ME, &[1], since()))
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(answer.sent.is_empty());
    let text = desk.room.logged(answer.notice.id).text;
    assert!(
        text.contains(
            "Its work is not in your conversation: it sent no message. Read your threads"
        ),
        "{text}"
    );
}

/// The mailroom started again over its logs answers the same: what the member sent through the daemon is folded from
/// its own log at open, as the history is.
#[test]
fn a_reopened_mailroom_hands_over_what_its_own_log_holds() {
    let desk = Desk::new();
    let reply = desk.reply();
    let desk = desk.reopened();
    let answer = desk
        .notices
        .handover(ask(ME, &[1, 2], since()))
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(answer.sent, [reply]);
}

/// A start ahead of now, one before any message to or from the member, and a member the staff does not name are each
/// refused with their own error, and log nothing; a start at the member's first message is in reach. Breaks: no check
/// of a start ahead; `known_by` always true (the start before answered).
#[test]
fn a_handover_is_refused_for_a_start_out_of_reach_or_a_stranger() {
    let desk = Desk::new();
    let first = since() - minutes(60);
    let seq = desk.seq();
    assert!(matches!(
        desk.notices
            .handover(ask(ME, &[1], now() + Duration::from_secs(1))),
        Err(NoticeError::Ahead { .. })
    ));
    assert!(matches!(
        desk.notices.handover(ask(ME, &[1], first - Duration::from_secs(1))),
        Err(NoticeError::Before { member, .. }) if member.as_str() == ME
    ));
    assert!(matches!(
        desk.notices.handover(ask(STRANGER, &[1], since())),
        Err(NoticeError::NoMember(member)) if member.as_str() == STRANGER
    ));
    assert_eq!(desk.seq(), seq);
    assert!(
        desk.notices.handover(ask(ME, &[1], first)).is_ok(),
        "a start at the first message is in reach"
    );
    assert_eq!(desk.seq(), seq + 1);
}

/// A woken list that names nothing, more than [`WOKEN_LIMIT`] messages, one message twice, or a message that is not the
/// member's is refused, and logs nothing; [`WOKEN_LIMIT`] messages pass the bound. Breaks: no duplicate check; no
/// limit; `received` always true (M-0003 and M-0999 named).
#[test]
fn a_handover_is_refused_for_woken_messages_out_of_bounds_or_not_the_member_s() {
    let desk = Desk::new();
    let seq = desk.seq();
    let many = |n: u32| (1000..1000 + n).collect::<Vec<u32>>();
    assert!(matches!(
        desk.notices.handover(ask(ME, &[], since())),
        Err(NoticeError::NoWoken)
    ));
    assert!(matches!(
        desk.notices.handover(ask(ME, &many(201), since())),
        Err(NoticeError::TooMany(201))
    ));
    let at_limit = desk
        .notices
        .handover(ask(ME, &many(WOKEN_LIMIT as u32), since()));
    assert!(
        matches!(at_limit, Err(NoticeError::NotTo { .. })),
        "{at_limit:?}"
    );
    assert!(matches!(
        desk.notices.handover(ask(ME, &[1, 2, 1], since())),
        Err(NoticeError::Twice(twice)) if twice == id(1)
    ));
    assert!(matches!(
        desk.notices.handover(ask(ME, &[1, 3], since())),
        Err(NoticeError::NotTo { id: not, .. }) if not == id(3)
    ));
    assert!(matches!(
        desk.notices.handover(ask(ME, &[999], since())),
        Err(NoticeError::NotTo { id: not, .. }) if not == id(999)
    ));
    assert_eq!(desk.seq(), seq);
}

/// A wake a later watcher took over, started more than four hours back, is handed over as Python's watcher hands it
/// over (`take_over`): its woken message, and both replies it sent, the one past the four hours too, not mine from
/// before it.
#[test]
fn a_taken_over_wake_is_handed_over_as_python_s_watcher_does() {
    let start = long_since();
    let desk = Desk::of(vec![
        Record::Sent(sent(1, LEAD, ME, start - minutes(30))),
        Record::Sent(sent(2, ME, LEAD, start - minutes(10))),
        Record::Sent(sent(3, ME, LEAD, start + minutes(20))),
        Record::Sent(sent(4, LEAD, ME, start + minutes(60))),
        Record::Sent(sent(5, ME, LEAD, start + minutes(270))),
    ]);
    let asked = ask(ME, &[1], start);
    let answer = desk
        .notices
        .handover(asked)
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(answer.sent, [id(3), id(5)]);
    let notice = desk.room.logged(answer.notice.id);
    assert_eq!(notice.text, TAKEN_OVER);
    assert_eq!(notice.to, [ME]);
}

/// The managers are told of a wake past the window, in digit groups, from `co-watch`; a count at the window itself, or
/// a stranger, is refused. Breaks: `tokens < limit` (the count at the window posted); or begin a turn of theirs for it.
#[test]
fn sized_tells_the_managers_of_a_wake_past_the_window() {
    let desk = Desk::new();
    let told: SentTo = desk
        .wire::<SizedRoute>(&SizedAsk {
            member: session(ME),
            tokens: 1_234_567,
            limit: 600_000,
        })
        .unwrap_or_else(|why| panic!("{why}"));
    assert_eq!(told.to, [recipient(BOSS, "manager")]);
    let notice = desk.room.logged(told.id);
    assert_eq!(
        notice.text,
        "me (local_me)'s wake read 1,234,567 tokens of context in its last call, past the 600,000 it is \
         compacted at, so claude did not compact it, and each cold wake writes that history to the cache again. A \
         claude release may have dropped the variable CLAUDE_CODE_AUTO_COMPACT_WINDOW."
    );
    assert_eq!(
        (
            notice.sender.as_str(),
            notice.address.as_str(),
            notice.notice,
            notice.wakes()
        ),
        (WATCHER, "manager", true, Wake::Ride)
    );
    assert!(matches!(
        desk.notices.sized(SizedAsk {
            member: session(ME),
            tokens: 600_000,
            limit: 600_000,
        }),
        Err(NoticeError::Small {
            tokens: 600_000,
            limit: 600_000,
        })
    ));
    assert!(matches!(
        desk.notices.sized(SizedAsk {
            member: session(STRANGER),
            tokens: 1_234_567,
            limit: 600_000,
        }),
        Err(NoticeError::NoMember(_))
    ));
}

/// The leads are told of a failed wake; a stranger's is refused. Break: address the managers.
#[test]
fn unwoken_tells_the_leads_of_a_failed_wake() {
    let mut desk = Desk::new();
    let mut directory = directory();
    directory
        .roles
        .insert("team-lead".to_owned(), [LEAD].map(str::to_owned).into());
    desk.notices.staff = Arc::new(Fixed(Reach {
        directory: Arc::new(directory),
    }));
    let told: SentTo = desk
        .wire::<UnwokenRoute>(&UnwokenAsk {
            member: session(ME),
        })
        .unwrap_or_else(|why| panic!("{why}"));
    assert_eq!(told.to, [recipient(LEAD, "lead-1")]);
    let notice = desk.room.logged(told.id);
    assert_eq!(
        notice.text,
        "The wake of me (local_me) failed, so its messages wait. The ringer's log holds the reason, at `the wake \
         failed`. It is woken again every ten minutes. While wakes go on failing for that reason, no other is told."
    );
    assert_eq!((notice.sender.as_str(), notice.notice), (WATCHER, true));
    let stranger = desk.notices.unwoken(UnwokenAsk {
        member: session(STRANGER),
    });
    assert!(matches!(stranger, Err(NoticeError::NoMember(_))));
}

/// Break: refuse the notice where no member leads.
#[test]
fn unwoken_tells_the_managers_of_a_company_without_a_lead() {
    let desk = Desk::new();
    let told = desk
        .notices
        .unwoken(UnwokenAsk {
            member: session(ME),
        })
        .unwrap_or_else(|why| panic!("{why}"));
    assert_eq!(told.to, [recipient(BOSS, "manager")]);
}

/// The managers are told of a chat that no call started; a stranger's is refused. Break: address the leads.
#[test]
fn uncalled_tells_the_managers_of_a_chat_that_did_not_start() {
    let desk = Desk::new();
    let told: SentTo = desk
        .wire::<UncalledRoute>(&UncalledAsk {
            member: session(ME),
            since: None,
            why: None,
        })
        .unwrap_or_else(|why| panic!("{why}"));
    assert_eq!(told.to, [recipient(BOSS, "manager")]);
    let notice = desk.room.logged(told.id);
    assert_eq!(
        notice.text,
        "The chat of me (local_me) has no process, and no call through another chat started it. Its messages wake it \
         without a window until it runs again. Open it in the app: what it shows there is the reason."
    );
    assert_eq!(
        (notice.sender.as_str(), notice.notice, notice.wakes()),
        (WATCHER, true, Wake::Now)
    );
    let stranger = desk.notices.uncalled(UncalledAsk {
        member: session(STRANGER),
        since: None,
        why: None,
    });
    assert!(matches!(stranger, Err(NoticeError::NoMember(_))));
}

/// Break: name neither the conversation that the chat opens nor since when.
#[test]
fn uncalled_says_since_when_and_why_the_chat_does_not_start() {
    let opens: SessionId = "11111111-1111-4111-8111-111111111111".parse().unwrap();
    let runs: SessionId = "22222222-2222-4222-8222-222222222222".parse().unwrap();
    let gone = Unstarted::Gone {
        opens: opens.clone(),
    };
    let elsewhere = Unstarted::Elsewhere {
        opens: opens.clone(),
        runs: runs.clone(),
    };
    let cases = [
        (
            gone,
            format!(
                "no call through another chat started it: it opens the conversation {opens}, of which no history lies on \
                 this machine."
            ),
        ),
        (
            elsewhere,
            format!(
                "nothing calls it: it opens the conversation {opens}, and its member goes on in {runs}."
            ),
        ),
    ];
    for (why, words) in cases {
        let desk = Desk::new();
        let since = "2026-12-30T12:47:38Z".parse::<Timestamp>().unwrap();
        let told = desk
            .wire::<UncalledRoute>(&UncalledAsk {
                member: session(ME),
                since: Some(since.into()),
                why: Some(why),
            })
            .unwrap_or_else(|why| panic!("{why}"));
        assert_eq!(
            desk.room.logged(told.id).text,
            format!(
                "The chat of me (local_me) has no process since {} UTC, and {words} Its messages wake it without a window \
                 until it runs again.",
                Minute::from(At::from(since))
            )
        );
    }
}

/// A member its plan's limit stopped is told to go on, in a notice from `co-watch` that prompts it; a stranger is
/// refused.
#[test]
fn limited_tells_the_member_to_go_on() {
    let desk = Desk::new();
    let told: SentTo = desk
        .wire::<LimitedRoute>(&LimitedAsk {
            member: session(ME),
        })
        .unwrap_or_else(|why| panic!("{why}"));
    assert_eq!(told.to, [recipient(ME, "me")]);
    let notice = desk.room.logged(told.id);
    assert_eq!(
        notice.text,
        "The plan's usage limit ended your last turn, and the plan answers again. Go on with what that turn left \
         unfinished."
    );
    assert_eq!((notice.sender.as_str(), notice.notice), (WATCHER, true));
    let prompts = |mailroom: &Mailroom| {
        let mut prompting = mailroom.inbox(ME).prompting();
        prompting.any(|p| p.id == told.id)
    };
    assert!(desk.room.read(prompts));
    assert!(matches!(
        desk.notices.limited(LimitedAsk {
            member: session(STRANGER)
        }),
        Err(NoticeError::NoMember(_))
    ));
}

/// Each sender of a message the member still has not read is told of its own, once; one it read, one not asked, the
/// watcher's own and a stranger's tell no one.
#[test]
fn unheard_tells_each_sender_of_its_unread_messages() {
    let desk = Desk::new();
    let [first, read, second, boss, watcher, stranger, unasked] =
        [LEAD, LEAD, LEAD, BOSS, WATCHER, STRANGER, BOSS].map(|sender| desk.owes(sender));
    desk.room
        .mark_read(ME, &[read], now())
        .unwrap_or_else(|e| panic!("{e}"));
    let told = desk
        .wire::<UnheardRoute>(&UnheardAsk {
            member: session(ME),
            ids: vec![first, read, second, boss, watcher, stranger],
        })
        .unwrap_or_else(|why| panic!("{why}"));
    let told: Vec<(Vec<Recipient>, String)> = told
        .into_iter()
        .map(|sent| (sent.to, desk.room.logged(sent.id).text))
        .collect();
    let text = |ids: &str| {
        format!(
            "me has not read {ids}: its session was rung twice and sits idle. Do not wait on it: ask its {:#} or \
             another member.",
            called("team-lead")
        )
    };
    assert_eq!(
        told,
        [
            (vec![recipient(BOSS, "manager")], text(&boss.to_string())),
            (
                vec![recipient(LEAD, "lead-1")],
                text(&format!("{first}, {second}"))
            ),
        ],
        "not of {unasked}, which was not asked"
    );
}

/// A refusal reaches the peer as the route's refusal, naming why.
#[test]
fn a_refused_notice_reaches_the_peer_with_its_reason() {
    let desk = Desk::new();
    let refused = desk.wire::<SizedRoute>(&SizedAsk {
        member: session(ME),
        tokens: 5,
        limit: 350_000,
    });
    assert_eq!(
        refused,
        Err(
            "5 tokens is no large context: the notice is for more than 350000".to_owned()
        )
    );
    let answer: Result<HandedOver, String> =
        desk.wire::<HandoverRoute>(&ask(ME, &[3], since()));
    assert_eq!(answer, Err("M-0003 is no message to local_me".to_owned()));
}

/// The watcher's notice prompts its recipient as Python's ring of it did: a wait of mine parked on the room ends with
/// it, and the answer counts me rung. Break: `rang` never counted.
#[test]
fn a_handover_wakes_the_member_s_parked_wait_and_counts_it_rung() {
    let desk = Desk::new();
    let parked = Arc::clone(&desk.room);
    let (waiting, looked) = mpsc::channel();
    let waiter = thread::spawn(move || {
        parked.wait_as(ME, Instant::now() + BOUND, |mailroom| {
            let _ = waiting.send(());
            mailroom
                .inbox(ME)
                .unread()
                .find(|sent| sent.sender == WATCHER)
                .map(|sent| sent.id)
        })
    });
    looked.recv_timeout(BOUND).unwrap_or_else(|e| panic!("{e}"));
    let answer = desk
        .notices
        .handover(ask(ME, &[1], since()))
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(answer.notice.to[0].rang);
    assert_eq!(
        waiter
            .join()
            .unwrap_or_else(|_| panic!("the waiter panicked")),
        Some(answer.notice.id)
    );
}

/// A desk whose store's branch has one commit, made at `at`, that no origin has: unpublished since then.
fn unpublished_since(at: &str) -> Desk {
    let mut desk = Desk::new();
    let root = desk.folder.path().join("branch");
    repository(&root);
    let done = command(&root)
        .args(["commit", "-q", "--amend", "--no-edit"])
        .env("GIT_COMMITTER_DATE", at)
        .output()
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(
        done.status.success(),
        "{}",
        String::from_utf8_lossy(&done.stderr)
    );
    desk.notices.store = Arc::new(ReadStore::branch(root, co_core::System::default()));
    desk
}

/// A refused push is told to the managers once per backlog, in the text Python's publisher told. Break: the `told`
/// set never kept (told twice).
#[test]
fn a_refused_publish_is_told_to_the_managers_once() {
    let desk = unpublished_since("2026-12-18T03:58:00+00:00");
    let told: SentTo = desk
        .wire::<UnpublishedRoute>(&UnpublishedAsk {
            stall: Stall::Refused,
        })
        .unwrap_or_else(|why| panic!("{why}"));
    assert_eq!(told.to, [recipient(BOSS, "manager")]);
    let notice = desk.room.logged(told.id);
    assert_eq!(
        notice.text,
        "The tasks branch on origin has commits this store does not, so nothing is published: 1 unpublished since \
         03:58 UTC. Merge them by build/task-folder.md, \"A refused publish\"."
    );
    assert_eq!(
        (
            notice.sender.as_str(),
            notice.address.as_str(),
            notice.notice
        ),
        (WATCHER, "manager", true)
    );
    assert!(matches!(
        desk.notices.unpublished(UnpublishedAsk {
            stall: Stall::Refused
        }),
        Err(NoticeError::Told { .. })
    ));
}

/// A failing publish is told once its oldest commit waited past co-store's `LATE`, naming the log, and not before.
/// Break: the `LATE` check dropped (told at 5 minutes).
#[test]
fn a_failing_publish_is_told_once_it_is_late() {
    let early = unpublished_since("2026-12-18T03:55:00+00:00");
    assert!(matches!(
        early.notices.unpublished(UnpublishedAsk {
            stall: Stall::Failing
        }),
        Err(NoticeError::NotLate { .. })
    ));

    let late = unpublished_since("2026-12-18T03:00:00+00:00");
    let told = late
        .notices
        .unpublished(UnpublishedAsk {
            stall: Stall::Failing,
        })
        .unwrap_or_else(|why| panic!("{why}"));
    assert_eq!(
        late.room.logged(told.id).text,
        format!(
            "The task store is not published: 1 unpublished since 03:00 UTC. Its pushes fail; `co publish` logs why in \
             {}.",
            "/daemon.log or /commands.log"
        )
    );
    assert!(matches!(
        late.notices.unpublished(UnpublishedAsk {
            stall: Stall::Failing
        }),
        Err(NoticeError::Told { .. })
    ));
}

/// A store origin has whole has nothing to tell.
#[test]
fn a_published_store_has_no_notice() {
    let desk = Desk::new();
    assert!(matches!(
        desk.notices.unpublished(UnpublishedAsk {
            stall: Stall::Refused
        }),
        Err(NoticeError::Published)
    ));
}

impl Desk {
    /// The watcher's own messages, as a timed duty sends them, over this desk's mailroom and the staff `reach`.
    fn watcher(&self, reach: Reach) -> WatcherSends {
        WatcherSends {
            room: Arc::clone(&self.room),
            staff: Arc::new(Fixed(reach)),
            clock: Arc::new(Stopped),
            settings: settings(StaffLimits::default()),
        }
    }
}

/// Breaks: log the notice alone, and nothing merges; write a second line for the same head; send the same text for another
/// head, which a manager who has not read the first is not sent.
#[test]
fn the_watchers_own_merge_line_stands_once_for_each_head() {
    let desk = Desk::new();
    let sends = desk.watcher(Reach {
        directory: Arc::new(directory()),
    });
    let line = |sha: &str| MergeAsk {
        pr: pull(URL),
        sha: sha.to_owned(),
        tested_on: HEAD.to_owned(),
        unnamed: None,
        by_itself: Some(ByItself { after: Vec::new() }),
    };
    let stands = || {
        desk.room.read(|mailroom| {
            let pr = pull(URL);
            let lines = mailroom.last_merge_lines(&pr);
            lines
                .map(|line| (line.id, line.by.clone(), line.sha.clone()))
                .collect::<Vec<_>>()
        })
    };
    let later = "b".repeat(40);
    sends
        .merge_line(&line(HEAD), "What: it is newer.")
        .expect("a line");
    let first = stands();
    // Another text, since the same one is not sent again to who has not read it.
    sends
        .merge_line(&line(HEAD), "What: it is new.")
        .expect("no second line");
    let again = stands();
    sends
        .merge_line(&line(&later), "What: it is newer.")
        .expect("a line");
    let second = stands();

    let [(line, by, sha)] = first.as_slice() else {
        panic!("one line: {first:?}")
    };
    assert_eq!((by.as_str(), sha.as_str()), (WATCHER, HEAD));
    assert_eq!(again, first);
    assert!(desk.room.logged(*line).notice, "nobody answers it");
    assert!(
        matches!(second.as_slice(), [(next, _, sha)] if next > line && *sha == later),
        "{second:?}"
    );
}

/// Python's `from_watcher` with `notice=False`, as `watch_runs` asks the managers of a billing block: from the
/// watcher, to every manager, a message that waits on an answer.
/// Break: log every watcher message as a notice, and the billing ask waits on no one.
#[test]
fn a_watcher_s_ask_to_the_managers_waits_on_an_answer() {
    let desk = Desk::new();
    let sends = desk.watcher(Reach {
        directory: Arc::new(directory()),
    });
    let id = sends
        .send("manager", "billing stopped the runs", false, Wake::Now)
        .unwrap_or_else(|e| panic!("{e}"));
    let sent = desk.room.logged(id);
    let shape = (
        sent.sender.as_str(),
        sent.name.as_str(),
        sent.address.as_str(),
        sent.to.clone(),
        sent.notice,
        sent.text.as_str(),
        sent.at,
    );
    assert_eq!(
        shape,
        (
            WATCHER,
            WATCHER,
            "manager",
            vec![BOSS.to_owned()],
            false,
            "billing stopped the runs",
            now()
        )
    );
}

/// Python's `from_watcher`: a watcher's message to a role goes to its standing member and wakes as the duty says.
/// Break: log every watcher message as one that wakes at once, and a notice that rides wakes its reader.
#[test]
fn a_watcher_s_message_to_a_role_goes_to_its_member_and_wakes_as_named() {
    let desk = Desk::new();
    let sends = desk.watcher(Reach {
        directory: Arc::new(directory()),
    });
    let id = sends
        .send("developer", "an alert fires", true, Wake::Ride)
        .unwrap_or_else(|e| panic!("{e}"));
    let sent = desk.room.logged(id);
    assert_eq!(
        (
            sent.address.as_str(),
            sent.to.clone(),
            sent.notice,
            sent.wakes()
        ),
        ("developer", vec![ME.to_owned()], true, Wake::Ride),
        "the wake the duty named is logged"
    );
}

/// An address that names no member is refused, and nothing is logged.
#[test]
fn a_watcher_s_message_to_no_member_is_refused_and_logs_nothing() {
    let desk = Desk::new();
    let before = desk.seq();
    let sends = desk.watcher(Reach {
        directory: Arc::new(directory()),
    });
    let refused = sends
        .send("no-such-role", "an alert fires", true, Wake::Now)
        .map(|id| id.to_string());
    assert!(refused.is_err(), "{refused:?}");
    assert_eq!(desk.seq(), before);
}

/// A watcher's message to a role of co's own that nobody has goes to the manager, once where the duty tells the managers
/// the same.
///
/// Breaks, each in turn: refuse it, and a duty that tells the team lead fails at every pass; send it whatever the
/// managers were told, and they read each alert twice.
#[test]
fn a_watcher_s_message_to_a_team_lead_nobody_is_goes_to_the_managers_once() {
    let desk = Desk::new();
    let sends = desk.watcher(Reach {
        directory: Arc::new(directory()),
    });
    let send = |address: &str, text: &str| {
        sends
            .send(address, text, true, Wake::Now)
            .unwrap_or_else(|e| panic!("{e}"))
    };
    let drill = send("team-lead", "the drill failed");
    let sent = desk.room.logged(drill);
    assert_eq!(
        (sent.address.as_str(), sent.to),
        ("manager", vec![BOSS.to_owned()])
    );
    let alert = send("manager", "the disk is full");
    assert_eq!(send("team-lead", "the disk is full"), alert);
}

/// The watcher's word to a role whose members all rest goes to the managers, and one to a resting member's name to it.
///
/// Break: refuse it as `co msg send` does, and nobody hears of the alert.
#[test]
fn a_watcher_s_message_to_a_role_that_rests_whole_goes_to_the_managers() {
    let desk = Desk::new();
    let mut directory = directory();
    let role = directory.staff[ME].clone();
    let name = directory.label(ME).to_owned();
    let rests = |member: &String| (member.clone(), rest(member, NOON));
    directory.rests = directory.staff.keys().map(rests).collect();
    let sends = desk.watcher(Reach {
        directory: Arc::new(directory),
    });
    for (address, to) in [(role, BOSS), (name, ME)] {
        let id = sends
            .send(&address, "an alert fires", true, Wake::Now)
            .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(desk.room.logged(id).to, [to], "{address}");
    }
}

/// A watcher's message to a member that is off goes to the managers, so what it tells reaches a reader.
///
/// Break: refuse it as `co msg send` does, and the duty fails at every pass.
#[test]
fn a_watcher_s_message_to_a_member_that_is_off_goes_to_the_managers() {
    let desk = Desk::new();
    let reach = Reach {
        directory: Arc::new(directory()),
    };
    let name = reach.directory.label(ME).to_owned();
    let sends = WatcherSends {
        settings: settings(StaffLimits {
            limits: vec![Limit {
                member: member_name(&name),
                never: Never::Anything,
                reason: "a test".into(),
            }],
            ..StaffLimits::default()
        }),
        ..desk.watcher(reach)
    };
    let id = sends
        .send(&name, "an alert fires", true, Wake::Now)
        .unwrap_or_else(|e| panic!("{e}"));
    let sent = desk.room.logged(id);
    assert_eq!(
        (sent.address.as_str(), sent.to),
        ("manager", vec![BOSS.to_owned()])
    );
}
