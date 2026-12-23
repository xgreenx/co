//! Where the company's files live: the user's home and what it holds.

use std::io;
use std::path::{Path, PathBuf};

use nix::unistd::{Uid, User};

use crate::company::{CHECKOUT, CLAUDE_PROGRAM, WORK};
use crate::daemon::StoreId;

/// A user's home folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Home(PathBuf);

impl Home {
    /// The home `$HOME` names, else the user database's: where a session's own files go.
    pub fn of_env() -> io::Result<Home> {
        match std::env::var_os("HOME") {
            Some(home) if !home.is_empty() => Ok(Home(PathBuf::from(home))),
            _ => Home::of_user(),
        }
    }

    /// The home the user database records: a command can set `$HOME` for itself, not this.
    pub fn of_user() -> io::Result<Home> {
        match User::from_uid(Uid::current()).map_err(io::Error::from)? {
            Some(user) => Ok(Home(user.dir)),
            None => Err(io::Error::new(
                io::ErrorKind::NotFound,
                "the user database has no entry for this user",
            )),
        }
    }

    /// A home at `path`.
    pub fn at(path: impl Into<PathBuf>) -> Home {
        Home(path.into())
    }

    /// The folder itself.
    pub fn path(&self) -> &Path {
        &self.0
    }

    /// The folder of the members' clones and the company's scratch.
    pub fn work(&self) -> PathBuf {
        self.0.join(WORK.text())
    }

    /// The co a member runs; it is not on a member's PATH.
    pub fn co(&self) -> PathBuf {
        self.0.join(CHECKOUT.text()).join("bin").join("co")
    }

    /// The program co starts as Claude Code, [`CLAUDE_PROGRAM`]: a path stands under this home, a name on the PATH.
    pub fn claude(&self) -> PathBuf {
        match CLAUDE_PROGRAM.text().contains('/') {
            true => self.0.join(CLAUDE_PROGRAM.text()),
            false => PathBuf::from(CLAUDE_PROGRAM.text()),
        }
    }

    /// Where each `co pr pass` writes its results, one folder per head.
    pub fn review_pass(&self) -> PathBuf {
        self.work().join("review-pass")
    }

    /// co-watch's own folder.
    pub fn watcher(&self) -> PathBuf {
        self.work().join("watcher")
    }

    /// Where Claude Code records each running claude, `<pid>.json`.
    pub fn claude_sessions(&self) -> PathBuf {
        self.0.join(".claude").join("sessions")
    }

    /// Where Claude Code keeps each conversation's transcript, in a folder per project.
    pub fn claude_projects(&self) -> PathBuf {
        self.0.join(".claude").join("projects")
    }

    /// The harness members' launchers, one folder each, named by the member: its lock and record.
    pub fn launchers(&self) -> PathBuf {
        self.0.join(".cache").join("co-harness")
    }

    /// The co daemon's socket for the store `id`, on which launchd listens and hands the daemon each connection.
    pub fn daemon_socket(&self, id: &StoreId) -> PathBuf {
        self.0.join(".cache").join("co").join(id.as_str()).join("co.sock")
    }

    /// The co daemon's own folder for the store `id`: its message log and what it keeps between runs.
    pub fn state_dir(&self, id: &StoreId) -> PathBuf {
        self.0.join(".local").join("state").join("co").join(id.as_str())
    }

    /// Where `co hook post` keeps, one file per Claude conversation, how the daemon's message log stood at its last
    /// ask.
    pub fn post_cursors(&self) -> PathBuf {
        self.0.join(".cache").join("co").join("post")
    }

    /// Where a standing member's conversations wait for the Rust rules, one empty file each, which its first tool call
    /// on a `.rs` file takes.
    pub fn rules_due(&self) -> PathBuf {
        self.0.join(".cache").join("co").join("rules")
    }

    /// Where the lines `co hook post` added to each conversation are marked: a folder per conversation.
    pub fn lines_told(&self) -> PathBuf {
        self.0.join(".cache").join("co").join("lines")
    }

    /// Where each note `co hook post` showed is written down, one JSON line each.
    pub fn notes_shown(&self) -> PathBuf {
        self.0.join(".local").join("state").join("co").join("notes-shown.jsonl")
    }

    /// The owner's Rust rules: the skill `co hook post` adds to a standing member's first tool call on a `.rs` file.
    pub fn rust_rules(&self) -> PathBuf {
        self.0
            .join(".claude")
            .join("skills")
            .join("rust-code-quality")
            .join("SKILL.md")
    }
}
