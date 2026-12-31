//! The publisher: what it pushes to origin's `tasks` branch, when it stops, and the App login it refuses without.

use std::{
    collections::BTreeMap,
    fs,
    io::{
        self,
        Write as _,
    },
    path::{
        Path,
        PathBuf,
    },
    process::{
        Command,
        Stdio,
    },
    sync::{
        Arc,
        LazyLock,
        atomic::{
            AtomicUsize,
            Ordering,
        },
        mpsc,
    },
    thread,
    time::{
        Duration,
        Instant,
    },
};

use co_core::{
    Build,
    Command as Run,
    CommandRunner,
    Config,
    Created,
    Done,
    Routing,
    RunError,
    System,
    Titled,
    company::OWNER,
};
use co_fixtures::{
    Program,
    clock::StoppedAt,
    store::{
        Clones,
        command,
        git,
    },
    tasks::session,
};
use co_github::Carried;
use co_store::{
    Judged,
    Unjudged,
    board::Table,
    origin::{
        Origin,
        OriginError,
    },
    publish::{
        AT_ONCE,
        AppLogin,
        LoginError,
        Logs,
        Pause,
        PublishError,
        Publisher,
        Push,
        Spawn,
        Stall,
        TOGETHER,
        UNPUBLISHED,
        Woke,
    },
    store::{
        Store,
        StoreError,
        Writer,
        Writers,
    },
    task::{
        LoadError,
        NoCarry,
    },
};
use jiff::Timestamp;
use serde::Deserialize;

/// The build's routing.
static ROUTING: LazyLock<Routing> = LazyLock::new(|| {
    Config::load(&Build::compiled())
        .expect("the build's config")
        .routing
});

/// The App's helper as `.claude/settings.json` names it: a program the shell runs, under the home.
const HELPER: &str = "bin/gh-app";

/// A main checkout whose store publishes to the origin of `clones`, with the App's git settings in its
/// `.claude/settings.json` and the helper they name in `home`.
struct Main {
    clones: Clones,
    checkout: PathBuf,
    home: PathBuf,
}

impl Main {
    fn open() -> Main {
        let clones = Clones::open();
        let checkout = clones.clone("main");
        let home = clones.dir().join("home");
        fs::create_dir_all(home.join("bin")).expect("the home's bin");
        fs::write(home.join(HELPER), "#!/bin/sh\n").expect("the helper");
        Main::settings(&checkout, &app_settings(""));
        Main {
            clones,
            checkout,
            home,
        }
    }

    fn settings(checkout: &Path, text: &str) {
        fs::create_dir_all(checkout.join(".claude")).expect("the settings folder");
        fs::write(checkout.join(".claude").join("settings.json"), text)
            .expect("the settings");
    }

    fn store(&self) -> Store {
        self.clones.store(&self.checkout, Writers::Any)
    }

    fn login(&self) -> AppLogin {
        AppLogin::of(&self.checkout, &self.home).expect("the App's settings")
    }

    /// The address the company's settings name: the origin the clone was made from.
    fn address(&self) -> Origin {
        Origin::at(self.clones.dir().join("origin.git").display().to_string())
    }

    /// One write: one commit on the store's branch.
    fn write(store: &Store, line: &str) {
        store
            .log("reminders", "reminder", |_| {
                Ok::<_, StoreError>(vec![line.to_owned()])
            })
            .expect("the write");
    }

    /// Origin's `tasks` branch; empty when it has none.
    fn origin(&self) -> String {
        let shown = command(&self.clones.dir().join("origin.git"))
            .args(["rev-parse", "--verify", "-q", "refs/heads/tasks"])
            .output()
            .expect("git runs");
        String::from_utf8_lossy(&shown.stdout).trim().to_owned()
    }

    /// The store's branch.
    fn heads(&self) -> String {
        git(&self.checkout, &["rev-parse", "refs/heads/tasks"])
            .trim()
            .to_owned()
    }

    /// How many commits origin's `tasks` branch holds.
    fn origin_count(&self) -> usize {
        git(
            &self.clones.dir().join("origin.git"),
            &["rev-list", "--count", "refs/heads/tasks"],
        )
        .trim()
        .parse()
        .expect("a count")
    }

