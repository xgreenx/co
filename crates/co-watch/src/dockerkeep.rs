//! The keeper of Docker's virtual machine: one thread that alone writes the holds, starts the machine for the first and
//! stops it after the last. It is no [`crate::duty::Duty`]: those stand still under the owner's hold, and the machine
//! would run on.

use std::{
    collections::VecDeque,
    io,
    path::PathBuf,
    sync::{
        Arc,
        Mutex,
        MutexGuard,
        atomic::{
            AtomicBool,
            Ordering,
        },
        mpsc::{
            self,
            Receiver,
            Sender,
        },
    },
    thread,
    time::Duration,
};

use co_core::{
    Clock,
    CommandRunner,
    Home,
    Live,
    MANAGER,
    MemberName,
    Refusal,
    TEAM_LEAD,
    TaskId,
    Whole as _,
};
use co_docker::{
    AskExtend,
    AskHold,
    Because,
    Container,
    Docker,
    DockerRules,
    DoneRoute,
    Due,
    ExtendRoute,
    Given,
    Held,
    Hold,
    HoldRoute,
    Holder,
    Holds,
    KernelSeen,
    LookRoute,
    Machine,
    NotHeld,
    OwnersMachine,
    Power,
    Stands,
    Wish,
};
use co_messages::{
    answer::Answer,
    envelope::Asking,
    messages::{
        record::Wake,
        room::Part,
    },
    msg::notices::{
        About,
        WatcherSends,
    },
    send::Secrets,
};
use co_store::{
    store::ReadStore,
    task::Tasks as _,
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
    duty::{
        News,
        news::{
            Bell,
            BellNews,
        },
    },
    kernel::Kernel,
    state::StateFile,
    watcher::Input,
};

/// The file of the holds, in the daemon's state.
pub const FILE: &str = "docker-holds.json";

/// How long the freed disk may take to go back while the machine goes off.
const GIVE_BACK: Duration = Duration::from_secs(120);

/// How long after a stop that failed the next one is tried.
const AGAIN: SignedDuration = SignedDuration::from_mins(5);

/// What tells the thread to stop.
const STOP: Input = Input::Stopped("docker");

/// What tells the checks whether Docker answers.
pub struct DockerNews {
    answers: Arc<AtomicBool>,
    bell: Bell,
}

/// What [`DockerNews`] last said, and its bell.
#[derive(Clone)]
pub struct DockerHeard {
    answers: Arc<AtomicBool>,
    rung: BellNews,
}

impl DockerNews {
    /// What tells, and what the checks take from it.
    pub fn of() -> (DockerNews, DockerHeard) {
        let answers = Arc::default();
        let (bell, rung) = Bell::hung();
        let news = DockerNews {
            answers: Arc::clone(&answers),
            bell,
        };
        let heard = DockerHeard { answers, rung };
        (news, heard)
    }

    /// Docker has answered a hold.
    pub fn answered(&self) {
        self.answers.store(true, Ordering::Release);
        self.bell.ring();
    }

    /// The machine goes off, or is off.
    pub fn off(&self) {
        self.answers.store(false, Ordering::Release);
    }
}

impl DockerHeard {
    /// Whether Docker has answered a hold since the machine came on.
    pub fn answers(&self) -> bool {
        self.answers.load(Ordering::Acquire)
    }

    /// The bell that rings as Docker answers a hold, for the first who asks.
    pub fn news(&self) -> Option<Box<dyn News>> {
        self.rung.taken()
    }
}

/// What the keeper works with.
pub struct Keeping {
    /// What the machine takes, and how long one may hold it.
    pub rules: Live<DockerRules>,
    /// What runs `colima` and `docker`.
    pub runner: Arc<dyn CommandRunner + Send + Sync>,
    /// The account's home.
    pub home: Home,
    /// The file of the holds, [`FILE`] in the daemon's state.
    pub file: PathBuf,
    /// The store, whose roster holds the owner's hold.
    pub store: Arc<ReadStore>,
    /// The mailroom the reminders go to.
    pub sends: WatcherSends,
    /// What a credential looks like, which no reason may hold.
    pub secrets: Arc<dyn Secrets>,
    /// The wall clock.
    pub clock: Arc<dyn Clock + Send + Sync>,
}

