//! `msg.send` through its served route: who a message reaches, what it logs, what it refuses, and whose waiting
//! session it rings.

use std::{
    collections::BTreeSet,
    io::{
        BufRead,
        BufReader,
        Write,
    },
    os::unix::net::UnixStream,
    slice,
    sync::{
        Arc,
        Mutex,
        MutexGuard,
        mpsc::{
            self,
            Receiver,
            Sender,
        },
    },
    thread::{
        self,
        JoinHandle,
    },
    time::{
        Duration,
        Instant,
    },
};

use co_core::{
    At,
    Build,
    Clock,
    CompanyRoles,
    CompanySession,
    Config,
    Limit,
    Never,
    PullRequestRef,
    Refusal,
    StaffLimits,
    company::{
        OWNER,
        PANEL,
    },
    daemon::{
        Caller,
        Handler,
        Reply,
        Request,
        Route,
    },
};
use co_fixtures::{
    clock::Hands,
    member_name,
    settings::configured,
    staff::{
        NOON,
        rest,
    },
};
use co_messages::{
    answer::{
        Asking,
        Served,
    },
    doubles::OpenPrs,
    envelope::{
        AnsweredBy,
        Kind,
        MergeAsk,
        Outgoing,
        SendRoute,
        SentTo,
    },
    members::{
        Reach,
        Staff,
    },
    messages::{
        WatcherNotice,
        mailroom::{
            History,
            Mailroom,
        },
        record::{
            ByItself,
            Merge,
            MergeLine,
            MessageId,
            Record,
            Sent,
            Settling,
            Wake,
            What,
        },
        room::Room,
    },
    msg::wait::{
        Heard,
        Hearing,
    },
    send::{
        Secrets,
        Sending,
    },
    server::{
        Limits,
        Server,
    },
};
use co_store::{
    roster::{
        Directory,
        Former,
        Session,
    },
    settings::SettingsSet,
};
use jiff::{
    SignedDuration,
    Timestamp,
};
use serde_json::value::{
    RawValue,
    to_raw_value,
};
use tempfile::TempDir;

use crate::reads::Me;

const ME: &str = "local_me";
const DEV_A: &str = "local_dev-a";
const DEV_B: &str = "local_dev-b";
/// The text of a message that ends a quiet window at once.
const RUSHES: &str = "stop at once";
const REVIEWER: &str = "local_rev";
const PERFORMANCE: &str = "local_perf";
const HOLDER: &str = "local_holder";
const CALLER: Caller = Caller {
    pid: 4242,
    pid_version: 7,
};
/// Long enough that only a wait that never wakes reaches it.
const BOUND: Duration = Duration::from_secs(10);

/// The company: standing developers, a reviewer and a performance engineer, and a task's tester who stands on no
/// staff. Each leads a task too, so each is written to by name.
fn directory() -> Directory {
    let names = [
        (ME, "me"),
        (DEV_A, "dev-a"),
        (DEV_B, "dev-b"),
        (REVIEWER, "rev-1"),
        (PERFORMANCE, "perf-1"),
        (HOLDER, "tester-1"),
    ];
    let roles = [
        ("developer", vec![ME, DEV_A, DEV_B]),
        ("reviewer", vec![REVIEWER]),
        ("performance-engineer", vec![PERFORMANCE]),
        ("tester", vec![HOLDER]),
        (
            "team-lead",
            vec![ME, DEV_A, DEV_B, REVIEWER, PERFORMANCE, HOLDER],
        ),
    ];
    Directory {
        names: names
            .iter()
            .map(|(id, name)| (id.to_string(), name.to_string()))
            .collect(),
        roles: roles
            .into_iter()
            .map(|(role, members)| {
                (
                    role.to_owned(),
                    members.into_iter().map(str::to_owned).collect(),
                )
            })
            .collect(),
        aliases: Default::default(),
        former: Default::default(),
        staff: [
            (ME, "developer"),
            (DEV_A, "developer"),
            (DEV_B, "developer"),
            (REVIEWER, "reviewer"),
            (PERFORMANCE, "performance-engineer"),
        ]
        .map(|(member, role)| (member.to_owned(), role.to_owned()))
        .into(),
        ..Directory::default()
    }
}

/// The staff as the test sets it.
struct Fixed(Mutex<Reach>);

impl Staff for Fixed {
    fn reach(&self) -> Result<Reach, Refusal> {
        Ok(self.0.lock().unwrap_or_else(|e| panic!("{e}")).clone())
    }

    /// Every chat but one in another program changes its conversation.
    fn exchanged(&self, _: &SettingsSet) -> Result<BTreeSet<String>, Refusal> {
        let directory = self.reach()?.directory;
        let staff = directory.staff.keys();
        let exchanged = staff.filter(|member| !directory.launched.contains(*member));
        Ok(exchanged.cloned().collect())
    }
}

/// A text holding `ghp_` holds a credential.
struct Tokens;

impl Secrets for Tokens {
    fn secret(&self, text: &str) -> Option<String> {
        text.contains("ghp_").then(|| "ghp_…".to_owned())
    }
}

/// What keeps a parked wait from a message, as the test sets it: the owner's hold, and the members a stop or a wake
/// keeps, and each member's quiet window.
#[derive(Default)]
struct Keeps {
    held: bool,
    kept: BTreeSet<String>,
    asleep: BTreeSet<String>,
    quiet: Duration,
}

#[derive(Default)]
struct Ear(Mutex<Keeps>);

impl Ear {
    fn keeps(&self) -> MutexGuard<'_, Keeps> {
        self.0.lock().unwrap_or_else(|e| panic!("{e}"))
    }
}

impl Hearing for Ear {
    fn look(&self) -> Box<dyn Heard + '_> {
        Box::new(self)
    }
}

impl Heard for &Ear {
    fn heard(&self, _: &CompanySession, _: &Sent) -> bool {
        !self.keeps().held
    }

    fn quiet(&self, _: &CompanySession) -> Duration {
        self.keeps().quiet
    }

    fn rushes(&self, sent: &Sent) -> bool {
        sent.text == RUSHES
    }

