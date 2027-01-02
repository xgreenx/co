//! What a run's file says of it.

use std::{
    collections::BTreeSet,
    ffi::OsStr,
    fmt,
    ops,
    path::{
        Path,
        PathBuf,
    },
};

use co_core::{
    At,
    CommandRunner,
    ProcessStart,
    Repo,
    RoleKey,
    Sha,
    TaskId,
};
use jiff::{
    SignedDuration,
    Timestamp,
};
use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    away::{
        Git,
        Host,
        Name,
        Stays,
    },
    cache::SlowServer,
    in_turn::InTurn,
    lanes::Lane,
    line::Line,
    picked::{
        NamesBeside,
        PickedTests,
    },
    push::{
        Cleared,
        JoinedInto,
        OfPush,
        Unsent,
    },
    report::Tested,
};

/// The version of the file.
pub(crate) const VERSION: u32 = 3;

/// The first version whose runs put short ones before long ones on another machine.
const BY_LENGTH: u32 = 2;

/// The first version whose runs put the checks of a push before those by hand on another machine.
const BY_PUSH: u32 = 3;

/// Who asks for the runs that `co` adds by itself. No session has this name.
pub const OURS: &str = "co";

/// What a run's file says of its adder beside the name.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Adder {
    /// Their role on the staff when they added it; none of who is no member.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<RoleKey>,
}

/// What was asked of the queue.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct What {
    /// Who asked: a member, or the session of whoever is none.
    pub owner: String,
    /// What else is known of them.
    #[serde(default)]
    pub adder: Adder,
    /// The task it is for.
    pub task: Option<TaskId>,
    /// The row of that task it is for, where the asker named one.
    #[serde(default)]
    pub row: Option<String>,
    /// The key of the action that its asker's chat worked on, such as `developer/review/acme/shop#7`; none where that is not
    /// known, or where the row named is another one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action: Option<String>,
    /// The repository its clone is of.
    pub repo: Option<Repo>,
    /// The clone it was asked in.
    pub clone: PathBuf,
    /// The folder within the clone it was asked in, where a repository with no script of its own runs it.
    #[serde(default)]
    pub folder: PathBuf,
    /// The clone's commit.
    pub commit: Option<Sha>,
    /// The branch that the clone stood on when it was added; none where it stood on a bare commit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    /// Whether it was asked for by that commit alone: its files then come from no other place.
    #[serde(default, skip_serializing_if = "ops::Not::not")]
    pub of_commit: bool,
    /// Whose work that commit is, where the manager asked for its run: it finds what the runs before on the same work
    /// compiled. Without it a run of a commit builds over nothing that another run left.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<Line>,
    /// Git's tree of the files to test, uncommitted ones included.
    pub tree: Option<Sha>,
    /// The words of one command; none only holds the queue.
    pub command: Vec<String>,
    /// Which runs it takes turns with.
    pub lane: Lane,
    /// Why it goes ahead of those that wait.
    pub front: Option<String>,
    /// Whether nothing runs beside it.
    pub alone: bool,
    /// What it holds while it runs on this machine, such as a port: no other run here that holds the same goes beside it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub held: Option<Name>,
    /// Why only this machine can answer it.
    pub mac: Option<String>,
    /// Why only another machine may run it: with that one silent it waits, and never takes a turn here.
    #[serde(default)]
    pub server: Option<String>,
    /// Whether whoever added it lets files that GitHub does not show yet stand on a public branch while it runs.
    #[serde(default, skip_serializing_if = "ops::Not::not")]
    pub public: bool,
    /// Which of GitHub's machines have it: it then takes no place of its lane. Where those of Linux don't take it after all,
    /// it waits for one.
    #[serde(
        default,
        deserialize_with = "Host::named",
        skip_serializing_if = "Option::is_none"
    )]
    pub github: Option<Host>,
    /// How long it may take once its turn came; without it a run goes to its end, and a hold until it is taken out.
    #[serde(default)]
    pub part: Option<SignedDuration>,
    /// The words its command gets in turn on another machine; none for a command that runs once.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub in_turn: Option<InTurn>,
    /// The tests that its command, one for every test, keeps to; none where it runs them all.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picked: Option<PickedTests>,
    /// What it is to a push of its commit; none for a run that a push has nothing to do with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub push: Option<OfPush>,
    /// The request that its push joins commits into; none for any other run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub joins: Option<JoinedInto>,
    /// Other commands on its files that its job on another machine does too. Each becomes a run of its own.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub carries: Vec<What>,
    /// The run whose job does it: it takes no turn itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub carried_by: Option<u64>,
}

