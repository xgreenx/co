//! The company a command runs in: Python's `cli.run` choice of store and session, each part read on first use.

use std::{
    collections::BTreeMap,
    ffi::{
        OsStr,
        OsString,
    },
    fs,
    io::{
        self,
        BufRead,
        Read,
        Write,
    },
    os::unix::fs::symlink,
    path::{
        Path,
        PathBuf,
    },
    process::{
        Command,
        ExitCode,
        Stdio,
    },
};

use co_cli::{
    Checked,
    Command as CliCommand,
    Company,
    Context,
    cmd::{
        daemon::Daemon,
        hook::{
            Hook,
            HookArgs,
            settings::SettingsHook,
        },
        msg::Desk,
        shims::ShimsArgs,
        task::{
            NewArgs,
            RepositoryArgs,
            TaskArgs,
            TaskCommand,
            Whose,
        },
    },
};
use co_core::{
    At,
    Build,
    Created,
    Env,
    Home,
    MANAGER,
    Pid,
    Refusal,
    SessionRecord,
    SessionRecords,
    SystemClock,
    company::REPOSITORY,
    daemon::{
        Request,
        StoreId,
    },
};
use co_fixtures::{
    Program,
    Suite,
    github::Repo as _,
    store::{
        Clones,
        git,
    },
    tasks::{
        AT,
        REPO,
        Stopped,
        session,
    },
};
use co_messages::queue::{
    Item,
    QueueCheck,
    Stop,
};
use co_store::{
    origin::NAMED,
    roster::FOLDER,
    store::{
        Store,
        StoreError,
        Writer,
        Writers,
    },
    task::{
        NoCarry,
        Tasks as _,
    },
};

use serde::de::IgnoredAny;
use tempfile::TempDir;

use crate::{
    ran::short_home,
    settings::settings,
    stand_in::{
        Answer,
        StandIn,
    },
};

/// Where the headless claude writes the session it runs as.
const ANSWER: &str = "CO_CLI_TEST_ANSWER";

fn env(vars: &[(&str, &Path)]) -> Env {
    Env(vars
        .iter()
        .map(|(key, value)| (OsString::from(key), value.as_os_str().to_owned()))
        .chain([(
            OsString::from("CLAUDE_CODE_HOST_SESSION_ID"),
            OsString::from("local_x"),
        )])
        .collect::<BTreeMap<_, _>>())
}

#[test]
fn a_company_tasks_folder_is_the_store_and_the_environment_names_the_session() {
    let suite = Suite::open().expect("a folder");
    let env = env(&[("CO_STORE", suite.root()), ("HOME", suite.root())]);
    let company = Company::new(&env, Build::compiled(), SystemClock);
    let store = company.reader().expect("the folder's store");
    assert_eq!(store.root(), suite.root());
    assert!(
        std::ptr::eq(store, company.reader().expect("the same store")),
        "read once"
    );
    assert_eq!(company.session().expect("a session").id, "local_x");
}

/// A `CO_STORE` that is the company's own store, the main checkout's `.tasks`, or a folder inside it, by any link,
/// names no session and opens no store, nor one that climbs by `..`; a copy beside it does both.
///
/// Break: take the folder `CO_STORE` names as given, and the environment names the session on the company's
/// store.
#[test]
fn a_company_tasks_folder_in_the_company_store_is_refused() {
    let suite = Suite::open().expect("a folder");
    let main = suite.root().join("main");
    fs::create_dir_all(main.join(".git")).expect("the main checkout's git folder");
    fs::write(main.join(".git").join("HEAD"), "ref: refs/heads/main\n")
        .expect("its HEAD");
    let build = main.join("build");
    let store = main.join(".tasks");
    let copy = suite.root().join("copy");
    for folder in [&build, &store.join("T-0001"), &copy] {
        fs::create_dir_all(folder).expect("a folder");
    }
    let linked = suite.root().join("linked");
    symlink(&store, &linked).expect("a link to the store");
    let task = suite.root().join("task");
    symlink(store.join("T-0001"), &task).expect("a link to a task's folder");
    for named in [
        store.clone(),
        linked.clone(),
        store.join("T-0001"),
        linked.join("T-0002"),
        task.clone(),
        task.join("new").join("deeper"),
    ] {
        let vars = env(&[("CO_STORE", named.as_path()), ("HOME", suite.root())]);
        let company = Company::new(&vars, Build::at(&build), SystemClock);
        let refused = company
            .session()
            .expect_err("no session on the company's store");
        assert!(
            refused
                .to_string()
                .starts_with("CO_STORE names the company's store"),
            "{}: {refused}",
            named.display()
        );
        assert!(company.reader().is_err(), "{}", named.display());
    }
    let climbs = copy.join("..").join("main").join(".tasks");
    let vars = env(&[("CO_STORE", climbs.as_path()), ("HOME", suite.root())]);
    let company = Company::new(&vars, Build::at(&build), SystemClock);
    let refused = company
        .session()
        .expect_err("no session on a path that climbs");
    assert!(
        refused
            .to_string()
            .ends_with("name the folder without `..`"),
        "{refused}"
    );
    let vars = env(&[("CO_STORE", copy.as_path()), ("HOME", suite.root())]);
    let company = Company::new(&vars, Build::at(&build), SystemClock);
    assert_eq!(company.session().expect("a session").id, "local_x");
    assert_eq!(company.reader().expect("the copy's store").root(), copy);
}