    fn stopped(&self, _: &CompanySession) -> bool {
        panic!("a send asks whether the member is kept, not which keeps it")
    }

    fn in_wake(&self, _: &CompanySession) -> bool {
        panic!("a send asks whether the member is kept, not which keeps it")
    }

    fn asleep(&self, member: &CompanySession) -> bool {
        self.keeps().asleep.contains(member.as_str())
    }

    fn kept(&self, member: &CompanySession) -> bool {
        self.keeps().kept.contains(member.as_str())
    }
}

struct Desk {
    _folder: TempDir,
    room: Arc<Room>,
    staff: Arc<Fixed>,
    clock: Arc<Hands>,
    hearing: Arc<Ear>,
    served: Arc<Served<SendRoute, Sending>>,
}

impl Desk {
    fn new() -> Desk {
        Desk::limited(StaffLimits::default())
    }

    /// The desk of a company that has `roles` alone, each held by nobody yet.
    fn with_roles(roles: &[&str]) -> Desk {
        let company = CompanyRoles::of(roles.iter().map(|role| (*role, false)));
        let desk = Desk::of(StaffLimits::default(), company);
        let mut reach = desk.staff.0.lock().unwrap_or_else(|e| panic!("{e}"));
        let directory = Arc::make_mut(&mut reach.directory);
        directory.roles.clear();
        directory.staff.clear();
        drop(reach);
        desk
    }

    /// The desk whose members never take what `limits` lists.
    fn limited(limits: StaffLimits) -> Desk {
        Desk::of(limits, Build::compiled().roles().expect("the roles"))
    }

    fn of(limits: StaffLimits, roles: CompanyRoles) -> Desk {
        let folder = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let at: Timestamp = "2026-12-17T20:00:00Z"
            .parse()
            .unwrap_or_else(|e| panic!("{e}"));
        let history = History {
            tasks: "9a8b7c".into(),
            log: Vec::new(),
        };
        let mailroom =
            Mailroom::start(&folder.path().join("messages"), &history, at.into())
                .unwrap_or_else(|e| panic!("{e}"));
        let room = Arc::new(Room::of(mailroom));
        let staff = Arc::new(Fixed(Mutex::new(Reach {
            directory: Arc::new(directory()),
        })));
        let clock = Arc::new(Hands::at(at));
        let hearing = Arc::new(Ear::default());
        let config = Config::load(&Build::compiled()).expect("the settings");
        let sending = Sending {
            room: Arc::clone(&room),
            staff: staff.clone(),
            secrets: Arc::new(Tokens),
            settlements: Arc::new(OpenPrs),
            hearing: hearing.clone(),
            clock: clock.clone(),
            settings: configured(Config { roles, ..config }, limits),
        };
        Desk {
            _folder: folder,
            room,
            staff,
            clock,
            hearing,
            served: Arc::new(Served::of(sending, Arc::new(Me))),
        }
    }

    /// A wait of dev-a's, parked by the time this returns, that ends at its first unread message.
    fn parks(&self) -> JoinHandle<Option<MessageId>> {
        self.parks_for(|_| true)
    }

    /// A wait as [`Desk::parks`] makes one, which `last` and what came before it do not end.
    fn parks_past(&self, last: MessageId) -> JoinHandle<Option<MessageId>> {
        self.parks_for(move |id| id > last)
    }

    fn parks_for(
        &self,
        ends: impl Fn(MessageId) -> bool + Send + 'static,
    ) -> JoinHandle<Option<MessageId>> {
        let parked = Arc::clone(&self.room);
        let (waiting, looked) = mpsc::channel();
        let waiter = thread::spawn(move || {
            parked.wait_as(DEV_A, Instant::now() + BOUND, |mailroom| {
                let _ = waiting.send(());
                mailroom
                    .inbox(DEV_A)
                    .unread()
                    .map(|m| m.id)
                    .find(|id| ends(*id))
            })
        });
        looked.recv_timeout(BOUND).unwrap_or_else(|e| panic!("{e}"));
        waiter
    }

    fn send(
        &self,
        address: &str,
        text: &str,
        kind: Kind,
        no_deadline: bool,
    ) -> Result<SentTo, String> {
        let ask = Outgoing {
            address: address.to_owned(),
            text: text.to_owned(),
            kind,
            no_deadline,
            about: None,
        };
        self.send_as(&ask)
    }

    /// The answer to `msg.send` of `ask` as the wire carries it.
    fn send_as(&self, ask: &impl serde::Serialize) -> Result<SentTo, String> {
        let ask = to_raw_value(ask).unwrap_or_else(|e| panic!("{e}"));
        match self.served.handle(&CALLER, SendRoute::NAME, &ask) {
            Reply::Answer(sent) => {
                Ok(serde_json::from_str(sent.get()).unwrap_or_else(|e| panic!("{e}")))
            }
            Reply::Refused(reason) => Err(reason),
        }
    }

    fn ask(&self, address: &str, text: &str) -> Result<SentTo, String> {
        self.send(address, text, Kind::Ask(AnsweredBy::Words), false)
    }

    /// `key` holds `role` in an open task, under the name `key`, as a row written before members had ids does.
    fn holds(&self, key: &str, role: &str) {
        let mut reach = self.staff.0.lock().unwrap_or_else(|e| panic!("{e}"));
        let directory = Arc::make_mut(&mut reach.directory);
        directory.names.insert(key.to_owned(), key.to_owned());
        directory
            .roles
            .entry(role.to_owned())
            .or_default()
            .insert(key.to_owned());
    }

    fn later(&self, seconds: i64) {
        self.clock.pass(SignedDuration::from_secs(seconds));
    }

    /// `member`'s unread messages as logged.
    fn unread(&self, member: &str) -> Vec<Sent> {
        self.room
            .read(|mailroom| mailroom.inbox(member).unread().cloned().collect())
    }

    fn next_id(&self) -> MessageId {
        self.room.read(|mailroom| mailroom.next_id())
    }
}

