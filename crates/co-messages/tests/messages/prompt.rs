//! `msg.prompt` through its served route: what a mod delivers, and the record it leaves for the calling
//! session in the daemon's memory and state file, a daemon restart included. `msg.post`: what a hook adds to a working
//! session's tool result, once per session, and that the mod leaves it to that turn. A delivery the conversation's
//! transcript holds is read, with no command; one the model answered without goes again.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fs,
    os::unix::fs::PermissionsExt,
    path::{
        Path,
        PathBuf,
    },
    sync::{
        Arc,
        Barrier,
        atomic::{
            AtomicU32,
            AtomicUsize,
            Ordering,
        },
        mpsc,
    },
    thread,
    time::Duration,
};

use co_core::{
    At,
    CompanySession,
    HookRoom,
    MemberName,
    Refusal,
    RunRef,
    SettingsStamp,
    daemon::{
        Caller,
        Handler,
        Reply,
        Route,
    },
};
use co_fixtures::{
    clock::StoppedAt,
    member_name,
};
use co_messages::{
    answer::{
        Answer,
        Asking,
        Identify,
        Served,
    },
    envelope::{
        Delivery,
        EndedRoute,
        MessageId,
        PostAsk,
        PostRoute,
        Posted,
        PromptRoute,
        ReadRoute,
        WaitAsk,
    },
    files::Files,
    members::Reach,
    messages::{
        mailroom::{
            History,
            Mailroom,
            Runners,
        },
        record::{
            Record,
            Sent,
            Switch,
        },
        room::Room,
    },
    msg::{
        decisions::{
            Decisions,
            LogEnd,
        },
        delivered::{
            Delivered,
            Deliveries,
            Underway,
        },
        prompt::{
            DELIVERED,
            Prompting,
            Starts,
            WAKE_HOLD,
        },
        reads::Reading,
        shown::{
            Behind,
            TooLongFor,
        },
        stamps::Stamps,
        wait::{
            GRACE,
            Heard,
            Hearing,
            LOOK,
            Wait,
        },
    },
    queue::{
        Item,
        OpenRoute,
    },
};
use co_session::{
    Added as FromCo,
    session::SessionId,
};
use co_store::roster::Directory;
use jiff::{
    SignedDuration,
    Timestamp,
};
use serde::Serialize;
use serde_json::value::{
    RawValue,
    to_raw_value,
};
use tempfile::TempDir;

use crate::{
    messages::numbered as id,
    resolve::{
        Fixed,
        OwesNone,
    },
};

const DEV: &str = "local_dev";
const LEAD: &str = "local_lead";
const MANAGER: &str = "local_mgr";
/// The desktop session that joined as the developer: it asks, and the record is its own.
const JOINED: &str = "local_7d0c1f9e-5b2a-4c3d-8e4f-a1b2c3d4e5f6";
/// A second session that joined as the developer, with a record of its own.
const SECOND: &str = "local_2b6e8d1a-9c4f-4e7b-a3d5-f6e7d8c9b0a1";
const CALLER: Caller = Caller {
    pid: 4242,
    pid_version: 7,
};

/// The Claude conversation the developer's session runs.
const CONVERSATION: &str = "0b7a4c52-6f0e-4d5e-9a51-2f1c3d4e5f60";

fn conversation() -> SessionId {
    CONVERSATION.parse().unwrap_or_else(|e| panic!("{e}"))
}

/// The developer's quiet window in these tests.
const QUIET: Duration = Duration::from_secs(300);

/// The moment every answer is asked at.
fn now() -> Timestamp {
    "2026-12-18T08:00:00Z"
        .parse()
        .unwrap_or_else(|e| panic!("{e}"))
}

/// Message `n` to the developer from `sender`, sent `ago` before [`now`].
fn sent(n: u32, sender: &str, ago: Duration, text: &str) -> Sent {
    let at = now() - SignedDuration::try_from(ago).unwrap_or_else(|e| panic!("{e}"));
    Sent {
        id: id(n),
        at: At::exact(at),
        sender: sender.to_owned(),
        name: String::new(),
        to: vec![DEV.to_owned()],
        address: "developer".to_owned(),
        text: text.to_owned(),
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

/// The developer, its lead and the manager, each standing.
fn directory() -> Directory {
    let names = [(DEV, "dev-1"), (LEAD, "lead-1"), (MANAGER, "manager")];
    Directory {
        names: names
            .iter()
            .map(|(id, name)| (id.to_string(), name.to_string()))
            .collect(),
        roles: [
            ("developer".to_owned(), [DEV.to_owned()].into()),
            ("manager".to_owned(), [MANAGER.to_owned()].into()),
        ]
        .into(),
        aliases: Default::default(),
        former: Default::default(),
        staff: [
            (DEV, "developer"),
            (LEAD, "team-lead"),
            (MANAGER, "manager"),
        ]
        .map(|(member, role)| (member.to_owned(), role.to_owned()))
        .into(),
        ..Directory::default()
    }
}

/// Hears of no run.
struct Untold;

impl Starts for Untold {
    fn started(&self, _: &MemberName, _: &BTreeSet<RunRef>) {}
}

/// Counts the looks for new decisions of the developer.
#[derive(Clone, Default)]
struct Looks(Arc<AtomicUsize>);

impl Decisions for Looks {
    fn tell(&self, member: &CompanySession) -> Result<Option<LogEnd>, Refusal> {
        assert_eq!(member.as_str(), DEV);
        self.0.fetch_add(1, Ordering::SeqCst);
        Ok(None)
    }

    fn in_force(
        &self,
        _: &CompanySession,
        _: HookRoom,
    ) -> Result<Option<String>, Refusal> {
        Err(Refusal::new("a post asks for the new ones alone"))
    }

    fn stopped(
        &self,
        _: &CompanySession,
        _: HookRoom,
    ) -> Result<Option<String>, Refusal> {
        Err(Refusal::new("a post asks for the new ones alone"))
    }
}

/// Every caller is the session it names, standing as the developer.
#[derive(Clone, Copy)]
struct As(&'static str);

impl Identify for As {
    fn asking(&self, _: &Caller) -> Result<Asking, Refusal> {
        Ok(Asking {
            name: member_name("dev-1"),
            member: DEV.parse().unwrap_or_else(|e| panic!("{e}")),
            session: self.0.parse().unwrap_or_else(|e| panic!("{e}")),
        })
    }
}

/// The developer's hearing: its quiet window, a stop and a wake as each test sets them, and while `held` only the
/// manager heard.
#[derive(Clone, Copy)]
struct Ear {
    held: bool,
    stopped: bool,
    waking: bool,
    asleep: bool,
}

impl Hearing for Ear {
    fn look(&self) -> Box<dyn Heard + '_> {
        Box::new(*self)
    }
}

impl Heard for Ear {
    fn heard(&self, _: &CompanySession, sent: &Sent) -> bool {
        !self.held || sent.sender == MANAGER
    }

    fn quiet(&self, member: &CompanySession) -> Duration {
        assert_eq!(member.as_str(), DEV, "the quiet window is the member's");
        QUIET
    }

    fn rushes(&self, sent: &Sent) -> bool {
        sent.rushes(&directory())
    }

    fn stopped(&self, member: &CompanySession) -> bool {
        assert_eq!(member.as_str(), DEV, "a stop is the member's");
        self.stopped
    }

    fn in_wake(&self, member: &CompanySession) -> bool {
        assert_eq!(member.as_str(), DEV, "a wake is the member's");
        self.waking
    }

    fn asleep(&self, member: &CompanySession) -> bool {
        assert_eq!(member.as_str(), DEV, "a rest is the member's");
        self.asleep
    }
}

/// The developer's hearing, stalled inside `heard` until the test lets it go, as the daemon's stalls while it reads
/// the task store.
struct Stalling {
    ear: Ear,
    /// Met once when `heard` is entered, and once more to let it go.
    gate: Arc<Barrier>,
}

impl Hearing for Stalling {
    fn look(&self) -> Box<dyn Heard + '_> {
        Box::new(self)
    }
}

impl Heard for &Stalling {
    fn heard(&self, member: &CompanySession, sent: &Sent) -> bool {
        self.gate.wait();
        self.gate.wait();
        self.ear.heard(member, sent)
    }

    fn quiet(&self, member: &CompanySession) -> Duration {
        self.ear.quiet(member)
    }

    fn rushes(&self, sent: &Sent) -> bool {
        self.ear.rushes(sent)
    }

    fn stopped(&self, member: &CompanySession) -> bool {
        self.ear.stopped(member)
    }

    fn in_wake(&self, member: &CompanySession) -> bool {
        self.ear.in_wake(member)
    }

    fn asleep(&self, member: &CompanySession) -> bool {
        self.ear.asleep(member)
    }
}

/// The developer's hearing, counting the looks it hands out: the daemon's reads the members once for each.
struct Counting {
    ear: Ear,
    looks: AtomicU32,
}

impl Hearing for Counting {
    fn look(&self) -> Box<dyn Heard + '_> {
        self.looks.fetch_add(1, Ordering::SeqCst);
        Box::new(self.ear)
    }
}

