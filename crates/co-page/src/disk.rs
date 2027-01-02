//! `disk.look`: what could go from the machine's disk because it can be built or fetched again, as the last look
//! found it, and what the last run deleted. A run begins at a press of the owner's, at the manager's command, or by itself
//! where the settings say so.

use std::{
    collections::BTreeMap,
    fmt,
    fs,
    io,
    panic::{
        self,
        AssertUnwindSafe,
    },
    path::PathBuf,
    sync::{
        Arc,
        Mutex,
        MutexGuard,
    },
    thread,
};

use co_core::{
    At,
    Build,
    Clock,
    CommandRunner,
    Home,
    IfThere as _,
    MemberName,
    Refusal,
    Replace as _,
    Whole as _,
    daemon::{
        Route,
        Serves,
    },
};
use co_disk::{
    Answers,
    CameTo,
    Closes,
    Disk,
    DiskRules,
    EndsFolders,
    Finished,
    FreesItself,
    Gone,
    Kind,
    KindName,
    Look,
    Ran,
    Round,
    Run,
    RunLog,
    Stay,
    Thing,
    Unpressed,
    Users,
    UsersError,
    Work,
};
use co_docker::{
    GaveBack,
    Machine,
    OwnersMachine,
};
use co_github::{
    GitHub,
    Part as Worker,
};
use co_messages::{
    button::Mark,
    messages::room::{
        Part,
        Room,
    },
    msg::press::routes::OwnersDisk,
};
use co_run::GITHUB;
use co_shown::{
    Line,
    PageScreen,
    Screens,
};
use co_store::store::ReadStore;
use co_sys::FreeSpace as _;
use serde::{
    Deserialize,
    Serialize,
};

use crate::machine::ShownMachine;

pub mod asked;

/// `disk.look`: the last look at the machine's disk.
pub struct DiskRoute;

impl Route for DiskRoute {
    const NAME: &'static str = "disk.look";
    type Ask = ();
    type Answer = DiskStands;
    const WRITES: bool = false;
}

/// How the disk stood at the last look, and what could go from it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiskStands {
    /// How it stood.
    #[serde(flatten)]
    pub facts: DiskFacts,
    /// What could go, by kind.
    pub kinds: Vec<ShownKind>,
}

/// How the disk stood at the last look.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiskFacts {
    /// When it began; none before the first.
    pub looked_at: Option<At>,
    /// Whether a new one is on its way.
    pub looking: bool,
    /// Why the one after it came to nothing.
    pub failed: Option<String>,
    /// The disk's free bytes now.
    pub free: u64,
    /// Whether Docker did not answer, so nobody knows what its containers use and everything stays.
    pub docker_off: bool,
    /// Why nobody knows who uses what, so that everything stays; none where that is known.
    pub users_unknown: Option<String>,
    /// Whether Docker is off, and its machine's settings said what its containers can see.
    pub by_settings: bool,
    /// Since when a run deletes; none while none does.
    pub freeing: Option<At>,
    /// What the last run did so far. One that has no end and goes on no more was cut off.
    pub run: Option<Ran>,
    /// Why the last run came to nothing.
    pub run_failed: Option<String>,
    /// The machine that Docker runs in, as it stands now; none where no settings describe one.
    pub docker: Option<ShownMachine>,
}

