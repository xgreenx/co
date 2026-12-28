//! `co cut`: a member whose turn was cut learns whether the staff was cut with it (exit 0: go on) or a
//! person stopped it alone (exit 1: wait for the owner), over a test store and a home of Claude Code's records and
//! transcripts.

use std::{
    collections::BTreeMap,
    ffi::OsString,
    fs,
    path::PathBuf,
    process::{
        Command,
        ExitCode,
    },
    sync::{
        Arc,
        LazyLock,
        Mutex,
    },
    time::Duration,
};

use co_cli::{
    Company,
    Context,
    cmd::limits::LimitsArgs,
};
use co_core::{
    Build,
    Clock,
    Env,
    SessionRecord,
    company::OWNER,
};
use co_fixtures::{
    staff::{
        held,
        hired,
    },
    tasks::{
        TaskFolder,
        session,
    },
};
use co_store::{
    log::LogRow as _,
    roster::{
        Change,
        Except,
        FOLDER,
    },
};
use jiff::Timestamp;
use tempfile::TempDir;

/// A cut marker's day, after co began reading transcripts for cuts and long settled.
const DAY: &str = "2026-12-17";
/// What a member that goes on reads last.
const LOOK: &str = "Look first at what the cut calls left behind, then go on.";
/// The owner's hold of all work, as `co hold` appends it.
static HELD: LazyLock<String> =
    LazyLock::new(|| held("2026-12-17T10:40:00+00:00", "u-1", "stop all"));

/// A clock on which time passes only while somebody waits by it, and what happens in the first wait.
struct Waits {
    now: Mutex<Timestamp>,
    lands: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    slept: Arc<Mutex<Vec<Duration>>>,
}

impl Clock for Waits {
    fn now(&self) -> Timestamp {
        *self.now.lock().expect("the time")
    }

    fn sleep(&self, time: Duration) {
        if let Some(lands) = self.lands.lock().expect("what lands").take() {
            lands();
        }
        *self.now.lock().expect("the time") += time;
        self.slept.lock().expect("the waits").push(time);
    }
}

/// A test store of standing developers and the home their Claude Code records and transcripts are under.
struct Staff {
    tasks: TaskFolder,
    home: TempDir,
    members: Vec<String>,
}

impl Staff {
    /// `members` hired, each running its own conversation, which starts with a peer's prompt.
    fn hired(members: &[&str]) -> Staff {
        let staff = Staff {
            tasks: TaskFolder::open(),
            home: tempfile::tempdir().expect("a home"),
            members: members.iter().map(|member| (*member).to_owned()).collect(),
        };
        let hires: Vec<String> = members
            .iter()
            .map(|member| {
                hired(
                    &format!("{DAY}T09:00:00+00:00"),
                    &format!("local_{member}"),
                    member,
                    "developer",
                )
            })
            .collect();
        staff.log(&hires);
        let records = staff.home.path().join(".claude").join("sessions");
        fs::create_dir_all(&records).expect("the records folder");
        for (n, member) in members.iter().enumerate() {
            let record = SessionRecord {
                session_id: Some(Self::conversation(n)),
                host_session_id: Some(format!("local_{member}")),
                updated_at: Some(n as i64),
                ..SessionRecord::default()
            };
            let record = serde_json::to_vec(&record).expect("a record");
            fs::write(records.join(format!("{n}.json")), record).expect("a record");
            let first = format!(
                r#"{{"type":"user","uuid":"{}","timestamp":"{DAY}T09:00:00.000Z","isSidechain":false,"origin":{{"kind":"peer"}},"message":{{"content":"start"}}}}"#,
                Self::uuid(n, 0)
            );
            staff.say(member, &first);
        }
        staff
    }

    /// Writes the staff log's lines.
    fn log(&self, lines: &[String]) {
        let folder = self.tasks.root().join(FOLDER);
        fs::create_dir_all(&folder).expect("the staff folder");
        fs::write(folder.join("events.jsonl"), lines.join("\n") + "\n")
            .expect("the staff log");
    }