impl What {
    /// Whether its owner goes on only once it is over. One that gets its words in turn is a hint beside the work: it holds
    /// none of its owner's rows, turns or messages back.
    pub fn is_awaited(&self) -> bool {
        self.in_turn.is_none()
    }

    /// `command`, which `co` itself asks for, on the files of `commit` of `repo`, which the repository at `clone` holds. Only
    /// the other machine runs it, for the reason `server`.
    pub fn ours(
        (repo, clone, commit): (&Repo, &Path, &Sha),
        command: Vec<String>,
        server: &str,
        runner: &dyn CommandRunner,
    ) -> Result<What, Stays> {
        Ok(What {
            tree: Some(Git::of(clone, runner).tree_of(commit)?),
            lane: Lane::Away,
            server: Some(server.to_owned()),
            ..What::by_itself((repo, clone, commit), command)
        })
    }

    /// Work that the process which adds it does itself, on `commit` of `repo`, which the repository at `clone` holds:
    /// `words` name it, and nothing starts them.
    pub fn by_itself(
        (repo, clone, commit): (&Repo, &Path, &Sha),
        words: Vec<String>,
    ) -> What {
        What {
            repo: Some(repo.clone()),
            commit: Some(commit.clone()),
            ..What::of(OURS, clone, words)
        }
    }

    /// `command`, which `owner` asks for in the clone at `clone`, with nothing else said of it.
    pub fn of(
        owner: impl Into<String>,
        clone: impl Into<PathBuf>,
        command: impl IntoIterator<Item: Into<String>>,
    ) -> What {
        What {
            owner: owner.into(),
            adder: Adder::default(),
            task: None,
            row: None,
            action: None,
            repo: None,
            clone: clone.into(),
            folder: PathBuf::new(),
            commit: None,
            branch: None,
            of_commit: false,
            line: None,
            tree: None,
            command: command.into_iter().map(Into::into).collect(),
            lane: Lane::Main,
            front: None,
            alone: false,
            held: None,
            mac: None,
            server: None,
            public: false,
            github: None,
            part: None,
            in_turn: None,
            carries: Vec::new(),
            carried_by: None,
            picked: None,
            push: None,
            joins: None,
        }
    }

    /// The words that a machine starts, with the tests that it keeps to.
    pub(crate) fn words(&self) -> Result<Vec<String>, NamesBeside> {
        let mut words = self.command.clone();
        if let Some(picked) = &self.picked {
            words.extend(picked.words()?);
        }
        Ok(words)
    }

    /// The same with the names of its tests beside.
    pub(crate) fn apart(&self) -> What {
        What {
            picked: self.picked.as_ref().map(PickedTests::apart),
            ..self.clone()
        }
    }

    /// Its command as a reader sees it, with how many of the tests it runs.
    pub fn said(&self) -> String {
        let command = self.command.join(" ");
        match &self.picked {
            Some(picked) => format!("{command} ({picked})"),
            None => command,
        }
    }

    /// Whether it is a few named tests, or the check of one crate: on another machine such a one goes before the long ones.
    pub fn is_short(&self) -> bool {
        Lane::of(&self.command) == Lane::Short && self.carries.iter().all(What::is_short)
    }

    /// The run whose job does all of `checks`, one after another; none where there are none.
    pub fn one_job(checks: Vec<What>) -> Option<What> {
        let mut checks = checks.into_iter();
        let first = checks.next()?;
        Some(What {
            carries: checks.collect(),
            ..first
        })
    }

    /// Whether it needs one of the places of the other machine. A push does its own work here: its checks take places, one
    /// for each job.
    pub fn takes_place_there(&self) -> bool {
        let waits_alone = matches!(self.push, Some(OfPush::Sends(_)));
        self.lane == Lane::Away
            && self.github.is_none()
            && self.carried_by.is_none()
            && !waits_alone
    }

    /// The repository and the branch whose folder on the other machine it runs in; none where GitHub first says which branch its
    /// commit is of.
    pub(crate) fn folder_there(&self) -> Option<(&Repo, &str)> {
        let branch = self.branch.as_deref().filter(|_| !self.of_commit)?;
        Some((self.repo.as_ref()?, branch))
    }

    /// Whether it builds programs to be started.
    pub(crate) fn builds(&self) -> bool {
        self.command
            .starts_with(&["cargo".to_owned(), "build".to_owned()])
    }
}