impl DiskStands {
    /// Itself with a stand-in for each text that `screen` keeps from the page: a clone can be named after what the
    /// page never shows.
    fn screened(mut self, screen: &PageScreen) -> DiskStands {
        let kinds = self.kinds.iter_mut();
        let shown = kinds.flat_map(|kind| {
            let goes = kind.goes.iter_mut().map(|thing| &mut thing.name);
            goes.chain(kind.stays.iter_mut().flat_map(Self::texts))
        });
        let facts = &mut self.facts;
        let ran = facts.run.iter_mut().flat_map(|run| {
            let docker = run.docker.iter_mut().filter_map(|gave| match gave {
                GaveBack::Nothing(why) => Some(why),
                GaveBack::Bytes(_) => None,
            });
            run.stays
                .iter_mut()
                .flat_map(|kept| Self::texts(&mut kept.stay))
                .chain(docker)
        });
        facts.docker = facts.docker.take().map(|machine| machine.screened(screen));
        let docker = facts.docker.iter_mut().flat_map(ShownMachine::texts);
        let failed = facts
            .failed
            .iter_mut()
            .chain(&mut facts.run_failed)
            .chain(&mut facts.users_unknown);
        let texts = shown.chain(ran).chain(docker).chain(failed);
        for text in texts {
            if Line::of(text, screen, &[]).is_err() {
                "a name the page does not show".clone_into(text);
            }
        }
        self
    }

    fn texts(stay: &mut Stay) -> [&mut String; 2] {
        [&mut stay.name, &mut stay.why]
    }
}

/// The things of one kind, as the page shows them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShownKind {
    /// The kind.
    pub kind: KindName,
    /// Its name.
    pub name: String,
    /// Whether it stands chosen before the owner said anything.
    pub ticked: bool,
    /// Whether less may come back than `bytes`: packages share files between folders, and images share layers.
    pub up_to: bool,
    /// The bytes that would go.
    pub bytes: u64,
    /// How many things would go.
    pub things: usize,
    /// The mark of what would go, by its names: each is examined again before it goes, so a size may differ.
    pub mark: Mark,
    /// What would go, the largest first.
    pub goes: Vec<Thing>,
    /// What stays, and why.
    pub stays: Vec<Stay>,
}

impl ShownKind {
    fn of(kind: Kind) -> Result<ShownKind, serde_json::Error> {
        let (name, ticked, up_to) = match kind.kind {
            KindName::Builds => ("Build folders", true, false),
            KindName::Caches => ("Downloaded packages", true, false),
            KindName::Packages => ("Installed packages", true, true),
            KindName::Images => ("Docker images", false, true),
            KindName::Folders => ("Finished folders", false, false),
        };
        let names: Vec<&str> =
            kind.goes.iter().map(|thing| thing.name.as_str()).collect();
        Ok(ShownKind {
            kind: kind.kind,
            name: name.to_owned(),
            ticked,
            up_to,
            bytes: kind.bytes(),
            things: kind.goes.len(),
            mark: Mark::of(&(kind.kind, names))?,
            goes: kind.goes,
            stays: kind.stays,
        })
    }
}

/// What the last looks came to.
#[derive(Default)]
struct Looks {
    last: Option<Found>,
    looking: bool,
    failed: Option<String>,
    freeing: Option<Going>,
    run_failed: Option<String>,
    /// Why the last run without a press failed, where it did.
    unpressed_failed: Option<String>,
}

/// A run that goes on.
#[derive(Clone, Copy)]
struct Going {
    began: At,
    cause: Cause,
}

/// What began a run.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Cause {
    /// The owner's press.
    Press,
    /// The manager's command.
    Command,
    /// The settings.
    Itself,
}

impl Looks {
    /// What the owner read under `marks`; refused for a mark that is not of the last look.
    fn chosen(&self, marks: &[Mark]) -> Result<Vec<Kind>, Refusal> {
        if self.looking {
            return Err(Refusal::new(
                "we are measuring again. Wait for the new numbers",
            ));
        }
        if marks.is_empty() {
            return Err(Refusal::new("nothing is chosen"));
        }
        let shown = || self.last.iter().flat_map(|found| &found.kinds);
        let chosen = marks.iter().map(|mark| {
            shown()
                .find(|kind| kind.mark == *mark)
                .map(|kind| Kind {
                    kind: kind.kind,
                    goes: kind.goes.clone(),
                    stays: Vec::new(),
                })
                .ok_or_else(|| {
                    Refusal::new("the list has changed. Read it again before you delete")
                })
        });
        chosen.collect()
    }
}

