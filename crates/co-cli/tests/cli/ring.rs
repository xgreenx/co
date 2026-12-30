//! `co msg ring`'s ports over the company: the staff as the store's roster and tasks say it, the machine's
//! transcripts and processes, and the one ringer a home runs.

use std::{
    error::Error,
    fs,
    io::{
        BufRead as _,
        BufReader,
        Read,
        Write as _,
    },
    os::unix::{
        fs::PermissionsExt,
        process::{
            CommandExt,
            ExitStatusExt,
        },
    },
    path::Path,
    process::{
        Child,
        Command,
        Stdio,
    },
    sync::{
        Arc,
        LazyLock,
        mpsc::{
            self,
            Receiver,
            RecvTimeoutError,
        },
    },
    thread,
    time::{
        Duration,
        Instant,
    },
};

use co_cli::cmd::msg::ring::{
    Company,
    Machine,
};
use co_core::{
    Body,
    Build,
    Every,
    ForWhom,
    Home,
    Limit,
    Never,
    SessionRecord,
    StaffLimits,
    SystemClock,
    TakeSaid,
    Taken,
};
use co_fixtures::{
    Suite,
    company_session,
    logs::Warnings,
    member_name,
    staff::{
        held,
        hired,
    },
    store::GitStore,
    tasks::{
        TaskFolder,
        session,
    },
};
use co_messages::members::KeptStaff;
use co_review::{
    allowance::Bounds,
    holds::Untold,
};
use co_session::session::SessionId;
use co_store::{
    exchanges::Exchanges,
    log::LogRow as _,
    roster::{
        Began,
        Change,
        Directory,
        FOLDER,
        Laid,
        Roster,
    },
    store::StoreError,
};
use co_watch::ring::{
    Processes,
    Staff,
};

static HIRED: LazyLock<String> = LazyLock::new(|| {
    hired(
        "2026-12-17T10:33:00+00:00",
        "local_peer",
        "dev-2",
        "developer",
    )
});
static HELD: LazyLock<String> =
    LazyLock::new(|| held("2026-12-17T10:40:00+00:00", "u-1", "stop all"));

/// A conversation a transcript records.
const CONVERSATION: &str = "0f6d3a52-8a5e-4c39-9a11-6d1f2b7c4e01";
/// The one after it.
const NEXT: &str = "1a7e4b63-9b6f-4d4a-8b22-7e2a3c8d5f12";
/// What a ringer logs once it holds its lock and rings.
const RINGING: &str = "co msg ring: ringing for the store's daemon";
/// How long a child may take to start: a loaded machine starts the debug binary in seconds.
pub(crate) const STARTS_WITHIN: Duration = Duration::from_secs(60);

/// A store whose staff log holds `lines`, and the company over it.
fn company(lines: &[&str]) -> (GitStore, Company) {
    limited(lines, StaffLimits::default())
}

/// [`company`], whose members never take what `limits` lists.
fn limited(lines: &[&str], limits: StaffLimits) -> (GitStore, Company) {
    let git = GitStore::open();
    let store = git.store();
    let lines: Vec<String> = lines.iter().map(|line| (*line).to_owned()).collect();
    store
        .log(FOLDER, "staff", |_| Ok::<_, StoreError>(lines.clone()))
        .expect("the staff lines");
    let store = Arc::new(store);
    let kept = Arc::new(KeptStaff::of(Arc::clone(store.reading())));
    let company = Company {
        store: Arc::clone(store.reading()),
        kept,
        limits,
        fresh_start: ForWhom::Every(Every::All),
        build: Build::compiled(),
        bounds: Bounds { allowance: 5 },
        questions: Box::new(Untold),
        stages: Box::new(Untold),
    };
    (git, company)
}