/// Whom a send reached.
trait Reached {
    /// Its recipients' sessions.
    fn sessions(&self) -> Vec<String>;
}

impl Reached for SentTo {
    fn sessions(&self) -> Vec<String> {
        self.to.iter().map(|to| to.session.to_string()).collect()
    }
}

#[test]
fn a_message_to_a_name_is_logged_to_its_session_from_the_daemons_first_id() {
    let desk = Desk::new();
    let sent = desk
        .ask("dev-a", "review 616, please")
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(sent.id, MessageId::DAEMON);
    assert_eq!(sent.sessions(), [DEV_A]);
    assert_eq!(sent.to[0].name, member_name("dev-a"));
    let logged = desk.unread(DEV_A);
    assert_eq!(logged.len(), 1);
    assert_eq!(
        (logged[0].sender.as_str(), logged[0].name.as_str()),
        (ME, "me")
    );
    assert_eq!(
        (logged[0].address.as_str(), logged[0].text.as_str()),
        ("dev-a", "review 616, please")
    );
}

/// Break: send its asker to a research, which no conversation of that member is ever begun for.
#[test]
fn a_worker_in_another_program_is_asked_by_a_row_of_its_own() {
    let desk = Desk::new();
    let directory = |change: &dyn Fn(&mut Directory)| {
        let mut reach = desk.staff.0.lock().unwrap_or_else(|e| panic!("{e}"));
        change(Arc::make_mut(&mut reach.directory));
    };
    directory(&|directory| {
        directory.roles.remove("team-lead");
    });
    let writes = || {
        let outgoing = Outgoing::notice("dev-a", "Read this.".to_owned());
        desk.send_as(&outgoing).expect_err("a worker by name")
    };
    let refused = writes();
    assert!(refused.contains("developer/research/"), "{refused}");
    directory(&|directory| {
        directory.launched.insert(DEV_A.to_owned());
    });
    let refused = writes();
    assert!(
        refused.contains("`only dev-a`") && !refused.contains("research"),
        "{refused}"
    );
}

/// Citeid: a message citing ids answers those one of its recipients cannot open: one neither sent by nor to it, and
/// one never sent; one sent to the recipient opens. The message is logged either way. Break: answer no id.
#[test]
fn a_message_names_the_cited_ids_its_recipient_cannot_open() {
    let desk = Desk::new();
    let to_a = desk
        .ask("dev-a", "review 616")
        .unwrap_or_else(|e| panic!("{e}"));
    let never = "M-299999"
        .parse::<MessageId>()
        .unwrap_or_else(|e| panic!("{e}"));

    let text = format!("as {} says, and {never}.", to_a.id);
    let to_b = desk.ask("dev-b", &text).unwrap_or_else(|e| panic!("{e}"));
    let again = desk
        .ask("dev-a", &format!("see {}'s review", to_a.id))
        .unwrap_or_else(|e| panic!("{e}"));

    assert_eq!(to_b.unopened, [to_a.id, never]);
    assert_eq!(desk.unread(DEV_B).len(), 1);
    assert_eq!(again.unopened, Vec::<MessageId>::new());
}

/// Citeid: a cited message the sender cannot open counts as unopened though its recipient can, so the answer tells
/// the sender nothing of mail not its own. Break: check the recipients alone.
#[test]
fn a_cited_message_the_sender_cannot_open_counts_whoever_got_it() {
    let desk = Desk::new();
    let at: Timestamp = "2026-12-17T20:00:00Z"
        .parse()
        .unwrap_or_else(|e| panic!("{e}"));
    let notice = WatcherNotice {
        address: DEV_A.to_owned(),
        to: vec![DEV_A.to_owned()],
        text: "PR 7 merged.".to_owned(),
        at: at.into(),
        wake: Wake::Ride,
    };
    let id = desk.next_id();
    desk.room
        .append(
            |_| Ok::<_, String>((vec![Record::Sent(notice.sent(id))], ())),
            |_, ()| (),
        )
        .unwrap_or_else(|e| panic!("{e:?}"));

    let sent = desk
        .ask("dev-a", &format!("about {id}"))
        .unwrap_or_else(|e| panic!("{e}"));

    assert_eq!(sent.unopened, [id]);
}

#[test]
fn each_kind_logs_its_own_flags() {
    let desk = Desk::new();
    for (kind, notice, offer) in [
        (Kind::Ask(AnsweredBy::Words), false, false),
        (Kind::Notice, true, false),
        (Kind::Prompt, true, false),
        (Kind::Offer, false, true),
    ] {
        let text = format!("{kind:?}");
        desk.send("dev-a", &text, kind, false)
            .unwrap_or_else(|e| panic!("{e}"));
        let logged = desk.unread(DEV_A).into_iter().find(|m| m.text == text);
        let flags = logged.map(|m| (m.notice, m.offer, m.answer, m.reply, m.meeting));
        assert_eq!(flags, Some((notice, offer, false, None, None)), "{text}");
    }
}

#[test]
fn a_role_with_standing_members_reaches_one_free_member() {
    let desk = Desk::new();
    let first = desk
        .ask("dev-a", "busy now")
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(first.sessions(), [DEV_A]);
    let sent = desk
        .ask("developer", "who takes this?")
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(sent.sessions(), [DEV_B]);
}

#[test]
fn a_role_with_no_standing_member_reaches_every_holder() {
    let desk = Desk::new();
    let sent = desk
        .ask("tester", "run it")
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(sent.sessions(), [HOLDER]);
}

#[test]
fn a_recipient_with_no_session_id_is_refused_and_nothing_is_logged() {
    let desk = Desk::new();
    desk.holds("aud-1", "auditor");
    desk.holds("aud-1", "team-lead");
    let refused = desk.ask("auditor", "hello").err().unwrap_or_default();
    assert!(
        refused.starts_with("recipient aud-1 has no session id"),
        "{refused}"
    );
    assert_eq!(desk.next_id(), MessageId::DAEMON);
}

