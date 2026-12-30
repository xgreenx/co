//! The launchers duty, against a stand-in for launchd that refuses to start the launcher of one member.

use std::{
    collections::BTreeMap,
    fs,
    sync::{
        Arc,
        Mutex,
    },
};

use co_core::{
    Command,
    CommandRunner,
    Done,
    LauncherRoots,
    MemberName,
    RunError,
};
use co_watch::{
    duty::Duty as _,
    launchers::{
        Launchers,
        Unstarted,
    },
};
use jiff::Timestamp;
use tempfile::TempDir;

/// How launchd has the launcher of `ada`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Has {
    /// It runs a process on the program before.
    Runs,
    /// It refuses to start it.
    Refuses,
    /// It has no such job.
    Nothing,
}

/// launchd, whose job of `ada` it holds; every other job runs.
struct Launchd {
    ada: Mutex<Has>,
    /// Whether it loads no job.
    is_closed: Mutex<bool>,
    /// Whether it unloads no job.
    holds: Mutex<bool>,
    calls: Mutex<Vec<String>>,
}

impl Launchd {
    fn ada(&self) -> Has {
        *self.ada.lock().expect("the job")
    }

    fn set(&self, has: Has) {
        *self.ada.lock().expect("the job") = has;
    }

    fn close(&self, is_closed: bool) {
        *self.is_closed.lock().expect("whether") = is_closed;
    }

    /// The loads and unloads since the last look at this.
    fn calls(&self) -> Vec<String> {
        std::mem::take(&mut *self.calls.lock().expect("the calls"))
    }
}

impl CommandRunner for Launchd {
    fn run(&self, command: &Command) -> Result<Done, RunError> {
        let argv = command.argv();
        let (verb, last) = (argv[1].as_str(), argv.last().expect("a target"));
        let is_ada = last.ends_with(".ada");
        let mut said = String::new();
        let mut code = 0;
        match (verb, self.ada()) {
            ("print", Has::Nothing) if is_ada => code = 113,
            ("print", has) => {
                let state = match has {
                    Has::Refuses if is_ada => {
                        "\tproperties = keepalive | needs LWCR update | has LWCR"
                    }
                    _ => "\tpid = 42\n\tproperties = keepalive | needs LWCR update",
                };
                said = format!("{last} = {{\n\tpath = /agents/ada.plist\n{state}\n}}\n");
            }
            ("bootout", _) if *self.holds.lock().expect("whether") => code = 5,
            ("bootout", _) => self.set(Has::Nothing),
            ("bootstrap", _) if *self.is_closed.lock().expect("whether") => code = 5,
            ("bootstrap", _) => self.set(Has::Runs),
            _ => panic!("{argv:?}"),
        }
        if verb != "print" {
            let name = last.rsplit(['/', '.']).find(|part| *part != "plist");
            let call = format!("{verb} {}", name.expect("a name"));
            self.calls.lock().expect("the calls").push(call);
        }
        Ok(Done {
            program: argv[0].clone(),
            code: Some(code),
            signal: None,
            stdout: said.into_bytes(),
            stderr: Vec::new(),
        })
    }
}

/// Breaks: unload a launcher that runs, or one before its file is written down; load one that a person unloaded; forget one
/// that did not load; tell of it at each pass; or tell a person to load one that launchd still has.
#[test]
fn a_launcher_that_launchd_refuses_to_start_is_loaded_anew() {
    let folder = TempDir::new().expect("a folder");
    for member in ["ada", "grace"] {
        fs::create_dir(folder.path().join(member)).expect("a launcher's folder");
    }
    let launchd = Arc::new(Launchd {
        ada: Mutex::new(Has::Runs),
        is_closed: Mutex::default(),
        holds: Mutex::default(),
        calls: Mutex::default(),
    });
    let mut duty = Launchers {
        roots: LauncherRoots {
            folder: folder.path().to_owned(),
            launchd: launchd.clone(),
        },
        noted: false,
    };
    let mut told = BTreeMap::<MemberName, Unstarted>::new();
    let now = Timestamp::UNIX_EPOCH;
    let mut pass = || {
        let tells = duty.pass(&mut told, now).expect("a pass");
        let texts: Vec<_> = tells.into_iter().map(|tell| tell.text).collect();
        (texts, told.len(), duty.next(now).is_some())
    };
    let quiet = || (Vec::new(), 0, false);

    for has in [Has::Runs, Has::Nothing] {
        launchd.set(has);
        assert_eq!(pass(), quiet(), "{has:?}");
        assert_eq!(launchd.calls(), [""; 0], "{has:?}");
    }

    launchd.set(Has::Refuses);
    assert_eq!(pass(), (Vec::new(), 1, true));
    assert_eq!(launchd.calls(), [""; 0]);
    assert_eq!(pass(), quiet());
    assert_eq!(launchd.calls(), ["bootout ada", "bootstrap ada"]);
    assert_eq!(launchd.ada(), Has::Runs);

    launchd.set(Has::Refuses);
    launchd.close(true);
    pass();
    let (texts, noted, _) = pass();
    assert_eq!((texts.len(), noted), (1, 1));
    assert!(texts[0].contains("'/agents/ada.plist'"), "{}", texts[0]);
    assert!(!texts[0].contains("bootout"), "{}", texts[0]);
    assert_eq!(pass(), (Vec::new(), 1, false));
    launchd.calls();
    launchd.close(false);
    assert_eq!(pass(), quiet());
    assert_eq!(launchd.calls(), ["bootstrap ada"]);

    launchd.set(Has::Refuses);
    *launchd.holds.lock().expect("whether") = true;
    pass();
    let (texts, ..) = pass();
    let unload = texts[0].find("`launchctl bootout gui/$(id -u)/");
    let load = texts[0].find("`launchctl bootstrap gui/$(id -u)");
    assert!(unload.is_some() && unload < load, "{}", texts[0]);
}