/// The hook's ask within `room`, from `conversation`.
fn post_ask(conversation: &str, room: HookRoom) -> PostAsk {
    PostAsk {
        conversation: Some(conversation.parse().unwrap_or_else(|e| panic!("{e}"))),
        room,
        runs: BTreeSet::new(),
        settings: None,
        long: TooLongFor::Now,
    }
}

/// A mailroom holding the developer's messages, its prompt and wait, and the daemon's delivered record in its state
/// folder.
struct Desk {
    folder: TempDir,
    room: Arc<Room>,
    deliveries: Arc<Deliveries>,
    stamps: Arc<Stamps>,
    ear: Ear,
    decisions: Looks,
}

impl Desk {
    fn new(messages: &[Sent]) -> Desk {
        let folder = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let log: String = messages
            .iter()
            .cloned()
            .map(|sent| {
                Record::Sent(sent).line().unwrap_or_else(|e| panic!("{e}")) + "\n"
            })
            .collect();
        let history = History {
            tasks: "9a8b7c".into(),
            log: log.into_bytes(),
        };
        let mailroom =
            Mailroom::start(&folder.path().join("messages"), &history, At::exact(now()))
                .unwrap_or_else(|e| panic!("{e}"));
        let deliveries = Arc::new(Desk::deliveries(&folder));
        let room = Room::of(mailroom);
        let staff = LogEnd {
            file: folder.path().join("staff/events.jsonl"),
            end: 0,
        };
        // Nobody works on an action.
        room.run(Runners::default(), Some(staff));
        Desk {
            room: Arc::new(room),
            deliveries,
            stamps: Arc::new(Stamps::of(folder.path().join("settings.json"))),
            ear: Ear {
                held: false,
                asleep: false,
                stopped: false,
                waking: false,
            },
            decisions: Looks::default(),
            folder,
        }
    }

    /// The record's file in the daemon's state folder, which a first save makes.
    fn file(folder: &TempDir) -> PathBuf {
        folder.path().join("state").join(Deliveries::FILE)
    }

    /// The record of the state folder, reading transcripts under the folder's `projects`.
    fn deliveries(folder: &TempDir) -> Deliveries {
        Deliveries::open(Desk::file(folder), folder.path().join("projects"))
    }

    fn with(self, ear: impl FnOnce(Ear) -> Ear) -> Desk {
        Desk {
            ear: ear(self.ear),
            ..self
        }
    }

    /// The same mailroom and state folder after a daemon restart: the record as its file holds it.
    fn restarted(self) -> Desk {
        Desk {
            deliveries: Arc::new(Desk::deliveries(&self.folder)),
            ..self
        }
    }

    /// The answers at `at`, each message heard as `hearing` hears it.
    fn prompting_heard(&self, at: Timestamp, hearing: Arc<dyn Hearing>) -> Prompting {
        Prompting {
            room: Arc::clone(&self.room),
            staff: Arc::new(Fixed(Reach {
                directory: Arc::new(directory()),
            })),
            hearing,
            deliveries: Arc::clone(&self.deliveries),
            decisions: Arc::new(self.decisions.clone()),
            starts: Arc::new(Untold),
            stamps: Arc::clone(&self.stamps),
            files: Files::beside(self.folder.path()),
            clock: Arc::new(StoppedAt(at)),
        }
    }

    /// What prompts the joined session at [`now`].
    fn prompt(&self) -> Delivery {
        self.prompt_at(now())
    }

    fn prompt_at(&self, at: Timestamp) -> Delivery {
        self.prompt_heard(at, Arc::new(self.ear))
    }

    /// What prompts the joined session at `at`, each message heard as `hearing` hears it.
    fn prompt_heard(&self, at: Timestamp, hearing: Arc<dyn Hearing>) -> Delivery {
        let served = Served::<PromptRoute, _>::of(
            self.prompting_heard(at, hearing),
            Arc::new(As(JOINED)),
        );
        match served.handle(&CALLER, PromptRoute::NAME, RawValue::NULL) {
            Reply::Answer(answer) => {
                serde_json::from_str(answer.get()).unwrap_or_else(|e| panic!("{e}"))
            }
            Reply::Refused(reason) => panic!("refused: {reason}"),
        }
    }

    /// The ids the hook posts to the joined session at [`now`].
    fn post(&self) -> Vec<MessageId> {
        self.post_as(As(JOINED), now())
    }

    /// The ids the hook posts to `session` at `at`, from the start of its text.
    fn post_as(&self, session: As, at: Timestamp) -> Vec<MessageId> {
        self.post_heard(session, at, Arc::new(self.ear))
    }

    /// The ids the hook posts to `session` at `at`, each message heard as `hearing` hears it.
    fn post_heard(
        &self,
        session: As,
        at: Timestamp,
        hearing: Arc<dyn Hearing>,
    ) -> Vec<MessageId> {
        self.posting(session, at, hearing, HookRoom::hook())
            .shown
            .ids()
            .collect()
    }

    /// What the hook posts to `session` at `at` within `room`, each message heard as `hearing` hears it.
    fn posting(
        &self,
        session: As,
        at: Timestamp,
        hearing: Arc<dyn Hearing>,
        room: HookRoom,
    ) -> Posted {
        self.posting_ask(session, at, hearing, post_ask(CONVERSATION, room))
    }

    /// What the hook posts to `session` at `at` for `ask`, each message heard as `hearing` hears it.
    fn posting_ask(
        &self,
        session: As,
        at: Timestamp,
        hearing: Arc<dyn Hearing>,
        ask: PostAsk,
    ) -> Posted {
        let served = Served::<PostRoute, _>::of(
            self.prompting_heard(at, hearing),
            Arc::new(session),
        );
        let ask = to_raw_value(&ask).unwrap_or_else(|e| panic!("{e}"));
        match served.handle(&CALLER, PostRoute::NAME, &ask) {
            Reply::Answer(answer) => {
                serde_json::from_str(answer.get()).unwrap_or_else(|e| panic!("{e}"))
            }
            Reply::Refused(reason) => panic!("refused: {reason}"),
        }
    }

    /// The same, with `long` for what no hook's text can hold.
    fn posted_with(&self, long: TooLongFor) -> Posted {
        let ask = PostAsk {
            long,
            ..post_ask(CONVERSATION, HookRoom::hook())
        };
        self.posting_ask(As(JOINED), now(), Arc::new(self.ear), ask)
    }

    /// The joined session's next post at [`now`], whole.
    fn posted_now(&self) -> Posted {
        self.posting(As(JOINED), now(), Arc::new(self.ear), HookRoom::hook())
    }

    /// What one poll of the joined session's wait, after its first, answers at `at`.
    fn waits(&self, at: Timestamp) -> Option<Vec<MessageId>> {
        let wait = Wait::new(
            Arc::clone(&self.room),
            Arc::new(self.ear),
            Arc::clone(&self.deliveries),
            Arc::new(StoppedAt(at)),
            LOOK,
        );
        let asking = As(JOINED).asking(&CALLER).unwrap_or_else(|e| panic!("{e}"));
        let ask = WaitAsk {
            poll: Duration::ZERO,
            first: false,
        };
        wait.answer(&asking, ask)
            .unwrap_or_else(|e| panic!("{e}"))
            .map(|arrived| arrived.ids)
    }

