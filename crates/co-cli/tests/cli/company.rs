//! The task actions as `co` takes them on its command line: what each prints, writes and refuses, and which of them
//! wait on the caller's queue.

mod block;
mod changes;
mod costs;
mod design;
mod findings;
mod finish;
mod hand;
mod leave;
mod offers;
mod plan;
mod reply;
mod shape;
mod take;
mod theirs;
mod turn_end;
mod verdict;

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    ffi::OsString,
    fs::{
        self,
        Permissions,
    },
    io::{
        Read as _,
        Write,
    },
    iter,
    os::unix::fs::{
        PermissionsExt as _,
        symlink,
    },
    path::PathBuf,
    process::{
        Child,
        Command,
        ExitCode,
        Stdio,
    },
    sync::{
        Arc,
        Mutex,
    },
};

use clap::Parser;
use co_cli::{
    Command as _,
    Context,
    cmd::{
        company::{
            CompanyArgs,
            Forms,
            Leaves,
            VerdictReads,
        },
        daemon::{
            Daemon,
            questions::TakeResearchRoute,
            untaken::LeftFree,
        },
        hook::longrun::{
            BehindRoute,
            InBackground,
            KeepsChat,
        },
        ledger::LedgerArgs,
        offer::LiveOffers,
    },
    piped::{
        Output,
        Piped,
    },
};
use co_core::{
    At,
    Blocker,
    Body,
    Build,
    ChatMessage,
    ChatPerson,
    Chatted,
    Designs,
    Env,
    Home,
    Left,
    Pid,
    PieceNamed,
    PrLinked,
    PrRow,
    PrSettled,
    PrState,
    PrTagged,
    PullRequestRef,
    Refusal,
    ReposAdded,
    ScopePlaces,
    SessionRecord,
    SystemClock,
    TaskId,
    WATCHER,
    company::{
        CHECKOUT,
        OWNER,
    },
    daemon::{
        Request,
        Route as _,
        StoreId,
    },
};
use co_fixtures::{
    github::{
        FakeGitHub,
        Repo as _,
    },
    member_name,
    name,
    store::git,
    tasks::{
        HEAD,
        REPO,
        TaskFolder,
        URL,
        commit_id,
        linked,
        pull,
        session,
        takes,
    },
    transcript::StopMark,
};
use co_github::{
    Carry,
    FetchLogin,
    GitHub as _,
    Known,
    Source,
};
use co_lints::{
    Gap,
    Linted,
};
use co_memory::finder::{
    HandInRoute,
    Remembered,
    StepAsk,
};
use co_messages::{
    envelope::{
        AnsweredBy,
        EndedRoute,
        Envelope,
        Kind,
        LentRoute,
        Message,
        MessageId,
        Outgoing,
        ReadRoute,
        Received,
        Recipient,
        SendRoute,
        Sender,
        SentTo,
        ShowRoute,
        Sort,
        StandsRoute,
    },
    files::{
        FileKind,
        LaidName,
        Picked,
        Stored,
    },
    members::KeptStaff,
    messages::{
        left_open::Owed,
        mailroom::{
            History,
            Mailroom,
        },
        record::Wake,
        room::Room,
    },
    msg::{
        answer_files::NoteFilesRoute,
        asleep::HandsRoute,
        decisions::{
            DecisionsAsk,
            DecisionsRoute,
        },
        notices::About,
        runs::OwedAtRoute,
        taken::{
            Marked,
            TakenRoute,
        },
    },
    question::{
        self,
        AskRoute,
        Asking,
        Placed,
    },
    queue::{
        Item,
        QueueCheck,
        Resolve,
        ResolveRoute,
        Resolved,
        ReviewAsk,
        Stop,
    },
    word::TakeFileRoute,
};
use co_review::{
    at_rest::{
        GivenRest,
        Moves,
        MovesRoute,
        RestRoute,
    },
    at_work::SENT_BACK,
    form::{
        Form as _,
        ReviewForm,
    },
    fresh::{
        FreshAsk,
        FreshRoute,
        Over,
        ReviewsRoute,
    },
    merge::FilesRoute,
    news::{
        GivenNews,
        NewsRoute,
    },
    next_piece::{
        GivenPiece,
        PieceAsk,
        PieceRoute,
    },
    state::{
        OpenRequest,
        OpenRequestsRoute,
    },
};
use co_store::{
    action::{
        Action,
        NamedAction,
    },
    log::LogRow as _,
    raised::TaskQuestions,
    roster::{
        Change,
        FOLDER,
        InHand,
        Rest,
        Roster,
    },
    store::{
        Store,
        StoreError,
    },
    task::{
        Step,
        TaskFile,
        Tasks,
    },
};
use co_watch::{
    alsochanged::{
        AlsoChanged,
        AlsoChangedRoute,
        NamedFiles,
    },
    calls::{
        CallsRoute,
        HearRoute,
        ReadingRoute,
    },
    conversations::{
        ActionRoute,
        HeldAction,
        Which,
    },
    duty::{
        Duty,
        Tell,
    },
    event::ApprovedRoute,
    lints::{
        LintAsk,
        LintRoute,
    },
    pointed::{
        PointAsk,
        PointRoute,
        Pointing,
    },
    resolved::{
        Resolved as OpenRows,
        ResolvedTold,
    },
};
use jiff::{
    SignedDuration,
    Timestamp,
};
use serde::{
    Deserialize,
    Serialize,
};
use serde_json::value::RawValue;
use tempfile::TempDir;

use crate::{
    member::Member,
    ran::{
        Ran,
        short_home,
    },
    stand_in::{
        Answer,
        StandIn,
    },
};

/// A plan with one row free for a developer.
const PLAN: &str = concat!(
    "| row | owner | files | points | state |\n|---|---|---|---|---|\n\
| A. the docs | free (developer) | ",
    name!(),
    ": docs/flow.md | 2 | open |\n"
);

/// A questions.md with one question waiting on the owner and one answered.
const QUESTIONS: &str = "# Questions\n\n## Q1 Should the courier pay?\n\
- **Situation**: a new neighbour rings.\n- **Choice**: the courier or the guest.\n- **Example**: one ring.\n\
- **Answer**:\n\n## Q2 Which paper?\n- **Situation**: two papers.\n- **Choice**: one.\n- **Example**: Plain.\n\
- **Answer (OWNER, 2026-12-17)**: Plain.\n";

/// What `co take` says of questions, whatever the row.
fn ask_first() -> String {
    format!(
        "Ask whoever the row needs before code; {OWNER}'s questions go through the manager.\n"
    )
}

/// The notices a fake daemon took, in order, until [`Post::inbox`] reads them.
#[derive(Clone, Default)]
struct Post(Arc<Mutex<Vec<Outgoing>>>, Arc<Mutex<Queue>>);

/// The caller's queue as the daemon holds it.
#[derive(Debug, Default)]
struct Queue {
    /// Its open items.
    open: Vec<Item>,
    /// Whether its chat holds a lent conversation.
    lent: bool,
    /// How many of its turns were told to have ended.
    ended: usize,
    /// Each resolution the daemon took.
    resolved: Vec<Resolve>,
    /// Each message marked taken.
    taken: Vec<MessageId>,
    /// Each PR whose approve the daemon heard of.
    approved: Vec<PullRequestRef>,
    /// Whether the caller asked for the owner's decisions new to it.
    decided: bool,
    /// Whether a member's file has room.
    roomy: bool,
    /// What the settings check found at the merge of each request.
    settings: Option<String>,
    /// What the caller left with nobody.
    rest: Option<GivenRest>,
    /// The news of the tasks the caller runs.
    news: Option<GivenNews>,
    /// The open review that the caller hears of.
    review: Option<String>,
    /// Who has the security auditor's seat of each request; none while the caller has it.
    reads: Option<String>,
    /// The files that a take asked about, and who changes their functions.
    begun: Option<NamedFiles>,
    also: AlsoChanged,
    /// How far each open request is.
    requests: Vec<OpenRequest>,
    /// The asks that were read at the action which the caller runs, and not answered.
    owed: Vec<Owed>,
    /// What leaves the caller's conversation to nobody.
    due: Option<Over>,
    /// What runs in the background of the caller's chat.
    behind: KeepsChat,
    /// The conversation that holds a review.
    reviews: Option<String>,
    /// What each member has in hand.
    hands: BTreeMap<String, InHand>,
    /// What the memory holds on a review, and each review that it was asked about.
    remembers: Option<Remembered>,
    reviewed: Vec<StepAsk>,
}

