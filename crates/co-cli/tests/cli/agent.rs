//! `co agent` on the binary: a job run by an `sh` script standing in for claude, and what `co usage` then counts for
//! the session that ran it.

use std::{
    error::Error,
    fs,
    io::Write as _,
    path::{
        Path,
        PathBuf,
    },
    process::{
        Command,
        Output,
        Stdio,
    },
    sync::Arc,
};

use co_core::{
    Build,
    Home,
    Live,
    Presence,
    StaffRow,
    daemon::StoreId,
};
use co_fixtures::Program as _;
use co_store::store::ReadStore;
use co_usage::{
    Ask,
    Document,
    JobSpend,
    Places,
    Tally,
    Tokens,
};
use jiff::Timestamp;
use tempfile::TempDir;

type Outcome<T = ()> = Result<T, Box<dyn Error>>;

/// The session the jobs are run from.
const SESSION: &str = "local_desk";

/// The result claude prints for an answered job, or for a failed one with `error` true.
fn printed(error: bool) -> String {
    format!(
        r#"{{"type":"result","is_error":{error},"result":"the answer","modelUsage":{{"claude-sonnet-5-5":{{"inputTokens":2,"outputTokens":40,"cacheReadInputTokens":2638,"cacheCreationInputTokens":762,"webSearchRequests":2,"costUSD":0.0215}}}},"total_cost_usd":0.0215}}"#
    )
}

/// What each job run by the stand-in spent.
fn spent() -> Tokens {
    Tokens {
        usd: 0.0215,
        ..Tokens::counted(2, 762, 2638, 40)
    }
}

/// A test store, a home, a folder the job reads, and a PATH whose claude prints a result.
struct Desk {
    root: TempDir,
}

impl Desk {
    fn open() -> Outcome<Desk> {
        let root = tempfile::tempdir()?;
        for folder in ["home", "tasks", "bin", "repo"] {
            fs::create_dir(root.path().join(folder))?;
        }
        let claude = root.path().join("bin/claude");
        claude.script("#!/bin/sh\ncat > /dev/null\ncat \"$HOME/printed\"\n")?;
        Ok(Desk { root })
    }

    fn folder(&self, name: &str) -> PathBuf {
        self.root.path().join(name)
    }

    /// `co agent` on "find the lock", run from `session`, claude printing `printed`.
    fn run(&self, session: Option<&str>, printed: &str) -> Outcome<Output> {
        fs::write(self.folder("home").join("printed"), printed)?;
        let mut child = Command::new(env!("CARGO_BIN_EXE_co"))
            .args(["agent", "--dir"])
            .arg(self.folder("repo"))
            .env_clear()
            .env("CO_STORE", self.folder("tasks"))
            .env("HOME", self.folder("home"))
            .env(
                "PATH",
                format!("{}:/bin:/usr/bin", self.folder("bin").display()),
            )
            .envs(session.map(|session| ("CLAUDE_CODE_HOST_SESSION_ID", session)))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        child
            .stdin
            .take()
            .ok_or("no standard input")?
            .write_all(b"find the lock")?;
        Ok(child.wait_with_output()?)
    }

    /// The places the store's daemon reads.
    fn places(&self) -> Outcome<Places> {
        let (home, id) = (
            Home::at(self.folder("home")),
            StoreId::of(&self.folder("tasks"))?,
        );
        let places = Places::of(
            &home,
            Path::new("/nonexistent"),
            self.folder("messages"),
            &home.state_dir(&id),
            &home.members_dir(&id),
        );
        Ok(Places {
            build: Build::at("/nonexistent/build"),
            ..places
        })
    }

    /// What `co usage` counts for the session, on the staff as dev-1, from the folders the store's daemon reads.
    fn usage(&self) -> Outcome<Document> {
        let tally = Tally::new(
            self.places()?,
            Arc::new(ReadStore::folder(self.folder("tasks"))),
            Live::default(),
        );
        tally.first_pass();
        let staff = StaffRow {
            session: SESSION.to_owned(),
            name: "dev-1".to_owned(),
            role: "developer".to_owned(),
            hired: String::new(),
            state: Presence::Idle,
            since: None,
            unread: 0,
            woke: None,
            limits: Vec::new(),
            older_settings: false,
        };
        let ask = Ask {
            tasks: Vec::new(),
            staff: Some(vec![staff]),
            since: None,
        };
        Ok(tally.answer(&ask, Timestamp::now()))
    }
}

#[test]
fn a_job_counts_for_the_session_that_ran_it() -> Outcome {
    let desk = Desk::open()?;
    let started = Timestamp::now();

    let done = desk.run(Some(SESSION), &printed(false))?;

    assert_eq!(done.status.code(), Some(0), "{done:?}");
    assert_eq!(String::from_utf8(done.stdout)?, "the answer\n");
    let line = fs::read(desk.places()?.jobs.log(SESSION))?;
    let job: JobSpend = serde_json::from_slice(&line)?;
    assert!((started..=Timestamp::now()).contains(&job.at), "{job:?}");
    assert_eq!(
        (job.model.as_str(), job.tokens, job.searches),
        ("claude-sonnet-5-5", spent(), 2)
    );
    let usage = desk.usage()?;
    assert_eq!(usage.jobs[SESSION], spent());
    assert!(usage.untied.is_empty(), "{usage:?}");

    desk.run(Some(SESSION), &printed(false))?;
    assert_eq!(desk.usage()?.jobs[SESSION].output, 80);
    Ok(())
}

#[test]
fn a_job_that_failed_counts_what_it_spent() -> Outcome {
    let desk = Desk::open()?;

    let done = desk.run(Some(SESSION), &printed(true))?;

    assert_eq!(done.status.code(), Some(1), "{done:?}");
    assert_eq!(String::from_utf8(done.stdout)?, "");
    assert_eq!(desk.usage()?.jobs[SESSION], spent());
    Ok(())
}

#[test]
fn a_job_run_from_no_session_answers_and_says_it_is_not_counted() -> Outcome {
    let desk = Desk::open()?;

    let done = desk.run(None, &printed(false))?;

    assert_eq!(done.status.code(), Some(0), "{done:?}");
    assert_eq!(String::from_utf8(done.stdout)?, "the answer\n");
    let said = String::from_utf8(done.stderr)?;
    assert!(said.contains("does not count this job"), "{said}");
    Ok(())
}

#[test]
fn a_job_whose_log_cannot_be_written_still_answers_and_says_it_is_not_counted() -> Outcome
{
    let desk = Desk::open()?;
    let log = desk.places()?.jobs.log(SESSION);
    let folder = log.parent().ok_or("no folder")?;
    fs::create_dir_all(folder.parent().ok_or("no members' folder")?)?;
    fs::write(folder, "a file where the folder belongs")?;

    let done = desk.run(Some(SESSION), &printed(false))?;

    assert_eq!(done.status.code(), Some(0), "{done:?}");
    assert_eq!(String::from_utf8(done.stdout)?, "the answer\n");
    let said = String::from_utf8(done.stderr)?;
    assert!(said.contains("does not count this job"), "{said}");
    Ok(())
}