/// Break: count a standing developer whom one task made a performance engineer among them, and it gets the review.
#[test]
fn a_review_with_no_deadline_goes_to_a_free_performance_engineer_while_the_reviewer_is_busy()
 {
    let desk = Desk::new();
    desk.holds(DEV_A, "performance-engineer");
    desk.ask("rev-1", "busy").unwrap_or_else(|e| panic!("{e}"));
    let sent = desk
        .send("reviewer", "review", Kind::Ask(AnsweredBy::Words), true)
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(sent.sessions(), [PERFORMANCE]);
    let sent = desk
        .send(
            "reviewer",
            "review again",
            Kind::Ask(AnsweredBy::Words),
            false,
        )
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(sent.sessions(), [REVIEWER]);
}

#[test]
fn the_same_text_unanswered_within_the_resend_window_is_the_earlier_message() {
    let desk = Desk::new();
    let first = desk.ask("dev-a", "ping").unwrap_or_else(|e| panic!("{e}"));
    desk.later(60);
    let again = desk.ask("dev-a", "ping").unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(again.id, first.id);
    assert_eq!(desk.unread(DEV_A).len(), 1);
    desk.later(121);
    let later = desk.ask("dev-a", "ping").unwrap_or_else(|e| panic!("{e}"));
    assert_ne!(later.id, first.id);
}

/// Breaks: leave the row out of the log, or out of what its sender waits for; or take the same text with another row for
/// the earlier message, and the row that it names now is lost.
#[test]
fn an_ask_keeps_the_row_that_waits_for_its_answer() {
    let desk = Desk::new();
    let ask = |about: Option<&str>| {
        let outgoing = Outgoing {
            address: "dev-a".to_owned(),
            text: "Which bell?".to_owned(),
            kind: Kind::Ask(AnsweredBy::Words),
            no_deadline: false,
            about: about.map(|row| row.parse().expect("a row")),
        };
        desk.send_as(&outgoing).expect("it goes out").id
    };
    let (bare, menu) = (ask(None), ask(Some("T-0001/Menu")));
    assert_ne!(menu, bare);
    assert_eq!(ask(Some("T-0001/Menu")), menu);
    let sender = &desk.unread(DEV_A)[0].sender;
    let waits = desk.room.read(|mailroom| mailroom.awaits(sender));
    let waits: Vec<(MessageId, Option<String>)> = waits
        .into_iter()
        .map(|ask| (ask.id, ask.about.map(String::from)))
        .collect();
    let row = Some("T-0001/Menu".to_owned());
    assert_eq!(waits, [(bare, None), (menu, row)]);
}

#[test]
fn an_empty_text_a_credential_and_an_unknown_address_are_refused() {
    let desk = Desk::new();
    let refused = |address, text| desk.ask(address, text).err().unwrap_or_default();
    assert_eq!(refused("dev-a", " \n"), "the message is empty.");
    assert!(refused("dev-a", "token ghp_abc").contains("holds a credential (ghp_…)"));
    assert!(
        refused("nobody", "hi").starts_with("no member, session name or role \"nobody\"")
    );
    assert_eq!(desk.next_id(), MessageId::DAEMON);
}

/// A `msg.send` ask with a sender of its own.
#[derive(serde::Serialize)]
struct Posing {
    #[serde(flatten)]
    ask: Outgoing,
    from: &'static str,
}

#[test]
fn a_send_naming_another_sender_is_refused_and_logs_nothing() {
    let desk = Desk::new();
    let ask = Posing {
        ask: Outgoing {
            address: "dev-a".into(),
            text: format!("From {OWNER}."),
            kind: Kind::Ask(AnsweredBy::Words),
            no_deadline: false,
            about: None,
        },
        from: &PANEL,
    };
    let refused = desk.send_as(&ask).err().unwrap_or_default();
    assert!(refused.contains("unknown field `from`"), "{refused}");
    assert_eq!(desk.next_id(), MessageId::DAEMON);
}

/// Break: log it with no wake, as any notice, and it rides; log it as no notice, and it waits in the queue for an
/// answer.
#[test]
fn a_prompt_wakes_its_recipient_and_asks_no_answer() {
    let desk = Desk::new();
    for (kind, prompts) in [(Kind::Notice, false), (Kind::Prompt, true)] {
        let text = format!("{kind:?}");
        desk.send("dev-a", &text, kind, false)
            .unwrap_or_else(|e| panic!("{e}"));
        let logged = desk.unread(DEV_A).into_iter().find(|m| m.text == text);
        let wakes = logged.map(|m| (m.prompts(), m.asks_answer()));
        assert_eq!(wakes, Some((prompts, false)), "{text}");
    }
}

#[test]
fn a_message_that_prompts_rings_only_a_session_whose_wait_is_parked() {
    let desk = Desk::new();
    let waiter = desk.parks();
    let sent = desk.ask("dev-a", "wake").unwrap_or_else(|e| panic!("{e}"));
    assert!(sent.to[0].rang);
    assert_eq!(
        waiter
            .join()
            .unwrap_or_else(|_| panic!("the waiter panicked")),
        Some(sent.id)
    );
    let notice = desk
        .send("dev-b", "fyi", Kind::Notice, false)
        .unwrap_or_else(|e| panic!("{e}"));
    let unparked = desk
        .ask("dev-b", "nobody waits")
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(!notice.to[0].rang && !unparked.to[0].rang);
}

/// Break: count every parked wait as rung; the held message says it rang dev-a.
#[test]
fn a_message_the_owners_hold_keeps_back_rings_no_one() {
    let desk = Desk::new();
    let waiter = desk.parks();
    desk.hearing.keeps().held = true;
    let sent = desk.ask("dev-a", "wake").unwrap_or_else(|e| panic!("{e}"));
    assert!(!sent.to[0].rang);
    assert_eq!(
        waiter
            .join()
            .unwrap_or_else(|_| panic!("the waiter panicked")),
        Some(sent.id),
        "its wait was parked"
    );
}