/// What a look came to.
#[derive(Clone)]
struct Found {
    looked_at: At,
    kinds: Vec<ShownKind>,
    users_unknown: Option<String>,
    docker_off: bool,
    /// Whether Docker is off, and its machine's settings said what its containers can see.
    by_settings: bool,
}

/// What a look at the disk needs.
pub struct DiskLooker {
    /// The company's settings, read as origin's main holds them.
    pub build: Build,
    /// The account's home.
    pub home: PathBuf,
    /// What runs git, `lsof` and Docker.
    pub runner: Arc<dyn CommandRunner + Send + Sync>,
    /// The time.
    pub clock: Arc<dyn Clock + Send + Sync>,
    /// Who hears that a look is ready.
    pub room: Arc<Room>,
    /// The staff's log, which says whether the owner stopped all work.
    pub store: Arc<ReadStore>,
    /// Where a run writes each step down first.
    pub log: PathBuf,
    /// What the page never shows.
    pub screens: Arc<dyn Screens>,
    /// The machine that Docker runs in; none where no settings describe one.
    pub docker: Option<Arc<dyn OwnersMachine>>,
    /// What no member may delete. A run by itself leaves it; the owner's press and the manager's command delete it.
    pub closes: Arc<dyn Closes>,
}

/// The `disk.look` route's handler, and what deletes at a press or by itself.
#[derive(Clone)]
pub struct DiskLooks(Arc<Kept>);

struct Kept {
    looker: DiskLooker,
    looks: Mutex<Looks>,
}

impl DiskLooks {
    /// The looks of `looker`, none taken yet.
    pub fn of(looker: DiskLooker) -> DiskLooks {
        DiskLooks(Arc::new(Kept {
            looker,
            looks: Mutex::default(),
        }))
    }

    /// Does `work` on a thread of its own.
    fn apart(&self, work: impl FnOnce(&Kept) + Send + 'static) -> Result<(), Refusal> {
        let kept = Arc::clone(&self.0);
        let begun = thread::Builder::new()
            .name("co disk".to_owned())
            .spawn(move || Worker::here().does(|| work(&kept)));
        begun.map(|_| ()).map_err(|error| {
            Refusal::new(format!("the work on the disk didn't start: {error}"))
        })
    }

    /// Does `run` on a thread of its own, as the one that is `going`, and tells the page.
    fn runs(
        &self,
        mut looks: MutexGuard<'_, Looks>,
        going: Going,
        run: impl FnOnce(&DiskLooker) -> Result<(), Refusal> + Send + 'static,
    ) -> Result<(), Refusal> {
        self.apart(move |kept| kept.free(run))?;
        looks.freeing = Some(going);
        drop(looks);
        self.0.looker.room.moved(Part::Disk);
        Ok(())
    }
}

impl OwnersDisk for DiskLooks {
    fn free(&self, marks: &[Mark]) -> Result<At, Refusal> {
        let looker = &self.0.looker;
        let looks = self.0.looks();
        match looks.freeing.map(|going| (going.cause, going.began)) {
            Some((Cause::Press, began)) => return Ok(began),
            Some((Cause::Command, _)) => {
                return Err(Refusal::new(
                    "the manager frees the disk right now. Choose again once it is done",
                ));
            }
            Some((Cause::Itself, _)) => {
                return Err(Refusal::new(
                    "co frees the disk by itself right now. Choose again once it is done",
                ));
            }
            None => {}
        }
        let chosen = looks.chosen(marks)?;
        let began = looker.clock.now().into();
        if looker.stopped(Some(began)) {
            return Err(Refusal::new("you stopped all work, so nothing is deleted"));
        }
        let going = Going {
            began,
            cause: Cause::Press,
        };
        self.runs(looks, going, move |looker| {
            looker.free(&chosen, Some(began), None)
        })?;
        Ok(began)
    }

    fn measure(&self) -> Result<(), Refusal> {
        let mut looks = self.0.looks();
        if looks.looking || looks.freeing.is_some() {
            return Ok(());
        }
        self.apart(Kept::take)?;
        looks.looking = true;
        drop(looks);
        self.0.looker.room.moved(Part::Disk);
        Ok(())
    }
}

