//! A run's own process: it waits for its turn, runs its command and records how that ended.

use std::{
    collections::BTreeSet,
    env,
    ffi::{
        OsStr,
        OsString,
    },
    fs,
    fs::File,
    io::{
        self,
        Write,
    },
    mem,
    num::NonZeroUsize,
    os::fd::AsFd,
    path::{
        Path,
        PathBuf,
    },
    process::{
        Child,
        Command,
        Stdio,
    },
    sync::mpsc::{
        self,
        Receiver,
        Sender,
    },
    thread,
    time::{
        Duration,
        Instant,
    },
};

use co_core::{
    At,
    Clock,
    Env,
    Exited,
    Pid,
    Refusal,
    Refuses,
    StartsAlone as _,
};

use crate::builds::PastBuilds as _;
use jiff::SignedDuration;
use rustix::process::{
    Signal,
    getpgrp,
    kill_process_group,
};
use signal_hook::{
    consts::SIGTERM,
    iterator::Signals,
};

use crate::{
    away::{
        Came,
        Sends,
        Sent,
        Stays,
    },
    cache::{
        CachePort,
        PORT,
    },
    copies::Copies,
    entry::{
        End,
        Entry,
        Out,
        What,
    },
    first::{
        ForMacos as _,
        Programs,
        TOOLCHAIN,
    },
    lanes::{
        Lane,
        Places,
    },
    programs::NAMED,
    push::{
        Cleared,
        Unsent,
    },
    quiet::Quiet,
    report::Tested,
    runners::Runners,
    runs::{
        GRACE,
        Over,
        Runs,
        RunsError,
        Standing,
    },
    tree::Files,
};

/// The exit code by which a repository's script says that it ran nothing: sysexits' `EX_TEMPFAIL`.
pub(crate) const NOT_NOW: i32 = 75;

/// The exit code by which the script of another machine says that this run may never go there: sysexits' `EX_NOPERM`.
pub(crate) const NEVER: i32 = 77;

/// How many tries in a row may be lost on another machine before the run ends: that machine answers, so the next one ends as
/// they did.
const LOSSES: u8 = 3;

/// How often a run's output is looked at in the time it may say nothing.
const LOOKS: u32 = 10;

/// The variable that tells a repository's script which of its lane's places the run has.
const PLACE: &str = "CO_RUN_PLACE";

/// The variable that names a repository's script the file it makes while it waits for a lock of its own.
const WAITS: &str = "CO_RUN_WAITS";

/// The owner's stop of all work, which holds the queue too.
pub trait Stop {
    /// Whether it holds. One that cannot be read holds.
    fn holds(&self) -> bool;
    /// Waits until it may have been lifted.
    fn lifted(&self) -> Result<(), Refusal>;
    /// Who takes the run out at its turn, and why: a stop that holds the run's row but not every turn.
    fn takes_out(&self) -> Option<Out>;
}

/// Hears of the changes in a folder.
pub trait Follow {
    /// Waits until `come` holds, asked once `folder` is followed and again after each change in it.
    fn until(
        &self,
        folder: &Path,
        come: impl Fn() -> Result<bool, RunsError>,
    ) -> Result<(), Refusal>;
}

/// The ends of the runs a waiting one is behind. Each is waited for in a thread of its own, which ends with the process.
struct Ends {
    runs: Runs,
    told: Sender<(u64, Result<(), RunsError>)>,
    heard: Receiver<(u64, Result<(), RunsError>)>,
    watched: BTreeSet<u64>,
}

impl Ends {
    fn of(runs: Runs) -> Ends {
        let (told, heard) = mpsc::channel();
        Ends {
            runs,
            told,
            heard,
            watched: BTreeSet::new(),
        }
    }

    /// Waits until one of `ahead` is gone from its lane. The end of another one, watched for an earlier look, is passed over.
    fn next(&mut self, ahead: &[(u64, Lane)]) -> Result<(), TurnError> {
        for &(id, lane) in ahead {
            if self.watched.insert(id) {
                let (told, runs) = (self.told.clone(), self.runs.clone());
                thread::spawn(move || told.send((id, runs.gone(id, lane))));
            }
        }
        // This value holds a sender itself, so an end always comes.
        while let Ok((id, gone)) = self.heard.recv() {
            self.watched.remove(&id);
            if ahead.iter().any(|(watched, _)| *watched == id) {
                return Ok(gone?);
            }
        }
        Ok(())
    }
}

