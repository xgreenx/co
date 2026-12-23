//! `co staff hold` and `co staff lift` on the command line: the owner's words checked against what a person typed into the
//! manager's own conversation, the staff log's line that the ringer and the daemon read, and the daemon asked to tell
//! the members.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixListener;
use std::path::Path;
use std::process::{Command, ExitCode, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;

use clap::Parser;
use co_cli::Context;
use co_cli::cmd::daemon::hearing::StoreHearing;
use co_cli::cmd::msg::ring::Company;
use co_cli::cmd::staff::StaffArgs;
use co_core::company::OWNER;
use co_core::daemon::{Reply, Request, Route as _, StoreId};
use co_core::{At, Build, Env, Home, MemberName, StaffLimits, SystemClock};
use co_fixtures::tasks::{AT, Stopped, TaskFolder};
use co_messages::envelope::{HeldRoute, MessageId, Recipient, SentTo, Told};
use co_messages::members::KeptStaff;
use co_store::roster::{Change, FOLDER, Roster};
use co_store::store::{Store, StoreError};
use co_watch::ring::Staff as _;
use jiff::{SignedDuration, Timestamp};
use serde::de::IgnoredAny;
use tempfile::TempDir;

/// The manager's Claude conversation.
const CLAUDE: &str = "5e6f7a8b-9c0d-4e1f-8a2b-3c4d5e6f7a8b";
/// The developer's Claude conversation.
const DEV_CLAUDE: &str = "6f7a8b9c-0d1e-4f2a-8b3c-4d5e6f7a8b9c";

/// What one `co` run ended in.
struct Ran {
    code: Option<i32>,
    out: String,
    err: String,
}

/// co-fixtures' staffed task, whose manager is `local_manager`, a home short enough for a socket, and the routes the
/// stand-in daemon was asked.
struct Case {
    folder: TaskFolder,
    home: TempDir,
    asked: Arc<Mutex<Vec<String>>>,
}

impl Case {
    fn new() -> Case {
        let folder = TaskFolder::open();
        folder.staffed();
        let home = tempfile::Builder::new()
            .prefix("co")
            .tempdir_in("/tmp")
            .expect("a short home");
        Case {
            folder,
            home,
            asked: Arc::default(),
        }
    }

    /// A stand-in daemon at the store's socket that answers `msg.held` with `told` and records each route asked.
    fn daemon(&self, told: Option<Told>) {
        let id = StoreId::of(self.folder.root()).expect("the store's id");
        let path = Home::at(self.home.path()).daemon_socket(&id);
        fs::create_dir_all(path.parent().expect("a folder")).expect("the socket's folder");
        let listener = UnixListener::bind(&path).expect("the socket binds");
        let reply = serde_json::to_string(&Reply::Answer(told)).expect("a reply");
        let asked = Arc::clone(&self.asked);
        thread::spawn(move || {
            for stream in listener.incoming().map_while(Result::ok) {
                let mut line = String::new();
                if BufReader::new(&stream).read_line(&mut line).is_ok() {
                    let request: Request<IgnoredAny> = serde_json::from_str(&line).expect("a request");
                    asked.lock().expect("the routes").push(request.route);
                    (&stream).write_all(format!("{reply}\n").as_bytes()).ok();
                }
            }
        });
    }

    /// The routes the stand-in daemon was asked.
    fn asked(&self) -> Vec<String> {
        self.asked.lock().expect("the routes").clone()
    }

    /// The manager's conversation, in which a person typed each of `typed`, `(uuid, ISO time, words)`, and its record.
    fn conversation(&self, typed: &[(&str, &str, &str)]) {
        let home = self.home.path();
        let sessions = home.join(".claude/sessions");
        fs::create_dir_all(&sessions).expect("the records' folder");
        let record = format!(r#"{{"sessionId": "{CLAUDE}", "hostSessionId": "local_manager", "updatedAt": 1}}"#);
        fs::write(sessions.join("1.json"), record).expect("a record");
        let project = home.join(".claude/projects/-mgr");
        fs::create_dir_all(&project).expect("a project");
        let lines: String = typed
            .iter()
            .map(|(uuid, at, words)| {
                format!(
                    r#"{{"type":"user","uuid":"{uuid}","timestamp":"{at}","isSidechain":false,"origin":{{"kind":"human"}},"message":{{"role":"user","content":"{words}"}}}}"#
                ) + "\n"
            })
            .collect();
        fs::write(project.join(format!("{CLAUDE}.jsonl")), lines).expect("a transcript");
    }

    /// `co <args>` run by the member `local_<key>`, `input` on its standard input.
    fn co(&self, key: &str, args: &[&str], input: &str) -> Ran {
        let mut child = Command::new(env!("CARGO_BIN_EXE_co"))
            .args(args)
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .env("HOME", self.home.path())
            .env("COMPANY_TASKS", self.folder.root())
            .env("CLAUDE_CODE_HOST_SESSION_ID", format!("local_{key}"))
            .env("CLAUDE_CODE_SESSION_ID", CLAUDE)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("co starts");
        let mut stdin = child.stdin.take().expect("its input");
        stdin.write_all(input.as_bytes()).expect("the body is written");
        drop(stdin);
        let ran = child.wait_with_output().expect("co ends");
        Ran {
            code: ran.status.code(),
            out: String::from_utf8(ran.stdout).expect("text"),
            err: String::from_utf8(ran.stderr).expect("text"),
        }
    }

    /// `local_developer` hired onto the staff as `dev-9`.
    fn hire(&self) {
        let hired = Change::Hired {
            at: "2026-12-17T10:00:00+00:00".parse::<At>().expect("a moment"),
            session: "local_developer".to_owned(),
            name: "dev-9".to_owned(),
            role: "developer".to_owned(),
            harness: "claude".to_owned(),
        };
        let line = hired.line().expect("a roster line");
        self.folder
            .store()
            .log(FOLDER, "staff", |_| Ok::<_, StoreError>(vec![line]))
            .expect("hired");
    }

    /// The developer's conversation, cut `ago` by a person's stop: the marker Claude Code writes when a turn is cut.
    fn stop(&self, ago: SignedDuration) {
        let home = self.home.path();
        let record = format!(r#"{{"sessionId": "{DEV_CLAUDE}", "hostSessionId": "local_developer", "updatedAt": 1}}"#);
        fs::create_dir_all(home.join(".claude/sessions")).expect("the records' folder");
        fs::write(home.join(".claude/sessions/2.json"), record).expect("a record");
        let project = home.join(".claude/projects/-dev");
        fs::create_dir_all(&project).expect("a project");
        let at = (Timestamp::now() - ago).strftime("%Y-%m-%dT%H:%M:%S%.3fZ");
        let marker = format!(
            r#"{{"type":"user","uuid":"0b1c2d3e-4f50-4617-8293-a4b5c6d7e8f9","timestamp":"{at}","isSidechain":false,"message":{{"content":[{{"type":"text","text":"[Request interrupted by user]"}}]}}}}"#
        );
        fs::write(project.join(format!("{DEV_CLAUDE}.jsonl")), marker + "\n").expect("a transcript");
    }

    /// The hearing the daemon's waits use, over this case's home and store.
    fn hearing(&self) -> StoreHearing {
        let store = Arc::new(Store::folder(self.folder.root()));
        StoreHearing::of(
            &Home::at(self.home.path()),
            Arc::new(KeptStaff::of(store)),
            Arc::new(SystemClock),
        )
    }

    fn roster(&self) -> Roster {
        Roster::of(self.folder.store()).expect("the roster")
    }

    /// The ringer's view of the company: whether it reads the owner's hold, as it does before ending each running wake.
    fn ringer_held(&self) -> Option<bool> {
        let store = Arc::new(Store::folder(self.folder.root()));
        Company::of(
            store.clone(),
            Arc::new(KeptStaff::of(store)),
            Arc::new(SystemClock),
            StaffLimits::default(),
        )
        .read()
        .held()
    }
}

/// A hold on words a person typed into the manager's session stands: the roster holds it, the ringer reads it, and the
/// daemon is asked to tell the members.
#[test]
fn a_hold_from_words_typed_in_the_manager_s_session_stands() {
    let case = Case::new();
    case.daemon(None);
    case.conversation(&[
        (
            "0a1b2c3d-0000-4000-8000-000000000001",
            "2026-12-17T10:30:00.000Z",
            "something else",
        ),
        (
            "0a1b2c3d-0000-4000-8000-000000000002",
            "2026-12-17T10:31:00.000Z",
            "stop all work",
        ),
    ]);
    assert_eq!(case.ringer_held(), Some(false));
    let ran = case.co("manager", &["staff", "hold", "--body-file", "-"], "stop all work\n");
    assert_eq!((ran.code, ran.err.as_str()), (Some(0), ""));
    let hold = case.roster().hold.expect("the hold stands");
    assert_eq!(hold.entry, "0a1b2c3d-0000-4000-8000-000000000002");
    assert_eq!(hold.words, "stop all work");
    assert_eq!(ran.out, format!("{hold}\n"));
    assert_eq!(
        case.ringer_held(),
        Some(true),
        "the ringer ends the running wakes on it"
    );
    assert_eq!(case.asked(), [HeldRoute::NAME]);
}

/// `co`'s staff commands alone.
#[derive(Parser)]
struct Line {
    #[command(subcommand)]
    staff: StaffArgs,
}

/// Break: stamp the hold with the machine's time.
#[test]
fn a_hold_is_stamped_by_the_company_s_clock() {
    let case = Case::new();
    case.daemon(None);
    case.conversation(&[(
        "0a1b2c3d-0000-4000-8000-000000000002",
        "2026-12-17T09:59:00.000Z",
        "stop all work",
    )]);
    let words = case.home.path().join("words");
    fs::write(&words, "stop all work\n").expect("the words");
    let env = Env(BTreeMap::from([
        ("HOME".into(), case.home.path().into()),
        ("COMPANY_TASKS".into(), case.folder.root().into()),
        ("CLAUDE_CODE_HOST_SESSION_ID".into(), "local_manager".into()),
        ("CLAUDE_CODE_SESSION_ID".into(), CLAUDE.into()),
    ]));
    let mut context = Context {
        company: co_cli::Company::new(&env, Build::compiled(), Stopped),
        out: &mut Vec::new(),
    };
    let words = words.to_str().expect("a UTF-8 path");
    let line = Line::try_parse_from(["co", "staff", "hold", "--body-file", words]).expect("the command");
    assert_eq!(context.run(line.staff), Ok(ExitCode::SUCCESS));
    let hold = case.roster().hold.expect("the hold stands");
    assert_eq!(hold.at, AT.parse().expect("a moment"));
}

/// The hold hears what a person typed into the manager's conversation under the records home: `HOME`'s beside a
/// `COMPANY_TASKS` copy, else the user database's, so a `HOME` a command sets on the company's store forges no words.
///
/// Break: hear them under `HOME` whatever `COMPANY_TASKS` says, and the words under the command's `HOME` are heard.
#[test]
fn the_typed_words_are_heard_under_the_records_home() {
    let case = Case::new();
    case.conversation(&[(
        "0a1b2c3d-0000-4000-8000-000000000002",
        "2026-12-17T10:31:00.000Z",
        "stop all work",
    )]);
    let store = Arc::new(Store::folder(case.folder.root()));
    let heard = |vars: &[(&str, &Path)]| -> Vec<String> {
        let env = Env(vars
            .iter()
            .map(|(key, value)| (OsString::from(key), value.as_os_str().to_owned()))
            .collect::<BTreeMap<_, _>>());
        let company = co_cli::Company::new(&env, Build::compiled(), SystemClock);
        let hearing = company.hearing(&store).expect("a hearing");
        let typed = hearing.typed("local_manager").expect("the manager's typed words");
        typed.into_iter().map(|prompted| prompted.words).collect()
    };
    let home = case.home.path();
    assert_eq!(
        heard(&[("HOME", home), ("COMPANY_TASKS", case.folder.root())]),
        ["stop all work"]
    );
    assert_eq!(heard(&[("HOME", home)]), Vec::<String>::new());
}

/// Words no person typed whole into the manager's session hold nothing, and nothing is told.
#[test]
fn words_not_typed_in_the_session_are_refused() {
    let case = Case::new();
    case.daemon(None);
    case.conversation(&[(
        "0a1b2c3d-0000-4000-8000-000000000001",
        "2026-12-17T10:31:00.000Z",
        "stop all work now",
    )]);
    let ran = case.co("manager", &["staff", "hold", "--body-file", "-"], "stop all work");
    assert_eq!(ran.code, Some(1));
    assert!(
        ran.err
            .contains("no prompt a person typed into your session holds exactly these words"),
        "{}",
        ran.err
    );
    let whole = format!("give the whole of {OWNER}'s message, without what the app put around it");
    assert!(ran.err.contains(&whole), "{}", ran.err);
    assert_eq!(case.roster().hold, None);
}

/// A lift on words typed after the hold clears it, prints what the daemon posted, and the ringer reads no hold.
#[test]
fn a_lift_clears_the_hold() {
    let case = Case::new();
    let told = Told {
        address: "every live member".to_owned(),
        sent: SentTo {
            id: "M-0007".parse::<MessageId>().expect("an id"),
            to: [
                ("local_developer", "dry-developer", true),
                ("local_team-lead", "dry-team-lead", false),
            ]
            .map(|(session, name, rang)| Recipient {
                name: MemberName(name.to_owned()),
                session: session.parse().expect("a session"),
                rang,
                deaf: None,
            })
            .to_vec(),
            unopened: Vec::new(),
            passed_over: Vec::new(),
        },
    };
    case.daemon(Some(told));
    case.conversation(&[(
        "0a1b2c3d-0000-4000-8000-000000000001",
        "2026-12-17T10:31:00.000Z",
        "stop all work",
    )]);
    let held = case.co("manager", &["staff", "hold", "--body-file", "-"], "stop all work");
    assert_eq!(held.code, Some(0), "{}", held.err);
    let refused = case.co("manager", &["staff", "lift", "--body-file", "-"], "stop all work");
    assert_eq!(refused.code, Some(1));
    assert!(
        refused
            .err
            .contains("UTC that lifted no hold holds exactly these words"),
        "{}",
        refused.err
    );
    let after = a_moment_from_now();
    case.conversation(&[
        (
            "0a1b2c3d-0000-4000-8000-000000000001",
            "2026-12-17T10:31:00.000Z",
            "stop all work",
        ),
        ("0a1b2c3d-0000-4000-8000-000000000002", &after, "go on"),
    ]);
    let lifted = case.co("manager", &["staff", "lift", "--body-file", "-"], "go on");
    assert_eq!((lifted.code, lifted.err.as_str()), (Some(0), ""));
    assert_eq!(
        lifted.out,
        "lifted\nsent M-0007 to every live member: dry-developer, dry-team-lead; rang the session of dry-developer\n"
    );
    assert_eq!(case.roster().hold, None);
    assert_eq!(case.ringer_held(), Some(false));
    assert_eq!(case.asked(), [HeldRoute::NAME, HeldRoute::NAME, HeldRoute::NAME]);
}

/// A lift naming a member ends a person's stop of it on words typed after the stop, and tells no one: its session
/// hears nothing until a person messages it in the app.
#[test]
fn a_lift_of_a_member_s_stop_ends_it() {
    let case = Case::new();
    case.daemon(None);
    case.hire();
    let lift = ["staff", "lift", "dev-9", "--body-file", "-"];
    let free = case.co("manager", &lift, "dev-9 go on");
    assert_eq!(
        (free.code, free.err.as_str()),
        (Some(1), "co: no stop of dev-9 stands\n")
    );
    case.stop(SignedDuration::from_secs(120));
    let typed = (Timestamp::now() - SignedDuration::from_secs(60))
        .strftime("%Y-%m-%dT%H:%M:%S%.3fZ")
        .to_string();
    case.conversation(&[("0a1b2c3d-0000-4000-8000-000000000003", &typed, "dev-9 go on")]);
    let developer = "local_developer".parse().expect("a session");
    assert!(case.hearing().stop_line(&developer).is_some(), "the stop stands");
    let ran = case.co("manager", &lift, "dev-9 go on");
    assert_eq!((ran.code, ran.err.as_str()), (Some(0), ""));
    assert_eq!(
        ran.out,
        "lifted the stop of dev-9: message their sessions in the app, for nothing else starts a turn there\n"
    );
    assert!(case.roster().lifted.contains_key("local_developer"));
    assert_eq!(case.hearing().stop_line(&developer), None);
    assert_eq!(case.asked(), Vec::<String>::new());
}

/// Words that hold a credential are refused before anything is written, typed into the session or not: the staff log
/// is pushed to the tasks branch.
#[test]
fn words_that_hold_a_credential_are_refused() {
    let case = Case::new();
    case.daemon(None);
    let words = format!("stop all ghp_{}", "a".repeat(36));
    case.conversation(&[(
        "0a1b2c3d-0000-4000-8000-000000000001",
        "2026-12-17T10:31:00.000Z",
        &words,
    )]);
    let ran = case.co("manager", &["staff", "hold", "--body-file", "-"], &words);
    assert_eq!(
        (ran.code, ran.err.as_str()),
        (
            Some(1),
            "co: the words hold a credential (ghp_aa…); the staff log is pushed to the tasks branch.\n"
        )
    );
    assert_eq!(case.roster().hold, None);
    assert_eq!(case.asked(), Vec::<String>::new());
}

/// A member who manages nothing is refused before any word is read against a conversation.
#[test]
fn a_developer_s_hold_is_refused() {
    let case = Case::new();
    case.daemon(None);
    let ran = case.co("developer", &["staff", "hold", "--body-file", "-"], "stop all work");
    assert_eq!(
        (ran.code, ran.err.as_str()),
        (Some(1), "co: a hold belongs to the manager\n")
    );
    assert_eq!(case.roster().hold, None);
    assert_eq!(case.asked(), Vec::<String>::new());
}

/// A second from now, as a transcript writes a prompt's time: a prompt typed after a hold made now.
fn a_moment_from_now() -> String {
    let later = Timestamp::now() + SignedDuration::from_secs(1);
    later.strftime("%Y-%m-%dT%H:%M:%S%.3fZ").to_string()
}