/// What the file keeps.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Kept {
    #[serde(default)]
    holds: Holds,
    /// Since when the machine is on; none while it is off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    on_since: Option<Timestamp>,
    /// Its kernel; none before Docker has named one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    kernel: Option<KernelSeen>,
}

/// What a member asks, and where its answer goes; or what the owner does, who reads the answer in how it stands.
enum Asked {
    Hold(MemberName, AskHold, Sender<Result<Held, NotHeld>>),
    Extend(MemberName, AskExtend, Sender<Result<Timestamp, NotHeld>>),
    Done(MemberName, TaskId, Sender<Result<bool, NotHeld>>),
    Wish(Wish),
}

/// What the thread shares with who asks.
struct Desk {
    asked: Mutex<VecDeque<Asked>>,
    stands: Mutex<Stands>,
}

impl Desk {
    fn asked(&self) -> MutexGuard<'_, VecDeque<Asked>> {
        self.asked.lock().whole()
    }

    fn stands(&self) -> MutexGuard<'_, Stands> {
        self.stands.lock().whole()
    }
}

/// An answer of the keeper's on its way.
pub struct Coming<T>(Receiver<Result<T, NotHeld>>);

impl<T> Coming<T> {
    /// The answer, once the keeper gives it.
    pub fn wait(self) -> Result<T, Refusal> {
        let answer = self.0.recv().map_err(|_| Coming::<T>::gone())?;
        answer.map_err(Refusal::from)
    }

    fn gone() -> Refusal {
        Refusal::new(
            "the keeper of Docker's machine has ended; the daemon's log says why",
        )
    }
}

/// Where members ask the keeper.
#[derive(Clone)]
pub struct DockerDesk {
    desk: Arc<Desk>,
    bell: Sender<Input>,
    store: Arc<ReadStore>,
    secrets: Arc<dyn Secrets>,
}

impl DockerDesk {
    /// Refused for a task that is not open, and for a reason that holds a credential: every member reads it.
    fn check(&self, ask: &AskHold) -> Result<(), Refusal> {
        let task = self.store.load(ask.task.as_str())?;
        if !task.open() {
            return Err(Refusal::new(format!("{} is closed", ask.task)));
        }
        match self.secrets.secret(ask.because.as_str()) {
            Some(found) => Err(Refusal::new(format!(
                "the reason holds a credential ({found}), and every member reads it"
            ))),
            None => Ok(()),
        }
    }

    /// Asks the machine for `name`; the answer comes once Docker answers.
    pub fn hold(&self, name: MemberName, ask: AskHold) -> Result<Coming<Held>, Refusal> {
        self.check(&ask)?;
        self.put(|answer| Asked::Hold(name, ask, answer))
    }

    fn put<T>(
        &self,
        asked: impl FnOnce(Sender<Result<T, NotHeld>>) -> Asked,
    ) -> Result<Coming<T>, Refusal> {
        let (answer, answered) = mpsc::channel();
        self.ring(asked(answer))?;
        Ok(Coming(answered))
    }

    fn ring(&self, asked: Asked) -> Result<(), Refusal> {
        self.desk.asked().push_back(asked);
        self.bell
            .send(Input::News)
            .map_err(|_| Coming::<()>::gone())
    }
}

impl OwnersMachine for DockerDesk {
    fn stands(&self) -> Stands {
        self.desk.stands().clone()
    }

    fn wish(&self, wish: Wish) -> Result<(), Refusal> {
        self.ring(Asked::Wish(wish))
    }
}

impl Answer<HoldRoute> for DockerDesk {
    fn answer(&self, asking: &Asking, ask: AskHold) -> Result<Held, Refusal> {
        self.hold(asking.name.clone(), ask)?.wait()
    }
}

impl Answer<ExtendRoute> for DockerDesk {
    fn answer(&self, asking: &Asking, ask: AskExtend) -> Result<Timestamp, Refusal> {
        self.put(|answer| Asked::Extend(asking.name.clone(), ask, answer))?
            .wait()
    }
}

