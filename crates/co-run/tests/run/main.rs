//! co-run's suite: runs in processes of their own that take turns, a dead one and what it left, a stop, the files a run
//! tests, and a run taken out. Each command says over a named pipe that it started and goes on when a second one says
//! so, so no test waits for a time.

use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

use co_core::{At, Clock as _, Lane, Refusal, SystemClock};
use co_run::{End, Entry, Files, Out, Runs, State, Stop, Turn, What};
use nix::sys::signal::{Signal, kill};
use nix::sys::stat::Mode;
use nix::unistd::{Pid, mkfifo};
use tempfile::TempDir;

/// The queue's folder, for the process of a run.
const RUNS: &str = "CO_RUN_TEST_RUNS";
/// The run, for its process.
const ENTRY: &str = "CO_RUN_TEST_ENTRY";
/// The script that starts the run's command.
const SCRIPT: &str = "CO_RUN_TEST_SCRIPT";

/// A stop that holds while a file stands, and is lifted by a word on a pipe.
struct FileStop(PathBuf);

impl Stop for FileStop {
    fn holds(&self) -> bool {
        self.0.join("stop").exists()
    }

    fn lifted(&self) -> Result<(), Refusal> {
        fs::read(self.0.join("lift"))
            .map(drop)
            .map_err(|error| Refusal::new(error.to_string()))
    }
}

#[test]
#[ignore = "the process of a run, which the other tests start"]
fn a_run() {
    let var = |name| std::env::var(name).expect("the test names it");
    let runs = PathBuf::from(var(RUNS));
    let stop = FileStop(runs.parent().expect("a folder").to_owned());
    let entry: Entry = serde_json::from_str(&var(ENTRY)).expect("a run");
    let queue = Runs::at(runs).expect("the queue");
    let mut turn = Turn::take(queue, entry, io::stdin()).expect("its place");
    if turn.wait(&stop, &SystemClock).expect("a turn") {
        let script = std::env::var_os(SCRIPT).map(PathBuf::from);
        turn.run(script, &SystemClock).expect("an end");
    }
}

/// A queue, a clone of one file, and the pipes its commands speak over.
struct Machine {
    folder: TempDir,
    runs: Runs,
}

impl Machine {
    fn new() -> Machine {
        let folder = tempfile::tempdir().expect("a folder");
        let clone = folder.path().join("clone");
        fs::create_dir(&clone).expect("a folder");
        fs::write(clone.join("tested"), "as added\n").expect("a file");
        let init = Command::new("git").args(["init", "-q"]).current_dir(&clone).status();
        assert!(init.expect("git runs").success());
        let runs = Runs::at(folder.path().join("runs")).expect("a queue");
        Machine { folder, runs }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.folder.path().join(name)
    }

    fn clone(&self) -> PathBuf {
        self.path("clone")
    }

    fn pipe(&self, name: &str) -> PathBuf {
        let path = self.path(name);
        mkfifo(&path, Mode::S_IRWXU).expect("a pipe");
        path
    }

    /// A run that notes its start, says so, waits for the word to go on, and notes its end.
    fn talking(&self, name: &str) -> What {
        let (up, go) = (self.pipe(&format!("{name}.up")), self.pipe(&format!("{name}.go")));
        let journal = self.path("journal");
        let script = format!(
            "echo {name} starts >> '{journal}'; echo up > '{up}'; read word < '{go}'; echo {name} ends >> '{journal}'",
            journal = journal.display(),
            up = up.display(),
            go = go.display(),
        );
        self.what(&["sh", "-c", &script])
    }

    fn what(&self, command: &[&str]) -> What {
        let files = Files::of(&self.clone()).expect("the files");
        What {
            owner: "Ada".to_owned(),
            task: None,
            repo: None,
            clone: files.clone,
            commit: files.commit,
            tree: Some(files.tree),
            command: command.iter().map(|word| (*word).to_owned()).collect(),
            lane: Lane::Main,
            front: None,
            alone: false,
            mac: None,
            until: None,
        }
    }

    fn add(&self, what: What) -> u64 {
        self.add_through(what, None)
    }

    fn add_through(&self, what: What, script: Option<&Path>) -> u64 {
        let place = self.runs.add(what, SystemClock.now().into()).expect("a place");
        let id = place.id();
        let entry = serde_json::to_string(place.entry()).expect("a document");
        let mut command = Command::new(std::env::current_exe().expect("this program"));
        command
            .args(["--exact", "a_run", "--ignored"])
            .env(RUNS, self.path("runs"))
            .env(ENTRY, entry);
        if let Some(script) = script {
            command.env(SCRIPT, script);
        }
        place.hand_to(&mut command).expect("a process");
        id
    }

