//! What the daemon answers and does for a member whose chat changes its conversation, over a store and the records of its
//! processes.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    error::Error,
    fs,
    path::PathBuf,
    process::{
        self,
        Command,
        Stdio,
    },
    slice,
    sync::{
        Arc,
        Mutex,
    },
};

use co_cli::cmd::{
    daemon::{
        Daemon,
        exchanging::{
            ChatProcesses,
            IdleChats,
            LiveChats,
        },
        fresh::Freshness,
        hearing::StoreHearing,
        locked::LockedSessions,
        moving::Moving,
        own_runs::OwnRuns,
        pieces::Pieces,
        pressing::LiveLooks,
        ringer::{
            LiveRinger,
            OwnRinger,
        },
    },
    hook::longrun::BehindRoute,
};
use co_core::{
    At,
    Body,
    Build,
    ChangeName,
    Home,
    Pid,
    PrRow,
    Refusal,
    SessionRecord,
    SessionRecords,
    StaffLimits,
    SystemClock,
    Taken,
    daemon::{
        Caller,
        Handler as _,
        Reply,
        Route,
        StoreId,
    },
};
use co_fixtures::{
    github::FakeGitHub,
    logs::Warnings,
    movers::FoundLast,
    store::git,
    tasks::{
        REPO,
        TaskFolder,
        URL,
        linked,
        numbered,
        pull,
        session,
        takes,
    },
};
use co_github::OpenPull;
use co_ledger::times::Waits;
use co_messages::{
    answer::Identify,
    envelope::Asking,
    members::KeptStaff,
    messages::{
        mailroom::{
            AskedResearch,
            History,
            Mailroom,
            Runners,
        },
        record::Record,
        room::Room,
    },
    msg::{
        asleep::Sleepers,
        decisions::LogEnd,
        due::Dues,
        notices::WatcherSends,
    },
};
use co_review::{
    fresh::{
        FreshAsk,
        FreshRoute,
        Over,
        ReviewsRoute,
        Shortened,
        ShortenedRoute,
        ShortensRoute,
    },
    next_piece::{
        PieceAsk,
        PieceRoute,
    },
    own_piece::{
        ActOn,
        GoesOn,
        Piece,
        Strange,
        StrangeRoute,
    },
};
use co_store::{
    action::{
        Act,
        Action,
    },
    roster::{
        Assigned,
        Began,
        Change,
        Holds,
        Lent,
        Roster,
    },
    settings::Settings,
};
use co_watch::{
    calls::{
        CallBoard,
        CallNews,
        Followed,
        Idle,
        KnowsIdle,
        OpenSeat,
        SeatTakes,
    },
    conversations::{
        exchange::Chats as _,
        stirs::Stirs,
    },
    crowded::OpenPulls,
    duty::{
        Duties,
        Passed,
        Records,
        news::Bell,
    },
    ring::{
        RingState,
        Waking,
    },
};
use serde_json::value::to_raw_value;
use tempfile::TempDir;

use crate::{
    ran::short_home,
    ten_rows::naming,
    writes::{
        CALLER,
        Seat,
    },
};

pub(crate) type Outcome<T = ()> = Result<T, Box<dyn Error>>;

/// The member of the staffed task whose chat it is.
pub(crate) const DEV: &str = "local_developer";
/// The conversation that its processes run.
pub(crate) const RUNS: &str = "7d0c1f9e-5b2a-4c3d-8e4f-000000000001";
/// Another one, of nobody's processes.
const OTHER: &str = "7d0c1f9e-5b2a-4c3d-8e4f-000000000002";
/// When the first began, before all that the task's log tells.
pub(crate) const BEGAN: &str = "2026-01-01T09:00:00+00:00";

/// A caller of the member, whose processes run [`RUNS`].
pub(crate) struct Runs;

impl Identify for Runs {
    fn asking(&self, caller: &Caller) -> Result<Asking, Refusal> {
        Seat(Some(DEV)).asking(caller)
    }

    fn conversation(&self, _: &Caller, _: &Roster) -> Option<String> {
        Some(RUNS.to_owned())
    }
}

/// Everybody has something in hand.
struct NobodyIdle;

impl KnowsIdle for NobodyIdle {
    fn idle(&self, _: &Roster) -> Result<Idle, Refusal> {
        Ok(Idle::default())
    }

    fn ends(&self, _: &Roster, _: &str) -> Result<bool, Refusal> {
        Ok(false)
    }
}

/// The staffed task in a company that exchanges the chats of its developers.
pub(crate) struct Case {
    pub(crate) folder: TaskFolder,
    pub(crate) home: TempDir,
    pub(crate) task: String,
    daemon: Daemon,
    pub(crate) room: Arc<Room>,
    pub(crate) staff: Arc<KeptStaff>,
    pub(crate) board: CallBoard,
    /// The requests that GitHub shows open.
    open: Vec<OpenPull>,
}