    /// Appends the owner's hold to the staff log.
    fn hold(&self) {
        self.logs(&HELD);
    }

    /// Appends `line` to the staff log.
    fn logs(&self, line: &str) {
        let path = self.tasks.root().join(FOLDER).join("events.jsonl");
        let log = fs::read_to_string(&path).expect("the staff log");
        fs::write(path, format!("{log}{line}\n")).expect("the staff log");
    }

    /// Holds all work but the rows `Oven` and `Lid` of a new task. Its rows `Oven` and `Door` are dev-1's and dev-2's, and two
    /// are over: `Lid`, dev-2's, and `Sill`, dev-4's.
    fn hold_but_the_oven(&self) {
        let task = self.tasks.create("Brakes", &session("local_lead")).id;
        let plan = "| task | owner | files | state |\n|---|---|---|---|\n| Oven: its part | dev-1 | a.rs | open |\n\
                    | Door: its part | dev-2 | b.rs | open |\n\
                    | Lid: its part | dev-2 | c.rs | done (merged) |\n\
                    | Sill: its part | dev-4 | d.rs | done (merged) |\n";
        fs::write(self.tasks.root().join(&task).join("plan.md"), plan).expect("a plan");
        let held = Change::Held {
            at: "2026-12-17T10:40:00+00:00".parse().expect("a moment"),
            entry: "u-1".to_owned(),
            words: "stop all but the oven".to_owned(),
            except: Except::from([format!("{task}/Oven"), format!("{task}/Lid")]),
        };
        self.logs(&held.line().expect("a line"));
    }

    /// The `n`th member's conversation.
    fn conversation(n: usize) -> String {
        format!("0f6d3a52-8a5e-4c39-9a11-{n:012}")
    }

    /// The `line`th entry of the `n`th member's conversation.
    fn uuid(n: usize, line: usize) -> String {
        format!("{line:08}-8a5e-4c39-9a11-{n:012}")
    }

    /// The member's transcript, in a project folder of its own.
    fn transcript(&self, member: &str) -> PathBuf {
        let n = self.index(member);
        let folder = self
            .home
            .path()
            .join(".claude")
            .join("projects")
            .join(format!("-work-{member}"));
        fs::create_dir_all(&folder).expect("a project folder");
        folder.join(format!("{}.jsonl", Self::conversation(n)))
    }

    /// The member's place among the hired, which numbers its record and conversation.
    fn index(&self, member: &str) -> usize {
        self.members
            .iter()
            .position(|hired| hired == member)
            .expect("a hired member")
    }

    /// Appends a line to the member's transcript.
    fn say(&self, member: &str, line: &str) {
        let path = self.transcript(member);
        let text = fs::read_to_string(&path).unwrap_or_default();
        fs::write(path, format!("{text}{line}\n")).expect("a transcript");
    }

    /// The marker Claude Code writes when a member's turn is cut, at `time` on [`DAY`].
    fn cut(&self, member: &str, time: &str) {
        self.cut_again(member, 1, time);
    }

    /// The marker of a cut as [`Staff::cut`], as the `line`th entry of the member's conversation.
    fn cut_again(&self, member: &str, line: usize, time: &str) {
        let n = self.index(member);
        self.say(
            member,
            &format!(
                r#"{{"type":"user","uuid":"{}","timestamp":"{DAY}T{time}Z","isSidechain":false,"message":{{"content":[{{"type":"text","text":"[Request interrupted by user]"}}]}}}}"#,
                Self::uuid(n, line)
            ),
        );
    }