    /// `count` empty commits on the store's branch, by fast-import, as a backlog of writes leaves them.
    fn write_behind(&self, count: usize) {
        let mut stream = String::new();
        for n in 0..count {
            let parent = if n == 0 {
                format!("from {}\n", self.heads())
            } else {
                String::new()
            };
            stream.push_str(&format!(
                "commit refs/heads/tasks\ncommitter t <t@t> {} +0000\ndata 2\n{}\n{parent}\n",
                1_700_000_000 + n,
                n % 10
            ));
        }
        let mut import = command(&self.checkout)
            .args(["fast-import", "--quiet", "--force"])
            .stdin(Stdio::piped())
            .spawn()
            .expect("fast-import runs");
        import
            .stdin
            .take()
            .expect("its input")
            .write_all(stream.as_bytes())
            .expect("the stream");
        assert!(import.wait().expect("fast-import ends").success());
    }
}

/// The App's settings as the live `.claude/settings.json` gives them: the helpers reset, then the App's, then
/// `extra` settings counted after them.
fn app_settings(extra: &str) -> String {
    let count = 2 + extra.matches("GIT_CONFIG_KEY_").count();
    format!(
        r#"{{"env": {{"GIT_CONFIG_COUNT": "{count}", "GIT_CONFIG_KEY_0": "credential.helper", "GIT_CONFIG_VALUE_0": "",
           "GIT_CONFIG_KEY_1": "credential.https://github.com.helper",
           "GIT_CONFIG_VALUE_1": "!\"$HOME/{HELPER}\" git-credential", "GIT_TERMINAL_PROMPT": "0"{extra}}}}}"#
    )
}

/// What git's trace says of a path-limited log's changed-path filters: how many commits it walked had none, and how
/// many a filter showed left the path alone.
#[derive(Debug, Deserialize)]
struct Filters {
    filter_not_present: u64,
    definitely_not: u64,
}

impl Filters {
    /// The filters `git log -- <path>` read in `store`, from the statistics its trace prints; None when it read none.
    fn of(store: &Store, trace: &Path, path: &str) -> Option<Filters> {
        let logged = command(store.root())
            .env("GIT_TRACE2_PERF", trace)
            .args(["log", "--format=%H", "--", path])
            .output()
            .expect("git runs");
        assert!(
            logged.status.success(),
            "{}",
            String::from_utf8_lossy(&logged.stderr)
        );
        let traced = fs::read_to_string(trace).unwrap_or_default();
        let statistics = traced
            .lines()
            .find_map(|line| line.split_once("statistics:"))?
            .1;
        Some(serde_json::from_str(statistics).expect("the filters' statistics"))
    }
}

/// A pause the test never expects: every push it drives lands or stops without one.
struct Never;

impl Pause for Never {
    fn until_change(&mut self, _until: Option<Instant>) -> io::Result<Woke> {
        panic!("the publisher paused")
    }
}

/// A pause whose time comes at once, and which is never without one.
struct Due;

impl Pause for Due {
    fn until_change(&mut self, until: Option<Instant>) -> io::Result<Woke> {
        until.expect("a time");
        Ok(Woke::Due)
    }
}

/// A pause that ends the run at the first wait without a time: how often it was asked for each kind.
#[derive(Default)]
struct Stop {
    timed: usize,
    untimed: usize,
}

impl Pause for Stop {
    fn until_change(&mut self, until: Option<Instant>) -> io::Result<Woke> {
        if until.is_some() {
            self.timed += 1;
            return Ok(Woke::Due);
        }
        self.untimed += 1;
        Err(io::Error::other("the test stops the run here"))
    }
}

#[test]
fn a_commit_is_pushed_once() {
    let main = Main::open();
    let store = main.store();
    Main::write(&store, "{}");
    let mut publisher = Publisher::new(&store, &ROUTING, main.login(), main.address());
    let mut told = Vec::new();

    publisher
        .run(&mut Never, &mut |stall| told.push(stall))
        .expect("the run");

    assert_eq!(main.origin(), main.heads());
    assert!(told.is_empty(), "{told:?}");
    let held = publisher.lock().expect("the lock").expect("free");
    assert_eq!(publisher.turn(&held).expect("a turn"), Push::Clean);
}