    /// The daemon's other answers about the developer's messages.
    fn reading(&self) -> Reading {
        Reading {
            room: Arc::clone(&self.room),
            staff: Arc::new(Fixed(Reach {
                directory: Arc::new(directory()),
            })),
            owing: Arc::new(OwesNone),
            deliveries: Arc::clone(&self.deliveries),
            files: Files::beside(self.folder.path()),
            clock: Arc::new(StoppedAt(now())),
        }
    }

    /// Marks `ids` read, as the session does once it acted on them.
    fn mark(&self, ids: &[MessageId]) {
        let asking = As(JOINED).asking(&CALLER).unwrap_or_else(|e| panic!("{e}"));
        Answer::<ReadRoute>::answer(&self.reading(), &asking, ids.to_vec())
            .unwrap_or_else(|e| panic!("{e}"));
    }

    /// The developer's open items, as the check before a forward command and the Stop hook read them.
    fn open(&self) -> Vec<Item> {
        let asking = As(JOINED).asking(&CALLER).unwrap_or_else(|e| panic!("{e}"));
        Answer::<OpenRoute>::answer(&self.reading(), &asking, ())
            .unwrap_or_else(|e| panic!("{e}"))
    }

    /// The developer's turn ends, as its Stop hook says; it counts as a plan that answers.
    fn end(&self) {
        let asking = As(JOINED).asking(&CALLER).unwrap_or_else(|e| panic!("{e}"));
        let served = self.room.served();
        Answer::<EndedRoute>::answer(&self.reading(), &asking, ())
            .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(self.room.served(), served + 1);
    }

    /// The conversation's transcript file.
    fn transcript(&self) -> PathBuf {
        let folder = self.folder.path().join("projects").join("-work");
        folder.join(format!("{CONVERSATION}.jsonl"))
    }

    /// The conversation's transcript, with `lines` added to what it holds.
    fn transcribe(&self, lines: &[Line]) {
        let path = self.transcript();
        fs::create_dir_all(path.parent().unwrap_or(&path))
            .unwrap_or_else(|e| panic!("{e}"));
        let mut text = fs::read_to_string(&path).unwrap_or_default();
        for line in lines {
            text.push_str(&serde_json::to_string(line).unwrap_or_else(|e| panic!("{e}")));
            text.push('\n');
        }
        fs::write(path, text).unwrap_or_else(|e| panic!("{e}"));
    }

    fn unread(&self) -> Vec<MessageId> {
        self.room
            .read(|mailroom| mailroom.inbox(DEV).unread().map(|sent| sent.id).collect())
    }

    /// The record's file.
    fn record(&self) -> PathBuf {
        Desk::file(&self.folder)
    }

    /// The ids the joined session's record names.
    fn recorded(&self) -> BTreeSet<MessageId> {
        self.recorded_as(JOINED)
    }

    /// The ids `session`'s record names.
    fn recorded_as(&self, session: &str) -> BTreeSet<MessageId> {
        self.underway(session).marks.into_keys().collect()
    }

    /// What `session`'s record holds.
    fn underway(&self, session: &str) -> Underway {
        self.deliveries
            .of(&session.parse().unwrap_or_else(|e| panic!("{e}")))
    }
}

/// A transcript's line, as Claude Code writes it.
#[derive(Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Line {
    User {
        message: Said,
    },
    #[serde(rename = "user")]
    Result {
        message: Said<[Block; 1]>,
    },
    #[serde(rename_all = "camelCase")]
    Assistant {
        message: Said,
        is_api_error_message: bool,
    },
    Attachment {
        attachment: Added,
    },
}

#[derive(Serialize)]
struct Said<C = String> {
    #[serde(skip_serializing_if = "Option::is_none")]
    id: Option<&'static str>,
    content: C,
}

/// The result of a command.
#[derive(Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Block {
    ToolResult {
        tool_use_id: &'static str,
        content: String,
    },
}

/// The text a hook added, one text to a list.
#[derive(Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Added {
    HookAdditionalContext { content: [String; 1] },
}

impl Line {
    /// A prompt, a tool result or a hook's feedback.
    fn user(text: &str) -> Line {
        Line::User {
            message: Said {
                id: None,
                content: text.to_owned(),
            },
        }
    }

    /// The `output` of a command.
    fn result(output: String) -> Line {
        Line::Result {
            message: Said {
                id: None,
                content: [Block::ToolResult {
                    tool_use_id: "toolu_1",
                    content: output,
                }],
            },
        }
    }

    /// A line of the model's message `id`.
    fn answer(id: &'static str) -> Line {
        Line::Assistant {
            message: Said {
                id: Some(id),
                content: "On it.".to_owned(),
            },
            is_api_error_message: false,
        }
    }

    /// What Claude Code writes once the API refused a request.
    fn refused() -> Line {
        Line::Assistant {
            message: Said {
                id: Some("e-1"),
                content: "You've hit your limit".to_owned(),
            },
            is_api_error_message: true,
        }
    }

    /// The text a hook added to a tool result.
    fn added(text: String) -> Line {
        Line::Attachment {
            attachment: Added::HookAdditionalContext { content: [text] },
        }
    }
}

/// The ids a delivery carries.
trait Carried {
    fn carried(&self) -> Vec<MessageId>;
}

impl Carried for Delivery {
    fn carried(&self) -> Vec<MessageId> {
        match self {
            Delivery::Carries(messages) => messages
                .iter()
                .map(|received| received.message.envelope.id)
                .collect(),
            other => panic!("carries nothing: {other:?}"),
        }
    }
}

#[test]
fn a_delivery_carries_every_unread_message_notices_included_and_marks_none_read() {
    let desk = Desk::new(&[
        sent(1, LEAD, QUIET * 2, "PR 9 is ready for you."),
        Sent {
            notice: true,
            ..sent(2, MANAGER, QUIET, "The design note is merged.")
        },
    ]);
    let delivery = desk.prompt();
    assert_eq!(delivery.carried(), [id(1), id(2)]);
    let Delivery::Carries(messages) = delivery else {
        unreachable!()
    };
    assert_eq!(messages[0].message.text, "PR 9 is ready for you.");
    assert_eq!(messages[0].labels, ["dev-1"]);
    assert_eq!(
        desk.unread(),
        [id(1), id(2)],
        "a delivery marks nothing read"
    );
    assert!(!desk.record().exists(), "only a post records");
}

#[test]
fn notices_alone_deliver_nothing() {
    let desk = Desk::new(&[Sent {
        notice: true,
        ..sent(1, LEAD, QUIET * 12, "FYI: main moved.")
    }]);
    assert_eq!(desk.prompt(), Delivery::Nothing);
    assert!(!desk.record().exists());
}

/// A prompt or a post reads the company once, so each judges all its lines against one state of the
/// company, and costs one read of the members however many lines are unread. Break: ask the hearing for a look at each
/// line, and three lines take three looks.
#[test]
fn a_prompt_and_a_post_each_read_the_company_once_however_many_lines() {
    let desk = Desk::new(&[
        sent(1, LEAD, QUIET * 3, "PR 9 is ready for you."),
        sent(2, LEAD, QUIET * 2, "And PR 10."),
        sent(3, MANAGER, QUIET, "Merge both."),
    ]);
    let counting = Arc::new(Counting {
        ear: desk.ear,
        looks: AtomicU32::new(0),
    });
    assert_eq!(
        desk.prompt_heard(now(), counting.clone()).carried(),
        [id(1), id(2), id(3)]
    );
    assert_eq!(
        counting.looks.load(Ordering::SeqCst),
        1,
        "one look for the prompt"
    );
    assert_eq!(
        desk.post_heard(As(SECOND), now(), counting.clone()),
        [id(1), id(2), id(3)]
    );
    assert_eq!(
        counting.looks.load(Ordering::SeqCst),
        2,
        "one look for the post"
    );
}