impl Answer<DoneRoute> for DockerDesk {
    fn answer(&self, asking: &Asking, task: TaskId) -> Result<bool, Refusal> {
        self.put(|answer| Asked::Done(asking.name.clone(), task, answer))?
            .wait()
    }
}

impl Answer<LookRoute> for DockerDesk {
    fn answer(&self, _: &Asking, (): ()) -> Result<Stands, Refusal> {
        Ok(self.stands())
    }
}

/// The keeper's thread. Dropped, it stops after the call that runs, which nobody waits for: a start or a stop takes
/// minutes. It leaves the machine as it is, and the next daemon reads the holds and goes on.
pub struct DockerKeep {
    desk: DockerDesk,
    heard: DockerHeard,
}

impl DockerKeep {
    /// Starts it: it reads the holds that stand and looks at the machine once.
    pub fn start(keeping: Keeping) -> io::Result<DockerKeep> {
        let (bell, heard) = mpsc::channel();
        let desk = DockerDesk {
            desk: Arc::new(Desk {
                asked: Mutex::default(),
                stands: Mutex::new(Given::from(&*keeping.rules.now()).into()),
            }),
            bell: bell.clone(),
            store: Arc::clone(&keeping.store),
            secrets: Arc::clone(&keeping.secrets),
        };
        let kernel = Kernel::start(bell)?;
        let shared = Arc::clone(&desk.desk);
        let (news, heard_of) = DockerNews::of();
        thread::Builder::new()
            .name("co docker".to_owned())
            .spawn(move || {
                Keeper::of(keeping, Arc::clone(&shared), news, kernel).run(&heard);
                // First no more asks come, then those that wait end: their answers would never come.
                drop(heard);
                shared.asked().clear();
            })?;
        Ok(DockerKeep {
            desk,
            heard: heard_of,
        })
    }

    /// What the checks hear of Docker.
    pub fn heard(&self) -> DockerHeard {
        self.heard.clone()
    }

    /// Where members ask it.
    pub fn desk(&self) -> DockerDesk {
        self.desk.clone()
    }
}

impl Drop for DockerKeep {
    fn drop(&mut self) {
        if self.desk.bell.send(STOP).is_err() {
            tracing::debug!("docker: the keeper had ended");
        }
    }
}

struct Keeper {
    keeping: Keeping,
    desk: Arc<Desk>,
    news: DockerNews,
    kernel: Kernel,
    kept: Kept,
    /// None while the file did not open.
    file: Option<StateFile<Kept>>,
    power: Power,
    /// When a stop that failed is tried again; none while none failed.
    again: Option<Timestamp>,
    /// Why the owner's last wish came to nothing.
    refused: Option<String>,
}

impl Keeper {
    fn of(keeping: Keeping, desk: Arc<Desk>, news: DockerNews, kernel: Kernel) -> Keeper {
        let mut keeper = Keeper {
            keeping,
            desk,
            news,
            kernel,
            kept: Kept::default(),
            file: None,
            power: Power::Unknown,
            again: None,
            refused: None,
        };
        keeper.open();
        keeper
    }

    /// Reads the holds. A file that does not read is set aside and counts as no hold.
    fn open(&mut self) {
        let path = self.keeping.file.clone();
        let opened = StateFile::<Kept>::open_or_set_aside(path, |error| {
            tracing::error!(%error, holds = "unread", "docker: the holds do not read, so nobody holds the machine");
            self.tell(
                MANAGER,
                &format!("The holds of Docker's machine do not read, so it counts as held by nobody: {error}"),
            );
        });
        match opened {
            Ok(file) => {
                self.kept = file.state().clone();
                self.file = Some(file);
            }
            Err(error) => {
                tracing::error!(%error, holds_file = "closed", "docker: the holds are kept in memory alone")
            }
        }
    }

    fn now(&self) -> Timestamp {
        self.keeping.clock.now()
    }