/// The ringer runs on while the owner changes `exchange.toml`. Breaks: go by the file of its start, and a member whose chat is
/// exchanged owes a summary before it goes on; or go by none where the file does not read.
#[test]
fn whose_chats_are_exchanged_is_read_at_each_look() -> Result<(), Box<dyn Error>> {
    let folder = TaskFolder::open();
    let task = folder.create("Shop", &session("local_manager"));
    let began = Change::Began(Began {
        at: "2026-12-17T00:00:00+00:00".parse()?,
        session: "local_peer".to_owned(),
        conversation: CONVERSATION.to_owned(),
        empty: false,
    });
    let lines = [HIRED.to_owned(), began.line()?];
    folder
        .store()
        .write(|write| write.add_lines("staff", &lines, "staff"))?;
    let plan = "| task | owner | state |\n|---|---|---|\n\
                | Cart: push it | dev-2 (took; was free (developer)) | open |\n\
                | Sign: paint it | dev-2 (took; was free (developer)) | open |\n";
    fs::write(folder.root().join(&task.id).join("plan.md"), plan)?;
    for (row, leaves) in [("Cart", None), ("Sign", Some(CONVERSATION.to_owned()))] {
        let taken = Taken {
            role: "developer".to_owned(),
            member: "local_peer".to_owned(),
            name: "dev-2".to_owned(),
            row: row.to_owned(),
            repos: Vec::new(),
            word: None,
            leaves,
            said: TakeSaid::default(),
        };
        folder.append(&task.id, &session("local_peer"), Body::from(taken), None)?;
    }
    let build = tempfile::tempdir()?;
    let store = folder.shared();
    let company = Company {
        store: Arc::clone(store.reading()),
        kept: Arc::new(KeptStaff::of(Arc::clone(store.reading()))),
        limits: StaffLimits::default(),
        fresh_start: ForWhom::Every(Every::All),
        build: Build::at(build.path()),
        bounds: Bounds { allowance: 5 },
        questions: Box::new(Untold),
        stages: Box::new(Untold),
    };
    let begins_empty = || company.read().begins_empty(&company_session("local_peer"));
    assert!(!begins_empty(), "it owes a summary of the cart");
    let set = build.path().join(Exchanges::FILE);
    fs::write(&set, "for = \"all\"\nbegins = \"begins.jsonl\"\n")?;
    assert!(begins_empty(), "its chat is exchanged now");
    fs::write(&set, "for = 7\n")?;
    assert!(!begins_empty(), "nobody knows whose are");
    Ok(())
}

/// Breaks: name a folder that is gone, and no wake of the member starts.
#[test]
fn a_chat_runs_in_the_folder_that_the_daemon_laid_its_conversation_in()
-> Result<(), Box<dyn Error>> {
    let folder = tempfile::tempdir()?;
    let laid = Change::Laid(Laid {
        at: "2026-12-17T10:40:00+00:00".parse()?,
        session: "local_peer".to_owned(),
        folder: Some(folder.path().display().to_string()),
        anew: false,
    });
    let (_git, company) = company(&[&HIRED, &laid.line()?]);
    let runs_in = || company.read().folder(&company_session("local_peer"));
    assert_eq!(runs_in().as_deref(), Some(folder.path()));
    folder.close()?;
    assert_eq!(runs_in(), None);
    Ok(())
}

/// A standing member's session is a member; a session the tasks and the roster never named is none.
#[test]
fn a_standing_members_session_is_a_member_and_an_unknown_one_is_not() {
    let (_git, company) = company(&[&HIRED]);
    assert!(company.read().is_member(&company_session("local_peer")));
    assert!(!company.read().is_member(&company_session("local_other")));
}

/// A standing member takes work until it is put to rest; a session that is on no staff takes none. Break: ask the rest of
/// nobody, and a notice wakes who was put to rest.
#[test]
fn a_member_takes_work_until_it_is_put_to_rest() -> Result<(), Box<dyn Error>> {
    let (_git, works) = company(&[&HIRED]);
    assert!(works.read().takes_work(&company_session("local_peer")));
    assert!(!works.read().takes_work(&company_session("local_other")));
    let rest = Roster::of(&*works.store)?.put_to_rest(
        "dev-2",
        "local_lead",
        "a test",
        ("2026-12-17T10:40:00Z".parse()?, &StaffLimits::default()),
    )?;
    let (_git, rests) = company(&[&HIRED, &rest.line()?]);
    assert!(!rests.read().takes_work(&company_session("local_peer")));
    Ok(())
}

/// A member is off by its name in the limits, whatever session it has.
#[test]
fn a_member_the_limits_keep_off_reads_as_off() {
    let limits = StaffLimits {
        limits: vec![Limit {
            member: member_name("dev-2"),
            never: Never::Anything,
            reason: "a test".into(),
        }],
        ..StaffLimits::default()
    };
    let (_git, off) = limited(&[&HIRED], limits);
    assert!(off.read().off(&company_session("local_peer")));
    let (_git, on) = company(&[&HIRED]);
    assert!(!on.read().off(&company_session("local_peer")));
}

