//! A call to the other machine through the door of whoever may make it.

use std::{
    error::Error,
    fs,
    io::{
        self,
        Read as _,
        Write as _,
    },
    os::unix::net::{
        UnixListener,
        UnixStream,
    },
    path::PathBuf,
    sync::mpsc,
    thread,
    time::Duration,
};

use co_fixtures::Program as _;
use co_run::{
    JOB,
    Job,
    Machine,
    Offers,
    Part,
    Reach,
    Relayed,
    Runners,
    Stays,
};
use nix::{
    sys::stat::Mode,
    unistd::mkfifo,
};
use tempfile::TempDir;

use super::{
    TAKES,
    Tar,
};

type Outcome<T = ()> = Result<T, Box<dyn Error>>;

const WORD: &str = "0123456789abcdef0123456789abcdef";

/// A door behind which `script` is the call.
struct Door {
    folder: TempDir,
    /// What each call came to.
    relayed: mpsc::Receiver<io::Result<Relayed>>,
}

impl Door {
    fn of(script: &str) -> Outcome<Door> {
        let (came_to, relayed) = mpsc::channel();
        let door = Door {
            folder: tempfile::tempdir()?,
            relayed,
        };
        let call = door.folder.path().join("call");
        call.script(&format!("#!/bin/bash\n{script}"))?;
        let listener = UnixListener::bind(door.socket())?;
        let machine = Machine {
            call: Reach::Program(vec![call.display().to_string()]),
            ..Machine::through(PathBuf::new(), None)
        };
        thread::spawn(move || {
            while let Ok((mut caller, _)) = listener.accept() {
                let mut word = [0; JOB.len()];
                let named = caller.read_exact(&mut word).is_ok() && word == *JOB;
                if named {
                    let (machine, came_to) = (machine.clone(), came_to.clone());
                    thread::spawn(move || came_to.send(machine.relays(&caller)));
                }
            }
        });
        Ok(door)
    }

    /// What its next call came to.
    fn relays(&self) -> Outcome<Relayed> {
        Ok(self.relayed.recv_timeout(Duration::from_secs(20))??)
    }

    fn socket(&self) -> PathBuf {
        self.folder.path().join("door")
    }

    /// How a job ends that `files` go with, and its log.
    fn run(
        &self,
        files: &[u8],
        silent: Duration,
    ) -> Outcome<(Result<i32, Stays>, String)> {
        let job = Job {
            repo: "ada/tool".parse()?,
            commit: "1".repeat(40).parse()?,
            command: ["cargo", "test"].map(str::to_owned).into(),
            tree: "2".repeat(40).parse()?,
            branch: "work".to_owned(),
            hosted: None,
            runners: Runners::default(),
        };
        let machine = Machine {
            silent,
            ..Machine::through(self.socket(), None)
        };
        let mut log = Vec::new();
        let waits = self.folder.path().join("waits");
        let ended = machine.run(
            &job,
            &Tar(files),
            &waits,
            &mut [Part {
                command: &job.command,
                log: &mut log,
                offers: &mut Offers::default(),
            }],
        );
        let ended = ended
            .and_then(|mut ends| ends.remove(0))
            .map(|end| end.code);
        Ok((ended, String::from_utf8(log)?))
    }
}

/// Breaks: cut a side at its first piece; leave the call's input open; give another code back than the call's.
#[test]
fn a_job_goes_through_the_door_whole_and_its_end_comes_back() -> Outcome {
    let long = "x".repeat(300_000);
    for code in [0, 101] {
        let door = Door::of(&format!(
            "{TAKES}\nhead -c \"$size\" > \"$(dirname \"$0\")/sent\"\necho 'started 7 {WORD}'\necho 'test result: ok. 3 passed; 0 failed'\nhead -c \
             300000 /dev/zero | tr '\\0' y\necho\necho 'ended {WORD} {code} 9'\nexit {code}\n"
        ))?;
        let (ended, log) = door.run(long.as_bytes(), Duration::from_secs(20))?;
        assert_eq!(ended, Ok(code));
        assert!(log.contains("3 passed") && log.matches('y').count() >= 300_000);
        let sent = fs::read_to_string(door.folder.path().join("sent"))?;
        assert_eq!(sent.len(), long.len());
    }
    Ok(())
}

/// The machine's last line counts only with the call's own code. Break: take a side without an end for a good one.
#[test]
fn an_end_that_the_call_does_not_confirm_is_a_lost_machine() -> Outcome {
    let door = Door::of(&format!(
        "{TAKES}\necho 'started 7 {WORD}'\necho 'test result: ok. 3 passed; 0 failed'\necho 'ended {WORD} 0 9'\nexit 255\n"
    ))?;
    let (ended, _) = door.run(b"files", Duration::from_secs(20))?;
    assert!(matches!(ended, Err(Stays::Lost(_))), "{ended:?}");
    Ok(())
}

