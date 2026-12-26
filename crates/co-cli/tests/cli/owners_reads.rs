//! Whose reads on the owner's login the daemon runs, and what it says to the others.

use std::fs;
use std::process::{self, Command as Program, Stdio};
use std::sync::Arc;

use co_cli::cmd::daemon::installed::Installed;
use co_cli::cmd::daemon::reads::OwnersReads;
use co_command::ghapp::{Age, AppError, Mint, Scope};
use co_command::reads::{Answered, OwnersGh, READS, ReadRoute, Shown};
use co_core::daemon::{Caller, Handler as _, Reply, Route as _};
use co_core::{Build, Command, CommandRunner, Done, Refusal, RunError, SystemClock};
use co_messages::answer::{Asking, Identify};
use co_sys::Process;
use serde_json::value::to_raw_value;
use tempfile::TempDir;

/// No caller has a session.
struct Nobody;

impl Identify for Nobody {
    fn asking(&self, _: &Caller) -> Result<Asking, Refusal> {
        Err(Refusal::new("nobody's session"))
    }
}

/// The App, on ada's account alone.
struct App;

impl Mint for App {
    fn token(&self, _: &str, _: Scope) -> Result<String, AppError> {
        Err(AppError::NotHanded("no read asks for one".to_owned()))
    }

    fn reading(&self, account: &str, _: Age) -> Result<String, AppError> {
        match account {
            "ada" => Ok("reads".to_owned()),
            _ => Err(AppError::NotInstalled {
                owner: account.to_owned(),
                installed: vec!["ada".to_owned()],
            }),
        }
    }

    fn forget(&self, _: &str, _: &str) -> Result<(), AppError> {
        Ok(())
    }
}

/// A gh that prints its words.
struct Echo;

impl CommandRunner for Echo {
    fn run(&self, command: &Command) -> Result<Done, RunError> {
        Ok(Done {
            program: "gh".to_owned(),
            code: Some(0),
            signal: None,
            stdout: command.argv().join(" ").into_bytes(),
            stderr: Vec::new(),
        })
    }
}

/// The daemon's handler, in a company with an App.
struct Desk {
    reads: OwnersReads<Echo, SystemClock>,
    build: TempDir,
}

impl Desk {
    fn new() -> Desk {
        let build = tempfile::tempdir().expect("a build folder");
        fs::write(build.path().join("app.toml"), "").expect("the App's settings");
        Desk {
            reads: OwnersReads {
                gh: Some(OwnersGh::of(Echo, SystemClock, "gh".into(), "/home/ada".into())),
                mint: Arc::new(App),
                build: Build::at(build.path()),
                installed: Installed {
                    identify: Arc::new(Nobody),
                },
            },
            build,
        }
    }

    /// The reply to `words` of the process `pid`.
    fn ask(&self, pid: u32, words: &[&str]) -> Result<Answered, String> {
        let caller = Caller {
            pid: pid.cast_signed(),
            pid_version: Process(pid.cast_signed()).version().unwrap_or(0),
        };
        let ask = to_raw_value(words).expect("an ask");
        match self.reads.handle(&caller, ReadRoute::NAME, &ask) {
            Reply::Answer(answer) => Ok(serde_json::from_str(answer.get()).expect("an answer")),
            Reply::Refused(why) => Err(why),
        }
    }
}

const VIEW: [&str; 5] = ["pr", "view", "9", "-R", "ada/company"];

/// Break: answer another program, or run words that are no read.
#[test]
fn the_installed_co_alone_gets_a_read() {
    let desk = Desk::new();
    let shown = Answered::Shown(Shown {
        out: "gh pr view --repo=ada/company -- 9".to_owned(),
        err: String::new(),
        code: 0,
    });
    assert_eq!(desk.ask(process::id(), &VIEW), Ok(shown));
    let merge = desk.ask(process::id(), &["pr", "merge", "9", "-R", "ada/company"]);
    assert!(
        merge.as_ref().is_err_and(|why| why.contains("no `gh pr merge`")),
        "{merge:?}"
    );

    let mut other = Program::new("/bin/cat")
        .stdin(Stdio::piped())
        .spawn()
        .expect("another program");
    let refused = desk.ask(other.id(), &VIEW);
    drop(other.stdin.take());
    other.wait().expect("it ends");
    let why = refused.expect_err("a refusal");
    assert!(why.contains("the installed co alone"), "{why}");
}

/// Its own gh then reads. Break: answer [`Answered::Not`], which is the last word.
#[test]
fn a_daemon_that_reads_nothing_leaves_it_to_the_caller() {
    let mut desk = Desk::new();
    fs::remove_file(desk.build.path().join("app.toml")).expect("no App");
    assert!(desk.ask(process::id(), &VIEW).is_err());
    fs::write(desk.build.path().join("app.toml"), "").expect("the App's settings");
    desk.reads.gh = None;
    assert!(desk.ask(process::id(), &VIEW).is_err());
}

/// Break: count each process without a session by itself, or tell its own gh to go on once they are used up.
#[test]
fn callers_without_a_session_share_their_reads() {
    let desk = Desk::new();
    for _ in 0..READS {
        assert!(matches!(desk.ask(process::id(), &VIEW), Ok(Answered::Shown(_))));
    }
    let spent = desk.ask(process::id(), &VIEW).expect("an answer");
    assert!(
        matches!(&spent, Answered::Not(why) if why.contains("used up")),
        "{spent:?}"
    );
}
