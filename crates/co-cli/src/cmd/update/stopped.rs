//! The way back: the step that stopped an update, what the managers are told of it, and their daemon's answer.

use std::{
    fmt,
    io::{
        self,
        Write,
    },
    os::unix::net::UnixStream,
    path::{
        Path,
        PathBuf,
    },
    time::Duration,
};

use co_core::{
    IfThere as _,
    Refusal,
    Sha,
    daemon::{
        Caller,
        NoSocket,
        Route,
        Socket,
        StoreId,
        StoreKind,
        ask,
    },
};
use co_messages::server::Peer as _;
use co_sys::Process;
use co_watch::ends::Builds;
use co_web::{
    PageSocket,
    Served,
};
use serde::{
    Deserialize,
    Serialize,
};

use super::{
    ANSWER,
    CURRENT,
    Job,
    Tree,
    Update,
    pin::PIN,
    web::{
        Page,
        WEB,
    },
};

/// The step of an update that stopped it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Step {
    /// The main checkout is on a branch other than `main`, or on none.
    OffMain,
    /// The sources, the pin or the settings have uncommitted changes in the main checkout.
    Uncommitted,
    /// The pin names no commit, or one GitHub did not say is on its repository's main with its checks passed.
    Unproven,
    /// The release the pin names gave no program: it is of another commit or platform, or its file did not come.
    Fetch,
    /// The program GitHub built has another checksum than the pin holds, fetched twice.
    Checksum,
    /// GitHub did not prove by a signed record what built the program: it has none, one of something else, or gave no
    /// answer.
    Record,
    /// The disk has under the free space a build needs.
    Disk,
    /// cargo built no `co`.
    Build,
    /// The built binary does not answer `commands`, or the `--help` of a command it lists.
    Serve,
    /// A file the services read at their start, or the acts' folder, does not read with the binary they would run.
    Settings,
    /// The page that the settings name is not proven, did not come, or does not read with the binary that would serve it.
    Page,
    /// The page's server did not answer with the page laid beside it, so the one before stands again.
    PutBack,
    /// The page's server did not answer with the page laid beside it, and the binary does not read the one before.
    Unanswered,
    /// A launchd job did not restart onto the new binary.
    Restart(Job),
    /// Anything else: a git read, a file of `bin`, the disk's free space unread.
    Other,
}

/// What stopped an update, the `update.failed` ask. It holds no words, so no caller writes the managers' message.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Failed {
    /// The tree it tried; none when the main checkout's could not be read.
    pub tree: Option<Tree>,
    /// The step that stopped it.
    pub step: Step,
}

impl fmt::Display for Failed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let tree = match &self.tree {
            Some(tree) => format!("co at {tree}"),
            None => "co".to_owned(),
        };
        match self.step {
            Step::OffMain => write!(
                f,
                "co update: the main checkout is not on main, so {tree} was not built"
            ),
            Step::Uncommitted => write!(
                f,
                "co update: the sources, pin or settings of co have uncommitted changes in the main checkout, so no \
                 binary names them"
            ),
            Step::Unproven => write!(
                f,
                "co update: {PIN} pins no commit that GitHub says is on main with its checks passed, so {tree} was \
                 not built"
            ),
            Step::Fetch => write!(
                f,
                "co update: the program that {PIN} names for {tree} was not fetched, and nothing is built in its place; \
                 the next update tries again. {PIN} without its release has it built here"
            ),
            Step::Record => write!(
                f,
                "co update: GitHub did not prove what built the program fetched for {tree}, so it was not installed and \
                 never ran: it has no signed record of it, one of something else, or gave no answer, as the log says; \
                 the next update tries again"
            ),
            Step::Checksum => write!(
                f,
                "co update: the program fetched for {tree} is not the one whose checksum {PIN} holds, so it was not \
                 installed"
            ),
            Step::Disk => write!(
                f,
                "co update: the disk has under the free space a build of {tree} needs"
            ),
            Step::Build => write!(f, "co update: the build of {tree} failed"),
            Step::Serve => write!(
                f,
                "co update: the binary built from {tree} does not serve every command it lists"
            ),
            Step::Settings => write!(
                f,
                "co update: a file of build/ does not read with {tree}, so no service was restarted; those running \
                 keep the settings they started with"
            ),
            Step::Page => write!(
                f,
                "co update: the page that {WEB} names was not laid beside {tree}"
            ),
            Step::PutBack => {
                return write!(
                    f,
                    "co update: the page that {WEB} names did not answer, so the page before it stands again until \
                     {WEB} names another commit"
                );
            }
            Step::Unanswered => {
                return write!(
                    f,
                    "co update: the page that {WEB} names did not answer, and {tree} does not read the page before it: \
                     the owner may have no page until {WEB} names one that answers"
                );
            }
            Step::Restart(job) => {
                return write!(
                    f,
                    "co update: {job} did not restart, so it serves the binary it started on; the next update tries \
                     again"
                );
            }
            Step::Other => write!(f, "co update: an update of {tree} failed"),
        }?;
        write!(f, "; {CURRENT} still serves")
    }
}

