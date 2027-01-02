//! The ringer's ports over the company: the staff as the store's roster and tasks say it, the machine's transcripts and
//! processes; and the one ringer of a home, in its daemon.

use std::{
    collections::BTreeMap,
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
    path::{
        Path,
        PathBuf,
    },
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
    Build,
    Home,
    Pid,
    SessionRecord,
    StaffLimits,
    SystemClock,
    daemon::StoreId,
};
use co_fixtures::{
    Suite,
    company_session,
    group::{
        FORKS,
        KILLS,
    },
    logs::Warnings,
    staff::{
        held,
        hired,
    },
    store::GitStore,
};
use co_messages::members::KeptStaff;
use co_session::session::SessionId;
use co_store::{
    log::LogRow as _,
    roster::{
        Began,
        Change,
        Directory,
        FOLDER,
        Laid,
        Roster,
    },
    settings::{
        Settings,
        SettingsSet,
    },
    store::{
        CURRENT,
        StoreError,
    },
};
use co_sys::FileLock;
use co_watch::{
    conversations::Conversations,
    ring::{
        Processes,
        RingState,
        Staff,
        Waking,
    },
};
use jiff::Timestamp;
use tempfile::TempDir;

use crate::{
    context::copy,
    ran::short_home,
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
/// What a daemon logs once it serves.
const SERVES: &str = "co daemon: serving on ";
/// How long a child may take to start: a loaded machine starts the debug binary in seconds.
pub(crate) const STARTS_WITHIN: Duration = Duration::from_secs(60);

/// The conversations of a store that keeps none.
pub(crate) fn unstored() -> Conversations {
    let home = Home::at("/nonexistent");
    let id = StoreId::of(Path::new("/")).expect("an id");
    Conversations::of(&home, &id, &Build::compiled()).expect("the settings")
}

/// A store whose staff log holds `lines`, and the company over it.
fn company(lines: &[&str]) -> (GitStore, Company) {
    limited(
        lines,
        &Settings::of(&Build::compiled()).expect("the settings"),
    )
}

/// [`company`], whose members never take what `settings` say.
fn limited(lines: &[&str], settings: &Settings) -> (GitStore, Company) {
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
        settings: settings.clone(),
        conversations: unstored(),
    };
    (git, company)
}