/// Breaks: count a message still in the quiet window as rung; or time the window from each message, and the second one
/// moves the first one's wake.
#[test]
fn a_message_in_its_recipients_quiet_window_says_when_it_wakes_instead_of_ringing() {
    let desk = Desk::new();
    let waiter = desk.parks();
    let quiet = Duration::from_secs(300);
    desk.hearing.keeps().quiet = quiet;
    let opens = At::from(desk.clock.now()) + quiet;
    let sent = desk.ask("dev-a", "wake").unwrap_or_else(|e| panic!("{e}"));
    assert_eq!((sent.to[0].rang, sent.to[0].due), (false, Some(opens)));
    waiter
        .join()
        .unwrap_or_else(|_| panic!("the waiter panicked"));

    let waiter = desk.parks_past(sent.id);
    desk.later(20);
    let next = desk
        .ask("dev-a", "and this")
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!((next.to[0].rang, next.to[0].due), (false, Some(opens)));
    waiter
        .join()
        .unwrap_or_else(|_| panic!("the waiter panicked"));

    let waiter = desk.parks_past(next.id);
    let rushed = desk.ask("dev-a", RUSHES).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!((rushed.to[0].rang, rushed.to[0].due), (true, None));
    waiter
        .join()
        .unwrap_or_else(|_| panic!("the waiter panicked"));
}

/// Break: ask only whether the message is heard; a stopped member counts as rung.
#[test]
fn a_member_a_stop_or_a_wake_keeps_from_its_mail_is_not_rung() {
    let desk = Desk::new();
    let waiter = desk.parks();
    desk.hearing.keeps().kept.insert(DEV_A.to_owned());
    let sent = desk.ask("dev-a", "wake").unwrap_or_else(|e| panic!("{e}"));
    assert!(!sent.to[0].rang);
    assert_eq!(
        waiter
            .join()
            .unwrap_or_else(|_| panic!("the waiter panicked")),
        Some(sent.id),
        "its wait was parked"
    );
}

/// Answers `test.hold` once released: it says when it has started, then holds its connection's thread until the
/// test releases it.
struct Holder {
    started: Mutex<Sender<()>>,
    released: Mutex<Receiver<()>>,
}

impl Holder {
    const ROUTE: &str = "test.hold";

    /// The holder, the receiver its start is told on, and the sender that releases it.
    fn of() -> (Holder, Receiver<()>, Sender<()>) {
        let (start, started) = mpsc::channel();
        let (release, released) = mpsc::channel();
        let holder = Holder {
            started: Mutex::new(start),
            released: Mutex::new(released),
        };
        (holder, started, release)
    }
}

impl Handler for Holder {
    fn routes(&self) -> &'static [&'static str] {
        &[Holder::ROUTE]
    }

    fn handle(&self, _: &Caller, _: &str, ask: &RawValue) -> Reply<Box<RawValue>> {
        let started = self
            .started
            .lock()
            .unwrap_or_else(|e| panic!("{e}"))
            .send(());
        started.unwrap_or_else(|e| panic!("{e}"));
        let released = self
            .released
            .lock()
            .unwrap_or_else(|e| panic!("{e}"))
            .recv_timeout(BOUND);
        match released {
            Ok(()) => Reply::Answer(ask.to_owned()),
            Err(e) => Reply::Refused(format!("never released: {e}")),
        }
    }
}

/// A server clients connect to.
trait Connect {
    /// A connection the server answers on its own thread, as the daemon does.
    fn connect(&self) -> (BufReader<UnixStream>, UnixStream);
}

impl Connect for Arc<Server> {
    fn connect(&self) -> (BufReader<UnixStream>, UnixStream) {
        let (client, end) = UnixStream::pair().unwrap_or_else(|e| panic!("{e}"));
        client
            .set_read_timeout(Some(BOUND))
            .unwrap_or_else(|e| panic!("{e}"));
        let server = Arc::clone(self);
        thread::spawn(move || server.answer(end, &CALLER));
        (
            BufReader::new(client.try_clone().unwrap_or_else(|e| panic!("{e}"))),
            client,
        )
    }
}

fn line<Q: serde::Serialize>(route: &str, ask: Q) -> Vec<u8> {
    let request = Request {
        route: route.to_owned(),
        ask,
    };
    let mut line = serde_json::to_vec(&request).unwrap_or_else(|e| panic!("{e}"));
    line.push(b'\n');
    line
}

#[test]
fn a_send_answers_while_another_connections_handler_is_held() {
    let desk = Desk::new();
    let send: Arc<dyn Handler> = desk.served;
    let (holder, started, release) = Holder::of();
    let server = Arc::new(
        Server::of([send, Arc::new(holder) as Arc<dyn Handler>], Limits::DAEMON)
            .unwrap_or_else(|e| panic!("{e}")),
    );
    let (mut slept, mut sleeping) = server.connect();
    sleeping
        .write_all(&line(Holder::ROUTE, "held"))
        .unwrap_or_else(|e| panic!("{e}"));
    started
        .recv_timeout(BOUND)
        .unwrap_or_else(|e| panic!("{e}"));
    let (mut answered, mut sending) = server.connect();
    let outgoing = Outgoing {
        address: "dev-a".to_owned(),
        text: "while it sleeps".to_owned(),
        kind: Kind::Ask(AnsweredBy::Words),
        no_deadline: false,
        about: None,
    };
    sending
        .write_all(&line(SendRoute::NAME, outgoing))
        .unwrap_or_else(|e| panic!("{e}"));
    let mut reply = String::new();
    answered
        .read_line(&mut reply)
        .unwrap_or_else(|e| panic!("{e}"));
    let sent: Reply<SentTo> =
        serde_json::from_str(&reply).unwrap_or_else(|e| panic!("{e}: {reply:?}"));
    assert!(
        matches!(sent, Reply::Answer(SentTo { id, .. }) if id == MessageId::DAEMON),
        "{reply}"
    );
    release.send(()).unwrap_or_else(|e| panic!("{e}"));
    let mut held = String::new();
    slept.read_line(&mut held).unwrap_or_else(|e| panic!("{e}"));
    assert!(held.contains("held"), "{held}");
}

