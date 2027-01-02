//! `co run`: the machine's one queue of builds and tests.

use std::{
    cell::{
        Cell,
        OnceCell,
    },
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt,
    fs,
    io::{
        self,
        Write as _,
    },
    iter,
    os::{
        fd::AsFd as _,
        unix::net::UnixStream,
    },
    path::{
        Path,
        PathBuf,
    },
    process::{
        Child,
        Command,
        ExitCode,
    },
    sync::{
        Arc,
        mpsc,
    },
};

use clap::{
    Args,
    Subcommand,
};
use co_callers::{
    Compiler,
    NoList,
    TESTED_CLIPPY,
};
use co_command::{
    lock::Lock,
    names::{
        Going,
        Names,
        NamesError,
    },
};
use co_core::{
    At,
    Clock,
    GitDir,
    Home,
    MANAGER,
    Pid,
    Refusal,
    Refuses,
    Repo,
    RoleKey,
    RunRef,
    Sha,
    ShortSha as _,
    StartsAlone as _,
    SteadyGit,
    System,
    SystemClock,
    TEAM_LEAD,
    TaskId,
    company::{
        OWNER,
        PROGRAM_REPOSITORY,
        PUBLIC_REPOSITORIES,
        places,
    },
};
use co_github::{
    ActionsRun,
    GitHub as _,
    Part,
};
use co_messages::{
    msg::order::OnRun,
    queue::QueueCheck,
};
use co_run::{
    Adder,
    Away,
    Begun,
    Ci,
    Copies,
    End,
    Entry,
    Files,
    Follow,
    GITHUB,
    GRACE,
    Goes,
    Host,
    Job,
    KeptPrograms,
    Lacking,
    Lane,
    Lanes,
    LeftOut,
    Line,
    Look,
    Machine,
    NoCopy,
    OURS,
    OfPush,
    Out,
    Parts,
    Place,
    Places,
    ProgramFolders,
    Programs,
    Quiet,
    Readers,
    Runners,
    Runs,
    RunsError,
    Search,
    Seen,
    Sends,
    Starts,
    State,
    Stays,
    Stop,
    Tests,
    Turn,
    What,
};
use co_server::ServerTable;
use co_shown::PageFile;
use co_store::{
    action::Endings,
    called::called,
    roster::{
        CLAUDE,
        Directory,
        FOLDER,
        Roster,
        Session,
    },
    store::ReadStore,
    task::Tasks as _,
};
use co_sys::{
    NewSession as _,
    Process,
};
use co_watch::{
    hostedends::{
        Awaited,
        Unheard,
    },
    kernel::Kernel,
    runqueue::{
        Answer,
        Asked,
        HeadJobs,
        Said,
    },
};
use jiff::{
    SignedDuration,
    Timestamp,
};
use thiserror::Error;

use self::{
    affected::{
        Asks,
        Choice,
    },
    clippy::AsksDaemon,
};
use super::daemon::compiler::Carried;
use crate::{
    Checked,
    Command as CliCommand,
    Company,
    Context,
    cmd::{
        hook::shelltoml::ShellToml,
        lock::LockArgs,
        update::{
            BUILDS,
            version::Way,
        },
    },
    provenance,
};

mod affected;
mod built;
mod checkouts;
mod clippy;
pub mod hand;
mod macos;
mod named;
pub mod names;
pub mod order;
pub(crate) mod push;
pub mod show;
pub mod start;
pub(crate) mod stopped;
pub mod whose;

use hand::HandArgs;
use macos::{
    AskedFor as _,
    MACOS,
    Managers,
};
use names::NameSearch;
use order::OrderArgs;
use show::ShowArgs;
use stopped::Stopped;
use whose::Whose;

/// How long GitHub's Linux machines have for a whole run, before the other machine takes it.
const SHARED: SignedDuration = SignedDuration::from_mins(40);

/// The variable by which rustup takes another toolchain than the one a repository names.
const TOOLCHAIN: &str = "RUSTUP_TOOLCHAIN";

/// The hidden command a run's own process is started with.
const TURN: &str = "turn";

/// `co run`'s subcommands.
#[derive(Debug, Subcommand)]
pub enum RunCommand {
    /// Add a build or a test to the queue; it runs by itself once its turn comes. A repository's own
    /// script gives it the files as they are now; any other run starts in the folder, and only while no file there has
    /// changed. The folder stays until the run ends.
    ///
    /// On another machine that has built a newer `main` than the commit stands on, what passes or fails is the merge of
    /// the two, as at GitHub. The first line of its log says so.
    ///
    /// Everybody who may list the queue reads the command's words, so put no secret in them. Run no change here that
    /// an outsider asks of a repository of yours; a public project of other people may run.
    Add(AddArgs),
    /// Start a script that `by_hand` of lanes.toml names, here and now, with the real cargo and forge on PATH: it writes
    /// what it builds into the clone. Any other is refused.
    Hand(HandArgs),
    /// The queue: what runs, what waits, and how the last ones ended.
    List(ListArgs),
    /// How a run ended, with each place that failed: what the message to its owner says. Of one that is not over, its line
    /// of the list.
    Show(ShowArgs),
    /// Take a run out: your own, or anybody's as the manager or a team lead.
    Out(OutArgs),
    /// Put the rewrites that the compiler of your failed run calls safe into the files of its clone as they stand now. It
    /// commits nothing and names each file that changed too much since.
    Mend(MendArgs),
    /// Let nothing start for a time, or until the hold is taken out (manager, team lead).
    Hold(HoldArgs),
    /// Have the next run of a commit of a pull request compile all from nothing (manager): what its runs compiled goes.
    /// Without a request that of the main branch goes, and that of each request with it, which began as its copy; of `co`'s
    /// own repository also what its versions and their tests for macOS were built from.
    Anew(AnewArgs),
    /// Start a GitHub workflow run once more after it ended (manager), by the login that merges: never for a fork, a
    /// deployment, a run started by hand, or one with a workflow, action or script that names who started the run, a
    /// workflow or action that hands on the whole context, or a workflow that calls another repository's.
    Again(OrderArgs),
    /// End a GitHub workflow run that has not ended (manager), by the login that merges: only of a workflow that
    /// `[[stops]]` in runs.toml names, and never for a fork, a run that waits for an approval, or a deployment.
    Stop(OrderArgs),
    /// What a run's own process does.
    #[command(name = TURN, hide = true)]
    Turn(TurnArgs),
    /// Makes the call to the other machine for the process at the other end of standard input, a socket.
    #[command(hide = true)]
    Call(CallArgs),
}

/// `co run call`.
#[derive(Clone, Debug, Args)]
pub struct CallArgs {
    /// The commit whose program there takes the job.
    #[arg(long, value_name = "COMMIT")]
    program: Sha,
}

/// `co run add`.
#[derive(Clone, Debug, Args)]
pub struct AddArgs {
    /// The task it is for.
    #[arg(long)]
    task: Option<TaskId>,
    /// The row of that task it is for: under a stop, one that goes on lets it run.
    #[arg(long, requires = "task")]
    row: Option<String>,
    /// Go ahead of the runs that wait, for one of the reasons `lanes.toml` lists.
    #[arg(long)]
    front: Option<String>,
    /// Why only this machine can answer it: one of the reasons `lanes.toml` lists, or any words for a repository that it
    /// names nowhere, whose runs go to the other machine else.
    #[arg(long)]
    mac: Option<String>,
    /// Why it may never run on this machine, in one line: with the other machine silent it waits until that one answers.
    /// A clone in the work folder of a member of another harness than Claude Code has this by itself.
    #[arg(long, value_name = "WHY", conflicts_with = "mac")]
    server: Option<String>,
    /// Everybody may read its files while it runs: GitHub's machines then run every test of them from a public branch,
    /// though GitHub does not show them yet.
    #[arg(long, conflicts_with = "mac")]
    public: bool,
    /// Why every test runs, in one line: else `cargo test --workspace`, `--test <file>` and `-p <crate>` keep to those that
    /// what differs from main in the folder can affect, without the tests in the code's comments, and start nothing where
    /// there are none.
    #[arg(long, value_name = "WHY")]
    all: Option<String>,
    /// Runs the files of this commit of the clone, by its full id, whatever lies in the folder: for a commit that you read. It
    /// starts over a copy or not at all, and first makes there what `made` of `server.toml` says for the repository, unless
    /// `copy` of `lanes.toml` has all its runs go over one. With `--mac macos` a terminal without a session takes it too, as
    /// the manager's.
    #[arg(long, value_name = "SHA", requires = "mac")]
    commit: Option<Sha>,
    /// The command, after `--`: its program and words, read by no shell.
    #[arg(last = true, required = true)]
    command: Vec<String>,
    /// The push that it is a check of.
    #[arg(skip)]
    push: Option<PushOf>,
}

/// The run of a push, for a check of it.
#[derive(Clone, Debug)]
struct PushOf {
    run: u64,
    /// Whose push it is: its run is a process of its own, which no session starts a command from.
    owner: String,
    /// The branch that it sends.
    branch: Option<String>,
}

/// `co run list`.
#[derive(Debug, Args)]
pub struct ListArgs {
    /// The runs of these numbers alone, the ended ones too, in the order they are given.
    #[arg(value_name = "ID")]
    ids: Vec<u64>,
    /// Every run the folder has, the ended ones too: it reads the files of each.
    #[arg(long, conflicts_with = "ids")]
    all: bool,
}

/// `co run out`.
#[derive(Debug, Args)]
pub struct OutArgs {
    /// The run's number.
    id: u64,
    /// Why, in one line.
    #[arg(long)]
    because: String,
}