    /// All members cut at 12:00:00, when the first one's `co cut` starts, and `lands` done in its first wait: what that
    /// one is told, and how long it waited each time.
    fn cut_and(
        self,
        lands: impl FnOnce(&Staff) + Send + 'static,
    ) -> (ExitCode, String, Vec<Duration>) {
        for member in &self.members {
            self.cut(member, "12:00:00.000");
        }
        let env = Env(BTreeMap::from([
            (
                OsString::from("CO_STORE"),
                self.tasks.root().as_os_str().to_owned(),
            ),
            (
                OsString::from("HOME"),
                self.home.path().as_os_str().to_owned(),
            ),
            (
                OsString::from("CLAUDE_CODE_HOST_SESSION_ID"),
                OsString::from("local_dev-1"),
            ),
        ]));
        let staff = Arc::new(self);
        let waited = Arc::clone(&staff);
        let waits = Arc::new(Mutex::new(Vec::new()));
        let clock = Waits {
            now: Mutex::new(format!("{DAY}T12:00:00Z").parse().expect("a moment")),
            lands: Mutex::new(Some(Box::new(move || lands(&waited)))),
            slept: Arc::clone(&waits),
        };
        let mut out = Vec::new();
        let mut ctx = Context {
            company: Company::new(&env, Build::compiled(), clock),
            out: &mut out,
        };
        let code = ctx.run(LimitsArgs::Cut).expect("a verdict");
        drop(ctx);
        let waits = waits.lock().expect("the waits").clone();
        (code, String::from_utf8(out).expect("a line"), waits)
    }

    /// `co cut` as `member`'s session: its exit code and the line it printed.
    fn judged(&self, member: &str) -> (i32, String) {
        let output = Command::new(env!("CARGO_BIN_EXE_co"))
            .arg("cut")
            .env_clear()
            .env("CO_STORE", self.tasks.root())
            .env("CLAUDE_CODE_HOST_SESSION_ID", format!("local_{member}"))
            .env("HOME", self.home.path())
            .output()
            .expect("co cut runs");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.is_empty(),
            "co cut wrote to standard error: {stderr}"
        );
        let line = String::from_utf8(output.stdout).expect("a line");
        (output.status.code().expect("an exit code"), line)
    }
}

/// Three members cut within a second is a cut of the staff: an app restart, on which each goes on. Break: judge with
/// `counted` empty (each cut reads as a person's stop).
#[test]
fn a_cut_of_the_staff_goes_on() {
    let staff = Staff::hired(&["dev-1", "dev-2", "dev-3"]);
    staff.cut("dev-1", "10:00:00.000");
    staff.cut("dev-2", "10:00:00.010");
    staff.cut("dev-3", "10:00:00.020");
    assert_eq!(
        staff.judged("dev-1"),
        (
            0,
            format!("cut at 10:00:00 UTC with dev-2, dev-3 (3 within 0.02 s). {LOOK}\n")
        )
    );
}

/// A member cut alone was stopped by a person: it waits for the owner, though other members' cuts came at other times.
/// Break: print the verdict and exit 0 whatever it says.
#[test]
fn a_persons_stop_of_this_member_alone_waits_for_the_owner() {
    let staff = Staff::hired(&["dev-1", "dev-2", "dev-3"]);
    staff.cut("dev-1", "10:00:00.000");
    staff.cut("dev-2", "11:00:00.000");
    staff.cut("dev-3", "12:00:00.000");
    assert_eq!(
        staff.judged("dev-1"),
        (
            3,
            format!(
                "a stop of yours at 2026-12-17 10:00 UTC stands (alone): wait for {OWNER}\n"
            )
        )
    );
}

/// The owner's hold of all work comes before any cut. Break: judge the cut first.
#[test]
fn the_owners_hold_waits_before_any_cut() {
    let staff = Staff::hired(&["dev-1", "dev-2", "dev-3"]);
    staff.cut("dev-1", "10:00:00.000");
    staff.cut("dev-2", "10:00:00.010");
    staff.cut("dev-3", "10:00:00.020");
    staff.hold();
    assert_eq!(
        staff.judged("dev-1"),
        (
            3,
            format!("held by {OWNER} since 2026-12-17 10:40 UTC: wait\n")
        )
    );
}