impl FreesItself for DiskLooks {
    fn below(&self) -> Result<Option<u64>, Refusal> {
        let build = &self.0.looker.build;
        let rules = build.read_if_there::<DiskRules>(DiskRules::FILE)?;
        Ok(rules
            .and_then(|rules| rules.by_itself)
            .map(|by_itself| by_itself.below()))
    }

    fn begin(&self) -> Result<Option<At>, Refusal> {
        let looker = &self.0.looker;
        let looks = self.0.looks();
        if looks.looking || looks.freeing.is_some() || looker.stopped(None) {
            return Ok(None);
        }
        let began = looker.clock.now().into();
        let going = Going {
            began,
            cause: Cause::Itself,
        };
        self.runs(looks, going, move |looker| looker.free_unpressed(began))?;
        Ok(Some(began))
    }

    fn came_to(&self, began: At) -> Result<CameTo, Refusal> {
        let looks = self.0.looks();
        if looks.looking
            || looks
                .freeing
                .is_some_and(|going| going.cause == Cause::Itself)
        {
            return Ok(CameTo::GoesOn);
        }
        if let Some(why) = &looks.unpressed_failed {
            return Ok(CameTo::Failed(why.clone()));
        }
        drop(looks);
        let runs = self.0.looker.log().runs().map_err(DiskLooker::unlogged)?;
        let ran = runs
            .into_iter()
            .find(|ran| ran.by_itself && ran.began >= began);
        Ok(ran
            .filter(|ran| !ran.went.is_empty() || !ran.lost.is_empty())
            .map_or(CameTo::Nothing, CameTo::Went))
    }

    fn by_press(&self) -> Option<Vec<Gone>> {
        let looks = self.0.looks();
        let last = looks.last.as_ref().filter(|_| looks.failed.is_none())?;
        let kinds = last.kinds.iter().filter(|kind| kind.things > 0);
        Some(
            kinds
                .map(|kind| Gone {
                    kind: kind.kind,
                    things: kind.things,
                    bytes: kind.bytes,
                })
                .collect(),
        )
    }
}

impl EndsFolders for DiskLooks {
    fn round(
        &self,
        work: &Work,
        asked: &BTreeMap<String, u64>,
        github: &dyn GitHub,
    ) -> Result<Option<Round>, Refusal> {
        let looker = &self.0.looker;
        let rules = DiskRules::on_main(&looker.build, &*looker.runner)?;
        let Some(finished) = &rules.finished else {
            return Ok(None);
        };
        if looker.stopped(None) {
            return Ok(None);
        }
        let closed = looker.closes.closed()?;
        let round = Finished {
            disk: &looker.disk(&rules, None),
            rules: finished,
            github,
            address: GITHUB,
            users: &|| looker.users(),
            closed: &*closed,
            stopped: &|| looker.stopped(None),
            work,
            now: looker.clock.now(),
        };
        let log = RunLog::at(looker.log.with_file_name(Round::LOG));
        let kept = looker.log.with_file_name(Answers::FILE);
        // Without them the round looks into each folder.
        let mut answers = match fs::read(&kept).if_there() {
            Ok(text) => text.map_or_else(
                || Ok(Answers::default()),
                |text| serde_json::from_slice(&text).map_err(io::Error::from),
            ),
            Err(error) => Err(error),
        }
        .unwrap_or_else(|error| {
            tracing::warn!(file = %kept.display(), %error, "co_page::disk::DiskLooks::round: the earlier answers do not read");
            Answers::default()
        });
        let round = round
            .round(asked, &mut answers, (!finished.only_names).then_some(&log))
            .map_err(DiskLooker::unread)?;
        let text = serde_json::to_vec(&answers).map_err(io::Error::from);
        if let Err(error) = text.and_then(|text| kept.replace_with(&text)) {
            tracing::warn!(file = %kept.display(), %error, "co_page::disk::DiskLooks::round: the answers are not kept");
        }
        let unkept = |error: &dyn fmt::Display| {
            Refusal::new(format!("what became of the folders is not kept: {error}"))
        };
        let text = serde_json::to_vec(&round).map_err(|error| unkept(&error))?;
        let file = looker.log.with_file_name(Round::FILE);
        file.replace_with(&text).map_err(|error| unkept(&error))?;
        Ok(Some(round))
    }
}

