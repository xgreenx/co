//! Whom the daemon hands a session of an AWS account.

use std::fs;
use std::process::{self, Command as Spawn, Stdio};
use std::sync::Arc;

use co_cli::cmd::daemon::installed::Installed;
use co_cli::cmd::daemon::sessions::AwsSessions;
use co_command::aws::{Session, SessionRoute, Sessions, Wanted};
use co_core::daemon::{Caller, Handler as _, Reply, Route as _};
use co_core::{Build, Command, CommandRunner, Done, Refusal, RunError};
use co_fixtures::clock::StoppedAt;
use co_messages::answer::{Asking, Identify};
use co_sys::Process;
use serde_json::value::to_raw_value;
use tempfile::TempDir;

/// Every caller is a member, or none is.
enum Roster {
    Member,
    Nobody,
}

impl Identify for Roster {
    fn asking(&self, _: &Caller) -> Result<Asking, Refusal> {
        match self {
            Roster::Member => Ok(Asking {
                name: "dev-1".parse().expect("a name"),
                member: "local_1".parse().expect("a session"),
                session: "local_1".parse().expect("a session"),
            }),
            Roster::Nobody => Err(Refusal::new("nobody's session")),
        }
    }
}

/// The sign-in program and curl, which both give a session.
struct Programs;

impl CommandRunner for Programs {
    fn run(&self, command: &Command) -> Result<Done, RunError> {
        let program = command.argv()[0].clone();
        let stdout = match program.as_str() {
            "curl" => {
                r#"{"AssumeRoleResponse":{"AssumeRoleResult":{"Credentials":{"AccessKeyId":"HANDED","SecretAccessKey":"key","SessionToken":"token","Expiration":1769861700}}}}"#
            }
            _ => {
                r#"{"Version":1,"AccessKeyId":"OWN","SecretAccessKey":"own-key","SessionToken":"own-token","Expiration":"2026-01-31T13:00:00Z"}"#
            }
        };
        Ok(Done {
            program,
            code: Some(0),
            signal: None,
            stdout: stdout.into(),
            stderr: Vec::new(),
        })
    }
}

/// The daemon's handler, in a company with an AWS account.
struct Desk {
    sessions: AwsSessions<Programs, StoppedAt>,
    build: TempDir,
}

impl Desk {
    fn new(callers: Roster) -> Desk {
        let build = tempfile::tempdir().expect("a build folder");
        let table = Build::compiled().path().join("aws.toml");
        fs::copy(table, build.path().join("aws.toml")).expect("the shipped table");
        let noon = StoppedAt("2026-01-31T12:00:00Z".parse().expect("a time"));
        Desk {
            sessions: AwsSessions {
                sessions: Some(Sessions::of(Programs, noon)),
                build: Build::at(build.path()),
                installed: Installed {
                    identify: Arc::new(callers),
                },
            },
            build,
        }
    }

    /// The reply to the process `pid`, which wants a session of `profile`.
    fn ask(&self, pid: u32, profile: &str) -> Result<Session, String> {
        let caller = Caller {
            pid: pid.cast_signed(),
            pid_version: Process(pid.cast_signed()).version().unwrap_or(0),
        };
        let wanted = Wanted {
            profile: profile.to_owned(),
        };
        let ask = to_raw_value(&wanted).expect("an ask");
        match self.sessions.handle(&caller, SessionRoute::NAME, &ask) {
            Reply::Answer(answer) => Ok(serde_json::from_str(answer.get()).expect("an answer")),
            Reply::Refused(why) => Err(why),
        }
    }
}

/// Break: hand out the session that the daemon signs in with.
#[test]
fn a_member_gets_a_session_of_a_profile_in_the_table() {
    let session = Desk::new(Roster::Member).ask(process::id(), "test").expect("a session");
    assert_eq!(session.access_key_id, "HANDED");
}

/// Break: answer without a look at the caller's program.
#[test]
fn another_program_gets_no_session() {
    let mut other = Spawn::new("/bin/cat")
        .stdin(Stdio::piped())
        .spawn()
        .expect("another program");
    let refused = Desk::new(Roster::Member).ask(other.id(), "test");
    drop(other.stdin.take());
    other.wait().expect("it ends");
    let why = refused.expect_err("a refusal");
    assert!(why.contains("the installed co alone"), "{why}");
}

/// AWS's own log would name nobody. Break: hand one out under a name that the caller's chain does not give.
#[test]
fn a_caller_that_is_no_member_gets_no_session() {
    let why = Desk::new(Roster::Nobody)
        .ask(process::id(), "test")
        .expect_err("a refusal");
    assert_eq!(why, "nobody's session");
}

/// Break: sign in for a daemon that tries a version over a copy of the store.
#[test]
fn a_daemon_over_a_copy_hands_out_no_session() {
    let mut desk = Desk::new(Roster::Member);
    desk.sessions.sessions = None;
    let why = desk.ask(process::id(), "test").expect_err("a refusal");
    assert!(why.contains("over a copy of the store"), "{why}");
}

/// Break: answer as if no profile fitted.
#[test]
fn a_company_without_the_table_hands_out_none() {
    let desk = Desk::new(Roster::Member);
    fs::remove_file(desk.build.path().join("aws.toml")).expect("no table");
    let why = desk.ask(process::id(), "test").expect_err("a refusal");
    assert!(why.contains("the company has no aws.toml"), "{why}");
}
