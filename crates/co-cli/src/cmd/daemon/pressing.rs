//! What a press of the owner's page reads on GitHub and starts there, as the daemon does both.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::time::Duration;
use std::{env, fs, io, slice, thread};

use co_command::ghapp::{App, AppConfig, Mint as _};
use co_core::{
    Acts, ActsError, Approvals, Build, Buttons, Config, Doer, PullRequestRef, Refusal, Repo, SystemClock, WATCHER,
};
use co_github::{Act, ActError, Acting, AppSignIn, AskAgain, Before, Carry, Doers, Gh, Known, Programs, Seen};
use co_messages::button::fixed::Look;
use co_messages::members::Staff;
use co_messages::messages::room::Room;
use co_messages::msg::buttons::KeptButtons;
use co_messages::msg::press::routes::Presses;
use co_messages::msg::press::words_alone::WordsAlone;
use co_messages::msg::press::{Busy, Looks, Pressing};
use co_messages::queue::HeldPr;
use co_review::company::Company;
use co_review::holds::Holds;
use co_store::roster::Session;
use co_store::store::Store;
use co_watch::event::GitHubEvent;
use co_watch::prs::Hears;

use super::{Daemon, RoomQuestions};

/// The folder of the acts' locks in the daemon's state folder.
const LOCKS: &str = "acts";

/// The App `app.toml` of this build names, read at each act.
struct Signs(Build);

impl AppSignIn for Signs {
    fn token(&self, repo: &Repo) -> Result<String, String> {
        AppConfig::load(&self.0)
            .and_then(|config| App::new(config).token(&repo.to_string()))
            .map_err(|error| error.to_string())
    }
}

/// The company's doers, over what the daemon holds.
struct DaemonDoers {
    github: Arc<Gh>,
    build: Build,
    approvals: Approvals,
    /// The folder of the company's own programs.
    programs: PathBuf,
    home: PathBuf,
    locks: PathBuf,
}

impl DaemonDoers {
    fn doers(&self) -> Doers<'_, Signs, SystemClock> {
        Doers {
            github: &self.github,
            app: Signs(self.build.clone()),
            programs: Programs {
                folder: self.programs.clone(),
                home: self.home.clone(),
                approvals: &self.approvals,
            },
            locks: self.locks.clone(),
            again: AskAgain::default(),
            clock: SystemClock,
        }
    }
}

impl Acting for DaemonDoers {
    fn before(&self, act: &Act, doer: &Doer) -> Result<Before, ActError> {
        self.doers().before(act, doer)
    }

    fn start(&self, act: &Act, doer: &Doer, before: &Before) -> Seen {
        self.doers().start(act, doer, before)
    }

    fn seen(&self, act: &Act, before: &Before, link: Option<&str>) -> Seen {
        self.doers().seen(act, before, link)
    }
}

/// An act as GitHub and the store tell of it, read anew for each look.
struct LiveLooks {
    github: Arc<Gh>,
    config: Config,
    build: Build,
    store: Arc<Store>,
    known: Known,
    room: Arc<Room>,
}

/// The holds in the daemon's own mailroom.
struct RoomHolds<'l>(&'l LiveLooks);

impl Holds for RoomHolds<'_> {
    fn on(&self, pr: &PullRequestRef) -> Result<Vec<HeldPr>, Refusal> {
        let LiveLooks { room, store, .. } = self.0;
        Ok(room.held(&store.reach()?.directory, slice::from_ref(pr)))
    }
}

impl Looks for LiveLooks {
    fn look(&self, act: &Act) -> Result<Look, Refusal> {
        let mut company = Company {
            config: &self.config,
            build: &self.build,
            store: &self.store,
            session: Session {
                id: WATCHER.to_owned(),
                claude: None,
            },
            carry: Box::new(None::<Carry<'_>>),
            holds: Box::new(RoomHolds(self)),
            questions: Box::new(RoomQuestions(&self.room)),
        };
        let carry = Carry::new(&*self.github, self.known.clone(), Carry::monotonic());
        // A sentence that can't be read is left out; the act stays what it is.
        let buttons = self.build.buttons().unwrap_or_else(|error| {
            tracing::error!(%error, "co daemon: the page's buttons say nothing of what they do");
            Buttons::default()
        });
        Ok(company.look_at(&self.github, Some(carry), &buttons, act)?)
    }

    fn after_a_step(&self, act: &Act) -> Result<Look, Refusal> {
        let mut last = None;
        AskAgain::default().until(|| matches!(last.insert(self.look(act)), Ok(Look::Ready(_))));
        last.unwrap_or_else(|| self.look(act))
    }
}

impl Daemon {
    /// What the page's buttons do, for the company's daemon alone: one over a copy of the store must start nothing on
    /// GitHub. None, with an error in the log, where nobody can tell who does an act.
    pub fn buttons(&self, room: &Arc<Room>, github: &Arc<Gh>, staff: Arc<dyn Staff>) -> Option<Pressing> {
        if !self.company {
            return None;
        }
        self.pressing(room, github, &staff)
            .inspect_err(|error| tracing::error!(%error, "co daemon: the page's buttons take no press"))
            .ok()
    }