/// A command that runs in the background of a chat.
fn in_background() -> InBackground {
    InBackground {
        command: "make all".to_owned(),
        start: Timestamp::UNIX_EPOCH,
        task: Some("b1".to_owned()),
    }
}

/// The line of a next piece.
const PIECE: &str = "Your next piece";

/// The daemon's answer that names it.
fn piece() -> GivenPiece {
    GivenPiece {
        task: "T-0001".to_owned(),
        named: PieceNamed {
            member: "local_developer".to_owned(),
            row: "A".to_owned(),
            why: None,
        },
        line: PIECE.to_owned(),
    }
}

/// What a route is asked: a message, a resolution of an ask, the id of a message to show, a task, or when a next piece is asked for.
#[derive(Deserialize)]
#[serde(untagged)]
enum Written {
    HandIn(Box<StepAsk>),
    /// Of which actions the conversations are asked for.
    Held(Which),
    Decisions(DecisionsAsk),
    Message(Outgoing),
    Approved(PullRequestRef),
    Requests(Vec<PullRequestRef>),
    Resolution(Resolve),
    Shown(MessageId),
    Read(Vec<MessageId>),
    Tasks(Vec<TaskId>),
    Piece(PieceAsk),
    Files(Vec<Picked>),
    Laid(LaidName),
    Question(Box<Asking>),
    Begun(NamedFiles),
    Lints(LintAsk),
    Point(PointAsk),
    Action(NamedAction),
    Fresh(FreshAsk),
    Conversation(String),
}

impl Post {
    /// Takes `resolve`, as the message that carries it.
    fn resolve(&self, resolve: Resolve) -> Resolved {
        let Resolve::Re { to, text, .. } = &resolve else {
            panic!("no answer: {resolve:?}");
        };
        let sent = self.take(Outgoing {
            address: to.clone(),
            text: text.clone(),
            kind: Kind::Notice,
            about: None,
        });
        self.1.lock().expect("the queue").resolved.push(resolve);
        Resolved::Sent(sent)
    }

    /// Takes `outgoing`, numbered from `M-0001`, as sent to the member its address names, `dry-` and its key; a bare name is
    /// its own key. One to an action waits there, where nobody works on it.
    fn take(&self, mut outgoing: Outgoing) -> SentTo {
        let action = outgoing.address.parse().ok().map(|typed| match typed {
            NamedAction::Key(action) => action,
            NamedAction::Row(row) => Action::work("developer", row),
        });
        if !outgoing.address.starts_with("local_") {
            outgoing.address.insert_str(0, "local_");
        }
        let mut taken = self.0.lock().expect("the notices");
        taken.push(outgoing.clone());
        let recipient = || Recipient {
            name: member_name(&outgoing.address.replace("local_", "dry-")),
            session: outgoing.address.parse().expect("a session"),
            rang: true,
            due: None,
            deaf: None,
        };
        SentTo {
            to: action.is_none().then(recipient).into_iter().collect(),
            action,
            id: format!("M-{:04}", taken.len())
                .parse::<MessageId>()
                .expect("an id"),
            unopened: Vec::new(),
            passed_over: Vec::new(),
            comes: Vec::new(),
            draft: None,
            question: None,
            line: None,
        }
    }

    /// The messages sent to `local_<key>` since the last read, each with what it asks, which this read takes.
    fn mail(&self, key: &str) -> Vec<(Kind, String)> {
        let address = format!("local_{key}");
        let mut sent = self.0.lock().expect("the notices");
        let (mine, rest): (Vec<Outgoing>, Vec<Outgoing>) = sent
            .drain(..)
            .partition(|outgoing| outgoing.address == address);
        *sent = rest;
        mine.into_iter()
            .map(|outgoing| (outgoing.kind, outgoing.text))
            .collect()
    }

    /// The texts sent to `local_<key>` since the last read, which this read takes.
    fn inbox(&self, key: &str) -> Vec<String> {
        self.mail(key).into_iter().map(|(_, text)| text).collect()
    }

    /// How many notices wait unread.
    fn waiting(&self) -> usize {
        self.0.lock().expect("the notices").len()
    }
}

/// The daemon's duties that offer the free rows and look after those nobody took, with what each told.
struct Offers {
    duty: OpenRows<LiveOffers>,
    told: ResolvedTold,
    left_free: LeftFree,
    left: <LeftFree as Duty>::Told,
}

impl Offers {
    /// What the next pass tells, each with its member's key or its address.
    fn next(&mut self) -> Vec<(String, String)> {
        let tells = self
            .duty
            .pass(&mut self.told, Timestamp::now())
            .expect("a pass");
        self.duty.posted(&tells.iter().collect::<Vec<_>>());
        Offers::by_key(tells)
    }

    /// What the rows that nobody took tell at `now`, each with its member's key or its address.
    fn left(&mut self, now: Timestamp) -> Vec<(String, String)> {
        let tells = self.left_free.pass(&mut self.left, now).expect("a pass");
        self.left_free.posted(&tells.iter().collect::<Vec<_>>());
        Offers::by_key(tells)
    }

    /// `tells`, each with its member's key or its address.
    fn by_key(tells: Vec<Tell>) -> Vec<(String, String)> {
        for tell in &tells {
            assert!(
                !tell.text.contains("Not for you: `")
                    || matches!(tell.on, About::Call(_)),
                "an offer names its row, not its reader: {tell:?}"
            );
        }
        let key = |address: String| {
            address
                .strip_prefix("local_")
                .map(str::to_owned)
                .unwrap_or(address)
        };
        tells
            .into_iter()
            .map(|tell| (key(tell.address), tell.text))
            .collect()
    }
}

/// Message `id` from the member `sender`, as the daemon shows it to a caller.
fn word(id: MessageId, sender: &str) -> Received {
    Received {
        at: "2026-12-17T16:26:38+00:00".parse().expect("a moment"),
        message: Message {
            envelope: Envelope {
                id,
                sender: Sender::Member(sender.parse().expect("a session")),
                name: member_name("lead-1"),
                to: vec!["local_peer".parse().expect("a session")],
                address: "local_peer".to_owned(),
                kind: Sort::Notice,
                acts: Vec::new(),
                no_deadline: false,
                re: None,
                answer: false,
                meeting: None,
            },
            text: "Finding 1 stays open.".to_owned(),
        },
        labels: vec!["dry-peer".to_owned()],
        moved_from: None,
    }
}

/// co-fixtures' staffed task, and a home short enough for the daemon's socket under it.
struct Case {
    folder: TaskFolder,
    home: TempDir,
    task: String,
}

