//! The daemon's door to the other machine: for whom it starts a call, and which.

use std::error::Error;
use std::fs;
use std::io::{self, Read as _, Write as _};
use std::os::unix::net::{UnixListener, UnixStream};
use std::process::Command;
use std::sync::Arc;
use std::thread;

use co_cli::cmd::daemon::calls::Calls;
use co_cli::cmd::daemon::installed::Installed;
use co_core::Refusal;
use co_core::daemon::Caller;
use co_fixtures::Program as _;
use co_messages::answer::{Asking, Identify};
use co_run::JOB;
use tempfile::TempDir;

type Outcome<T = ()> = Result<T, Box<dyn Error>>;

/// A run's own process: no session stands above it.
struct Nobody;

impl Identify for Nobody {
    fn asking(&self, _: &Caller) -> Result<Asking, Refusal> {
        Err(Refusal::new("no session"))
    }
}

/// The door of a daemon whose `co` says its words and what it hears.
fn door() -> Outcome<TempDir> {
    let folder = tempfile::tempdir()?;
    let program = folder.path().join("co");
    // Its input is the caller's connection, both ways.
    program.script("#!/bin/sh\nread heard\necho \"$* $heard\" >&0\n")?;
    let listener = UnixListener::bind(folder.path().join("door"))?;
    let calls = Calls {
        installed: Installed {
            identify: Arc::new(Nobody),
        },
        program,
    };
    thread::spawn(move || calls.serve(&listener));
    Ok(folder)
}

/// What comes back to one that says `word`.
fn heard(door: &TempDir, word: &[u8]) -> io::Result<String> {
    let mut stream = UnixStream::connect(door.path().join("door"))?;
    // The door may have closed before it read all.
    let _ = stream.write_all(&[word, b"the job\n"].concat());
    let mut back = String::new();
    match stream.read_to_string(&mut back) {
        Err(error) if error.kind() != io::ErrorKind::ConnectionReset => Err(error),
        _ => Ok(back),
    }
}

/// Breaks: start another command; read past the word; start one for any word.
#[test]
fn a_run_s_own_process_gets_its_call_and_no_other() -> Outcome {
    let door = door()?;
    assert_eq!(heard(&door, JOB)?, "run call the job\n");
    assert_eq!(heard(&door, b"any\n")?, "");
    Ok(())
}

/// Break: start a call without a look at the caller's program.
#[test]
fn another_program_gets_no_call() -> Outcome {
    let door = door()?;
    let asks = "import socket,sys\ns=socket.socket(socket.AF_UNIX)\ns.connect(sys.argv[1])\ntry:\n s.sendall(b'job\\nthe \
                job\\n')\n print(s.recv(100))\nexcept OSError: print(b'')";
    let program = fs::canonicalize("/usr/bin/python3")?;
    let out = Command::new(program)
        .args(["-I", "-c", asks])
        .arg(door.path().join("door"))
        .output()?;
    assert_eq!(
        String::from_utf8(out.stdout)?,
        "b''\n",
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    Ok(())
}
