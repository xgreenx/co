//! msg.wait's hearing over a company on disk, the owner's hold, the
//! quiet window of a member's roles, a person's stop in its transcript, and a watcher's wake of it; and the members'
//! transcripts and rows the daemon's safeguard stops duty reads over the same company.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    error::Error,
    fs::{
        self,
        File,
        OpenOptions,
    },
    io::{
        self,
        BufRead as _,
        BufReader,
        Read as _,
        Write as _,
    },
    os::unix::fs::{
        FileExt,
        symlink,
    },
    path::{
        Path,
        PathBuf,
    },
    process::{
        Child,
        ChildStdout,
        Command,
        Stdio,
    },
    sync::{
        Arc,
        LazyLock,
        mpsc,
    },
    thread,
    time::Duration,
};

use co_cli::cmd::{
    daemon::{
        closedplaces::Walk,
        exchanging::ChatProcesses,
        gaps::LockGaps,
        hearing::StoreHearing,
        locked::LockedSessions,
        staffed::StoreStaffed,
    },
    hook::longrun::InBackground,
    msg::{
        ANSWER,
        ring::Machine,
    },
};
use co_command::lock::{
    LockFolder,
    LockedPath,
};
use co_core::{
    At,
    Build,
    FormerName,
    Home,
    Joined,
    Own,
    Pid,
    Proc,
    Refusal,
    SessionRecord,
    StaffLimits,
    SystemClock,
    TEAM_LEAD,
    company::OWNER,
    daemon::StoreId,
};
use co_fixtures::{
    company_session,
    settings::{
        off,
        settings,
    },
    staff::{
        held,
        hired,
    },
    tasks::{
        TaskFolder,
        session,
    },
    transcript::StopMark,
};
use co_messages::{
    envelope::Received,
    members::KeptStaff,
    messages::{
        HELD,
        HoldWords as _,
        LIFTED,
        PANEL,
        WATCHER,
        record::{
            MessageId,
            Sent,
        },
    },
    msg::{
        held::Present,
        wait::Hearing,
    },
};
use co_session::conversation::Reads;
use co_store::{
    action::Action,
    assignments::Room,
    exchanges::Exchanges,
    log::LogRow as _,
    roster::{
        Began,
        Change,
        Except,
        Roster,
    },
    store::Store,
};
use co_watch::{
    cacheends::Idling as _,
    conversations::exchange::{
        Chats,
        Exchange,
        Kept,
        Next,
        Told,
    },
    duty::{
        Duty as _,
        news::Bell,
    },
    ring::{
        Processes as _,
        RingState,
        Waking,
    },
    safeguards::{
        Row,
        Staffed,
    },
    state::StateFile,
};
use jiff::{
    SignedDuration,
    Timestamp,
};
use nix::{
    sys::{
        stat::{
            Mode,
            utimes,
        },
        time::TimeVal,
    },
    unistd::mkfifo,
};
use tempfile::TempDir;

use crate::wholeway::Unopened;

const MANAGER: &str = "local_mgr";
const DEV: &str = "local_dev";
/// The Claude conversation the developer's session runs.
const CLAUDE: &str = "7d0c1f9e-5b2a-4c3d-8e4f-a1b2c3d4e5f6";
/// The Claude conversation the manager's session runs.
const MANAGER_CLAUDE: &str = "1a2b3c4d-5e6f-4a7b-8c9d-0e1f2a3b4c5d";
/// The test that runs as a live claude: [`a_claude_asleep`].
const ASLEEP: &str = "hearing::a_claude_asleep";
/// What [`a_claude_asleep`] prints once it runs.
const RUNS: &str = "co-hearing-test: runs";
/// The line that has it start a command.
const STARTS: &str = "start";
/// Before the line of a command that it starts by a shell, as Claude Code does; the command says [`RUNS`] itself.
const EVALS: &str = "eval ";
/// The test that runs as a wait for messages: [`a_wait_recorded`].
const WAITING: &str = "hearing::a_wait_recorded";
/// The variable that names the record of [`a_wait_recorded`].
const RECORD: &str = "CO_HEARING_TEST_RECORD";
/// A line of an ordinary turn, which holds no marker.
const TURN: &str = r#"{"type":"user","uuid":"2b3c4d5e-6f7a-4b8c-9d0e-1f2a3b4c5d6e","timestamp":"2026-12-17T10:45:00.000Z","isSidechain":false,"message":{"content":[{"type":"text","text":"go on"}]}}"#;
static HIRED: LazyLock<[String; 2]> = LazyLock::new(|| {
    [
        hired("2026-12-17T10:33:00+00:00", MANAGER, "manager", "manager"),
        hired("2026-12-17T10:33:00+00:00", DEV, "dev-1", "developer"),
    ]
});
static HOLD: LazyLock<String> =
    LazyLock::new(|| held("2026-12-17T10:40:01.482113+00:00", "u-1", "stop all"));

/// A company of a manager and a developer in a home of its own, and the hearing over it.
pub(crate) struct Company {
    home: TempDir,
}

impl Company {
    fn new() -> Company {
        let home = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let company = Company { home };
        company.roster(&[&HIRED[0], &HIRED[1]]);
        company
    }

    /// A message from `sender` to the developer, as the log holds it.
    pub(crate) fn sent(sender: &str, text: &str) -> Sent {
        Sent {
            id: "M-0001".parse().unwrap_or_else(|e| panic!("{e}")),
            at: "2026-12-17T10:50:00+00:00"
                .parse()
                .unwrap_or_else(|e| panic!("{e}")),
            sender: sender.to_owned(),
            name: String::new(),
            to: vec![DEV.to_owned()],
            address: "dev-1".to_owned(),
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

    /// Whether `sent` reaches the developer now.
    fn hears(hearing: &StoreHearing, sent: &Sent) -> bool {
        let member = DEV.parse().expect("a session");
        hearing.look().heard(&member, sent)
    }

    fn path(&self, under: &str) -> PathBuf {
        self.home.path().join(under)
    }

    fn write(path: &Path, text: &str) {
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder).unwrap_or_else(|e| panic!("{e}"));
        }
        fs::write(path, text).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    }

    /// The roster's log.
    fn roster(&self, lines: &[&str]) {
        Company::write(
            &self.path("tasks/staff/events.jsonl"),
            &(lines.join("\n") + "\n"),
        );
    }

    fn hearing(&self) -> StoreHearing {
        let store = Arc::new(Store::folder(self.path("tasks")));
        StoreHearing::of(
            &Home::at(self.home.path()),
            Arc::new(KeptStaff::of(Arc::clone(store.reading()))),
            Arc::new(SystemClock),
        )
    }

    /// The members and rows the safeguard stops duty reads over the company.
    fn staffed(&self) -> StoreStaffed {
        let store = Arc::new(Store::folder(self.path("tasks")));
        StoreStaffed::of(
            &Home::at(self.home.path()),
            Arc::new(KeptStaff::of(Arc::clone(store.reading()))),
            settings(StaffLimits::default()),
            Arc::clone(store.reading()),
        )
    }

    /// Claude Code's record of a claude, `~/.claude/sessions/<pid>.json`.
    fn record(&self, pid: u32, record: &SessionRecord) {
        let record = serde_json::to_string(record).unwrap_or_else(|e| panic!("{e}"));
        Company::write(&self.path(&format!(".claude/sessions/{pid}.json")), &record);
    }

    /// The developer's conversation, ended `ago` by a person's stop.
    fn stop(&self, ago: Duration) {
        self.conversation(&format!("{}\n", Company::marker(ago)));
    }

    /// The developer's current conversation, holding `text`, and its record; the transcript's path.
    fn conversation(&self, text: &str) -> PathBuf {
        let record = SessionRecord {
            session_id: Some(CLAUDE.to_owned()),
            host_session_id: Some(DEV.to_owned()),
            updated_at: Some(1),
            ..SessionRecord::default()
        };
        self.record(1, &record);
        let transcript = self.path(&format!(".claude/projects/-dev/{CLAUDE}.jsonl"));
        Company::write(&transcript, text);
        transcript
    }

