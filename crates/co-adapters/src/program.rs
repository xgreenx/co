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

use crate::{
    AdapterError,
    Vendor,
};

/// The most that is read of each output of a program that answers a question, in bytes.
const ANSWER: u64 = 1 << 20;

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
        }
    }

    /// Its path.
    pub fn path(&self) -> &Path {
        &self.executable
    }

    /// The same program by another path, such as its real one.
    pub(crate) fn at(self, executable: PathBuf) -> Program {
        Program { executable, ..self }
    }

    /// The start of `vendor`'s program with its standing words and `args`, `home` as its `HOME` and the adapter's `vars`, which
    /// come before the lock's.
    pub fn start(
        &self,
        vendor: Vendor,
        args: &[String],
        home: &Path,
        vars: &[(&'static str, String)],
    ) -> Result<Start, AdapterError> {
        let lead = self
            .locks
            .lead(&self.executable)
            .map_err(|why| AdapterError::Locked { vendor, why })?;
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
            ("HOME".into(), home.into()),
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
