//! The record of what each test ran, at a commit of the main branch of each repository in work: a run on the other machine
//! makes it, which the duty here adds to the queue, and it comes back as the last lines of that run's output.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    io,
    path::PathBuf,
    sync::Arc,
    time::Duration,
};

use co_callers::{
    Look,
    MainBranch,
    Record,
    Recorded,
    SentError,
    Shelf,
    ShelfError,
};
use co_core::{
    Build,
    ConfigError,
    Repo,
    Sha,
    System,
};
use co_github::Mirrors;
use co_run::{
    End,
    GRACE,
    Lanes,
    OURS,
    Out,
    Renewal,
    Runs,
    RunsError,
    State,
    Stays,
    What,
};
use jiff::{
    SignedDuration,
    Timestamp,
};
use serde::{
    Deserialize,
    Serialize,
};
use thiserror::Error;

use crate::{
    duty::{
        Duty,
        Tell,
    },
    standings::OpenRequests,
};

/// The program that makes a record, with the commit as its one word.
const PROGRAM: &str = "co-recorder";
/// Why no other machine than that one runs it.
const SERVER: &str = "it records what each test runs, by counters that Linux alone has";
/// How often the queue is looked at while a recording goes on, which gives way to whoever waits.
const LOOKS: SignedDuration = SignedDuration::from_secs(10);
/// How long a repository rests after a recording that did not run; after one that gave no record, as long as a record stands.
const AGAIN: SignedDuration = SignedDuration::from_hours(1);

/// Tells which repositories are in work.
pub trait InWork: Send + Sync {
    /// Those with an open request.
    fn repositories(&self) -> BTreeSet<Repo>;
}

impl InWork for OpenRequests {
    fn repositories(&self) -> BTreeSet<Repo> {
        self.told().repositories()
    }
}

/// Adds runs to the queue.
pub trait Adds: Send + Sync {
    /// Adds `what` at `now`, starts the process that waits for its turn, and gives its number.
    fn add(&self, what: What, now: Timestamp) -> Result<u64, AddError>;
}

/// Why a run was not added.
#[derive(Debug, Error)]
pub enum AddError {
    /// The queue did not take it.
    #[error(transparent)]
    Runs(#[from] RunsError),
    /// Its process did not start.
    #[error("the process of a recording did not start: {0}")]
    Process(#[from] io::Error),
}

/// The duty. One recording goes at a time.
pub struct Recordings {
    /// The folder below which the indexes and the records are kept.
    pub state: PathBuf,
    /// The folder of the copies that hold the commits of each main branch.
    pub copies: PathBuf,
    /// Holds the settings of the queue.
    pub build: Build,
    /// Tells where records are of use.
    pub work: Arc<dyn InWork>,
    /// The queue.
    pub runs: Runs,
    /// Adds to it.
    pub adds: Arc<dyn Adds>,
    /// Whether a recording goes on.
    pub is_under_way: bool,
    /// The repositories whose machine the settings do not let run the program, each named in the log once.
    pub lacking: BTreeSet<Repo>,
    /// The last look at the records of each repository.
    pub looks: BTreeMap<Repo, Look>,
}

/// What the duty keeps.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Kept {
    /// The recording that goes on.
    #[serde(default)]
    pub under_way: Option<Recording>,
    /// How the last recordings of each repository went.
    #[serde(default)]
    pub before: BTreeMap<Repo, Before>,
}

/// A recording that goes on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Recording {
    /// The number of its run.
    pub run: u64,
    /// The repository.
    pub repo: Repo,
    /// The commit.
    pub commit: Sha,
    /// Whether it goes to its end, whoever waits.
    pub stays: bool,
}

/// How the last recordings of a repository went.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Before {
    /// The commit that gave no record: it is not tried again.
    #[serde(default)]
    pub gave_none: Option<Sha>,
    /// When the last one began that went to its end, whoever waited.
    #[serde(default)]
    pub stayed: Option<Timestamp>,
    /// Until when the repository rests, since its last run gave no record: the next one would mostly give none either, such as
    /// where the machine lacks a program.
    #[serde(default)]
    pub rests: Option<Timestamp>,
}