    /// A person's stop `ago`: the marker Claude Code writes when a turn is cut, without its newline.
    fn marker(ago: Duration) -> String {
        let at = Timestamp::now()
            - SignedDuration::try_from(ago).unwrap_or_else(|e| panic!("{e}"));
        StopMark::at(at).to_string()
    }

    /// The manager's current conversation, one ordinary turn in a project folder of its own, and its record.
    fn manager_turn(&self) {
        let record = SessionRecord {
            session_id: Some(MANAGER_CLAUDE.to_owned()),
            host_session_id: Some(MANAGER.to_owned()),
            updated_at: Some(1),
            ..SessionRecord::default()
        };
        self.record(2, &record);
        Company::write(
            &self.path(&format!(".claude/projects/-mgr/{MANAGER_CLAUDE}.jsonl")),
            &format!("{TURN}\n"),
        );
    }

    /// A live claude of the developer's, started with `env`, and its record: this test binary running
    /// [`a_claude_asleep`]. A macOS platform binary such as `/bin/sleep` hides its environment from every reader.
    fn claude(&self, env: &[(&str, &str)]) -> Running {
        let mut command =
            Command::new(std::env::current_exe().unwrap_or_else(|e| panic!("{e}")));
        command
            .args([ASLEEP, "--exact", "--ignored", "--nocapture"])
            .env_remove("CLAUDECODE")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped());
        for (name, value) in env {
            command.env(name, value);
        }
        let mut child = command.spawn().unwrap_or_else(|e| panic!("{e}"));
        let pid = child.id();
        let raw = i32::try_from(pid).unwrap_or_else(|e| panic!("{e}"));
        // Until it runs past exec, the process shows this one's arguments and environment.
        let said = child.stdout.take().map(BufReader::new);
        let mut running = Running(child, said);
        running.says_so();
        let shown = Pid(raw).read().filter(|shown| shown.env.is_some());
        let shown =
            shown.unwrap_or_else(|| panic!("the claude {pid} shows no environment"));
        let record = SessionRecord {
            pid: Some(raw),
            proc_start: Some(shown.start().started),
            session_id: Some(CLAUDE.to_owned()),
            host_session_id: Some(DEV.to_owned()),
            ..SessionRecord::default()
        };
        self.record(pid, &record);
        running
    }
}

/// A claude this test started, ended when dropped.
struct Running(Child, Option<BufReader<ChildStdout>>);

impl Running {
    /// A process whose output nobody reads.
    fn of(child: Child) -> Running {
        Running(child, None)
    }

    /// Waits until it says that it runs, or did what it was told.
    fn says_so(&mut self) {
        let said = self.1.as_mut().unwrap_or_else(|| panic!("its output"));
        let mut lines = said.by_ref().lines().map_while(Result::ok);
        let says = lines.any(|line| line.ends_with(RUNS));
        assert!(says, "the claude {} ended before it said so", self.0.id());
    }

    /// Closes its input and waits for the end of what it started: that lives until then, and has its output open.
    fn ends(mut self) {
        drop(self.0.stdin.take());
        if let Some(said) = &mut self.1 {
            io::copy(said, &mut io::sink()).unwrap_or_else(|e| panic!("{e}"));
        }
    }