/// A member's session this test started, ended when dropped.
struct Session(Child);

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// A seat of a request as the daemon tells of it.
#[derive(Serialize)]
struct Seat {
    group: [&'static str; 1],
    name: Option<String>,
    since: &'static str,
}

/// A Claude conversation with a transcript.
const CONVERSATION: &str = "5e6f7a8b-9c0d-4e1f-8a2b-3c4d5e6f7a8b";
/// Since when each caller has a review, as the daemon tells it.
const READ_SINCE: &str = "2026-12-17T10:00:00+00:00";
/// What `co finish` takes for the proof of a row.
const LEFT: [&str; 6] = [
    "--result",
    "https://example.org/left",
    "--seen",
    "the page there: it opens",
    "--part",
    "1=done",
];

impl Case {
    fn new() -> Case {
        let folder = TaskFolder::open();
        let task = folder.staffed().id;
        let home = short_home();
        Case { folder, home, task }
    }

    /// A daemon at the store's socket that names an empty queue and nothing standing to every caller and takes each
    /// notice, for as long as the test runs.
    fn daemon(&self) -> Post {
        self.post(None, None)
    }

    /// A daemon at the store's socket that answers `msg.stands` with `stands`, refuses each notice with `refusal` when
    /// one is named, else takes it, takes each resolution, and names the queue it holds, empty until a test fills it,
    /// for every other route: the notices it took.
    fn post(&self, stands: Option<&str>, refusal: Option<&str>) -> Post {
        let stand_in = StandIn {
            home: self.home.path(),
            tasks: self.folder.root(),
        };
        let post = Post::default();
        let (taken, stands, refusal) = (
            post.clone(),
            stands.map(str::to_owned),
            refusal.map(str::to_owned),
        );
        let tasks = self.folder.root().to_owned();
        let members = Home::at(self.home.path())
            .members_dir(&StoreId::of(&tasks).expect("the store"));
        // A notice's ask is the message, a resolution's the resolution and a shown message's its id, a read mark's the
        // ids, the questions' the tasks; every other route asks nothing.
        stand_in.serve(
            move |asked: Request<Option<Written>>| match (asked.route.as_str(), asked.ask, &refusal) {
                (StandsRoute::NAME, _, _) => Answer::of(&stands),
                (EndedRoute::NAME, _, _) => {
                    taken.1.lock().expect("the queue").ended += 1;
                    Answer::of(&())
                }
                (LentRoute::NAME, _, _) => Answer::of(&taken.1.lock().expect("the queue").lent),
                (HandsRoute::NAME, _, _) => Answer::of(&taken.1.lock().expect("the queue").hands),
                (SendRoute::NAME, Some(_), Some(refusal)) => Answer::refused(refusal),
                (SendRoute::NAME, Some(Written::Message(outgoing)), None) => Answer::of(&taken.take(outgoing)),
                (ResolveRoute::NAME, Some(Written::Resolution(resolve)), None) => Answer::of(&taken.resolve(resolve)),
                (question::RaisedRoute::NAME, Some(Written::Tasks(asked)), _)
                    if asked.iter().all(|task| tasks.join(task.as_str()).is_dir()) =>
                {
                    Answer::of(&TaskQuestions::default())
                }
                (DecisionsRoute::NAME, Some(Written::Decisions(DecisionsAsk::New)), _) => {
                    taken.1.lock().expect("the queue").decided = true;
                    Answer::of(&None::<String>)
                }
                (AlsoChangedRoute::NAME, Some(Written::Begun(begun)), _) => {
                    let mut queue = taken.1.lock().expect("the queue");
                    queue.begun = Some(begun);
                    Answer::of(&queue.also)
                }
                (LintRoute::NAME, Some(Written::Lints(change)), _) => {
                    let mut linted = Linted::default();
                    let lint = "free-function".parse().expect("a lint's name");
                    let why = format!("the disk is full at {}", change.head);
                    linted.miss(lint, "a/b.rs", Gap::Tool(why));
                    Answer::of(&linted)
                }
                (ReadingRoute::NAME, ..) => {
                    let queue = taken.1.lock().expect("the queue");
                    Answer::of(&queue.reads.is_none().then_some(READ_SINCE))
                }
                (CallsRoute::NAME, ..) => {
                    let name = taken.1.lock().expect("the queue").reads.clone();
                    Answer::of(&[Seat {
                        group: ["security-auditor"],
                        name,
                        since: READ_SINCE,
                    }])
                }
                (HearRoute::NAME, ..) => Answer::of(&taken.1.lock().expect("the queue").review),
                (PieceRoute::NAME, Some(Written::Piece(PieceAsk::Ended)), _) => Answer::of(&Some(piece())),
                (PieceRoute::NAME, Some(Written::Piece(PieceAsk::KeptGoing)), _) => Answer::of(&None::<GivenPiece>),
                (OwedAtRoute::NAME, Some(Written::Action(NamedAction::Row(_))), _) => {
                    Answer::of(&taken.1.lock().expect("the queue").owed)
                }
                (MovesRoute::NAME, _, _) => Answer::of(&Moves::default()),
                (FreshRoute::NAME, Some(Written::Fresh(asked)), _) if !asked.clears => Answer::of(&taken.1.lock().expect("the queue").due),
                (ReviewsRoute::NAME, Some(Written::Conversation(asked)), _) => Answer::of(&(taken.1.lock().expect("the queue").reviews == Some(asked))),
                (BehindRoute::NAME, _, _) => Answer::of(&taken.1.lock().expect("the queue").behind),
                (ActionRoute::NAME, Some(Written::Held(Which::Own(conversation))), _) => {
                    let about = format!("developer/ask/{conversation}");
                    Answer::of(&[HeldAction {
                        action: about.parse().expect("an action"),
                        over: false,
                        known_by: Vec::new(),
                    }])
                }
                (HandInRoute::NAME, Some(Written::HandIn(asked)), _) => {
                    let mut queue = taken.1.lock().expect("the queue");
                    queue.reviewed.push(*asked);
                    Answer::of(&queue.remembers)
                }
                (RestRoute::NAME, _, _) => Answer::of(&taken.1.lock().expect("the queue").rest),
                (NewsRoute::NAME, _, _) => Answer::of(&taken.1.lock().expect("the queue").news),
                (AskRoute::NAME, Some(Written::Question(question)), _) if question.what == "Which docs?" => {
                    Answer::of(&Placed {
                        id: "Q-0001".parse().expect("a question"),
                        to: "team-lead".to_owned(),
                        members: Vec::new(),
                        item: None,
                    })
                }
                (NoteFilesRoute::NAME, Some(Written::Files(files)), _) => {
                    match files.iter().any(|file| file.name.to_string() == "hidden.txt") {
                        true => Answer::refused("the page may not show hidden.txt"),
                        false => Answer::of(&()),
                    }
                }
                (TakeFileRoute::NAME, Some(Written::Laid(name)), _) => {
                    let picture = Stored {
                        sum: "a".repeat(64).parse().expect("a sum"),
                        kind: FileKind::Png,
                        size: fs::metadata(members.join("files").join(name.to_string()))
                            .expect("it is laid")
                            .len(),
                    };
                    Answer::of(&taken.1.lock().expect("the queue").roomy.then_some(picture))
                }
                (PointRoute::NAME, Some(Written::Point(point)), _) => {
                    Answer::of(&if point.waits { Pointing::Soon } else { Pointing::UnderWay })
                }
                (OpenRequestsRoute::NAME, Some(Written::Requests(asked)), _) => {
                    let mut open = taken.1.lock().expect("the queue").requests.clone();
                    open.retain(|one| asked.contains(&one.request));
                    Answer::of(&open)
                }
                (FilesRoute::NAME, ..) => Answer::of(&taken.1.lock().expect("the queue").settings),
                (ShowRoute::NAME, Some(Written::Shown(id)), _) => Answer::of(&word(id, "local_team-lead")),
                (ApprovedRoute::NAME, Some(Written::Approved(_)), Some(refusal)) => Answer::refused(refusal),
                (ApprovedRoute::NAME, Some(Written::Approved(pr)), None) => {
                    taken.1.lock().expect("the queue").approved.push(pr);
                    Answer::of(&())
                }
                (TakenRoute::NAME, Some(Written::Shown(id)), _) => {
                    taken.1.lock().expect("the queue").taken.push(id);
                    Answer::of(&Marked {
                        sender: WATCHER.to_owned(),
                        question: None,
                    })
                }
                (ReadRoute::NAME, Some(Written::Read(ids)), _) => {
                    let read = |item: &Item| matches!(item, Item::Unread { id, .. } if ids.contains(id));
                    taken.1.lock().expect("the queue").open.retain(|item| !read(item));
                    Answer::of(&ids)
                }
                _ => Answer::of(&taken.1.lock().expect("the queue").open),
            },
        );
        post
    }