    fn pressing(&self, room: &Arc<Room>, github: &Arc<Gh>, staff: &Arc<dyn Staff>) -> Result<Pressing, ActsError> {
        let program = env::current_exe()
            .and_then(fs::canonicalize)
            .map_err(ActsError::Program)?;
        let doers = DaemonDoers {
            github: Arc::clone(github),
            build: self.build.clone(),
            approvals: self.config.approvals.clone(),
            programs: Acts::beside(&program),
            home: self.home.path().to_owned(),
            locks: self.home.state_dir(&self.id).join(LOCKS),
        };
        let looks = LiveLooks {
            github: Arc::clone(github),
            config: self.config.clone(),
            build: self.build.clone(),
            store: Arc::clone(&self.store),
            known: Known::home(&self.home),
            room: Arc::clone(room),
        };
        Ok(Pressing {
            room: Arc::clone(room),
            staff: Arc::clone(staff),
            store: Arc::clone(&self.store),
            clock: Arc::new(SystemClock),
            acts: Arc::new(Acts::installed(&self.build)?),
            looks: Arc::new(looks),
            acting: Arc::new(doers),
            secrets: Arc::new(self.config.approvals.clone()),
            busy: Busy::default(),
        })
    }
}

/// Hears of the acts that were pressed and have not ended.
pub struct PressNews {
    room: Arc<Room>,
    news: SyncSender<()>,
}

impl PressNews {
    /// What hears GitHub's events, and where it tells of one that may be about an open press over `room`.
    pub fn of(room: Arc<Room>) -> (PressNews, Receiver<()>) {
        let (news, heard) = mpsc::sync_channel(1);
        (PressNews { room, news }, heard)
    }
}

impl Hears for PressNews {
    fn hear(&self, event: &GitHubEvent) {
        let about = |act: &Act| {
            let number = act.pr().map(|pr| pr.number);
            *act.repo() == event.repo
                && ((number.is_some() && number == event.number) || event.head.as_ref() == Some(act.head()))
        };
        let open = |act: Option<Act>| act.is_some_and(|act| about(&act));
        if self
            .room
            .read(|mailroom| mailroom.open_presses().any(|press| open(press.act())))
        {
            // One that waits already covers this one.
            let _ = self.news.try_send(());
        }
    }
}

/// What takes what the owner sends from the page.
#[derive(Clone)]
pub enum Takes {
    /// The company's daemon: words and presses.
    All(Presses),
    /// One over a copy of the store: words alone.
    Words(WordsAlone),
}

impl Takes {
    /// Goes on with what came from the page.
    fn tend(&self) {
        match self {
            Takes::All(presses) => presses.tend(),
            Takes::Words(alone) => alone.words.tend(),
        }
    }

    /// Where each button stands; none over a copy, which has none.
    pub fn buttons(&self) -> Option<Arc<KeptButtons>> {
        match self {
            Takes::All(presses) => Some(Arc::clone(&presses.buttons)),
            Takes::Words(_) => None,
        }
    }
}

/// What takes the page's presses and words, and what tells of the acts.
pub struct Tended {
    /// What takes them.
    pub takes: Takes,
    /// What [`PressNews`] tells.
    pub heard: Receiver<()>,
}

impl Tended {
    /// How long an open press waits without an event before GitHub is asked: one may be lost, and a late act sends none.
    const PERIOD: Duration = Duration::from_secs(60);

    /// Goes on with what the last daemon left, then with each act as it ends, on a thread of its own; another one reads
    /// where the buttons stand. The log has to be open.
    pub fn follow(self) -> io::Result<()> {
        let Tended { takes, heard } = self;
        if let Some(buttons) = takes.buttons() {
            thread::Builder::new()
                .name("co buttons".to_owned())
                .spawn(move || buttons.follow())?;
        }
        let follow = move || {
            loop {
                takes.tend();
                if heard.recv_timeout(Self::PERIOD) == Err(mpsc::RecvTimeoutError::Disconnected) {
                    return;
                }
            }
        };
        thread::Builder::new()
            .name("co presses".to_owned())
            .spawn(follow)
            .map(drop)
    }
}