/// Under a stop that lets some rows go on, a member waits where each of its rows is stopped. Breaks: wait at any stop; go
/// on at any that names a row; or count a row that is over.
#[test]
fn a_stop_that_excepts_a_row_ends_the_turns_of_the_others_alone() {
    let staff = Staff::hired(&["dev-1", "dev-2", "dev-3", "dev-4"]);
    staff.cut("dev-1", "10:00:00.000");
    staff.cut("dev-2", "10:00:00.010");
    staff.cut("dev-3", "10:00:00.020");
    staff.cut("dev-4", "10:00:00.030");
    staff.hold_but_the_oven();

    let judged = |member: &str| staff.judged(member);
    let (code, line) = judged("dev-2");
    assert_eq!(code, 3, "{line}");
    assert!(
        line.starts_with(&format!("held by {OWNER} since")),
        "{line}"
    );
    for (member, why) in [
        ("dev-1", "its row goes on"),
        ("dev-3", "it has no row"),
        ("dev-4", "its row is over"),
    ] {
        let (code, line) = judged(member);
        assert_eq!(code, 0, "{why}: {line}");
        assert!(line.contains(LOOK), "{why}: {line}");
    }
}

/// A staff log that does not read tells nothing, so the member waits: fail closed. Break: refuse with `co:` on
/// standard error, which says nothing to wait for.
#[test]
fn an_unreadable_staff_log_waits_for_the_owner() {
    let staff = Staff::hired(&["dev-1", "dev-2", "dev-3"]);
    staff.cut("dev-1", "10:00:00.000");
    staff.log(&["not a change".to_owned()]);
    let (code, line) = staff.judged("dev-1");
    assert_eq!(code, 3, "{line}");
    assert!(
        line.starts_with("cannot tell: ")
            && line.ends_with(&format!("; wait for {OWNER}\n")),
        "{line}"
    );
}

/// A session no member runs as cannot tell whose cut it is. Break: judge it as the first member.
#[test]
fn a_session_that_is_no_member_waits_for_the_owner() {
    let staff = Staff::hired(&["dev-1", "dev-2", "dev-3"]);
    assert_eq!(
        staff.judged("stranger"),
        (
            3,
            format!("cannot tell: this session is no member; wait for {OWNER}\n")
        )
    );
}

/// A cut just written settles first, then the member goes on. Break: judge no marker younger than the settle time.
#[test]
fn a_fresh_cut_of_the_staff_goes_on() {
    let staff = Staff::hired(&["dev-1", "dev-2", "dev-3"]);
    let (code, line, waits) = staff.cut_and(|_| ());
    assert_eq!(code, ExitCode::SUCCESS, "{line}");
    assert_eq!(waits, [Duration::from_secs(5)]);
}

/// A hold that lands while a cut settles counts. Break: read the hold before the wait alone, or take the wait out.
#[test]
fn a_hold_that_lands_in_the_wait_waits() {
    let staff = Staff::hired(&["dev-1", "dev-2", "dev-3"]);
    let (code, line, _) = staff.cut_and(Staff::hold);
    assert_eq!(
        (code, line),
        (
            ExitCode::from(3),
            format!("held by {OWNER} since 2026-12-17 10:40 UTC: wait\n")
        )
    );
}

/// A person's stop that lands while a cut of the staff settles stands once it has settled itself. Break: wait once.
#[test]
fn a_persons_stop_that_lands_in_the_wait_waits() {
    let staff = Staff::hired(&["dev-1", "dev-2", "dev-3"]);
    let (code, line, waits) =
        staff.cut_and(|staff| staff.cut_again("dev-1", 2, "12:00:03.000"));
    assert_eq!(code, ExitCode::from(3), "{line}");
    assert!(line.contains("stands (alone)"), "{line}");
    assert_eq!(waits, [Duration::from_secs(5), Duration::from_secs(3)]);
}
