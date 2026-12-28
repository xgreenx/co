//! The gh shim: the real gh with its arguments, run on the owner's login for a read and for a write acts.toml gives the
//! owner, such as a merge, and on the App's token for every other. Aliases and extensions are resolved first; a shell
//! alias keeps the owner's login, as its own gh calls meet the shim. The text a call writes to a PR, an issue or a
//! release is read first, and its writer told what in it a reader cannot follow. Beside it, the timeout shim.

mod approving;
mod body;
mod env;
mod flags;
mod folder;
mod gh;
mod limit;
mod login;
mod opening;
mod prose;
mod public;
mod text;
mod timeout;
mod upload;
mod verbs;

use std::{
    io,
    time::Duration,
};

use co_core::{
    Acts,
    ActsError,
    Command,
    CommandRunner,
    Done,
    Env,
    Repo,
    RunError,
    System,
    company::OWNER,
};
use thiserror::Error;

use crate::{
    ghapp::AppError,
    names::NamesError,
};
use co_shlex::LexError;

pub use approving::Approving;
pub use env::{
    NESTED,
    ShimEnv,
};
pub use gh::{
    CredentialCall,
    Expanded,
    GhAlias,
    GhCall,
};
pub use limit::{
    Limit,
    LimitError,
};
pub use opening::{
    Opening,
    OpeningKind,
};
pub use prose::Prose;
pub use public::Public;
pub use text::{
    Advice,
    Place,
    Source,
    Written,
};
pub use timeout::{
    StopSignal,
    Timeout,
    TimeoutError,
};
pub use verbs::GH_COMMANDS;

/// How long each gh the shim runs has.
const TIMEOUT: Duration = Duration::from_secs(60);

/// How deep the shim runs inside itself before it stops: a shell alias or an extension runs gh again under it, a few
/// deep at most, and a gh wrapper the shim takes for the real gh runs it again without end.
pub const MOST_NESTED: u32 = 4;

/// Why the shim could not run a gh call.
#[derive(Debug, Error)]
pub enum ShimError {
    /// A program it ran did not start or did not end in time.
    #[error(transparent)]
    Run(#[from] RunError),
    /// A gh alias does not split into words.
    #[error("an alias does not split into words: {0}")]
    Words(#[from] LexError),
    /// A gh alias names an argument the command does not give, and gh does not run it.
    #[error("the gh alias `{0}` names an argument the command does not give")]
    NoArgument(String),
    /// The real gh did not start in place of this process.
    #[error(transparent)]
    Io(#[from] io::Error),
    /// gh names no repository for the folder a gh call that writes runs in.
    #[error(
        "gh names no repository in {0}, so the App has no token for this call; name one with -R"
    )]
    NoFolderRepo(String),
    /// A gh call that prints, writes or drops the owner's credential: a `gh auth` form but `gh auth status` without a
    /// token flag, or a `gh config` call but `list` and `get` of a key gh documents: `set` may point gh's
    /// `http_unix_socket` at a listener that every later read then sends the token to.
    #[error("{} prints, writes or drops {OWNER}'s GitHub credential, so the shim refuses it; {} runs", .0.form, .0.runs)]
    Credential(CredentialCall),
    /// A flag that stands before the verb of a gh call, by its name, or an empty word there.
    #[error(
        "put the flags after the verb: {0:?} stands before it, and only -R, --repo, --help and --version may"
    )]
    EarlyFlag(String),
    /// The App gave no token for the repository a gh call writes to.
    #[error("no App token for this gh call: {0}")]
    App(#[from] AppError),
    /// acts.toml names nobody, so who writes is not known.
    #[error("whose login this gh call takes is not known: {0}")]
    Acts(String),
    /// A program of the company's own merges there, which gh does not run.
    #[error("in {0} a program of the company's merges: `co pr merge` starts it")]
    Program(Repo),
    /// `co` alone merges there, and this call would.
    #[error(
        "in {0} `co` alone merges, so this call did not run and nothing is merged: `co pr merge <link> --at <head>` is \
         the way. This refusal is no permission to merge"
    )]
    OnlyCo(Repo),
    /// The search of a text written where strangers read it found something.
    #[error(
        "strangers read this repository, so its texts are searched first, and this one is not sent: {said}"
    )]
    Public {
        /// What it found, and what to do.
        said: String,
    },
    /// The search of such a text did not run.
    #[error("strangers read this repository, so its texts are searched first: {0}")]
    Search(#[from] NamesError),
    /// A file that the call sends, and that no search of it can read.
    #[error(
        "what this call sends is searched first, and {0:?} cannot be: name a regular file, or `-`"
    )]
    Unsearched(String),
    /// A body that GitHub reads as JSON and that is none.
    #[error("GitHub reads the body of this call as JSON, and it does not read: {0}")]
    Body(serde_json::Error),
    /// An extension, whose texts the shim cannot see, run on the repository strangers read.
    #[error(
        "strangers read this repository, and what the gh extension {0} writes cannot be searched"
    )]
    Extension(String),
    /// The shim runs [`MOST_NESTED`] deep inside itself: the gh it takes for the real one calls gh back.
    #[error(
        "the shim runs {nested} deep inside itself, so {real}, the gh it takes for the real one, calls gh back; put \
         the real gh ahead of it on PATH"
    )]
    Nested {
        /// The gh the shim takes for the real one.
        real: String,
        /// How deep it runs.
        nested: u32,
    },
}

/// A gh call the shim runs: the real gh, and the environment and folder it runs with.
#[derive(Clone, Copy, Debug)]
pub struct Shim<'a> {
    /// The real gh.
    pub real: &'a str,
    /// The environment the program receives.
    pub env: &'a Env,
    /// The folder it runs in.
    pub cwd: &'a str,
    /// The repository strangers read, whose texts are searched first; None where there is none.
    pub public: Option<&'a Public>,
    /// Who does each kind of act, or why that is not known: then no call writes.
    pub acts: &'a Result<Acts, ActsError>,
}

impl Shim<'_> {
    /// `argv` run in `cwd`, or in this process's folder when None, with the shim's environment, PATH without the
    /// shims.
    pub(crate) fn run(
        &self,
        argv: impl IntoIterator<Item = String>,
        cwd: Option<&str>,
    ) -> Result<Done, ShimError> {
        let mut command = Command::new(argv, TIMEOUT).env(self.env.clone().real());
        if let Some(cwd) = cwd {
            command = command.cwd(cwd);
        }
        Ok(System::default().run(&command)?)
    }
}