    /// Waits until the run's command has started.
    fn started(&self, name: &str) {
        fs::read(self.path(&format!("{name}.up"))).expect("a word");
    }

    /// Lets the run's command end.
    fn go(&self, name: &str) {
        fs::write(self.path(&format!("{name}.go")), "go\n").expect("a word");
    }

    /// Waits until the run's process is gone, and says how it stands.
    fn ended(&self, id: u64) -> State {
        let lock = File::open(self.path(&format!("runs/{id}.lock"))).expect("a lock");
        lock.lock_shared().expect("its process ends");
        drop(lock);
        self.state(id)
    }

    fn state(&self, id: u64) -> State {
        self.runs.one(id).expect("the run").state
    }

    /// Kills the run's own process alone.
    fn kill(&self, id: u64) {
        let process = self.runs.one(id).expect("the run").entry.process.expect("its process");
        kill(Pid::from_raw(process.pid.0), Signal::SIGKILL).expect("a kill");
    }

    fn journal(&self) -> Vec<String> {
        let noted = fs::read_to_string(self.path("journal")).unwrap_or_default();
        noted.lines().map(str::to_owned).collect()
    }

    fn output(&self, id: u64) -> String {
        fs::read_to_string(self.runs.log(id)).expect("a log")
    }
}

#[test]
fn two_of_a_lane_never_overlap_and_go_in_the_order_added() {
    let machine = Machine::new();
    let first = machine.add(machine.talking("first"));
    machine.started("first");
    let second = machine.add(machine.talking("second"));
    assert_eq!(machine.state(second), State::Waiting);
    machine.go("first");
    machine.started("second");
    machine.go("second");
    assert_eq!(machine.ended(first), State::Ended(End::Passed));
    assert_eq!(machine.ended(second), State::Ended(End::Passed));
    assert_eq!(
        machine.journal(),
        ["first starts", "first ends", "second starts", "second ends"]
    );
}

#[test]
fn a_run_of_the_other_lane_goes_beside_it() {
    let machine = Machine::new();
    let main = machine.add(machine.talking("main"));
    machine.started("main");
    let short = What {
        lane: Lane::Short,
        ..machine.talking("short")
    };
    let short = machine.add(short);
    machine.started("short");
    assert_eq!(
        [machine.state(main), machine.state(short)],
        [State::Running, State::Running]
    );
    machine.go("short");
    machine.go("main");
    machine.ended(main);
    machine.ended(short);
}

#[test]
fn a_run_alone_waits_for_both_lanes_and_holds_both() {
    let machine = Machine::new();
    machine.add(machine.talking("main"));
    machine.started("main");
    let short = What {
        lane: Lane::Short,
        ..machine.talking("short")
    };
    machine.add(short);
    machine.started("short");
    let alone = What {
        alone: true,
        ..machine.talking("alone")
    };
    let alone = machine.add(alone);
    let behind = What {
        lane: Lane::Short,
        ..machine.talking("behind")
    };
    let behind = machine.add(behind);
    machine.go("main");
    machine.go("short");
    machine.started("alone");
    assert_eq!(machine.state(behind), State::Waiting);
    machine.go("alone");
    machine.started("behind");
    machine.go("behind");
    machine.ended(alone);
    machine.ended(behind);
    let order = machine.journal();
    let mut before = order[..4].to_vec();
    before.sort();
    assert_eq!(before, ["main ends", "main starts", "short ends", "short starts"]);
    assert_eq!(
        order[4..],
        ["alone starts", "alone ends", "behind starts", "behind ends"]
    );
}

#[test]
fn a_run_in_front_goes_before_one_that_waited_longer() {
    let machine = Machine::new();
    machine.add(machine.talking("running"));
    machine.started("running");
    let waiting = machine.add(machine.talking("waiting"));
    let front = What {
        front: Some("pin".to_owned()),
        ..machine.talking("front")
    };
    machine.add(front);
    machine.go("running");
    machine.started("front");
    assert_eq!(machine.state(waiting), State::Waiting);
    machine.go("front");
    machine.started("waiting");
    machine.go("waiting");
    machine.ended(waiting);
}

#[test]
fn a_killed_waiter_does_not_stop_the_one_behind_it() {
    let machine = Machine::new();
    machine.add(machine.talking("first"));
    machine.started("first");
    // It waits for the word that lifts a stop, so its process is known to have taken its place.
    let lift = machine.pipe("lift");
    fs::write(machine.path("stop"), "").expect("a stop");
    let killed = What {
        lane: Lane::Short,
        ..machine.talking("killed")
    };
    let killed = machine.add(killed);
    let word = File::options().write(true).open(&lift).expect("it waits");
    fs::remove_file(machine.path("stop")).expect("a lift");
    let behind = What {
        lane: Lane::Short,
        ..machine.talking("behind")
    };
    let behind = machine.add(behind);
    machine.kill(killed);
    assert_eq!(machine.ended(killed), State::Died { building: false });
    drop(word);
    machine.started("behind");
    machine.go("behind");
    assert_eq!(machine.ended(behind), State::Ended(End::Passed));
    machine.go("first");
}

