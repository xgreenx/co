//! The page's microphone: one process of the speech program for each recording, fed the sound as it arrives, and the one
//! line of text it prints at the end. Nothing of the sound or the text is written to a file or a log.

use std::env;
use std::fs::{self, DirBuilder};
use std::io::{self, Read};
use std::os::unix::fs::DirBuilderExt as _;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::{self, Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::{Mutex, MutexGuard};
use std::thread;
use std::time::Duration;

use co_core::Whole as _;
use co_core::attached::Sum;
use co_shown::Speech;
use co_watch::request::{Connection, RequestError};
use serde::Serialize;
use sha2::{Digest as _, Sha256};

/// The largest piece of sound one request carries.
pub(crate) const PIECE_MAX: usize = 64 * 1024;
/// The most sound of one recording: ten minutes at 16,000 samples a second, two bytes each.
const SOUND_MAX: usize = 16_000 * 2 * 600;
/// The most text the program may print.
const TEXT_MAX: u64 = 64 * 1024;
/// The most of its fault line that is kept for the server's log.
const FAULT_MAX: u64 = 1024;
/// How long the program may take to write the text once the sound has ended.
const WRITING: Duration = Duration::from_secs(300);
/// What runs the program in its sandbox.
const SANDBOX: &str = "/usr/bin/sandbox-exec";

/// The microphone of the page, with the one recording the owner makes at a time.
pub(crate) struct Microphone {
    speech: Speech,
    held: Mutex<Option<Recording>>,
    next: AtomicU64,
}

/// What a recording that has begun answers: the number its pieces name.
#[derive(Serialize)]
pub(crate) struct Listening {
    recording: u64,
}

/// What the program wrote down; empty where it heard no speech.
#[derive(Serialize)]
pub(crate) struct Spoken {
    text: String,
}

/// Why a recording gave no text, or took no more sound.
#[derive(Debug, thiserror::Error)]
pub(crate) enum Unheard {
    /// No recording has this number: it ended, was stopped, or another took its place.
    #[error("no recording has this number")]
    Gone,
    /// A piece is empty, larger than a piece may be, or holds half a sample.
    #[error("a piece of sound is empty, too large or holds half a sample")]
    Piece,
    /// The recording holds as much sound as one may.
    #[error("the recording is longer than ten minutes")]
    Long,
    /// The program's file is not the one the settings name by its sum.
    #[error("the speech program at {0} is not the one whose sum the settings name")]
    Changed(PathBuf),
    /// The program could not be started, fed or read.
    #[error("the speech program: {0}")]
    Io(#[from] io::Error),
    /// The program ended with a fault, or wrote no text in time.
    #[error("the speech program wrote no text")]
    Failed,
    /// The piece did not arrive whole.
    #[error("a piece of sound: {0}")]
    Request(#[from] RequestError),
}

/// One process of the speech program, and the folder it may use as its temporary one, emptied when it ends.
struct Recording {
    id: u64,
    child: Child,
    sound: Option<ChildStdin>,
    heard: usize,
    text: Receiver<io::Result<Vec<u8>>>,
    fault: Receiver<Vec<u8>>,
    folder: PathBuf,
}

impl Microphone {
    /// The microphone that hands each recording to the program `speech` names.
    pub(crate) fn new(speech: Speech) -> Microphone {
        Microphone {
            speech,
            held: Mutex::new(None),
            next: AtomicU64::new(1),
        }
    }

    /// Starts the program for a new recording, so that its model loads while the owner talks. A recording still held
    /// ends unheard: one owner speaks into one field at a time.
    pub(crate) fn listen(&self) -> Result<Listening, Unheard> {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let recording = Recording::start(&self.speech, id)?;
        let earlier = self.held().replace(recording);
        drop(earlier);
        Ok(Listening { recording: id })
    }

    /// Hands the program the piece of `length` bytes that arrives on `connection`, `rest` first.
    pub(crate) fn hear(
        &self,
        id: u64,
        connection: &mut Connection<UnixStream>,
        rest: &[u8],
        length: usize,
    ) -> Result<(), Unheard> {
        if length == 0 || length > PIECE_MAX || length % 2 == 1 {
            return Err(Unheard::Piece);
        }
        let mut held = self.held();
        let recording = held
            .as_mut()
            .filter(|recording| recording.id == id)
            .ok_or(Unheard::Gone)?;
        if recording.heard + length > SOUND_MAX {
            return Err(Unheard::Long);
        }
        let sound = recording.sound.as_mut().ok_or(Unheard::Gone)?;
        connection.body_into(rest, length, sound)?;
        recording.heard += length;
        Ok(())
    }

    /// Ends the sound of the recording and answers what the program wrote down.
    pub(crate) fn end(&self, id: u64) -> Result<Spoken, Unheard> {
        let recording = self.take(id)?;
        recording.written()
    }

    /// Ends the recording unheard.
    pub(crate) fn stop(&self, id: u64) -> Result<(), Unheard> {
        drop(self.take(id)?);
        Ok(())
    }

    fn take(&self, id: u64) -> Result<Recording, Unheard> {
        let mut held = self.held();
        match held.as_ref() {
            Some(recording) if recording.id == id => held.take().ok_or(Unheard::Gone),
            _ => Err(Unheard::Gone),
        }
    }

    fn held(&self) -> MutexGuard<'_, Option<Recording>> {
        self.held.lock().whole()
    }
}

impl Recording {
    /// The program of `speech` in its sandbox, its sound to come on its standard input. Its environment holds nothing
    /// but its own temporary folder.
    fn start(speech: &Speech, id: u64) -> Result<Recording, Unheard> {
        let program = fs::read(&speech.program)?;
        if Sum::from(<[u8; 32]>::from(Sha256::digest(&program))) != speech.sum {
            return Err(Unheard::Changed(speech.program.clone()));
        }
        let folder = env::temp_dir().join(format!("co-speech-{}-{id}", process::id()));
        DirBuilder::new().mode(0o700).create(&folder)?;
        let started = Command::new(SANDBOX)
            .arg("-f")
            .arg(&speech.sandbox)
            .arg("-D")
            .arg(format!(
                "PROGRAM={}",
                speech.program.parent().unwrap_or(&speech.program).display()
            ))
            .arg("-D")
            .arg(format!("SELF={}", speech.program.display()))
            .arg("-D")
            .arg(format!("MODEL={}", speech.model.display()))
            .arg(&speech.program)
            .arg(&speech.model)
            .env_clear()
            .env("TMPDIR", &folder)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn();
        let mut child = match started {
            Ok(child) => child,
            Err(error) => {
                drop(fs::remove_dir_all(&folder));
                return Err(error.into());
            }
        };
        let (out, err) = (child.stdout.take(), child.stderr.take());
        let (told, text) = mpsc::channel();
        if let Some(out) = out {
            thread::spawn(move || {
                let mut text = Vec::new();
                let read = out.take(TEXT_MAX + 1).read_to_end(&mut text).map(|_| text);
                drop(told.send(read));
            });
        }
        let (faulted, fault) = mpsc::channel();
        if let Some(err) = err {
            thread::spawn(move || {
                let mut line = Vec::new();
                let mut err = err;
                drop(err.by_ref().take(FAULT_MAX).read_to_end(&mut line));
                // The rest is read and left, so the program never waits on a full pipe.
                drop(io::copy(&mut err, &mut io::sink()));
                drop(faulted.send(line));
            });
        }
        Ok(Recording {
            id,
            sound: child.stdin.take(),
            child,
            heard: 0,
            text,
            fault,
            folder,
        })
    }

    /// Closes the sound, then waits for the program's line.
    fn written(mut self) -> Result<Spoken, Unheard> {
        drop(self.sound.take());
        let text = match self.text.recv_timeout(WRITING) {
            Ok(read) => read?,
            Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => return Err(Unheard::Failed),
        };
        let status = self.child.wait()?;
        if !status.success() || text.len() as u64 > TEXT_MAX {
            let line = self.fault.recv_timeout(Duration::from_secs(1)).unwrap_or_default();
            tracing::warn!(%status, fault = %String::from_utf8_lossy(&line).trim_end(), "co web: the speech program wrote no text");
            return Err(Unheard::Failed);
        }
        let text = String::from_utf8_lossy(&text).trim_end_matches(['\r', '\n']).to_owned();
        Ok(Spoken { text })
    }
}

impl Drop for Recording {
    /// Ends the program by its own handle, and empties its folder.
    fn drop(&mut self) {
        drop(self.child.kill());
        drop(self.child.wait());
        if let Err(error) = fs::remove_dir_all(&self.folder) {
            tracing::warn!(folder = %self.folder.display(), %error, "co web: the speech program's folder stays");
        }
    }
}