/// A run that is taken out takes its call with it. Breaks: leave the call when its caller is gone; keep the call's lock
/// while it is waited for, once its output is closed.
#[test]
fn a_caller_that_is_gone_ends_the_call() -> Outcome {
    for output in ["", "exec >&-\n"] {
        let door = Door::of(&format!(
            "exec 9> \"$(dirname \"$0\")/lives\"\n{TAKES}\necho 'started 7 {WORD}'\n{output}exec sleep 60\n"
        ))?;
        let lives = door.folder.path().join("lives");
        mkfifo(&lives, Mode::S_IRWXU)?;
        let (ended, end) = mpsc::channel();
        // It reads to its end once the call, which holds it open, is gone.
        thread::spawn(move || ended.send(fs::read(lives)));
        let (run, _) = door.run(b"files", Duration::from_millis(300))?;
        assert!(matches!(run, Err(Stays::Lost(_))), "{run:?}");
        end.recv_timeout(Duration::from_secs(20))??;
    }
    Ok(())
}

/// Break: wait for the call before it is ended, where what it says reaches nobody.
#[test]
fn a_call_that_talks_on_and_takes_no_files_ends_with_its_caller() -> Outcome {
    // One page more than a pipe holds, so the door still hands it over when the caller goes.
    let files = vec![0; 0x1_1000];
    let door = Door::of("exec 9> \"$(dirname \"$0\")/lives\"\nexec yes\n")?;
    let lives = door.folder.path().join("lives");
    mkfifo(&lives, Mode::S_IRWXU)?;
    let (ended, end) = mpsc::channel();
    // It reads to its end once the call, which holds it open, is gone.
    thread::spawn(move || ended.send(fs::read(lives)));
    let mut caller = UnixStream::connect(door.socket())?;
    caller.write_all(JOB)?;
    caller.write_all(&u32::try_from(files.len())?.to_be_bytes())?;
    caller.write_all(&files)?;
    caller.read_exact(&mut vec![0; 0x1_0000])?;
    drop(caller);
    end.recv_timeout(Duration::from_secs(20))??;
    Ok(())
}

/// A key that the machine refuses is told apart from a machine that is down, though ssh ends with 255 for both, and from a
/// job that prints the same words.
/// Breaks: judge by the exit code alone; read the words of a machine that answered.
#[test]
fn a_refused_sign_in_is_no_closed_machine() -> Outcome {
    let refuses = "the other machine refuses the sign-in";
    let closed = "the other machine is closed or silent";
    for (says, code, why, relayed) in [
        (
            "job@192.0.2.1: Permission denied (publickey).",
            255,
            refuses,
            Relayed::Refused,
        ),
        (
            "Host key verification failed.",
            255,
            refuses,
            Relayed::Refused,
        ),
        (
            "ssh: connect to host 192.0.2.1 port 22: Operation timed out",
            255,
            closed,
            Relayed::Closed,
        ),
        (
            "job@192.0.2.1: Permission denied (publickey).",
            1,
            closed,
            Relayed::Closed,
        ),
    ] {
        let door = Door::of(&format!("echo '{says}' >&2\nexit {code}\n"))?;
        let (ended, _) = door.run(b"files", Duration::from_secs(20))?;
        assert_eq!(ended, Err(Stays::Shut(why.to_owned())), "{says} {code}");
        assert_eq!(door.relays()?, relayed, "{says} {code}");
    }
    let door = Door::of(&format!(
        "{TAKES}\necho 'started 7 {WORD}'\necho 'job: Permission denied (publickey).' >&2\nexit 255\n"
    ))?;
    let (ended, _) = door.run(b"files", Duration::from_secs(20))?;
    assert_eq!(ended, Err(Stays::Lost(Vec::new())));
    assert_eq!(door.relays()?, Relayed::Answered);
    Ok(())
}

/// Break: run on this machine what found the door shut.
#[test]
fn a_shut_door_is_no_reason_to_run_here() -> Outcome {
    let folder = tempfile::tempdir()?;
    let nowhere = Machine::through(folder.path().join("none/door"), None);
    let job = Job {
        repo: "ada/tool".parse()?,
        commit: "1".repeat(40).parse()?,
        command: vec!["cargo".to_owned()],
        tree: "2".repeat(40).parse()?,
        branch: "work".to_owned(),
        hosted: None,
        runners: Runners::default(),
    };
    let waits = folder.path().join("waits");
    let ended = nowhere.run(
        &job,
        &Tar(&[]),
        &waits,
        &mut [Part {
            command: &job.command,
            log: &mut Vec::new(),
            offers: &mut Offers::default(),
        }],
    );
    assert!(matches!(ended, Err(Stays::Shut(_))), "{ended:?}");
    Ok(())
}