impl Case {
    pub(crate) fn open() -> Outcome<Case> {
        let folder = TaskFolder::open();
        let task = folder.staffed().id;
        let home = short_home();
        git(folder.suite().root(), &["init", "-q", "-b", "tasks"]);
        fs::write(folder.root().join(".git"), "gitdir: ../.git\n")?;
        let build = folder.suite().root().join("settings");
        naming(&build);
        let exchange = build.join("exchange.toml");
        // A write through a link would change the sample of all tests.
        fs::remove_file(&exchange)?;
        let set = "for = [\"developer\"]\nbegins = \"begins.jsonl\"\n";
        fs::write(&exchange, set)?;
        fs::write(
            build.join("begins.jsonl"),
            r#"{"sessionId":"{conversation}","cwd":"{cwd}"}"#,
        )?;
        let daemon = Daemon::at(
            &Build::at(&build),
            Home::at(home.path()),
            Some(folder.root().to_owned()),
        )?;
        let history = History {
            tasks: "9a8b7c".into(),
            log: Vec::new(),
        };
        let mailroom =
            Mailroom::start(&home.path().join("messages"), &history, BEGAN.parse()?)?;
        let staff = Arc::new(KeptStaff::of(Arc::clone(folder.shared().reading())));
        let case = Case {
            room: Arc::new(Room::of(mailroom)),
            staff,
            board: CallBoard::of(Waits::default().into()),
            folder,
            home,
            task,
            daemon,
            open: Vec::new(),
        };
        case.logs(Change::Hired {
            at: BEGAN.parse()?,
            session: DEV.to_owned(),
            name: "dry-developer".to_owned(),
            role: "developer".to_owned(),
            harness: "claude".to_owned(),
        })?;
        Ok(case)
    }

    pub(crate) fn logs(&self, change: Change) -> Outcome {
        let store = self.folder.store();
        store.write(|write| write.add_rows(slice::from_ref(&change), "staff"))?;
        Ok(())
    }

    /// The staff log says that the member runs [`RUNS`], which knows the row `Page`.
    pub(crate) fn runs(&self) -> Outcome {
        self.logs(Change::Began(Began {
            at: BEGAN.parse()?,
            session: DEV.to_owned(),
            conversation: RUNS.to_owned(),
            empty: true,
        }))?;
        self.logs(Change::Holds(Holds {
            at: BEGAN.parse()?,
            session: DEV.to_owned(),
            conversation: RUNS.to_owned(),
            actions: vec![format!("developer/work/{}/Page", self.task).parse()?],
            begun: false,
            given: Vec::new(),
        }))
    }

    /// The member has a seat of the review of the request that `author` wrote, one since each moment of `since`.
    pub(crate) fn has_seats(&self, author: &str, since: &[At]) -> Outcome {
        self.has_seats_of(&pull(URL).into(), author, since)
    }

