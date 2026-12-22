//! The file Claude Code sources before each Bash command of a session.

use co_core::Env;
use std::ffi::OsStr;
use std::fs::{self, OpenOptions};
use std::io::{self, Write as _};
use std::path::PathBuf;

/// The file Claude Code sources before each Bash command of the session, which a SessionStart hook appends to. Each
/// hook has its own, and Claude Code sources them all.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnvFile(pub PathBuf);

impl EnvFile {
    /// The variable that names the file to a SessionStart hook.
    pub const VAR: &'static str = "CLAUDE_ENV_FILE";

    /// Has zsh hand a command a pattern that matches no file as it was typed, as bash does. By default zsh fails
    /// there, and in a builtin, a loop or a function that ends the whole Bash call.
    pub const NONOMATCH: &'static [u8] = b"setopt nonomatch\n";

    /// The file `env` names; none outside a SessionStart hook.
    pub fn of(env: &Env) -> Option<EnvFile> {
        env.0
            .get(OsStr::new(EnvFile::VAR))
            .filter(|file| !file.is_empty())
            .map(|file| EnvFile(PathBuf::from(file)))
    }

    /// Appends `line`, making the file if missing; a line the file holds already is left out, as the hooks run again at
    /// each resume and compaction of the session.
    pub fn append(&self, line: &[u8]) -> io::Result<()> {
        let held = match fs::read(&self.0) {
            Ok(held) => held,
            Err(error) if error.kind() == io::ErrorKind::NotFound => Vec::new(),
            Err(error) => return Err(error),
        };
        if held.split_inclusive(|byte| *byte == b'\n').any(|one| one == line) {
            return Ok(());
        }
        OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.0)?
            .write_all(line)
    }
}