    /// `co <args>` run by the member `local_<key>` on this case's store, `input` on its standard input.
    fn co(&self, key: &str, args: &[&str], input: &str) -> Ran {
        Member {
            home: self.home.path(),
            store: self.folder.root(),
            session: &format!("local_{key}"),
        }
        .co(&format!("claude-{key}"), args, input)
    }

    /// `key` hired onto the staff as `role`, under the session `local_<key>` and the name `key`.
    fn hire(&self, key: &str, role: &str) {
        self.hire_in(key, role, "claude");
    }

    /// `key` hired onto the staff as `role` in `harness`, under the session `local_<key>` and the name `key`.
    fn hire_in(&self, key: &str, role: &str, harness: &str) {
        self.staff(Change::Hired {
            at: "2026-12-17T10:00:00+00:00".parse::<At>().expect("a moment"),
            session: format!("local_{key}"),
            name: key.to_owned(),
            role: role.to_owned(),
            harness: harness.to_owned(),
        });
    }

    /// `change` appended to the staff's log.
    fn staff(&self, change: Change) {
        let line = change.line().expect("a roster line");
        self.folder
            .store()
            .log(FOLDER, "staff", |_| Ok::<_, StoreError>(vec![line.clone()]))
            .expect("the staff's log");
    }

    /// `key`'s conversation, ended two minutes ago by a person's stop: Claude Code's record of it and the marker it
    /// writes in the transcript when a turn is cut.
    fn stop(&self, key: &str) {
        let claude = "7d0c1f9e-5b2a-4c3d-8e4f-a1b2c3d4e5f6";
        let record = SessionRecord {
            session_id: Some(claude.to_owned()),
            host_session_id: Some(format!("local_{key}")),
            updated_at: Some(1),
            ..SessionRecord::default()
        };
        let record = serde_json::to_string(&record).expect("a record");
        let sessions = self.home.path().join(".claude/sessions");
        fs::create_dir_all(&sessions).expect("the records' folder");
        fs::write(sessions.join("1.json"), record).expect("a record");
        let mark = StopMark::at(Timestamp::now() - SignedDuration::from_mins(2));
        let projects = self.home.path().join(".claude/projects/-dev");
        fs::create_dir_all(&projects).expect("the transcripts' folder");
        fs::write(
            projects.join(format!("{claude}.jsonl")),
            format!("{mark}\n"),
        )
        .expect("a transcript");
    }

