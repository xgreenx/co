//! `co publish` as each write starts it: a publish that refuses still tells the managers through the daemon.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixListener;
use std::sync::mpsc::{self, Receiver};
use std::thread;

use co_cli::cmd::task::TaskArgs;
use co_cli::{Company, Context};
use co_core::daemon::{Reply, Request, Route, StoreId};
use co_core::{Build, Env, Home, SystemClock};
use co_fixtures::github::Repo;
use co_fixtures::tasks::TaskFolder;
use co_messages::envelope::{SentTo, UnpublishedAsk, UnpublishedRoute};
use co_store::publish::Stall;
use tempfile::TempDir;

/// A store, a home short enough for the daemon's socket, and a main checkout with no App settings, where the
/// publisher refuses before its run.
struct Case {
    folder: TaskFolder,
    home: TempDir,
    main: TempDir,
}

impl Case {
    fn open() -> Case {
        let main = TempDir::new().expect("a checkout");
        main.path().init("main");
        fs::create_dir_all(main.path().join("build")).expect("the build folder");
        let folder = TaskFolder::open();
        folder.staffed();
        Case {
            folder,
            home: tempfile::Builder::new()
                .prefix("co")
                .tempdir_in("/tmp")
                .expect("a short home"),
            main,
        }
    }

    /// A daemon at the store's socket that refuses each ask, as one does a backlog not yet late: what it was asked.
    fn daemon(&self) -> Receiver<Request<UnpublishedAsk>> {
        let id = StoreId::of(self.folder.root()).expect("the store's id");
        let path = Home::at(self.home.path()).daemon_socket(&id);
        fs::create_dir_all(path.parent().expect("a folder")).expect("the socket's folder");
        let listener = UnixListener::bind(&path).expect("the socket binds");
        let (asked, asks) = mpsc::channel();
        let reply = serde_json::to_string(&Reply::<SentTo>::Refused("not late".into())).expect("a reply");
        thread::spawn(move || {
            for stream in listener.incoming().map_while(Result::ok) {
                let mut line = String::new();
                if BufReader::new(&stream).read_line(&mut line).is_err() {
                    continue;
                }
                asked
                    .send(serde_json::from_str(&line).expect("an unpublished ask"))
                    .ok();
                (&stream).write_all(format!("{reply}\n").as_bytes()).ok();
            }
        });
        asks
    }

    /// `co publish` on this case's store, run in-process.
    fn publish(&self) -> Result<(), String> {
        let env = Env(BTreeMap::from([
            (
                OsString::from("COMPANY_TASKS"),
                self.folder.root().as_os_str().to_owned(),
            ),
            (OsString::from("HOME"), self.home.path().as_os_str().to_owned()),
        ]));
        let mut out = Vec::new();
        let mut ctx = Context {
            company: Company::new(&env, Build::at(self.main.path().join("build")), SystemClock),
            out: &mut out,
        };
        ctx.run(TaskArgs::Publish).map(drop).map_err(|e| e.to_string())
    }
}

/// Without the App's settings no push starts, so every write's publisher refuses the same way: each refusal asks the
/// daemon to tell the managers of a failing publish, which it does once the backlog is late.
#[test]
fn a_publish_refused_before_its_run_asks_the_daemon_to_tell_the_managers() {
    let case = Case::open();
    let asks = case.daemon();

    let refused = case.publish().expect_err("no App settings");

    assert!(refused.contains(".claude/settings.json"), "{refused}");
    let asked = asks.try_recv().expect("an ask before the refusal");
    assert_eq!(asked.route, UnpublishedRoute::NAME);
    assert_eq!(asked.ask, UnpublishedAsk { stall: Stall::Failing });
    assert!(asks.try_recv().is_err(), "one ask");
}