/// A task's writes leave its `status.md` to the publisher, which commits it once before the push. Breaks: render it in each
/// write; push before it is left; commit it again though it reads the same.
#[test]
fn a_task_s_status_is_left_once_before_the_push() {
    let main = Main::open();
    let store = main.store().publishing(Spawn::new(
        "/usr/bin/true".into(),
        main.home.join("publish.log"),
    ));
    let session = session("local_m");
    let mut writer = Writer {
        session: &session,
        routing: &ROUTING,
        carry: &mut NoCarry,
    };
    let created = store.write(|write| {
        write.create(
            Created {
                title: "One".into(),
                repos: vec!["acme/r".to_owned()],
                differs: None,
            },
            "",
            writer.again(),
            &Build::compiled(),
        )
    });
    let mut task = created.expect("a task");
    for title in ["Two", "Three"] {
        let titled = Titled {
            title: title.to_owned(),
        };
        let writer = Writer {
            session: &session,
            routing: &ROUTING,
            carry: &mut NoCarry,
        };
        let written = store.append(
            &task.id,
            |_| Ok::<_, LoadError>(titled.clone().into()),
            writer,
            None,
        );
        task = written.expect("an event");
    }
    let log = format!("{}/status.md", task.id);
    let commits = || git(&main.checkout, &["log", "--format=%s", "tasks", "--", &log]);
    assert_eq!(commits(), "");
    assert!(!store.root().join(&log).exists());

    let mut publisher = Publisher::new(&store, &ROUTING, main.login(), main.address());
    publisher.run(&mut Due, &mut |_| {}).expect("the run");
    let shown = git(
        &main.clones.dir().join("origin.git"),
        &["show", &format!("tasks:{log}")],
    );
    assert_eq!(shown, task.status(&ROUTING, &mut NoCarry));
    assert_eq!(commits(), "status\n");

    Main::write(&store, "{}");
    publisher.run(&mut Due, &mut |_| {}).expect("the run");
    assert_eq!(commits(), "status\n");
    assert_eq!(main.origin(), main.heads());

    let titled = Titled {
        title: "Four".to_owned(),
    };
    let writer = Writer {
        session: &session,
        routing: &ROUTING,
        carry: &mut NoCarry,
    };
    let written = store.append(
        &task.id,
        |_| Ok::<_, LoadError>(titled.clone().into()),
        writer,
        None,
    );
    let task = written.expect("an event");
    let held = publisher.lock().expect("the lock").expect("free");
    assert_eq!(publisher.turn(&held).expect("a turn"), Push::Pushed);
    let shown = git(
        &main.clones.dir().join("origin.git"),
        &["show", &format!("tasks:{log}")],
    );
    assert_eq!(shown, task.status(&ROUTING, &mut NoCarry));
}

/// Without an App no push starts, and the statuses are left all the same. Breaks: leave none; or let the write that leaves
/// them start the next publisher, which leaves them again, without an end.
#[test]
fn a_store_that_cannot_push_gets_its_statuses_and_starts_no_publisher_by_it() {
    let main = Main::open();
    let session = session("local_m");
    let mut writer = Writer {
        session: &session,
        routing: &ROUTING,
        carry: &mut NoCarry,
    };
    let started = main.clones.dir().join("publish.log");
    let store = main
        .store()
        .publishing(Spawn::new("/usr/bin/true".into(), started.clone()));
    let created = store.write(|write| {
        write.create(
            Created {
                title: "One".into(),
                repos: vec!["acme/r".to_owned()],
                differs: None,
            },
            "",
            writer.again(),
            &Build::compiled(),
        )
    });
    let task = created.expect("a task");
    let status = store.root().join(&task.id).join("status.md");
    assert!(!status.exists());
    fs::remove_file(&started).expect("the write started one");

    for _ in 0..2 {
        store
            .leave_unpushed_statuses(&ROUTING)
            .expect("they are left");
        let read = fs::read_to_string(&status).expect("the status");
        assert_eq!(read, task.status(&ROUTING, &mut NoCarry));
        assert!(!started.exists());
    }
}

/// Breaks: push to `origin` by its name, or skip the comparison, and the store's commits land where `origin` points; or go
/// without a remote where the settings name one and `origin` is gone.
#[test]
fn a_push_goes_nowhere_while_origin_names_another_repository() {
    let main = Main::open();
    let store = main.store();
    Main::write(&store, "{}");
    let elsewhere = main.clones.dir().join("elsewhere.git");
    git(
        main.clones.dir(),
        &["init", "-q", "--bare", "elsewhere.git"],
    );
    let named = elsewhere.display().to_string();
    git(&main.checkout, &["remote", "set-url", "origin", &named]);
    let mut publisher = Publisher::new(&store, &ROUTING, main.login(), main.address());
    let held = publisher.lock().expect("the lock").expect("free");

    let refused = publisher.turn(&held);

    let Err(PublishError::Origin(OriginError::Elsewhere {
        named: said,
        address,
    })) = refused
    else {
        panic!("{refused:?}")
    };
    assert_eq!(said.trim(), named);
    assert_eq!(
        address,
        main.clones.dir().join("origin.git").display().to_string()
    );
    assert_eq!(main.origin(), "");
    assert_eq!(git(&elsewhere, &["for-each-ref"]), "");

    git(&main.checkout, &["remote", "remove", "origin"]);
    let refused = publisher.turn(&held);
    let Err(PublishError::Origin(OriginError::Elsewhere { named: said, .. })) = refused
    else {
        panic!("{refused:?}")
    };
    assert_eq!(said, "missing");
    assert_eq!(main.origin(), "");
}