/// `co run mend`.
#[derive(Debug, Args)]
pub struct MendArgs {
    /// The run's number.
    id: u64,
}

/// `co run hold`.
#[derive(Debug, Args)]
pub struct HoldArgs {
    /// Why, in one line.
    #[arg(long)]
    because: String,
    /// A reason of `lanes.toml` that goes alone; its `part` is the longest the hold may last.
    #[arg(long)]
    front: String,
    /// For how long from its turn on, such as `20m`; without it as long as the reason allows. Whoever needs longer adds
    /// a second one while the first runs, and others run between them.
    #[arg(long = "for")]
    span: Option<SignedDuration>,
}

/// `co run anew`.
#[derive(Debug, Args)]
pub struct AnewArgs {
    /// The repository.
    repo: Repo,
    /// The number of the pull request.
    #[arg(long)]
    request: Option<u64>,
}

/// `co run turn`.
#[derive(Debug, Args)]
pub struct TurnArgs {
    /// The run's number. Its file tells the rest: an argument has no room for the names of many tests.
    id: u64,
    /// Start the process that does it and end, so that whoever asked for the run has it no more among its own.
    #[arg(long)]
    apart: bool,
}

/// Who asks.
struct Caller {
    name: String,
    /// Whether it is the manager or a team lead, who may act on the runs of others.
    leads: bool,
}

impl Caller {
    fn of(company: &Company<'_>) -> Result<Caller, Refusal> {
        let store = company.reader()?;
        Ok(Caller {
            name: company.caller(store)?,
            leads: Directory::leads(store, company.session()?)?,
        })
    }
}

/// The owner's stop of all work, as the staff log of the store tells it.
struct StaffHold {
    store: Arc<ReadStore>,
    /// The run it holds.
    what: What,
    /// Whether the run's log says already why it waits.
    said: Cell<bool>,
}

impl StaffHold {
    /// The stop as it stands for `what`.
    fn of(company: &Company<'_>, what: &What) -> Result<StaffHold, Refusal> {
        Ok(StaffHold {
            store: Arc::clone(company.reader()?),
            what: what.clone(),
            said: Cell::new(false),
        })
    }

    /// Waits for the next write to the staff log.
    fn changed(&self) -> Result<(), Refusal> {
        let (inputs, heard) = mpsc::channel();
        let unheard = |error: &dyn fmt::Display| {
            Refusal::new(format!("the staff log is not followed: {error}"))
        };
        let kernel = Kernel::start(inputs).map_err(|error| unheard(&error))?;
        let folder = self.store.root().join(FOLDER);
        kernel.follow(&folder).map_err(|error| unheard(&error))?;
        kernel
            .follow(&folder.join("events.jsonl"))
            .map_err(|error| unheard(&error))?;
        // A lift written before the log was followed is seen here, a later one is heard.
        if self.holds() {
            heard.recv().map_err(|error| unheard(&error))?;
        }
        Ok(())
    }
}

impl Stop for StaffHold {
    fn holds(&self) -> bool {
        Roster::of(&*self.store)
            .inspect_err(|error| tracing::warn!(%error, "co run: the staff log did not read, so the queue holds"))
            .map_or(true, |roster| roster.full_hold().is_some())
    }

    fn lifted(&self) -> Result<(), Refusal> {
        // The run's log says why nothing happens. A roster that does not read has its warning there.
        if !self.said.get()
            && let Some(hold) = Roster::of(&*self.store)
                .ok()
                .and_then(|roster| roster.full_hold().cloned())
        {
            self.said.set(true);
            writeln!(
                io::stdout(),
                "{hold}; the run starts by itself after the lift"
            )
            .map_err(|error| Refusal::new(format!("the run's log: {error}")))?;
        }
        self.changed()
    }

    fn takes_out(&self) -> Option<Out> {
        // A hold of the queue builds nothing.
        if self.what.command.is_empty() {
            return None;
        }
        match Stopped::of(&self.store, &self.what.owner) {
            Ok(stopped) => stopped?.out(&self.what, SystemClock.now().into()),
            Err(error) => {
                tracing::warn!(%error, "co run: the stop's rows did not read, so the run starts");
                None
            }
        }
    }
}

/// The changes of the queue's folder, as the kernel tells of them.
struct Changes;

impl Follow for Changes {
    fn until(
        &self,
        folder: &Path,
        come: impl Fn() -> Result<bool, RunsError>,
    ) -> Result<(), Refusal> {
        let (inputs, heard) = mpsc::channel();
        let unheard = |error: &dyn fmt::Display| {
            Refusal::new(format!("the queue is not followed: {error}"))
        };
        let kernel = Kernel::start(inputs).map_err(|error| unheard(&error))?;
        kernel.follow(folder).map_err(|error| unheard(&error))?;
        while !come()? {
            heard.recv().map_err(|error| unheard(&error))?;
        }
        Ok(())
    }
}

/// The company's queue, its settings beside it.
pub(crate) struct Queue<'c, 'e> {
    company: &'c Company<'e>,
    /// The home of the one queue and of the toolchains, [`Company::records_home`]: a member's own `HOME` may be another.
    home: Home,
    pub(crate) runs: Runs,
}

impl<'c, 'e> Queue<'c, 'e> {
    pub(crate) fn of(company: &'c Company<'e>) -> Result<Queue<'c, 'e>, Refusal> {
        let home = company.records_home()?;
        Ok(Queue {
            company,
            runs: Runs::home(&home)?,
            home,
        })
    }

    /// Why the code of `clone` runs on another machine alone; none for a clone of ours.
    fn foreign(&self, clone: &Path) -> Result<Option<String>, Refusal> {
        let work = self.home.work();
        let work = work.canonicalize().unwrap_or(work);
        let roster = self.company.reader()?.roster()?;
        let owner = roster.harnesses().find(|(name, harness)| {
            *harness != CLAUDE && clone.starts_with(work.join(name))
        });
        Ok(owner.map(|(name, harness)| {
            format!("the code is {name}'s, who works in {harness}")
        }))
    }

    /// Whether the manager calls.
    fn is_manager(&self) -> Result<bool, Refusal> {
        if self.company.unsandboxed_manager()?.is_some() {
            return Ok(true);
        }
        let store = self.company.reader()?;
        let caller = self.company.caller(store)?;
        Ok(Directory::load(store)?.manager() == Some(caller.as_str()))
    }

    /// The refusal of `files` where a commit in them is a stranger's: nothing of such a one is built before the owner lets it.
    fn stranger(
        &self,
        files: &Files,
        look: Option<&Look>,
    ) -> Result<Option<Refusal>, Refusal> {
        let whose = Whose {
            github: &self.company.github()?,
            files,
            look: look.cloned(),
            looks: &|repo| Look::now(&files.clone, repo),
        };
        Ok(whose.stranger()?.map(|stranger| {
            Refusal::new(format!(
                "not queued: {stranger}, and none of its code runs before {OWNER} lets it. The {} asks, and starts the run with \
                 `--server \"<why>\"` then",
                called(MANAGER)
            ))
        }))
    }

    /// Refused where the owner's stop holds `what`, or where it names a row its task's plan does not have. A store
    /// that does not read lets it through, with a warning.
    pub(crate) fn stopped(&self, what: &What) -> Result<(), Refusal> {
        let store = match self.company.reader() {
            Ok(store) => store,
            Err(error) => {
                tracing::warn!(%error, "co run: the store did not read, so the stop is not asked");
                return Ok(());
            }
        };
        if let (Some(task), Some(row)) = (&what.task, &what.row) {
            match store.plan(task.as_str()) {
                Ok(plan) if plan.every().iter().all(|planned| planned.id() != row) => {
                    return Err(Refusal::new(format!(
                        "not queued: {task} has no row {row}"
                    )));
                }
                Ok(_) => {}
                Err(error) => {
                    tracing::warn!(%error, "co run: the plan did not read, so its row is not checked")
                }
            }
        }
        match Stopped::why_for(store, &what.owner, what) {
            Ok(Some(why)) => Err(Refusal::new(format!("not queued: {why}"))),
            Ok(None) => Ok(()),
            Err(error) => {
                tracing::warn!(%error, "co run: the stop's rows did not read, so the run is queued");
                Ok(())
            }
        }
    }

    /// The key of the action that a command of `owner`, which may name a `row`, is started from; none where nobody can tell, and
    /// with a warning where a plan does not read, as it says only where the run's end is told.
    pub(crate) fn started_from(
        (store, roster): (&ReadStore, &Roster),
        owner: &str,
        row: Option<(&TaskId, &str)>,
    ) -> Option<String> {
        match Endings::of(store).started_from(roster, owner, row) {
            Ok(action) => action.map(|action| action.to_string()),
            Err(error) => {
                tracing::warn!(%error, "co run: a plan did not read, so the run names no piece of work");
                None
            }
        }
    }

