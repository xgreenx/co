//! Where the company's files live: the user's home and what it holds.

use std::{
    fs,
    io::{
        self,
        ErrorKind,
    },
    os::unix::fs::symlink,
    path::{
        Path,
        PathBuf,
    },
};

use nix::unistd::{
    Uid,
    User,
};

use crate::{
    IfThere as _,
    company::{
        CHECKOUT,
        CLAUDE_PROGRAM,
        WORK,
    },
    daemon::StoreId,
};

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
                ErrorKind::NotFound,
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
        self.0.join(&*WORK)
    }

    /// The co a member runs; it is not on a member's PATH.
    pub fn co(&self) -> PathBuf {
        self.0.join(&*CHECKOUT).join("bin").join("co")
    }

    /// The program co starts as Claude Code, [`CLAUDE_PROGRAM`]: a path stands under this home, a name on the PATH.
    pub fn claude(&self) -> PathBuf {
        match CLAUDE_PROGRAM.contains('/') {
            true => self.0.join(&*CLAUDE_PROGRAM),
            false => PathBuf::from(&*CLAUDE_PROGRAM),
        }
    }

    /// The folder `name` of what can be made again.
    pub fn cache(&self, name: &str) -> PathBuf {
        self.0.join(".cache").join(name)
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

    /// Where Claude Code keeps what the hooks of each conversation leave for its commands, in a folder per conversation.
    pub fn claude_session_env(&self) -> PathBuf {
        self.0.join(".claude").join("session-env")
    }

    /// The skills every Claude session of the account can load, one folder each.
    pub fn claude_skills(&self) -> PathBuf {
        self.0.join(".claude").join("skills")
    }

    /// The harness members' launchers, one folder each, named by the member: its lock and record.
    pub fn launchers(&self) -> PathBuf {
        self.cache("co-harness")
    }

    /// The copies of the repositories that the company's application in Slack answers from.
    pub fn slack_sources(&self) -> PathBuf {
        self.0.join(".local").join("share").join("co").join("slack")
    }

    /// The co daemon's socket for the store `id`, on which launchd listens and hands the daemon each connection.
    pub fn daemon_socket(&self, id: &StoreId) -> PathBuf {
        self.cache("co").join(id.as_str()).join("co.sock")
    }

    /// The socket of the owner's page for the store `id`, beside the daemon's.
    pub fn page_socket(&self, id: &StoreId) -> PathBuf {
        self.daemon_socket(id).with_file_name("page.sock")
    }

    /// The socket of the owner's page for whoever comes over the internet.
    pub fn page_internet_socket(&self, id: &StoreId) -> PathBuf {
        self.page_socket(id).with_file_name("page-internet.sock")
    }

    /// The folder of what co keeps between runs.
    pub fn state(&self) -> PathBuf {
        self.0.join(".local").join("state").join("co")
    }

    /// The socket for the company's application in Slack, beside the daemon's.
    pub fn slack_socket(&self, id: &StoreId) -> PathBuf {
        self.daemon_socket(id).with_file_name("slack.sock")
    }

    /// The co daemon's own folder for the store `id`: its message log and what it keeps between runs.
    pub fn state_dir(&self, id: &StoreId) -> PathBuf {
        self.state().join(id.as_str())
    }

    /// The folder of what members' commands keep for the store `id`, beside the daemon's own. It is theirs alone:
    /// what the daemon or another session rests on lies in the daemon's.
    pub fn members_dir(&self, id: &StoreId) -> PathBuf {
        self.state().join("members").join(id.as_str())
    }

    /// The folder of what a command that merges writes for the store `id`: the acts' locks, which it shares with the daemon,
    /// and its own copies in which a revert is tried. It holds no record, so a lock may keep the daemon's folder from
    /// such a command and leave it this one.
    pub fn acts_dir(&self, id: &StoreId) -> PathBuf {
        self.state().join("acts").join(id.as_str())
    }

    /// The folder of the acts' locks in [`Home::acts_dir`]. One that a `co` before this laid in the daemon's folder moves
    /// here with the locks held in it, and a link stands in its place: so both versions take the same locks.
    pub fn act_locks(&self, id: &StoreId) -> io::Result<PathBuf> {
        let locks = self.acts_dir(id).join("locks");
        let before = self.state_dir(id).join("acts");
        fs::create_dir_all(self.acts_dir(id))?;
        let older = fs::symlink_metadata(&before).if_there()?;
        if older.is_some_and(|older| older.is_dir()) && !locks.try_exists()? {
            match fs::rename(&before, &locks).if_there() {
                Ok(_) => {}
                // Another process moved it meanwhile.
                Err(_) if locks.try_exists()? => {}
                Err(why) => return Err(why),
            }
        }
        fs::create_dir_all(&locks)?;
        // Something may stand there, no daemon have run yet, or a lock keep its folder from this command: the daemon lays the
        // link then.
        let left = [
            ErrorKind::AlreadyExists,
            ErrorKind::NotFound,
            ErrorKind::PermissionDenied,
        ];
        if let Err(why) = symlink(&locks, &before)
            && !left.contains(&why.kind())
        {
            return Err(why);
        }
        Ok(locks)
    }

    /// The folder of the owner's words for the store `id`, with the files that came with them.
    pub fn words_dir(&self, id: &StoreId) -> PathBuf {
        self.state_dir(id).join("words")
    }

    /// The folder of the company's application in Slack, which it alone reads: its tokens, its key, and the record of
    /// what it was asked.
    pub fn slack_dir(&self) -> PathBuf {
        self.0.join(".config").join("co").join("slack")
    }
}