/// A push leaves the store's commit-graph holding every commit with its changed-path filters, so a path-limited log
/// opens no commit that left the path alone.
/// Break: drop the commit-graph write from the upkeep; the log reads no filter.
#[test]
fn a_push_writes_the_commit_graph_with_its_changed_path_filters() {
    let main = Main::open();
    let store = main.store();
    for n in 0..3 {
        Main::write(&store, &format!("{{\"n\": {n}}}"));
    }

    Publisher::new(&store, &ROUTING, main.login(), main.address())
        .run(&mut Never, &mut |stall| panic!("{stall:?}"))
        .expect("the run");

    let trace = main.clones.dir().join("trace.txt");
    let filters = Filters::of(&store, &trace, ".gitignore")
        .expect("the log read the graph's filters");
    assert_eq!(filters.filter_not_present, 0, "{filters:?}");
    assert!(
        filters.definitely_not >= 3,
        "the three writes left .gitignore alone: {filters:?}"
    );
}

/// Breaks: let a remote named as the address through, or part key from value at a space, and the push goes elsewhere.
#[test]
fn a_remote_named_as_the_address_or_a_base_with_a_space_stops_the_push() {
    for setting in [
        "remote.{address}.pushurl",
        "url./a base/with a space.pushInsteadOf",
    ] {
        let main = Main::open();
        let store = main.store();
        Main::write(&store, "{}");
        let address = main.clones.dir().join("origin.git").display().to_string();
        let key = setting.replace("{address}", &address);
        let value = if key.starts_with("remote.") {
            "/elsewhere.git"
        } else {
            &address
        };
        git(&main.checkout, &["config", &key, value]);
        let mut publisher =
            Publisher::new(&store, &ROUTING, main.login(), main.address());
        let held = publisher.lock().expect("the lock").expect("free");

        let refused = publisher.turn(&held);

        let Err(PublishError::Origin(OriginError::Rewritten { key: said, .. })) =
            &refused
        else {
            panic!("{key}: {refused:?}")
        };
        assert_eq!(said.to_lowercase(), key.to_lowercase());
        assert_eq!(main.origin(), "", "{key}");
    }
}

/// The system's git, where a write lands on the store's branch just as a push starts, as another session's would.
struct WritesDuringPush {
    tasks: PathBuf,
}

impl CommandRunner for WritesDuringPush {
    fn run(&self, command: &Run) -> Result<Done, RunError> {
        if command.argv().iter().any(|arg| arg == "push") {
            git(
                &self.tasks,
                &["commit", "-q", "--allow-empty", "-m", "during the push"],
            );
        }
        System::default().run(command)
    }
}

/// The system's git, which counts the pushes and the writes of the commit-graph.
#[derive(Clone, Default)]
struct Counts {
    pushes: Arc<AtomicUsize>,
    graphs: Arc<AtomicUsize>,
}

impl CommandRunner for Counts {
    fn run(&self, command: &Run) -> Result<Done, RunError> {
        for (word, count) in [("push", &self.pushes), ("commit-graph", &self.graphs)] {
            if command.argv().iter().any(|arg| arg == word) {
                count.fetch_add(1, Ordering::Relaxed);
            }
        }
        System::default().run(command)
    }
}

/// A pause in which one more write lands, as another session's would, before its time comes.
struct WritesMeanwhile<'s> {
    store: &'s Store,
    waits: Vec<Duration>,
}

impl Pause for WritesMeanwhile<'_> {
    fn until_change(&mut self, until: Option<Instant>) -> io::Result<Woke> {
        self.waits
            .push(until.expect("a time").duration_since(Instant::now()));
        if self.waits.len() > 1 {
            return Ok(Woke::Due);
        }
        Main::write(self.store, "{\"n\": 3}");
        Ok(Woke::Changed)
    }
}

