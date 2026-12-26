//! The door through which a run's own process reaches the other machine: the daemon starts the call, which macOS's lock
//! keeps from that process, and passes nothing itself.

use std::io::{self, Read as _};
use std::os::fd::OwnedFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::process::{Command, ExitStatus, Stdio};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use co_core::daemon::{Caller, StoreId};
use co_core::{Home, Refusal};
use co_messages::server::Peer as _;
use co_messages::unaccepted::Unaccepted;
use co_run::JOB;
use co_sys::NewSession as _;

use super::installed::Installed;

/// How long a caller has to say what it wants.
const SAYS: Duration = Duration::from_secs(5);
/// How many calls stand at once; one more is closed. The other machine has fewer places, and a run may wait for one.
const MOST: usize = 64;

/// Starts `co run call` for each caller, with the connection as its input.
pub struct Calls {
    /// Which callers may have one.
    pub installed: Installed,
    /// The installed `co`.
    pub program: PathBuf,
}

impl Calls {
    /// Where the daemon of the store `id` opens the door, beside its socket below `home`.
    pub fn socket(home: &Home, id: &StoreId) -> PathBuf {
        home.daemon_socket(id).with_file_name("calls.sock")
    }

    /// Answers each connection of `listener` until it fails.
    pub fn serve(self, listener: &UnixListener) -> io::Result<()> {
        let calls = Arc::new(self);
        for stream in listener.incoming() {
            let stream = match stream {
                Ok(stream) => stream,
                Err(error) => {
                    Unaccepted::outlast(error)?;
                    continue;
                }
            };
            // This loop holds one; each thread holds its own.
            if Arc::strong_count(&calls) > MOST {
                tracing::warn!("co daemon: a call past the most at once was closed");
                continue;
            }
            let calls = Arc::clone(&calls);
            thread::Builder::new()
                .name("co call".to_owned())
                .spawn(move || match calls.answer(stream) {
                    Ok(status) => tracing::debug!(%status, "co daemon: a call to the other machine ended"),
                    Err(error) => tracing::warn!(%error, "co daemon: no call to the other machine"),
                })?;
        }
        Ok(())
    }

    /// Starts the call for the process behind `stream` and waits for its end.
    fn answer(&self, mut stream: UnixStream) -> Result<ExitStatus, Refusal> {
        let lost = |error: io::Error| Refusal::new(format!("the caller is lost: {error}"));
        let caller = Caller::peer(&stream).map_err(lost)?;
        let asker = self.installed.asker(&caller)?;
        stream.set_read_timeout(Some(SAYS)).map_err(lost)?;
        let mut word = [0; JOB.len()];
        stream.read_exact(&mut word).map_err(lost)?;
        if word != *JOB {
            return Err(Refusal::new(format!("{asker} names no call")));
        }
        stream.set_read_timeout(None).map_err(lost)?;
        tracing::info!(%asker, "co daemon: a run is handed to the other machine");
        // In a session of its own it outlives this daemon, and the run with it.
        let mut call = Command::new(&self.program);
        call.args(["run", "call"])
            .stdin(OwnedFd::from(stream))
            .stdout(Stdio::null())
            .new_session();
        call.status()
            .map_err(|error| Refusal::new(format!("{}: {error}", self.program.display())))
    }
}
