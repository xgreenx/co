//! The door through which a run's own process reaches the other machine: the daemon starts the call, which macOS's lock
//! keeps from that process, and passes nothing itself.

use std::{
    io::{
        self,
        Read as _,
    },
    os::{
        fd::OwnedFd,
        unix::net::{
            UnixListener,
            UnixStream,
        },
    },
    path::PathBuf,
    process::{
        Command,
        ExitStatus,
        Stdio,
    },
    sync::{
        Arc,
        atomic::{
            AtomicBool,
            Ordering,
        },
    },
    thread,
    time::Duration,
};

use co_core::{
    Home,
    Refusal,
    Sha,
    StartsAlone as _,
    TEAM_LEAD,
    daemon::{
        Caller,
        StoreId,
    },
};
use co_messages::{
    messages::record::Wake,
    msg::notices::WatcherSends,
    server::Peer as _,
    unaccepted::Unaccepted,
};
use co_run::{
    JOB,
    PROGRAM,
    Relayed,
};
use co_sys::NewSession as _;

use super::installed::Installed;

/// How long a caller has to say what it wants.
const SAYS: Duration = Duration::from_secs(5);
/// How many digits a commit has.
const COMMIT: usize = 40;
/// How many calls stand at once; one more is closed. The other machine has fewer places, and a run may wait for one.
const MOST: usize = 64;

/// What a lead hears of a sign-in that is refused.
pub const REFUSED: &str = "**The other machine refuses our sign-in, so the runs meant for it go to this one.** It does answer: either it no \
                           longer knows our key, or its host key is another one, or this machine's own file of one of \
                           the two is gone. You hear of it once, until a run goes over \
                           again.";

/// Tells a lead that the other machine refuses the sign-in: once, until a call goes over again.
pub struct Refusals {
    /// Who it is told by.
    pub sends: WatcherSends,
    /// Whether it is told.
    pub told: AtomicBool,
}

impl Refusals {
    /// Takes in that a call ended with `code`. One that found the machine closed says nothing of the sign-in.
    pub fn ended(&self, code: Option<i32>) {
        let is = |relayed: Relayed| code == Some(i32::from(relayed.code()));
        if is(Relayed::Answered) {
            self.told.store(false, Ordering::Release);
        } else if is(Relayed::Refused) && !self.told.swap(true, Ordering::AcqRel) {
            tracing::warn!("co daemon: the other machine refuses the sign-in");
            if let Err(error) = self.sends.send(TEAM_LEAD, REFUSED, false, Wake::Now) {
                tracing::warn!(%error, "co daemon: no lead heard of the refused sign-in; the next call tells it");
                self.told.store(false, Ordering::Release);
            }
        }
    }
}

/// Starts `co run call` for each caller, with the connection as its input.
pub struct Calls {
    /// Who hears of a refused sign-in.
    pub refusals: Refusals,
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
                    Ok(status) => {
                        tracing::debug!(%status, "co daemon: a call to the other machine ended");
                        calls.refusals.ended(status.code());
                    }
                    Err(error) => tracing::warn!(%error, "co daemon: no call to the other machine"),
                })?;
        }
        Ok(())
    }

    /// Starts the call for the process behind `stream` and waits for its end.
    fn answer(&self, mut stream: UnixStream) -> Result<ExitStatus, Refusal> {
        let lost =
            |error: io::Error| Refusal::new(format!("the caller is lost: {error}"));
        let caller = Caller::peer(&stream).map_err(lost)?;
        let asker = self.installed.asker(&caller)?;
        stream.set_read_timeout(Some(SAYS)).map_err(lost)?;
        let mut word = [0; JOB.len()];
        stream.read_exact(&mut word).map_err(lost)?;
        let nothing = || Refusal::new(format!("{asker} names no call"));
        // The caller names its own commit, since a job and the program that does it speak alike only then.
        let program = match &word {
            JOB => None,
            PROGRAM => {
                let mut commit = [0; COMMIT];
                stream.read_exact(&mut commit).map_err(lost)?;
                let commit = str::from_utf8(&commit).ok();
                let commit = commit.and_then(|commit| commit.parse::<Sha>().ok());
                Some(commit.ok_or_else(nothing)?)
            }
            _ => return Err(nothing()),
        };
        stream.set_read_timeout(None).map_err(lost)?;
        tracing::info!(%asker, "co daemon: a run is handed to the other machine");
        // In a session of its own it outlives this daemon, and the run with it.
        let mut call = Command::new(&self.program);
        call.args(["run", "call"]);
        if let Some(commit) = program {
            call.args(["--program", commit.as_str()]);
        }
        call.stdin(OwnedFd::from(stream))
            .stdout(Stdio::null())
            .new_session();
        call.start_alone()
            .and_then(|mut call| call.wait())
            .map_err(|error| Refusal::new(format!("{}: {error}", self.program.display())))
    }
}