/// Breaks: push at each change; push what stood before the pause alone; do the upkeep at each push; or wait with nothing
/// to push.
#[test]
fn the_writes_after_a_push_go_together_in_the_next() {
    let main = Main::open();
    let counts = Counts::default();
    let store = Store::branch(main.checkout.join(".tasks"), Writers::Any, counts.clone());
    Main::write(&store, "{}");
    let publish = |pause: &mut dyn Pause| {
        Publisher::new(&store, &ROUTING, main.login(), main.address())
            .run(pause, &mut |stall| panic!("{stall:?}"))
            .expect("the run");
    };
    publish(&mut Never);
    publish(&mut Never);
    Main::write(&store, "{\"n\": 2}");
    let mut meanwhile = WritesMeanwhile {
        store: &store,
        waits: Vec::new(),
    };

    publish(&mut meanwhile);

    assert_eq!(main.origin(), main.heads(), "the last write went too");
    assert_eq!(counts.pushes.load(Ordering::Relaxed), 2);
    assert_eq!(counts.graphs.load(Ordering::Relaxed), 1);
    assert_eq!(meanwhile.waits.len(), 2);
    assert!(
        meanwhile.waits.iter().all(|wait| *wait <= TOGETHER),
        "{:?}",
        meanwhile.waits
    );
}

/// Break: push the branch by its name and set origin's branch after it by that name, and a write that lands during the
/// push counts as published: the next turn finds nothing to push.
#[test]
fn a_write_during_the_push_waits_for_the_next() {
    let main = Main::open();
    Main::write(&main.store(), "{}");
    let tasks = main.checkout.join(".tasks");
    let store = Store::branch(
        &tasks,
        Writers::Any,
        WritesDuringPush {
            tasks: tasks.clone(),
        },
    );
    let mut publisher = Publisher::new(&store, &ROUTING, main.login(), main.address());
    let held = publisher.lock().expect("the lock").expect("free");

    assert_eq!(publisher.turn(&held).expect("the push"), Push::Pushed);
    assert_ne!(
        main.origin(),
        main.heads(),
        "the commit made during the push"
    );
    drop(held);
    drop(publisher);

    let store = main.store();
    let mut publisher = Publisher::new(&store, &ROUTING, main.login(), main.address());
    let held = publisher.lock().expect("the lock").expect("free");
    assert_eq!(publisher.turn(&held).expect("the next push"), Push::Pushed);
    assert_eq!(main.origin(), main.heads());
}

/// A publisher started from a session with another home, as a harness member's sandbox is, pushes with the home it
/// found the App's helper in, where git's shell reads the helper's `$HOME` and `co gh-app` the App key's `~`. Here only
/// that home's `.gitconfig` sends the address elsewhere, and the push refuses it by name; this test's own HOME is the
/// other home.
/// Break: the push's git takes the caller's HOME, and the push goes on.
#[test]
fn a_push_runs_under_the_home_the_apps_helper_was_found_in() {
    let main = Main::open();
    let store = main.store();
    Main::write(&store, "{}");
    let address = main.clones.dir().join("origin.git").display().to_string();
    fs::write(
        main.home.join(".gitconfig"),
        format!("[url \"file:///the-helpers-home.git\"]\n\tpushInsteadOf = {address}\n"),
    )
    .expect("the home's git settings");
    let mut publisher = Publisher::new(&store, &ROUTING, main.login(), main.address());
    let held = publisher.lock().expect("the lock").expect("free");

    let refused = publisher.turn(&held);

    assert!(
        matches!(
            refused,
            Err(PublishError::Origin(OriginError::Rewritten { .. }))
        ),
        "{refused:?}"
    );
    assert_eq!(main.origin(), "");
}

/// Break: look at `origin` alone, and one `insteadOf` or `pushInsteadOf` in the checkout sends the store elsewhere.
#[test]
fn a_setting_that_sends_the_address_elsewhere_stops_the_push() {
    for kind in ["insteadOf", "pushInsteadOf"] {
        let main = Main::open();
        let store = main.store();
        Main::write(&store, "{}");
        git(
            main.clones.dir(),
            &["init", "-q", "--bare", "elsewhere.git"],
        );
        let elsewhere = main.clones.dir().join("elsewhere.git");
        let origin = main.clones.dir().join("origin.git").display().to_string();
        git(
            &main.checkout,
            &[
                "config",
                &format!("url.{}.{kind}", elsewhere.display()),
                &origin,
            ],
        );
        let mut publisher =
            Publisher::new(&store, &ROUTING, main.login(), main.address());
        let held = publisher.lock().expect("the lock").expect("free");

        let refused = publisher.turn(&held);

        let Err(PublishError::Origin(OriginError::Rewritten { key, .. })) = &refused
        else {
            panic!("{kind}: {refused:?}")
        };
        assert_eq!(
            key,
            &format!("url.{}.{}", elsewhere.display(), kind.to_lowercase())
        );
        assert_eq!(git(&elsewhere, &["for-each-ref"]), "", "{kind}");
        assert_eq!(main.origin(), "", "{kind}");
    }
}