    /// The same of `change`, as the staff log and the board of the duty have it.
    pub(crate) fn has_seats_of(
        &self,
        change: &ChangeName,
        author: &str,
        since: &[At],
    ) -> Outcome {
        let [opened, _] = numbered(URL);
        let brings = match change {
            ChangeName::PullRequest(pr) => linked(&pr.to_string()),
            ChangeName::Number(_) => opened,
        };
        if !since.is_empty() {
            let author = session(author);
            self.folder.append(&self.task, &author, brings, None)?;
        }
        let mut seats = Vec::new();
        for since in since {
            self.logs(Change::Assigned(Assigned {
                at: *since,
                action: Action::review("developer", change.clone()),
                session: DEV.to_owned(),
                group: vec!["developer".to_owned()],
            }))?;
            let seat =
                format!(r#"{{"group":["developer"],"name":null,"since":"{since}"}}"#);
            let mut seat: OpenSeat = serde_json::from_str(&seat)?;
            seat.to = Some(DEV.to_owned());
            seat.wrote = BTreeSet::from([author.to_owned()]);
            seat.act = Some(Act::Review {
                change: change.clone(),
                seat: None,
            });
            seats.push(seat);
        }
        let followed = Followed {
            task: self.task.clone(),
            author: author.to_owned(),
            seats,
            ..Followed::default()
        };
        self.board.show(
            BTreeMap::from([(change.clone(), followed)]),
            BTreeMap::new(),
        );
        Ok(())
    }

    /// What gives the seats, as the daemon has it.
    pub(crate) fn seat_takes(&self) -> Outcome<SeatTakes> {
        let build = Build::at(self.folder.suite().root().join("settings"));
        Ok(SeatTakes {
            board: self.board.clone(),
            sends: WatcherSends {
                room: Arc::clone(&self.room),
                staff: Arc::clone(&self.staff) as _,
                clock: Arc::new(SystemClock),
                settings: Settings::of(&build)?,
            },
            news: CallNews::of(Arc::clone(&self.room)),
            movers: Arc::new(FoundLast::of(None)),
            store: Arc::clone(self.folder.shared()),
            staff: Arc::clone(&self.staff),
            idle: Arc::new(NobodyIdle),
            exchange: Bell::hung().0,
        })
    }

    /// What the turns of the daemon's duties read and write, with `sends` for their words.
    fn duties(&self, sends: WatcherSends) -> Duties {
        Duties {
            store: Arc::clone(self.folder.shared().reading()),
            sends,
            records: Records {
                folder: self.home.path().join("told"),
            },
            clock: Arc::new(SystemClock),
        }
    }

    pub(crate) fn looks(&self) -> LiveLooks {
        let staff = Arc::clone(&self.staff) as _;
        self.daemon.looks(&self.room, &self.daemon.github(), staff)
    }

    /// Has co shorten a developer's conversation past 300,000 tokens, where Claude Code does so at 600,000: the settings' file.
    fn shortens_at_300_000(&self) -> Outcome<PathBuf> {
        let roles = self.folder.suite().root().join("settings/roles.toml");
        let sized = fs::read_to_string(&roles)?
            .replacen("compact_at = 400000\n", "compact_at = 600000\n", 1)
            .replacen(
                "[role.developer]\n",
                "[role.developer]\ncompact_at = 300000\n",
                1,
            );
        // A write through a link would change the sample of all tests.
        fs::remove_file(&roles)?;
        fs::write(&roles, sized)?;
        Ok(roles)
    }

    /// The line of a call that read `tokens`.
    pub(crate) fn call(tokens: u64) -> String {
        let now = At::from(jiff::Timestamp::now());
        let usage = format!(r#"{{"usage":{{"cache_read_input_tokens":{tokens}}}}}"#);
        format!(r#"{{"type":"assistant","timestamp":"{now}","message":{usage}}}"#) + "\n"
    }

    /// The member's conversation holds `lines`.
    pub(crate) fn holds(&self, lines: &str) -> Outcome {
        let project = Home::at(self.home.path()).claude_projects().join("dev");
        fs::create_dir_all(&project)?;
        Ok(fs::write(project.join(format!("{RUNS}.jsonl")), lines)?)
    }

    /// What the daemon answers the member, whose program names `conversation` and `clears` it.
    fn due(&self, conversation: &str, clears: bool) -> Outcome<Option<Over>> {
        let ask = FreshAsk {
            conversation: conversation.to_owned(),
            clears,
        };
        self.asks::<FreshRoute>(&ask)
    }

    /// What the daemon answers the member's `ask`.
    fn asks<R: Route>(&self, ask: &R::Ask) -> Outcome<R::Answer> {
        let mut github = FakeGitHub::default();
        for open in &self.open {
            let of = github.open_in.entry(open.pr.repo.to_string()).or_default();
            of.push(open.clone());
        }
        let freshness = Freshness {
            looks: self.looks(),
            room: Arc::clone(&self.room),
            store: Arc::clone(self.folder.shared()),
            identify: Arc::new(Runs),
            home: Home::at(self.home.path()),
            id: StoreId::of(self.folder.root())?,
            processes: self.chats().processes,
            next: Bell::hung().0,
            pulls: Arc::new(OpenPulls::of(Arc::new(github))),
        };
        match freshness.handle(&CALLER, R::NAME, &to_raw_value(ask)?) {
            Reply::Answer(answer) => Ok(serde_json::from_str(answer.get())?),
            Reply::Refused(why) => Err(why.into()),
        }
    }

    /// The process `pid` runs `conversation` in the chat of `member`, in the state `status`.
    pub(crate) fn records(
        &self,
        pid: u32,
        (member, conversation): (&str, &str),
        status: &str,
    ) -> Outcome {
        let pid = i32::try_from(pid)?;
        let own = Pid(pid).read().ok_or("a process")?;
        let record = SessionRecord {
            pid: Some(pid),
            proc_start: Some(own.start().started),
            session_id: Some(conversation.to_owned()),
            host_session_id: Some(member.to_owned()),
            status: Some(status.to_owned()),
            cwd: Some("/work/dev".to_owned()),
            ..SessionRecord::default()
        };
        let records = Home::at(self.home.path()).claude_sessions();
        fs::create_dir_all(&records)?;
        let record = serde_json::to_vec(&record)?;
        fs::write(records.join(format!("{pid}.json")), record)?;
        Ok(())
    }

    /// The members' chats, as the daemon looks at them.
    pub(crate) fn chats(&self) -> LiveChats {
        let home = Home::at(self.home.path());
        let hearing =
            StoreHearing::of(&home, Arc::clone(&self.staff), Arc::new(SystemClock));
        let records = SessionRecords(home.claude_sessions());
        LiveChats {
            stirs: Stirs::of(records, || ()).expect("a listener"),
            looks: self.looks(),
            board: self.board.clone(),
            processes: ChatProcesses {
                hearing: Arc::new(hearing),
                home,
            },
            ringer: None,
        }
    }

    /// Its daemon's ringer, which starts with the wakes of `state`.
    fn ringer(&self, state: &RingState) -> Outcome<OwnRinger> {
        let home = Home::at(self.home.path());
        fs::create_dir_all(home.watcher())?;
        fs::write(RingState::file(&home), serde_json::to_vec(state)?)?;
        let build = Build::at(self.folder.suite().root().join("settings"));
        let daemon = Daemon::at(&build, home, Some(self.folder.root().to_owned()))?;
        let dues = Dues {
            room: Arc::clone(&self.room),
            staff: Arc::clone(&self.staff) as _,
            sleepers: Sleepers::of(Arc::clone(&self.room), Arc::new(self.looks())),
            clock: Arc::new(SystemClock),
        };
        let ringer = OwnRinger::of(&daemon.ringing(), &self.staff, dues);
        ringer.ok_or_else(|| "it does not ring".into())
    }

    pub(crate) fn roster(&self) -> Outcome<Arc<Roster>> {
        Ok(self.folder.store().reading().roster()?)
    }
}

/// Break: write down whatever conversation a member's program names, and the daemon exchanges one that is not the member's.
#[test]
fn a_member_is_written_down_for_the_conversation_that_its_processes_run() -> Outcome {
    let case = Case::open()?;
    assert_eq!(case.due(OTHER, true)?, None);
    assert_eq!(case.roster()?.running.get(DEV), None);
    assert_eq!(case.due(RUNS, true)?, None);
    let roster = case.roster()?;
    let running = roster.running.get(DEV).ok_or("it is not written down")?;
    assert_eq!(running.conversation, RUNS);
    Ok(())
}

/// Breaks: shorten at the size itself; keep a long conversation for an ask in hand; shorten one that was compacted since its last
/// call, again and again; or one of a role that names no size of its own.
#[test]
fn a_conversation_past_its_roles_size_is_shortened() -> Outcome {
    let case = Case::open()?;
    let sized = case.shortens_at_300_000()?;
    case.has_two_rows()?;
    let now = At::from(jiff::Timestamp::now());
    let call = Case::call;
    let holds = |lines: &str| case.holds(lines);
    let shortens = || case.asks::<ShortensRoute>(&RUNS.to_owned());
    assert!(!shortens()?, "it holds nothing yet");
    holds(&call(300_000))?;
    assert!(!shortens()?, "it is at the size");
    holds(&call(300_001))?;
    let id = case.room.read(Mailroom::next_id);
    let ask = format!(
        r#"{{"id":"{id}","at":"{now}","sender":"local_peer","name":"dry-peer","to":["{DEV}"],"address":"{DEV}","text":"Which base?","asks_back":true}}"#
    );
    case.room
        .add(vec![Record::Sent(serde_json::from_str(&ask)?)])?;
    assert!(shortens()?);
    assert!(!case.asks::<ShortensRoute>(&OTHER.to_owned())?);
    let boundary = r#"{"type":"system","subtype":"compact_boundary"}"#;
    holds(&format!("{}{boundary}\n", call(300_001)))?;
    assert!(!shortens()?, "it was compacted");
    holds(&format!("{}{boundary}\n{}", call(300_001), call(300_002)))?;
    assert!(shortens()?, "it grew again");
    let given = fs::read_to_string(&sized)?;
    fs::write(&sized, given.replacen("compact_at = 300000\n", "", 1))?;
    assert!(!shortens()?, "its role names no size");
    Ok(())
}

/// A member goes from its row to a review and back, in a conversation as long each time. Breaks: shorten the one of the review,
/// which has room for the whole change, or log that it is too long still; keep the one of the row, or the only one of a chat that nobody exchanges; sum up one
/// whose row has ended, which nobody goes on with; or take a review that is lent for its summary for the chat's own row.
#[test]
fn the_size_goes_by_what_the_conversation_is_for() -> Outcome {
    let case = Case::open()?;
    case.shortens_at_300_000()?;
    case.has_two_rows()?;
    case.holds(&Case::call(300_001))?;
    let shortens = || case.asks::<ShortensRoute>(&RUNS.to_owned());
    let reviews = || case.asks::<ReviewsRoute>(&RUNS.to_owned());
    let work = |row: &str| -> Outcome<Action> {
        Ok(format!("developer/work/{}/{row}", case.task).parse()?)
    };
    let knows = |actions: &[Action]| {
        case.logs(Change::Holds(Holds {
            at: BEGAN.parse()?,
            session: DEV.to_owned(),
            conversation: RUNS.to_owned(),
            actions: actions.to_vec(),
            begun: true,
            given: Vec::new(),
        }))
    };
    let too_long = || -> Outcome<bool> {
        let done = Shortened {
            conversation: RUNS.to_owned(),
            before: Some(700_000),
            after: Some(300_001),
            refused: None,
        };
        let (told, logged) = Warnings::during(|| case.asks::<ShortenedRoute>(&done));
        told?;
        Ok(logged.contains("still too long"))
    };
    let review = Action::review("developer", pull(URL).into());
    assert!(shortens()?, "it works on a row");
    assert!(too_long()?);
    knows(slice::from_ref(&review))?;
    assert!(!shortens()?, "it reviews");
    assert!(!too_long()?);
    assert!(reviews()?);
    knows(&[work("Page")?])?;
    assert!(shortens()?, "it is back at the row");
    assert!(!reviews()?);
    let lends = |actions: &[Action]| {
        case.logs(Change::Lent(Lent {
            at: At::from(jiff::Timestamp::now()),
            session: DEV.to_owned(),
            folder: "/dev".to_owned(),
            actions: actions.to_vec(),
        }))
    };
    lends(slice::from_ref(&review))?;
    assert!(reviews()?, "a review lies there for its summary");
    assert!(!case.asks::<ReviewsRoute>(&OTHER.to_owned())?);
    lends(&[])?;
    assert!(!reviews()?, "its own is back");
    knows(&[work("Gone")?])?;
    assert!(!shortens()?, "its row is over");
    knows(&[work("Gone")?, work("Wire")?])?;
    assert!(shortens()?, "one of two goes on");
    knows(slice::from_ref(&review))?;
    let exchange = case.folder.suite().root().join("settings/exchange.toml");
    fs::write(&exchange, "for = []\nbegins = \"begins.jsonl\"\n")?;
    assert!(shortens()?, "it has one conversation for all");
    assert!(!reviews()?);
    Ok(())
}

/// The exchange noted that it is under way, and a tick had claimed a wake before. Breaks: end the chat beside the wake, or
/// while no ringer is open that could tell; or refuse the end where another member is woken.
#[test]
fn a_chat_whose_member_is_being_woken_does_not_end() -> Outcome {
    let case = Case::open()?;
    let ends = |member: &str| -> Outcome<bool> {
        let waking = Waking {
            unread: Vec::new(),
            claude: RUNS.parse()?,
            empty: false,
            cwd: "/work".into(),
            held: false,
            held_at: None,
            pid: None,
            proc_start: None,
            at: None,
            stopped: false,
        };
        let state = RingState {
            wakes: BTreeMap::from([(member.parse()?, waking)]),
            ..RingState::default()
        };
        let chats = LiveChats {
            ringer: Some(case.ringer(&state)?.live()),
            ..case.chats()
        };
        Ok(chats.end(DEV).is_ok())
    };
    assert_eq!((ends(DEV)?, ends("local_other")?), (false, true));
    let unopened = LiveChats {
        ringer: Some(LiveRinger::default()),
        ..case.chats()
    };
    assert!(unopened.end(DEV).is_err(), "another ringer's may run");
    Ok(())
}

/// The member worked on a row, took the next one and has a review too. Breaks: answer the review first, and nothing starts the
/// chat again; wake a member at rest for its next row; keep it from the review that it still ends; move a chat that nobody
/// exchanges; or shorten a conversation that its chat is about to leave.
#[test]
fn a_next_row_goes_on_before_a_review() -> Outcome {
    for is_exchanged in [true, false] {
        let case = Case::open()?;
        if !is_exchanged {
            let exchange = case.folder.suite().root().join("settings/exchange.toml");
            fs::write(exchange, "for = []\nbegins = \"begins.jsonl\"\n")?;
        }
        let plan = "| row | owner | state |\n|---|---|---|\n\
                | **Page. one** | dry-developer (took; was free (developer)) | open |\n\
                | **Wire. two** | dry-developer (took; was free (developer)) | open |\n";
        fs::write(case.folder.root().join(&case.task).join("plan.md"), plan)?;
        case.runs()?;
        let Body::Taken(next) = takes("Wire") else {
            return Err("a take".into());
        };
        let next = Taken {
            leaves: Some(RUNS.to_owned()),
            ..*next
        };
        for body in [takes("Page"), next.into()] {
            case.folder.append(&case.task, &session(DEV), body, None)?;
        }
        case.has_seats("local_peer", &[jiff::Timestamp::now().into()])?;
        let due = case.due(RUNS, false)?;
        let is_due = matches!(due, Some(Over::Took(_)));
        assert_eq!(is_due, is_exchanged, "{due:?}");
        case.shortens_at_300_000()?;
        case.holds(&Case::call(300_001))?;
        let shortens = case.asks::<ShortensRoute>(&RUNS.to_owned())?;
        assert_eq!(shortens, !is_exchanged);
        let moves = || -> Outcome<Vec<String>> {
            let next = case.chats().next(&BTreeMap::new(), &|_| true)?.into_iter();
            Ok(next.map(|next| next.session).collect())
        };
        let moving: &[&str] = match is_exchanged {
            true => &[DEV],
            false => &[],
        };
        assert_eq!(moves()?, moving);
        let roster = case.roster()?;
        let now = jiff::Timestamp::now();
        let rest = (now, &StaffLimits::default());
        case.logs(roster.put_to_rest("dry-developer", "local_lead", "a test", rest)?)?;
        assert_eq!(moves()?, moving, "it ends its review");
        let due = case.due(RUNS, false)?;
        assert_eq!(due.is_some(), is_exchanged, "{due:?}");
    }
    Ok(())
}

/// Breaks: leave out a command from before a `/clear`, which the staff log alone tells of; or tell a member whose chat keeps its
/// conversation of one, but for a member at rest, which it wakes.
#[test]
fn a_member_hears_what_keeps_its_chat_where_that_is_exchanged() -> Outcome {
    for is_exchanged in [true, false] {
        let case = Case::open()?;
        if !is_exchanged {
            let exchange = case.folder.suite().root().join("settings/exchange.toml");
            fs::write(exchange, "for = []\nbegins = \"begins.jsonl\"\n")?;
        }
        for conversation in [OTHER, RUNS] {
            case.logs(Change::Began(Began {
                at: BEGAN.parse()?,
                session: DEV.to_owned(),
                conversation: conversation.to_owned(),
                empty: true,
            }))?;
        }
        case.records(process::id(), (DEV, RUNS), "busy")?;
        let kept = Home::at(case.home.path()).cache("co/long-run").join(OTHER);
        fs::create_dir_all(&kept)?;
        // This process stands for the chat's own.
        let mut running = Command::new("cat").stdin(Stdio::piped()).spawn()?;
        let start = jiff::Timestamp::now();
        let command =
            format!(r#"{{"command":"make all","folder":"/w","start":"{start}"}}"#);
        fs::write(kept.join("toolu_1"), command)?;
        let told = case.asks::<BehindRoute>(&());
        let roster = case.roster()?;
        let rest = (jiff::Timestamp::now(), &StaffLimits::default());
        let rest = roster.put_to_rest("dry-developer", "local_lead", "a test", rest)?;
        case.logs(rest)?;
        let at_rest = case.asks::<BehindRoute>(&());
        running.kill()?;
        running.wait()?;
        let at_rest = at_rest?.told(&[]).unwrap_or_default();
        assert!(
            at_rest.starts_with("You rest, ")
                && at_rest.contains("that no open request or owed answer of yours needs")
                && at_rest.contains("- `make all`, since "),
            "{at_rest}"
        );
        let told = told?.told(&[]).unwrap_or_default();
        assert_eq!(
            told.contains("- `make all`, since "),
            is_exchanged,
            "{told}"
        );
    }
    Ok(())
}

impl Case {
    /// The member has the rows `Page` and `Wire`, and its chat was given the first.
    pub(crate) fn has_two_rows(&self) -> Outcome {
        let row = |row: &str| {
            format!(
                "| **{row}. it** | dry-developer (took; was free (developer)) | {REPO}: src/page.ts | open |\n"
            )
        };
        let plan = format!(
            "| row | owner | files | state |\n|---|---|---|---|\n{}{}",
            row("Page"),
            row("Wire")
        );
        fs::write(self.folder.root().join(&self.task).join("plan.md"), plan)?;
        for body in [takes("Page"), takes("Wire")] {
            self.folder.append(&self.task, &session(DEV), body, None)?;
        }
        self.runs()
    }

    /// What the daemon answers an act on `row`.
    fn strange(&self, row: &str) -> Outcome<Option<Strange>> {
        let on = ActOn::work().rows(&self.task.parse()?, [&row.to_owned()]);
        Ok(self.asks::<StrangeRoute>(&on)?.elsewhere())
    }
}

/// Breaks: refuse what a member at rest does on a row, to which no take moves its chat; let it judge from there, though the chat
/// comes to its review; or refuse an act of a conversation that the staff log does not say
/// the chat runs.
#[test]
fn an_act_of_another_row_is_refused_only_where_its_take_moves_the_chat() -> Outcome {
    let case = Case::open()?;
    case.has_two_rows()?;
    case.records(process::id(), (DEV, RUNS), "busy")?;
    assert_eq!(case.strange("Page")?, None);
    let strange = case.strange("Wire")?.ok_or("it goes on here")?;
    assert_eq!(strange.stays, None, "{strange}");
    let take = format!("`co take {} Wire`", case.task);
    assert!(strange.to_string().contains(&take), "{strange}");

    let roster = case.roster()?;
    let rest = (jiff::Timestamp::now(), &StaffLimits::default());
    case.logs(roster.put_to_rest("dry-developer", "local_lead", "a test", rest)?)?;
    let strange = case.strange("Wire")?.ok_or("it is another row")?;
    let why = "It goes on here all the same, since a member at rest keeps its chat.";
    assert!(strange.to_string().ends_with(why), "{strange}");
    let peer = session("local_peer");
    case.folder.append(&case.task, &peer, linked(URL), None)?;
    let judges = ActOn::judges(pull(URL).into());
    let review = case.asks::<StrangeRoute>(&judges)?.elsewhere();
    let review = review.ok_or("a review is no row")?;
    assert_eq!(review.stays, None, "it still ends its reviews: {review}");

    case.logs(Change::Began(Began {
        at: jiff::Timestamp::now().into(),
        session: DEV.to_owned(),
        conversation: OTHER.to_owned(),
        empty: true,
    }))?;
    assert_eq!(case.strange("Wire")?, None, "asked from one that it left");
    Ok(())
}

/// Breaks: say of a chat whose conversation nobody told yet that all goes on in it; or say of one that keeps its conversation
/// for all it does, as a lead's, that nobody can tell, and each of its edits asks again.
#[test]
fn only_a_chat_that_can_be_exchanged_waits_for_its_conversation_to_be_told() -> Outcome {
    let case = Case::open()?;
    let set = "for = \"all\"\nbegins = \"begins.jsonl\"\n";
    fs::write(
        case.folder.suite().root().join("settings/exchange.toml"),
        set,
    )?;
    let on = ActOn::work().rows(&case.task.parse()?, [&"Page".to_owned()]);
    let goes_on = || -> Outcome<GoesOn<Piece>> {
        Ok(case.asks::<StrangeRoute>(&on)?.map(|strange| strange.to))
    };
    assert_eq!(goes_on()?, GoesOn::Unknown);
    case.logs(Change::Hired {
        at: BEGAN.parse()?,
        session: DEV.to_owned(),
        name: "dry-developer".to_owned(),
        role: "team-lead".to_owned(),
        harness: "claude".to_owned(),
    })?;
    assert_eq!(goes_on()?, GoesOn::Here);
    Ok(())
}

/// Breaks: take a branch without a request for the chat's own; leave the branch unread, and a push of another row goes out;
/// take a fork's branch of the same name for the repository's own; or ask for a seat first, and a verdict without one is given
/// over the memory of a row.
#[test]
fn a_branch_and_a_verdict_are_of_the_piece_of_their_request() -> Outcome {
    let mut case = Case::open()?;
    case.has_two_rows()?;
    case.records(process::id(), (DEV, RUNS), "busy")?;
    let wire = "https://github.com/acme/shop/pull/12";
    let row = PrRow {
        url: pull(wire).into(),
        row: "Wire".to_owned(),
        beside: Vec::new(),
    };
    for body in [linked(wire), row.into()] {
        case.folder.append(&case.task, &session(DEV), body, None)?;
    }
    let repo = pull(wire).repo;
    let on = ActOn {
        branches: vec![(repo, "wire".to_owned())],
        ..ActOn::work()
    };
    let open = |fork: bool| OpenPull {
        pr: pull(wire),
        title: "Wire".to_owned(),
        body: String::new(),
        draft: true,
        opened: jiff::Timestamp::now().into(),
        branch: "wire".to_owned(),
        base: "main".to_owned(),
        fork,
        ours: false,
        lines: 1,
        files: Vec::new(),
        commits: Vec::new(),
    };
    let wire = format!("{}/Wire", case.task).parse()?;
    for (requests, whose) in [
        (Vec::new(), GoesOn::Unknown),
        (vec![open(true)], GoesOn::Unknown),
        (vec![open(false)], GoesOn::Elsewhere(Piece::Row(wire))),
    ] {
        case.open = requests;
        let told = case.asks::<StrangeRoute>(&on)?;
        assert_eq!(told.map(|strange| strange.to), whose);
    }

    // Its author would judge it from the work.
    let peer = session("local_peer");
    case.folder.append(&case.task, &peer, linked(URL), None)?;
    let judges = ActOn::judges(pull(URL).into());
    let strange = case.asks::<StrangeRoute>(&judges)?.elsewhere();
    let to = strange.map(|strange| strange.to);
    assert_eq!(to, Some(Piece::Review(pull(URL).into())));
    Ok(())
}

/// Breaks: offer a question to a chat that is not exchanged, or to one that has a question open, whose place it would lose; or
/// keep one from a chat that is free.
#[test]
fn a_question_goes_to_the_chat_that_is_free_for_it() -> Outcome {
    let case = Case::open()?;
    case.runs()?;
    case.board.show(BTreeMap::new(), BTreeMap::new());
    let research = |name: &str| format!("developer/research/{}/{name}", case.task);
    let asks = |name: &str| -> Outcome {
        let id = case.room.read(Mailroom::next_id);
        let (at, to) = (At::from(jiff::Timestamp::now()), research(name));
        let ask = format!(
            r#"{{"id":"{id}","at":"{at}","sender":"local_peer","name":"dry-peer","to":["{to}"],"address":"{to}","text":"Which base?","asks_back":true}}"#
        );
        case.room
            .add(vec![Record::Sent(serde_json::from_str(&ask)?)])?;
        Ok(())
    };
    let runs = |runners: Runners| {
        let file = "staff/events.jsonl".into();
        case.room.run(runners, Some(LogEnd { file, end: 0 }));
    };
    let next = || -> Outcome<Vec<(String, String)>> {
        let next = case.chats().next(&BTreeMap::new(), &|_| true)?.into_iter();
        Ok(next
            .map(|next| (next.session, next.action.to_string()))
            .collect())
    };
    runs(Runners::default());
    asks("Page")?;
    let exchange = case.folder.suite().root().join("settings/exchange.toml");
    let set = fs::read_to_string(&exchange)?;
    fs::write(&exchange, "for = []\nbegins = \"begins.jsonl\"\n")?;
    assert_eq!(next()?, [], "its chat is not exchanged");
    fs::write(&exchange, set)?;
    assert_eq!(next()?, [(DEV.to_owned(), research("Page"))]);

    let page: Action = research("Page").parse()?;
    case.logs(Change::Holds(Holds {
        at: jiff::Timestamp::now().into(),
        session: DEV.to_owned(),
        conversation: RUNS.to_owned(),
        actions: vec![page.clone()],
        begun: true,
        given: Vec::new(),
    }))?;
    let mut runners = Runners::default();
    runners.runs(page, DEV);
    runs(runners);
    asks("Wire")?;
    let wire: Action = research("Wire").parse()?;
    let askers = ["local_peer".to_owned()].into();
    let asked = AskedResearch {
        action: wire,
        askers,
    };
    assert_eq!(case.looks().unrun_research(), [asked]);
    assert_eq!(next()?, [], "it has an open question");
    Ok(())
}

/// Break: leave a chat out while its turn runs, and the exchange looks again after ten minutes, not one.
#[test]
fn a_review_that_goes_on_elsewhere_is_named_while_the_turn_runs() -> Outcome {
    let case = Case::open()?;
    case.runs()?;
    case.has_seats("local_peer", &[jiff::Timestamp::now().into()])?;
    for status in ["idle", "busy"] {
        case.records(process::id(), (DEV, RUNS), status)?;
        let chats = case.chats();
        let next = chats.next(&BTreeMap::new(), &|_| true)?;
        let named: Vec<&str> = next.iter().map(|next| &*next.session).collect();
        assert_eq!(named, [DEV], "{status}");
        let is_kept = chats.keeps(DEV)?.is_some();
        assert_eq!(is_kept, status == "busy", "{status}");
    }
    Ok(())
}

/// Break: name what keeps a chat and await nothing, and the end of its turn waits for the timer.
#[test]
fn the_end_of_the_turn_that_keeps_a_chat_rings_with_no_second_look() -> Outcome {
    let case = Case::open()?;
    let (bell, rung) = Bell::hung();
    let mut news = rung.taken().ok_or("a bell")?;
    let records = SessionRecords(Home::at(case.home.path()).claude_sessions());
    let chats = LiveChats {
        stirs: Stirs::of(records, move || bell.ring())?,
        ..case.chats()
    };
    case.records(process::id(), (DEV, RUNS), "busy")?;
    assert!(chats.keeps(DEV)?.is_some());
    case.records(process::id(), (DEV, RUNS), "idle")?;
    news.wait()?;
    Ok(())
}

/// Breaks: open a review in the chat of a member with a row in hand, that is not exchanged or that has a review; take one whose turn
/// runs for one that can go now, or for none that can go as that ends; or pass over who only waits for others.
#[test]
fn a_review_opens_in_the_chat_of_who_has_nothing_in_hand() -> Outcome {
    let plan = |state: &str| {
        format!(
            "| row | owner | after | state |\n|---|---|---|---|\n\
             | **Page. one** | dry-developer (took; was free (developer)) | {state} |\n\
             | **Menu. three** | dry-developer (took; was free (developer)) | {state} |\n\
             | **Wire. two** | free (developer) | | open |\n"
        )
    };
    for (name, row, status, goes_now, goes_then) in [
        ("it rests", "Wire | open", "idle", true, true),
        ("its turn runs", "Wire | open", "busy", false, true),
        ("it has a row in hand", "| open", "idle", false, false),
    ] {
        let case = Case::open()?;
        fs::write(
            case.folder.root().join(&case.task).join("plan.md"),
            plan(row),
        )?;
        case.runs()?;
        // Its linked request names no row, and counts for one of them.
        for row in ["Page", "Menu"] {
            case.folder
                .append(&case.task, &session(DEV), takes(row), None)?;
        }
        case.records(process::id(), (DEV, RUNS), status)?;
        let chats = case.chats();
        let idle = IdleChats {
            looks: chats.looks,
            processes: chats.processes,
            stirs: chats.stirs,
        };
        let look = || -> Outcome<(bool, bool)> {
            let roster = case.roster()?;
            let now = idle.idle(&roster)?.free.contains(DEV);
            Ok((now, idle.ends(&roster, DEV)?))
        };
        assert_eq!(look()?, (goes_now, goes_then), "{name}");
        case.has_seats("local_peer", &[jiff::Timestamp::now().into()])?;
        assert_eq!(look()?, (false, false), "{name}, and it has a review");
    }
    Ok(())
}

/// Break: name a row to a member whose chat is on its way to a review, and the turn that goes on for it keeps the chat.
#[test]
fn a_member_on_its_way_to_a_review_hears_of_no_next_row() -> Outcome {
    let case = Case::open()?;
    let plan = "| row | owner | after | points | state |\n|---|---|---|---|---|\n\
         | **Page. one** | dry-developer (took; was free (developer)) | Wire | 1 | open |\n\
         | **Menu. three** | dry-developer (took; was free (developer)) | Wire | 1 | open |\n\
         | **Wire. two** | free (developer) | | 1 | open |\n";
    fs::write(case.folder.root().join(&case.task).join("plan.md"), plan)?;
    case.runs()?;
    // Its linked request names no row, and counts for one of them.
    for row in ["Page", "Menu"] {
        case.folder
            .append(&case.task, &session(DEV), takes(row), None)?;
    }
    let next = || -> Outcome<Option<String>> {
        let pieces = Pieces {
            looks: case.looks(),
            store: Arc::clone(case.folder.shared()),
            moving: Moving {
                room: Arc::clone(&case.room),
                runs: Arc::new(OwnRuns::of(Home::at(case.home.path()))),
            },
            identify: Arc::new(Runs),
            on_the_way: Mutex::default(),
        };
        let ask = to_raw_value(&PieceAsk::Ended)?;
        match pieces.handle(&CALLER, PieceRoute::NAME, &ask) {
            Reply::Answer(answer) => {
                let piece: <PieceRoute as Route>::Answer =
                    serde_json::from_str(answer.get())?;
                Ok(piece.map(|piece| piece.named.row))
            }
            Reply::Refused(why) => Err(why.into()),
        }
    };
    assert_eq!(next()?.as_deref(), Some("Wire"));
    case.has_seats("local_peer", &[jiff::Timestamp::now().into()])?;
    assert_eq!(next()?, None);
    Ok(())
}

/// Break: let the duty go on before it is known who works on what, and it offers a row to workers then.
#[test]
fn a_row_that_nobody_took_waits_until_it_is_known_who_works_on_what() -> Outcome {
    let case = Case::open()?;
    case.runs()?;
    let sends = case.seat_takes()?.sends;
    assert!(sends.waits_for_runners()?);
    let mut duty = case.daemon.left_free(&case.room, &case.staff);
    assert_eq!(case.duties(sends).turn(&mut duty), Passed::Unheard);
    Ok(())
}

/// Break: let the duty wait until it is known who works on what, and the lists stay as they were.
#[test]
fn the_lists_of_the_lock_are_written_before_it_is_known_who_works_on_what() -> Outcome {
    let case = Case::open()?;
    case.runs()?;
    let sends = case.seat_takes()?.sends;
    assert!(sends.waits_for_runners()?);
    let build = case.home.path().join("build");
    fs::create_dir_all(&build)?;
    let table = "[lock]\non = true\nwho = { only = [\"developer\"] }\nplaces = []\n";
    fs::write(build.join("shell.toml"), table)?;
    let mut duty = LockedSessions {
        build,
        home: Home::at(case.home.path()),
        staff: Arc::clone(&case.staff),
    };
    let duties = case.duties(sends);
    assert_eq!(duties.turn(&mut duty), Passed::Told(Vec::new()));
    let list = case.home.path().join(".local/state/co/lock/sessions");
    let listed = fs::read_to_string(list)?;
    assert!(listed.lines().any(|session| session == DEV), "{listed}");
    Ok(())
}