    /// Of `owners`, those whom no message tells the end of a run; none where the store does not tell, with a warning.
    fn unreached<'o>(
        &self,
        owners: impl Iterator<Item = &'o str>,
    ) -> Option<BTreeSet<&'o str>> {
        let owners: BTreeSet<_> = owners.collect();
        if owners.is_empty() {
            return Some(owners);
        }
        self.off(owners)
            .inspect_err(|error| tracing::warn!(%error, "co run: whom a message tells the end of a run was not read"))
            .ok()
    }

    /// The same. The tasks are read only where the staff does not tell.
    fn off<'o>(&self, owners: BTreeSet<&'o str>) -> Result<BTreeSet<&'o str>, Refusal> {
        let store = self.company.reader()?;
        let roster = store.roster()?;
        let mut off: BTreeSet<_> = owners
            .into_iter()
            .filter(|owner| roster.member(owner).is_none())
            .collect();
        if !off.is_empty() {
            let directory = Directory::load(store)?;
            off.retain(|owner| directory.hears(owner).is_none());
        }
        Ok(off)
    }

    /// What tells the end of run `id` where no message does.
    fn end_unsent(id: u64) -> String {
        format!(
            "No message tells the end of run {id}, whose owner is not on the staff: `co run show {id}` prints it once the \
             run is over.\n"
        )
    }

    /// Adds a run and starts its process, which waits for the turn.
    pub(crate) fn start(&self, what: What) -> Result<u64, Refusal> {
        Queue::begun(self.runs.add(what, SystemClock.now().into())?)
    }

    /// The number of the run whose `place` goes to a process of its own.
    fn begun(place: Place) -> Result<u64, Refusal> {
        let id = place.id();
        let failed = |why: &dyn fmt::Display| {
            Refusal::new(format!("run {id} did not start: {why}"))
        };
        // A session ends a command with all that descends from it, and a push waits here for its run.
        let started = Queue::handed(place, &["--apart"]);
        let ended = started.and_then(|mut starter| starter.wait());
        match ended.map_err(|error| failed(&error))? {
            ended if ended.success() => Ok(id),
            ended => Err(failed(&ended)),
        }
    }

    /// The process that waits for the turn of `place` and runs it.
    pub(crate) fn process(place: Place) -> io::Result<Child> {
        Queue::handed(place, &[])
    }

    /// The same, asked for with `flags`.
    fn handed(place: Place, flags: &[&str]) -> io::Result<Child> {
        let id = place.id().to_string();
        let mut command = Command::new(std::env::current_exe()?);
        // It outlives the session that a push came from, so it speaks for the owner that its file names.
        if place.entry().target().is_some() {
            for name in Session::VARIABLES {
                command.env_remove(name);
            }
        }
        place.hand_to(command.args(["run", TURN, &id]).args(flags))
    }

    /// Does `work` in this process once the turn of `what` has come, after `makes_room` where it has to wait for that. The
    /// run's output says why it failed.
    pub(crate) fn in_turn<T, E: fmt::Display + From<Refusal>>(
        &self,
        what: What,
        makes_room: impl FnOnce(),
        work: impl FnOnce() -> Result<T, E>,
    ) -> Result<T, E> {
        let (turn, mut log) = self.turn(what, makes_room)?;
        let done = work();
        if let Err(why) = &done
            && let Err(error) = writeln!(log, "{why}")
        {
            tracing::warn!(%error, "co run: a line of the log is not written");
        }
        let ended = turn.worked(done.is_ok(), &SystemClock);
        ended.map_err(Refusal::from)?;
        done
    }

    /// The turn of `what` for this process, once it has come. Refused where somebody took it out before.
    fn turn(
        &self,
        what: What,
        makes_room: impl FnOnce(),
    ) -> Result<(Turn, fs::File), Refusal> {
        let places = Lanes::of(self.company.build())?.places();
        let stop = StaffHold::of(self.company, &what)?;
        let place = self.runs.add(what, SystemClock.now().into())?;
        let id = place.id();
        let (mut turn, log) = place.taken(&self.runs)?;
        if turn.is_behind(places)? {
            makes_room();
        }
        match turn.wait(places, &stop, &Changes, &SystemClock)? {
            true => Ok((turn, log)),
            false => Err(Refusal::new(format!("run {id} was taken out of the queue"))),
        }
    }

    /// Ends each run of `command` that `co` itself added, for `why`.
    pub(crate) fn ends_own(&self, command: &[&str], why: &str) -> Result<(), Refusal> {
        let out = Out {
            by: OURS.to_owned(),
            why: why.to_owned(),
            at: SystemClock.now().into(),
        };
        for seen in self.runs.added_by_co(command)? {
            match self.runs.take_out(seen.entry.id, &out, GRACE) {
                // It ended by itself meanwhile.
                Ok(_) | Err(RunsError::Over { .. }) => {}
                Err(error) => return Err(error.into()),
            }
        }
        Ok(())
    }

    /// Refused where the disk has no room for what a run builds, once programs of ended runs made some.
    pub(crate) fn room(&self) -> Result<(), Refusal> {
        let lanes = Lanes::of(self.company.build())?;
        let Some(least) = lanes.programs_need_gb() else {
            return Ok(());
        };
        let short = || self.runs.short_of(least);
        self.runs.spare_programs(SystemClock.now().into(), short)?;
        match self.runs.short_of(least)? {
            true => Err(Refusal::new(format!(
                "the disk has less than the {least} GB free that a build needs"
            ))),
            false => Ok(()),
        }
    }

    /// Whether a test that it picks starts a sandbox, so that the manager runs it. With `--mac` it is queued only where no
    /// sandbox holds whoever adds it, since the run would start in the same one.
    fn hosted(&self, what: &What, lanes: &Lanes) -> Result<bool, Refusal> {
        // The check of a push goes to another machine, which leaves such a test out.
        let is_held = || Process(Pid::own().0).sandboxed();
        if what.push.is_some()
            || what.mac.is_some() && !is_held()
            || what.github.is_some()
        {
            return Ok(false);
        }
        let Some(leaves) = lanes.leaving() else {
            return Ok(false);
        };
        leaves
            .hosts(what, &System::default())
            .map_err(|why| Refusal::new(format!("not queued: {why}")))
    }

    /// The jobs of GitHub that may answer `what`; none where only a Mac answers it, or it goes alone: its result is then this
    /// machine's time.
    fn answers<'w>(what: &'w What, lanes: &'w Lanes) -> Option<(&'w Repo, &'w Ci)> {
        if what.alone || what.mac.is_some() || what.push.is_some() {
            return None;
        }
        let repo = what.repo.as_ref()?;
        Some((repo, lanes.ci(repo, &what.command)?))
    }

    /// What GitHub's jobs say of the run, by those that `heads` asks for; none where they do not answer it.
    fn github(
        &self,
        what: &What,
        lanes: &Lanes,
        heads: &HeadAsk,
    ) -> Result<Option<Said>, Refusal> {
        let Some((repo, ci)) = Queue::answers(what, lanes) else {
            return Ok(None);
        };
        let Some(asked) = heads.begun(self, what, repo)? else {
            return Ok(Some(Said::Unseen));
        };
        let came = asked.came().ok_or_else(|| {
            Refusal::new("the thread that asks GitHub for its jobs panicked")
        })?;
        let jobs = came.as_ref().map_err(Refusal::clone)?;
        let asked = Asked {
            ci,
            repo,
            command: &what.command,
            runs: &self.runs,
        };
        let said = asked.said(jobs, &self.company.github()?);
        said.map(Some).map_err(Refusal::of)
    }

    /// Where `what` runs, by the settings of what may leave. Without them the script finds out at the run's turn.
    fn goes(&self, what: &What, lanes: &Lanes) -> Goes {
        let Some(leaves) = lanes.leaving().filter(|_| what.lane == Lane::Away) else {
            return Goes::There;
        };
        let away = Away {
            leaves,
            runners: &self.runners(),
            github: GITHUB,
            search: self,
            runner: &System::default(),
            searched: &self.runs.searched(),
        };
        away.goes(what, SystemClock.now().into())
    }

    /// By which the tests of a run are counted.
    fn runners(&self) -> Runners {
        Runners::readable(self.company.build())
    }

    /// The names that no run may carry off. git tells the owner's from the settings in the queue's home: another `HOME` has
    /// none, and the search would pass the owner's address over.
    fn names(&self) -> Result<Names, NamesError> {
        let mut env = self.company.env().clone();
        env.0.insert("HOME".into(), self.home.path().into());
        Names::of(self.company.build(), &self.home, env)
    }

    /// Refuses a run over files of a public repository that name this company: the push would refuse them after the wait.
    /// What its `main` holds as it is here went through a push.
    /// Tests called by name, the step between two changes, go all the same.
    fn unnamed(
        &self,
        files: &Files,
        command: &[String],
        commit: Option<&Sha>,
    ) -> Result<(), Refusal> {
        let public = |repo: &Repo| {
            PUBLIC_REPOSITORIES
                .iter()
                .any(|public| repo.to_string() == *public)
        };
        if !files.repo.as_ref().is_some_and(public) || files.lane(command) == Lane::Short
        {
            return Ok(());
        }
        let names = self.names()?;
        let names = match commit {
            Some(_) => names.steady(),
            None => names,
        };
        let finds = match commit {
            // Its folder may hold other files by now.
            Some(commit) => {
                let nothing = "0".repeat(commit.as_str().len());
                let push = format!("refs/heads/run {commit} refs/heads/run {nothing}\n");
                names.push(&files.clone, "origin", &push)?
            }
            None => names.files(&files.clone, files.changed()?)?,
        };
        if finds.is_empty() {
            return Ok(());
        }
        Err(Refusal::new(format!(
            "not queued: {}",
            names.told(&finds, Going::Kept)
        )))
    }

    /// What GitHub shows of the repository of `folder`, asked for at once: its answer takes the longest of all that a run
    /// for the other machine needs.
    fn look(&self, folder: &Path, lanes: &Lanes) -> Result<Option<Look>, Refusal> {
        let Some(git) = GitDir::of(folder) else {
            return Ok(None)
        };
        let Some(repo) = git
            .repository(places(), &self.home)
            .filter(|repo| lanes.sends(repo).is_some())
        else {
            return Ok(None);
        };
        Ok(
            match self.starts((Some(&repo), false), Lane::Away, lanes)? {
                Starts::There(sends) => sends.look(git.checkout(), &repo),
                Starts::Folder
                | Starts::Copy(_)
                | Starts::Script(_)
                | Starts::Said(_) => None,
            },
        )
    }

    /// Where the runs of `repo` start in `lane`. One `of_commit` never starts here but over a copy.
    fn starts(
        &self,
        (repo, of_commit): (Option<&Repo>, bool),
        lane: Lane,
        lanes: &Lanes,
    ) -> Result<Starts<'_>, Refusal> {
        if let Some((leaves, folder)) = repo
            .filter(|_| lane == Lane::Away)
            .and_then(|repo| lanes.sends(repo))
        {
            let machine = match folder {
                Some(folder) => {
                    match (self.company.calls()?, provenance::whole_commit()) {
                        (Some(door), Some(co)) => Ok(Machine::through(door, co)),
                        (_, co) => {
                            let folder = self.home.path().join(folder);
                            Machine::of(&folder, co.as_ref())
                        }
                    }
                }
                None => Err(Stays::Here(
                    "`machine` of `[leaves]` names no other machine".to_owned(),
                )),
            };
            return Ok(Starts::There(Box::new(Sends {
                leaves: leaves.clone(),
                runners: self.runners(),
                github: GITHUB,
                search: self,
                runner: Arc::new(System::default()),
                machine,
                rows: ServerTable::of(self.company.build())
                    .map_err(Refusal::of)?
                    .and_then(ServerTable::rows),
                searched: self.runs.searched(),
                tests: self,
            })));
        }
        if lane == Lane::Clippy {
            return Ok(Starts::Said(Box::new(AsksDaemon(self))));
        }
        let mut copies = repo.and_then(|repo| lanes.copies(repo, lane, &self.runs));
        if copies.is_none() && of_commit && lane.is_here() {
            let repo = repo.ok_or_else(|| {
                Refusal::new(format!("not queued: {}", NoCopy::Nameless))
            })?;
            let own = lanes.copies_of_commits(repo, &self.runs);
            let table = ServerTable::of(self.company.build()).map_err(Refusal::of)?;
            copies = Some(match table {
                Some(table) => own.making(table.each()),
                None => own,
            });
        }
        if let Some(copies) = copies {
            return Ok(Starts::Copy(Box::new(match Queue::clippy(repo) {
                Some(packed) => copies.carrying(TESTED_CLIPPY, packed),
                None => copies,
            })));
        }
        Ok(self
            .script(repo, lane, lanes)?
            .map_or(Starts::Folder, Starts::Script))
    }

    /// The clippy, packed by gzip, with which the tests of `repo` read code: co's own alone have one, and none where this
    /// program was built without it.
    fn clippy(repo: Option<&Repo>) -> Option<&'static [u8]> {
        let ours = repo.is_some_and(|repo| repo.to_string() == *PROGRAM_REPOSITORY);
        Some(Carried::OURS.packed).filter(|packed| ours && !packed.is_empty())
    }

    /// Where `what` starts in `lane`: a run of a commit takes no program that its caller names.
    fn starts_of(
        &self,
        what: &What,
        lane: Lane,
        lanes: &Lanes,
    ) -> Result<Starts<'_>, Refusal> {
        Ok(
            match self.starts((what.repo.as_ref(), what.of_commit), lane, lanes)? {
                Starts::Copy(copies) if what.of_commit => {
                    Starts::Copy(Box::new(self.standing_alone(*copies)?))
                }
                starts => starts,
            },
        )
    }

    /// `copies`, where a run of a commit takes its programs from the folders of the settings that the company's lock keeps
    /// whole, and nothing of its caller that names others; as they are without a lock.
    fn standing_alone(&self, copies: Copies) -> Result<Copies, Refusal> {
        let shell = ShellToml::of(self.company.build()).map_err(Refusal::of)?;
        let Some(lock) = shell.lock else {
            return Ok(copies);
        };
        let (_, kind) = self.company.served()?;
        let home = kind
            .home()
            .and_then(|home| home.path().canonicalize())
            .map_err(|error| Refusal::new(format!("the home of a run: {error}")))?;
        let folders = shell.program_folders.unwrap_or_default();
        let (mut programs, mut left_out) = (Vec::new(), Vec::new());
        for folder in folders.within(&home) {
            let whole = lock.keeps_whole(&folder, &home);
            let unread = |error| {
                Refusal::new(format!("the programs in {}: {error}", folder.display()))
            };
            match whole.map_err(unread)? {
                true => programs.push(folder),
                false if folder.exists() => left_out.push(LeftOut::Open(folder)),
                false => left_out.push(LeftOut::Gone(folder)),
            }
        }
        Ok(copies.standing_alone(home, programs, left_out))
    }

    /// Makes the call to the other machine for the process at the other end of standard input, and ends with the code of
    /// what it came to.
    fn call(&self, args: &CallArgs) -> Result<ExitCode, Refusal> {
        let lanes = Lanes::of(self.company.build())?;
        let folder = lanes.machine().ok_or_else(|| {
            Refusal::new("`machine` of `[leaves]` names no other machine")
        })?;
        let folder = self.home.path().join(folder);
        let machine = Machine::of(&folder, Some(&args.program))
            .map_err(|why| Refusal::new(format!("co run call: {why}")))?;
        let caller = io::stdin()
            .as_fd()
            .try_clone_to_owned()
            .map(UnixStream::from);
        let relayed = caller
            .and_then(|caller| machine.relays(&caller))
            .map_err(|error| Refusal::new(format!("co run call: {error}")))?;
        Ok(ExitCode::from(relayed.code()))
    }

    /// Why `what` can't run on this machine: its toolchain lacks something and the lock keeps rustup from fetching it, or its
    /// tests get a clippy of another Rust. What does not read is said in a warning, and rustup judges at the run.
    fn lacks(&self, what: &What) -> Option<String> {
        let lacking = self
            .lacking(what)
            .inspect_err(|error| tracing::warn!(%error, "co run: whether the toolchain is there is not known"))
            .unwrap_or_default();
        lacking.map(|lacking| lacking.to_string()).or_else(|| {
            Queue::clippy(what.repo.as_ref())?;
            // The variable has rustup pass the repository's file over.
            if self.company.var(TOOLCHAIN).is_some() {
                return None;
            }
            what.other_rust(Compiler::SERVES.version())
                .inspect_err(|error| tracing::warn!(%error, "co run: which Rust the commit names is not known"))
                .unwrap_or_default()
                .map(|other| other.to_string())
        })
    }

    /// What the toolchain of `what` lacks where rustup may not fetch it, or why that is not known.
    fn lacking(&self, what: &What) -> Result<Option<Lacking>, Refusal> {
        // The variable has rustup pass the repository's file over.
        let is_cargo = what
            .command
            .first()
            .is_some_and(|program| program == "cargo");
        if !is_cargo || self.company.var(TOOLCHAIN).is_some() {
            return Ok(None);
        }
        let toolchains = KeptPrograms::toolchains_of(&self.home);
        if !self.closes(what, &toolchains)? {
            return Ok(None);
        }
        let Some(pinned) = what.pinned()? else {
            return Ok(None);
        };
        pinned
            .lacking(&toolchains)
            .map_err(|error| Refusal::new(format!("{}: {error}", toolchains.display())))
    }

    /// Whether the lock keeps `path` from being written by whoever added `what`. It holds members alone.
    fn closes(&self, what: &What, path: &Path) -> Result<bool, Refusal> {
        let Some(lock) = self.lock_of(what)? else {
            return Ok(false);
        };
        Ok(lock.keeps(path, self.home.path()))
    }

    /// The lock that holds whoever added `what`; none where none does.
    fn lock_of(&self, what: &What) -> Result<Option<Lock>, Refusal> {
        let Some(role) = &what.adder.role else {
            return Ok(None);
        };
        let lock = LockArgs::table(self.company)?;
        Ok(lock.filter(|lock| lock.on && lock.who.holds(&what.owner, role.as_str())))
    }

    /// Those of `folders` that the lock closes to whoever added `what`.
    fn closed(
        &self,
        what: &What,
        folders: &ProgramFolders,
    ) -> Result<Vec<PathBuf>, Refusal> {
        let Some(lock) = self.lock_of(what)? else {
            return Ok(Vec::new());
        };
        let home = self.home.path();
        let within = folders.within(home);
        Ok(within.filter(|folder| lock.keeps(folder, home)).collect())
    }

    /// The CARGO_HOME of a run here of `what`: the sessions' own where the lock closes the shared one to its member, since
    /// cargo unpacks into it. Nobody whom the lock does not hold builds what a member's command could write there.
    fn cargo_home(&self, what: &What) -> Result<Option<PathBuf>, Refusal> {
        let shared = self.home.path().join(".cargo/registry");
        if what.of_commit || !self.closes(what, &shared)? {
            return Ok(None);
        }
        self.company.sessions_cargo().map(Some)
    }

    /// The script that starts the runs of `repo` in `lane`, in the company's main checkout.
    fn script(
        &self,
        repo: Option<&Repo>,
        lane: Lane,
        lanes: &Lanes,
    ) -> Result<Option<PathBuf>, Refusal> {
        let Some(script) = repo.and_then(|repo| lanes.script(repo, lane)) else {
            return Ok(None);
        };
        Ok(Some(self.company.main_checkout()?.join(script)))
    }
}