#[test]
fn a_claude_session_that_joined_as_a_member_asks_as_that_member_from_its_own_session() {
    let mut directory = directory();
    directory
        .aliases
        .insert("claude-joined".to_owned(), ME.to_owned());
    let reach = Reach {
        directory: Arc::new(directory),
    };
    let joined = Session {
        id: "local_joined".to_owned(),
        claude: Some("claude-joined".to_owned()),
    };
    let asking = reach.asking(&joined).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        asking,
        Asking {
            name: member_name("me"),
            member: ME.parse().unwrap_or_else(|e| panic!("{e}")),
            session: "local_joined".parse().unwrap_or_else(|e| panic!("{e}")),
        }
    );
    let stranger = Session {
        id: "local_stranger".to_owned(),
        claude: None,
    };
    let refused = reach
        .asking(&stranger)
        .map(|_| ())
        .map_err(|e| e.to_string());
    assert_eq!(
        refused,
        Err(
            "session local_stranger is no member of any task, so it has no inbox."
                .to_owned()
        )
    );
}

/// Break: refuse a session that left the staff as any stranger, and it learns of no successor.
#[test]
fn a_session_that_left_the_staff_asks_as_no_member_and_is_told_who_has_its_name() {
    let mut directory = directory();
    directory.former.insert(
        "local_old".to_owned(),
        Former {
            name: "me".to_owned(),
            heir: Some(ME.to_owned()),
        },
    );
    let reach = Reach {
        directory: Arc::new(directory),
    };
    let old = Session {
        id: "local_old".to_owned(),
        claude: None,
    };
    let refused = reach.asking(&old).map(|_| ()).map_err(|e| e.to_string());
    assert_eq!(
        refused,
        Err(format!(
            "session local_old left the staff: me is session {ME} now. Take no company work here."
        ))
    );
}

/// A merge line logs the pull request, the head it names and the main commit that head was tested on, waits on that
/// pull request, and its merge answers it. Break: leave the `MergeLine` record out of the send, and nothing waits on
/// the pull request; leave its `tested_on`, its `unnamed`, its `by_itself` or its `what`
/// out, and the log loses the main the checks ran on, the run nobody named, its author's word or what it is good for.
#[test]
fn a_merge_line_waits_on_its_pull_request_until_its_merge_answers_it() {
    let desk = Desk::new();
    let pr: PullRequestRef = "https://github.com/o/r/pull/7"
        .parse()
        .unwrap_or_else(|e| panic!("{e}"));
    let by_itself = ByItself {
        after: vec![
            "https://github.com/o/r/pull/6"
                .parse()
                .expect("a pull request"),
        ],
    };
    let merge = Outgoing {
        address: "dev-a".to_owned(),
        text: "merge https://github.com/o/r/pull/7 at abc\n- **What:** parcels arrive on Sundays. Reviewed.".to_owned(),
        kind: Kind::Ask(AnsweredBy::Merge(MergeAsk {
            pr: pr.clone(),
            sha: "abc".to_owned(),
            tested_on: "fed".to_owned(),
            unnamed: Some(vec!["cargo test".to_owned()]),
            by_itself: Some(by_itself.clone()),
        })),
        no_deadline: false,
        about: None,
    };
    let sent = desk.send_as(&merge).unwrap_or_else(|e| panic!("{e}"));
    let line = || {
        desk.room
            .read(|mailroom| mailroom.merge_line(sent.id).cloned())
    };
    let lines: Vec<MergeLine> = desk
        .room
        .read(|mailroom| mailroom.merge_lines(&pr).cloned().collect());
    let logged = MergeLine {
        id: sent.id,
        by: ME.to_owned(),
        pr: pr.clone(),
        sha: "abc".to_owned(),
        tested_on: Some("fed".to_owned()),
        unnamed: Some(vec!["cargo test".to_owned()]),
        by_itself: Some(by_itself),
        what: What::said("What: parcels arrive on Sundays."),
    };
    assert_eq!(lines, slice::from_ref(&logged));
    assert_eq!(line(), Some(logged));
    assert!(desk.room.read(|mailroom| mailroom.waits_on(&pr)));
    assert_eq!(
        desk.room.read(|mailroom| mailroom.waited()),
        vec![pr.clone()]
    );

    let at = desk.clock.now().into();
    let merged = Merge {
        head: "abc".to_owned(),
        commit: "def".to_owned(),
    };
    assert!(
        desk.room
            .settle(&pr, at, Settling::Merged(Some(merged)))
            .unwrap_or_else(|e| panic!("{e}"))
    );
    assert!(!desk.room.read(|mailroom| mailroom.waits_on(&pr)));
    assert!(desk.room.read(|mailroom| mailroom.answered(sent.id)));
    assert_eq!(line(), None, "its pull request merged");
}

/// Breaks: take the whole line, and the owner reads the author's notes too; end it where its author broke the line; take
/// a line that only holds the word; take one with a link, which the owner reads below it; or take one that the owner's
/// list refuses, and nobody hears of it.
#[test]
fn a_merge_line_says_what_the_merge_is_good_for_in_its_first_sentence() {
    let says = |text: &str| What::said(text).map(|what| what.to_string());
    for text in [
        "What: parcels arrive on Sundays. Two reviews.",
        "Reviewed.\n- **What:** parcels arrive on Sundays.\n- What: later",
        "**What: parcels arrive on Sundays.**",
        "What: parcels arrive\non Sundays. Two\nreviews.",
        "What: parcels arrive on Sundays.\n\nTwo reviews: https://a.test/9",
    ] {
        assert_eq!(
            says(text).as_deref(),
            Some("parcels arrive on Sundays."),
            "{text}"
        );
    }
    for rest in ["", "\n\nReviewed", "\n- Reviewed", "\n* Reviewed"] {
        let text = format!("What: version 0.2.0 is out{rest}");
        assert_eq!(
            says(&text).as_deref(),
            Some("version 0.2.0 is out"),
            "{text}"
        );
    }
    let linked = "What: https://a.test/9 brings parcels on Sundays.";
    let endless = format!("What: parcels arrive{}", " on Sundays".repeat(40));
    let tabbed = "What: parcels\tarrive on Sundays.";
    for text in [
        "Reviewed.",
        "What:",
        "Reviewed. What: parcels arrive.",
        linked,
        &endless,
        tabbed,
    ] {
        assert_eq!(says(text), None, "{text}");
    }
}