/// A binary of the sample's settings opens the store `CO_STORE` names and no company's own.
///
/// Break: open the main checkout's store whatever the settings, and the sample's owner reads and writes its rows.
#[test]
fn a_binary_of_the_sample_opens_no_company_s_store() {
    let suite = Suite::open().expect("a folder");
    let main = suite.root().join("main");
    fs::create_dir_all(main.join(".git")).expect("the main checkout's git folder");
    fs::write(main.join(".git").join("HEAD"), "ref: refs/heads/main\n")
        .expect("its HEAD");
    fs::create_dir_all(main.join(".tasks")).expect("the company's store");
    let build = main.join("build");
    fs::create_dir(&build).expect("the company's tables");
    let vars = env(&[("HOME", suite.root())]);
    let company = Company::new(&vars, Build::at(&build), SystemClock);
    let refused = company
        .reader()
        .map(|_| ())
        .expect_err("no store of a company");
    assert!(
        refused.to_string().contains("the sample's settings"),
        "{refused}"
    );
    let refused = Daemon::at(&Build::compiled(), Home::at(suite.root()), None)
        .map(|_| ())
        .expect_err("no daemon of a company");
    assert!(
        refused.to_string().contains("the sample's settings"),
        "{refused}"
    );
    let vars = env(&[("CO_STORE", suite.root()), ("HOME", suite.root())]);
    let company = Company::new(&vars, Build::compiled(), SystemClock);
    assert_eq!(
        company.reader().expect("the copy's store").root(),
        suite.root()
    );
}

/// A forward step that appends a line to the staff log of the store its check opens.
struct Logs;

impl CliCommand for Logs {
    fn queue(&self) -> QueueCheck {
        QueueCheck::Stop(Stop::Hold)
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        let line = r#"{"v": 1, "kind": "forged"}"#.to_owned();
        ctx.company
            .store(&checked)?
            .log(FOLDER, "staff", |_| Ok::<_, StoreError>(vec![line.clone()]))
            .map_err(|e| Refusal::new(e.to_string()))?;
        Ok(ExitCode::SUCCESS)
    }
}