impl Search for Queue<'_, '_> {
    fn finds(
        &self,
        clone: &Path,
        base: &Sha,
        commit: &Sha,
        readers: Readers,
    ) -> Result<Option<String>, String> {
        let names = self.names().map_err(|error| error.to_string())?;
        NameSearch(names).finds(clone, base, commit, readers)
    }
}

impl Tests for Queue<'_, '_> {
    fn ended(
        &self,
        (id, job): (u64, &Job),
        log: &mut dyn io::Write,
        push: &dyn Fn() -> Result<(), Stays>,
    ) -> Result<i32, Stays> {
        let news = self
            .runs
            .hears_of(&job.commit, id)
            .map_err(|error| Stays::Shut(error.to_string()))?;
        let ended = Pushed { job, news: &news }.ended(log, push);
        if let Err(error) = fs::remove_file(&news) {
            tracing::warn!(%error, "co run: the file by which GitHub's word came stays");
        }
        ended
    }
}

/// A commit that a run pushed, and what tells of GitHub's word on it.
struct Pushed<'a> {
    job: &'a Job,
    /// The file into which the daemon writes how it ended.
    news: &'a Path,
}

impl Pushed<'_> {
    /// [`Tests::ended`].
    fn ended(
        &self,
        log: &mut dyn io::Write,
        push: &dyn Fn() -> Result<(), Stays>,
    ) -> Result<i32, Stays> {
        let stays = |why: Unheard| match why {
            Unheard::Deaf(_) => Stays::Shut(why.to_string()),
            Unheard::Late(_) => Stays::Here(why.to_string()),
        };
        let awaited = Awaited::of(self.news).map_err(stays)?;
        let until: Timestamp = SystemClock.now() + SHARED;
        push()?;
        let mut says = |line: fmt::Arguments<'_>| {
            writeln!(log, "{line}")
                .map_err(|error| Stays::Shut(format!("the run's log: {error}")))
        };
        says(format_args!(
            "on {}, commit {}",
            Host::Linux,
            self.job.commit
        ))?;
        let end = awaited.end(until, SHARED).map_err(stays)?;
        says(format_args!("{}", end.says))?;
        Ok(i32::from(!end.passed))
    }
}