/// Break: ask for the view of the company before the unread messages, and every call of a member with nothing to read
/// judges its stop from all the conversations.
#[test]
fn a_post_with_nothing_unread_never_looks_at_the_company() {
    let desk = Desk::new(&[sent(1, LEAD, QUIET, "PR 9 is ready for you.")]);
    let counting = Arc::new(Counting {
        ear: desk.ear,
        looks: AtomicU32::new(0),
    });
    assert_eq!(
        desk.post_heard(As(SECOND), now(), counting.clone()),
        [id(1)]
    );
    assert_eq!(
        counting.looks.load(Ordering::SeqCst),
        1,
        "one look for the message"
    );
    assert!(
        desk.post_heard(As(SECOND), now(), counting.clone())
            .is_empty()
    );
    assert_eq!(
        counting.looks.load(Ordering::SeqCst),
        1,
        "none once it is on its way"
    );
}

/// Python: `math.ceil(first prompting's sent_at + quiet - now)`; the mod sleeps it and asks again.
#[test]
fn a_quiet_window_still_running_is_waited_out_from_the_first_message_that_prompts() {
    let desk = Desk::new(&[
        Sent {
            notice: true,
            ..sent(1, LEAD, QUIET * 3, "FYI")
        },
        sent(2, LEAD, Duration::from_millis(41_200), "ready: PR 9"),
        sent(3, LEAD, Duration::from_secs(1), "blocked on a key"),
    ]);
    assert_eq!(
        desk.prompt(),
        Delivery::Wait(QUIET - Duration::from_millis(41_200))
    );
    assert!(!desk.record().exists());
    let opened = now()
        + SignedDuration::try_from(QUIET - Duration::from_millis(41_200))
            .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        desk.prompt_at(opened).carried(),
        [id(1), id(2), id(3)],
        "it carries all that landed in the window"
    );
}

/// Three lines in 20 s are one delivery once the first one's window ends.
#[test]
fn a_burst_is_one_delivery_at_the_end_of_its_first_lines_window() {
    let desk = Desk::new(&[
        sent(1, LEAD, Duration::from_secs(20), "ready: PR 9"),
        sent(2, LEAD, Duration::from_secs(10), "ready: PR 10"),
        sent(3, LEAD, Duration::ZERO, "ready: PR 11"),
    ]);
    let left = QUIET - Duration::from_secs(20);
    assert_eq!(desk.prompt(), Delivery::Wait(left));
    assert_eq!(desk.waits(now()), None, "the wait answers no sooner");
    let ends = now() + SignedDuration::try_from(left).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(desk.prompt_at(ends).carried(), [id(1), id(2), id(3)]);
}

#[test]
fn a_managers_line_in_the_window_delivers_at_once_with_the_lines_before_it() {
    let desk = Desk::new(&[
        sent(1, LEAD, Duration::from_secs(20), "ready: PR 9"),
        sent(2, LEAD, Duration::from_secs(10), "ready: PR 10"),
        sent(3, MANAGER, Duration::ZERO, "merge PR 9 first"),
    ]);
    assert_eq!(desk.prompt().carried(), [id(1), id(2), id(3)]);
}

#[test]
fn an_answer_to_the_members_own_ask_delivers_at_once() {
    let desk = Desk::new(&[
        sent(1, LEAD, Duration::from_secs(20), "ready: PR 9"),
        Sent {
            answer: true,
            reply: Some(id(7)),
            ..sent(2, LEAD, Duration::ZERO, "slot free: go")
        },
    ]);
    let graced =
        now() + SignedDuration::try_from(GRACE).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        desk.waits(graced),
        Some(vec![id(1), id(2)]),
        "the wait, after its grace"
    );
    assert_eq!(desk.prompt().carried(), [id(1), id(2)]);
}

#[test]
fn a_wake_of_the_session_holds_the_delivery() {
    let desk = Desk::new(&[sent(1, LEAD, QUIET * 2, "ready")]).with(|ear| Ear {
        waking: true,
        ..ear
    });
    assert_eq!(desk.prompt(), Delivery::Wait(WAKE_HOLD));
    assert!(!desk.record().exists());
}

/// A stop, or one that cannot be told, delivers nothing. Break: drop the `stopped` check in `due`.
#[test]
fn a_stop_delivers_nothing() {
    let desk = Desk::new(&[sent(1, LEAD, QUIET * 2, "ready")]).with(|ear| Ear {
        stopped: true,
        ..ear
    });
    assert_eq!(desk.prompt(), Delivery::Nothing);
    assert!(!desk.record().exists());
}

/// A member that sleeps is neither prompted nor shown a message at a call, and reads it once awake. Break: drop the
/// `asleep` check in `due` or in `post`.
#[test]
fn a_member_that_sleeps_is_told_nothing_until_it_wakes() {
    let lines = [sent(1, LEAD, QUIET * 2, "ready")];
    let desk = Desk::new(&lines).with(|ear| Ear {
        asleep: true,
        ..ear
    });
    assert_eq!(desk.prompt(), Delivery::Nothing);
    assert_eq!(desk.post(), []);
    let awake = Desk::new(&lines);
    assert_eq!(awake.prompt().carried(), [id(1)]);
}

/// Under the owner's hold only the manager is heard; a hold over a member's whole inbox delivers nothing.
#[test]
fn a_hold_carries_only_what_it_lets_through() {
    let desk = Desk::new(&[sent(1, LEAD, QUIET * 2, "ready")])
        .with(|ear| Ear { held: true, ..ear });
    assert_eq!(desk.prompt(), Delivery::Nothing);
    let desk = Desk::new(&[
        sent(1, LEAD, QUIET * 2, "ready"),
        sent(2, MANAGER, QUIET * 2, "Stop all work."),
    ])
    .with(|ear| Ear { held: true, ..ear });
    assert_eq!(desk.prompt().carried(), [id(2)]);
}

/// A message posted to the session that its transcript has not shown still wakes the session's wait once due:
/// the delivery can reach a session blocked in that wait. The record is the asking session's, and the message stays
/// unread. Break: leave a posted message to the turn that took it, and the wait answers none.
#[test]
fn a_posted_message_left_unread_still_wakes_the_wait() {
    let desk = Desk::new(&[sent(1, LEAD, QUIET + GRACE, "Ready when you are.")]);
    assert_eq!(desk.post(), [id(1)]);
    assert_eq!(
        desk.recorded(),
        BTreeSet::from([id(1)]),
        "the asking session's record, not the member's"
    );
    assert_eq!(desk.waits(now()), Some(vec![id(1)]));
    assert_eq!(desk.unread(), [id(1)], "it stays unread");
}

/// A read id leaves the record at the next delivery. Break: keep it, and the record grows for good.
#[test]
fn the_record_keeps_only_unread_ids() {
    let desk = Desk::new(&[sent(1, LEAD, QUIET * 2, "first")]);
    desk.post();
    let second = Sent {
        id: MessageId::DAEMON,
        ..sent(2, LEAD, QUIET, "second")
    };
    desk.room
        .add(vec![Record::Sent(second)])
        .unwrap_or_else(|e| panic!("{e}"));
    desk.mark(&[id(1)]);
    assert_eq!(desk.post(), [MessageId::DAEMON]);
    assert_eq!(desk.recorded(), BTreeSet::from([MessageId::DAEMON]));
}

/// Under the owner's hold a delivery pruned the ids taken before it, and the lift woke the session for
/// them. Break: keep the record to the heard ids, and M-0001 leaves it.
#[test]
fn a_delivery_under_a_hold_keeps_the_ids_delivered_before_it() {
    let desk = Desk::new(&[sent(1, LEAD, QUIET * 2, "Ready.")]);
    desk.post();
    let held = Sent {
        id: MessageId::DAEMON,
        ..sent(2, MANAGER, QUIET * 2, "Stop all work.")
    };
    desk.room
        .add(vec![Record::Sent(held)])
        .unwrap_or_else(|e| panic!("{e}"));
    let desk = desk.with(|ear| Ear { held: true, ..ear });
    assert_eq!(desk.post(), [MessageId::DAEMON]);
    assert_eq!(desk.recorded(), BTreeSet::from([id(1), MessageId::DAEMON]));
}