#[test]
fn a_refused_push_stops_tells_once_and_changes_nothing_locally() {
    let main = Main::open();
    let store = main.store();
    Main::write(&store, "{}");
    Publisher::new(&store, &ROUTING, main.login(), main.address())
        .run(&mut Never, &mut |_| {})
        .expect("the first publish");
    let other = main.clones.clone("other");
    git(&other, &["fetch", "-q", "origin", "tasks:tasks"]);
    git(&other, &["switch", "-q", "tasks"]);
    git(&other, &["commit", "-q", "--allow-empty", "-m", "foreign"]);
    git(&other, &["push", "-q", "origin", "tasks"]);
    let foreign = main.origin();
    Main::write(&store, "{\"n\": 2}");
    let local = main.heads();
    let mut publisher = Publisher::new(&store, &ROUTING, main.login(), main.address());
    let mut told = Vec::new();
    let mut stop = Stop::default();

    let stopped = publisher.run(&mut stop, &mut |stall| told.push(stall));

    assert!(stopped.is_err(), "the run ended at the test's pause");
    assert_eq!(told, [Stall::Refused]);
    assert_eq!(
        (stop.timed, stop.untimed),
        (1, 1),
        "a refused push waits for a hand merge, with no deadline"
    );
    assert_eq!(main.origin(), foreign);
    assert_eq!(main.heads(), local);
    let held = publisher.lock().expect("the lock").expect("free");
    assert_eq!(
        publisher.turn(&held).expect("a turn"),
        Push::Refused { first: false },
        "nothing is pushed, and nobody is told again, before the merge"
    );
    drop(held);

    let tasks = main.checkout.join(".tasks");
    git(&tasks, &["fetch", "-q", "origin"]);
    git(
        &tasks,
        &[
            "merge",
            "-q",
            "--no-edit",
            "-s",
            "ours",
            "refs/remotes/origin/tasks",
        ],
    );
    let mut told = Vec::new();
    publisher
        .run(&mut Due, &mut |stall| told.push(stall))
        .expect("the run after the merge");

    assert!(told.is_empty(), "{told:?}");
    assert_eq!(main.origin(), main.heads());
}

#[test]
fn a_long_backlog_goes_in_parts() {
    let main = Main::open();
    let store = main.store();
    Main::write(&store, "{}");
    Publisher::new(&store, &ROUTING, main.login(), main.address())
        .run(&mut Never, &mut |_| {})
        .expect("the first publish");
    let published = main.origin_count();
    let backlog = 2 * AT_ONCE + 100;
    main.write_behind(backlog);
    let mut publisher = Publisher::new(&store, &ROUTING, main.login(), main.address());
    let held = publisher.lock().expect("the lock").expect("free");

    let mut counts = Vec::new();
    while publisher.turn(&held).expect("a turn") == Push::Pushed {
        counts.push(main.origin_count() - published);
    }

    assert_eq!(counts, [AT_ONCE, 2 * AT_ONCE, backlog]);
    assert_eq!(main.origin(), main.heads());
}

/// Break: send the whole branch while origin has none of it yet.
#[test]
fn a_long_first_push_goes_in_parts() {
    let main = Main::open();
    let store = main.store();
    Main::write(&store, "{}");
    main.write_behind(AT_ONCE);
    let mut publisher = Publisher::new(&store, &ROUTING, main.login(), main.address());
    let held = publisher.lock().expect("the lock").expect("free");
    assert_eq!(publisher.turn(&held).expect("a turn"), Push::Pushed);
    assert_eq!(main.origin_count(), AT_ONCE);
}

#[test]
fn a_write_while_the_publisher_lets_go_is_pushed_by_it() {
    let main = Main::open();
    let store = main.store();
    Main::write(&store, "{}");
    let publisher = Publisher::new(&store, &ROUTING, main.login(), main.address());
    let mut publisher = publisher;
    let held = publisher.lock().expect("the lock").expect("free");
    while publisher.turn(&held).expect("a turn") == Push::Pushed {}

    // The publisher found origin clean; a write lands before it lets go, and the write's own publisher finds the
    // lock held and leaves.
    Main::write(&store, "{\"n\": 2}");
    let theirs = Publisher::new(&store, &ROUTING, main.login(), main.address());
    assert!(theirs.lock().expect("the lock").is_none());
    let again = publisher
        .release(held)
        .expect("the release")
        .expect("taken again");

    assert_eq!(publisher.turn(&again).expect("a turn"), Push::Pushed);
    assert_eq!(main.origin(), main.heads());
    publisher.release(again).expect("the release");
    assert!(
        theirs.lock().expect("the lock").is_some(),
        "the lock is free once nothing waits"
    );
}