/// The line on GitHub above a run that was added; nothing where only this machine answers it.
struct Told(Result<Option<Said>, Refusal>);

impl fmt::Display for Told {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.0 {
            Ok(None) => Ok(()),
            Ok(Some(Said::Answered(answer))) => writeln!(f, "{answer}"),
            Ok(Some(Said::Going(run))) => {
                writeln!(
                    f,
                    "GitHub tests this commit, merged into its base, now; its answer ends this run if it comes before the turn: {run}"
                )
            }
            Ok(Some(Said::Red { run, jobs })) => writeln!(f, "GitHub's jobs failed: {}: {run}", jobs.join(", ")),
            Ok(Some(Said::Silent(run))) => writeln!(f, "GitHub's jobs gave no answer to it: {run}"),
            Ok(Some(Said::Unseen)) => {
                f.write_str(
                    "GitHub has not tested these files, so this run does; once a draft pull request holds them, GitHub's answer ends it if it comes before the turn\n",
                )
            }
            Err(error) => writeln!(f, "GitHub did not say whether it tested these files: {error}"),
        }
    }
}

/// Which tests a change affects is not known, so none ran: why, in one clause.
#[derive(Debug, Error)]
#[error(
    "no test ran: {0}.\n{next}, or name the test: `cargo test --workspace --test <file> <name>`. `--all \"<why>\"` runs every \
     test",
    next = match .0.lacks {
        Some(_) => "Mend that and push",
        None => "Push the commit, which gets its list then",
    }
)]
struct Untold(NoList);

impl Refuses for Untold {}

/// A run that may be queued.
struct Ready {
    what: Box<What>,
    /// What its owner reads before its number.
    before: String,
    /// Where it waits, in words.
    waits: String,
}

/// What a command given to the queue comes to.
enum Found {
    /// It runs.
    Runs(Ready),
    /// GitHub's jobs answered it.
    Answered(Answer),
    /// Its change affects no test, so there is nothing to run; in words.
    Nothing(String),
    /// Which tests its change affects is not known, so none runs.
    Untold(Untold),
}

/// What became of a command given to the queue.
enum Added {
    /// It waits in the queue; by which number, where and how, in words.
    Queued(String),
    /// GitHub's jobs answered it, so nothing waits.
    Answered(Answer),
    /// Its change affects no test, so there is nothing to run; in words.
    Nothing(String),
}

impl Added {
    /// Tells `company` where no run was made of it: no message tells a result later, so its caller reads what it prints.
    fn told_to(&self, company: &Company<'_>) {
        match self {
            Added::Queued(_) => {}
            Added::Answered(_) | Added::Nothing(_) => company.leaves_more(),
        }
    }
}

impl fmt::Display for Added {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Added::Queued(said) | Added::Nothing(said) => f.write_str(said),
            Added::Answered(answer) => {
                writeln!(
                    f,
                    "not queued: {answer}\n`--mac <reason>` runs them here all the same"
                )
            }
        }
    }
}

/// The jobs of the commit that the files are, asked for once, on a thread of its own.
#[derive(Default)]
struct HeadAsk(OnceCell<Option<Begun<Result<HeadJobs, Refusal>>>>);

impl HeadAsk {
    /// Asks for those of `what`, unless that is done; none where its files are no commit's.
    fn begun(
        &self,
        queue: &Queue<'_, '_>,
        what: &What,
        repo: &Repo,
    ) -> Result<Option<&Begun<Result<HeadJobs, Refusal>>>, Refusal> {
        if let Some(begun) = self.0.get() {
            return Ok(begun.as_ref());
        }
        let begun = match what.committed()? {
            Some(commit) => {
                let github = queue.company.github()?;
                let (repo, commit) = (repo.clone(), commit.clone());
                let part = Part::here();
                Some(Begun::by(move || {
                    let jobs = part.goes_on(|| HeadJobs::of(&github, &repo, &commit));
                    jobs.map_err(Refusal::of)
                }))
            }
            None => None,
        };
        Ok(self.0.get_or_init(|| begun).as_ref())
    }
}

/// What the runs of one call share.
struct Ground {
    /// The files as they were at its start.
    files: Files,
    /// What GitHub shows of their repository.
    look: Option<Look>,
    /// What its jobs say of them.
    heads: HeadAsk,
    /// Why nobody but the manager starts them; none where they hold nothing of a stranger's.
    stranger: OnceCell<Option<String>>,
}

impl Ground {
    /// The refusal of a stranger's commit in its files, asked for once.
    fn stranger(&self, queue: &Queue<'_, '_>) -> Result<Option<Refusal>, Refusal> {
        if self.stranger.get().is_none() {
            let why = queue.stranger(&self.files, self.look.as_ref())?;
            let _ = self.stranger.set(why.map(|why| why.to_string()));
        }
        Ok(self.stranger.get().cloned().flatten().map(Refusal::new))
    }
}

impl AddArgs {
    /// `command` for `row`, a row of a task, with nothing else said of it.
    fn of(
        (task, row): (Option<TaskId>, Option<String>),
        command: Vec<String>,
    ) -> AddArgs {
        AddArgs {
            task,
            row,
            front: None,
            mac: None,
            server: None,
            public: false,
            all: None,
            commit: None,
            command,
            push: None,
        }
    }

    /// Adds the run, unless a push does what it asks for.
    fn run(self, queue: &Queue<'_, '_>) -> Result<Added, Refusal> {
        let lanes = Lanes::of(queue.company.build())?;
        lanes.admits(&self.command)?;
        let ground = self.ground(queue, &lanes)?;
        queue.leaves_to_push(&self, &ground.files, &lanes)?;
        let anew = self.all.is_some() || self.mac.is_some();
        if !anew
            && let Some(run) = queue.push_ran(&self.command, &ground.files, &lanes)?
        {
            return Ok(Added::Nothing(format!(
                "nothing runs: these words passed on this commit when it was pushed, in run {run}\n"
            )));
        }
        let (_, added) = self.add(queue, &lanes, &ground)?;
        Ok(added)
    }

    /// What the runs of this call share, as it is now.
    fn ground(&self, queue: &Queue<'_, '_>, lanes: &Lanes) -> Result<Ground, Refusal> {
        let folder = std::env::current_dir()
            .map_err(|error| Refusal::new(format!("no folder: {error}")))?;
        let look = queue.look(&folder, lanes)?;
        let home = &queue.home;
        Ok(Ground {
            files: match &self.commit {
                Some(commit) => {
                    let repo = GitDir::of(&folder)
                        .and_then(|git| git.repository(places(), home));
                    Files::at(&folder, repo, commit)
                }
                None => Files::of(&folder, home),
            }?,
            look,
            heads: HeadAsk::default(),
            stranger: OnceCell::new(),
        })
    }