impl Serves for DiskLooks {
    type Route = DiskRoute;
    type Error = Refusal;

    /// The last look at once, while a new one is on its way too.
    fn serve(&self, (): ()) -> Result<DiskStands, Refusal> {
        let free = self.0.looker.home.free_space().map_err(|error| {
            Refusal::new(format!("the disk's free space is not read: {error}"))
        })?;
        let run = self.0.looker.last_run()?;
        let screen = self.0.looker.screens.screen()?;
        let looks = self.0.looks();
        let last = looks.last.clone();
        let facts = DiskFacts {
            looked_at: last.as_ref().map(|found| found.looked_at),
            looking: looks.looking,
            failed: looks.failed.clone(),
            free,
            docker_off: last.as_ref().is_some_and(|found| found.docker_off),
            by_settings: last.as_ref().is_some_and(|found| found.by_settings),
            users_unknown: last.as_ref().and_then(|found| found.users_unknown.clone()),
            freeing: looks.freeing.map(|going| going.began),
            run,
            run_failed: looks.run_failed.clone(),
            docker: self
                .0
                .looker
                .docker
                .as_ref()
                .map(|docker| ShownMachine::from(docker.stands())),
        };
        drop(looks);
        let kinds = last.map(|found| found.kinds).unwrap_or_default();
        let stands = DiskStands { facts, kinds };
        Ok(stands.screened(&screen))
    }
}

impl Kept {
    /// The looks, those of a thread that panicked too: each field is set whole.
    fn looks(&self) -> MutexGuard<'_, Looks> {
        self.looks.lock().whole()
    }

    /// Does `run`, then takes a look at what is left.
    fn free(&self, run: impl FnOnce(&DiskLooker) -> Result<(), Refusal>) {
        let ran = panic::catch_unwind(AssertUnwindSafe(|| run(&self.looker)))
            .unwrap_or_else(|_| Err(Refusal::new("the run panicked")));
        let mut looks = self.looks();
        looks.looking = true;
        looks.run_failed = ran.err().map(|error| {
            tracing::error!(%error, "co disk: a run came to nothing");
            error.to_string()
        });
        let going = looks.freeing.take();
        if going.is_some_and(|going| going.cause == Cause::Itself) {
            looks.unpressed_failed = looks.run_failed.clone();
        }
        drop(looks);
        self.looker.room.moved(Part::Disk);
        self.take();
    }

    /// Takes a look, keeps what it came to, and tells the page.
    fn take(&self) {
        let found = panic::catch_unwind(AssertUnwindSafe(|| self.looker.look()))
            .unwrap_or_else(|_| Err(Refusal::new("the look panicked")));
        let mut looks = self.looks();
        looks.looking = false;
        looks.failed = None;
        match found {
            Ok(found) => looks.last = Some(found),
            Err(error) => {
                tracing::warn!(%error, "co disk: a look came to nothing");
                looks.failed = Some(error.to_string());
            }
        }
        drop(looks);
        self.looker.room.moved(Part::Disk);
    }
}

impl DiskLooker {
    /// Whether the owner's stop of all work holds a run back: any for one that no press began, else one since the press at
    /// `pressed`, his later word than any stop before it. So too where nobody can tell.
    fn stopped(&self, pressed: Option<At>) -> bool {
        self.store
            .roster()
            .inspect_err(|error| tracing::warn!(%error, "co disk: the staff log did not read, so nothing goes"))
            .map_or(true, |roster| {
                roster.hold.as_ref().is_some_and(|hold| {
                    pressed.is_none_or(|pressed| hold.at >= pressed)
                })
            })
    }