/// A run, as its file tells of it. The file tells and never commands: the process runs what it was started with.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    /// The version of the file.
    pub v: u32,
    /// Its number, in the order runs were added.
    pub id: u64,
    /// What was asked.
    #[serde(flatten)]
    pub what: What,
    /// When it was added.
    pub added: At,
    /// How many of the long runs added before it may still wait on another machine when its turn there comes. None for a long
    /// one, before which short ones go; one that came back waits for no long one, since no short one counted it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub passes: Option<usize>,
    /// Its process, which leads the group of all it starts.
    pub process: Option<ProcessStart>,
    /// When its turn came.
    pub started: Option<At>,
    /// Which of its lane's places it took then, from 1 on.
    #[serde(default)]
    pub place: Option<usize>,
    /// Whether it went quietly then: by itself, with one job.
    #[serde(default)]
    pub quiet: bool,
    /// The server of the compiler's cache that it passed by, which would have compiled on the slow cores.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slow_server: Option<SlowServer>,
    /// The packages of others that it compiled though a build before it at its place had compiled them just so.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub compiled_anew: BTreeSet<String>,
    /// Its last try on another machine that ran nothing of it, while it waits for that machine to answer somebody.
    #[serde(default)]
    pub shut: Option<Shut>,
    /// How many tries in a row the other machine began and gave no end of.
    #[serde(default)]
    pub losses: u8,
    /// How many tries in a row the program that signs in to GitHub failed at.
    #[serde(default)]
    pub unsigned: u8,
    /// What lets its commit go to the remote, once a push knows it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cleared: Option<Cleared>,
    /// Why its push sent nothing, once that is known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unsent: Option<Unsent>,
    /// When it ended.
    pub ended: Option<At>,
    /// How it ended.
    pub end: Option<End>,
    /// What is known of its tests, once it ended: as another machine told it, else as its output does. None where its command
    /// runs none, and for a run whose process did not write it down.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tested: Option<Tested>,
    /// What its owner reads of its end, where the run says that itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tells: Option<String>,
    /// What the checks of a push found, beside what it tells of its end.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finds: Option<String>,
}

impl Entry {
    /// What a message says of its end, where the run says that itself: how it ended, then what was found.
    pub fn message(&self) -> Option<String> {
        let tells = self.tells.as_deref()?;
        let parts = [Some(tells), self.finds.as_deref()];
        Some(parts.into_iter().flatten().collect::<Vec<_>>().join("\n\n"))
    }

    /// What its checks found past `shown`, which a terminal has already; all of it where that is no beginning of it.
    pub fn found_since(&self, shown: &str) -> Option<&str> {
        let finds = self.finds.as_deref()?;
        let rest = finds.strip_prefix(shown).unwrap_or(finds).trim_start();
        Some(rest).filter(|rest| !rest.is_empty())
    }

    /// The same as a terminal shows it that has `shown` of what was found: its last line is read first.
    pub fn printed(&self, shown: &str) -> Option<String> {
        let tells = self.tells.as_deref()?;
        let parts = [self.found_since(shown), Some(tells)];
        Some(parts.into_iter().flatten().collect::<Vec<_>>().join("\n\n"))
    }

    /// Whether its process puts short runs before long ones. A process keeps the program that it began with, so one of an
    /// earlier version may wait beside it. While one does, no short run lets a long one go first: that one would wait for it
    /// while it waits for that one.
    pub(crate) fn goes_by_length(&self) -> bool {
        self.v >= BY_LENGTH
    }

    /// Whether it takes the next free place on another machine: a push waits for it. One whose process is of an earlier version
    /// may wait for a run by hand, which would wait for it, so it keeps the order of that version.
    pub(crate) fn takes_next_place(&self) -> bool {
        self.v >= BY_PUSH && self.check_of().is_some()
    }

    /// Whether short runs go before it on another machine.
    pub(crate) fn is_long(&self) -> bool {
        self.passes.is_none() && self.what.is_awaited() && !self.takes_next_place()
    }

    /// How long it took, where it is one of `what` that went its usual way to an end of its own. The names of `what` lie beside.
    pub(crate) fn took_as(&self, what: &What) -> Option<SignedDuration> {
        let own = &self.what;
        let same = own.command == what.command
            && own.lane == what.lane
            && own.repo == what.repo
            && own.picked.as_ref().map(PickedTests::apart) == what.picked;
        let ended = matches!(self.end, Some(End::Passed | End::Failed(_)));
        if !same || !ended || self.quiet {
            return None;
        }
        Some(Timestamp::from(self.ended?).duration_since(self.started?.into()))
    }
}

/// A try on another machine that was closed, silent or lost.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shut {
    /// When it ended.
    pub at: At,
    /// The number of the last run that was added by then.
    pub newest: u64,
    /// The others that were there or on their way since it began.
    pub others: Vec<u64>,
}