    /// Adds it over `ground`.
    fn add(
        self,
        queue: &Queue<'_, '_>,
        lanes: &Lanes,
        ground: &Ground,
    ) -> Result<(Option<Repo>, Added), Refusal> {
        let (repo, found) = self.found(queue, lanes, ground)?;
        let added = match found {
            Found::Runs(ready) => {
                let Ready {
                    what,
                    before,
                    waits,
                } = ready;
                let is_reached = queue
                    .unreached(iter::once(what.owner.as_str()))
                    .map(|off| off.is_empty());
                let id = queue.start(*what)?;
                let end = match is_reached {
                    None => format!(
                        "`co run show {id}` prints its end, once the run is over.\n"
                    ),
                    Some(true) => format!(
                        "Its end comes to you as a message with each place that failed: go on with other work, or end your \
                         turn. `co run show {id}` prints it too, once the run is over.\n"
                    ),
                    Some(false) => Queue::end_unsent(id),
                };
                Added::Queued(format!("{before}run {id} {waits}. {end}"))
            }
            Found::Answered(answer) => Added::Answered(answer),
            Found::Nothing(said) => Added::Nothing(said),
            Found::Untold(untold) => return Err(Refusal::of(untold)),
        };
        Ok((repo, added))
    }

    /// What becomes of it over `ground`, before anything is queued.
    fn found(
        self,
        queue: &Queue<'_, '_>,
        lanes: &Lanes,
        ground: &Ground,
    ) -> Result<(Option<Repo>, Found), Refusal> {
        lanes.admits(&self.command)?;
        let front = self
            .front
            .as_deref()
            .map(|reason| lanes.front(reason))
            .transpose()?;
        let files = ground.files.clone();
        self.mac
            .as_deref()
            .map(|reason| lanes.stays(reason, files.repo.as_ref()))
            .transpose()?;
        // One sent back by the other machine runs in the main lane.
        let back = queue.starts(
            (files.repo.as_ref(), self.commit.is_some()),
            Lane::Main,
            lanes,
        )?;
        if matches!(back, Starts::Copy(_)) {
            files.builds(&self.command)?;
            // The hook of a push has searched its commits, and the folder may hold other files by now.
            if self.push.is_none() {
                queue.unnamed(&files, &self.command, self.commit.as_ref())?;
            }
        }
        // Each check of a push names the server by itself.
        let by_hand = self.server.is_some() && self.push.is_none();
        let server = match queue.foreign(&files.clone)? {
            Some(why) if self.mac.is_some() => {
                return Err(Refusal::new(format!("no `--mac` here: {why}")))
            }
            why => self.server.or(why),
        };
        if let Some(stranger) = ground.stranger(queue)? {
            // The owner's yes stands in the manager's own words behind `--server`.
            if !by_hand || !queue.is_manager()? {
                return Err(stranger);
            }
        }
        let lane = files.lane(&self.command);
        let asks = Asks {
            command: &self.command,
            all: self.all.as_deref(),
            of_commit: self.commit.is_some(),
        };
        let (picked, tests) = match Choice::of(&asks, &files, queue.company)? {
            Choice::Unasked => (None, String::new()),
            Choice::All(said) => (None, said),
            Choice::Some { picked, said, .. } => (Some(picked), said),
            Choice::Nothing(said) => return Ok((files.repo, Found::Nothing(said))),
            Choice::Unlisted(no_list) => {
                return Ok((files.repo, Found::Untold(Untold(no_list))));
            }
        };
        let store = queue.company.reader()?;
        // What another compiled there is of commits that the manager read, so nobody else's run meets it.
        let mut line = None;
        let mut is_managers = false;
        let owner = match &self.push {
            Some(push) => push.owner.clone(),
            None => {
                // The manager reads the commit first, and its test starts a sandbox, which none does inside a member's.
                let is_read = self.commit.is_some() && self.mac.as_deref() == Some(MACOS);
                let manager = match is_read {
                    true => queue.company.unsandboxed_manager()?,
                    false => None,
                };
                match manager {
                    Some(manager) => {
                        is_managers = true;
                        line = files.repo.as_ref().zip(files.commit.as_ref()).map(
                            |ground| Line::of(ground, GITHUB, &SteadyGit::default()),
                        );
                        manager
                    }
                    None => queue.company.caller(store)?,
                }
            }
        };
        let roster = store.roster()?;
        let role = roster
            .member(&owner)
            .map(|member| RoleKey::from(member.role.as_str()));
        let row = self.task.as_ref().zip(self.row.as_deref());
        let action = Queue::started_from((store, &roster), &owner, row);
        // The clone may stand on another branch by now than the one that its push sends.
        let pushed = self.push.as_ref().and_then(|push| push.branch.clone());
        let branch = pushed.or_else(|| files.branch());
        // It may come back from another machine, whose runs hold it there.
        let table = ServerTable::of(queue.company.build()).map_err(Refusal::of)?;
        let held = table
            .zip(files.repo.as_ref())
            .and_then(|(table, repo)| table.each().held_by(repo, &self.command));
        let mut what = What {
            owner,
            task: self.task,
            row: self.row,
            action,
            repo: files.repo,
            clone: files.clone,
            folder: files.folder,
            branch,
            commit: files.commit,
            of_commit: self.commit.is_some(),
            line,
            tree: Some(files.tree),
            lane,
            command: self.command,
            front: self.front,
            alone: front.is_some_and(|front| front.alone),
            held,
            mac: self.mac,
            server,
            public: self.public,
            github: None,
            part: front
                .filter(|front| front.alone)
                .and_then(|front| front.part),
            in_turn: None,
            carries: Vec::new(),
            carried_by: None,
            picked,
            push: self.push.map(|push| OfPush::Checks(push.run)),
            joins: None,
            adder: Adder { role },
        };
        // Its answer takes the longest, so all else goes on beside it. What fails here is told where the answer is read.
        if let Some((repo, _)) = Queue::answers(&what, lanes)
            && let Err(error) = ground.heads.begun(queue, &what, repo)
        {
            tracing::debug!(%error, "co run: GitHub's jobs are not asked for yet");
        }
        if what.of_commit
            && let Some(why) = what.no_copy()?
        {
            return Err(Refusal::new(format!("not queued: {why}")));
        }
        // Where no other machine takes the rest, a member runs it here as any other.
        let is_macos = what.mac.as_deref() == Some(MACOS) && what.push.is_none();
        if is_macos && !is_managers {
            let away = queue.starts((what.repo.as_ref(), false), Lane::Away, lanes)?;
            if matches!(away, Starts::There(_)) {
                return Err(what.asked_for(Managers::Macos)?);
            }
        }
        if queue.hosted(&what, lanes)? {
            return Err(what.asked_for(Managers::Sandbox)?);
        }
        if what.server.is_none() {
            let has = |name: &str| queue.company.var(name).is_some();
            let lacks = lanes.lacks(&what, has);
            what.server = lacks.map(|name| format!("{name} is not set on this machine"));
        }
        if let (Some(why), Some(repo)) = (&what.server, &what.repo)
            && lanes.keeps_here(repo)
        {
            return Err(Refusal::new(format!(
                "not queued: it runs on another machine alone ({why}), and `here` under `[leaves]` of `lanes.toml` keeps \
                 {repo} on this one"
            )));
        }
        if lanes.leaves(&what) {
            what.lane = Lane::Away;
            if lanes.says_here(&what) {
                what.lane = Lane::Clippy;
            }
        } else if let Some(why) = &what.server {
            return Err(Refusal::new(format!(
                "not queued: it runs on another machine alone ({why}), and none takes it: its repository needs an \
                 `away` in `lanes.toml`, and a run that goes alone stays here"
            )));
        }
        queue.stopped(&what)?;
        let lane = what.lane;
        let first = queue.starts_of(&what, lane, lanes)?;
        // A repository's own script says where its runs start: at the top of the tree.
        let starts = match first {
            Starts::Script(_) => what.clone.clone(),
            Starts::Folder | Starts::Copy(_) | Starts::There(_) | Starts::Said(_) => {
                what.clone.join(&what.folder)
            }
        };
        let copied = ![&first, &back]
            .iter()
            .any(|starts| matches!(starts, Starts::Folder));
        let keep = match (&self.commit, copied) {
            (Some(commit), _) => {
                format!("on the files of the commit {commit}; keep the clone until it ends")
            }
            (None, true) => {
                "on the files as they are now; keep the folder until it ends".to_owned()
            }
            (None, false) => "in the folder itself: change no file there before it starts, or it may not start, and keep the \
                              folder until it ends"
                .to_owned(),
        };
        let new = match lane == Lane::Away && what.push.is_none() {
            true => what.new_files()?,
            false => Vec::new(),
        };
        let untold = match new.is_empty() {
            true => String::new(),
            false => format!(
                "git does not know {} yet; it goes with the run\n",
                new.join(", ")
            ),
        };
        let goes = |what: &What| match &first {
            Starts::There(sends) => {
                sends.goes(what, SystemClock.now().into(), ground.look.clone())
            }
            _ => queue.goes(what, lanes),
        };
        let shares = lanes.shares_out(&what);
        if shares {
            what.github = Some(Host::Linux);
        }
        let mut sent = goes(&what);
        let github = match queue.github(&what, lanes, &ground.heads) {
            Ok(Some(Said::Answered(answer))) => {
                return Ok((what.repo, Found::Answered(answer)))
            }
            said => {
                // A request's own check gives the answer soon.
                if shares && matches!(said, Ok(Some(Said::Going(_)))) {
                    what.github = None;
                    sent = goes(&what);
                }
                let wait = match &said {
                    Ok(Some(Said::Unseen)) => {
                        Some("has not seen these files: commit them, push a draft pull request and go on".to_owned())
                    }
                    Ok(Some(Said::Going(run))) => Some(format!("tests them now: {run}")),
                    _ => None,
                };
                wait.map(|why| lanes.leaves_to_ci(&what, &why))
                    .transpose()
                    .map_err(|refusal| match tests.trim_end() {
                        "" => refusal,
                        tests => refusal.and(Refusal::new(tests)),
                    })?;
                Told(said).to_string()
            }
        };
        let mut shared = String::new();
        let linux = what.github.is_some();
        let goes = match sent {
            Goes::Here(why) | Goes::Not(why) if linux => {
                what.github = None;
                shared = format!("GitHub's Linux machines do not take it: {why}\n");
                goes(&what)
            }
            _ if linux => Goes::There,
            sent => sent,
        };
        let is_here =
            lane.is_here() || matches!(goes, Goes::Here(_)) && what.server.is_none();
        if is_here && let Some(lacks) = queue.lacks(&what) {
            return Err(Refusal::new(format!("not queued: {lacks}")));
        }
        let here = match goes {
            Goes::There => String::new(),
            Goes::Here(why) if what.server.is_some() => {
                format!("it waits for the other machine: {why}\n")
            }
            Goes::Here(why) => format!("it runs on this machine: {why}\n"),
            Goes::Not(why) => {
                let here = match &what.server {
                    Some(server) => {
                        format!("it runs on another machine alone ({server})")
                    }
                    None => {
                        "what only this machine answers takes `--mac <reason>`".to_owned()
                    }
                };
                return Err(Refusal::new(format!(
                    "not queued: {why}. Mend that and add it again; {here}"
                )));
            }
        };
        let repo = what.repo.clone();
        let order = match what.takes_place_there() && what.is_short() {
            true => ", where short runs go first, three for each long one,",
            false => "",
        };
        let ready = Ready {
            what: Box::new(what),
            before: format!("{tests}{github}{untold}{shared}{here}"),
            waits: format!(
                "waits in the {lane} lane{order} for {}, {keep}",
                starts.display()
            ),
        };
        Ok((repo, Found::Runs(ready)))
    }
}