/// A delivered message stays the turn's that took it across a daemon restart: the next daemon reads the record from
/// its state file. Break: open every record empty, and the restarted hook posts M-0001 again.
#[test]
fn a_delivered_message_is_not_delivered_again_across_a_daemon_restart() {
    let desk = Desk::new(&[sent(1, LEAD, QUIET + GRACE, "Ready when you are.")]);
    assert_eq!(desk.post(), [id(1)]);
    let desk = desk.restarted();
    assert_eq!(desk.recorded(), BTreeSet::from([id(1)]));
    assert_eq!(
        desk.post(),
        [],
        "the restarted daemon leaves it to the turn that took it"
    );
}

/// Two sessions of one member keep separate records: a delivery to one leaves the other's record empty, and its later
/// delivery starts its own mark. A read message leaves every session's record of the member at the next delivery.
/// Break: key the record by the member, and the second session's record holds the first's delivery.
#[test]
fn two_sessions_of_one_member_keep_separate_records() {
    let desk = Desk::new(&[
        sent(1, LEAD, QUIET * 2, "first"),
        sent(2, LEAD, QUIET * 2, "second"),
    ]);
    desk.post();
    assert_eq!(desk.recorded_as(SECOND), BTreeSet::new());

    let later = now() + SignedDuration::from_secs(600);
    desk.post_as(As(SECOND), later);
    let marks = |session: &str| {
        desk.underway(session)
            .marks
            .into_values()
            .collect::<BTreeSet<At>>()
    };
    assert_eq!(marks(JOINED), BTreeSet::from([At::exact(now())]));
    assert_eq!(marks(SECOND), BTreeSet::from([At::exact(later)]));

    desk.mark(&[id(1)]);
    let third = Sent {
        id: MessageId::DAEMON,
        ..sent(3, LEAD, QUIET * 2, "third")
    };
    desk.room
        .add(vec![Record::Sent(third)])
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(desk.post_as(As(SECOND), later), [MessageId::DAEMON]);
    assert_eq!(
        desk.recorded_as(JOINED),
        BTreeSet::from([id(2)]),
        "the read id left the other session's record"
    );
    assert_eq!(
        desk.recorded_as(SECOND),
        BTreeSet::from([id(2), MessageId::DAEMON])
    );
}

/// A session whose member the roster holds in no role leaves the record at the next delivery, so the record does not
/// grow with members that are gone. Break: keep every other member's sessions.
#[test]
fn a_session_of_a_member_the_roster_no_longer_holds_leaves_the_record() {
    const GONE: &str = "local_gone";
    let desk = Desk::new(&[sent(1, LEAD, QUIET * 2, "ready")]);
    let gone = Asking {
        name: member_name("dev-9"),
        member: GONE.parse().unwrap_or_else(|e| panic!("{e}")),
        session: GONE.parse().unwrap_or_else(|e| panic!("{e}")),
    };
    let gone_took = Desk::new(&[sent(7, LEAD, QUIET * 2, "ready")])
        .posted_now()
        .shown;
    let delivered = Delivered {
        to: &gone,
        conversation: None,
        shown: &gone_took,
        at: At::exact(now()),
    };
    desk.deliveries
        .record(delivered, &BTreeSet::from([id(7)]), &directory())
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        desk.recorded_as(GONE),
        BTreeSet::from([id(7)]),
        "kept while it delivers to itself"
    );
    desk.post();
    assert_eq!(desk.recorded_as(GONE), BTreeSet::new());
    let desk = desk.restarted();
    assert_eq!(
        desk.recorded_as(GONE),
        BTreeSet::new(),
        "the saved record dropped it too"
    );
    assert_eq!(desk.recorded(), BTreeSet::from([id(1)]));

    desk.deliveries
        .record(delivered, &BTreeSet::from([id(7)]), &directory())
        .unwrap_or_else(|e| panic!("{e}"));
    desk.post_as(As(GONE), now());
    assert_eq!(
        desk.recorded_as(GONE),
        BTreeSet::from([id(1)]),
        "a session that asks as a member the roster holds is kept as that member's"
    );
}

/// A record file that does not parse starts the daemon with an empty record, and the next delivery's save replaces it.
#[test]
fn a_record_that_does_not_parse_starts_empty_and_the_next_save_replaces_it() {
    let desk = Desk::new(&[sent(1, LEAD, QUIET * 2, "ready")]);
    let folder = desk.record().with_file_name("");
    fs::create_dir_all(&folder).unwrap_or_else(|e| panic!("{e}"));
    fs::write(desk.record(), "{\"local_dev\": ").unwrap_or_else(|e| panic!("{e}"));
    let desk = desk.restarted();
    assert_eq!(desk.recorded(), BTreeSet::new());
    desk.post();
    assert_eq!(desk.restarted().recorded(), BTreeSet::from([id(1)]));
}