    fn run(mut self, heard: &Receiver<Input>) {
        self.look();
        self.go_on();
        loop {
            self.serve(true);
            let due = self.due();
            if let Err(error) = self.kernel.wake_at(due) {
                tracing::error!(%error, holds_end = "unheard", "docker: no end of a hold is heard any more");
            }
            let Ok(first) = heard.recv() else { return };
            let mut changed = false;
            // A start or a stop changes the folder many times; one look answers for all.
            for input in std::iter::once(first).chain(heard.try_iter()) {
                match input {
                    Input::Stopped(_) => return,
                    Input::Changed(_) | Input::Dropped(_) => changed = true,
                    Input::News | Input::Due | Input::Exited(_) => {}
                }
            }
            if changed {
                self.look();
            }
        }
    }

    /// Tells of Docker where this daemon starts amid a hold: the one before it told only its own checks.
    fn go_on(&self) {
        let now = self.now();
        let held = self.kept.holds.all().iter().any(|hold| hold.until > now);
        if held && Docker::of_machine(&self.machine()).running().is_ok() {
            self.news.answered();
        }
    }

    fn machine(&self) -> Machine<'_> {
        Machine {
            runner: &*self.keeping.runner,
            home: &self.keeping.home,
        }
    }

    /// Hears of a machine that somebody else starts. Its folder comes with its first start and goes with
    /// `colima delete`, so the one above it is followed too, and both anew at each look.
    fn follow(&self) {
        let own = self.machine().folder();
        for folder in own.ancestors().take(2) {
            if let Err(error) = self.kernel.follow(folder) {
                tracing::debug!(%error, "docker: not followed until the next look");
            }
        }
    }

    /// Asks the machine whether it runs. One that does not say counts as on: it must not run on unseen.
    fn look(&mut self) {
        self.follow();
        self.power = match self.machine().running() {
            Ok(on) if on.is_empty() => Power::Off,
            Ok(_) => Power::On,
            Err(error) => {
                tracing::error!(%error, power = "unknown", "docker: whether the machine runs is not known");
                Power::Unknown
            }
        };
        self.kept.on_since = match self.power {
            Power::Off => None,
            _ => self.kept.on_since.or(Some(self.now())),
        };
        if self.power == Power::Off {
            self.again = None;
            self.news.off();
        }
    }

    /// Does what the moment asks for, and answers the next one.
    fn due(&mut self) -> Option<Timestamp> {
        loop {
            let now = self.now();
            let on = self.power != Power::Off;
            let due = self.kept.holds.due(on, now, &self.keeping.rules.now());
            self.publish(due.off_at);
            self.remind(&due);
            if !due.off {
                return due.next;
            }
            if let Some(again) = self.again.filter(|again| *again > now) {
                return Some(again);
            }
            self.go_off();
        }
    }

    /// Saves the holds and shows how the machine stands; the owner's page hears of what changed.
    fn publish(&mut self, off_at: Option<Timestamp>) {
        if let Some(file) = &mut self.file
            && let Err(error) = file.save(&self.kept)
        {
            tracing::error!(%error, holds_save = "failed", "docker: the holds did not save");
        }
        let stands = Stands {
            power: self.power,
            on_since: self.kept.on_since,
            holds: self.kept.holds.all().to_vec(),
            off_at,
            refused: self.refused.clone(),
            given: Given::from(&*self.keeping.rules.now()),
            kernel: self.kept.kernel.clone(),
        };
        let before = std::mem::replace(&mut *self.desk.stands(), stands.clone());
        if before != stands {
            self.keeping.sends.room.moved(Part::Disk);
        }
    }

    fn remind(&self, due: &Due) {
        if due.remind.is_empty() {
            return;
        }
        let running = self.docker_running();
        for hold in &due.remind {
            let Holder::Member { name, task } = &hold.holder else {
                continue;
            };
            // Only the holder's own chat can extend the hold or end it, whatever it works on now.
            let text = Self::reminder(hold, name, task, &running);
            let sent = self.keeping.sends.tell(
                (name.as_str(), &About::Chat, &[]),
                &text,
                Wake::Now,
                |sent| sent,
            );
            if let Err(error) = sent {
                tracing::error!(holder = %name, %error, "docker: a reminder did not go out");
            }
        }
    }

    fn reminder(
        hold: &Hold,
        name: &MemberName,
        task: &TaskId,
        running: &[Container],
    ) -> String {
        let until = hold.until.strftime("%H:%M UTC");
        let since = running
            .iter()
            .filter(|container| container.started >= hold.since);
        let names: Vec<&str> = since.map(|container| container.name.as_str()).collect();
        let started = match names.is_empty() {
            true => String::new(),
            false => format!(
                "\n- Started since your hold began, and still running: {}.",
                names.join(", ")
            ),
        };
        format!(
            "The hold of {name} of Docker's machine for {task} ends at {until}.\n\
             - Still working: `co docker extend {task}`.\n\
             - Finished: stop your containers, copy out their results and remove the ones you made, each by its name, \
             never a volume; then `co docker done {task}`.{started}"
        )
    }

    /// Tells `address`. Whether the message went out.
    fn tell(&self, address: &str, text: &str) -> bool {
        let sent = self.keeping.sends.send(address, text, true, Wake::Now);
        if let Err(error) = &sent {
            tracing::error!(address, %error, "docker: a message did not go out");
        }
        sent.is_ok()
    }

    /// Asks Docker for the machine's kernel, and tells the team lead once of an old one.
    fn see_kernel(&mut self) {
        let release = match Docker::of_machine(&self.machine()).kernel() {
            Ok(release) if !release.is_empty() => release,
            Ok(_) => return,
            Err(error) => {
                tracing::warn!(%error, "docker: the machine's kernel is not known");
                return;
            }
        };
        let now = self.now();
        let mut seen = KernelSeen::after(self.kept.kernel.take(), release, now);
        if seen
            .untold(now)
            .is_some_and(|old| self.tell(TEAM_LEAD, &old))
        {
            seen.told();
        }
        self.kept.kernel = Some(seen);
    }

    fn docker_running(&self) -> Vec<Container> {
        let running = Docker::of_machine(&self.machine()).running();
        match running {
            Ok(ids) => self.described(&ids),
            Err(error) => {
                tracing::warn!(%error, "docker: its containers are not known");
                Vec::new()
            }
        }
    }

    /// The containers of `ids`; none where one of them ended meanwhile.
    fn described(&self, ids: &[String]) -> Vec<Container> {
        let described = Docker::of_machine(&self.machine()).described(ids);
        described.unwrap_or_else(|error| {
            tracing::warn!(%error, "docker: the names of its containers are not known");
            Vec::new()
        })
    }

    /// Answers what was asked until now; what comes meanwhile waits for the next look at the holds. While the machine
    /// goes off, `ready` is false: a hold given then says that what ran in it was stopped. Whether one was given.
    fn serve(&mut self, ready: bool) -> bool {
        let mut given = false;
        let waiting = std::mem::take(&mut *self.desk.asked());
        for asked in waiting {
            let answered = match asked {
                Asked::Hold(name, ask, answer) => {
                    let AskHold {
                        task,
                        because,
                        span,
                    } = ask;
                    let held = self.may_run().and_then(|()| {
                        self.hold(
                            Holder::Member { name, task },
                            Some(because),
                            span,
                            ready,
                        )
                    });
                    given |= held.is_ok();
                    answer.send(held).is_ok()
                }
                Asked::Extend(name, AskExtend { task, span }, answer) => {
                    let holder = Holder::Member { name, task };
                    answer.send(self.extend(&holder, span)).is_ok()
                }
                Asked::Done(name, task, answer) => {
                    let had = self.kept.holds.done(&Holder::Member { name, task });
                    answer.send(Ok(had)).is_ok()
                }
                Asked::Wish(wish) => {
                    given |= self.wish(wish, ready);
                    true
                }
            };
            if !answered {
                tracing::debug!("docker: who asked no longer waits");
            }
        }
        given
    }

    /// Refused while the owner's stop of all work stands.
    fn may_run(&self) -> Result<(), NotHeld> {
        match self.keeping.store.roster() {
            Ok(roster) if roster.full_hold().is_some() => Err(NotHeld::Stopped),
            Ok(_) => Ok(()),
            Err(error) => Err(NotHeld::Daemon(format!(
                "the roster did not read, so nobody knows whether the owner stopped all work: {error}"
            ))),
        }
    }

    fn extend(
        &mut self,
        holder: &Holder,
        span: Option<SignedDuration>,
    ) -> Result<Timestamp, NotHeld> {
        self.may_run()?;
        let rules = &*self.keeping.rules.now();
        let now = self.now();
        let span = span.unwrap_or(rules.longest);
        Ok(self.kept.holds.extend(holder, span, (now, rules))?)
    }

    /// Does what the owner wants, under a stop of all work too: that one is the owner's own. Whether it holds the
    /// machine.
    fn wish(&mut self, wish: Wish, ready: bool) -> bool {
        self.refused = None;
        let held = match wish {
            Wish::Hold => self.hold(Holder::Owner, None, None, ready).map(|_| true),
            Wish::Done => {
                self.kept.holds.done(&Holder::Owner);
                Ok(false)
            }
        };
        let gave = matches!(held, Ok(true));
        self.refused = held.err().map(|refused| refused.to_string());
        gave
    }

    fn hold(
        &mut self,
        holder: Holder,
        because: Option<Because>,
        span: Option<SignedDuration>,
        ready: bool,
    ) -> Result<Held, NotHeld> {
        let now = self.now();
        let rules = &*self.keeping.rules.now();
        let span = span.unwrap_or(rules.longest);
        let had = self
            .kept
            .holds
            .all()
            .iter()
            .any(|hold| hold.holder == holder);
        let until = self
            .kept
            .holds
            .hold(holder.clone(), because, span, (now, rules))?;
        // The last look may have failed, and a machine can go off without a word.
        self.look();
        if self.power == Power::Off {
            // Written before the start: a daemon that ends amid it still ends the hold at its time.
            self.power = Power::Starting;
            self.publish(None);
            if let Err(error) = self.machine().start(rules) {
                self.kept.holds.done(&holder);
                self.stop_all();
                return Err(NotHeld::Start(error.to_string()));
            }
            self.look();
        }
        match Docker::of_machine(&self.machine()).running() {
            Ok(ids) => {
                self.refused = None;
                self.news.answered();
                self.see_kernel();
                let running = self.described(&ids);
                Ok(Held {
                    until,
                    running: running
                        .into_iter()
                        .map(|container| container.name)
                        .collect(),
                    stopped: !ready,
                })
            }
            Err(error) if had => Err(NotHeld::Silent {
                until,
                error: error.to_string(),
            }),
            Err(error) => {
                self.kept.holds.done(&holder);
                Err(NotHeld::Start(error.to_string()))
            }
        }
    }

    /// Ends the containers, gives the freed disk back, and stops the machine unless somebody holds it meanwhile.
    fn go_off(&mut self) {
        self.power = Power::Stopping;
        self.news.off();
        self.publish(None);
        let docker = Docker::of_machine(&self.machine());
        match docker.running().and_then(|ids| docker.stop(&ids)) {
            Ok(()) => {}
            Err(error) => {
                tracing::warn!(%error, "docker: the containers were not asked to end")
            }
        }
        match docker.give_back(GIVE_BACK) {
            Ok(bytes) => {
                tracing::info!(bytes, "docker: the freed disk went back to the machine")
            }
            Err(error) => tracing::warn!(%error, "docker: the freed disk stays taken"),
        }
        drop(docker);
        if self.serve(false) {
            self.look();
            return;
        }
        self.stop_all();
        if self.power == Power::Off {
            return;
        }
        if self.again.is_none() {
            self.tell(
                MANAGER,
                "Docker's machine did not go off, not when forced either; the daemon's log says why. It is tried again \
                 every 5 minutes.",
            );
        }
        self.again = self.now().checked_add(AGAIN).ok();
    }

    /// Stops each machine that runs, by force one that does not end, and looks what came of it.
    fn stop_all(&mut self) {
        for force in [false, true] {
            let machine = self.machine();
            match machine.running() {
                Ok(names) => {
                    for name in &names {
                        let stopped = if force {
                            machine.force(name)
                        } else {
                            machine.stop(name)
                        };
                        if let Err(error) = stopped {
                            tracing::error!(%error, name, "docker: the machine did not stop");
                        }
                    }
                }
                Err(error) => {
                    tracing::error!(%error, running = "unknown", "docker: which machines run is not known")
                }
            }
            self.look();
            if self.power == Power::Off {
                return;
            }
        }
    }
}
