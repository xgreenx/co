//! The file Claude Code sources before each Bash command of a session, and the lines that the daemon writes into it.

use co_core::{
    Build,
    Env,
    Home,
    IfThere as _,
    daemon::{
        Route,
        Serves,
        Socket,
        Unanswered,
        ask,
    },
};
use co_sys::PlainFolder;
use serde::{
    Deserialize,
    Serialize,
};
use std::{
    ffi::OsStr,
    io::{
        self,
        Read as _,
    },
    path::{
        Component,
        Path,
        PathBuf,
    },
    time::Duration,
};

use crate::cmd::{
    hook::shelltoml::ShellToml,
    shims::{
        Checkout,
        Tools,
    },
};

/// How long a session's start waits for a restarting daemon, and then for its answer: together less than Claude Code
/// gives the hook.
const RESTARTS: Duration = Duration::from_secs(15);
const ANSWER: Duration = Duration::from_secs(5);

/// The file Claude Code sources before each Bash command of the session, which a SessionStart hook has filled. Each
/// hook has its own, and Claude Code sources them all.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnvFile(pub PathBuf);

impl EnvFile {
    /// The variable that names the file to a SessionStart hook.
    pub const VAR: &'static str = "CLAUDE_ENV_FILE";

    /// The file `env` names; none outside a SessionStart hook.
    pub fn of(env: &Env) -> Option<EnvFile> {
        env.0
            .get(OsStr::new(EnvFile::VAR))
            .filter(|file| !file.is_empty())
            .map(|file| EnvFile(PathBuf::from(file)))
    }

    /// Has the daemon at `socket` write `line` into the file.
    pub fn asks(self, socket: &Socket, line: StartLine) -> Result<(), Unanswered> {
        let daemon = socket.clone().restarting_within(RESTARTS);
        ask::<StartLineRoute>(&daemon, &StartAsk { file: self.0, line }, ANSWER)
    }
}

/// `session.line`: the daemon writes a line that it knows into the file of a session's start.
pub struct StartLineRoute;

impl Route for StartLineRoute {
    const NAME: &'static str = "session.line";
    type Ask = StartAsk;
    type Answer = ();
    // A line the file holds is not written again.
    const WRITES: bool = false;
}

/// Which line goes into which file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StartAsk {
    /// The file that Claude Code named to the hook.
    pub file: PathBuf,
    /// The line.
    pub line: StartLine,
}

/// The lines a session can start with. An ask names one and carries no text of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StartLine {
    /// The main checkout's programs come first on PATH.
    Path,
    /// zsh hands a command a pattern that matches no file as it was typed, as bash does. By default zsh fails there, and
    /// in a builtin, a loop or a function that ends the whole Bash call.
    Nonomatch,
}

/// Why the daemon wrote no line, or one whose links are missing.
#[derive(Debug, thiserror::Error)]
pub enum NoLine {
    /// The path is not one that Claude Code gives a hook.
    #[error("{} is no file of a session's start in {}", file.display(), sessions.display())]
    NoStart {
        /// The path asked for.
        file: PathBuf,
        /// The folder of the sessions' files.
        sessions: PathBuf,
    },
    /// The main checkout has no programs of its own.
    #[error("no folder {}", .0.display())]
    NoShims(PathBuf),
    /// The folder of links was not laid; the line is in the file all the same.
    #[error("the links of {}: {source}", folder.display())]
    Unlaid {
        /// The folder.
        folder: PathBuf,
        /// What the system said.
        source: io::Error,
    },
    /// The file does not open or takes no line.
    #[error("{}: {source}", file.display())]
    Unwritten {
        /// The file.
        file: PathBuf,
        /// What the system said.
        source: io::Error,
    },
}

/// Answers [`StartLineRoute`] to anybody: whoever asks, the file gets a line of [`StartLine`].
pub struct StartLines {
    /// The home whose Claude Code names the files.
    pub home: Home,
    /// The main checkout, whose programs come first on PATH.
    pub checkout: Checkout,
    /// The daemon's folder, in which the links that come after them are laid at each start.
    pub state: PathBuf,
    /// The settings, which name the folders of the linked programs.
    pub build: Build,
}

impl StartLines {
    /// The conversation's folder and the file's name in it, where `file` is `<conversation>/sessionstart-hook-<n>.sh` in
    /// the folder `sessions`, as Claude Code names a start's files.
    fn named<'f>(sessions: &Path, file: &'f Path) -> Option<(&'f Path, &'f OsStr)> {
        let below = file.strip_prefix(sessions).ok()?;
        let mut parts = below.components();
        let (Some(Component::Normal(conversation)), Some(Component::Normal(name)), None) =
            (parts.next(), parts.next(), parts.next())
        else {
            return None;
        };
        let number = name
            .to_str()?
            .strip_prefix("sessionstart-hook-")?
            .strip_suffix(".sh")?;
        // One spelling of each number, so a session has 256 such files at most.
        (number.parse::<u8>().ok()?.to_string() == number)
            .then_some((Path::new(conversation), name))
    }

    /// Adds `line` to the file `name` of `folder`, made where it is missing; a line it holds is left out, as the hooks
    /// run again at each resume and compaction of the session.
    fn add(folder: &PlainFolder, name: &OsStr, line: &[u8]) -> io::Result<()> {
        let mut held = Vec::new();
        if let Some(Some(mut file)) = folder.open_plain(name).if_there()? {
            file.read_to_end(&mut held)?;
        }
        if held
            .split_inclusive(|byte| *byte == b'\n')
            .any(|one| one == line)
        {
            return Ok(());
        }
        folder.append(name, line)
    }
}

impl Serves for StartLines {
    type Route = StartLineRoute;
    type Error = NoLine;

    fn serve(&self, StartAsk { file, line }: StartAsk) -> Result<(), NoLine> {
        let sessions = self.home.claude_session_env();
        let Some((conversation, name)) = StartLines::named(&sessions, &file) else {
            return Err(NoLine::NoStart { file, sessions });
        };
        // The guards of bin/shims and bin/builds come on PATH where the links fail too, and the failure is told after.
        let (line, laid) = match line {
            StartLine::Path if !self.checkout.shims().is_dir() => {
                return Err(NoLine::NoShims(self.checkout.shims()));
            }
            StartLine::Path => {
                let folders = ShellToml::folders(&self.build);
                let tools = Tools::of(&self.home, &self.state, &folders);
                let laid = tools.lay().map_err(|source| NoLine::Unlaid {
                    folder: tools.folder.clone(),
                    source,
                });
                (self.checkout.export(&tools), laid)
            }
            StartLine::Nonomatch => (b"setopt nonomatch\n".to_vec(), Ok(())),
        };
        PlainFolder::below(&sessions, conversation)
            .and_then(|folder| StartLines::add(&folder, name, &line))
            .map_err(|source| NoLine::Unwritten {
                file: file.clone(),
                source,
            })?;
        laid
    }
}