impl ListArgs {
    fn run(&self, queue: &Queue<'_, '_>) -> Result<String, Refusal> {
        type Checks<'c> = &'c dyn Fn(u64) -> Result<Vec<Entry>, RunsError>;
        let now: At = SystemClock.now().into();
        let runners = Runners::readable(queue.company.build());
        let lines = |seen: &[Seen], checks: Checks<'_>| -> Result<String, Refusal> {
            let listed = |seen: &Seen| {
                let log = queue.runs.log(seen.entry.id);
                let refused = seen.kept_back(checks)?;
                let listed = Listed {
                    seen,
                    now,
                    log,
                    refused,
                    runners: &runners,
                };
                Ok(listed.to_string())
            };
            seen.iter().map(listed).collect()
        };
        if !self.ids.is_empty() {
            let named = self.ids.iter().map(|id| queue.runs.one(*id));
            let named = named.collect::<Result<Vec<_>, _>>()?;
            let mut told = lines(&named, &|push| queue.runs.checks_of(push))?;
            let open: Vec<_> = named.iter().filter(|seen| seen.state.open()).collect();
            let owners = open.iter().map(|seen| seen.entry.what.owner.as_str());
            let Some(unreached) = queue.unreached(owners) else {
                return Ok(told);
            };
            let (asked, heard): (Vec<_>, Vec<_>) = open
                .into_iter()
                .partition(|seen| unreached.contains(seen.entry.what.owner.as_str()));
            if !heard.is_empty() {
                told.push_str("A message tells the owner of a run its end: nobody asks for it here.\n");
            }
            told.extend(asked.iter().map(|seen| Queue::end_unsent(seen.entry.id)));
            return Ok(told);
        }
        let mut seen = match self.all {
            true => queue.runs.all(),
            false => queue.runs.unsettled(),
        }?;
        let parts = Parts::of(&seen);
        seen.retain(|seen| self.all || seen.state.open());
        let turns = parts.turns_there(&seen).into_iter().map(|entry| entry.id);
        let turns: BTreeMap<_, _> = turns.zip(0_usize..).collect();
        // What runs, then what waits, in the order the turns come.
        seen.sort_by_key(|seen| {
            let started = seen.entry.started.is_some();
            // A run that started keeps its number's place.
            let place = if started {
                (false, seen.entry.id)
            } else {
                parts.place(&seen.entry)
            };
            (
                !seen.state.open(),
                !started,
                turns.get(&seen.entry.id).copied(),
                place,
            )
        });
        if seen.is_empty() {
            return Ok("the queue is empty\n".to_owned());
        }
        // The list holds each check already: no file is read again for it.
        let mut checks: BTreeMap<u64, Vec<&Entry>> = BTreeMap::new();
        for entry in seen.iter().map(|seen| &seen.entry) {
            if let Some(push) = entry.check_of() {
                checks.entry(push).or_default().push(entry);
            }
        }
        lines(&seen, &|push| {
            let own = checks.get(&push).into_iter().flatten();
            Ok(own.map(|&check| check.clone()).collect())
        })
    }
}

/// A run on a line of the list.
struct Listed<'s> {
    seen: &'s Seen,
    now: At,
    log: PathBuf,
    /// What kept a push from its remote.
    refused: Option<String>,
    runners: &'s Runners,
}

impl Listed<'_> {
    /// What its file tells of its tests, once it ran; nothing where it started no test program. Where the file lacks it, the
    /// output is not read for the number: a list may hold every run there was.
    fn tests(&self) -> Option<String> {
        let State::Ended(
            End::Passed | End::Failed(_) | End::Over(_) | End::Silent(_) | End::Cut(_),
        ) = self.seen.state
        else {
            return None;
        };
        let Entry { tested, what, .. } = &self.seen.entry;
        match tested {
            Some(tested) => tested.told(),
            None => self.runners.run_by(&what.command).then(|| {
                "how many tests ran is not known here, its output may tell".to_owned()
            }),
        }
    }
}

impl fmt::Display for Listed<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Entry {
            id,
            what,
            added,
            started,
            place,
            quiet,
            shut,
            ended,
            ..
        } = &self.seen.entry;
        let shut = shut.as_ref().filter(|_| ended.is_none());
        let since = ended
            .or(*started)
            .or(shut.map(|shut| shut.at))
            .unwrap_or(*added);
        let minutes = (Timestamp::from(self.now).as_second()
            - Timestamp::from(since).as_second())
            / 60;
        let state: &dyn fmt::Display = match &self.refused {
            Some(refused) => refused,
            None => &self.seen.state,
        };
        write!(f, "{id} {state} {minutes} min")?;
        if let Some(tests) = self.tests() {
            write!(f, ", {tests}")?;
        }
        write!(f, ", {} lane", what.lane)?;
        if let Some(place) = place.filter(|place| *place > 1) {
            write!(f, ", place {place}")?;
        }
        if let Some(first) = what.carried_by {
            write!(f, ", in the job of run {first}")?;
        }
        if *quiet {
            f.write_str(", quiet")?;
        }
        if shut.is_some() {
            f.write_str(
                ", until the other machine answers another run or a new one is added",
            )?;
        }
        write!(f, ", {}", what.owner)?;
        if let Some(task) = &what.task {
            write!(f, ", {task}")?;
        }
        if let Some(reason) = &what.front {
            write!(f, ", in front: {reason}")?;
        }
        if what.alone {
            f.write_str(", alone")?;
        }
        if let Some(held) = &what.held {
            write!(f, ", holds {held}")?;
        }
        if what.command.is_empty() {
            return f.write_str("\n");
        }
        let place = what.clone.file_name().map(Path::new).unwrap_or(&what.clone);
        write!(f, ", {}", place.display())?;
        if let Some(commit) = &what.commit {
            write!(f, " at {}", commit.as_str().short_sha())?;
        }
        write!(f, ": {}", what.said())?;
        if !matches!(
            self.seen.state,
            State::Waiting | State::AtLock | State::Running | State::Ended(End::Passed)
        ) {
            write!(f, "; its output: {}", self.log.display())?;
        }
        f.write_str("\n")
    }
}

impl OutArgs {
    fn run(self, queue: &Queue<'_, '_>) -> Result<String, Refusal> {
        let caller = Caller::of(queue.company)?;
        let what = queue.runs.one(self.id)?.entry.what;
        if what.owner != caller.name && !caller.leads {
            return Err(Refusal::new(format!(
                "run {} is {}'s: they, the {} or a {:#} take it out",
                self.id,
                what.owner,
                called(MANAGER),
                called(TEAM_LEAD)
            )));
        }
        let out = Out {
            by: caller.name,
            why: self.because,
            at: SystemClock.now().into(),
        };
        let id = self.id;
        let pushed = queue.runs.commit_on_github(id)?;
        let mut said = match queue.runs.take_out_whole(id, &out)? {
            true => format!("run {id} is out\n"),
            false => format!(
                "run {id} is out, but something it started goes on and keeps its turn: end it by hand\n"
            ),
        };
        if let (Some(repo), Some(commit)) = (what.repo, pushed) {
            let github = queue.company.github();
            let runs = github.and_then(|github| Ok(github.head_runs(&repo, &commit)?));
            said.push_str(&AtGitHub { repo, commit, runs }.to_string());
        }
        Ok(said)
    }
}