/// `name` never takes `never`.
fn limit(name: &str, never: Never) -> Limit {
    Limit {
        member: member_name(name),
        never,
        reason: "a test".to_owned(),
    }
}

/// Who `sent` went to, and whom it passed over.
fn dispatched(sent: Result<SentTo, String>) -> (Vec<String>, Vec<String>) {
    let sent = sent.unwrap_or_else(|e| panic!("{e}"));
    (
        sent.to.into_iter().map(|to| to.name.to_string()).collect(),
        sent.passed_over.iter().map(ToString::to_string).collect(),
    )
}

/// A review ask to a role goes to a member that takes reviews, however much more that one has to read, and names the
/// one it passed over; an ask that links no pull request still reaches the limited member, and so does a review sent
/// to it by name.
///
/// Break: choose from every standing member of the role, and the limited one, the first with nothing to read, gets the
/// review.
#[test]
fn a_review_ask_passes_over_a_member_that_takes_no_reviews() {
    let review = "please review https://github.com/o/r/pull/7";
    let desk = Desk::limited(StaffLimits {
        limits: vec![limit("dev-a", Never::Reviews), limit("me", Never::Anything)],
        ..StaffLimits::default()
    });
    desk.ask("dev-b", "first, this one")
        .unwrap_or_else(|e| panic!("{e}"));
    let over = vec!["dev-a takes no reviews (a test)".to_owned()];
    assert_eq!(
        dispatched(desk.send("developer", review, Kind::Ask(AnsweredBy::Words), false)),
        (vec!["dev-b".to_owned()], over)
    );
    assert_eq!(
        dispatched(desk.ask("developer", "please write the parser")),
        (vec!["dev-a".to_owned()], Vec::new())
    );
    assert_eq!(
        dispatched(desk.ask("dev-a", review)),
        (vec!["dev-a".to_owned()], Vec::new())
    );
}

/// Breaks: choose who was put to rest for its role's ask; keep an ask by name from it; or take an ask to a role that rests
/// whole, which nobody reads.
#[test]
fn an_ask_to_a_role_passes_over_who_was_put_to_rest() {
    let desk = Desk::limited(StaffLimits {
        limits: vec![limit("me", Never::Anything)],
        ..StaffLimits::default()
    });
    let rests = |members: &[&str]| {
        let mut reach = desk.staff.0.lock().unwrap_or_else(|e| panic!("{e}"));
        Arc::make_mut(&mut reach.directory).rests = members
            .iter()
            .map(|member| (member.to_string(), rest(member, NOON)))
            .collect();
    };
    desk.ask("dev-b", "first, this one")
        .unwrap_or_else(|e| panic!("{e}"));
    rests(&[DEV_A]);
    let names = |name: &str| vec![name.to_owned()];
    assert_eq!(
        dispatched(desk.ask("developer", "please write the parser")),
        (
            names("dev-b"),
            vec![format!("dev-a is at rest since {NOON} (a test)")]
        )
    );
    assert_eq!(
        dispatched(desk.ask("dev-a", "are you there?")),
        (names("dev-a"), Vec::new())
    );
    rests(&[DEV_A, DEV_B]);
    let refused = desk
        .ask("developer", "please write the lexer")
        .expect_err("nobody takes it");
    assert!(
        refused.contains("dev-b is at rest since 2026-12-17"),
        "{refused}"
    );
}

/// Breaks: say nothing of the sleep to the sender; or say it of a member at rest that is still awake.
#[test]
fn a_sender_hears_that_the_member_sleeps_and_not_that_one_is_awake() {
    let desk = Desk::new();
    let rest = (DEV_A.to_owned(), rest(DEV_A, NOON));
    let mut reach = desk.staff.0.lock().unwrap_or_else(|e| panic!("{e}"));
    Arc::make_mut(&mut reach.directory).rests = [rest].into();
    drop(reach);
    let deaf = || {
        let sent = desk.ask("dev-a", "are you there?");
        let sent = sent.unwrap_or_else(|e| panic!("{e}"));
        sent.to.into_iter().find_map(|to| to.deaf)
    };
    assert_eq!(deaf(), None);
    desk.hearing.keeps().asleep = [DEV_A.to_owned()].into();
    let told = format!(
        "asleep: it is at rest since {NOON} (a test), and reads this once `co staff rest dev-a --end` ends that"
    );
    assert_eq!(deaf(), Some(told));
}

/// Breaks: choose the author of the change that an ask to its role links, the first with nothing to read; refuse the ask
/// where nobody else of the role is there; or keep a notice or an ask by name from its author.
#[test]
fn an_ask_on_a_change_passes_over_who_wrote_it_while_another_can_answer() {
    let link = "https://github.com/o/r/pull/7";
    let ask = format!("does {link} hold?");
    let written = |limits: Vec<Limit>| {
        let desk = Desk::limited(StaffLimits {
            limits,
            ..StaffLimits::default()
        });
        let mut reach = desk.staff.0.lock().unwrap_or_else(|e| panic!("{e}"));
        let directory = Arc::make_mut(&mut reach.directory);
        let author = directory
            .names
            .iter()
            .find_map(|(session, name)| (name == "dev-a").then(|| session.clone()))
            .expect("dev-a is a member");
        let pr = link.parse().expect("a pull request");
        directory.authors.insert(pr, author);
        drop(reach);
        desk
    };
    let off = || limit("me", Never::Anything);
    let desk = written(vec![off()]);
    desk.ask("dev-b", "first, this one")
        .unwrap_or_else(|e| panic!("{e}"));
    let names = |name: &str| vec![name.to_owned()];
    assert_eq!(
        dispatched(desk.ask("developer", &ask)),
        (names("dev-b"), vec![format!("dev-a wrote {link}")])
    );
    assert_eq!(
        dispatched(desk.ask("developer", "does https://github.com/o/r/pull/8 hold?")),
        (names("dev-a"), Vec::new()),
        "another change"
    );
    assert_eq!(
        dispatched(desk.ask("dev-a", &ask)),
        (names("dev-a"), Vec::new())
    );

    let desk = written(vec![off()]);
    desk.ask("dev-b", "first, this one")
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        dispatched(desk.send("developer", &ask, Kind::Notice, false)),
        (names("dev-a"), Vec::new()),
        "a notice"
    );
    let alone = written(vec![off(), limit("dev-b", Never::Anything)]);
    assert_eq!(
        dispatched(alone.ask("developer", &ask)).0,
        ["dev-a"],
        "nobody else is there"
    );
}