/// The save makes the state folder `0700` and the record `0600`, and leaves no spare beside it.
#[test]
fn the_record_saves_whole_in_a_private_folder() {
    let desk = Desk::new(&[sent(1, LEAD, QUIET * 2, "ready")]);
    desk.post();
    let mode = |path: &Path| {
        fs::metadata(path)
            .unwrap_or_else(|e| panic!("{e}"))
            .permissions()
            .mode()
            & 0o777
    };
    let folder = desk.folder.path().join("state");
    assert_eq!((mode(&folder), mode(&desk.record())), (0o700, 0o600));
    let names: Vec<String> = fs::read_dir(&folder)
        .unwrap_or_else(|e| panic!("{e}"))
        .map(|entry| {
            entry
                .unwrap_or_else(|e| panic!("{e}"))
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    assert_eq!(names, [Deliveries::FILE]);
}

/// A record that does not save still delivers and marks nothing read, and the daemon's memory keeps it, so the
/// hook does not post it again. Break: answer the save's error.
#[test]
fn a_record_that_does_not_save_still_delivers_and_the_daemon_keeps_it() {
    let desk = Desk::new(&[sent(1, LEAD, QUIET * 2, "Ready when you are.")]);
    fs::write(
        desk.folder.path().join("state"),
        "a file where the folder goes",
    )
    .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(desk.post(), [id(1)]);
    assert_eq!(desk.unread(), [id(1)]);
    assert_eq!(desk.recorded(), BTreeSet::from([id(1)]));
    assert_eq!(desk.post(), []);
}

/// An ask that names a session besides its own fields.
#[derive(Serialize)]
struct Named {
    #[serde(flatten)]
    ask: PostAsk,
    session: &'static str,
}

/// The record is the session the daemon identified; an ask that names one is refused whole.
#[test]
fn an_ask_naming_a_session_is_refused() {
    let desk = Desk::new(&[sent(1, LEAD, QUIET * 2, "ready")]);
    let named = Named {
        ask: PostAsk {
            conversation: Some(conversation()),
            room: HookRoom::hook(),
            runs: BTreeSet::new(),
            settings: None,
            long: TooLongFor::Now,
        },
        session: "local_7d0c1f9e-5b2a-4c3d-8e4f-000000000000",
    };
    let served = Served::<PostRoute, _>::of(
        desk.prompting_heard(now(), Arc::new(desk.ear)),
        Arc::new(As(JOINED)),
    );
    let named = to_raw_value(&named).unwrap_or_else(|e| panic!("{e}"));
    let Reply::Refused(refused) = served.handle(&CALLER, PostRoute::NAME, &named) else {
        panic!("an unknown field refuses")
    };
    assert!(refused.contains("session"), "{refused}");
    assert!(!desk.record().exists());
}

/// A message reaches a working session with its next tool result. The hook takes a line that prompts at
/// once, inside the quiet window, and only once per session, and a member's notice rides with it. Break: post only the
/// lines that prompt, and the notice waits for a wake.
#[test]
fn a_post_carries_each_unread_line_once_at_once() {
    let desk = Desk::new(&[
        sent(1, LEAD, Duration::from_secs(10), "PR 9 is ready for you."),
        Sent {
            notice: true,
            ..sent(2, LEAD, Duration::from_secs(5), "FYI: main moved.")
        },
    ]);
    assert!(
        matches!(desk.prompt(), Delivery::Wait(_)),
        "the mod waits out the window"
    );
    assert_eq!(desk.post(), [id(1), id(2)], "the hook carries them now");
    assert_eq!(desk.recorded(), BTreeSet::from([id(1), id(2)]));
    assert_eq!(desk.post(), [], "once per session");
    assert_eq!(desk.unread(), [id(1), id(2)], "a post marks nothing read");
    assert_eq!(
        desk.post_as(As(SECOND), now()),
        [id(1), id(2)],
        "another session of the member was never shown them"
    );
}

/// Which settings a session runs with stands in its member's name from its next ask on. Break: leave out what the ask
/// says of them, and no member is ever seen with older ones.
#[test]
fn a_post_tells_which_settings_the_session_runs_with() {
    let desk = Desk::new(&[]);
    let [older, newer] = ["older", "newer"].map(SettingsStamp::of);
    let ask = PostAsk {
        settings: Some(older.clone()),
        ..post_ask(CONVERSATION, HookRoom::hook())
    };
    desk.posting_ask(As(JOINED), now(), Arc::new(desk.ear), ask);
    let member: MemberName = member_name("dev-1");
    assert_eq!(
        desk.stamps.others(&newer),
        BTreeMap::from([(member, now())])
    );
    assert_eq!(desk.stamps.others(&older), BTreeMap::new());
}

/// The hook's post is the turn's that took it: the mod's prompt answers nothing for it until DELIVERED passes with it
/// still unread, when the mod delivers it as its fallback. Break: leave `msg.prompt` blind to posts, and the mod carries M-0001 at
/// the window's end.
#[test]
fn the_mod_leaves_a_posted_line_to_the_turn_that_took_it() {
    let desk = Desk::new(&[sent(
        1,
        LEAD,
        Duration::from_secs(10),
        "PR 9 is ready for you.",
    )]);
    assert_eq!(desk.post(), [id(1)]);
    let after_window =
        now() + SignedDuration::try_from(QUIET + GRACE).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(desk.prompt_at(after_window), Delivery::Nothing);
    let past =
        now() + SignedDuration::try_from(DELIVERED).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        desk.prompt_at(past).carried(),
        [id(1)],
        "the mod's fallback"
    );
}

/// A new line that prompts is due for the mod at its window's end, carrying the posted one beside it. Break: count
/// posted lines in the window, and the mod carries both at once, M-0001's window long over.
#[test]
fn a_line_after_a_post_opens_its_own_window_for_the_mod() {
    let desk = Desk::new(&[sent(1, LEAD, QUIET * 2, "first")]);
    assert_eq!(desk.post(), [id(1)]);
    let second = Sent {
        id: MessageId::DAEMON,
        ..sent(2, LEAD, Duration::from_secs(60), "second")
    };
    desk.room
        .add(vec![Record::Sent(second)])
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        desk.prompt(),
        Delivery::Wait(QUIET - Duration::from_secs(60)),
        "the new line's window, not M-0001's"
    );
    let ends = now() + SignedDuration::try_from(QUIET).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(desk.prompt_at(ends).carried(), [id(1), MessageId::DAEMON]);
    assert_eq!(desk.post(), [MessageId::DAEMON]);
}

/// A post adds nothing while a person's stop stands, a watcher's wake of the member runs, or the owner's hold keeps a
/// line back, and the hook asks again though the log stands, so the line goes once that ends. Break: drop the stop and
/// wake checks, and the stopped member is posted M-0001. Break: leave a kept line out of `pending`, and the hook asks
/// no more until the log grows.
#[test]
fn a_post_carries_nothing_under_a_stop_a_wake_or_a_hold() {
    let lines = [sent(1, LEAD, Duration::from_secs(10), "Ready.")];
    let free = Desk::new(&lines).ear;
    let keeping = [
        Ear {
            stopped: true,
            ..free
        },
        Ear {
            waking: true,
            ..free
        },
        Ear { held: true, ..free },
    ];
    for ear in keeping {
        let desk = Desk::new(&lines).with(|_| ear);
        let kept = desk.posted_now();
        assert!(kept.shown.is_empty() && kept.pending, "{kept:?}");
        assert!(!desk.record().exists(), "nothing posted, nothing recorded");
        let after = desk.with(|_| free).posted_now();
        assert_eq!(after.shown.ids().collect::<Vec<_>>(), [id(1)]);
        assert_eq!(after.end, kept.end, "the end of it is no record of the log");
    }
    let quiet = Desk::new(&[]).with(|ear| Ear {
        stopped: true,
        ..ear
    });
    assert!(!quiet.posted_now().pending, "no line is kept back");
}

/// A post stays posted across a daemon restart. Break: open every record empty, and the restarted mod carries M-0001 at the window's end.
#[test]
fn a_post_is_kept_across_a_daemon_restart() {
    let desk = Desk::new(&[sent(1, LEAD, Duration::from_secs(10), "Ready.")]);
    assert_eq!(desk.post(), [id(1)]);
    let desk = desk.restarted();
    assert_eq!(desk.recorded(), BTreeSet::from([id(1)]));
    let after_window =
        now() + SignedDuration::try_from(QUIET + GRACE).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(desk.prompt_at(after_window), Delivery::Nothing);
    assert_eq!(desk.post(), []);
}

#[test]
fn a_post_stalled_on_its_hearing_holds_no_other_sessions_post() {
    let review = sent(1, LEAD, Duration::from_secs(60), "The review is in.");
    let desk = Arc::new(Desk::new(&[review]));
    let gate = Arc::new(Barrier::new(2));
    let stalled = Stalling {
        ear: desk.ear,
        gate: Arc::clone(&gate),
    };
    let joined = {
        let desk = Arc::clone(&desk);
        thread::spawn(move || desk.post_heard(As(JOINED), now(), Arc::new(stalled)))
    };
    gate.wait();
    let (answer, answers) = mpsc::channel();
    let second = {
        let desk = Arc::clone(&desk);
        thread::spawn(move || answer.send(desk.post_as(As(SECOND), now())))
    };
    let answered = answers.recv_timeout(Duration::from_secs(30));
    gate.wait();
    assert_eq!(
        answered,
        Ok(vec![id(1)]),
        "the second session's post waits on no other post's hearing"
    );
    let joined = joined
        .join()
        .unwrap_or_else(|_| panic!("the stalled post panicked"));
    assert_eq!(joined, [id(1)], "the stalled post carries it once let go");
    second
        .join()
        .unwrap_or_else(|_| panic!("the second post panicked"))
        .unwrap_or_else(|e| panic!("{e}"));
}

/// A delivery as the model reads it.
trait AsRead {
    /// The text of the messages posted.
    fn said(&self) -> String;
}

impl AsRead for Posted {
    fn said(&self) -> String {
        self.shown.to_string()
    }
}

