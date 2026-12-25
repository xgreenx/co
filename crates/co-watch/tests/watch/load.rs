//! Which programs make this machine busy, as `ps` lists them, and whose they are.

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use co_core::{At, Command, CommandRunner, Done, LauncherRoots, Pid, RunError, SessionRecords};
use co_messages::members::KeptStaff;
use co_run::{Entry, Lane, Runs, What};
use co_watch::load::{Load as _, Program, ThisMachine};

use crate::duties::Desk;

const NOW: &str = "2026-12-23T18:00:00+00:00";
const ADA: &str = "ada";

/// A `ps` that prints this, and a launchd that knows no job.
struct Printed(String);

impl CommandRunner for Printed {
    fn run(&self, command: &Command) -> Result<Done, RunError> {
        Ok(Done {
            program: command.argv()[0].clone(),
            code: Some(0),
            signal: None,
            stdout: self.0.clone().into(),
            stderr: Vec::new(),
        })
    }
}

/// Break: take the lines as `ps` gives them, and the busiest are not the first; or look only for a session above a
/// program, and a run of the queue is nobody's, for its process stands under no session.
#[test]
fn the_busiest_programs_come_first_with_the_member_whose_run_they_are() {
    let desk = Desk::planned(&[]);
    desk.hire("local_ada", ADA, "developer");
    let folder = tempfile::tempdir().expect("a folder");
    let runs = Runs::at(folder.path()).expect("a queue");
    let now: At = NOW.parse().expect("a moment");
    let what = What {
        owner: "local_ada".to_owned(),
        task: None,
        repo: None,
        clone: PathBuf::from("/work/engine"),
        folder: PathBuf::new(),
        commit: None,
        tree: None,
        command: vec!["cargo".to_owned(), "test".to_owned()],
        lane: Lane::Main,
        front: None,
        alone: false,
        mac: None,
        server: None,
        part: None,
    };
    let place = runs.add(what, now).expect("a place");
    let own = Pid::own();
    let mut entry: Entry = place.entry().clone();
    entry.process = own.read().map(|proc| proc.start());
    entry.started = Some(now);
    let file = folder.path().join(format!("{}.json", entry.id));
    fs::write(file, serde_json::to_string(&entry).expect("a document")).expect("its file");

    let listed = format!(
        "    1   0.5 /sbin/launchd\n{:>5}  12.0 /opt/my tools/rustc\n    1 130.2 mds stores\n",
        own.0
    );
    let machine = ThisMachine {
        runner: Printed(listed),
        runs,
        callers: SessionRecords(folder.path().join("sessions")).with_launchers(LauncherRoots {
            folder: folder.path().join("launchers"),
            launchd: Arc::new(Printed(String::new())),
        }),
        staff: Arc::new(KeptStaff::of(Arc::clone(desk.store.reading()))),
    };
    let program = |name: &str, percent, member: Option<&str>| Program {
        name: name.to_owned(),
        percent,
        member: member.map(str::to_owned),
    };
    assert_eq!(
        machine.busiest(2).expect("the programs"),
        [program("mds stores", 130.2, None), program("rustc", 12.0, Some(ADA))]
    );
    drop(place);
}