/// How a run ended.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum End {
    /// Its command exited 0.
    Passed,
    /// Its command exited with this code; none for a signal.
    Failed(Option<i32>),
    /// The clone's files changed before its turn, and its repository's runs start in the clone itself.
    Moved,
    /// Its command did not start, for this reason.
    Unstarted(String),
    /// Its repository's script found that nothing may run now, such as on a full disk; its output says why.
    Refused,
    /// GitHub had tested its commit when its turn came, and said this.
    Answered(String),
    /// A hold reached its time.
    Released,
    /// It went alone and took longer than this, so it was ended.
    Over(SignedDuration),
    /// It said nothing for this long, so it was ended.
    Silent(SignedDuration),
    /// The other machine ended it at this limit of its own.
    Cut(Limit),
}

/// What a run may take of the other machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Limit {
    /// Its memory.
    Memory,
    /// Its time.
    Time,
}

impl fmt::Display for Limit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Limit::Memory => "ended by the other machine, whose memory it used up",
            Limit::Time => {
                "ended by the other machine, at the longest time that a run may take there"
            }
        })
    }
}

impl End {
    /// That of a run whose `program` is not there: `folder` is where it runs, and `path` the PATH it was looked for on.
    pub(crate) fn not_there(program: &str, folder: Option<&Path>, path: &OsStr) -> End {
        End::Unstarted(match folder {
            Some(folder) if !folder.is_dir() => {
                format!("the folder it runs in, {}, is not there", folder.display())
            }
            _ if program.contains('/') => format!("`{program}` is not there"),
            _ => format!(
                "`{program}` is not on the daemon's PATH, {}",
                path.to_string_lossy()
            ),
        })
    }

    /// Whether it ran and failed: one that said nothing for too long, or went on past its time, too.
    pub fn failed(&self) -> bool {
        match self {
            End::Failed(_) | End::Over(_) | End::Silent(_) | End::Cut(_) => true,
            End::Passed
            | End::Moved
            | End::Unstarted(_)
            | End::Refused
            | End::Answered(_)
            | End::Released => false,
        }
    }
}

impl fmt::Display for End {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            End::Passed => f.write_str("passed"),
            End::Failed(Some(code)) => write!(f, "failed, exit code {code}"),
            End::Failed(None) => f.write_str("failed, ended by a signal"),
            End::Moved => {
                f.write_str("not run: the clone's files changed before its turn")
            }
            End::Unstarted(why) => write!(f, "not run: {why}"),
            End::Refused => {
                f.write_str("not run: its script refused, and its output says why")
            }
            End::Answered(answer) => write!(f, "not run: {answer}"),
            End::Released => f.write_str("released"),
            End::Over(part) => write!(
                f,
                "ended after {part:#}, the longest that a run may go alone: split it, and others run between the parts"
            ),
            End::Silent(after) => write!(f, "ended: it said nothing for {after:#}"),
            End::Cut(limit) => limit.fmt(f),
        }
    }
}

/// Who took a run out, and why.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Out {
    /// Who.
    pub by: String,
    /// Why.
    pub why: String,
    /// When.
    pub at: At,
}

/// Where a run stands, from its file and its locks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum State {
    /// Its process waits for its turn.
    Waiting,
    /// Its turn has come, and its repository's script waits for a lock of its own.
    AtLock,
    /// Its turn has come.
    Running,
    /// It ended by itself.
    Ended(End),
    /// Somebody took it out; `building` while its process, or what it started, runs on.
    Out {
        /// Who, and why.
        out: Out,
        /// Whether it runs on.
        building: bool,
    },
    /// Its process ended without a word; `building` while what it started runs on.
    Died {
        /// Whether its command runs on.
        building: bool,
    },
}

impl State {
    /// Whether it still takes a place in the queue.
    pub fn open(&self) -> bool {
        matches!(
            self,
            State::Waiting
                | State::AtLock
                | State::Running
                | State::Out { building: true, .. }
                | State::Died { building: true }
        )
    }
}

impl fmt::Display for State {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            State::Waiting => f.write_str("waiting"),
            State::AtLock => f.write_str("waiting at its lane's lock"),
            State::Running => f.write_str("running"),
            State::Ended(end) => end.fmt(f),
            State::Out { out, building } => {
                write!(f, "taken out by {}: {}", out.by, out.why)?;
                f.write_str(if *building { "; it runs on" } else { "" })
            }
            State::Died { building: true } => {
                f.write_str("died, and its command runs on")
            }
            State::Died { building: false } => f.write_str("died"),
        }
    }
}