#[test]
fn without_the_apps_git_settings_nothing_is_pushed() {
    let main = Main::open();
    Main::settings(&main.checkout, r#"{"env": {"GIT_TERMINAL_PROMPT": "0"}}"#);

    let refused = AppLogin::of(&main.checkout, &main.home).expect_err("no git settings");

    assert!(
        matches!(refused, LoginError::NoSettings { .. }),
        "{refused}"
    );
    assert!(
        refused
            .to_string()
            .contains(&format!("a push would go as {OWNER}")),
        "{refused}"
    );
}

#[test]
fn without_the_apps_helper_nothing_is_pushed() {
    let main = Main::open();
    fs::remove_file(main.home.join(HELPER)).expect("the helper gone");

    let refused = AppLogin::of(&main.checkout, &main.home).expect_err("no helper");

    assert!(
        matches!(refused, LoginError::NoProgram { ref program } if program == &main.home.join(HELPER)),
        "{refused}"
    );
}

#[test]
fn a_helper_git_finds_by_name_is_no_login() {
    let main = Main::open();
    Main::settings(
        &main.checkout,
        r#"{"env": {"GIT_CONFIG_COUNT": "1", "GIT_CONFIG_KEY_0": "credential.helper", "GIT_CONFIG_VALUE_0": "osxkeychain"}}"#,
    );

    let refused =
        AppLogin::of(&main.checkout, &main.home).expect_err("no program of the App's");

    assert!(matches!(refused, LoginError::NoHelper { .. }), "{refused}");
}

/// Without an empty helper before the App's, git asks the system's and the user's helpers first. Break: the reset
/// check dropped.
#[test]
fn without_a_reset_before_the_apps_helper_nothing_is_pushed() {
    let main = Main::open();
    Main::settings(
        &main.checkout,
        &format!(
            r#"{{"env": {{"GIT_CONFIG_COUNT": "1", "GIT_CONFIG_KEY_0": "credential.https://github.com.helper",
               "GIT_CONFIG_VALUE_0": "!\"$HOME/{HELPER}\" git-credential"}}}}"#
        ),
    );

    let refused = AppLogin::of(&main.checkout, &main.home).expect_err("no reset");

    assert!(matches!(refused, LoginError::NoReset { .. }), "{refused}");
}

