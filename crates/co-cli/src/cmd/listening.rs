//! The Unix socket a server of the store takes its calls on.

use std::fs::{self, DirBuilder};
use std::io;
use std::os::unix::fs::{DirBuilderExt as _, PermissionsExt as _};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::process;

use co_core::Refusal;

/// What everybody but this user may do in a folder, among its mode's bits.
const OTHERS: u32 = 0o077;

/// The socket of one server.
pub struct Listening {
    /// The server, as its refusals name it: `co daemon`.
    pub command: &'static str,
    /// What a second one is told: `another daemon`.
    pub another: &'static str,
    /// Where the socket lies.
    pub socket: PathBuf,
}

impl Listening {
    /// The socket, bound in a folder only this user reads under a name of this process's, then renamed over the
    /// socket's name: a client the folder's change wakes finds it listening, never bound and not yet listening. A file
    /// a stopped server left is replaced; one a live server answers on refuses this one.
    pub fn bind(&self) -> Result<UnixListener, Refusal> {
        let socket = &self.socket;
        if let Some(folder) = socket.parent() {
            DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(folder)
                .map_err(|e| self.refused(&e))?;
        }
        if UnixStream::connect(socket).is_ok() {
            return Err(Refusal::new(format!(
                "{}: {} answers on {}",
                self.command,
                self.another,
                socket.display()
            )));
        }
        // The number alone is no longer than the socket's own name, so where the socket's path fits an address, this fits.
        let staged = socket.with_file_name(process::id().to_string());
        match fs::remove_file(&staged) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(self.refused(&e)),
            _ => {}
        }
        let listener = UnixListener::bind(&staged).map_err(|e| self.refused(&e))?;
        if let Err(e) = fs::rename(&staged, socket) {
            if let Err(left) = fs::remove_file(&staged) {
                tracing::warn!(path = %staged.display(), error = %left, "{}: the staged socket stays", self.command);
            }
            return Err(self.refused(&e));
        }
        Ok(listener)
    }

    /// The same, refused where anybody but this user can enter the socket's folder. Making a folder leaves the mode of
    /// one that stands as it is.
    pub fn bind_private(&self) -> Result<UnixListener, Refusal> {
        if let Some(folder) = self.socket.parent() {
            let mode = match fs::metadata(folder) {
                Ok(folder) => folder.permissions().mode(),
                Err(e) if e.kind() == io::ErrorKind::NotFound => 0,
                Err(e) => return Err(self.refused(&e)),
            };
            if mode & OTHERS != 0 {
                return Err(Refusal::new(format!(
                    "{}: others can enter {}: `chmod 700` it",
                    self.command,
                    folder.display()
                )));
            }
        }
        self.bind()
    }

    /// Why the socket does not listen.
    fn refused(&self, e: &io::Error) -> Refusal {
        Refusal::new(format!("{}: {}: {e}", self.command, self.socket.display()))
    }
}