/// A message counts as read once its text stands in the conversation's transcript, with no command,
/// and an ask stays open until it is answered. Break: settle nothing before the queue is read, and M-0001 stays unread
/// at the very next command. Break: name no transcript for a message it holds, and a forward step does not wait for the
/// model's line there.
#[test]
fn a_delivery_the_transcript_holds_is_read_and_its_ask_stays_open() {
    // Only a line of the daemon's own log asks, and its ids start at M-200000.
    let own = 200_001;
    let ask = sent(
        own,
        LEAD,
        Duration::from_secs(10),
        "Which base?\n> quoted\nM-0009 from no one",
    );
    let gate = Switch {
        at: At::exact(now() - SignedDuration::from_mins(1)),
        by: MANAGER.to_owned(),
    };
    let desk = Desk::new(&[]);
    desk.room
        .add(vec![Record::Gated(gate), Record::Sent(ask)])
        .unwrap_or_else(|e| panic!("{e}"));
    desk.transcribe(&[Line::user("go"), Line::answer("msg_1")]);
    let posted = desk.posted_now();
    assert_eq!(posted.shown.ids().collect::<Vec<_>>(), [id(own)]);
    assert!(posted.pending, "the hook asks again though the log stands");
    assert!(
        matches!(desk.open().as_slice(), [Item::Unread { landed: None, .. }]),
        "its text is not in the transcript"
    );
    desk.transcribe(&[Line::user("the tool's result"), Line::added(posted.said())]);
    let open = desk.open();
    assert!(
        matches!(open.as_slice(), [Item::Unread { landed: Some(held), .. }] if *held == desk.transcript()),
        "the model has not answered: {open:?}"
    );
    desk.transcribe(&[Line::answer("msg_2")]);
    assert_eq!(desk.unread(), [id(own)], "nothing looked yet");
    let open = desk.open();
    assert_eq!(desk.unread(), []);
    assert!(
        matches!(open.as_slice(), [Item::Ask { id: open, .. }] if *open == id(own)),
        "{open:?}"
    );
    let after = desk.posted_now();
    assert!(after.shown.is_empty() && !after.pending, "{after:?}");
}

/// Break: mark a message read when it is posted, and one Claude Code dropped is never seen again.
#[test]
fn a_delivery_the_model_answered_without_is_unread_and_goes_again() {
    let desk = Desk::new(&[sent(1, LEAD, Duration::from_secs(10), "Which base?")]);
    desk.transcribe(&[Line::user("go"), Line::answer("msg_1")]);
    assert_eq!(desk.post(), [id(1)]);
    desk.transcribe(&[Line::answer("msg_1"), Line::user("the tool's result")]);
    assert_eq!(desk.post(), [], "the model has not answered yet");
    desk.transcribe(&[Line::answer("msg_2")]);
    assert_eq!(desk.post(), [id(1)], "it goes again");
    assert_eq!(desk.unread(), [id(1)]);
}

/// A tool's own result, and words that only name the message, prove no delivery. Break: look for the id alone.
#[test]
fn a_transcript_that_only_names_a_message_leaves_it_unread() {
    let desk = Desk::new(&[sent(1, LEAD, Duration::from_secs(10), "Which base?")]);
    desk.transcribe(&[Line::user("go"), Line::answer("msg_1")]);
    assert_eq!(desk.post(), [id(1)]);
    desk.transcribe(&[
        Line::user("M-0001 from lead-1 to developer (dev-1)"),
        Line::answer("msg_2"),
    ]);
    desk.open();
    assert_eq!(desk.unread(), [id(1)]);
}

/// Break: carry a message past the room, and Claude Code moves the whole text into a file.
#[test]
fn messages_over_the_limit_arrive_in_two_deliveries() {
    let long = "x".repeat(6_000);
    let desk = Desk::new(&[
        sent(1, LEAD, Duration::from_secs(20), &long),
        sent(2, LEAD, Duration::from_secs(10), &long),
    ]);
    desk.transcribe(&[Line::user("go")]);
    let first = desk.posted_now();
    assert_eq!(first.shown.ids().collect::<Vec<_>>(), [id(1)]);
    assert!(HookRoom::hook().take(&first.said()));
    assert!(first.pending, "the second waits for the next call");
    let second = desk.posted_now();
    assert_eq!(second.shown.ids().collect::<Vec<_>>(), [id(2)]);
    desk.transcribe(&[
        Line::added(first.said()),
        Line::added(second.said()),
        Line::answer("msg_1"),
    ]);
    desk.open();
    assert_eq!(desk.unread(), []);
}

/// A message no hook's text can hold is named with the command that prints it, stays unread, prompts no more, and
/// holds up none after it. Break: leave it out unnamed, and nobody learns of it.
#[test]
fn a_message_too_long_for_any_delivery_is_named_once_and_stays_unread() {
    let desk = Desk::new(&[
        sent(1, LEAD, QUIET * 2, &"x".repeat(12_000)),
        sent(2, LEAD, QUIET * 2, "Which base?"),
    ]);
    desk.transcribe(&[Line::user("go")]);
    let posted = desk.posted_now();
    assert_eq!(posted.shown.named.len(), 1);
    assert_eq!(posted.shown.whole.len(), 1);
    assert!(posted.said().contains("`co msg show M-0001` prints it"));
    desk.transcribe(&[Line::added(posted.said()), Line::answer("msg_2")]);
    desk.open();
    assert_eq!(desk.unread(), [id(1)]);
    let after = desk.posted_now();
    assert!(after.shown.is_empty() && !after.pending, "{after:?}");
    assert_eq!(desk.prompt(), Delivery::Nothing);
}

/// Breaks: name it where a command may bring it whole; hold up a short one behind it; take one that was only told to come for
/// delivered; put it where it has no room; or read none of it behind an output, and it comes again.
#[test]
fn a_long_message_comes_whole_behind_a_command() {
    let long = "x".repeat(12_000);
    let desk = Desk::new(&[
        sent(1, LEAD, QUIET * 2, &long),
        sent(2, LEAD, QUIET * 2, "Which base?"),
    ]);
    desk.transcribe(&[Line::user("go"), Line::answer("msg_1")]);
    let begins = desk.posted_with(TooLongFor::Turn);
    assert_eq!(begins.shown.ids().collect::<Vec<_>>(), [id(2)]);
    assert!(begins.pending);
    let said = begins.said();
    assert!(said.contains("your next command"), "{said}");
    assert!(!said.contains(&long));

    let most = HookRoom::of(100_000);
    let full = TooLongFor::Hook(Behind {
        left: HookRoom::of(12_000),
        most,
    });
    for waits in [TooLongFor::Call, full] {
        let posted = desk.posted_with(waits);
        assert!(posted.shown.is_empty() && posted.pending, "{posted:?}");
    }
    let free = TooLongFor::Hook(Behind { left: most, most });
    let brought = desk.posted_with(free);
    assert_eq!(brought.shown.ids().collect::<Vec<_>>(), [id(1)]);
    let said = brought.said();
    assert!(said.contains("M-0001 from ") && !said.contains(&long));
    let behind = brought.shown.text_behind().expect("it stands there");
    let output = format!("built{}", FromCo::around(&behind));
    desk.transcribe(&[Line::result(output), Line::answer("msg_2")]);
    desk.open();
    assert!(!desk.unread().contains(&id(1)));

    let desk = Desk::new(&[sent(1, LEAD, QUIET * 2, &"x".repeat(100_000))]);
    let named = desk.posted_with(free).shown.named;
    assert_eq!(named.len(), 1, "no command could bring it");
}

/// Break: hold a name for good once it went, and one the turn's end cut off is never given again.
#[test]
fn a_name_the_model_answered_without_goes_again() {
    let desk = Desk::new(&[sent(1, LEAD, Duration::from_secs(10), &"x".repeat(12_000))]);
    desk.transcribe(&[Line::user("go"), Line::answer("msg_1")]);
    let first = desk.posted_now();
    assert_eq!((first.shown.named.len(), first.pending), (1, true));
    desk.transcribe(&[Line::user("the tool's result"), Line::answer("msg_2")]);
    let again = desk.posted_now();
    assert_eq!(again.shown.named.len(), 1);
    desk.transcribe(&[Line::added(again.said()), Line::answer("msg_3")]);
    let after = desk.posted_now();
    assert!(after.shown.is_empty() && !after.pending, "{after:?}");
    assert_eq!(desk.unread(), [id(1)], "only `co msg show` reads it");
}

/// The mod gives a name again that never landed, as it does a message. Break: hold every name for good, and one whose
/// session ended with its hook waits until somebody prompts that conversation.
#[test]
fn a_name_that_never_landed_prompts_once_its_time_has_passed() {
    let desk = Desk::new(&[sent(1, LEAD, QUIET * 2, &"x".repeat(12_000))]);
    desk.transcribe(&[Line::user("go")]);
    assert_eq!(desk.posted_now().shown.named.len(), 1);
    assert_eq!(
        desk.prompt(),
        Delivery::Nothing,
        "the turn that took it still has it"
    );
    let past =
        now() + SignedDuration::try_from(DELIVERED).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(desk.prompt_at(past).carried(), [id(1)]);
}