/// Where an update tells the managers what stopped it.
pub trait Tell {
    /// Tells them of `failed`.
    fn tell(&self, failed: &Failed) -> Result<Told, Refusal>;

    /// Has the daemon that runs take the settings that stand, as one set.
    fn take(&self) -> Result<Took, Refusal>;

    /// The daemon that runs now; none where none does.
    fn serving(&self) -> Result<Option<Serving>, Refusal>;
}

/// The process that answers at the daemon's socket.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Serving {
    /// Its pid.
    pub pid: i32,
    /// The file it runs; none where the system doesn't tell.
    pub program: Option<PathBuf>,
}

impl Serving {
    /// The one that listens at `socket`, as the kernel tells it: a daemon of any version is known so.
    pub fn at(socket: &Path) -> io::Result<Option<Serving>> {
        let connected = UnixStream::connect(socket);
        if let Err(error) = &connected
            && error.kind() == io::ErrorKind::ConnectionRefused
        {
            return Ok(None);
        }
        let Some(stream) = connected.if_there()? else {
            return Ok(None);
        };
        let Caller { pid, pid_version } = Caller::peer(&stream)?;
        let process = Process(pid);
        let program = process.file();
        // Looked at after the program: a pid that another process took since the connect holds another version.
        let same = process.version() == Some(pid_version);
        Ok(same.then_some(Serving { pid, program }))
    }

    /// Whether it runs `binary`, which may be named through a link.
    fn runs(&self, binary: &Path) -> bool {
        let binary = binary.canonicalize();
        binary.is_ok_and(|binary| self.program.as_deref() == Some(&binary))
    }
}

impl Update<'_> {
    /// Says so where the daemon that serves runs another program than `binary`: launchd restarts its own job alone, so
    /// one started in another way goes on with what it was started on.
    pub(crate) fn left(&self, binary: &Path, out: &mut dyn Write, err: &mut dyn Write) {
        let serving = match self.tell.serving() {
            Ok(serving) => serving,
            Err(e) => {
                writeln!(err, "co update: which daemon serves is not known: {e}").ok();
                return;
            }
        };
        let Some(old) = serving.filter(|serving| !serving.runs(binary)) else {
            return;
        };
        let program = old.program.as_ref().map_or_else(
            || "a program that the system doesn't name".to_owned(),
            |program| program.display().to_string(),
        );
        let bin = binary.parent().unwrap_or(binary);
        writeln!(
            out,
            "co update: the daemon still serves by {program}, as launchd did not start it: end it with `kill {}`, then \
             start `{} daemon` in its place",
            old.pid,
            bin.join(CURRENT).display()
        )
        .ok();
    }
}

/// The daemon of the main checkout's store, which tells them through [`FailedRoute`], and the page's server beside it.
pub(crate) struct CompanyDaemon {
    /// The store's folder.
    pub(crate) tasks: PathBuf,
}

/// The page's server beside it.
impl CompanyDaemon {
    /// Its builds of indexes; none where the store or the home is not there, and so no daemon of it.
    pub(crate) fn indexing(&self) -> Option<Builds> {
        let state = || -> Result<PathBuf, Refusal> {
            let home = StoreKind::Company.home().map_err(NoSocket::NoHome)?;
            Ok(home.state_dir(&StoreId::of(&self.tasks)?))
        };
        let state = state().inspect_err(|error| {
            tracing::debug!(%error, "no daemon serves this checkout, so its restart waits for no build");
        });
        state.ok().map(|state| Builds::of(&state))
    }
}

impl Page for CompanyDaemon {
    fn serves(&self, commit: &Sha, within: Duration) -> Result<Served, Refusal> {
        let home = StoreKind::Company.home().map_err(NoSocket::NoHome)?;
        let socket = PageSocket(home.page_socket(&StoreId::of(&self.tasks)?));
        let said = socket.serves(commit, within);
        said.map_err(|e| Refusal::new(format!("{}: {e}", socket.0.display())))
    }
}