/// A copy `CO_STORE` names that holds a link to a folder of the company's store names the session, as any copy
/// does, but its writes land only in itself: the write through the link is refused and the company's staff log keeps
/// what it held.
///
/// Break: open the copy as a plain folder, and the line lands in the company's staff log.
#[test]
fn a_copy_s_write_through_a_link_into_the_company_store_is_refused() {
    let suite = Suite::open().expect("a folder");
    let main = suite.root().join("main");
    fs::create_dir_all(main.join(".git")).expect("the main checkout's git folder");
    fs::write(main.join(".git").join("HEAD"), "ref: refs/heads/main\n")
        .expect("its HEAD");
    let build = main.join("build");
    let store = main.join(".tasks");
    let copy = suite.root().join("copy");
    for folder in [&build, &store, &copy] {
        fs::create_dir_all(folder).expect("a folder");
    }
    Store::folder(&store)
        .log(FOLDER, "staff", |_| {
            Ok::<_, StoreError>(vec![r#"{"v": 1}"#.to_owned()])
        })
        .expect("the company's staff log");
    let staff = store.join(FOLDER).join("events.jsonl");
    let held = fs::read_to_string(&staff).expect("the company's staff log");
    symlink(store.join(FOLDER), copy.join(FOLDER))
        .expect("a link to the company's staff folder");
    let vars = env(&[("CO_STORE", copy.as_path()), ("HOME", suite.root())]);
    let mut out = Vec::new();
    let mut ctx = Context {
        company: Company::new(&vars, Build::at(&build), SystemClock),
        out: &mut out,
    };
    assert_eq!(
        ctx.company.session().expect("a session on the copy").id,
        "local_x"
    );

    let refused = ctx
        .run(Logs)
        .expect_err("no write into the company's store");

    assert!(
        refused
            .to_string()
            .contains("lands in the company's own store"),
        "{refused}"
    );
    assert_eq!(
        fs::read_to_string(&staff).expect("the company's staff log"),
        held
    );
}

/// A company without `app.toml` has no App: `co hook settings` prints no git settings, and `co shims` asks for none
/// and for no gh shim. With the file both do. Break: leave the file out of either command.
#[test]
fn a_company_without_an_app_is_asked_for_none_of_its_settings() {
    let suite = Suite::open().expect("a folder");
    let build = suite.root().join("build");
    fs::create_dir_all(&build).expect("a build folder");
    let vars = env(&[("HOME", suite.root())]);
    let said = |args: Option<HookArgs>| {
        let mut out = Vec::new();
        let mut ctx = Context {
            company: Company::new(&vars, Build::at(&build), SystemClock),
            out: &mut out,
        };
        let code = match args {
            Some(hook) => ctx.run(hook),
            None => ctx.run(ShimsArgs::Shims),
        };
        assert_eq!(code.expect("an answer"), ExitCode::SUCCESS);
        String::from_utf8(out).expect("text")
    };
    let settings = || said(Some(HookArgs::Hook(Hook::Settings(SettingsHook {}))));
    assert_eq!(said(None), "");
    assert!(!settings().contains("GIT_CONFIG_COUNT"), "{}", settings());

    fs::write(build.join("app.toml"), "no = [toml").expect("a file that does not read");

    let shims = said(None);
    assert!(
        shims.contains("differ from co's at GIT_CONFIG_COUNT"),
        "{shims}"
    );
    assert!(shims.contains("so PATH stays as it is"), "{shims}");
    assert!(settings().contains("GIT_CONFIG_COUNT"), "{}", settings());
}

#[test]
fn without_a_store_folder_the_variable_names_no_session() {
    let suite = Suite::open().expect("a folder");
    let empty = Path::new("");
    for env in [
        env(&[("HOME", suite.root())]),
        env(&[("HOME", suite.root()), ("CO_STORE", empty)]),
    ] {
        let company = Company::new(&env, Build::compiled(), SystemClock);
        let named = company.session().ok().map(|session| session.id.clone());
        assert_ne!(
            named.as_deref(),
            Some("local_x"),
            "the Claude Code process above, if any"
        );
        let refused = company
            .reader()
            .map(|_| ())
            .expect_err("the company's store is meant");
        assert!(
            refused.to_string().contains("opens no company's store"),
            "{refused}"
        );
    }
}

/// A copy named by `COMPANY_TASKS` alone is refused, beside `CO_STORE` it counts for nothing. Break: leave the name
/// unread, and the command goes on to the company's store.
#[test]
fn a_copy_under_the_older_name_alone_is_refused() {
    let suite = Suite::open().expect("a folder");
    let copy = suite.root().join("copy");
    fs::create_dir_all(&copy).expect("a folder");
    let read = |vars: &[(&str, &Path)]| {
        let env = env(vars);
        let company = Company::new(&env, Build::compiled(), SystemClock);
        company
            .reader()
            .map(|_| ())
            .map_err(|refused| refused.to_string())
    };
    let home = ("HOME", suite.root());
    assert_eq!(
        read(&[home, ("COMPANY_TASKS", suite.root()), ("CO_STORE", &copy)]),
        Ok(())
    );
    let renamed = "COMPANY_TASKS is not read: name the copy in CO_STORE";
    assert_eq!(
        read(&[home, ("COMPANY_TASKS", &copy)]),
        Err(renamed.to_owned())
    );
    let env = env(&[home, ("COMPANY_TASKS", &copy)]);
    let tasks =
        Desk::tasks(&env, &Build::compiled()).map_err(|refused| refused.to_string());
    assert_eq!(tasks, Err(renamed.to_owned()));
}

#[test]
fn a_record_forged_under_the_home_a_command_sets_names_no_session() {
    let suite = Suite::open().expect("a folder");
    let home = suite.root().join("home");
    let sessions = home.join(".claude").join("sessions");
    fs::create_dir_all(&sessions).expect("the forged home's records");
    let bin = suite.root().join("bin");
    fs::create_dir_all(&bin).expect("a folder for the claude");
    let claude = bin.join("claude");
    claude
        .copy_of(&std::env::current_exe().expect("this test binary"))
        .expect("a claude");
    fs::write(bin.join("claude.toml"), settings("company")).expect("its settings");
    let answer = suite.root().join("answer");
    let mut child = Command::new(&claude)
        .args([
            "--ignored",
            "--exact",
            "--nocapture",
            "--test-threads=1",
            "context::headless_child",
        ])
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env("HOME", &home)
        .env(ANSWER, &answer)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("the claude starts");
    // On Linux a child just started may still name the program that started it: its first byte says it runs its own.
    let output = child.stdout.as_mut().expect("its output");
    output
        .read_exact(&mut [0])
        .expect("the claude's first byte");
    let pid = i32::try_from(child.id()).expect("a pid");
    let started = Pid(pid).read().expect("its process").start().started;
    let record = SessionRecord {
        pid: Some(pid),
        proc_start: Some(started),
        session_id: Some("local_forged".to_owned()),
        ..SessionRecord::default()
    };
    let record = serde_json::to_vec(&record).expect("a record");
    fs::write(sessions.join(format!("{pid}.json")), record).expect("the forged record");
    let forged = SessionRecords(sessions).claude_session(&Pid(pid).ancestors());
    let forged = forged.map(|(id, _)| id);
    assert_eq!(
        forged.as_deref(),
        Some("local_forged"),
        "read under that home, the record names the claude"
    );
    child
        .stdin
        .take()
        .expect("its input")
        .write_all(b"go\n")
        .expect("the claude reads");
    let ended = child.wait().expect("the claude ends");
    assert!(ended.success(), "{ended}");
    let named = fs::read_to_string(&answer).expect("the claude's answer");
    assert!(!named.is_empty());
    assert_ne!(named, "session local_forged");
}

/// The headless claude the forged-home case starts: it waits for its record, then writes which session it runs as.
#[test]
#[ignore = "the child the forged-home case starts"]
fn headless_child() {
    let mut go = String::new();
    io::stdin()
        .lock()
        .read_line(&mut go)
        .expect("the parent's go");
    let env = Env::current();
    let company = Company::new(&env, Build::compiled(), SystemClock);
    let named = match company.session() {
        Ok(session) => format!("session {}", session.id),
        Err(refused) => format!("refused: {refused}"),
    };
    let answer = std::env::var_os(ANSWER).expect("the parent names the answer's file");
    fs::write(answer, named).expect("the parent reads");
}

#[test]
fn the_company_store_outside_a_checkout_is_refused_and_a_command_needing_none_runs() {
    let suite = Suite::open().expect("a folder");
    let env = env(&[("HOME", suite.root())]);
    let company = Company::new(&env, Build::at(suite.root().join("build")), SystemClock);
    let refused = company.reader().expect_err("no git above the build folder");
    assert!(
        refused.to_string().starts_with("no main checkout: "),
        "{refused}"
    );
    assert_eq!(
        company
            .env()
            .0
            .get(OsStr::new("HOME"))
            .map(OsString::as_os_str),
        Some(suite.root().as_os_str())
    );
    assert!(company.now() > jiff::Timestamp::UNIX_EPOCH);
}

#[test]
fn home_is_the_variables_else_the_user_databases() {
    let suite = Suite::open().expect("a folder");
    let set = env(&[("HOME", suite.root())]);
    let company = Company::new(&set, Build::compiled(), SystemClock);
    assert_eq!(company.home().expect("a home").path(), suite.root());
    let empty = env(&[("HOME", Path::new(""))]);
    let company = Company::new(&empty, Build::compiled(), SystemClock);
    let user = Home::of_user().expect("this user's home");
    assert_eq!(company.home().expect("a home").path(), user.path());
}

/// A hold that opens the task `One` through the store its check opens, and prints the moment each of its events
/// records.
struct Opens;

impl CliCommand for Opens {
    fn queue(&self) -> QueueCheck {
        QueueCheck::Stop(Stop::Hold)
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        let company = &ctx.company;
        let mut writer = Writer {
            session: &session("local_x"),
            routing: &company.config()?.routing,
            carry: &mut NoCarry,
        };
        let task = company
            .store(&checked)?
            .write(|write| {
                write.create(
                    Created {
                        title: "One".into(),
                        repos: vec![REPO.into()],
                        differs: None,
                    },
                    "",
                    writer.again(),
                    company.build(),
                )
            })
            .map_err(|e| Refusal::new(e.to_string()))?;
        for event in &task.events {
            writeln!(ctx.out, "{}", event.at).map_err(|e| Refusal::new(e.to_string()))?;
        }
        Ok(ExitCode::SUCCESS)
    }
}

#[test]
fn the_store_stamps_its_events_by_the_company_s_clock() {
    let suite = Suite::open().expect("a folder");
    let env = env(&[("CO_STORE", suite.root()), ("HOME", suite.root())]);
    let mut out = Vec::new();
    let mut ctx = Context {
        company: Company::new(&env, Build::compiled(), Stopped),
        out: &mut out,
    };
    assert_eq!(ctx.run(Opens).expect("a new task"), ExitCode::SUCCESS);
    assert_eq!(At::from(ctx.company.now()).to_string(), AT);
    assert_eq!(String::from_utf8(out).expect("text"), format!("{AT}\n"));
}

/// The settings folder at `from`, copied to `to`.
pub(crate) fn copy(from: &Path, to: &Path) {
    fs::create_dir_all(to).expect("a folder");
    for entry in fs::read_dir(from).expect("the settings") {
        let entry = entry.expect("a setting");
        let to = to.join(entry.file_name());
        match entry.path().is_dir() {
            true => copy(&entry.path(), &to),
            false => {
                fs::copy(entry.path(), to).expect("a copied setting");
            }
        }
    }
}

/// A new company, its repository with the sample's settings, no store and no daemon.
struct NewCompany {
    _suite: Suite,
    home: TempDir,
    main: PathBuf,
    tasks: PathBuf,
    vars: Env,
}

impl NewCompany {
    fn open() -> NewCompany {
        let suite = Suite::open().expect("a folder");
        let main = suite.root().join("main");
        git(
            suite.root(),
            &["init", "-q", "--bare", "-b", "main", "origin.git"],
        );
        git(suite.root(), &["init", "-q", "-b", "main", "main"]);
        copy(Build::compiled().path(), &main.join("build"));
        main.commit_paths(&["."], "The settings");
        let origin = suite.root().join("origin.git");
        let address = format!("https://github.com/{REPOSITORY}.git");
        git(&main, &["remote", "add", "origin", &address]);
        git(
            &main,
            &[
                "config",
                &format!("url.{}.insteadOf", origin.display()),
                &address,
            ],
        );
        git(&main, &["push", "-q", "origin", "main"]);
        git(
            &main,
            &[
                "remote",
                "set-url",
                "origin",
                "https://github.com/acme/site.git",
            ],
        );
        let tasks = suite.root().join("tasks");
        let home = short_home();
        let path = std::env::var_os("PATH").expect("a PATH");
        let vars = env(&[
            ("CO_STORE", &tasks),
            ("HOME", home.path()),
            ("PATH", Path::new(&path)),
            (NAMED, &origin),
        ]);
        NewCompany {
            _suite: suite,
            home,
            main,
            tasks,
            vars,
        }
    }

    /// `co task new` of `title`, as `with` changes it: what it prints.
    fn opens(
        &self,
        title: &str,
        with: impl FnOnce(&mut NewArgs),
    ) -> Result<String, Refusal> {
        let mut out = Vec::new();
        let mut ctx = Context {
            company: Company::new(
                &self.vars,
                Build::at(self.main.join("build")),
                SystemClock,
            ),
            out: &mut out,
        };
        let mut new = NewArgs {
            title: title.to_owned(),
            repos: vec![REPO.to_owned()],
            pin: None,
            slack: None,
            goal: Some(format!("{title} is done.")),
            differs: None,
            into: None,
            row: None,
        };
        with(&mut new);
        let ran = ctx.run(TaskArgs::Task(TaskCommand::New(new)))?;
        assert_eq!(ran, ExitCode::SUCCESS);
        Ok(String::from_utf8(out).expect("text"))
    }
}

/// `co task new` makes the store with its first task, managed by the caller; the next forward step waits for a daemon.
///
/// Breaks: ask the daemon for the queue of a store that holds nothing, and the first task is refused; ask it of none,
/// and the second task opens unasked; or fetch main's head from the settings' address, and a clone of another
/// repository, as `co`'s own with the sample's settings, opens no task.
#[test]
fn the_first_task_of_a_new_company_makes_its_store_and_needs_no_daemon() {
    let company = NewCompany::open();
    company
        .opens("Set up the company", |_| ())
        .expect("the first task opens");
    let task = Store::folder(&company.tasks)
        .load("T-0001")
        .expect("the first task");
    assert_eq!(task.title, "Set up the company");
    assert_eq!(task.role_of(&session("local_x")), Some(MANAGER));
    let refused = company
        .opens("The second", |_| ())
        .expect_err("no daemon says what waits");
    assert!(
        refused.to_string().starts_with("cannot read your queue: "),
        "{refused}"
    );
}

/// Break: say of a message without a row only that the task takes it, and its writer waits for news that never come.
#[test]
fn a_message_filed_without_a_row_says_what_its_thread_hears() {
    for (row, says) in [
        (
            None,
            "No row is named, so its thread hears nothing until T-0001 is over: `co task thread T-0001/<row>`",
        ),
        (Some("Menu"), "Its thread hears of T-0001/Menu alone"),
    ] {
        let company = NewCompany::open();
        company
            .opens("Set up the company", |_| ())
            .expect("the first task opens");
        let plan = "| task | owner | state |\n|---|---|---|\n| Menu | free (developer) | open |\n";
        fs::write(company.tasks.join("T-0001/plan.md"), plan).expect("a plan");
        let id = StoreId::of(&company.tasks).expect("the store");
        let folder = Home::at(company.home.path()).state_dir(&id);
        fs::create_dir_all(&folder).expect("the daemon's folder");
        let given = include_str!("../fixtures/slack_given.json");
        fs::write(folder.join("slack.json"), given).expect("a message");
        let stand_in = StandIn {
            home: company.home.path(),
            tasks: &company.tasks,
        };
        stand_in.serve(|_: Request<IgnoredAny>| Answer::of(&Vec::<Item>::new()));
        let printed = company
            .opens("Menu", |new| {
                new.slack = Some("S-0001".parse().expect("a number"));
                new.into = Some("T-0001".to_owned());
                new.row = row.map(str::to_owned);
            })
            .expect("the task takes the message");
        assert!(printed.contains(says), "{printed}");
    }
}

/// The store gets a repository of its own only where no locked command writes to it: decisions read their record there.
/// Breaks: move whatever the table says; ask for one of the two places alone; or refuse a company without a lock.
#[test]
fn the_stores_own_repository_is_refused_where_a_lock_leaves_it_open() {
    let lock = |kept: &str| {
        format!(
            "[lock]\non = true\nwho = {{ only = [\"one\"] }}\nplaces = []\nkept = [{kept}]\n"
        )
    };
    let path = std::env::var_os("PATH").expect("a PATH");
    for (table, refused) in [
        (lock(""), true),
        (lock("\"~/main/.tasks/other\""), true),
        (lock("\"~/main/.tasks/.git\""), true),
        (lock("\"~/main/.git/co-tasks\""), true),
        (
            lock("\"~/main/.tasks/.git\", \"~/main/.git/co-tasks\""),
            false,
        ),
        (lock("\"~/main/.tasks\", \"~/main/.git\""), false),
        (String::new(), false),
    ] {
        let clones = Clones::open();
        let main = clones.clone("main");
        let store = clones.store(&main, Writers::Any);
        store
            .log("reminders", "reminder", |_| {
                Ok::<_, StoreError>(vec!["1".to_owned()])
            })
            .expect("a write");
        copy(Build::compiled().path(), &main.join("build"));
        fs::write(main.join("build/shell.toml"), &table).expect("the table");
        let vars = Env(BTreeMap::from([
            (OsString::from("HOME"), clones.dir().into()),
            (OsString::from("PATH"), path.clone()),
        ]));
        let mut out = Vec::new();
        let mut ctx = Context {
            company: Company::new(&vars, Build::at(main.join("build")), SystemClock),
            out: &mut out,
        };

        let ran = ctx.run(TaskArgs::Task(TaskCommand::Repository(RepositoryArgs {
            whose: Whose::Own,
        })));

        let said = ran.err().map(|why| why.to_string()).unwrap_or_default();
        assert_eq!(said.contains("to `kept` first"), refused, "{table}: {said}");
        if refused {
            assert!(main.join(".tasks/.git").is_file(), "{table}");
        }
    }
}