    /// Has it do what `line` says.
    fn told(&mut self, line: &str) {
        let input = self.0.stdin.as_mut().unwrap_or_else(|| panic!("its input"));
        writeln!(input, "{line}").unwrap_or_else(|e| panic!("{e}"));
        self.says_so();
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Two named pipes beside a member's transcript, which hold a read of its folder: the read opens each in turn, and an
/// open for reading waits until the test opens the pipe for writing. Each is dated before co began reading
/// transcripts, so the read takes nothing from it once open.
struct Held {
    first: PathBuf,
    second: PathBuf,
    opened: Vec<File>,
}

impl Held {
    /// The pipes, in `folder` after the transcript there.
    fn beside(folder: &Path) -> Held {
        let held = Held {
            first: folder.join("held-1.jsonl"),
            second: folder.join("held-2.jsonl"),
            opened: Vec::new(),
        };
        let old = TimeVal::new(1_767_225_600, 0);
        for pipe in [&held.first, &held.second] {
            mkfifo(pipe, Mode::S_IRUSR | Mode::S_IWUSR)
                .unwrap_or_else(|e| panic!("{}: {e}", pipe.display()));
            utimes(pipe, &old, &old)
                .unwrap_or_else(|e| panic!("{}: {e}", pipe.display()));
        }
        held
    }

    /// Returns once a read has opened the first pipe: it is then inside the folder, and waits at the second.
    fn entered(&mut self) {
        self.opened.push(Held::open(&self.first));
    }

    /// Lets the read past the second pipe.
    fn release(&mut self) {
        self.opened.push(Held::open(&self.second));
    }

    fn open(pipe: &Path) -> File {
        OpenOptions::new()
            .write(true)
            .open(pipe)
            .unwrap_or_else(|e| panic!("{}: {e}", pipe.display()))
    }
}

#[test]
fn under_a_hold_only_the_owner_the_managers_and_the_watchers_word_of_it_are_heard() {
    let company = Company::new();
    company.roster(&[&HIRED[0], &HIRED[1], &HOLD]);
    let hearing = company.hearing();
    assert!(Company::hears(
        &hearing,
        &Company::sent("W-0001", "is the oven off?")
    ));
    assert!(Company::hears(
        &hearing,
        &Company::sent(MANAGER, "merge it")
    ));
    assert!(Company::hears(&hearing, &Company::sent(WATCHER, &HELD)));
    assert!(!Company::hears(
        &hearing,
        &Company::sent(WATCHER, "a PR moved")
    ));
    assert!(!Company::hears(
        &hearing,
        &Company::sent(DEV, "a review, please")
    ));
}

/// Breaks: keep the owner's word, or the watcher's of a hold of either kind or of rows that go on under it, from a chat that holds
/// a lent conversation; or let a message of its member's own through.
#[test]
fn a_lent_chat_hears_the_owner_and_nothing_of_its_member_s() {
    let company = Company::new();
    let lent = r#"{"v": 1, "kind": "lent", "at": "2026-12-17T10:00:00+00:00", "session": "local_dev", "folder": "/dev", "actions": ["developer/work/T-0001/Menu"]}"#;
    company.roster(&[&HIRED[0], &HIRED[1], lent]);
    let hearing = company.hearing();
    let menu = Except::from(["T-0001/Menu".to_owned()]);
    let heard = [
        ("W-0001", "is the oven off?"),
        (WATCHER, &*HELD),
        (WATCHER, &menu.held_but()),
        (WATCHER, &menu.let_go()),
        (WATCHER, "a PR moved"),
        (MANAGER, "merge it"),
    ]
    .map(|(sender, text)| Company::hears(&hearing, &Company::sent(sender, text)));
    assert_eq!(heard, [true, true, true, true, false, false]);
}

/// The owner's hold reaches a hearing at its next look, with no earlier read of the roster left to age out. Break: the
/// hearing keeping one read of the members and the roster for 5 s.
#[test]
fn a_hold_appended_since_the_last_look_is_heard_at_once() {
    let company = Company::new();
    let hearing = company.hearing();
    assert!(Company::hears(
        &hearing,
        &Company::sent(DEV, "a review, please")
    ));
    company.roster(&[&HIRED[0], &HIRED[1], &HOLD]);
    assert!(!Company::hears(
        &hearing,
        &Company::sent(DEV, "a review, please")
    ));
}

#[test]
fn a_manager_waits_out_its_quiet_window_and_every_other_member_none() {
    let company = Company::new();
    let hearing = company.hearing();
    assert_eq!(
        hearing.look().quiet(&company_session(MANAGER)),
        Duration::from_secs(300)
    );
    assert_eq!(hearing.look().quiet(&company_session(DEV)), Duration::ZERO);
}

#[test]
fn a_managers_line_the_owners_an_answer_and_the_word_of_a_hold_end_the_window_at_once() {
    let company = Company::new();
    let hearing = company.hearing();
    assert!(hearing.look().rushes(&Company::sent(MANAGER, "merge it")));
    assert!(
        hearing
            .look()
            .rushes(&Company::sent(&PANEL, "what is next?"))
    );
    assert!(
        hearing
            .look()
            .rushes(&Company::sent("W-0001", "is the oven off?"))
    );
    assert!(hearing.look().rushes(&Company::sent(WATCHER, &HELD)));
    assert!(hearing.look().rushes(&Company::sent(WATCHER, &LIFTED)));
    let answer = Sent {
        answer: true,
        ..Company::sent(DEV, "the key is in place")
    };
    assert!(
        hearing.look().rushes(&answer),
        "an answer to the recipient's own ask"
    );
    let hand = Sent {
        reply: Some("M-0002".parse().unwrap_or_else(|e| panic!("{e}"))),
        ..Company::sent(DEV, "yours now")
    };
    assert!(
        !hearing.look().rushes(&hand),
        "a hand passes an ask on and answers none of the recipient's"
    );
    assert!(!hearing.look().rushes(&Company::sent(WATCHER, "a PR moved")));
    assert!(
        !hearing
            .look()
            .rushes(&Company::sent(DEV, "a review, please"))
    );
}

#[test]
fn a_persons_stop_in_the_members_conversation_keeps_it() {
    let company = Company::new();
    assert!(!company.hearing().look().kept(&company_session(DEV)));
    company.stop(Duration::from_secs(120));
    assert!(company.hearing().look().kept(&company_session(DEV)));
}

#[test]
fn a_members_stop_is_judged_while_another_members_transcript_read_is_held() {
    let company = Company::new();
    company.stop(Duration::from_secs(120));
    company.manager_turn();
    let mut held = Held::beside(&company.path(".claude/projects/-dev"));
    let hearing = Arc::new(company.hearing());
    let judging = thread::spawn({
        let hearing = Arc::clone(&hearing);
        move || hearing.look().stopped(&company_session(DEV))
    });
    held.entered();
    let (answers, answer) = mpsc::channel();
    let asking = thread::spawn({
        let hearing = Arc::clone(&hearing);
        move || answers.send(hearing.look().stopped(&company_session(MANAGER)))
    });
    let answered = answer.recv_timeout(ANSWER);
    held.release();
    let developer = judging
        .join()
        .unwrap_or_else(|_| panic!("the developer's judgement panicked"));
    let asked = asking
        .join()
        .unwrap_or_else(|_| panic!("the manager's judgement panicked"));
    assert_eq!(
        answered,
        Ok(false),
        "the manager's judgement waited for the developer's transcript read"
    );
    assert!(asked.is_ok());
    assert!(developer, "the developer's stop stands");
}

/// A restarted daemon's hearing, keeping the reads the daemon before it saved, reads a transcript only past the saved
/// place: a stop written over a line before that place stays unread, while a hearing with no reads finds it. Break:
/// the kept reads are dropped, and the restarted hearing reads the transcript from its start.
#[test]
fn a_kept_hearing_reads_no_byte_before_the_saved_place() {
    let company = Company::new();
    let marker = Company::marker(Duration::from_secs(120));
    let filler = format!(
        r#"{{"pad":"{}"}}"#,
        " ".repeat(marker.len() - r#"{"pad":""}"#.len())
    );
    let transcript = company.conversation(&format!("{filler}\n{TURN}\n"));
    let saved = company.path("transcript-reads");
    let before = company.hearing();
    assert!(
        !before.look().stopped(&company_session(DEV)),
        "no stop before the save"
    );
    before.save(&saved).unwrap_or_else(|e| panic!("{e}"));

    let file = OpenOptions::new()
        .write(true)
        .open(&transcript)
        .unwrap_or_else(|e| panic!("{e}"));
    file.write_all_at(marker.as_bytes(), 0)
        .unwrap_or_else(|e| panic!("{e}"));
    drop(file);
    let mut appending = OpenOptions::new()
        .append(true)
        .open(&transcript)
        .unwrap_or_else(|e| panic!("{e}"));
    appending
        .write_all(format!("{TURN}\n").as_bytes())
        .unwrap_or_else(|e| panic!("{e}"));
    drop(appending);

    let kept = company
        .hearing()
        .keeping(Reads::saved(&saved).unwrap_or_else(|e| panic!("{e}")));
    assert!(
        !kept.look().stopped(&company_session(DEV)),
        "the restarted hearing read the stop written before its saved place"
    );
    assert!(
        company.hearing().look().stopped(&company_session(DEV)),
        "a hearing with no reads finds the stop"
    );
}

#[test]
fn msg_stands_reads_a_persons_stop_as_its_line() {
    let company = Company::new();
    assert_eq!(company.hearing().stop_line(&company_session(DEV)), None);
    company.stop(Duration::from_secs(120));
    let line = company
        .hearing()
        .stop_line(&company_session(DEV))
        .unwrap_or_default();
    assert!(line.starts_with("a stop of yours at "), "{line}");
    assert!(
        line.ends_with(&format!(" stands (alone): wait for {OWNER}")),
        "{line}"
    );
}

#[test]
fn a_watchers_wake_of_the_member_keeps_it() {
    let company = Company::new();
    let _wake = company.claude(&[
        ("CO_WATCHER_WAKE", "1"),
        ("CLAUDE_CODE_HOST_SESSION_ID", DEV),
    ]);
    assert!(company.hearing().look().kept(&company_session(DEV)));
    assert!(!company.hearing().look().kept(&company_session(MANAGER)));
}

#[test]
fn a_claude_started_inside_a_wake_is_no_wake() {
    let company = Company::new();
    let _inside = company.claude(&[
        ("CO_WATCHER_WAKE", "1"),
        ("CLAUDE_CODE_HOST_SESSION_ID", DEV),
        ("CLAUDECODE", "1"),
    ]);
    assert!(!company.hearing().look().kept(&company_session(DEV)));
}

#[test]
fn a_store_that_does_not_read_hears_nothing_and_keeps_the_member() {
    let company = Company::new();
    company.roster(&["{\"v\": 1, \"kind\": \"hired\", \"at\": \"no time\"}"]);
    let hearing = company.hearing();
    assert!(!Company::hears(
        &hearing,
        &Company::sent(MANAGER, "merge it")
    ));
    assert!(hearing.look().kept(&company_session(DEV)));
    assert!(
        hearing.look().stopped(&company_session(DEV)),
        "a prompt fails closed (aud-1, M-78340)"
    );
    let line = hearing.stop_line(&company_session(DEV)).unwrap_or_default();
    assert!(
        line.starts_with("cannot tell whether a stop of yours stands: the store "),
        "{line}"
    );
    assert!(
        line.ends_with(&format!(" does not read; wait for {OWNER}")),
        "{line}"
    );
}

/// With no session records read, nobody can tell whether a stop stands or a wake runs, so the member is kept from its
/// mail, `msg.held` is refused, and the safeguard stops duty reads no transcript. Break: take the records for none.
#[test]
fn session_records_that_do_not_read_keep_the_member_and_are_told() {
    let company = Company::new();
    company.conversation(&format!("{TURN}\n"));
    let records = company.path(".claude/sessions");
    fs::remove_dir_all(&records).unwrap();
    Company::write(&records, "");
    let hearing = company.hearing();
    assert!(hearing.look().stopped(&company_session(DEV)));
    assert!(hearing.look().in_wake(&company_session(DEV)));
    let line = hearing.stop_line(&company_session(DEV)).unwrap_or_default();
    assert!(
        line.starts_with(
            "cannot tell whether a stop of yours stands: the session records in "
        ),
        "{line}"
    );
    assert!(Present::live(&hearing, &BTreeSet::from([DEV.to_owned()])).is_err());
    assert!(company.staffed().transcripts().is_empty());
}

/// What `msg.held` reaches the members by: a member a live claude runs for is live, one whose record names no running
/// process is not, and the ringer's state names the members a wake runs for.
#[test]
fn present_names_the_live_members_and_the_running_wakes() {
    let company = Company::new();
    let members: BTreeSet<String> = [MANAGER, DEV].map(str::to_owned).into();
    company.stop(Duration::from_secs(1));
    assert_eq!(
        Present::live(&company.hearing(), &members).ok(),
        Some(BTreeSet::new())
    );
    let _claude = company.claude(&[("CLAUDE_CODE_HOST_SESSION_ID", DEV)]);
    let live = Present::live(&company.hearing(), &members).ok();
    assert_eq!(live, Some([DEV.to_owned()].into()));
    assert_eq!(
        Present::wakes(&company.hearing()).ok(),
        Some(BTreeSet::new())
    );
    let waking = Waking {
        unread: vec!["M-0001".parse().unwrap()],
        claude: CLAUDE.parse().unwrap(),
        empty: false,
        cwd: "/w".into(),
        held: false,
        held_at: None,
        pid: None,
        proc_start: None,
        at: None,
        stopped: false,
    };
    let state = RingState {
        wakes: BTreeMap::from([(MANAGER.parse().unwrap(), waking)]),
        ..RingState::default()
    };
    let home = Home::at(company.home.path());
    fs::create_dir_all(home.watcher()).unwrap();
    let mut file: StateFile<RingState> = StateFile::open(RingState::file(&home)).unwrap();
    file.save(&state).unwrap();
    let waking = Present::wakes(&company.hearing()).ok();
    assert_eq!(waking, Some([MANAGER.to_owned()].into()));
}

/// Breaks: ask a chat in the middle of a turn, or one that stands at a question; ask one that a person stopped; or take a chat
/// without a process for one at work.
#[test]
fn a_chat_idles_that_runs_no_turn_and_that_nobody_stopped() {
    let company = Company::new();
    let idles = || {
        let idle = company.hearing().idle(&BTreeSet::from([DEV]));
        idle.unwrap_or_else(|e| panic!("{e}")).contains(DEV)
    };
    company.conversation(&format!("{TURN}\n"));
    assert!(idles());
    let claude = company.claude(&[("CLAUDE_CODE_HOST_SESSION_ID", DEV)]);
    let pid = claude.0.id();
    let raw = i32::try_from(pid).unwrap_or_else(|e| panic!("{e}"));
    let started = Pid(raw).read().map(|shown| shown.start().started);
    for (status, idle) in [("busy", false), ("waiting", false), ("idle", true)] {
        let record = SessionRecord {
            pid: Some(raw),
            proc_start: started.clone(),
            session_id: Some(CLAUDE.to_owned()),
            host_session_id: Some(DEV.to_owned()),
            status: Some(status.to_owned()),
            ..SessionRecord::default()
        };
        company.record(pid, &record);
        assert_eq!(idles(), idle, "{status}");
    }
    drop(claude);
    company.stop(Duration::from_secs(120));
    assert!(!idles());
}

/// The claude [`Company::claude`] starts: it says that it runs, then starts a command
/// below it at each line [`STARTS`], or the one that a line [`EVALS`] holds, and ends them all at any other, until the test ends it
/// or is gone.
#[test]
#[ignore = "Company::claude runs it, with the environment its test names"]
fn a_claude_asleep() {
    println!("{RUNS}");
    let mut commands = Vec::new();
    for line in io::stdin().lines() {
        let line = line.unwrap_or_else(|e| panic!("{e}"));
        if line == STARTS {
            // It ends with this process at the latest, whose end closes its input.
            let mut cat = Command::new("cat");
            let begun = cat.stdin(Stdio::piped()).stdout(Stdio::null()).spawn();
            commands.push(Running::of(begun.unwrap_or_else(|e| panic!("{e}"))));
        } else if let Some(ran) = line.strip_prefix(EVALS) {
            let ran = ran.replace('\'', r#"'"'"'"#);
            let mut shell = Command::new("sh");
            shell.args(["-c", &format!("eval '{ran}' && pwd")]);
            let begun = shell.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn();
            let mut begun = begun.unwrap_or_else(|e| panic!("{e}"));
            let said = begun.stdout.take().map(BufReader::new);
            let mut shell = Running(begun, said);
            shell.says_so();
            commands.push(shell);
        } else {
            commands.drain(..).for_each(Running::ends);
        }
        println!("{RUNS}");
    }
}

/// A wait for messages as `co msg wait` stands: it records itself at [`RECORD`] and runs until its input closes.
#[test]
#[ignore = "a_claude_asleep runs it, with the record its test names"]
fn a_wait_recorded() {
    let record = std::env::var(RECORD).unwrap_or_else(|e| panic!("{e}"));
    let held = Own::new(record).hold().unwrap_or_else(|e| panic!("{e}"));
    println!("{RUNS}");
    io::copy(&mut io::stdin(), &mut io::sink()).unwrap_or_else(|e| panic!("{e}"));
    drop(held);
}

/// Breaks: end a chat in which a turn or a command of its own runs, or a person typed or stopped it a moment ago; keep one for
/// good that nothing goes on in, that waits for its messages alone, or whose command a
/// member stopped; or say that an ended one is gone while its process runs.
#[test]
fn a_chat_is_kept_by_what_goes_on_in_it_and_ends_otherwise() -> Result<(), Box<dyn Error>>
{
    let company = Company::new();
    let transcript = company.conversation(&format!("{TURN}\n"));
    let chat = ChatProcesses {
        hearing: Arc::new(company.hearing()),
        home: Home::at(company.home.path()),
    };
    assert!(!chat.runs(DEV)?);
    let mut running = company.claude(&[]);
    let pid = running.0.id();
    let record = company.path(&format!(".claude/sessions/{pid}.json"));
    let own: SessionRecord = serde_json::from_slice(&fs::read(&record)?)?;
    let status = |status: &str| {
        let status = Some(status.to_owned());
        let record = SessionRecord {
            status,
            ..own.clone()
        };
        company.record(pid, &record);
    };
    let keeps = || {
        chat.keeps(DEV)
            .map(|why| why.map_or(String::new(), |why| why.to_string()))
    };
    status("busy");
    assert_eq!(keeps()?, "a turn runs in it");
    assert!(chat.end(DEV).is_err() && chat.runs(DEV)?);
    status("idle");
    assert_eq!(keeps()?, "");

    let minutes = |ago: i64| Timestamp::now() - SignedDuration::from_mins(ago);
    let typed = |ago: i64| {
        let at = minutes(ago);
        format!(
            r#"{{"type":"user","uuid":"2b3c4d5e-6f7a-4b8c-9d0e-1f2a3b4c5d6f","timestamp":"{at:.3}","isSidechain":false,"origin":{{"kind":"human"}},"message":{{"role":"user","content":"which row is yours?"}}}}"#
        ) + "\n"
    };
    fs::write(&transcript, typed(9))?;
    assert_eq!(keeps()?, "a person typed in it a moment ago");
    fs::write(&transcript, typed(11))?;
    assert_eq!(keeps()?, "");
    fs::write(
        &transcript,
        format!("{}\n", Company::marker(Duration::from_secs(1))),
    )?;
    assert_ne!(keeps()?, "", "a person's stop");
    fs::write(&transcript, typed(11))?;

    running.told(STARTS);
    let began = Timestamp::now();
    let started = |command: &str, at: Timestamp| {
        let kept = company.path(&format!(".cache/co/long-run/{CLAUDE}/toolu_1"));
        Company::write(
            &kept,
            &format!(r#"{{"command":"{command}","folder":"/w","start":"{at}"}}"#),
        );
    };
    for wait in [
        "/c/bin/co msg wait",
        "cd /c && bin/co msg wait < /dev/null",
        "cd /c; bin/co msg wait --stop; exec bin/co msg wait",
    ] {
        started(wait, began);
        assert_eq!(keeps()?, "", "{wait}");
    }
    for more in [
        "make all; co msg wait",
        "co msg wait && make all",
        "co msg wait --stop",
        "co msg send dev-2 wait",
        "sh co msg wait",
        "make all",
    ] {
        started(more, began);
        assert_eq!(keeps()?, "a command runs in its background", "{more}");
    }
    started("make all", began - SignedDuration::from_mins(1));
    assert_eq!(keeps()?, "", "the process that runs is another command's");
    started("make all", began);
    running.told("end");
    assert_eq!(
        keeps()?,
        "",
        "it ended, and no line of the transcript says so"
    );

    chat.end(DEV)?;
    assert!(!chat.runs(DEV)?);
    Ok(())
}

/// Breaks: end a chat over a command from before a `/clear`; name a command that ended; or name one without the task that stops
/// it, where that is kept.
#[test]
fn what_runs_in_the_background_of_a_chat_is_named_until_it_ends()
-> Result<(), Box<dyn Error>> {
    const BEFORE: &str = "3c4d5e6f-7a8b-4c9d-8e0f-1a2b3c4d5e6f";
    let company = Company::new();
    let chat = ChatProcesses {
        hearing: Arc::new(company.hearing()),
        home: Home::at(company.home.path()),
    };
    let mut running = company.claude(&[]);
    let pid = running.0.id();
    let record = company.path(&format!(".claude/sessions/{pid}.json"));
    let own: SessionRecord = serde_json::from_slice(&fs::read(&record)?)?;
    let cleared = SessionRecord {
        former_names: vec![FormerName {
            session_id: Some(BEFORE.to_owned()),
        }],
        ..own
    };
    company.record(pid, &cleared);
    running.told(STARTS);
    let began = Timestamp::now();
    for (conversation, command, at, task) in [
        (BEFORE, "make cleared", began, r#","task":"b1""#),
        (
            CLAUDE,
            "make over",
            began - SignedDuration::from_mins(1),
            "",
        ),
    ] {
        let kept = company.path(&format!(".cache/co/long-run/{conversation}/toolu_1"));
        let text =
            format!(r#"{{"command":"{command}","folder":"/w","start":"{at}"{task}}}"#);
        Company::write(&kept, &text);
    }
    let named = || chat.behind(DEV).map(Option::unwrap_or_default);
    let cleared = InBackground {
        command: "make cleared".to_owned(),
        start: began,
        task: Some("b1".to_owned()),
    };
    assert_eq!(named()?, [cleared]);
    running.told("end");
    assert_eq!(named()?, []);
    Ok(())
}

/// Breaks: take the process of a wait for messages for a command that began beside it and was stopped, also where the wait took
/// its shell's place; or take that of the command for the wait's, and end the chat over it; or over a command that holds
/// the wait and does more.
#[test]
fn a_wait_for_messages_stands_for_no_command_that_began_beside_it()
-> Result<(), Box<dyn Error>> {
    const MAKE: &str = "make all && echo 'co msg wait'";
    const MORE: &str = "co msg wait && make all";
    let company = Company::new();
    let chat = ChatProcesses {
        hearing: Arc::new(company.hearing()),
        home: Home::at(company.home.path()),
    };
    let record = company.path(&format!(".cache/co-inbox/{DEV}.msg-wait.json"));
    let mut running = company.claude(&[(RECORD, &record.to_string_lossy())]);
    let named = || -> Result<Vec<String>, Refusal> {
        let behind = chat.behind(DEV)?.unwrap_or_default();
        Ok(behind.into_iter().map(|one| one.command).collect())
    };
    let program = std::env::current_exe()?;
    let waits = format!(
        "'{}' {WAITING} --exact --ignored --nocapture",
        program.display()
    );
    let makes = format!("echo '{RUNS}'; read -r line");
    for (wait, runs, keeps) in [
        ("exec /c/bin/co msg wait", format!("exec {waits}"), None),
        ("/c/bin/co msg wait", waits.clone(), None),
        (
            "cd '/' && c/bin/co msg wait",
            format!("cd '/' && {waits}"),
            None,
        ),
        ("exec /c/bin/co msg wait", makes, Some(MAKE)),
        (MORE, waits, Some(MORE)),
    ] {
        running.told("end");
        running.told(&format!("{EVALS}{runs}"));
        let began = Timestamp::now();
        // A command that holds the wait began alone.
        let beside = if wait == MORE { MORE } else { MAKE };
        for (call, command) in [("toolu_1", beside), ("toolu_2", wait)] {
            let kept = company.path(&format!(".cache/co/long-run/{CLAUDE}/{call}"));
            let text =
                format!(r#"{{"command":"{command}","folder":"/w","start":"{began}"}}"#);
            Company::write(&kept, &text);
        }
        let mut named = named()?;
        named.dedup();
        assert_eq!(named, Vec::from_iter(keeps), "{wait}: {runs} runs");
    }
    Ok(())
}

/// Breaks: name a command that was stopped for the process of another that began a moment beside it; or give the process of one that
/// runs to a wait for messages that is over, and the chat is ended over it.
#[test]
fn a_process_stands_for_the_one_command_that_began_nearest_to_it()
-> Result<(), Box<dyn Error>> {
    let company = Company::new();
    let chat = ChatProcesses {
        hearing: Arc::new(company.hearing()),
        home: Home::at(company.home.path()),
    };
    let mut running = company.claude(&[]);
    running.told(STARTS);
    let began = Timestamp::now();
    let keeps = |call: &str, command: &str, before: i64| {
        let start = began - SignedDuration::from_secs(before);
        let kept = company.path(&format!(".cache/co/long-run/{CLAUDE}/{call}"));
        let text =
            format!(r#"{{"command":"{command}","folder":"/w","start":"{start}"}}"#);
        Company::write(&kept, &text);
    };
    let named = || -> Result<Vec<String>, Refusal> {
        let behind = chat.behind(DEV)?.unwrap_or_default();
        Ok(behind.into_iter().map(|one| one.command).collect())
    };
    keeps("toolu_1", "make stopped", -2);
    keeps("toolu_2", "make all", 0);
    assert_eq!(named()?, ["make all"], "one process runs");
    keeps("toolu_1", "co msg wait", 0);
    keeps("toolu_2", "make all", -1);
    assert_eq!(named()?, ["make all"], "the wait is over");
    Ok(())
}

/// Break: give the first process to the second command, which began nearer to it, and the chat is ended over the first one.
#[test]
fn two_commands_that_run_are_both_named_though_one_process_is_near_to_both()
-> Result<(), Box<dyn Error>> {
    let company = Company::new();
    let chat = ChatProcesses {
        hearing: Arc::new(company.hearing()),
        home: Home::at(company.home.path()),
    };
    let mut running = company.claude(&[]);
    running.told(STARTS);
    // The start of a process is told by the second alone, so the next one begins in another.
    assert!(Command::new("sleep").arg("1.1").status()?.success());
    running.told(STARTS);
    let claude = Pid(i32::try_from(running.0.id())?);
    let below = Proc::every().into_iter();
    let below = below.filter(|process| process.ppid == claude);
    let mut since: Vec<i64> = below.map(|process| process.since).collect();
    since.sort_unstable();
    assert_eq!(since.len(), 2, "{since:?}");
    for (call, since) in since.iter().enumerate() {
        let start = Timestamp::from_second(since - 1)?;
        let kept = company.path(&format!(".cache/co/long-run/{CLAUDE}/toolu_{call}"));
        let text =
            format!(r#"{{"command":"make {call}","folder":"/w","start":"{start}"}}"#);
        Company::write(&kept, &text);
    }
    let behind = chat.behind(DEV)?.unwrap_or_default();
    let named: Vec<String> = behind.into_iter().map(|one| one.command).collect();
    assert_eq!(named, ["make 0", "make 1"], "{since:?}");
    Ok(())
}

/// Real processes of a chat, whose next piece is `next`.
struct Exchanged {
    chat: ChatProcesses,
    next: Vec<Next>,
}

impl Chats for Exchanged {
    fn next(
        &self,
        _: &BTreeMap<String, Action>,
        _: &dyn Fn(&str) -> bool,
    ) -> Result<Vec<Next>, Refusal> {
        Ok(self.next.clone())
    }

    fn keeps(&self, session: &str) -> Result<Option<Kept>, Refusal> {
        self.chat.keeps(session)
    }

    fn awaits(&self, _: &str) -> Result<(), Refusal> {
        Ok(())
    }

    fn conversation(&self, session: &str) -> Result<Option<String>, Refusal> {
        self.chat.conversation(session)
    }

    fn folder(&self, session: &str) -> Result<Option<String>, Refusal> {
        self.chat.folder(session)
    }

    fn is_live(&self, conversation: &str) -> Result<bool, Refusal> {
        self.chat.is_live(conversation)
    }

    fn free(&self, _: &Roster) -> Result<BTreeSet<String>, Refusal> {
        Ok(BTreeSet::new())
    }

    fn read_since(&self, _: &str, _: At) -> Result<Vec<MessageId>, Refusal> {
        Ok(Vec::new())
    }

    fn messages(&self, _: &[MessageId]) -> Result<Vec<Received>, Refusal> {
        Ok(Vec::new())
    }

    fn runs(&self, session: &str) -> Result<bool, Refusal> {
        self.chat.runs(session)
    }

    fn end(&self, session: &str) -> Result<(), Refusal> {
        self.chat.end(session)
    }
}

/// The ringer starts no chat whose conversation names no folder. Breaks: begin a new conversation without one; or with that of
/// the conversation before it, which may be another member's.
#[test]
fn the_ringer_finds_the_folder_of_a_chat_that_was_exchanged() -> Result<(), Box<dyn Error>>
{
    let company = Company::new();
    let (own, others) = (company.path("a \"chat\""), company.path("others"));
    for folder in [&own, &others] {
        fs::create_dir_all(folder)?;
    }
    let before = format!(r#"{{"type":"user","cwd":"{}"}}"#, others.display());
    let transcript = company.conversation(&format!("{before}\n"));
    let running = company.claude(&[]);
    let pid = running.0.id();
    let record = company.path(&format!(".claude/sessions/{pid}.json"));
    let record = SessionRecord {
        status: Some("idle".to_owned()),
        cwd: Some(own.display().to_string()),
        ..serde_json::from_slice(&fs::read(record)?)?
    };
    company.record(pid, &record);

    let build = tempfile::tempdir()?;
    let shipped = Build::compiled();
    let begins = "exchange-begins.jsonl";
    fs::copy(shipped.path().join(begins), build.path().join(begins))?;
    let set = format!("for = [\"developer\"]\nbegins = \"{begins}\"\n");
    fs::write(build.path().join(Exchanges::FILE), set)?;
    let store = Arc::new(Store::folder(company.path("tasks")));
    let began = Change::Began(Began {
        at: "2026-12-17T10:34:00+00:00".parse()?,
        session: DEV.to_owned(),
        conversation: CLAUDE.to_owned(),
        empty: true,
    });
    let began = [began.line()?];
    store.write(|write| write.add_lines("staff", &began, "staff"))?;
    let home = Home::at(company.home.path());
    let mut duty = Exchange {
        store: Arc::clone(&store),
        home: home.clone(),
        id: StoreId::of(store.root())?,
        build: Build::at(build.path()),
        chats: Exchanged {
            chat: ChatProcesses {
                hearing: Arc::new(company.hearing()),
                home: home.clone(),
            },
            next: vec![Next {
                session: DEV.to_owned(),
                action: "developer/work/T-0001/Menu".parse()?,
                room: Room::Any,
                read: Vec::new(),
            }],
        },
        opens: Box::new(Unopened),
        noted: Vec::new(),
        rung: Bell::hung().1,
        waits: false,
        looks_at: None,
    };
    let tells = duty.pass(&mut Told::default(), Timestamp::now())?;
    assert_eq!(tells.len(), 1, "{tells:?}");
    assert_eq!(tells[0].address, DEV, "{tells:?}");
    assert_ne!(fs::read_to_string(transcript)?, format!("{before}\n"));

    let kept = Arc::new(KeptStaff::of(Arc::clone(store.reading())));
    let machine = Machine::of(home, kept, Arc::new(SystemClock));
    assert_eq!(machine.folder(&CLAUDE.parse()?), Some(own));
    Ok(())
}

/// The safeguard stops duty reads each member's current transcript under its name, the manager's too, and leaves out
/// a member whose session wrote none.
#[test]
fn the_safeguards_duty_reads_each_member_s_current_transcript_by_name() {
    let company = Company::new();
    let staffed = company.staffed();
    assert!(staffed.transcripts().is_empty());
    let transcript = company.conversation(&format!("{TURN}\n"));
    company.manager_turn();
    let read: Vec<(String, PathBuf)> = staffed
        .transcripts()
        .into_iter()
        .map(|(name, transcript)| (name, transcript.path().to_owned()))
        .collect();
    let manager = company.path(&format!(".claude/projects/-mgr/{MANAGER_CLAUDE}.jsonl"));
    assert_eq!(
        read,
        [
            ("dev-1".to_owned(), transcript),
            ("manager".to_owned(), manager)
        ]
    );
}

/// A member's rows, for the safeguard stops duty, are its open rows in the open tasks' plans, each with the name of
/// its task's team lead, a taken row included and a done row or another member's left out. Break: take nobody for switched
/// off, and a stop goes to a lead who reads nothing.
#[test]
fn a_member_s_open_rows_name_their_task_s_team_lead() {
    let folder = TaskFolder::open();
    let task = folder.staffed();
    let plan = "| row | owner | state |\n|---|---|---|\n\
                | **S1. one** | dry-developer | open |\n\
                | **S2. two** | dry-developer (took; was free (developer)) | open |\n\
                | **S3. three** | dry-developer | done |\n\
                | **S4. four** | dry-peer | open |\n";
    fs::write(folder.root().join(&task.id).join("plan.md"), plan)
        .unwrap_or_else(|e| panic!("{e}"));
    let store = Arc::clone(folder.shared());
    let staff = folder.root().join("staff");
    fs::create_dir_all(&staff).unwrap_or_else(|e| panic!("{e}"));
    let lead = "local_team-lead";
    let lead = hired(
        "2026-12-17T10:33:00+00:00",
        lead,
        "dry-team-lead",
        TEAM_LEAD,
    );
    fs::write(staff.join("events.jsonl"), lead + "\n").unwrap_or_else(|e| panic!("{e}"));
    let rows = |limits: StaffLimits| {
        let staffed = StoreStaffed::of(
            &Home::at(folder.suite().root()),
            Arc::new(KeptStaff::of(Arc::clone(store.reading()))),
            settings(limits),
            Arc::clone(store.reading()),
        );
        staffed.rows("dry-developer")
    };
    let row = |id: &str, lead: &str| Row {
        task: task.id.clone(),
        row: id.to_owned(),
        lead: lead.to_owned(),
    };
    let of = |lead: &str| [row("S1", lead), row("S2", lead)];
    assert_eq!(rows(StaffLimits::default()), of("dry-team-lead"));
    assert_eq!(rows(off("dry-team-lead")), of("local_manager"));
}

/// Breaks: go through the places at each change of the lock's folder; wait a day after the lock was switched; tell a gap at
/// each look; name a place in the message or in what is kept; or keep one that is gone, and it isn't told as it comes again.
#[test]
fn the_leads_hear_once_of_what_the_lock_leaves_open() -> Result<(), Box<dyn Error>> {
    let company = Company::new();
    let shut = company.path("shut");
    fs::create_dir_all(&shut)?;
    fs::write(shut.join("word"), "made up")?;
    let table = "[lock]\non = true\nwho = { only = [\"one\"] }\nplaces = [\"~/shut\"]\n";
    Company::write(&company.path("build/shell.toml"), table);
    let home = Home::at(company.home.path());
    let lock = LockFolder::of(&home)?;
    let mut duty = LockGaps {
        build: company.path("build"),
        home,
        state: company.path("state"),
        looked: None,
    };
    let (mut told, start) = (BTreeSet::new(), Timestamp::UNIX_EPOCH);
    let mut pass =
        |hours: i64| duty.pass(&mut told, start + SignedDuration::from_hours(hours));
    assert_eq!(pass(0)?, []);

    let copy = company.path("copy");
    fs::hard_link(shut.join("word"), &copy)?;
    symlink("/", shut.join("out"))?;
    lock.sessions(["member"])?;
    assert_eq!(pass(1)?, [], "a list of sessions is no news of the lock");
    lock.switch(false)?;
    let tells = pass(2)?;
    let to: Vec<&str> = tells.iter().map(|tell| tell.address.as_str()).collect();
    assert_eq!(to, [co_core::MANAGER, TEAM_LEAD]);
    let count = |ways: &str| {
        format!("{ways} into closed places: `co lock check --paths` names them")
    };
    assert!(
        tells.iter().all(|tell| tell.text == count("2 new ways")),
        "{tells:?}"
    );
    assert_eq!(pass(30)?, []);

    fs::remove_file(&copy)?;
    assert_eq!(pass(60)?, []);
    fs::hard_link(shut.join("word"), &copy)?;
    let tells = pass(90)?;
    assert!(
        tells.iter().all(|tell| tell.text == count("1 new way")),
        "{tells:?}"
    );
    let sum = |word: &str| {
        word.len() == 64 && word.bytes().all(|byte| byte.is_ascii_hexdigit())
    };
    assert!(
        told.len() == 2 && told.iter().all(|one| sum(one)),
        "{told:?}"
    );
    Ok(())
}

/// The sample company has no `shell.toml`: the duty follows the folder it would stand in, and the file itself once it is
/// there. Break: follow a file that is not there, and each start of the daemon warns.
#[test]
fn the_locked_sessions_follow_a_table_that_is_still_to_come() {
    let company = Company::new();
    let build = company.path("build");
    let table = build.join("shell.toml");
    let store = Arc::new(Store::folder(company.path("tasks")));
    let duty = LockedSessions {
        build: build.clone(),
        home: Home::at(company.home.path()),
        staff: Arc::new(KeptStaff::of(Arc::clone(store.reading()))),
    };
    assert!(!table.exists());
    assert_eq!(duty.follows()[0], build);
    Company::write(
        &table,
        "[lock]\non = true\nwho = { only = [] }\nplaces = []\n",
    );
    assert_eq!(duty.follows()[0], table);
}

/// Breaks: rest for a day though no walk looked for a place at any depth, or forget then what was told of.
#[test]
fn the_look_through_the_lock_waits_for_the_walk() -> Result<(), Box<dyn Error>> {
    let company = Company::new();
    let (shut, state) = (company.path("shut"), company.path("state"));
    let secret = company.path("all/a/secret");
    for folder in [&shut, &state, &company.path("all/a")] {
        fs::create_dir_all(folder)?;
    }
    fs::write(shut.join("word"), "made up")?;
    fs::hard_link(shut.join("word"), company.path("copy"))?;
    fs::write(&secret, "made up")?;
    fs::hard_link(&secret, company.path("second"))?;
    let table = "[lock]\non = true\nwho = { only = [\"one\"] }\nplaces = [\"~/shut\", \"~/all/**/secret\"]\n";
    Company::write(&company.path("build/shell.toml"), table);
    let home = company.home.path().canonicalize()?;
    let mut duty = LockGaps {
        build: company.path("build"),
        home: Home::at(&home),
        state: state.clone(),
        looked: None,
    };
    let (mut told, now) = (BTreeSet::new(), Timestamp::now());
    let soon = now + SignedDuration::from_mins(10);
    let new = "1 new way into closed places: `co lock check --paths` names them";
    let tells = duty.pass(&mut told, now)?;
    assert!(!tells.is_empty() && tells.iter().all(|tell| tell.text == new));
    assert_eq!(duty.next(now), Some(soon));

    let places: [LockedPath; 1] = ["~/all/**/secret".parse()?];
    Walk::of(&places, &home, &state, now)?.save(&state)?;
    let tells = duty.pass(&mut told, soon)?;
    assert!(!tells.is_empty() && tells.iter().all(|tell| tell.text == new));
    assert_eq!(told.len(), 2);

    let next = soon + SignedDuration::from_hours(24);
    assert_eq!(duty.next(soon), Some(next));

    // By now the list is a day old.
    assert_eq!(duty.pass(&mut told, next)?, []);
    assert_eq!(told.len(), 2, "what stands still is told once");
    Ok(())
}

/// Under the lock are the app's session and each conversation of a member the table names, a manager too, and a table that
/// names nobody of the staff empties the list. Break: let a manager run free, or leave out the look at the records.
#[test]
fn the_lock_lists_the_sessions_of_the_members_its_table_names()
-> Result<(), Box<dyn Error>> {
    let company = Company::new();
    let record = SessionRecord {
        host_session_id: Some(DEV.to_owned()),
        session_id: Some(CLAUDE.to_owned()),
        ..SessionRecord::default()
    };
    company.record(1, &record);
    let list = company.path(".local/state/co/lock/sessions");
    let store = Arc::new(Store::folder(company.path("tasks")));
    let mut duty = LockedSessions {
        build: company.path("build"),
        home: Home::at(company.home.path()),
        staff: Arc::new(KeptStaff::of(Arc::clone(store.reading()))),
    };
    let mut listed = |who: &str| -> Result<BTreeSet<String>, Box<dyn Error>> {
        let table = format!("[lock]\non = true\nwho = {{ {who} }}\nplaces = []\n");
        Company::write(&company.path("build/shell.toml"), &table);
        duty.pass(&mut (), Timestamp::now())?;
        Ok(fs::read_to_string(&list)?
            .lines()
            .map(str::to_owned)
            .collect())
    };
    let dev = BTreeSet::from([DEV.to_owned(), CLAUDE.to_owned()]);

    assert_eq!(listed("only = [\"dev-1\"]")?, dev);
    assert_eq!(listed("only = [\"developer\"]")?, dev);
    assert_eq!(
        listed("all-but = [\"developer\", \"manager\"]")?,
        BTreeSet::new()
    );
    assert!(listed("all-but = [\"dev-9\"]")?.is_superset(&dev));
    assert_eq!(listed("all-but = [\"manager\"]")?, dev);
    assert_eq!(
        listed("all-but = [\"dev-1\", \"manager\"]")?,
        BTreeSet::new()
    );
    let manager = listed("only = [\"manager\"]")?;
    assert!(
        !manager.is_empty() && manager.is_disjoint(&dev),
        "{manager:?}"
    );
    Ok(())
}

/// Those the lock leaves out start under the lock that closes reading alone where the table has `[lock.readers]`, and
/// stand outside without it. The held stand on the readers' list too, so a member moved either way is on one list at
/// least between the two writes. Breaks: list them without the table; leave them off the list; or list the left alone
/// as readers, and a member moved from reader to held stands on neither until the second write.
#[test]
fn the_members_the_lock_leaves_out_are_readers_where_the_table_says_so()
-> Result<(), Box<dyn Error>> {
    let company = Company::new();
    let record = SessionRecord {
        host_session_id: Some(DEV.to_owned()),
        session_id: Some(CLAUDE.to_owned()),
        ..SessionRecord::default()
    };
    company.record(1, &record);
    let lists = company.path(".local/state/co/lock");
    let store = Arc::new(Store::folder(company.path("tasks")));
    let mut duty = LockedSessions {
        build: company.path("build"),
        home: Home::at(company.home.path()),
        staff: Arc::new(KeptStaff::of(Arc::clone(store.reading()))),
    };
    let mut listed =
        |who: &str, readers: &str| -> Result<[BTreeSet<String>; 2], Box<dyn Error>> {
            let table = format!("[lock]\non = true\nwho = {who}\nplaces = []\n{readers}");
            Company::write(&company.path("build/shell.toml"), &table);
            duty.pass(&mut (), Timestamp::now())?;
            let read = |name: &str| {
                fs::read_to_string(lists.join(name))
                    .map(|text| text.lines().map(str::to_owned).collect())
            };
            Ok([read("sessions")?, read("readers")?])
        };
    let dev = BTreeSet::from([DEV.to_owned(), CLAUDE.to_owned()]);
    let (all_but_dev, only_dev) =
        (r#"{ all-but = ["dev-1"] }"#, r#"{ only = ["dev-1"] }"#);
    let with = "readers = { open = [] }\n";

    let [held, readers] = listed(all_but_dev, with)?;
    assert!(held.is_disjoint(&dev), "{held:?}");
    assert_eq!(readers, &held | &dev, "the held are readers too");
    let [held, readers] = listed(only_dev, with)?;
    assert_eq!(held, dev, "moved from reader to held");
    assert!(
        readers.is_superset(&dev),
        "on the readers' list before and after: {readers:?}"
    );
    let [held, readers] = listed(all_but_dev, "")?;
    assert_eq!(
        readers,
        BTreeSet::new(),
        "a lock without readers leaves them outside"
    );
    assert!(held.is_disjoint(&dev), "{held:?}");
    Ok(())
}

/// Whom the table leaves out of both locks is free by the app's session alone: each conversation, the present one too, is
/// a reader's. The others stay readers, and one whom the whole lock holds is free by nothing. Breaks: free a
/// conversation that a record names; take the readers' `who` for one who is held; or keep the list of the free
/// once the table names nobody.
#[test]
fn a_free_member_is_free_by_its_app_s_session_alone() -> Result<(), Box<dyn Error>> {
    const BEFORE: &str = "0f7d5c1e-6a0b-4a55-9d3e-2b1c4d5e6f70";
    const JOINED: &str = "5b8e2f3a-1c4d-4e6f-8a9b-0c1d2e3f4a5b";
    let folder = TaskFolder::open();
    let home = folder.suite().root();
    let staff = format!("{}\n{}\n", HIRED[0], HIRED[1]);
    Company::write(&folder.root().join("staff/events.jsonl"), &staff);
    let task = folder.create("The manager's", &session(MANAGER));
    let joined = Joined {
        claude_session: JOINED.to_owned(),
    };
    folder.append(&task.id, &session(MANAGER), joined.into(), None)?;
    for (pid, claude, at) in [(1, BEFORE, 1), (2, MANAGER_CLAUDE, 2)] {
        let record = SessionRecord {
            host_session_id: Some(MANAGER.to_owned()),
            session_id: Some(claude.to_owned()),
            updated_at: Some(at),
            ..SessionRecord::default()
        };
        let record = serde_json::to_string(&record)?;
        Company::write(&home.join(format!(".claude/sessions/{pid}.json")), &record);
    }
    let mut duty = LockedSessions {
        build: home.join("build"),
        home: Home::at(home),
        staff: Arc::new(KeptStaff::of(Arc::clone(folder.shared().reading()))),
    };
    let mut listed = |who: &str,
                      readers: &str|
     -> Result<[BTreeSet<String>; 3], Box<dyn Error>> {
        let table = format!(
            "[lock]\non = true\nwho = {{ {who} }}\nplaces = []\nreaders = {{ {readers}open = [] }}\n"
        );
        Company::write(&home.join("build/shell.toml"), &table);
        duty.pass(&mut (), Timestamp::now())?;
        let read = |name: &str| {
            fs::read_to_string(home.join(".local/state/co/lock").join(name))
                .map(|text| text.lines().map(str::to_owned).collect())
        };
        Ok([read("sessions")?, read("readers")?, read("free")?])
    };
    let ids = |ids: &[&str]| -> BTreeSet<String> {
        ids.iter().map(|id| (*id).to_owned()).collect()
    };
    let none = BTreeSet::new();
    let all = ids(&[MANAGER, MANAGER_CLAUDE, BEFORE, JOINED, DEV]);
    let but_manager = "who = { all-but = [\"manager\"] }, ";

    assert_eq!(
        listed("only = []", but_manager)?,
        [
            none.clone(),
            ids(&[MANAGER_CLAUDE, BEFORE, JOINED, DEV]),
            ids(&[MANAGER])
        ]
    );
    assert_eq!(
        listed("only = [\"manager\"]", but_manager)?,
        [
            ids(&[MANAGER, MANAGER_CLAUDE, BEFORE, JOINED]),
            all.clone(),
            none.clone()
        ]
    );
    listed("only = []", but_manager)?;
    assert_eq!(listed("only = []", "")?, [none.clone(), all, none]);
    Ok(())
}

/// A manager whom an open task names and the staff does not is held where the table names managers, and is a reader where
/// it leaves them out. Breaks: go through the staff alone; or give a developer who opened a task the manager's place.
#[test]
fn a_manager_whom_only_a_task_names_is_held_too() -> Result<(), Box<dyn Error>> {
    let folder = TaskFolder::open();
    let home = folder.suite().root();
    let staff = format!("{}\n", HIRED[1]);
    Company::write(&folder.root().join("staff/events.jsonl"), &staff);
    folder.create("The manager's", &session(MANAGER));
    folder.create("The developer's", &session(DEV));
    let record = SessionRecord {
        host_session_id: Some(MANAGER.to_owned()),
        session_id: Some(MANAGER_CLAUDE.to_owned()),
        ..SessionRecord::default()
    };
    let record = serde_json::to_string(&record)?;
    Company::write(&home.join(".claude/sessions/1.json"), &record);
    let mut duty = LockedSessions {
        build: home.join("build"),
        home: Home::at(home),
        staff: Arc::new(KeptStaff::of(Arc::clone(folder.shared().reading()))),
    };
    let mut listed = |who: &str| -> Result<[BTreeSet<String>; 2], Box<dyn Error>> {
        let table = format!(
            "[lock]\non = true\nwho = {{ {who} = [\"manager\"] }}\nplaces = []\nreaders = {{ open = [] }}\n"
        );
        Company::write(&home.join("build/shell.toml"), &table);
        duty.pass(&mut (), Timestamp::now())?;
        let read = |name: &str| {
            fs::read_to_string(home.join(".local/state/co/lock").join(name))
                .map(|text| text.lines().map(str::to_owned).collect())
        };
        Ok([read("sessions")?, read("readers")?])
    };
    let manager = BTreeSet::from([MANAGER.to_owned(), MANAGER_CLAUDE.to_owned()]);
    let dev = BTreeSet::from([DEV.to_owned()]);

    let all = &manager | &dev;
    assert_eq!(listed("only")?, [manager, all.clone()]);
    assert_eq!(listed("all-but")?, [dev, all]);
    Ok(())
}