/// Why a run's process gave up.
#[derive(Debug, thiserror::Error)]
pub enum TurnError {
    /// The queue's folder.
    #[error(transparent)]
    Runs(#[from] RunsError),
    /// Its place was not handed to it.
    #[error("run {0} has no place here: `co run add` starts it")]
    NoPlace(u64),
    /// Its lock.
    #[error("the run's lock: {0}")]
    Lock(io::Error),
    /// What it started past its time lives on.
    #[error("what the run started goes on past its time: {0}")]
    Left(io::Error),
    /// The stop's end, or the other machine's answer, cannot be heard.
    #[error("{0}")]
    Unheard(Refusal),
}

impl Refuses for TurnError {}

/// Where a run's command starts.
pub enum Starts<'a> {
    /// In the folder of the clone it was asked in, while the files there are those of the run.
    Folder,
    /// Where this script of its repository has it start.
    Script(PathBuf),
    /// Over a copy of the files.
    Copy(Box<Copies>),
    /// On another machine.
    There(Box<Sends<'a>>),
    /// Nowhere: this says what it would find.
    Said(Box<dyn SaysClippy + 'a>),
}

/// Says what Clippy finds in a commit without a run of it.
pub trait SaysClippy {
    /// What it finds in that of `what`, once each place is in `log`; else why it says nothing of it.
    fn said(&self, what: &What, log: &mut dyn Write) -> Result<Said, Refusal>;
}

/// What Clippy finds in a commit.
#[derive(Debug)]
pub struct Said {
    /// Whether that is nothing.
    pub is_clean: bool,
    /// The [rewrites](crate::Offers::patch_of) that the compiler offers; none where it offers none.
    pub patch: Option<String>,
}

/// A run in its own process. Its file is written from here alone, so an edit of the file changes nothing it does.
#[derive(Debug)]
pub struct Turn {
    runs: Runs,
    entry: Entry,
    lock: File,
    /// Held from its turn on, then by what it starts. Never unlocked: that would free the place under what the command
    /// left behind.
    build: Option<File>,
    quiet: Quiet,
    /// How long its command may say nothing.
    silence: Option<SignedDuration>,
    /// Tell how many tests ran, by its output.
    runners: Runners,
    /// The runs that its job does too.
    carried: Vec<Carried>,
}

/// A run that the job of another does.
#[derive(Debug)]
struct Carried {
    turn: Turn,
    log: File,
    /// How it ended; none before.
    end: Option<End>,
}

impl Turn {
    /// Takes the place that [`Place::hand_to`](crate::Place::hand_to) gave this process: `place` is its lock.
    pub fn take(runs: Runs, entry: Entry, place: impl AsFd) -> Result<Turn, TurnError> {
        let lock = File::from(
            place
                .as_fd()
                .try_clone_to_owned()
                .map_err(TurnError::Lock)?,
        );
        if !runs.is_place(entry.id, &lock)? || lock.try_lock().is_err() {
            return Err(TurnError::NoPlace(entry.id));
        }
        let entry = runs.named(entry)?;
        let process = Pid::own().read().map(|process| process.start());
        let turn = Turn {
            runs,
            entry: Entry { process, ..entry },
            lock,
            build: None,
            quiet: Quiet::default(),
            silence: None,
            runners: Runners::default(),
            carried: Vec::new(),
        };
        turn.runs.write(&turn.entry)?;
        turn.carrying()
    }

    /// The same, with a run in the queue for each command that it carries.
    fn carrying(mut self) -> Result<Turn, TurnError> {
        for what in self.entry.what.carries.clone() {
            let what = What {
                carried_by: Some(self.entry.id),
                ..what
            };
            let place = self.runs.add(what, self.entry.added)?;
            let (turn, log) = place.taken(&self.runs)?;
            self.carried.push(Carried {
                turn,
                log,
                end: None,
            });
        }
        Ok(self)
    }

    /// The same, going quietly where `quiet` holds when its turn comes.
    pub fn heeding(self, quiet: Quiet) -> Turn {
        Turn { quiet, ..self }
    }

    /// The same, ended once its command says nothing for `silence`. A quiet run is not: it works slowly.
    pub fn ended_after(self, silence: Option<SignedDuration>) -> Turn {
        Turn { silence, ..self }
    }

    /// The same, whose tests `runners` count.
    pub fn counted_by(self, runners: Runners) -> Turn {
        Turn { runners, ..self }
    }

    /// The lane it takes its turn in.
    pub fn lane(&self) -> Lane {
        self.entry.what.lane
    }

    /// Waits for the run's turn: until its lane has one of its `places` for it and no stop holds. False when somebody
    /// took it out meanwhile. A run for another machine alone, which that one did not start, first waits until it may
    /// answer.
    pub fn wait(
        &mut self,
        places: Places,
        stop: &impl Stop,
        news: &impl Follow,
        clock: &impl Clock,
    ) -> Result<bool, TurnError> {
        if let Some(shut) = self.entry.shut.take() {
            news.until(self.runs.folder(), || self.runs.answers(&shut))
                .map_err(TurnError::Unheard)?;
            self.runs.write(&self.entry)?;
        }
        let places = places.of(self.lane());
        let mut ends = Ends::of(self.runs.clone());
        let mut over = Over::default();
        loop {
            if let Some(out) = self.runs.taken_out(self.entry.id)? {
                self.goes_out(&out)?;
                return Ok(false);
            }
            if let Standing::Behind(ahead) = self.standing(places, &mut over)? {
                ends.next(&ahead)?;
                continue;
            }
            if stop.holds() {
                stop.lifted().map_err(TurnError::Unheard)?;
                continue;
            }
            let order = self.runs.order()?;
            let place = match self.standing(places, &mut over)? {
                Standing::Behind(_) => continue,
                Standing::First(place) => Some(place),
                Standing::Aside => None,
            };
            if !stop.holds() && self.runs.taken_out(self.entry.id)?.is_none() {
                if let Some(out) = stop.takes_out() {
                    self.goes_out(&out)?;
                    return Ok(false);
                }
                self.build = Some(self.runs.build(self.entry.id)?);
                self.entry.place = place;
                self.starts(Some(clock.now().into()))?;
                return Ok(true);
            }
            drop(order);
        }
    }

    /// Whether it has to wait for the end of another run, with `places` in its lane.
    pub fn is_behind(&mut self, places: Places) -> Result<bool, TurnError> {
        let places = places.of(self.lane());
        let standing = self.standing(places, &mut Over::default())?;
        Ok(matches!(standing, Standing::Behind(_)))
    }

    /// Writes `started` as the time at which the job began, for each run that it does.
    fn starts(&mut self, started: Option<At>) -> Result<(), RunsError> {
        for run in &mut self.carried {
            run.turn.starts(started)?;
        }
        self.entry.started = started;
        self.runs.write(&self.entry)
    }

    /// Writes that `out` took it out before its turn, with the runs that it carries.
    fn goes_out(&self, out: &Out) -> Result<(), RunsError> {
        for run in &self.carried {
            run.turn.goes_out(out)?;
        }
        self.runs.put_out(self.entry.id, out)?;
        self.runs.write_out(self.entry.clone(), out)
    }

    /// Where the run stands now. What holds at its turn decides whether it goes quietly, not what held when it was added.
    fn standing(
        &mut self,
        places: NonZeroUsize,
        over: &mut Over,
    ) -> Result<Standing, RunsError> {
        self.entry.quiet = self.lane().is_here() && self.quiet.holds();
        self.runs.standing(&self.entry, places, over)
    }

    /// Runs the command, where `starts` says and with `programs` on PATH, and records how it ended. Gives back
    /// a run that the other machine did not take, with its number: it waits in its lane here next, or for that machine
    /// where it goes nowhere else.
    pub fn run(
        mut self,
        starts: Starts<'_>,
        programs: &Programs<'_>,
        clock: &impl Clock,
    ) -> Result<Option<Turn>, TurnError> {
        let away = self.lane() == Lane::Away;
        // Looked up before the script asks: what ends there meanwhile is news already.
        let tried = match away && self.entry.what.server.is_some() {
            true => Some(self.runs.shut(self.entry.id, clock.now().into())?),
            false => None,
        };
        let end = if self.entry.what.command.is_empty() {
            self.hold()
        } else if let Starts::There(sends) = &starts {
            self.there(sends)
        } else if let Starts::Said(says) = &starts {
            self.said(&**says)
        } else if away && !matches!(starts, Starts::Script(_)) {
            End::Unstarted("its repository has no script for another machine".to_owned())
        } else {
            self.command(starts, programs)
        };
        match end {
            End::Unstarted(_) if self.lane() == Lane::Clippy => {
                self.entry.what.lane = Lane::Away;
                return self.anew().map(Some);
            }
            End::Refused | End::Unstarted(_) if self.entry.what.github.is_some() => {
                self.entry.what.github = None;
                return self.anew().map(Some);
            }
            End::Refused if let Some(tried) = tried => {
                self.entry.shut = Some(self.runs.refused(tried, clock.now().into())?);
                return self.anew().map(Some);
            }
            End::Refused | End::Unstarted(_)
                if away && self.entry.what.server.is_none() =>
            {
                return self.back().map(Some);
            }
            _ => {}
        }
        // Whoever took it out tells its whole group to end, and its command may hear that before this process does. An end
        // written here would free its place under what the command left behind.
        if self.runs.taken_out(self.entry.id)?.is_some() {
            return Ok(None);
        }
        let forced = matches!(end, End::Over(_) | End::Silent(_)) && !self.cut();
        self.entry.tested = self.entry.tested.or_else(|| self.counted(&end));
        self.end(end, clock)?;
        if forced {
            // It ends this process too, so nothing comes after it.
            kill_process_group(getpgrp(), Signal::KILL)
                .map_err(|error| TurnError::Left(error.into()))?;
        }
        Ok(None)
    }

    /// What its output tells of its tests, once its command came to `end`.
    fn counted(&self, end: &End) -> Option<Tested> {
        let (End::Passed | End::Failed(_) | End::Over(_) | End::Silent(_) | End::Cut(_)) =
            end
        else {
            return None;
        };
        let output = self.runs.output(self.entry.id).inspect_err(|error| {
            tracing::warn!(%error, "co run: how many tests ran is not read from the output");
        });
        self.runners.tested(&self.entry.what.command, &output.ok()?)
    }

    fn back(mut self) -> Result<Turn, TurnError> {
        self.entry.what.lane = Lane::of(&self.entry.what.command);
        self.anew()
    }

    /// The run as one that waits.
    fn anew(mut self) -> Result<Turn, TurnError> {
        for run in &mut self.carried {
            run.turn.starts(None)?;
        }
        self.entry.started = None;
        self.entry.place = None;
        // The short ones added since never counted it. As a long one it would change their order while they wait.
        self.entry.passes = Some(usize::MAX);
        // The next turn takes it anew, and would wait for itself.
        self.build = None;
        let old = mem::replace(&mut self.lock, self.runs.moved(&self.entry)?);
        // Closing it frees nobody: it is this process's standard input too.
        old.unlock().map_err(TurnError::Lock)?;
        Ok(self)
    }

    /// Ends the run at its turn with GitHub's answer, and starts nothing.
    pub fn answered(self, answer: String, clock: &impl Clock) -> Result<End, TurnError> {
        self.end(End::Answered(answer), clock)
    }

    /// Ends the run at its turn without starting its command, for the reason `why`.
    pub fn unstarted(self, why: String, clock: &impl Clock) -> Result<End, TurnError> {
        self.end(End::Unstarted(why), clock)
    }

    /// Ends the run whose work this process did in its turn, and says whether that `passed`.
    pub fn worked(self, passed: bool, clock: &impl Clock) -> Result<End, TurnError> {
        let end = match passed {
            true => End::Passed,
            false => End::Failed(None),
        };
        self.end(end, clock)
    }

    /// Writes what lets the commit of this push go.
    pub fn clears(&mut self, cleared: Cleared) -> Result<(), TurnError> {
        self.entry.cleared = Some(cleared);
        Ok(self.runs.write(&self.entry)?)
    }

    /// The same, whose push sends nothing, by `why`. Its end writes that down.
    pub fn unsent(mut self, why: Unsent) -> Turn {
        self.entry.unsent = Some(why);
        self
    }

    /// Writes what the checks of this push found up to now: who waits for it prints that before the next ones end.
    pub fn found(&mut self, finds: Option<String>) -> Result<(), TurnError> {
        if self.entry.finds == finds {
            return Ok(());
        }
        self.entry.finds = finds;
        Ok(self.runs.write(&self.entry)?)
    }

    /// The same, whose owner reads `text` of its end, and what its checks found.
    pub fn telling(mut self, text: String, finds: Option<String>) -> Turn {
        self.entry.tells = Some(text);
        self.entry.finds = finds;
        self
    }

    /// Ends each run that it carries first: who waits for this one finds them over. One that the job did not come to never
    /// takes this one's end for its own.
    fn end(mut self, end: End, clock: &impl Clock) -> Result<End, TurnError> {
        for run in mem::take(&mut self.carried) {
            let end = run.end.unwrap_or_else(|| {
                End::Unstarted(format!(
                    "run {}, which does it too, did not come to it",
                    self.entry.id
                ))
            });
            run.turn.end(end, clock)?;
        }
        self.entry.ended = Some(clock.now().into());
        self.entry.end = Some(end.clone());
        self.runs.write(&self.entry)?;
        drop(self.lock);
        Ok(end)
    }

    /// Holds the queue for the hold's time; without one, until somebody takes it out.
    fn hold(&self) -> End {
        // Nothing is ever sent: the wait ends at the time, or with the process.
        let (never, time) = mpsc::channel::<()>();
        match self.part() {
            Some(part) => time.recv_timeout(part).unwrap_or_default(),
            None => time.recv().unwrap_or_default(),
        }
        drop(never);
        End::Released
    }

    /// How long the run may take from its turn on.
    fn part(&self) -> Option<Duration> {
        let part = self.entry.what.part?;
        Some(part.try_into().unwrap_or_default())
    }

    /// Waits for `child`, and says why it has to end before it does by itself: its part is over, or it says nothing for
    /// too long. None once it is gone, or where nothing limits it.
    fn outlasted(&self, child: &Child) -> Option<End> {
        let silence = self.silence.filter(|_| !self.entry.quiet);
        let (part, still) = (
            self.part(),
            silence.map(|time| time.try_into().unwrap_or_default()),
        );
        let (log, waits) = (self.runs.log(self.entry.id), self.runs.waits(self.entry.id));
        // One that does not read has said nothing new.
        let said = || fs::metadata(&log).map_or(0, |log| log.len());
        let mut exit = Exited::watch(child);
        let (mut begun, mut spoke, mut known) = (Instant::now(), Instant::now(), said());
        loop {
            let left = part.map(|part: Duration| part.saturating_sub(begun.elapsed()));
            let look = still.map(|still: Duration| still / LOOKS);
            exit = exit.within(left.into_iter().chain(look).min()?).err()?;
            // A script that still waits for a lock of its own has run nothing yet: its time begins anew.
            if waits.exists() {
                (begun, spoke) = (Instant::now(), Instant::now());
                continue;
            }
            if part.is_some_and(|part| begun.elapsed() >= part) {
                return self.entry.what.part.map(End::Over);
            }
            let now = said();
            if now != known {
                (known, spoke) = (now, Instant::now());
            } else if still.is_some_and(|still| spoke.elapsed() >= still) {
                return silence.map(End::Silent);
            }
        }
    }

    /// Ends all that the run started. False when some of it lives on after [`GRACE`].
    fn cut(&self) -> bool {
        // This process is of the group that is told to end, and stays to write how the run ended.
        let stays = Signals::new([SIGTERM]);
        if stays.is_err() || kill_process_group(getpgrp(), Signal::TERM).is_err() {
            return false;
        }
        let (runs, id) = (self.runs.clone(), self.entry.id);
        let (told, gone) = mpsc::channel();
        thread::spawn(move || told.send(runs.built(id)));
        matches!(gone.recv_timeout(GRACE), Ok(Ok(())))
    }

    /// Ends the output with the path of each program that a build which passed made; of any other none stays.
    fn name_programs(&self, passed: bool) {
        let id = self.entry.id;
        let named = match passed {
            true => self.runs.programs(id).map(|programs| {
                for program in programs {
                    let _ = writeln!(io::stdout(), "built: {}", program.display());
                }
            }),
            false => self.runs.drop_programs(id),
        };
        if let Err(error) = named {
            tracing::warn!(id, %error, "co run: the programs that were built are not named");
        }
    }

    /// Keeps the `patch` of what the compiler offers to rewrite by itself, and ends the output, `log`, with the way to take it.
    fn offers(&self, patch: Option<String>, log: &mut dyn Write) {
        let id = self.entry.id;
        let Some(patch) = patch else {
            return;
        };
        let kept = self.runs.keep_mends(id, &patch).and_then(|mends| {
            writeln!(log, "{}", mends.offer(id))
                .map_err(RunsError::io(&self.runs.log(id)))
        });
        if let Err(error) = kept {
            tracing::warn!(id, %error, "co run: what the compiler offers to rewrite is not kept");
        }
    }

    /// Its end by what `says` tells of its commit.
    fn said(&self, says: &dyn SaysClippy) -> End {
        let mut log = io::stdout();
        match says.said(&self.entry.what, &mut log) {
            Ok(Said { is_clean: true, .. }) => End::Passed,
            Ok(Said { patch, .. }) => {
                self.offers(patch, &mut log);
                End::Failed(Some(1))
            }
            Err(why) => {
                if let Err(error) = writeln!(
                    log,
                    "here: not said, so it goes to the other machine: {why}"
                ) {
                    tracing::warn!(%error, "co run: a line of the log is not written");
                }
                End::Unstarted(why.to_string())
            }
        }
    }

    /// Runs the command on another machine, with those that its job carries.
    fn there(&mut self, sends: &Sends<'_>) -> End {
        if !self.carried.is_empty() {
            return self.together(sends);
        }
        let what = self.entry.what.clone();
        self.sent(sends, &what)
    }

    /// One job of `what` on another machine. The call is of this process's group: whoever ends the run ends it too.
    fn sent(&mut self, sends: &Sends<'_>, what: &What) -> End {
        let began = Instant::now();
        let mut log = io::stdout();
        let mut run = [Sent {
            id: self.entry.id,
            what,
            log: &mut log,
        }];
        let waits = self.runs.waits(self.entry.id);
        match sends.run(&mut run, self.entry.added, &waits) {
            Ok(came) => {
                let ends = came
                    .into_iter()
                    .map(|came| self.came(came, began, &mut log));
                ends.last().unwrap_or(End::Refused)
            }
            Err(why) => self.came(Err(why), began, &mut log),
        }
    }

    /// One job for it and the runs that it carries: its own end, once each of them has its own.
    fn together(&mut self, sends: &Sends<'_>) -> End {
        let began = Instant::now();
        let (waits, added) = (self.runs.waits(self.entry.id), self.entry.added);
        let mut carried = mem::take(&mut self.carried);
        let mut log = io::stdout();
        let own = Sent {
            id: self.entry.id,
            what: &self.entry.what,
            log: &mut log,
        };
        let others = carried.iter_mut().map(|run| Sent {
            id: run.turn.entry.id,
            what: &run.turn.entry.what,
            log: &mut run.log,
        });
        let mut runs: Vec<Sent<'_>> = [own].into_iter().chain(others).collect();
        let came = sends.run(&mut runs, added, &waits).unwrap_or_else(|why| {
            let each = runs.iter().map(|_| Err(why.clone()));
            each.collect()
        });
        drop(runs);
        let mut came = came.into_iter();
        let mut next = || came.next().unwrap_or_else(|| Err(Stays::lost()));
        let own = self.came(next(), began, &mut log);
        for run in &mut carried {
            run.end = Some(run.turn.came(next(), began, &mut run.log));
        }
        let is_refused = |end: &End| *end == End::Refused;
        let refused = is_refused(&own)
            || carried
                .iter()
                .any(|run| run.end.as_ref().is_some_and(is_refused));
        self.carried = carried;
        // The machine may take it later: then the whole job goes again.
        match refused {
            true => End::Refused,
            false => own,
        }
    }

    /// Its end by what `came` of the job that `began` then, or why it was not run; `log` is its output.
    fn came(
        &mut self,
        came: Result<Came, Stays>,
        began: Instant,
        log: &mut dyn Write,
    ) -> End {
        if let Ok(came) = &came {
            self.entry.tested = came.tested;
        }
        let what = &self.entry.what;
        let why = match came {
            Ok(Came { code: 0, .. }) => return End::Passed,
            Ok(Came { code, patch, .. }) => {
                self.offers(patch, log);
                return End::Failed(Some(code));
            }
            Err(why) => why,
        };
        let ends = match what.server {
            _ if matches!(why, Stays::Cut(_)) => "over",
            Some(_) => "not run",
            None if what.github.is_some() => "at the other machine",
            None => "here",
        };
        if let Err(error) = writeln!(
            log,
            "away: {ends}, since {why} ({} s)",
            began.elapsed().as_secs()
        ) {
            tracing::warn!(%error, "co run: a line of the log is not written");
        }
        match &why {
            Stays::Unsigned(_) => self.entry.unsigned += 1,
            _ => self.entry.unsigned = 0,
        }
        match why {
            Stays::Unsigned(_) if self.entry.unsigned >= LOSSES => {
                End::Unstarted(format!("{why}, {LOSSES} times in a row"))
            }
            // What was lost before may have been that machine's own fault.
            Stays::Shut(_) | Stays::Unsigned(_) => {
                self.entry.losses = 0;
                End::Refused
            }
            Stays::Lost(last) => {
                self.entry.losses += 1;
                if self.entry.losses < LOSSES {
                    return End::Refused;
                }
                let last = match last.is_empty() {
                    true => "it said nothing".to_owned(),
                    false => format!("its last lines: {}", last.join(" / ")),
                };
                End::Unstarted(format!(
                    "the other machine began it {LOSSES} times and gave no end; {last}"
                ))
            }
            Stays::Cut(limit) => End::Cut(limit),
            Stays::Here(_) | Stays::Amiss(_) => End::Unstarted(
                "the other machine does not take it, and its output says why".to_owned(),
            ),
        }
    }

    fn command(&mut self, starts: Starts<'_>, programs: &Programs<'_>) -> End {
        let folders = programs.folders();
        let cache = match &starts {
            // A quiet run has a server of its own, in the class it is meant for.
            Starts::Copy(copies) if !self.entry.quiet => {
                copies.cache_port().map(CachePort::here)
            }
            _ => None,
        };
        if let Some(slow) = cache.and_then(|cache| cache.slow) {
            self.entry.slow_server = Some(slow);
            if let Err(error) = self.runs.write(&self.entry) {
                tracing::warn!(%error, "co run: nobody is told of a compiler's cache on the slow cores");
            }
        }
        let what = &self.entry.what;
        let scripted = matches!(starts, Starts::Script(_));
        let away = what.lane == Lane::Away;
        let mut words = match starts {
            // Whoever sends it there packs the names of its tests.
            Starts::There(_) => what.command.clone(),
            _ => match what.words() {
                Ok(words) => words,
                Err(why) => return End::Unstarted(why.to_string()),
            },
        };
        let named = match away {
            true => None,
            false => {
                let env = Env::current().with_programs(folders);
                programs.named_in(&mut words, &env, &what.clone.join(&what.folder))
            }
        };
        // One that asks for cargo's messages itself reads them itself.
        let builds = what.builds()
            && !away
            && !words
                .iter()
                .any(|word| word.starts_with("--message-format"));
        if builds {
            words.insert(2, NAMED.to_owned());
        }
        // A repository's script sees to it itself.
        let quiet = self.entry.quiet && !scripted;
        let before = match quiet {
            true => self.quiet.before(),
            false => Vec::new(),
        };
        words.splice(..0, before.iter().cloned());
        let mut copy = None;
        let mut command = match (starts, &what.tree) {
            (Starts::Script(script), Some(tree)) => {
                let mut command = Command::new(script);
                command
                    .arg("--tree")
                    .arg(tree.as_str())
                    .arg(&what.clone)
                    .arg("--")
                    .args(&words)
                    .envs(Env::current().without_builds().with_programs(folders).0)
                    .env(PLACE, self.entry.place.unwrap_or(1).to_string())
                    .env(WAITS, self.runs.waits(self.entry.id))
                    .current_dir(&what.clone);
                command
            }
            (Starts::Copy(copies), Some(tree)) => {
                let laid = copies.at(what, self.entry.place.unwrap_or(1));
                let words = words.split_at(before.len());
                match laid.command(what, tree, words, folders) {
                    Ok(command) => {
                        copy = Some(laid);
                        command
                    }
                    Err(error) => return End::Unstarted(error.to_string()),
                }
            }
            _ => {
                match Files::tree_in(&what.clone) {
                    Ok(now) if Some(&now) == what.tree.as_ref() => {}
                    Ok(_) => return End::Moved,
                    Err(error) => return End::Unstarted(error.to_string()),
                }
                let env = Env::current().without_builds().with_programs(folders);
                let folder = what.clone.join(&what.folder);
                // What starts it quietly is there, so its start says nothing of a program that is not.
                if let Some(program) = what.command.first() {
                    let found = match program.contains('/') {
                        true => folder.join(program).exists(),
                        false => env.which_real(program, &folder).is_some(),
                    };
                    if !found {
                        let path = env.0.get(OsStr::new("PATH")).cloned();
                        return End::not_there(
                            program,
                            Some(&folder),
                            &path.unwrap_or_default(),
                        );
                    }
                }
                let mut command = Command::new(&words[0]);
                command.args(&words[1..]).envs(env.0).current_dir(folder);
                command
            }
        };
        let build_named = copy.as_ref().and_then(|copy| {
            let named = copy.names_build((&what.folder, &words), named.as_deref());
            named
                .inspect_err(|error| {
                    tracing::warn!(%error, "co run: whether it compiles anew is not known");
                })
                .ok()
                .flatten()
        });
        if let Some(home) = &programs.cargo_home
            && !away
            && !what.of_commit
        {
            command.env("CARGO_HOME", home);
        }
        if let Some(named) = named {
            command.env(TOOLCHAIN, named);
        }
        let mut told = match away {
            true => Vec::new(),
            false => programs.come_first(&mut command, scripted.then_some(what)),
        };
        if what.of_commit && !away {
            told.extend(command.for_the_oldest_macos());
        }
        told.extend(copy.as_ref().and_then(|copy| copy.told(&command)));
        for line in told {
            if let Err(error) = writeln!(io::stdout(), "{line}") {
                tracing::warn!(%error, "co run: a line of the log is not written");
            }
        }
        if quiet {
            command.envs(self.quiet.env());
        }
        if let Some(cache) = cache {
            command.env(PORT, cache.port.to_string());
        }
        // What the command starts holds this lock too, so the queue waits for it should this process be killed. As the
        // standard input it goes with a server the command leaves behind, which closes its own.
        let build = self.build.take().map_or_else(Stdio::null, Stdio::from);
        if builds {
            command.stdout(Stdio::piped());
        }
        let started = command.stdin(build).start_alone();
        let program = command.get_program().to_string_lossy().into_owned();
        // The PATH the program was looked for on: the one the command sets, or the daemon's own.
        let path = command
            .path()
            .or_else(|| env::var_os("PATH"))
            .unwrap_or_default();
        let folder = command.get_current_dir().map(Path::to_path_buf);
        // It holds the build lock as its standard input.
        drop(command);
        let mut child = match started {
            Ok(child) => child,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return End::not_there(&program, folder.as_deref(), &path);
            }
            Err(error) => {
                return End::Unstarted(format!("`{program}` did not start: {error}"))
            }
        };
        let said = child.stdout.take().map(|said| {
            let (runs, entry) = (self.runs.clone(), self.entry.clone());
            // Read while it builds: cargo waits once nobody takes its words.
            thread::spawn(move || runs.keep_programs(&entry, said))
        });
        if let Some(cut) = self.outlasted(&child) {
            return cut;
        }
        let ended = child.wait();
        if let Some(said) = said {
            let read = said.join().is_ok();
            let passed = read && ended.as_ref().is_ok_and(|status| status.success());
            self.name_programs(passed);
        }
        if let Some(copy) = copy {
            if let Some(named) = &build_named {
                match copy.compiled_anew(named, &self.runs.log(self.entry.id)) {
                    Ok(anew) => self.entry.compiled_anew = anew,
                    Err(error) => {
                        tracing::warn!(%error, "co run: whether it compiled anew is not known");
                    }
                }
            }
            copy.leave();
        }
        match ended {
            Ok(status) if status.success() => End::Passed,
            Ok(status) if scripted && status.code() == Some(NOT_NOW) => End::Refused,
            Ok(status) if away && status.code() == Some(NEVER) => End::Unstarted(
                "the other machine does not take it, and its output says why".to_owned(),
            ),
            Ok(status) => End::Failed(status.code()),
            Err(error) => End::Unstarted(error.to_string()),
        }
    }
}

/// A command that names where it finds its program.
trait HasPath {
    /// The PATH that it sets; none where it takes its caller's.
    fn path(&self) -> Option<OsString>;
}

impl HasPath for Command {
    fn path(&self) -> Option<OsString> {
        let mut set = self.get_envs();
        let (_, path) = set.find(|(name, _)| *name == "PATH")?;
        path.map(OsStr::to_os_string)
    }
}
