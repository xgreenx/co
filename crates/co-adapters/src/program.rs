//! A vendor's program as a member starts it: under the lock that holds the member, each time and for whatever purpose.

use std::{
    error::Error,
    ffi::OsString,
    fmt,
    io,
    path::{
        Path,
        PathBuf,
    },
    process::Command,
    sync::Arc,
    time::Duration,
};

use co_core::{
    Command as Asked,
    Done,
    Env,
    Pid,
    RunError,
    SharedRecord,
    StartLead,
    System,
};
use co_sys::PlainFolder;

use crate::{
    AdapterError,
    Vendor,
    Written,
};

/// The most that is read of each output of a program that answers a question, in bytes.
const ANSWER: u64 = 1 << 20;

/// The CLI's home under its launcher's folder: its sign-in, its conversations and the files written for it.
pub const STATE: &str = "state";

/// What decides under which lock a member's program starts. It is asked at each start, so a lock that is laid anew holds from
/// the next one on.
pub trait Locks: Send + Sync {
    /// What a start of `program` begins with; an error where it may not start.
    fn lead(&self, program: &Path) -> Result<StartLead, Box<dyn Error + Send + Sync>>;
}

/// A vendor's CLI at its path, and what each start of it takes. It alone makes the words of a start.
#[derive(Clone)]
pub struct Program {
    executable: PathBuf,
    work: PathBuf,
    locks: Arc<dyn Locks>,
    record: Arc<SharedRecord>,
    /// What stands under the CLI's home before each start.
    laid: Vec<Written>,
}

impl fmt::Debug for Program {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Program({})", self.executable.display())
    }
}

/// One start of a [`Program`]: its words, the variables that it starts with besides this process's own, and its folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Start {
    argv: Vec<String>,
    vars: Vec<(OsString, OsString)>,
    work: PathBuf,
}

impl Start {
    /// The command that it is.
    pub fn command(&self) -> io::Result<Command> {
        let (program, args) = self
            .argv
            .split_first()
            .ok_or_else(|| io::Error::other("a start has no words"))?;
        let mut command = Command::new(program);
        command
            .args(args)
            .envs(self.vars.iter().map(|(name, value)| (name, value)))
            .current_dir(&self.work);
        Ok(command)
    }

    /// The question that it is, which ends past `within`. As a guest it leads a group of its own, which the next launcher can
    /// end whole.
    fn asks(self, within: Duration) -> Asked<'static> {
        let mut env = Env::current();
        env.0.extend(self.vars);
        Asked::new(self.argv, within)
            .env(env)
            .cwd(self.work)
            .guest(ANSWER)
    }

    /// Runs it to its end, and ends it past `within`. The record says nothing of it: only the launcher opens that, and a note
    /// by anybody else would write over what it holds.
    pub(crate) fn answers_unnoted(self, within: Duration) -> Result<Done, RunError> {
        System::default().run_noted(&self.asks(within), |_| {})
    }
}

impl Program {
    /// The CLI at `executable`, each start of it in the folder `work`, led by `locks` and noted in `record`.
    pub fn new(
        executable: PathBuf,
        work: PathBuf,
        locks: Arc<dyn Locks>,
        record: Arc<SharedRecord>,
    ) -> Program {
        Program {
            executable,
            work,
            locks,
            record,
            laid: Vec::new(),
        }
    }

    /// The same program, each start of it once `files` stand under the CLI's home.
    pub(crate) fn laying(self, files: Vec<Written>) -> Program {
        Program {
            laid: files,
            ..self
        }
    }

    /// The CLI's home.
    fn home(&self) -> PathBuf {
        self.record.folder().join(STATE)
    }

    /// Writes what stands before each start under the CLI's home, for everybody to read. A link in the place of a file, or on the way
    /// to it from the folder of all launchers, is refused, and nothing is written through one.
    fn lay(&self) -> Result<(), AdapterError> {
        let folder = self.record.folder();
        let launchers = folder.parent().unwrap_or(folder);
        for file in &self.laid {
            let path = self.home().join(&file.path);
            let written = || -> io::Result<()> {
                let below = path.strip_prefix(launchers).map_err(io::Error::other)?;
                let (folder, name) =
                    below.parent().zip(below.file_name()).ok_or_else(|| {
                        io::Error::new(io::ErrorKind::InvalidInput, "a file needs a name")
                    })?;
                let folder = PlainFolder::made_below(launchers, folder)?;
                folder.write_plain(name, file.text.as_bytes(), 0o644)
            };
            written()
                .map_err(PlainFolder::explained)
                .map_err(|source| AdapterError::Io { path, source })?;
        }
        Ok(())
    }

    /// Its path.
    pub fn path(&self) -> &Path {
        &self.executable
    }

    /// The same program by another path, such as its real one.
    pub(crate) fn at(self, executable: PathBuf) -> Program {
        Program { executable, ..self }
    }

    /// The start of `vendor`'s program with its standing words and `args`, the CLI's home as its `HOME` and the adapter's `vars`, which
    /// come before the lock's. What has to stand under that home is written first, and nothing starts where that fails.
    pub fn start(
        &self,
        vendor: Vendor,
        args: &[String],
        vars: &[(&'static str, String)],
    ) -> Result<Start, AdapterError> {
        let lead = self
            .locks
            .lead(&self.executable)
            .map_err(|why| AdapterError::Locked { vendor, why })?;
        self.lay()?;
        let home = self.home();
        let StartLead { words, vars: own } = lead;
        let argv = words
            .into_iter()
            .chain([self.executable.display().to_string()])
            .chain(vendor.standing())
            .chain(args.iter().cloned());
        // A later one of two values holds.
        let own = own
            .into_iter()
            .map(|(name, value)| (name.into(), value.into()));
        let adapters = vars
            .iter()
            .map(|(name, value)| ((*name).into(), value.into()));
        let home = [
            ("HOME".into(), home.clone().into()),
            // Where zsh reads a command's startup files: the CLI's home, so a `.zshenv` laid there takes effect and
            // an inherited `ZDOTDIR` of a person's terminal cannot send the shells to read elsewhere.
            ("ZDOTDIR".into(), home.into()),
        ];
        Ok(Start {
            argv: argv.collect(),
            vars: own.chain(home).chain(adapters).collect(),
            work: self.work.clone(),
        })
    }

    /// Runs `start` to its end, noted in the record meanwhile, and ends it past `within`.
    pub(crate) fn answers(
        &self,
        start: Start,
        within: Duration,
    ) -> Result<Done, RunError> {
        let command = start.asks(within);
        let done = System::default().run_noted(&command, |pid| self.started(pid));
        self.ended();
        done
    }

    /// Notes in the record that it runs as the process `pid`.
    pub(crate) fn started(&self, pid: Pid) {
        self.record.started(pid);
    }

    /// Notes in the record that it ended.
    pub(crate) fn ended(&self) {
        self.record.ended();
    }
}