impl Tell for CompanyDaemon {
    fn tell(&self, failed: &Failed) -> Result<Told, Refusal> {
        let id = StoreId::of(&self.tasks)?;
        let socket = Socket::of(&id, StoreKind::Company)?;
        Ok(ask::<FailedRoute>(&socket, failed, ANSWER)?)
    }

    fn take(&self) -> Result<Took, Refusal> {
        let id = StoreId::of(&self.tasks)?;
        let socket = Socket::of(&id, StoreKind::Company)?;
        Ok(ask::<TakeSettingsRoute>(&socket, &(), ANSWER)?)
    }

    fn serving(&self) -> Result<Option<Serving>, Refusal> {
        let id = StoreId::of(&self.tasks)?;
        let socket = Socket::of(&id, StoreKind::Company)?;
        let path = socket.path();
        Serving::at(path).map_err(|e| Refusal::new(format!("{}: {e}", path.display())))
    }
}

/// What stopped an update, and the line it writes for it.
pub(crate) struct Stop {
    /// What the managers are told.
    pub(crate) failed: Failed,
    /// The line, after `co update: `.
    pub(crate) reason: String,
}

impl Stop {
    /// `step` stopped the update of `tree` for `reason`.
    pub(crate) fn new(
        tree: Option<&Tree>,
        step: Step,
        reason: impl Into<String>,
    ) -> Stop {
        Stop {
            failed: Failed {
                tree: tree.cloned(),
                step,
            },
            reason: reason.into(),
        }
    }

    /// The update of `tree` stopped where the file at `path` was not read or written.
    pub(crate) fn file<'a>(
        tree: Option<&'a Tree>,
        path: &'a Path,
    ) -> impl Fn(io::Error) -> Stop + Copy + 'a {
        move |e| Stop::new(tree, Step::Other, format!("{}: {e}", path.display()))
    }
}

impl Update<'_> {
    /// Tells the managers of `failed`; when that fails, says so on `err`, and the log keeps the failure alone.
    pub(crate) fn told(&self, failed: &Failed, err: &mut dyn Write) {
        if let Err(e) = self.tell.tell(failed) {
            writeln!(err, "co update: the managers were not told ({e})").ok();
        }
    }
}

impl Update<'_> {
    /// Has the daemon take the settings that stand as it runs: whether it did. One that does not answer, or whose program
    /// knows no such ask, starts anew instead. Settings that it refuses stop the update: a start would end at them too.
    pub(crate) fn taken(
        &self,
        tree: &Tree,
        out: &mut dyn Write,
        err: &mut dyn Write,
    ) -> Result<bool, Stop> {
        match self.tell.take() {
            Ok(Took::These(files)) => {
                writeln!(
                    out,
                    "co update: the daemon goes by the new {} as it runs",
                    files.join(", ")
                )
                .ok();
                Ok(true)
            }
            Ok(Took::Nothing) => Ok(true),
            Ok(Took::NeedsStart) => Ok(false),
            Ok(Took::Refused(why)) => Err(Stop::new(
                Some(tree),
                Step::Settings,
                format!("the daemon goes on by the settings it has: {why}"),
            )),
            Err(e) => {
                writeln!(
                    err,
                    "co update: the daemon starts anew, since it took no settings as it runs ({e})"
                )
                .ok();
                Ok(false)
            }
        }
    }
}

/// `settings.take`: has the daemon go by the settings that stand.
pub struct TakeSettingsRoute;

impl Route for TakeSettingsRoute {
    const NAME: &'static str = "settings.take";
    type Ask = ();
    type Answer = Took;
}

/// What `settings.take` did.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Took {
    /// The daemon goes by these files as they stand now, and by the others as before.
    These(Vec<String>),
    /// It went by them already.
    Nothing,
    /// One of the changes counts only from a start on.
    NeedsStart,
    /// One does not read, or they do not go together: it goes by none of them, for this reason.
    Refused(String),
}

/// `update.failed`: what stopped an update, from which the daemon words its message to the managers.
pub struct FailedRoute;

impl Route for FailedRoute {
    const NAME: &'static str = "update.failed";
    type Ask = Failed;
    type Answer = Told;
}

/// What `update.failed` did.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Told {
    /// The managers were told now.
    Now,
    /// They were told of this failure last, so nothing was sent.
    Before,
}
