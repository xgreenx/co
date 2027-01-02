//! The ringer's waker: a down member's session resumed headless through co-staff's `Resume`, against a `claude`
//! script on its `PATH`, its answers read as co-watch's ring port types them.

use std::{
    error::Error,
    ffi::OsString,
    fs,
    io,
    path::PathBuf,
    sync::{
        Arc,
        LazyLock,
    },
    thread,
};

use co_cli::wake::Resumer;
use co_core::{
    At,
    Build,
    CompanySession,
    Home,
};
use co_fixtures::{
    Program,
    Suite,
    staff::hired,
    store::GitStore,
    tasks::TaskFolder,
};
use co_session::{
    session::SessionId,
    summon::WAKE_LIMIT,
};
use co_staff::wake::Resume;
use co_store::{
    roster::{
        Began,
        Change,
        FOLDER,
        Holds,
    },
    store::{
        Store,
        StoreError,
    },
};
use co_watch::ring::{
    Wake,
    WakeEnd,
    Waker,
};

/// The conversation a wake resumes.
const RESUMED: &str = "0f6d3a52-8a5e-4c39-9a11-6d1f2b7c4e01";
/// The conversation a wake prints it continued in.
const CONTINUED: &str = "7b2e9c14-3d6f-4a80-b5c2-1e9d8f0a6b37";

static HIRED: LazyLock<String> = LazyLock::new(|| {
    hired(
        "2026-12-17T10:33:00+00:00",
        "local_peer",
        "dev-2",
        "developer",
    )
});

/// A folder with `bin/claude` in it, a resume whose wakes find that claude first, and a store whose staff holds
/// `local_peer` as the developer dev-2.
struct Fake {
    dir: Suite,
    resume: Resume,
    _git: GitStore,
    store: Arc<Store>,
}

impl Fake {
    /// A claude that records its arguments in `argv` and then runs `body` as a shell script.
    fn claude(body: &str) -> Fake {
        let dir = Suite::open().expect("a temporary folder");
        let bin = dir.root().join("bin");
        fs::create_dir(&bin).expect("a bin folder");
        let script = bin.join("claude");
        let out = dir.root().display();
        script
            .script(&format!(
                "#!/bin/sh\nprintf '%s\\n' \"$@\" > '{out}/argv'\n{body}\n"
            ))
            .expect("the script");
        let path = format!("{}:/usr/bin:/bin", bin.display());
        let resume = Resume {
            co: "co".to_owned(),
            model: "m".to_owned(),
            folder: dir.root().join("wakes"),
            home: Home::at("/Users/someone"),
            build: Build::compiled(),
            settings: None,
            env: vec![(OsString::from("PATH"), OsString::from(path))],
            deadline: WAKE_LIMIT.unsigned_abs(),
        };
        let git = GitStore::open();
        let store = git.store();
        store
            .log(FOLDER, "hire", |_| {
                Ok::<_, StoreError>(vec![HIRED.to_owned()])
            })
            .expect("a staff line");
        Fake {
            dir,
            resume,
            _git: git,
            store: Arc::new(store),
        }
    }

    /// `local_peer`'s wake for `M-0001`, resuming [`RESUMED`] in the fake's folder.
    fn wake(&self) -> Wake {
        Wake {
            member: peer(),
            claude: RESUMED.parse().expect("a session id"),
            empty: false,
            cwd: self.dir.root().to_owned(),
            unread: vec!["M-0001".parse().expect("a message id")],
        }
    }

    /// Wakes `local_peer`: its answer, and the pids it launched.
    fn launch(
        &self,
        mut launched: impl FnMut(u32) -> io::Result<()>,
    ) -> Result<Option<SessionId>, WakeEnd> {
        let waker: &dyn Waker = &self.waker();
        waker.launch(&self.wake(), &mut launched)
    }

    /// The arguments the last claude ran with.
    fn argv(&self) -> Vec<String> {
        fs::read_to_string(self.path("argv"))
            .expect("the arguments")
            .lines()
            .map(String::from)
            .collect()
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.root().join(name)
    }