/// A setting past the count, which git ignores, is refused: the settings would not say what they seem to. Break: the
/// count check dropped.
#[test]
fn a_setting_past_the_count_is_refused() {
    let main = Main::open();
    Main::settings(
        &main.checkout,
        &app_settings("")
            .replace(r#""GIT_CONFIG_COUNT": "2""#, r#""GIT_CONFIG_COUNT": "1""#),
    );

    let refused = AppLogin::of(&main.checkout, &main.home).expect_err("past the count");

    assert!(
        matches!(refused, LoginError::PastCount { ref name, .. } if name.ends_with("_1")),
        "{refused}"
    );
}

/// git reads a key's section and variable in any case, so an upper-case helper after the App's is asked too. Break:
/// keys compared as written.
#[test]
fn a_helper_in_upper_case_after_the_apps_is_refused() {
    let main = Main::open();
    Main::settings(
        &main.checkout,
        &app_settings(
            r#", "GIT_CONFIG_KEY_2": "CREDENTIAL.HELPER", "GIT_CONFIG_VALUE_2": "osxkeychain""#,
        ),
    );

    let refused =
        AppLogin::of(&main.checkout, &main.home).expect_err("an upper-case helper");

    assert!(
        matches!(refused, LoginError::OtherHelper { ref key, .. } if key == "credential.helper"),
        "{refused}"
    );
}

/// git reads `GIT_CONFIG_PARAMETERS` after the counted settings, so a helper there would escape the checks. Break: the
/// other variables let through.
#[test]
fn a_git_variable_besides_the_counted_settings_is_refused() {
    let main = Main::open();
    Main::settings(
        &main.checkout,
        &app_settings(
            r#", "GIT_CONFIG_PARAMETERS": "'credential.helper'='osxkeychain'""#,
        ),
    );

    let refused =
        AppLogin::of(&main.checkout, &main.home).expect_err("another git variable");

    assert!(
        matches!(refused, LoginError::Unchecked { ref name, .. } if name == "GIT_CONFIG_PARAMETERS"),
        "{refused}"
    );
}

#[test]
fn the_login_prints_no_value() {
    let main = Main::open();

    let shown = format!("{:?}", main.login());

    assert!(shown.contains("GIT_CONFIG_VALUE_0"), "{shown}");
    assert!(!shown.contains(HELPER), "{shown}");
}

/// The publisher a write starts runs detached: the write returns while it runs, and it leads a session of its own
/// with an empty standard input and its output in the log, so nothing of the writer's caller waits on it. Break:
/// `.new_session()` dropped (its group is the test's), or stdout left inherited (the log stays empty).
#[test]
fn a_started_publisher_is_detached_and_logs_to_its_file() {
    let main = Main::open();
    let dir = main.clones.dir();
    let done = dir.join("done");
    let made = Command::new("mkfifo")
        .arg(&done)
        .status()
        .expect("mkfifo runs");
    assert!(made.success());
    let program = dir.join("co");
    program.script(
        &format!(
            "#!/bin/sh\necho \"args $*\"\necho \"group $(ps -o pgid= -p $$ | tr -d ' ') $$\"\necho \"stdin $(cat)\"\necho done > '{}'\n",
            done.display()
        ),
    )
    .expect("the program");
    let log = dir.join("state").join("publish.log");

    let (returned, writing) = mpsc::channel();
    let spawn = Spawn::new(program, log.clone());
    thread::spawn(move || {
        spawn.start();
        returned.send(()).expect("the test waits");
    });
    // The publisher ends only once the pipe below is read, so a write that waits for its end never returns.
    writing
        .recv_timeout(Duration::from_secs(30))
        .expect("the write returns while the publisher runs");
    let ended = fs::read_to_string(&done).expect("the publisher's end");

    assert_eq!(ended, "done\n");
    let logged = fs::read_to_string(&log).expect("the log");
    let lines: Vec<&str> = logged.lines().collect();
    assert_eq!(lines[0], "args publish");
    let group: Vec<&str> = lines[1].split_whitespace().collect();
    assert_eq!(
        group[1], group[2],
        "the publisher leads its own group and session: {logged}"
    );
    assert_eq!(lines[2], "stdin ", "its standard input is empty");
}

/// Breaks: start a publisher at each write; or look at the lock and keep it, so that the one started leaves at once.
#[test]
fn a_write_starts_a_publisher_only_while_none_is_at_work() {
    let main = Main::open();
    Main::write(&main.store(), "{}");
    let log = main.clones.dir().join("publish.log");
    // Its log is made before the start returns.
    let store = main
        .store()
        .publishing(Spawn::new(PathBuf::from("/usr/bin/true"), log.clone()));
    let publisher = Publisher::new(&store, &ROUTING, main.login(), main.address());
    let held = publisher.lock().expect("the lock").expect("free");
    Main::write(&store, "{\"n\": 2}");
    assert!(!log.exists(), "one is at work");
    drop(held);
    Main::write(&store, "{\"n\": 3}");
    assert!(log.exists());
    assert!(
        publisher.lock().expect("the lock").is_some(),
        "the look let it go"
    );
}

/// `co task list`'s line for commits that origin lacks names `co publish` and the log it writes, once they waited longer
/// than the pause between two pushes makes them. Break: print it at once.
#[test]
fn the_table_names_co_publish_and_its_log_once_commits_wait_too_long() {
    let main = Main::open();
    Main::write(&main.store(), "{}");
    let logs = Logs {
        daemon: main.home.join("daemon.log"),
        commands: main.home.join("commands.log"),
    };
    let table = |later: Duration| {
        let now = Timestamp::now() + later;
        let store = main.store().with_clock(StoppedAt(now));
        let table = Table::of(
            &store,
            &logs,
            &BTreeMap::new(),
            &Judged {
                movers: &Unjudged,
                carried: &Carried::default(),
                now: now.into(),
            },
        );
        table.expect("the table").to_string()
    };

    assert_eq!(table(TOGETHER), "");
    let table = table(2 * UNPUBLISHED);
    let last = table.lines().last().expect("a line");
    assert!(last.contains(" unpublished since "), "{table}");
    assert!(
        last.ends_with(&format!("; `co publish` logs why in {logs}")),
        "{table}"
    );
}