#[test]
fn what_a_killed_run_started_still_holds_its_turn() {
    let machine = Machine::new();
    let killed = machine.add(machine.talking("killed"));
    machine.started("killed");
    machine.kill(killed);
    assert_eq!(machine.ended(killed), State::Died { building: true });
    let next = machine.add(machine.talking("next"));
    machine.go("killed");
    machine.started("next");
    machine.go("next");
    machine.ended(next);
    assert_eq!(machine.state(killed), State::Died { building: false });
    assert_eq!(
        machine.journal(),
        ["killed starts", "killed ends", "next starts", "next ends"]
    );
}

#[test]
fn a_stop_holds_a_run_until_it_is_lifted() {
    let machine = Machine::new();
    let lift = machine.pipe("lift");
    fs::write(machine.path("stop"), "").expect("a stop");
    let held = machine.add(machine.what(&["true"]));
    let word = File::options().write(true).open(&lift).expect("it waits");
    assert_eq!(machine.state(held), State::Waiting);
    fs::remove_file(machine.path("stop")).expect("a lift");
    drop(word);
    assert_eq!(machine.ended(held), State::Ended(End::Passed));
}

#[test]
fn a_script_gets_the_files_as_they_were_when_the_run_was_added() {
    let machine = Machine::new();
    let script = machine.path("script");
    fs::write(&script, "#!/bin/sh\ngit show \"$2:tested\"\nshift 4\necho \"$@\"\n").expect("a script");
    let status = Command::new("chmod").arg("+x").arg(&script).status();
    assert!(status.expect("chmod runs").success());
    machine.add(machine.talking("first"));
    machine.started("first");
    let run = machine.add_through(machine.what(&["cargo", "test", "two words"]), Some(&script));
    fs::write(machine.clone().join("tested"), "edited since\n").expect("an edit");
    machine.go("first");
    assert_eq!(machine.ended(run), State::Ended(End::Passed));
    let output = machine.output(run);
    assert!(output.contains("as added\ncargo test two words\n"), "{output}");
}

#[test]
fn a_run_in_its_clone_does_not_start_on_other_files_than_were_added() {
    let machine = Machine::new();
    machine.add(machine.talking("first"));
    machine.started("first");
    let run = machine.add(machine.what(&["true"]));
    fs::write(machine.clone().join("tested"), "edited since\n").expect("an edit");
    machine.go("first");
    assert_eq!(machine.ended(run), State::Ended(End::Moved));
}

#[test]
fn an_edit_of_its_file_does_not_change_what_a_run_runs() {
    let machine = Machine::new();
    machine.add(machine.talking("first"));
    machine.started("first");
    let run = machine.add(machine.what(&["echo", "as asked"]));
    let mut entry = machine.runs.one(run).expect("the run").entry;
    entry.what.command = vec!["echo".to_owned(), "as edited".to_owned()];
    let path = machine.path(&format!("runs/{run}.json"));
    fs::write(path, serde_json::to_vec(&entry).expect("a document")).expect("an edit");
    machine.go("first");
    assert_eq!(machine.ended(run), State::Ended(End::Passed));
    let output = machine.output(run);
    assert!(output.contains("as asked") && !output.contains("as edited"), "{output}");
}

#[test]
fn a_run_taken_out_ends_with_all_it_started() {
    let machine = Machine::new();
    let run = machine.add(machine.talking("run"));
    machine.started("run");
    let out = Out {
        by: "Grace".to_owned(),
        why: "answered".to_owned(),
        at: At::from(SystemClock.now()),
    };
    machine.runs.take_out(run, &out).expect("it goes");
    assert_eq!(machine.ended(run), State::Out(out.clone()));
    let next = machine.add(machine.talking("next"));
    machine.started("next");
    machine.go("next");
    machine.ended(next);
    assert_eq!(machine.journal(), ["run starts", "next starts", "next ends"]);
    assert!(machine.runs.take_out(run, &out).is_err(), "it is over");
}

#[test]
fn a_command_that_fails_tells_its_exit_code() {
    let machine = Machine::new();
    let run = machine.add(machine.what(&["sh", "-c", "exit 3"]));
    assert_eq!(machine.ended(run), State::Ended(End::Failed(Some(3))));
}