    /// What the last run did.
    fn last_run(&self) -> Result<Option<Ran>, Refusal> {
        self.log().last().map_err(DiskLooker::unlogged)
    }

    fn log(&self) -> RunLog {
        RunLog::at(self.log.clone())
    }

    fn unlogged(error: io::Error) -> Refusal {
        Refusal::new(format!("the runs' log does not read: {error}"))
    }

    /// Deletes `chosen` for the press at `pressed`, or for the member `asked_by`.
    fn free(
        &self,
        chosen: &[Kind],
        pressed: Option<At>,
        asked_by: Option<&MemberName>,
    ) -> Result<(), Refusal> {
        let rules = DiskRules::on_main(&self.build, &*self.runner)?;
        self.run(&self.disk(&rules, None), chosen, pressed, asked_by)
    }

    /// Deletes what the settings let go without a press, as a look at `now` finds it, and what a run that was cut off moved
    /// aside.
    fn free_unpressed(&self, now: At) -> Result<(), Refusal> {
        let rules = DiskRules::on_main(&self.build, &*self.runner)?;
        let Some(by_itself) = &rules.by_itself else {
            return Ok(());
        };
        let closed = self.closes.closed()?;
        let unpressed = Unpressed {
            rules: by_itself,
            now: now.into(),
            closed: &*closed,
        };
        let disk = self.disk(&rules, Some(unpressed));
        let look = disk.look(now, &self.users()).map_err(DiskLooker::unread)?;
        self.run(&disk, &look.kinds, None, None)
    }

    fn run(
        &self,
        disk: &Disk<'_>,
        chosen: &[Kind],
        pressed: Option<At>,
        asked_by: Option<&MemberName>,
    ) -> Result<(), Refusal> {
        let run = Run {
            disk,
            asked_by,
            log: &self.log(),
            users: &|| self.users(),
            stopped: &|| self.stopped(pressed),
            clock: &*self.clock,
        };
        run.free(chosen)
            .map_err(|error| Refusal::new(format!("the clean-up stopped: {error}")))
    }

    fn disk<'a>(
        &'a self,
        rules: &'a DiskRules,
        unpressed: Option<Unpressed<'a>>,
    ) -> Disk<'a> {
        Disk {
            rules,
            home: &self.home,
            runner: &*self.runner,
            unpressed,
        }
    }

    fn unread(error: io::Error) -> Refusal {
        Refusal::new(format!("the disk is not read: {error}"))
    }

    /// Who uses what now; while Docker is off, what its containers can see once it is on.
    fn users(&self) -> Result<Users, UsersError> {
        let home = Home::at(&self.home);
        let machine = Machine {
            runner: &*self.runner,
            home: &home,
        };
        let next = self
            .docker
            .as_ref()
            .and_then(|docker| docker.stands().sees_next(&machine));
        Users::now(&*self.runner, next)
    }

    fn look(&self) -> Result<Found, Refusal> {
        let rules = DiskRules::on_main(&self.build, &*self.runner)?;
        let disk = self.disk(&rules, None);
        let users = self.users();
        if let Err(error) = &users {
            tracing::warn!(%error, "co disk: nobody knows who uses what, so everything stays");
        }
        let Look {
            looked_at, kinds, ..
        } = disk
            .look(self.clock.now().into(), &users)
            .map_err(DiskLooker::unread)?;
        let kinds = kinds.into_iter().map(ShownKind::of);
        Ok(Found {
            looked_at,
            kinds: kinds.collect::<Result<_, _>>().map_err(|error| {
                Refusal::new(format!("the look has no mark: {error}"))
            })?,
            users_unknown: users.as_ref().err().map(UsersError::to_string),
            docker_off: matches!(users, Err(UsersError::Docker(_))),
            by_settings: users.is_ok_and(|users| users.docker_off),
        })
    }
}