impl MendArgs {
    fn run(self, queue: &Queue<'_, '_>) -> Result<String, Refusal> {
        let caller = queue.company.caller(queue.company.reader()?)?;
        let id = self.id;
        let what = queue.runs.one(id)?.entry.what;
        if what.owner != caller {
            return Err(Refusal::new(format!(
                "run {id} is {}'s, and so are the files it would change",
                what.owner
            )));
        }
        let mends = queue.runs.mends(id)?.ok_or_else(|| {
            Refusal::new(format!(
                "the compiler of run {id} offers no rewrite that it calls safe"
            ))
        })?;
        let mended = mends.apply(&what.clone, &System::default())?;
        let mut said = String::new();
        if !mended.files.is_empty() {
            said.push_str(&format!(
                "rewritten, not committed: {}; look at it with `git diff`\n",
                mended.files.join(", ")
            ));
        }
        if !mended.held.is_empty() {
            said.push_str(&format!(
                "nothing to do, they hold it already: {}\n",
                mended.held.join(", ")
            ));
        }
        if !mended.left.is_empty() {
            said.push_str(&format!(
                "not rewritten where they changed since: {}; run Clippy again for what is left\n",
                mended.left.join(", ")
            ));
        }
        Ok(said)
    }
}

/// What goes on at GitHub of a run that was taken out: its own end is none for the tests there.
struct AtGitHub {
    repo: Repo,
    /// What the run pushed.
    commit: Sha,
    /// GitHub's runs of it.
    runs: Result<Vec<ActionsRun>, Refusal>,
}

impl fmt::Display for AtGitHub {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let runs = match &self.runs {
            // It lists a run some seconds after the push.
            Ok(runs) if runs.is_empty() => {
                return writeln!(
                    f,
                    "GitHub lists no tests of its commit {} yet, and they may still begin there",
                    self.commit
                );
            }
            Ok(runs) => runs,
            Err(error) => {
                return writeln!(
                    f,
                    "GitHub did not say whether its tests go on there: {error}"
                );
            }
        };
        for run in runs.iter().filter(|run| !run.completed()) {
            let link = RunRef {
                repo: self.repo.clone(),
                id: run.id,
            };
            writeln!(
                f,
                "its tests go on at GitHub: {link}; the {} ends them: `co run stop {link}`",
                called(MANAGER)
            )?;
        }
        Ok(())
    }
}

impl HoldArgs {
    fn run(self, queue: &Queue<'_, '_>) -> Result<String, Refusal> {
        let caller = Caller::of(queue.company)?;
        if !caller.leads {
            return Err(Refusal::new(format!(
                "the {} or a {:#} holds the queue",
                called(MANAGER),
                called(TEAM_LEAD)
            )));
        }
        let front = Lanes::of(queue.company.build())?.front(&self.front)?;
        if !front.alone {
            return Err(Refusal::new(format!(
                "`{}` does not go alone in `lanes.toml`, so it holds nothing",
                self.front
            )));
        }
        let longest = front.part;
        if let (Some(span), Some(longest)) = (self.span, longest)
            && span > longest
        {
            return Err(Refusal::new(format!(
                "a hold for `{}` lasts {longest:#} at most: hold in parts, each added while the one before it runs",
                self.front
            )));
        }
        let id = queue.start(What {
            front: Some(self.because),
            alone: true,
            part: self.span.or(longest),
            ..What::of(
                caller.name,
                queue.company.main_checkout()?,
                Vec::<String>::new(),
            )
        })?;
        Ok(format!(
            "hold {id} starts once what runs now has ended; `co run out {id} --because …` ends it\n"
        ))
    }
}

impl AnewArgs {
    fn run(self, queue: &Queue<'_, '_>) -> Result<String, Refusal> {
        let company = queue.company;
        if company.unsandboxed_manager()?.is_none()
            && company.manager(company.reader()?)?.is_none()
        {
            return Err(Refusal::new(format!(
                "the {} alone says what is compiled from nothing",
                called(MANAGER)
            )));
        }
        let line = self.request.map_or(Line::Main, Line::Request);
        let of_versions = self.repo.as_str() == PROGRAM_REPOSITORY && line == Line::Main;
        let beside = match of_versions {
            true => Way::kept_builds(&queue.home.work().join(BUILDS)).into(),
            false => Vec::new(),
        };
        let went = queue.runs.compile_anew(&self.repo, line, &beside)?;
        Ok(match went.as_slice() {
            [] => "no run left anything compiled there\n".to_owned(),
            went => went
                .iter()
                .map(|folder| format!("gone: {}\n", folder.display()))
                .collect(),
        })
    }
}

impl TurnArgs {
    /// Hands the place, which this process has as its input, on to one that outlives it.
    fn starts(&self, home: &Home) -> Result<ExitCode, Refusal> {
        let program = std::env::current_exe();
        let started = program.and_then(|program| {
            let mut turn = Command::new(program);
            // rustup and the folders of programs are looked for below HOME, and a member may have one of its own.
            turn.args(["run", TURN, &self.id.to_string()])
                .env("HOME", home.path());
            turn.new_session().start_alone()
        });
        started.map_err(|error| {
            Refusal::new(format!("run {} did not start: {error}", self.id))
        })?;
        Ok(ExitCode::SUCCESS)
    }

    fn run(self, queue: &Queue<'_, '_>) -> Result<ExitCode, Refusal> {
        if self.apart {
            return self.starts(&queue.home);
        }
        let entry = queue.runs.one(self.id)?.entry;
        if let Some(target) = entry.target().cloned() {
            return queue.pushes(entry, &target);
        }
        let what = entry.what.clone();
        // A hold goes alone, so it needs no settings, and starts where they do not read.
        let (places, least, quiet, silence) = if what.command.is_empty() {
            (Places::default(), None, Quiet::default(), None)
        } else {
            let lanes = Lanes::of(queue.company.build())?;
            lanes.admits(&what.command)?;
            let quiet = lanes.quiet(PageFile::quiet(queue.company.build())?);
            (
                lanes.places(),
                lanes.programs_need_gb(),
                quiet,
                lanes.silence(&what.command),
            )
        };
        let stop = StaffHold::of(queue.company, &what)?;
        let mut programs = Programs {
            kept: KeptPrograms::of(
                &queue.home,
                &queue.company.state_dir()?,
                ShellToml::folders(queue.company.build()),
            ),
            lays: &queue.company.lays(),
            cargo_home: None,
            closed: Vec::new(),
        };
        let mut turn = Turn::take(queue.runs.clone(), entry, io::stdin())?
            .heeding(quiet)
            .ended_after(silence)
            .counted_by(Runners::readable(queue.company.build()));
        while turn.wait(places, &stop, &Changes, &SystemClock)? {
            let lanes = (!what.command.is_empty())
                .then(|| Lanes::of(queue.company.build()))
                .transpose()?;
            if let Some(lanes) = &lanes {
                match queue.github(&what, lanes, &HeadAsk::default()) {
                    Ok(Some(Said::Answered(answer))) => {
                        turn.answered(answer.to_string(), &SystemClock)?;
                        return Ok(ExitCode::SUCCESS);
                    }
                    Ok(_) => {}
                    Err(error) => {
                        tracing::warn!(%error, "co run: GitHub's answer did not read, so the command runs");
                    }
                }
            }
            if let Some(least) = least.filter(|_| turn.lane().is_here())
                && let Err(error) =
                    queue.runs.spare_programs(SystemClock.now().into(), || {
                        queue.runs.short_of(least)
                    })
            {
                tracing::warn!(%error, "co run: programs of ended runs stay");
            }
            // The other machine may have sent it back, and the toolchain may have gone while it waited.
            if turn.lane().is_here()
                && let Some(lacks) = queue.lacks(&what)
            {
                turn.unstarted(lacks, &SystemClock)?;
                return Ok(ExitCode::SUCCESS);
            }
            let starts = match &lanes {
                Some(lanes) => queue.starts_of(&what, turn.lane(), lanes)?,
                None => Starts::Folder,
            };
            if turn.lane().is_here() {
                programs.cargo_home = queue
                    .cargo_home(&what)
                    .inspect_err(|error| tracing::warn!(%error, "co run: it takes the shared CARGO_HOME"))
                    .unwrap_or_default();
                programs.closed = queue
                    .closed(&what, &programs.kept.folders)
                    .inspect_err(|error| tracing::warn!(%error, "co run: no copy of a program comes first"))
                    .unwrap_or_default();
            }
            let Some(back) = turn.run(starts, &programs, &SystemClock)? else {
                break;
            };
            turn = back;
        }
        Ok(ExitCode::SUCCESS)
    }
}

impl CliCommand for RunCommand {
    /// It writes no store, so it never waits on the caller's open items.
    fn queue(&self) -> QueueCheck {
        QueueCheck::Read
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        _checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        let queue = || Queue::of(&ctx.company);
        let said = match self {
            RunCommand::Add(args) => {
                let added = args.run(&queue()?)?;
                added.told_to(&ctx.company);
                added.to_string()
            }
            RunCommand::List(args) => args.run(&queue()?)?,
            RunCommand::Show(args) => args.run(&queue()?)?,
            RunCommand::Out(args) => args.run(&queue()?)?,
            RunCommand::Mend(args) => args.run(&queue()?)?,
            RunCommand::Hold(args) => args.run(&queue()?)?,
            RunCommand::Anew(args) => args.run(&queue()?)?,
            RunCommand::Again(args) => args.run(ctx.company.daemon()?, OnRun::Again)?,
            RunCommand::Stop(args) => args.run(ctx.company.daemon()?, OnRun::Stop)?,
            RunCommand::Hand(args) => return args.run(&ctx.company),
            RunCommand::Turn(args) => return args.run(&queue()?),
            RunCommand::Call(args) => return queue()?.call(&args),
        };
        ctx.out
            .write_all(said.as_bytes())
            .map_err(|error| Refusal::new(format!("co run: {error}")))?;
        Ok(ExitCode::SUCCESS)
    }
}