/// The daemon ended the member's chat for its next row and has yet to lay the conversation of that. Breaks: read it nowhere; go by
/// the staff log alone, which has the next one before it lies in the chat; go by the exchange's file alone, which stands until the
/// message that starts the chat is out, and that wakes nobody; or let a member sleep on where the file does not read.
#[test]
fn a_chat_is_exchanged_until_its_next_conversation_lies_there()
-> Result<(), Box<dyn Error>> {
    let home = tempfile::tempdir()?;
    let at = Home::at(home.path());
    let id = StoreId::of(home.path())?;
    let is_exchanging = |lines: &[&str]| -> Result<bool, Box<dyn Error>> {
        let (_git, company) = company(lines);
        let company = Company {
            conversations: Conversations::of(&at, &id, &Build::compiled())?,
            ..company
        };
        Ok(company.read().is_exchanging(&company_session("local_peer")))
    };
    assert!(!is_exchanging(&[&HIRED])?);
    let moves = at.state_dir(&id).join("conversations/.moves");
    fs::create_dir_all(&moves)?;
    let file = moves.join("local_peer.json");
    let began = "2026-12-17T10:40:00+00:00";
    let transcript = home.path().join("a.jsonl");
    let lies = transcript.display();
    fs::write(&transcript, "the one that it leaves")?;
    fs::write(
        &file,
        format!(
            r#"{{"at":"{began}","conversation":"{CONVERSATION}","folder":"/work","file":"{lies}","inode":1,"kept_by":null,"action":"developer/work/T-0001/Sign","read":[]}}"#
        ),
    )?;
    assert!(is_exchanging(&[&HIRED])?);
    let laid = Change::Laid(Laid {
        at: began.parse()?,
        session: "local_peer".to_owned(),
        folder: None,
        anew: false,
        began: None,
    });
    let laid = laid.line()?;
    fs::remove_file(&transcript)?;
    assert!(is_exchanging(&[&HIRED, &laid])?, "nothing lies there");
    fs::write(&transcript, "the next one")?;
    assert!(!is_exchanging(&[&HIRED, &laid])?, "it is there");
    let there = fs::read_to_string(&file)?;
    let opens = there.replacen('{', r#"{"opens":true,"#, 1);
    fs::write(&file, opens)?;
    assert!(
        is_exchanging(&[&HIRED, &laid])?,
        "its review is read for it"
    );
    fs::write(&file, "no exchange")?;
    assert!(!is_exchanging(&[&HIRED])?, "nobody knows");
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
        began: None,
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

/// A member is off by its name in the limits, whatever session it has, from when the daemon takes them. Break: go by the limits of
/// the start.
#[test]
fn a_member_the_limits_keep_off_reads_as_off() -> Result<(), Box<dyn Error>> {
    let settings = Settings::of(&Build::compiled())?;
    let (_git, company) = limited(&[&HIRED], &settings);
    let is_off = || company.read().off(&company_session("local_peer"));
    assert!(!is_off());
    let build = tempfile::tempdir()?;
    copy(Build::compiled().path(), build.path());
    let limits =
        "[[limit]]\nmember = \"dev-2\"\nnever = \"anything\"\nreason = \"a test\"\n";
    fs::write(build.path().join("limits.toml"), limits)?;
    settings.take(SettingsSet::of(&Build::at(build.path()))?)?;
    assert!(is_off());
    Ok(())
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
        .open(company.store.root().join(FOLDER).join(CURRENT))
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

/// Breaks: kill the group of a wake once, and on macOS a command that its claude starts at that moment lives on.
#[test]
fn a_wake_that_is_killed_leaves_no_command_it_was_starting() {
    let (_dir, _git, machine) = machine();
    for nth in 0..KILLS {
        let mut leader = Command::new("sh")
            .args(["-c", &format!("echo started; {FORKS}")])
            .process_group(0)
            .stdout(Stdio::piped())
            .spawn()
            .expect("a group leader");
        let said = Said::of(leader.stdout.take().expect("its output"));
        said.until("started", STARTS_WITHIN).expect("it starts");
        machine.end(leader.id(), true).expect("the group ends");
        leader.wait().expect("the leader's status");
        said.rest(STARTS_WITHIN)
            .unwrap_or_else(|error| panic!("the group of kill {nth}: {error:?}"));
    }
}

/// A daemon over a copy of a store, in a home of its own.
struct Rings {
    home: TempDir,
    git: GitStore,
}

impl Rings {
    /// The staff log holds `lines`.
    fn over(lines: &[&str]) -> Rings {
        let (git, _) = company(lines);
        Rings {
            home: short_home(),
            git,
        }
    }

    /// The lock that its ringer holds.
    fn lock(&self) -> PathBuf {
        Home::at(self.home.path()).watcher().join("ring.lock")
    }

    /// Starts it with `flags`.
    fn starts(&self, flags: &[&str]) -> Serving {
        let mut child = Command::new(env!("CARGO_BIN_EXE_co"))
            .args(["daemon", "--tasks"])
            .arg(self.git.root())
            .args(flags)
            .env("HOME", self.home.path())
            .env("RUST_LOG", "info")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .expect("the daemon");
        let said = Said::of(child.stderr.take().expect("its errors"));
        Serving { child, said }
    }

    /// Starts it with `flags`, and stops it once it said `words`: what it said before them.
    fn says(&self, flags: &[&str], words: &str) -> Result<(), String> {
        self.starts(flags).said.until(words, STARTS_WITHIN)
    }
}

/// A daemon that runs until it is dropped, and what it says.
struct Serving {
    child: Child,
    said: Said,
}

impl Drop for Serving {
    fn drop(&mut self) {
        self.child.kill().expect("the daemon stops");
        self.child.wait().expect("its status");
    }
}

/// The members of a copy's home may be those of the company at work. Breaks: ring for every copy; or for none, and the trial of a
/// version hears no ringer.
#[test]
fn the_daemon_of_a_copy_rings_only_when_told() {
    let daemon = Rings::over(&[&HIRED]);
    daemon.says(&[], SERVES).expect("it serves");
    assert!(!daemon.lock().exists(), "nothing rings");
    daemon.says(&["--rings"], SERVES).expect("it serves");
    assert!(daemon.lock().exists(), "it rings");
}

/// Break: ring in the home that the company's checkout stands in, whose members work.
#[test]
fn no_copy_rings_in_the_home_of_the_company() {
    let daemon = Rings::over(&[&HIRED]);
    let main = Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(3);
    let ran = Command::new(env!("CARGO_BIN_EXE_co"))
        .args(["daemon", "--rings", "--tasks"])
        .arg(daemon.git.root())
        .env("HOME", main.expect("a folder above the checkout"))
        .output()
        .expect("the daemon ends");
    let why = String::from_utf8_lossy(&ran.stderr);
    assert!(!ran.status.success());
    assert!(
        why.contains("is the home that the company's checkout stands in"),
        "{why}"
    );
}

/// One ringer runs per home: a second would take the first one's wakes for those of a ringer that stopped. An update meets that:
/// the daemon before may still end as the next one starts. Breaks: ring without the lock; let the daemon end over
/// it, and nobody is served; or try it at the start alone, and nobody is rung until the next one.
#[test]
fn a_daemon_beside_another_ringer_serves_and_rings_once_that_ended() {
    let daemon = Rings::over(&[&HIRED]);
    fs::create_dir_all(daemon.lock().parent().expect("a folder")).expect("the folder");
    let held = FileLock::open(&daemon.lock()).expect("another ringer's lock");
    let serving = daemon.starts(&["--rings"]);
    serving
        .said
        .until(SERVES, STARTS_WITHIN)
        .expect("it serves");
    serving
        .said
        .until("another ringer holds it", STARTS_WITHIN)
        .expect("it says why it does not ring");
    drop(held);
    serving
        .said
        .until("it rings the members", Duration::from_secs(10))
        .expect("it rings within seconds");
}

/// Break: give up on a record that did not read, and whoever mends it has to start the daemon too.
#[test]
fn a_ringer_whose_record_did_not_read_rings_once_that_is_mended() {
    let daemon = Rings::over(&[&HIRED]);
    let file = RingState::file(&Home::at(daemon.home.path()));
    fs::create_dir_all(file.parent().expect("a folder")).expect("the folder");
    fs::write(&file, "no record").expect("the record");
    let serving = daemon.starts(&["--rings"]);
    serving
        .said
        .until("it is tried again", STARTS_WITHIN)
        .expect("it says so");
    fs::write(&file, "{}").expect("the record");
    serving
        .said
        .until("it rings the members", Duration::from_secs(10))
        .expect("it rings within seconds");
}

/// The sessions a ringer starts are given the main checkout's settings file, which it names. Break: hand none over, and each
/// session runs without that file's hooks and rules, and nothing says so.
#[test]
fn the_ringer_names_the_settings_file_its_sessions_are_given() {
    let daemon = Rings::over(&[&HIRED]);
    daemon
        .says(&["--rings"], "/.claude/settings.json")
        .expect("it names the file");
}

/// The daemon ended in the middle of a wake, and the owner's hold came while it was down: the next one ends that wake, whose
/// claude outlived the last. Breaks: take over no wake; or read no hold until the staff log changes.
#[test]
fn a_hold_that_came_while_no_daemon_ran_ends_the_wake_it_finds()
-> Result<(), Box<dyn Error>> {
    let daemon = Rings::over(&[&HIRED, &HELD]);
    let mut claude = Command::new("sleep").arg("300").process_group(0).spawn()?;
    let started = Pid(i32::try_from(claude.id())?).read();
    let waking = Waking {
        unread: Vec::new(),
        claude: CONVERSATION.parse()?,
        empty: false,
        cwd: "/".into(),
        held: false,
        held_at: None,
        pid: Some(claude.id()),
        proc_start: started.map(|process| process.start().started),
        at: Some(Timestamp::now().into()),
        stopped: false,
    };
    let state = RingState {
        wakes: BTreeMap::from([(company_session("local_peer"), waking)]),
        ..RingState::default()
    };
    let file = RingState::file(&Home::at(daemon.home.path()));
    fs::create_dir_all(file.parent().ok_or("a folder")?)?;
    fs::write(&file, serde_json::to_vec(&state)?)?;
    let served = daemon.says(&["--rings"], SERVES);
    let ended = claude.try_wait()?;
    claude.kill()?;
    claude.wait()?;
    served?;
    let ended = ended.ok_or("the wake runs on under the hold")?;
    assert_eq!(ended.signal(), Some(15));
    Ok(())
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
    pub(crate) fn rest(&self, within: Duration) -> Option<String> {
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

/// Break: take a prompt of a plugin or of the app for a person's; or one from before.
#[test]
fn when_a_person_last_typed_in_a_conversation() {
    let (dir, _git, machine) = machine();
    let conversation: SessionId = CONVERSATION.parse().expect("a session id");
    let prompt = |n: u8, origin: &str| {
        format!(
            r#"{{"type":"user","uuid":"u-{n}","timestamp":"2026-12-17T10:0{n}:00Z",{origin}"message":{{"content":"Go on."}}}}"#
        )
    };
    let lines = [
        prompt(1, r#""origin":{"kind":"human"},"#),
        prompt(2, r#""origin":{"kind":"plugin"},"#),
        prompt(3, r#""promptSource":"sdk","#),
    ];
    transcript(dir.root(), &lines);
    let time = |at: &str| at.parse::<Timestamp>().expect("a time");
    let typed = "2026-12-17T10:01:00Z";
    for (since, last) in [
        ("2026-12-17T09:00:00Z", Some(time(typed))),
        (typed, Some(time(typed))),
        ("2026-12-17T10:01:01Z", None),
    ] {
        assert_eq!(
            machine.last_typed(&conversation, time(since)),
            last,
            "{since}"
        );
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