/// A member whose conversation the staff log names goes on in it once it left the one it was seen in; any other goes on
/// where it was seen. Break: ask nobody what it left, and a wake resumes the conversation from before.
#[test]
fn a_member_goes_on_in_the_conversation_it_left_the_last_one_for() {
    let began = |conversation: &str, empty: bool| {
        let began = Began {
            at: "2026-12-17T10:40:00+00:00".parse().expect("a moment"),
            session: "local_peer".to_owned(),
            conversation: conversation.to_owned(),
            empty,
        };
        Change::Began(began).line().expect("a line")
    };
    let (heard, cleared) = (began(CONVERSATION, false), began(NEXT, true));
    let last: SessionId = CONVERSATION.parse().expect("a session id");
    let goes_on = |lines: &[&str]| {
        let (_git, company) = company(lines);
        let current = company
            .read()
            .current(&company_session("local_peer"), Some(&last));
        current.map(|conversation| conversation.to_string())
    };
    assert_eq!(goes_on(&[&HIRED]).as_deref(), Some(CONVERSATION));
    assert_eq!(goes_on(&[&HIRED, &heard]).as_deref(), Some(CONVERSATION));
    assert_eq!(goes_on(&[&HIRED, &heard, &cleared]).as_deref(), Some(NEXT));
}

/// A read answers every question from one look at the store, so a tick over every member reads
/// the store once; a hold appended after the read shows in the next one.
#[test]
fn one_read_answers_from_one_look_at_the_store() {
    let (_git, company) = company(&[&HIRED]);
    let read = company.read();
    let mut log = fs::OpenOptions::new()
        .append(true)
        .open(company.log())
        .expect("the staff log");
    writeln!(log, "{}", *HELD).expect("the hold appended");
    assert_eq!(read.held(), Some(false));
    assert!(read.is_member(&company_session("local_peer")));
    assert_eq!(company.read().held(), Some(true));
}

/// Tasks that do not read find no member, and the roster read alone still tells the owner's hold, so it ends the wakes
/// that run.
#[test]
fn tasks_that_do_not_read_still_tell_the_owners_hold() {
    let (git, company) = company(&[&HIRED, &HELD]);
    git.store()
        .log("T-0001", "task", |_| {
            Ok::<_, StoreError>(vec![HIRED.to_owned()])
        })
        .expect("a task log");
    let log = git.root().join("T-0001").join("events.jsonl");
    fs::set_permissions(&log, fs::Permissions::from_mode(0o000)).expect("the log shut");
    let read = company.read();
    fs::set_permissions(&log, fs::Permissions::from_mode(0o600))
        .expect("the log open again");
    assert!(!read.is_member(&company_session("local_peer")));
    assert_eq!(read.held(), Some(true));
}

/// A roster with a line that does not parse, as a torn append leaves, reads as neither held nor free.
#[test]
fn a_roster_that_does_not_read_tells_no_hold() {
    let (_git, torn) = company(&[
        &HIRED,
        r#"{"v": 1, "kind": "held", "at": "2026-12-17T10:40"#,
    ]);
    assert_eq!(torn.read().held(), None);
    assert!(
        !torn.read().is_claude(&company_session("local_peer")),
        "no Claude wake picked"
    );
    let (_git, read) = company(&[&HIRED]);
    assert!(read.read().is_claude(&company_session("local_peer")));
}

/// A machine whose home is a folder of its own, over an empty store.
/// Cuts that do not read, here over a roster with a torn line, count every member cut, so no wake starts on a guess.
#[test]
fn cuts_that_do_not_read_count_every_member_cut() {
    let dir = Suite::open().expect("a temporary folder");
    let git = GitStore::open();
    let store = git.store();
    let torn = vec![
        HIRED.to_owned(),
        r#"{"v": 1, "kind": "held", "at": "2026-12-17T10:40"#.to_owned(),
    ];
    store
        .log(FOLDER, "staff", |_| Ok::<_, StoreError>(torn.clone()))
        .expect("the staff lines");
    let machine = Machine::of(
        Home::at(dir.root()),
        Arc::new(KeptStaff::of(Arc::clone(store.reading()))),
        Arc::new(SystemClock),
    );
    assert!(machine.cuts().cut(&company_session("local_peer")));
}

fn machine() -> (Suite, GitStore, Machine) {
    let dir = Suite::open().expect("a temporary folder");
    let git = GitStore::open();
    let machine = Machine::of(
        Home::at(dir.root()),
        Arc::new(KeptStaff::of(Arc::clone(git.store().reading()))),
        Arc::new(SystemClock),
    );
    (dir, git, machine)
}