/// Why no record came.
#[derive(Debug, Error)]
pub enum RecordingsError {
    /// The settings do not read.
    #[error(transparent)]
    Settings(#[from] ConfigError),
    /// The queue did not answer.
    #[error(transparent)]
    Runs(#[from] RunsError),
    /// The records do not read, or one was not kept.
    #[error(transparent)]
    Shelf(#[from] ShelfError),
    /// Git did not name the files of a commit.
    #[error(transparent)]
    Files(#[from] Stays),
    /// The run was not added.
    #[error(transparent)]
    Add(#[from] AddError),
}

/// How a recording came to its end.
enum Came {
    /// With a record.
    Whole(Box<Record>),
    /// Its commit gives none: why.
    None(String),
    /// It never ran, or was stopped: why.
    NotRun(String),
}

/// A recording that is due.
struct Due {
    commit: Sha,
    stays: bool,
}

impl Before {
    /// The recording that `recorded` calls for at `now`.
    fn due(&self, recorded: Recorded, renewal: Renewal, now: Timestamp) -> Option<Due> {
        let commit = recorded.listed?;
        let is_past = |at: Timestamp| at + renewal.after <= now;
        let last = recorded.last;
        let is_out = last.as_ref().is_some_and(|last| last.commit == commit)
            || self.gave_none.as_ref() == Some(&commit)
            || self.rests.is_some_and(|until| until > now);
        if is_out {
            return None;
        }
        // One whose moment does not read is made anew.
        let written = last
            .as_ref()
            .and_then(|last| Timestamp::try_from(last.written).ok());
        let is_old = written.is_none_or(is_past);
        let is_far = last.is_some_and(|last| last.behind > renewal.commits);
        (is_old || is_far).then(|| Due {
            commit,
            stays: is_old && self.stayed.is_none_or(is_past),
        })
    }
}

impl Recording {
    fn command(commit: &Sha) -> Vec<String> {
        vec![PROGRAM.to_owned(), commit.to_string()]
    }

    /// How it came to its end, by where its run stands in `runs`; none while it goes on.
    fn came(&self, runs: &Runs) -> Result<Option<Came>, RunsError> {
        let state = match runs.one(self.run) {
            Ok(seen) => seen.state,
            Err(error) => return Ok(Some(Came::NotRun(error.to_string()))),
        };
        Ok(Some(match state {
            State::Waiting | State::AtLock | State::Running => return Ok(None),
            State::Ended(End::Passed) => {
                match Record::in_output(&runs.output(self.run)?, &self.commit) {
                    Ok(Some(record)) => Came::Whole(Box::new(record)),
                    Ok(None) => {
                        Came::None("its output holds no record of this form".to_owned())
                    }
                    Err(error) => Came::refused(&error),
                }
            }
            State::Ended(end @ (End::Failed(_) | End::Over(_) | End::Silent(_))) => {
                Came::None(end.to_string())
            }
            state @ (State::Ended(_) | State::Out { .. } | State::Died { .. }) => {
                Came::NotRun(state.to_string())
            }
        }))
    }
}

impl Came {
    fn refused(why: &SentError) -> Came {
        Came::None(why.to_string())
    }
}

impl Duty for Recordings {
    const NAME: &'static str = "recordings";
    const EVERY: Duration = Duration::from_secs(60);
    type Told = Kept;
    type Error = RecordingsError;

    fn next(&self, now: Timestamp) -> Option<Timestamp> {
        self.is_under_way.then(|| now + LOOKS)
    }

    fn pass(
        &mut self,
        kept: &mut Kept,
        now: Timestamp,
    ) -> Result<Vec<Tell>, RecordingsError> {
        self.is_under_way = false;
        let lanes = Lanes::of(&self.build)?;
        if let Some(recording) = kept.under_way.clone() {
            self.follow(recording, kept, &lanes, now)?;
        }
        self.tell_lacking(&lanes);
        if kept.under_way.is_none() {
            kept.under_way = self.start(&mut kept.before, &lanes, now)?;
        }
        self.is_under_way = kept.under_way.is_some();
        Ok(Vec::new())
    }
}

impl Recordings {
    /// Looks at `recording`: it goes on, ends, or gives way.
    fn follow(
        &self,
        recording: Recording,
        kept: &mut Kept,
        lanes: &Lanes,
        now: Timestamp,
    ) -> Result<(), RecordingsError> {
        let Recording { run, repo, .. } = &recording;
        let Some(came) = recording.came(&self.runs)? else {
            if !recording.stays && self.is_crowded(lanes)? {
                let out = Out {
                    by: OURS.to_owned(),
                    why: "a run waits for a place, and this one begins anew later"
                        .to_owned(),
                    at: now.into(),
                };
                self.runs.take_out(*run, &out, GRACE)?;
                kept.under_way = None;
            }
            return Ok(());
        };
        let before = kept.before.entry(repo.clone()).or_default();
        match came {
            Came::Whole(record) => {
                Shelf::of(&self.state, repo).keep_record(&record)?;
                before.gave_none = None;
            }
            Came::None(why) => {
                let commit = &recording.commit;
                tracing::warn!(%repo, %commit, run, why, "no record of what each test runs; a later commit of main is tried in a while");
                before.gave_none = Some(recording.commit);
                before.rests = Some(now + lanes.renewal().after);
            }
            Came::NotRun(why) => {
                tracing::warn!(%repo, run, why, "a recording did not run, and is added again in an hour");
                before.rests = Some(now + AGAIN);
                before.stayed.take_if(|_| recording.stays);
            }
        }
        kept.under_way = None;
        Ok(())
    }

    /// Names each repository whose runs leave for a machine that has no such program: nothing is recorded there.
    fn tell_lacking(&mut self, lanes: &Lanes) {
        let lacks = |repo: &Repo| {
            lanes.sends(repo).is_some()
                && !lanes.sends_command(repo, &[PROGRAM.to_owned()])
        };
        let lacking: BTreeSet<Repo> =
            self.work.repositories().into_iter().filter(lacks).collect();
        for repo in lacking.difference(&self.lacking) {
            tracing::warn!(%repo, "what each test runs is not recorded: the server has no `{PROGRAM}` by `programs` under `[leaves]` of lanes.toml");
        }
        self.lacking = lacking;
    }

    /// Adds the first recording that is due.
    fn start(
        &mut self,
        before: &mut BTreeMap<Repo, Before>,
        lanes: &Lanes,
        now: Timestamp,
    ) -> Result<Option<Recording>, RecordingsError> {
        let mut quiet = None;
        for repo in self.work.repositories() {
            if !lanes.sends_command(&repo, &[PROGRAM.to_owned()]) {
                continue;
            }
            let shelf = Shelf::of(&self.state, &repo);
            let Some(MainBranch::At(main)) = shelf.main()? else {
                continue;
            };
            let copy = Mirrors::git_dir(&self.copies, &repo);
            let last = self.looks.remove(&repo);
            let look = shelf.recorded(&copy, &main, last, &System::default())?;
            let recorded = look.recorded.clone();
            self.looks.insert(repo.clone(), look);
            let before = before.entry(repo.clone()).or_default();
            let Some(Due { commit, stays }) = before.due(recorded, lanes.renewal(), now)
            else {
                continue;
            };
            if !stays {
                let is_quiet = match quiet {
                    Some(quiet) => quiet,
                    None => *quiet.insert(self.waiting()? == 0),
                };
                if !is_quiet {
                    continue;
                }
            }
            let command = Recording::command(&commit);
            let run = match self.added(&repo, &command)? {
                Some(run) => run,
                None => {
                    let whose = (&repo, copy.as_path(), &commit);
                    let what = What::ours(whose, command, SERVER, &System::default())?;
                    self.adds.add(what, now)?
                }
            };
            if stays {
                before.stayed = Some(now);
            }
            return Ok(Some(Recording {
                run,
                repo,
                commit,
                stays,
            }));
        }
        Ok(None)
    }

    /// The open run of `command` in `repo` that a daemon before this one added, and ended before it was kept.
    fn added(&self, repo: &Repo, command: &[String]) -> Result<Option<u64>, RunsError> {
        let open = self.runs.unsettled()?;
        let ours = open.iter().find(|seen| {
            let what = &seen.entry.what;
            what.owner == OURS
                && what.repo.as_ref() == Some(repo)
                && what.command == command
                && matches!(seen.state, State::Waiting | State::AtLock | State::Running)
        });
        Ok(ours.map(|seen| seen.entry.id))
    }

    /// Whether a run waits for a place on the other machine while all of them are taken: with one free it begins by itself.
    fn is_crowded(&self, lanes: &Lanes) -> Result<bool, RunsError> {
        let on_it = |state: &State| matches!(state, State::AtLock | State::Running);
        let seen = self.runs.unsettled()?;
        let taken = seen
            .iter()
            .filter(|seen| on_it(&seen.state) && seen.entry.what.takes_place_there());
        Ok(taken.count() >= lanes.places().away.get() && self.waiting()? > 0)
    }

    /// How many runs of members wait for a place on the other machine.
    fn waiting(&self) -> Result<usize, RunsError> {
        let seen = self.runs.unsettled()?;
        let waits = seen.iter().filter(|seen| {
            let what = &seen.entry.what;
            seen.state == State::Waiting && what.takes_place_there() && what.owner != OURS
        });
        Ok(waits.count())
    }
}