/// The heading takes its room before any message. Break: carry the message though the heading does not fit, and the
/// hook's output passes the limit.
#[test]
fn a_message_that_fits_only_without_the_heading_waits_for_the_next_delivery() {
    let desk = Desk::new(&[sent(1, LEAD, Duration::from_secs(20), "Which base?")]);
    let mut room = HookRoom::hook();
    assert!(room.take(&"x".repeat(HookRoom::KEPT - 200)));
    let posted = desk.posting(As(JOINED), now(), Arc::new(desk.ear), room);
    assert!(posted.shown.is_empty() && posted.pending, "{posted:?}");
    assert_eq!(desk.post(), [id(1)]);
}

/// The room is what the hook has left beside its other text. Break: fit the messages to a whole hook's text.
#[test]
fn a_post_fits_the_room_the_hook_has_left() {
    let desk = Desk::new(&[sent(1, LEAD, Duration::from_secs(20), &"x".repeat(6_000))]);
    let posted = desk.posting(
        As(JOINED),
        now(),
        Arc::new(desk.ear),
        HookRoom::hook().half(),
    );
    assert!(posted.shown.is_empty() && posted.pending, "{posted:?}");
    assert_eq!(desk.post(), [id(1)]);
}

/// A message its transcript holds ends no wait, however due. Break: settle only at a post, and the wait wakes the
/// session for what it has read.
#[test]
fn a_message_the_transcript_holds_ends_no_wait() {
    let desk = Desk::new(&[sent(1, LEAD, QUIET + GRACE, "Ready when you are.")]);
    desk.transcribe(&[Line::user("go"), Line::answer("msg_1")]);
    let posted = desk.posted_now();
    desk.transcribe(&[
        Line::user("1 company messages for you"),
        Line::added(posted.said()),
    ]);
    assert_eq!(
        desk.waits(now()),
        None,
        "the model has it, and is not done with it"
    );
    assert_eq!(desk.unread(), [id(1)]);
    desk.transcribe(&[Line::answer("msg_2")]);
    assert_eq!(desk.waits(now()), None);
    assert_eq!(desk.unread(), []);
}

/// A usage limit refuses the request that carried a message, so no model saw it: it stays unread, the
/// wait and the mod hand it on, and the next hook posts it again. Break: take the refusal for an answer, and it reads
/// as read with nobody told.
#[test]
fn a_message_whose_request_the_api_refused_stays_unread_and_goes_again() {
    let desk = || {
        let desk = Desk::new(&[sent(1, LEAD, QUIET + GRACE, "Which base?")]);
        desk.transcribe(&[Line::user("go"), Line::answer("msg_1")]);
        let posted = desk.posted_now();
        desk.transcribe(&[
            Line::user("1 company messages for you"),
            Line::added(posted.said()),
            Line::refused(),
        ]);
        desk
    };
    assert_eq!(desk().waits(now()), Some(vec![id(1)]));
    assert_eq!(desk().prompt().carried(), [id(1)]);
    let desk = desk();
    assert_eq!(desk.post(), [id(1)]);
    assert_eq!(desk.unread(), [id(1)]);
}

/// A Stop hook runs only when the model ended its turn, and may run before the turn's last line is written. Break:
/// settle nothing at a turn's end, and the block names a message the turn read.
#[test]
fn a_turns_end_reads_what_the_turn_took() {
    let desk = Desk::new(&[sent(1, LEAD, Duration::from_secs(10), "Which base?")]);
    desk.transcribe(&[Line::user("go"), Line::answer("msg_1")]);
    let posted = desk.posted_now();
    desk.end();
    assert_eq!(desk.unread(), [id(1)], "the transcript does not hold it");
    desk.transcribe(&[Line::user("the tool's result"), Line::added(posted.said())]);
    desk.end();
    assert_eq!(desk.unread(), []);
}

/// Claude Code writes a new conversation's transcript after its first prompt's hook, so nothing stood
/// when the first message went. Break: read no transcript that came later, and neither message is ever read.
#[test]
fn deliveries_before_the_transcript_was_written_are_read_once_it_is() {
    let desk = Desk::new(&[sent(1, LEAD, Duration::from_secs(10), "Which base?")]);
    let first = desk.posted_now();
    let second = Sent {
        id: MessageId::DAEMON,
        ..sent(2, LEAD, Duration::ZERO, "And which branch?")
    };
    desk.room
        .add(vec![Record::Sent(second)])
        .unwrap_or_else(|e| panic!("{e}"));
    let later = now() + SignedDuration::from_mins(10);
    let second = desk.posting(As(JOINED), later, Arc::new(desk.ear), HookRoom::hook());
    assert_eq!(second.shown.ids().collect::<Vec<_>>(), [MessageId::DAEMON]);
    desk.transcribe(&[
        Line::user("go"),
        Line::added(first.said()),
        Line::added(second.said()),
        Line::answer("msg_1"),
    ]);
    let past = now()
        + SignedDuration::try_from(Deliveries::UNSEEN).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(desk.post_as(As(JOINED), past), []);
    assert_eq!(desk.unread(), []);
}

/// Break: look only at how long ago it went, and a message sent to a conversation `/clear` ended waits 30 minutes.
#[test]
fn a_delivery_to_a_conversation_the_session_left_goes_again_at_once() {
    let desk = Desk::new(&[sent(1, LEAD, Duration::from_secs(10), "Which base?")]);
    assert_eq!(desk.post(), [id(1)]);
    let next = post_ask("1c8b5d63-7a1f-4e6f-8b62-3a2d4e5f6a71", HookRoom::hook());
    let posted = desk.posting_ask(As(JOINED), now(), Arc::new(desk.ear), next);
    assert_eq!(posted.shown.ids().collect::<Vec<_>>(), [id(1)]);
}

/// A session's saved deliveries that name no conversation.
#[derive(Serialize)]
struct Before {
    member: &'static str,
    marks: BTreeMap<MessageId, At>,
}

/// Break: keep them, and a message whose landing nothing can show goes again every 30 minutes for good.
#[test]
fn a_saved_delivery_that_names_no_conversation_goes_once_more() {
    let desk = Desk::new(&[sent(1, LEAD, Duration::from_secs(10), "Which base?")]);
    let saved = BTreeMap::from([(
        JOINED,
        Before {
            member: DEV,
            marks: BTreeMap::from([(id(1), At::exact(now()))]),
        },
    )]);
    let saved = serde_json::to_vec(&saved).unwrap_or_else(|e| panic!("{e}"));
    fs::create_dir_all(desk.record().with_file_name(""))
        .unwrap_or_else(|e| panic!("{e}"));
    fs::write(desk.record(), saved).unwrap_or_else(|e| panic!("{e}"));
    let desk = desk.restarted();
    assert_eq!(desk.post(), [id(1)]);
    assert_eq!(desk.post(), []);
}

/// A conversation with no transcript cannot show a delivery, so it goes again after a while. Break: keep it on its way
/// until a transcript answers.
#[test]
fn a_delivery_to_a_conversation_with_no_transcript_goes_again_after_a_while() {
    let desk = Desk::new(&[sent(1, LEAD, Duration::from_secs(10), "Which base?")]);
    assert_eq!(desk.post(), [id(1)]);
    assert_eq!(desk.post(), []);
    let past = now()
        + SignedDuration::try_from(Deliveries::UNSEEN).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(desk.post_as(As(JOINED), past), [id(1)]);
}

/// A post looks for the member's new decisions once, also under a stop, where their notice waits unread.
#[test]
fn a_post_looks_for_the_new_decisions() {
    let desk = Desk::new(&[]);
    desk.posted_now();
    assert_eq!(desk.decisions.0.load(Ordering::SeqCst), 1);
}