    fn waker(&self) -> Resumer {
        Resumer::new(self.resume.clone(), Arc::clone(self.store.reading()))
    }
}

fn peer() -> CompanySession {
    "local_peer".parse().expect("a company session")
}

fn printing(result: &str) -> String {
    format!("printf '%s' '{result}'")
}

#[test]
fn a_wake_resumes_its_conversation_and_answers_the_one_it_printed() {
    let fake = Fake::claude(&printing(&format!(r#"{{"session_id": "{CONTINUED}"}}"#)));
    let mut pids = Vec::new();
    let answer = fake.launch(|pid| {
        pids.push(pid);
        Ok(())
    });
    assert_eq!(answer, Ok(Some(CONTINUED.parse().expect("a session id"))));
    assert_eq!(pids.len(), 1);
    let argv = fake.argv();
    assert_eq!(argv[..3], ["-p", "--resume", RESUMED]);
    assert!(
        argv.last()
            .is_some_and(|prompt| prompt.contains("(M-0001)")),
        "{argv:?}"
    );
    assert_eq!(
        fake.waker().ended(&peer()),
        Ok(Some(CONTINUED.parse().expect("a session id")))
    );
}

/// Breaks: resume the conversation, and a member that begins anew reads all of its last one again; or name none, and its chat
/// opens one that nobody goes on in.
#[test]
fn a_wake_of_a_member_that_begins_anew_begins_under_the_name_of_its_conversation() {
    let fake = Fake::claude(&printing(&format!(r#"{{"session_id": "{CONTINUED}"}}"#)));
    let wake = Wake {
        empty: true,
        ..fake.wake()
    };
    let answer = fake.waker().launch(&wake, &mut |_| Ok(()));
    assert_eq!(answer, Ok(Some(CONTINUED.parse().expect("a session id"))));
    let argv = fake.argv();
    assert_eq!(argv[..3], ["-p", "--session-id", RESUMED]);
    assert!(!argv.iter().any(|flag| flag == "--resume"), "{argv:?}");
}

#[test]
fn the_ringer_holds_a_resumer_and_wakes_on_a_thread_of_its_own() {
    let fake = Fake::claude(&printing(&format!(r#"{{"session_id": "{CONTINUED}"}}"#)));
    // The ringer's port: a waker it keeps for as long as it runs.
    let waker: Arc<dyn Waker> = Arc::new(fake.waker());
    let wake = fake.wake();
    let woken = thread::spawn({
        let waker = Arc::clone(&waker);
        move || waker.launch(&wake, &mut |_| Ok(()))
    });
    assert_eq!(
        woken.join().expect("the wake's thread ends"),
        Ok(Some(CONTINUED.parse().expect("a session id")))
    );
}

#[test]
fn a_printed_conversation_that_is_no_session_id_reads_as_none() {
    let fake = Fake::claude(&printing(r#"{"session_id": "c-next"}"#));
    assert_eq!(fake.launch(|_| Ok(())), Ok(None));
    assert_eq!(fake.waker().ended(&peer()), Ok(None));
}

#[test]
fn a_failed_wake_ends_failed_with_what_claude_said() {
    let fake = Fake::claude(&format!(
        "{}\nexit 1",
        printing(r#"{"is_error": true, "result": "boom"}"#)
    ));
    assert_eq!(
        fake.launch(|_| Ok(())),
        Err(WakeEnd::Failed("claude exit 1: boom".to_owned()))
    );
    assert_eq!(
        fake.waker().ended(&peer()),
        Err(WakeEnd::Failed("claude: boom".to_owned()))
    );
}

#[test]
fn a_wake_that_printed_nothing_was_cut() {
    let fake = Fake::claude("exit 0");
    assert_eq!(
        fake.waker().ended(&peer()),
        Err(WakeEnd::Cut("claude printed no result".to_owned()))
    );
}

#[test]
fn a_launch_whose_pid_was_not_kept_fails_and_runs_no_wake() {
    let fake = Fake::claude(&printing(&format!(r#"{{"session_id": "{CONTINUED}"}}"#)));
    let answer = fake.launch(|_| Err(io::Error::other("ring.json is read-only")));
    assert!(
        matches!(&answer, Err(WakeEnd::Failed(why)) if why.contains("ring.json is read-only")),
        "{answer:?}"
    );
}

#[test]
fn a_wakes_context_is_its_last_calls() {
    let usage = r#"{"usage": {"iterations": [{"input_tokens": 1, "cache_read_input_tokens": 2, "cache_creation_input_tokens": 3}, {"input_tokens": 10, "cache_read_input_tokens": 200, "cache_creation_input_tokens": 3000}]}}"#;
    let fake = Fake::claude(&printing(usage));
    fake.launch(|_| Ok(())).expect("the wake ran");
    assert_eq!(fake.waker().context(&peer()), Some(3210));
    assert_eq!(Fake::claude("exit 0").waker().context(&peer()), None);
}

/// Breaks: take the window every session starts with, and a role with a higher size is told of as too large; or a lower size,
/// at which co shortens chats and no wake.
#[test]
fn a_member_s_conversation_is_compacted_at_its_role_s_size() -> Result<(), Box<dyn Error>>
{
    let mut fake = Fake::claude("exit 0");
    assert_eq!(fake.waker().compacted_at(&peer()), Some(400_000));
    let build = fake.dir.root().join("build");
    fs::create_dir(&build)?;
    let roles = |own: &str| {
        format!(
            "[common]\ncompact_at = 400000\n[role.manager]\n[role.developer]\n{own}\n"
        )
    };
    fs::write(build.join("roles.toml"), roles("compact_at = 500000"))?;
    fake.resume.build = Build::at(&build);
    assert_eq!(fake.waker().compacted_at(&peer()), Some(500_000));
    fs::write(build.join("roles.toml"), roles("compact_at = 300000"))?;
    assert_eq!(fake.waker().compacted_at(&peer()), Some(400_000));
    Ok(())
}

/// Break: go by the role alone, and a wake that reviews is told of as too large.
#[test]
fn a_wake_that_reviews_has_the_size_of_a_review() -> Result<(), Box<dyn Error>> {
    let mut fake = Fake::claude("exit 0");
    let build = fake.dir.root().join("build");
    fs::create_dir(&build)?;
    fs::write(
        build.join("roles.toml"),
        "[common]\ncompact_at = 400000\nreview_compact_at = 600000\n[role.developer]\n",
    )?;
    fs::write(
        build.join("exchange.toml"),
        "for = \"all\"\nbegins = \"begins.jsonl\"\n",
    )?;
    fake.resume.build = Build::at(&build);
    let at: At = "2026-12-17T10:34:00+00:00".parse()?;
    let compacted_at = |action: &str| -> Result<Option<u64>, Box<dyn Error>> {
        let began = Change::Began(Began {
            at,
            session: "local_peer".to_owned(),
            conversation: RESUMED.to_owned(),
            empty: false,
        });
        let holds = Change::Holds(Holds {
            at,
            session: "local_peer".to_owned(),
            conversation: RESUMED.to_owned(),
            actions: vec![action.parse()?],
            begun: true,
            given: Vec::new(),
        });
        let rows = [began, holds];
        fake.store.write(|write| write.add_rows(&rows, "holds"))?;
        Ok(fake.waker().compacted_at(&peer()))
    };
    assert_eq!(compacted_at("developer/review/acme/shop#7")?, Some(600_000));
    assert_eq!(compacted_at("developer/work/T-0001/Page")?, Some(400_000));
    Ok(())
}

/// Break: ask the staff alone, and a manager whom only an open task names is told of as too large.
#[test]
fn a_manager_whom_only_a_task_names_is_compacted_at_the_manager_s_size()
-> Result<(), Box<dyn Error>> {
    let folder = TaskFolder::open();
    folder.staffed();
    let store = folder.store();
    assert!(store.roster()?.by_session("local_manager").is_none());
    let fake = Fake::claude("exit 0");
    let waker = Resumer::new(fake.resume, Arc::clone(store.reading()));
    assert_eq!(waker.compacted_at(&"local_manager".parse()?), Some(600_000));
    Ok(())
}