    /// A running process with Claude Code's record that it is `key`'s session, which stands as `status`.
    fn session(&self, key: &str, status: &str) -> Session {
        let mut child = Command::new("sh")
            .args(["-c", "echo runs; read _"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("the session starts");
        // On Linux a child just started may still name the program that started it: its first byte says it runs its own.
        let output = child.stdout.as_mut().expect("its output");
        output.read_exact(&mut [0]).expect("its first byte");
        let pid = i32::try_from(child.id()).expect("a pid");
        let record = SessionRecord {
            pid: Some(pid),
            session_id: Some(Case::conversation(child.id())),
            proc_start: Some(Pid(pid).read().expect("its process").start().started),
            host_session_id: Some(format!("local_{key}")),
            status: Some(status.to_owned()),
            ..SessionRecord::default()
        };
        let record = serde_json::to_string(&record).expect("a record");
        let sessions = self.home.path().join(".claude/sessions");
        fs::create_dir_all(&sessions).expect("the records' folder");
        fs::write(sessions.join(format!("{pid}.json")), record).expect("a record");
        Session(child)
    }

    /// The conversation of the session whose process is `pid`.
    fn conversation(pid: u32) -> String {
        format!("7d0c1f9e-5b2a-4c3d-8e4f-{pid:0>12}")
    }

    /// The conversation of `session` holds `tokens`, by its transcript's last call.
    fn spent(&self, session: &Session, tokens: u64) {
        let projects = self.home.path().join(".claude/projects/-dev");
        fs::create_dir_all(&projects).expect("the transcripts' folder");
        let call = format!(
            r#"{{"type":"assistant","message":{{"usage":{{"input_tokens":{tokens}}}}}}}"#
        );
        let file = format!("{}.jsonl", Case::conversation(session.0.id()));
        fs::write(projects.join(file), call + "\n").expect("a transcript");
    }

    /// `text` written as the task's plan by `key`, built from the plan it holds: what `co plan` printed.
    fn plan_as(&self, key: &str, text: &str) -> Ran {
        let held = self
            .folder
            .store()
            .text(&self.task, TaskFile::Plan)
            .expect("the held plan");
        let base = self.saved("base.md", &held);
        self.co(
            key,
            &[
                "plan",
                &self.task,
                "plan.md",
                "--body-file",
                "-",
                "--base-file",
                &base,
            ],
            text,
        )
    }

    /// `text` written as the task's plan by the manager, which must succeed: what it printed.
    fn plan(&self, text: &str) -> String {
        let ran = self.plan_as("manager", text);
        assert_eq!(ran.code, Some(0), "{}", ran.err);
        ran.out
    }

    /// `row` of the task ended by `key` with a page it leaves.
    fn finished(&self, key: &str, row: &str) -> Ran {
        self.co(key, &[&["finish", &self.task, row][..], &LEFT].concat(), "")
    }

    /// The brief a member of `role` hears with `rows` its rows of plan.md.
    fn brief(&self, role: &str, rows: &str) -> String {
        let folder = self.folder.root().join(&self.task);
        format!(
            "{} Gate dry run: you are its {role}. Intake: {}.\nYour rows of {}:\n{rows}`co` tells you once one of \
             them can start, and its take says that you have begun. Say only what blocks it.",
            self.task,
            folder.join("intake.md").display(),
            folder.join("plan.md").display()
        )
    }

    /// Commits the plan to a branch `tasks` of the folder's parent, as a company's store stands: who is at work is read
    /// from what is committed.
    fn commit_plan(&self) {
        let (main, tasks) = (self.folder.suite().root(), self.folder.root());
        if !tasks.join(".git").exists() {
            git(main, &["init", "-q", "-b", "tasks"]);
            fs::write(tasks.join(".git"), "gitdir: ../.git\n")
                .expect("the store's link to its repository");
        }
        git(tasks, &["add", "-A"]);
        git(
            tasks,
            &["commit", "-q", "-m", &format!("{}: plan.md", self.task)],
        );
    }

    /// The daemon's duty over this case's store and home, which has seen the plan as it stands.
    fn offers(&self) -> Offers {
        self.offers_by(&Build::compiled())
    }

    /// The same by the settings in `build`.
    fn offers_by(&self, build: &Build) -> Offers {
        git(self.folder.root(), &["init", "-q", "-b", "tasks"]);
        let daemon = Daemon::at(
            build,
            Home::at(self.home.path()),
            Some(self.folder.root().to_owned()),
        );
        let daemon = daemon.expect("a daemon");
        let history = History {
            tasks: "9a8b7c".into(),
            log: Vec::new(),
        };
        let started = "2026-12-17T10:00:00+00:00".parse().expect("a moment");
        let mailroom =
            Mailroom::start(&self.home.path().join("messages"), &history, started);
        let room = Arc::new(Room::of(mailroom.expect("a mailroom")));
        let kept = Arc::new(KeptStaff::of(Arc::clone(self.folder.shared().reading())));
        let mut offers = Offers {
            duty: daemon.resolved(&room, &kept),
            told: ResolvedTold::default(),
            left_free: daemon.left_free(&room, &kept),
            left: BTreeSet::new(),
        };
        offers.next();
        offers
    }

    /// The offer of row `id`, written `line`, to the members `names`.
    fn offer(&self, id: &str, line: &str, names: &[&str]) -> String {
        let co = self.home.path().join(&*CHECKOUT).join("bin/co");
        let all = match names.len() > 1 {
            true => format!(
                "\n{} hear of it at once, and the first take gets it.",
                names.join(", ")
            ),
            false => String::new(),
        };
        format!(
            "{task} row {id} is free for a developer: run `{co} take {task} {id}`.\n\
             {line}{all}\nNot for you: `{co} take {task} {id} --not \"<why>\"`. {SENT_BACK}",
            co = co.display(),
            task = self.task
        )
    }

    /// The manager closes the task with `note`: what it printed.
    fn step_done(&self, note: &str) -> String {
        let ran = self.co("manager", &["step", &self.task, "done", "--note", note], "");
        assert_eq!(ran.code, Some(0), "{}", ran.err);
        ran.out
    }

    /// The task's `name` on disk.
    fn path(&self, name: &str) -> PathBuf {
        self.folder.root().join(&self.task).join(name)
    }

    /// The task's `name` as it reads now, empty when there is none.
    fn file(&self, name: &str) -> String {
        fs::read_to_string(self.path(name)).unwrap_or_default()
    }

    /// `text` saved outside the store, as a member saves a copy of the task's file for `--base-file`; its path.
    fn saved(&self, name: &str, text: &str) -> String {
        let path = self.home.path().join(name);
        fs::write(&path, text).expect("a saved file");
        path.display().to_string()
    }
}

/// Breaks: cut a long message of the owner's at the take; print it into a conversation that has it; or hold it back where a
/// compaction took it.
#[test]
fn a_take_prints_what_the_owner_said_whole_and_once_in_a_conversation() {
    let case = Case::new();
    let _post = case.daemon();
    case.hire("dev-9", "developer");
    case.plan("| task | owner | state |\n|---|---|---|\n| A. the oven | free (developer) | open |\n");
    let words = format!("Bake it. {}That is all.", "Slowly. ".repeat(1_500));
    let file = case.saved("words.txt", &words);
    let recorded = case.co(
        "manager",
        &[
            "decision",
            "add",
            "--said",
            "2026-12-17",
            "--source",
            "chat:1",
            "--words-file",
            &file,
            "--settles",
            "it is baked",
            "--task",
            &case.task,
            "--for",
            "task",
            "--rows",
            "all",
            "--ends",
            "task",
            "--replaces",
            "none",
            "--feature",
            "none",
        ],
        "",
    );
    assert_eq!(recorded.code, Some(0), "{}{}", recorded.out, recorded.err);

    let project = case.home.path().join(".claude/projects/-dev");
    fs::create_dir_all(&project).expect("a project");
    let transcript = project.join(format!("{CONVERSATION}.jsonl"));
    fs::write(&transcript, "{}\n").expect("a transcript");
    let takes = || {
        let member = Member {
            home: case.home.path(),
            store: case.folder.root(),
            session: "local_dev-9",
        };
        let took = member.co(CONVERSATION, &["take", &case.task, "A"], "");
        assert_eq!(took.code, Some(0), "{}{}", took.out, took.err);
        took.out
    };
    let first = takes();
    assert!(first.contains(&words), "{first}");
    let again = takes();
    assert!(
        again.contains("in this conversation already: P-0001\n"),
        "{again}"
    );
    assert!(!again.contains("Slowly."), "{again}");
    let compacted = "{}\n{\"subtype\":\"compact_boundary\"}\n";
    fs::write(&transcript, compacted).expect("a compaction");
    assert!(takes().contains(&words));
}

/// Breaks: store a note's file without asking for room, and refused notes fill the disk; or take it from anywhere, and a
/// credential goes out; or leave the daemon's judge out, and the page gets what it may not show.
#[test]
fn a_note_s_file_comes_from_the_member_s_folder_and_needs_room() {
    let case = Case::new();
    let post = case.daemon();
    case.hire("dev-9", "developer");
    case.plan("| task | owner | state |\n|---|---|---|\n| A. the oven | free (developer) | open |\n");
    let took = case.co("dev-9", &["take", &case.task, "A"], "");
    assert_eq!(took.code, Some(0), "{}", took.err);
    let roster = Roster::of(case.folder.store()).expect("the staff");
    let row = format!("developer/work/{}/A", case.task);
    let row = row.parse().expect("an action");
    let holding = roster.holding(&row);
    let told: Vec<&str> = holding.iter().map(|one| one.conversation).collect();
    assert_eq!(told, ["claude-dev-9"]);
    let action = case.co("dev-9", &["action"], "");
    let own = "developer/ask/claude-dev-9: no conversation knows it\n";
    assert_eq!(
        (action.code, action.out.as_str()),
        (Some(0), own),
        "{}",
        action.err
    );
    let own = Home::at(case.home.path()).work().join("dev-9");
    fs::create_dir_all(&own).expect("its folder");
    let picture = own.join("oven.png");
    fs::write(&picture, "\u{89}PNG").expect("a picture");
    let picture = picture.display().to_string();
    let elsewhere = case.saved("oven.png", "a picture");
    let tell = |file: &str| {
        case.co(
            "dev-9",
            &["tell", &case.task, "--body-file", "-", "--file", file],
            "It bakes.",
        )
    };
    let full = tell(&picture);
    assert!(full.err.contains("no room for a file"), "{}", full.err);
    post.1.lock().expect("the queue").roomy = true;
    let outside = tell(&elsewhere);
    assert!(
        outside.err.contains("a file goes out from there"),
        "{}",
        outside.err
    );
    let notes = || {
        case.folder
            .store()
            .load(&case.task)
            .expect("the task")
            .notes()
            .count()
    };
    let hidden = own.join("hidden.txt");
    fs::write(&hidden, "what the page never shows").expect("a text");
    let judged = tell(&hidden.display().to_string());
    assert!(
        judged.err.contains("the page may not show hidden.txt"),
        "{}",
        judged.err
    );
    assert_eq!(notes(), 0);
    let told = tell(&picture);
    assert_eq!(told.code, Some(0), "{}", told.err);
    assert_eq!(notes(), 1);
}

/// Breaks: have one of them start `git` or `gh`, whose answer the daemon keeps.
#[test]
fn a_command_that_shows_starts_neither_git_nor_gh() {
    let case = Case::new();
    let _post = case.daemon();
    case.hire("dev-9", "developer");
    let programs = TempDir::new().expect("a folder");
    let started = programs.path().join("started");
    for program in ["git", "gh"] {
        let script = format!(
            "#!/bin/sh\necho \"{program} $*\" >> '{}'\nexit 1\n",
            started.display()
        );
        let file = programs.path().join(program);
        fs::write(&file, script).expect("a program");
        fs::set_permissions(&file, Permissions::from_mode(0o755)).expect("one that runs");
    }
    let real = std::env::var_os("PATH").unwrap_or_default();
    let paths =
        iter::once(programs.path().to_owned()).chain(std::env::split_paths(&real));
    let path = std::env::join_paths(paths).expect("a path");
    let member = Member {
        home: case.home.path(),
        store: case.folder.root(),
        session: "local_dev-9",
    };
    for line in [
        "decision list TASK",
        "gripes",
        "order",
        "order TASK",
        "order --all",
        "recall which door stands open",
        "run list",
        "task quiet",
        "task show TASK",
    ] {
        let line = line.replace("TASK", &case.task);
        let args: Vec<&str> = line.split(' ').collect();
        let ran = member.co_on(&path, "claude-dev-9", &args, "");
        assert_eq!(ran.code, Some(0), "co {line}: {}", ran.err);
        let started = fs::read_to_string(&started).unwrap_or_default();
        assert_eq!(started, "", "co {line}");
    }
}

/// Breaks: take the name of a research for a task; ask the daemon for another one; leave out what waits there; or drop, unsaid, the row
/// that stands beside a research, or that a task lacks.
#[test]
fn a_question_is_taken_on_by_the_name_of_its_research() {
    let case = Case::new();
    case.hire("dev-9", "developer");
    let asked: Arc<Mutex<Vec<String>>> = Arc::default();
    let heard = Arc::clone(&asked);
    let stand_in = StandIn {
        home: case.home.path(),
        tasks: case.folder.root(),
    };
    stand_in.serve(
        move |one: Request<Box<RawValue>>| match one.route.as_str() {
            TakeResearchRoute::NAME => {
                let research = one.ask.get().to_owned();
                heard.lock().expect("the asks").push(research);
                Answer::of(&())
            }
            OwedAtRoute::NAME => Answer::of(&[Owed {
                id: "M-0014".parse().expect("an id"),
                from: "lead-1".to_owned(),
                text: "Which oven?".to_owned(),
            }]),
            _ => Answer::of(&Vec::<Item>::new()),
        },
    );

    let research = format!("developer/research/{}/Oven", case.task);
    let took = case.co("dev-9", &["take", &research], "");
    assert_eq!(took.code, Some(0), "{}", took.err);
    let said = format!("{research} is yours, in this conversation");
    assert!(
        took.out.contains(&said) && took.out.contains("Which oven?"),
        "{}",
        took.out
    );
    for (args, why) in [
        (["take", &research, "A"].as_slice(), "leave out `A`"),
        (&["take", &case.task], "name the row"),
    ] {
        let refused = case.co("dev-9", args, "");
        assert_eq!(refused.code, Some(2), "{args:?}: {}", refused.out);
        assert!(refused.err.contains(why), "{args:?}: {}", refused.err);
    }
    let asked = asked.lock().expect("the asks");
    assert_eq!(*asked, [format!("\"{research}\"")]);
}

/// Break: let a forward step through when no daemon answers, and the row is taken with the taker's queue unread.
#[test]
fn a_forward_step_whose_queue_no_daemon_names_is_refused_unwritten() {
    let case = Case::new();
    case.hire("dev-9", "developer");
    fs::write(case.path("plan.md"), PLAN).expect("a plan");
    let ran = case.co("dev-9", &["take", &case.task, "A"], "");
    assert_eq!(ran.code, Some(1));
    assert_eq!(
        ran.err,
        "co: cannot read your queue: co daemon not answering\n"
    );
    assert_eq!(case.file("plan.md"), PLAN);
}

/// A closed task takes `co memory learned` from a member its close left owing, with no queue asked, and prints what was
/// recorded. Break: refuse it on a closed task, or ask the queue first, and the member can never clear its item.
#[test]
fn a_closed_task_takes_what_a_member_learned() {
    let case = Case::new();
    case.daemon();
    case.step_done("finished: PR 9 merged");
    let ran = case.co("manager", &["memory", "learned", &case.task, "nothing"], "");
    assert_eq!(
        (ran.code, ran.out),
        (Some(0), format!("{}: learned nothing\n", case.task)),
        "{}",
        ran.err
    );
    let ran = case.co("manager", &["memory", "learned", &case.task, "none"], "");
    assert!(
        ran.err
            .contains("neither a note's id, as N-0001, nor `nothing`"),
        "{}",
        ran.err
    );
}

/// A plan whose row A the developer owns.
const OWNED: &str = "| task | owner | files it owns | state |\n|---|---|---|---|\n\
| A. `next_owners` | dry-developer | `build/co/task.py` | open |\n";

/// A message of a chat that a task took, for `row`.
fn chatted(row: Option<&str>) -> Chatted {
    let message = |time: &str| ChatMessage::Slack {
        conversation: "T0EXAMPLE/C0TEAM".parse().expect("a conversation"),
        time: time.parse().expect("a time"),
    };
    Chatted {
        message: message("1766000002.000100"),
        thread: message("1766000001.000100"),
        from: ChatPerson::Slack {
            person: "T0EXAMPLE/U0ADA".parse().expect("a person"),
        },
        row: row.map(str::to_owned),
    }
}

/// As [`OWNED`], with the points of each row.
const POINTED: &str = "| task | owner | files it owns | points | state |\n|---|---|---|---|---|\n\
| A. `next_owners` | dry-developer | `build/co/task.py` | 5 | open |\n";

/// Row A of [`OWNED`].
const ROW_A: &str = "| A. `next_owners` | dry-developer | `build/co/task.py` | open |";

/// Breaks: tell a row whole, and a column added to the plan sends each member every word of its rows again; tell of
/// closed rows too, and it sends all it ever closed; tell of open rows alone, and nobody hears that its row was dropped;
/// tell of its points too.
#[test]
fn a_changed_row_tells_its_owner_the_changed_cells_and_nothing_once_closed() {
    let case = Case::new();
    let post = case.daemon();
    let plan = case.folder.root().join(&case.task).join("plan.md");
    let told = |cell: &str| {
        let text = format!(
            "{}: your row of {} changed:\n{cell}\n",
            case.task,
            plan.display()
        );
        [(Kind::Notice, text)]
    };
    case.plan(OWNED);
    post.mail(&format!("{}/A", case.task));
    case.plan(&POINTED.replace("| 5 |", "|  |"));
    assert_eq!(post.waiting(), 0, "an empty column says nothing");
    case.plan(POINTED);
    assert_eq!(
        post.waiting(),
        0,
        "how much work it is says nothing of what to build"
    );
    let out = case.plan(&POINTED.replace("| 5 | open |", "|  | dropped |"));
    assert_eq!(post.mail("team-lead"), told("A, state: dropped"));
    let untold = format!("dry-developer was not told that {}/A is over", case.task);
    assert!(out.contains(&untold), "{out}");
    case.plan(&POINTED.replace("open", "dropped"));
    assert_eq!(
        post.waiting(),
        0,
        "the row was closed before its points came back"
    );
}

/// `co` as its command line reads a task action.
#[derive(Parser)]
struct Line {
    #[command(subcommand)]
    action: CompanyArgs,
}

/// `co` as its command line reads a command of the ledger.
#[derive(Parser)]
struct LedgerLine {
    #[command(subcommand)]
    command: LedgerArgs,
}

/// `co <args>` as its command line reads it.
pub(crate) fn action(args: &[&str]) -> CompanyArgs {
    Line::try_parse_from(["co"].iter().chain(args))
        .expect("a task action")
        .action
}

/// Whether the command line reads `co <args>` as a task action.
pub(crate) fn is_action(args: &[&str]) -> bool {
    Line::try_parse_from(["co"].iter().chain(args)).is_ok()
}

/// co-fixtures' staffed task with PR 9 at [`HEAD`] changing `build/approvals.toml`, a gate path, on a fake GitHub, so
/// the developer, a peer developer, the security auditor, the architect and the team lead are required, and a daemon
/// that takes each notice sent to it, as test_flow.py's VerdictWithMessage runs `co verdict`.
pub(crate) struct Desk {
    case: Case,
    /// The shipped build but for `reviews.toml`, which lists no seat whose review is typed.
    build: PathBuf,
    github: FakeGitHub,
    /// Each notice the daemon took.
    sent: Post,
    /// The Claude conversation that its members type in; none outside of one.
    conversation: Option<String>,
}

impl Desk {
    pub(crate) fn new() -> Desk {
        Desk::answering(None)
    }

    /// The staffed task.
    pub(crate) fn task(&self) -> &str {
        &self.case.task
    }

    /// `key` hired as a developer.
    pub(crate) fn hired(&self, key: &str) {
        self.case.hire(key, "developer");
    }

    /// The path of a file `name` that holds `text`.
    pub(crate) fn saved(&self, name: &str, text: &str) -> String {
        self.case.saved(name, text)
    }

    /// The staffed task's plan.
    pub(crate) fn plan(&self) -> String {
        let plan = self
            .case
            .folder
            .store()
            .text(&self.case.task, TaskFile::Plan);
        plan.expect("the plan")
    }

    /// The rows that its log says are open again, each as often as it says so.
    pub(crate) fn opened_rows(&self) -> Vec<String> {
        let task = self.case.folder.store().load(&self.case.task);
        let events = &task.expect("the task").events;
        let opened = events.iter().filter_map(|event| match &event.body {
            Body::RowOpened(opened) => Some(opened.row.clone()),
            _ => None,
        });
        opened.collect()
    }

    /// What `co task show` prints of it.
    pub(crate) fn shown(&self) -> String {
        let shown = self
            .case
            .co("manager", &["task", "show", &self.case.task], "");
        assert_eq!(shown.code, Some(0), "{}", shown.err);
        shown.out
    }

    /// Writes `text` as that plan, past the command.
    pub(crate) fn plans(&self, text: &str) {
        self.writes("plan.md", text);
    }

    /// Puts `text` into the task's `spec.md`.
    pub(crate) fn spec(&self, text: &str) {
        self.writes("spec.md", text);
    }

    /// Puts `text` into the task's `intake.md`.
    pub(crate) fn intake(&self, text: &str) {
        self.writes("intake.md", text);
    }

    fn writes(&self, file: &str, text: &str) {
        fs::write(self.case.path(file), text).expect("a file of the task");
    }

    /// Opens tasks up to `id`, whose plan is then `text`.
    pub(crate) fn beside(&self, id: &str, text: &str) {
        let folder = &self.case.folder;
        folder.create_up_to(id, "Another", &session("local_manager"));
        fs::write(folder.root().join(id).join("plan.md"), text).expect("a plan");
    }

    /// Records that the developer took `row`, at that clock.
    pub(crate) fn takes(&self, row: &str) {
        self.records([takes(row)]);
    }

    /// Records the request `url` as one of `row` that merged, at the folder's clock, days before any command here.
    pub(crate) fn merged(&self, url: &str, row: &str) {
        let of = PrRow {
            url: pull(url).into(),
            row: row.to_owned(),
            beside: Vec::new(),
        };
        self.records([linked(url), of.into()]);
        self.settled(url);
    }

    /// Records the open request `url` as the design of `row`, at that clock.
    pub(crate) fn designed(&self, url: &str, row: &str) {
        let of = PrRow {
            url: pull(url).into(),
            row: row.to_owned(),
            beside: Vec::new(),
        };
        let seat = PrTagged {
            url: pull(url).into(),
            importance: Designs::seat("architect"),
            groups: vec![vec!["architect".to_owned()]],
            holds: ScopePlaces::default(),
            without: Vec::new(),
        };
        self.records([linked(url), of.into(), seat.into()]);
    }

    /// Records that the linked request `url` merged, at that clock.
    pub(crate) fn settled(&self, url: &str) {
        let merged = PrSettled {
            url: pull(url).into(),
            state: PrState::Merged,
        };
        self.records([merged.into()]);
    }

    /// Records `events` by the developer.
    pub(crate) fn records<const N: usize>(&self, events: [Body; N]) {
        for body in events {
            let written = self.case.folder.append(
                &self.case.task,
                &session("local_developer"),
                body,
                None,
            );
            written.expect("an event");
        }
    }

    /// The texts of its task stay with the members of that.
    pub(crate) fn closes_its_task(&self) {
        let notes = self.build.join("notes.toml");
        fs::remove_file(&notes).expect("the link to it");
        let closed = format!("task = \"T-0007\"\nclosed = [\"{}\"]\n", self.task());
        fs::write(&notes, closed).expect("the notes' table");
    }

    /// Puts `now` where the routing table says `was`.
    pub(crate) fn routes(&self, was: &str, now: &str) {
        let routing = self.build.join("routing.toml");
        let table = fs::read_to_string(&routing).expect("the routing table");
        assert!(table.contains(was), "{table}");
        fs::remove_file(&routing).expect("the link to it");
        fs::write(&routing, table.replacen(was, now, 1)).expect("a routing table");
    }

    /// What `co <args>` prints for the member `local_<key>`.
    pub(crate) fn runs(&self, key: &str, args: &[&str]) -> Result<String, Refusal> {
        let mut out = Vec::new();
        self.runs_into(&mut out, key, args)?;
        Ok(String::from_utf8(out).expect("text"))
    }

    /// What `co decision <args>` prints for the member `local_<key>`, and whether it went through.
    pub(crate) fn decides(
        &self,
        key: &str,
        args: &[&str],
    ) -> Result<(ExitCode, String), Refusal> {
        let env = self.env(key);
        let mut out = Vec::new();
        let mut ctx = Context {
            company: co_cli::Company::new(&env, Build::at(&self.build), SystemClock),
            out: &mut out,
        };
        let line = ["co", "decision"].iter().chain(args);
        let line = LedgerLine::try_parse_from(line).expect("a decision command");
        let code = ctx.run(line.command)?;
        Ok((code, String::from_utf8(out).expect("text")))
    }

    /// The store that its commands write to.
    pub(crate) fn store(&self) -> &Store {
        self.case.folder.store()
    }

    /// The log of the decisions.
    pub(crate) fn decisions(&self) -> String {
        let store = self.case.folder.store();
        store.read_log("decisions").expect("the log")
    }

    /// The same, printed into `out`.
    fn runs_into(
        &self,
        out: &mut dyn Output,
        key: &str,
        args: &[&str],
    ) -> Result<(), Refusal> {
        let env = self.env(key);
        let mut ctx = Context {
            company: co_cli::Company::new(&env, Build::at(&self.build), SystemClock),
            out,
        };
        assert_eq!(ctx.run(action(args))?, ExitCode::SUCCESS);
        Ok(())
    }

    /// The desk whose daemon refuses each notice with `refusal`, when one is named.
    fn answering(refusal: Option<&str>) -> Desk {
        let case = Case::new();
        let build = case.folder.suite().root().join("build");
        fs::create_dir_all(&build).expect("a build folder");
        let shipped = Build::compiled();
        for entry in fs::read_dir(shipped.path())
            .expect("the shipped build")
            .map_while(Result::ok)
        {
            if entry.file_name() != "reviews.toml" {
                symlink(entry.path(), build.join(entry.file_name()))
                    .expect("a shipped file");
            }
        }
        let roles = case.folder.suite().root().join(".claude");
        symlink(shipped.path().join("..").join(".claude"), roles)
            .expect("the shipped roles");
        fs::write(build.join("reviews.toml"), "roles = []\n").expect("no typed seats");
        let mut github = FakeGitHub::new();
        github.add(URL, HEAD, &["build/approvals.toml"]);
        let sent = case.post(None, refusal);
        Desk {
            case,
            build,
            github,
            sent,
            conversation: None,
        }
    }

    /// The environment of the member `local_<key>` on this desk's store, in the desk's conversation where it has one, as the
    /// staffed task holds it.
    fn env(&self, key: &str) -> Env {
        let mut env = BTreeMap::from([
            (
                OsString::from("CO_STORE"),
                self.case.folder.root().as_os_str().to_owned(),
            ),
            (
                OsString::from("HOME"),
                self.case.home.path().as_os_str().to_owned(),
            ),
            (
                OsString::from("CLAUDE_CODE_HOST_SESSION_ID"),
                OsString::from(format!("local_{key}")),
            ),
        ]);
        let conversation = self.conversation.as_ref().map(OsString::from);
        env.extend(conversation.map(|id| (OsString::from("CLAUDE_CODE_SESSION_ID"), id)));
        Env(env)
    }

    /// `co verdict <task> <args>` by the member `local_<key>`, GitHub answering from the fake: what it printed.
    fn verdict(&self, key: &str, args: &[&str]) -> Result<String, Refusal> {
        let mut out = Vec::new();
        self.verdict_into(&mut out, key, args)?;
        Ok(String::from_utf8(out).expect("text"))
    }

    /// The same, printed into `out`, also what stands above a refusal.
    fn verdict_into(
        &self,
        out: &mut dyn Write,
        key: &str,
        args: &[&str],
    ) -> Result<Leaves, Refusal> {
        let line = [&["verdict", self.case.task.as_str()], args].concat();
        self.verdict_by(out, key, &line)
    }

    /// `co <line>`, a verdict of the member `local_<key>`.
    fn verdict_by(
        &self,
        out: &mut dyn Write,
        key: &str,
        line: &[&str],
    ) -> Result<Leaves, Refusal> {
        // The store `co verdict` writes through: the folder `CO_STORE` names, on the system clock.
        self.verdict_through(&Store::folder(self.case.folder.root()), out, key, line)
    }

    /// The same, recorded through `store`.
    fn verdict_through(
        &self,
        store: &Store,
        out: &mut dyn Write,
        key: &str,
        line: &[&str],
    ) -> Result<Leaves, Refusal> {
        let CompanyArgs::Verdict(verdict) = action(line) else {
            panic!("{line:?} is no verdict");
        };
        let env = self.env(key);
        let company = co_cli::Company::new(&env, Build::at(&self.build), SystemClock);
        let reads = VerdictReads {
            github: &self.github,
            carry: Box::new(Carry::new(
                &self.github,
                Known::new(self.case.home.path().join("known")),
                Carry::monotonic(),
            )),
            source: self.source(),
        };
        verdict
            .judged(&company, store)?
            .record(&company, store, reads, out)
    }

    /// The path of the form that `key` gets of its review of PR 9 as its head stands.
    fn form(&self, key: &str) -> Result<PathBuf, Refusal> {
        let env = self.env(key);
        let company = co_cli::Company::new(&env, Build::at(&self.build), SystemClock);
        let store = Store::folder(self.case.folder.root());
        let source = self.source();
        let forms = Forms::of(&company, &store, None)?;
        let read = self.github.pull_request(Some(URL), None, &self.build)?;
        let written = forms.written(&read, (&self.github, &source))?;
        Ok(written.path)
    }

    /// Where the form lies that `key` gets of its review of `pr`.
    fn form_path(&self, key: &str, pr: &PullRequestRef) -> PathBuf {
        let mut env = self.env(key);
        env.0.insert(
            OsString::from("CLAUDE_CODE_SESSION_ID"),
            OsString::from(format!("claude-{key}")),
        );
        let company = co_cli::Company::new(&env, Build::at(&self.build), SystemClock);
        let store = Store::folder(self.case.folder.root());
        let forms = Forms::of(&company, &store, None).expect("its forms");
        forms.path(pr)
    }

    /// The folder that the commits come from in place of GitHub.
    fn source(&self) -> Source {
        Source {
            address: format!(
                "file://{}/",
                self.case.home.path().join("github").display()
            ),
            protocol: "file",
            login: FetchLogin::Nobody,
            checkouts: Default::default(),
        }
    }

    /// `key`'s verdict on PR 9 at [`HEAD`] with `args`, which must record.
    fn judge(&self, key: &str, args: &[&str]) -> String {
        let line = [&[URL], args, &["--sha", HEAD]].concat();
        self.verdict(key, &line)
            .unwrap_or_else(|e| panic!("{key} {args:?}: {e}"))
    }

    /// Each of `keys` approves PR 9 at [`HEAD`]: what they printed.
    fn approve(&self, keys: &[&str]) -> String {
        let says = |key: &str| match key {
            // The merge asks it of the auditor, since PR 9 changes a file of the gate.
            "security-auditor" => {
                self.judge(key, &["approve", "--checks", "not-critical"])
            }
            _ => self.judge(key, &["approve"]),
        };
        keys.iter().map(|key| says(key)).collect()
    }

    /// The notices sent to `local_<key>` since the last read, which this read takes.
    fn inbox(&self, key: &str) -> Vec<String> {
        self.sent.inbox(key)
    }

    /// PR 9's thread in the task's folder.
    fn thread(&self) -> PathBuf {
        self.case
            .path("threads")
            .join(format!("{}-9.md", REPO.replace('/', "-")))
    }
}

/// A misspelt task, link or subject is refused as the command line is read, before any store is opened.
///
/// Break: take one of them as text, and its misspelling reaches the store.
#[test]
fn a_misspelt_task_or_link_is_no_command() {
    let cases: [(&[&str], &str); 7] = [
        (&["verdict", "t-0001", URL, "approve"], "not a task id"),
        (
            &[
                "verdict",
                "T-0001",
                "http://github.com/o/r/pull/9",
                "approve",
            ],
            "not a change, a release",
        ),
        (
            &["verdict", "T-0001", "release:one", "approve"],
            "not a change, a release",
        ),
        (&["take", "T-0001/..", "Core"], "not a task id"),
        (&["pr", "link", "T-1", URL], "not a task id"),
        (&["pr", "diff", "9"], "not a change: \"9\"; use its number"),
        (
            &["pr", "link", "T-0001", URL, "--branch", "b"],
            "--head <HEAD>",
        ),
    ];
    for (args, why) in cases {
        let refused = Line::try_parse_from(["co"].iter().chain(args))
            .err()
            .map(|e| e.to_string());
        assert!(
            refused.as_ref().is_some_and(|said| said.contains(why)),
            "{args:?}: {refused:?}"
        );
    }
}

/// The open ask `id` of the member `local_<key>`, for a review of `pr`.
fn review_ask(id: &str, key: &str, pr: &str) -> Item {
    Item::Ask {
        id: id.parse::<MessageId>().expect("an id"),
        from: member_name(&format!("dry-{key}")),
        at: "2026-12-17T18:00:00+00:00".parse::<At>().expect("a moment"),
        review: Some(ReviewAsk {
            pr: pr.parse().expect("a pull request"),
            sender: format!("local_{key}"),
        }),
        left: Vec::new(),
    }
}

/// The open ask `id` of the watcher, for a review of PR 9.
fn watcher_ask(id: &str) -> Item {
    Item::Ask {
        id: id.parse::<MessageId>().expect("an id"),
        from: member_name(WATCHER),
        at: "2026-12-17T18:00:00+00:00".parse::<At>().expect("a moment"),
        review: Some(ReviewAsk {
            pr: URL.parse().expect("a pull request"),
            sender: WATCHER.to_owned(),
        }),
        left: Vec::new(),
    }
}

/// The line that says the developer's ask `M-0011` is answered.
const SETTLED: &str = "settled: ask M-0011 from dry-developer; if it asks more than this review, answer that too";

/// The asks `printed` says a verdict answered.
fn settled(printed: &str) -> Vec<&str> {
    printed
        .lines()
        .filter(|line| line.starts_with("settled: "))
        .collect()
}