/// A member whose newest session record names no conversation is judged in none, though it joined with one: the
/// daemon's hearing names a member's conversation by the same rule. Break: the ringer falling back to the joined
/// conversation.
#[test]
fn a_member_whose_newest_record_names_no_conversation_is_judged_in_none() {
    let dir = Suite::open().expect("a temporary folder");
    let sessions = dir.root().join(".claude").join("sessions");
    fs::create_dir_all(&sessions).expect("a sessions folder");
    let record = SessionRecord {
        pid: Some(1),
        host_session_id: Some("local_peer".to_owned()),
        updated_at: Some(9),
        ..SessionRecord::default()
    };
    let record = serde_json::to_string(&record).expect("a session record");
    fs::write(sessions.join("1.json"), record).expect("a session record");
    let directory = Directory {
        names: [("local_peer".to_owned(), "dev-2".to_owned())].into(),
        aliases: [(CONVERSATION.to_owned(), "local_peer".to_owned())]
            .into_iter()
            .collect(),
        staff: [("local_peer".to_owned(), "developer".to_owned())].into(),
        ..Directory::default()
    };
    let staff = Machine::staff(&Home::at(dir.root()), &directory, &Roster::default())
        .expect("the cuts");
    assert_eq!(staff.sessions.get("local_peer"), None);
}

/// Writes `conversation`'s transcript in the project `-work` under the home at `root`, line by line.
fn transcript(root: &Path, lines: &[String]) {
    transcript_in(root, "-work", lines);
}

/// Writes `conversation`'s transcript in `project` under the home at `root`, line by line.
fn transcript_in(root: &Path, project: &str, lines: &[String]) {
    let project = root.join(".claude").join("projects").join(project);
    fs::create_dir_all(&project).expect("a projects folder");
    fs::write(
        project.join(format!("{CONVERSATION}.jsonl")),
        lines.join("\n"),
    )
    .expect("a transcript");
}