/// A message naming a repository a member never works on passes it over, in a link or in words; one naming a
/// repository whose name only begins the same reaches it. With every member of the role kept, the send is refused with
/// each limit.
///
/// Break: match the repository's name anywhere, and the ask on `o/deployment-notes` passes the member over.
#[test]
fn a_message_on_a_fenced_repository_passes_over_its_member() {
    let fenced = || {
        Never::Repos(vec![
            "o/deployment".parse().unwrap_or_else(|e| panic!("{e}")),
        ])
    };
    let desk = Desk::limited(StaffLimits {
        limits: vec![limit("dev-a", fenced()), limit("me", Never::Anything)],
        ..StaffLimits::default()
    });
    desk.ask("dev-b", "first, this one")
        .unwrap_or_else(|e| panic!("{e}"));
    for text in [
        "look at https://github.com/O/Deployment/pull/7",
        "clone o/deployment.git",
        "the state of o/deployment.",
    ] {
        let (to, over) = dispatched(desk.ask("developer", text));
        assert_eq!(to, ["dev-b"], "{text}");
        assert_eq!(
            over,
            ["dev-a takes nothing on o/deployment (a test)"],
            "{text}"
        );
    }
    assert_eq!(
        dispatched(desk.ask("developer", "look at o/deployment-notes")),
        (vec!["dev-a".to_owned()], Vec::new())
    );
    let none = Desk::limited(StaffLimits {
        limits: vec![limit("rev-1", fenced())],
        ..StaffLimits::default()
    });
    assert_eq!(
        none.ask("reviewer", "look at o/deployment").map(|_| ()),
        Err(
            "no standing reviewer takes this: rev-1 takes nothing on o/deployment (a test); send it to the manager."
                .to_owned()
        )
    );
}

/// A message to a member that is off is refused with the reason and logs nothing; one to its role goes to another
/// member, and one to a role with no other member is refused.
///
/// Break: refuse no send by name, and the message waits unread in the log of a member that never reads.
#[test]
fn a_message_to_a_member_that_is_off_is_refused_with_the_reason() {
    let desk = Desk::limited(StaffLimits {
        limits: ["dev-a", "rev-1", "me"]
            .map(|name| limit(name, Never::Anything))
            .into(),
        ..StaffLimits::default()
    });
    let before = desk.room.read(Mailroom::next_id);
    for (address, name) in [("dev-a", "dev-a"), ("reviewer", "rev-1")] {
        assert_eq!(
            desk.ask(address, "please look").map(|_| ()),
            Err(format!("{name} is off (a test): no message goes to it."))
        );
    }
    assert_eq!(
        desk.room.read(Mailroom::next_id),
        before,
        "nothing is logged"
    );
    let (to, _) = dispatched(desk.ask("developer", "please look"));
    assert_eq!(to, ["dev-b"]);
}

/// A message to a role the company lacks goes to its manager and says so; one to a role it has and nobody fills today is
/// refused. Breaks: ask the roles before the names, and a member named as a role never hears; answer the manager
/// for any role nobody fills.
#[test]
fn a_message_to_a_role_the_company_lacks_goes_to_its_manager() {
    let asked = |desk: &Desk| desk.ask("release-operator", "is the release ready?");
    let desk = Desk::with_roles(&["manager", "developer"]);
    desk.holds("local_boss", "manager");
    let sent = asked(&desk).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        (sent.sessions(), sent.id),
        (vec!["local_boss".to_owned()], MessageId::DAEMON)
    );
    desk.holds("local_rel", "release-operator");
    desk.holds("local_rel", "team-lead");
    let sent = asked(&desk).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(sent.sessions(), ["local_rel"]);

    let desk = Desk::new();
    desk.holds("local_boss", "manager");
    let refused = asked(&desk).map(|sent| sent.sessions());
    assert!(refused.is_err(), "{refused:?}");
}

/// A message to a reviewer the company lacks goes to the manager where no developer but its sender reviews instead, and else
/// names the place of a question to a developer. Breaks: let the manager have a missing reviewer's duties; keep the sender
/// among the developers; or let the missing role be a way to a developer by name.
#[test]
fn a_message_to_a_missing_reviewer_reaches_no_developer_by_name() {
    for (roles, developers, hears) in [
        (&["manager", "developer"][..], &["local_dev"][..], None),
        (&["manager", "developer"][..], &[ME, "local_dev"][..], None),
        (&["manager", "developer"][..], &[ME][..], Some("local_boss")),
        (&["manager"][..], &[][..], Some("local_boss")),
    ] {
        let desk = Desk::with_roles(roles);
        desk.holds("local_boss", "manager");
        for developer in developers {
            desk.holds(developer, "developer");
            let mut reach = desk.staff.0.lock().unwrap_or_else(|e| panic!("{e}"));
            let staff = &mut Arc::make_mut(&mut reach.directory).staff;
            staff.insert((*developer).to_owned(), "developer".to_owned());
        }
        let sent = desk.ask("reviewer", "who reads this pull request?");
        match hears {
            Some(hears) => {
                let sent = sent.unwrap_or_else(|e| panic!("{e}"));
                assert_eq!(sent.sessions(), [hears], "{roles:?} {developers:?}");
            }
            None => {
                let refused = sent.map(|sent| sent.sessions());
                let refused = refused.expect_err("a developer by name");
                assert!(refused.contains("developer/research/"), "{refused}");
            }
        }
    }
}