#[test]
fn a_conversations_folder_is_the_first_cwd_its_transcript_records() {
    let (dir, _git, machine) = machine();
    let first = dir.root().join("first");
    let later = dir.root().join("later");
    fs::create_dir_all(&first).expect("a folder");
    fs::create_dir_all(&later).expect("a folder");
    transcript(
        dir.root(),
        &[
            r#"{"type": "summary"}"#.to_owned(),
            format!(r#"{{"type": "user", "cwd": "{}"}}"#, first.display()),
            format!(r#"{{"type": "user", "cwd": "{}"}}"#, later.display()),
        ],
    );
    let conversation: SessionId = CONVERSATION.parse().expect("a session id");
    assert_eq!(machine.folder(&conversation), Some(first));
}

/// A turn the plan's usage limit ended, as the transcript records it: an assistant entry that is an API error.
const LIMITED: &str = r#"{"type": "assistant", "isApiErrorMessage": true, "error": "rate_limit", "message": {}}"#;

#[test]
fn a_conversation_is_limited_while_its_last_assistant_entry_is_the_usage_limit() {
    let (dir, _git, machine) = machine();
    let conversation: SessionId = CONVERSATION.parse().expect("a session id");
    let answered = r#"{"type": "assistant", "message": {"content": "done"}}"#.to_owned();
    let other_error =
        r#"{"type": "assistant", "isApiErrorMessage": true, "error": "overloaded"}"#
            .to_owned();
    // An earlier transcript line longer than the tail the read takes: the limit after it still reads.
    let long = format!(
        r#"{{"type": "user", "message": "{}"}}"#,
        "x".repeat(300 * 1024)
    );
    let after = r#"{"type": "system", "subtype": "stop_hook_summary"}"#.to_owned();

    transcript(
        dir.root(),
        &[answered.clone(), long, LIMITED.to_owned(), after.clone()],
    );
    assert!(
        machine.limited(&conversation),
        "the limit ended its last turn"
    );

    transcript(dir.root(), &[LIMITED.to_owned(), answered, after.clone()]);
    assert!(
        !machine.limited(&conversation),
        "a later turn ended with an answer"
    );

    transcript(dir.root(), &[LIMITED.to_owned(), other_error, after]);
    assert!(
        !machine.limited(&conversation),
        "another API error is no usage limit"
    );

    let unknown: SessionId = "7b2e9c14-3d6f-4a80-b5c2-1e9d8f0a6b37"
        .parse()
        .expect("a session id");
    assert!(!machine.limited(&unknown), "no transcript");
}

#[test]
fn a_conversation_whose_first_cwd_is_gone_has_no_folder() {
    let (dir, _git, machine) = machine();
    transcript(
        dir.root(),
        &[r#"{"type": "user", "cwd": "/a/folder/that/is/gone"}"#.to_owned()],
    );
    let conversation: SessionId = CONVERSATION.parse().expect("a session id");
    assert_eq!(machine.folder(&conversation), None);
    let unknown: SessionId = "7b2e9c14-3d6f-4a80-b5c2-1e9d8f0a6b37"
        .parse()
        .expect("a session id");
    assert_eq!(machine.folder(&unknown), None);
}

#[test]
fn a_conversation_in_two_projects_takes_the_cwd_that_is_a_folder() {
    let (dir, _git, machine) = machine();
    let kept = dir.root().join("kept");
    fs::create_dir_all(&kept).expect("a folder");
    transcript_in(
        dir.root(),
        "-gone",
        &[r#"{"type": "user", "cwd": "/a/folder/that/is/gone"}"#.to_owned()],
    );
    transcript_in(
        dir.root(),
        "-kept",
        &[format!(
            r#"{{"type": "user", "cwd": "{}"}}"#,
            kept.display()
        )],
    );
    let conversation: SessionId = CONVERSATION.parse().expect("a session id");
    assert_eq!(machine.folder(&conversation), Some(kept));
}

/// A wake is ended by its process group, so the commands its claude runs end with it.
#[test]
fn a_wake_is_ended_with_every_process_of_its_group() {
    let (_dir, _git, machine) = machine();
    // The group's processes hold the pipe, so its end comes once the last of them is gone.
    let mut leader = Command::new("sh")
        .args(["-c", "sleep 120 & echo started; wait"])
        .process_group(0)
        .stdout(Stdio::piped())
        .spawn()
        .expect("a group leader");
    let said = Said::of(leader.stdout.take().expect("its output"));
    said.until("started", STARTS_WITHIN)
        .expect("the child starts");
    machine.end(leader.id(), false).expect("the group ends");
    let status = leader.wait().expect("the leader's status");
    assert_eq!(status.signal(), Some(15), "the leader got SIGTERM");
    said.rest(STARTS_WITHIN)
        .expect("the group's child ends with it");
}

/// One ringer runs per home: a second would take the first one's wakes for those of a ringer that stopped.
#[test]
fn a_second_ringer_in_one_home_is_refused() {
    // Under `/tmp`, so the daemon's socket path in it fits a socket address.
    let dir = tempfile::Builder::new()
        .prefix("ring")
        .tempdir_in("/tmp")
        .expect("a temporary folder");
    let tasks = dir.path().join("tasks");
    fs::create_dir_all(&tasks).expect("a store folder");
    let ring = || {
        let mut command = Command::new(env!("CARGO_BIN_EXE_co"));
        command
            .args(["msg", "ring", "--tasks"])
            .arg(&tasks)
            .env("HOME", dir.path())
            .stdin(Stdio::null())
            .stdout(Stdio::null());
        command
    };
    // The first ringer says it rings once it holds the lock; a probe of the lock would hold it for a moment and could
    // turn the first ringer away.
    let mut first = ring()
        .env("RUST_LOG", "info")
        .stderr(Stdio::piped())
        .spawn()
        .expect("the first ringer");
    let said_first = Said::of(first.stderr.take().expect("its errors"));
    said_first
        .until(RINGING, STARTS_WITHIN)
        .expect("the first ringer rings");
    let mut second = ring()
        .stderr(Stdio::piped())
        .spawn()
        .expect("the second ringer");
    let refused = Said::of(second.stderr.take().expect("its errors")).rest(STARTS_WITHIN);
    if refused.is_none() {
        second.kill().expect("the second ringer stops");
    }
    let status = second.wait().expect("its status");
    first.kill().expect("the first ringer stops");
    first.wait().expect("its status");
    let refused = refused.expect("the second ringer runs beside the first");
    assert!(!status.success());
    assert!(
        refused.contains("another `co msg ring` holds it"),
        "{refused}"
    );
}

/// `co msg ring` follows the staff log, where the owner's hold is appended: one written after its start is followed
/// from then on. Break: leave the log out of the files it follows.
#[test]
fn a_ringer_follows_the_staff_log() {
    let dir = tempfile::Builder::new()
        .prefix("ring")
        .tempdir_in("/tmp")
        .expect("a temporary folder");
    let staff = dir.path().join("tasks").join(FOLDER);
    fs::create_dir_all(&staff).expect("the staff folder");
    let ringer = Ringer::start(dir.path());
    let rings = ringer.said.until(RINGING, STARTS_WITHIN);
    fs::write(staff.join("events.jsonl"), "").expect("the staff log");
    let follows = ringer.said.until("followed again", STARTS_WITHIN);
    ringer.stop();
    rings.expect("the ringer rings");
    follows.expect("it follows the staff log");
}

/// The sessions a ringer starts are given the main checkout's settings file, which its first line names. Break: hand
/// none over, and each session runs without that file's hooks and rules, and nothing says so.
#[test]
fn a_ringer_names_the_settings_file_its_sessions_are_given() {
    let dir = tempfile::Builder::new()
        .prefix("ring")
        .tempdir_in("/tmp")
        .expect("a temporary folder");
    fs::create_dir_all(dir.path().join("tasks")).expect("a store folder");
    let ringer = Ringer::start(dir.path());
    let named = ringer.said.until("/.claude/settings.json", STARTS_WITHIN);
    ringer.stop();
    named.expect("the ringer names the file");
}

/// A running `co msg ring` over the store in its home's `tasks`, and what it says.
struct Ringer {
    child: Child,
    said: Said,
}

impl Ringer {
    /// Starts it in `home`.
    fn start(home: &Path) -> Ringer {
        let mut child = Command::new(env!("CARGO_BIN_EXE_co"))
            .args(["msg", "ring", "--tasks"])
            .arg(home.join("tasks"))
            .env("HOME", home)
            .env("RUST_LOG", "info")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .expect("the ringer");
        let said = Said::of(child.stderr.take().expect("its errors"));
        Ringer { child, said }
    }

    /// Stops it and waits for its end.
    fn stop(mut self) {
        self.child.kill().expect("the ringer stops");
        self.child.wait().expect("its status");
    }
}

/// A child's output, line by line as it writes it, until the last process holding the pipe ends.
pub(crate) struct Said(Receiver<String>);

impl Said {
    /// What comes through `pipe`, read on a thread of its own.
    pub(crate) fn of(pipe: impl Read + Send + 'static) -> Said {
        let (says, said) = mpsc::channel();
        thread::spawn(move || {
            BufReader::new(pipe)
                .lines()
                .map_while(Result::ok)
                .try_for_each(|line| says.send(line))
        });
        Said(said)
    }

    /// Waits for a line holding `words`; what was said without it, when the output ends or `within` passes first.
    pub(crate) fn until(&self, words: &str, within: Duration) -> Result<(), String> {
        let deadline = Instant::now() + within;
        let mut said = String::new();
        while let Ok(line) = self
            .0
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
        {
            if line.contains(words) {
                return Ok(());
            }
            said += &line;
            said.push('\n');
        }
        Err(said)
    }

    /// All it says until its end; none when it goes on past `within`.
    fn rest(&self, within: Duration) -> Option<String> {
        let deadline = Instant::now() + within;
        let mut said = String::new();
        loop {
            match self
                .0
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            {
                Ok(line) => {
                    said += &line;
                    said.push('\n');
                }
                Err(RecvTimeoutError::Disconnected) => return Some(said),
                Err(RecvTimeoutError::Timeout) => return None,
            }
        }
    }
}

/// Transcripts that do not list are told, for the member they are read for is then taken for one with no conversation.
/// Break: answer no transcript without a word.
#[test]
fn transcripts_that_do_not_list_are_told() {
    let (dir, _git, machine) = machine();
    let conversation: SessionId = CONVERSATION.parse().expect("a session id");
    let (folder, log) = Warnings::during(|| machine.folder(&conversation));
    assert_eq!(
        (folder, log),
        (None, String::new()),
        "no folder of transcripts yet"
    );
    let projects = dir.root().join(".claude/projects");
    fs::create_dir_all(dir.root().join(".claude")).expect("a folder");
    fs::write(&projects, "").expect("a file in the folder's place");
    let (limited, log) = Warnings::during(|| machine.limited(&conversation));
    assert!(!limited);
    assert!(log.contains("the transcripts did not list"), "{log}");
    assert!(log.contains(&projects.display().to_string()), "{log}");
}
