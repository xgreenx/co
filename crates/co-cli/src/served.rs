//! Which company a command runs against: its main checkout, its store or the copy in place of it, its settings and the
//! daemon that serves it.

use std::{
    ffi::OsString,
    path::{
        Component,
        Path,
        PathBuf,
    },
    time::Duration,
};

use co_core::{
    Build,
    Config,
    Home,
    Refusal,
    System,
    company::Settings,
    daemon::{
        self,
        Daemon,
        Socket,
        StoreId,
        StoreKind,
    },
};
use co_messages::queue::{
    Item,
    OpenRoute,
};
use co_store::store::{
    LiveStore,
    Store,
};

use crate::{
    Company,
    Copied,
    cmd::{
        env_file::{
            EnvFile,
            StartLine,
        },
        msg::Desk,
    },
};

/// How long a forward step waits for the daemon to name its caller's open items.
const QUEUE_DEADLINE: Duration = Duration::from_secs(10);

impl Company<'_> {
    /// The main checkout, whose `.tasks` is the company's store: found once per call.
    pub fn main_checkout(&self) -> Result<PathBuf, Refusal> {
        if let Some(main) = self.main.get() {
            return Ok(main.clone());
        }
        let main = Company::main_checkout_of(&self.build)?;
        Ok(self.main.get_or_init(|| main).clone())
    }

    /// The main checkout `build` lies in.
    pub(crate) fn main_checkout_of(build: &Build) -> Result<PathBuf, Refusal> {
        build
            .main_checkout(&System::default())
            .map_err(|e| Refusal::new(format!("no main checkout: {e}")))
    }

    /// Whether this binary may open a company's own store. One that serves the sample is refused: its owner is no word
    /// of that store, so it would read the company's rows wrongly and write wrong ones.
    pub fn serves_one() -> Result<(), Refusal> {
        match Settings::sample() {
            true => Err(Refusal::new(
                "this co is built with the sample's settings and opens no company's store: name a copy in CO_STORE, \
                 or run the co that `co update` installed",
            )),
            false => Ok(()),
        }
    }

    /// The home of the store's daemon, whose Claude Code records and transcripts tell each member's conversation:
    /// `HOME`'s beside a `CO_STORE` folder, else the user database's, which a command cannot redirect by setting
    /// `HOME`.
    pub fn records_home(&self) -> Result<Home, Refusal> {
        match self.copy()? {
            Some(_) => Ok(self.home()?.clone()),
            None => Company::user_home(),
        }
    }

    /// The folder `CO_STORE` names; none where it is unset or empty.
    pub(crate) fn copy_folder(&self) -> Option<&OsString> {
        Desk::copy(self.env)
    }

    /// The copy of the store `CO_STORE` names, on which the environment names the session; none without it.
    /// Refused when it is the company's own store, the main checkout's `.tasks`, or a folder inside it, whose writes
    /// the store's next commit could take ([`LiveStore::holds`]), or when it climbs by `..`. The copy keeps its own
    /// writes out of the company's store too, through a link inside it ([`Store::beside`]). A build in no checkout
    /// has no company store, which a command without the variable refuses.
    pub(crate) fn copy(&self) -> Result<Option<Copied<'_>>, Refusal> {
        let Some(folder) = self.copy_folder().map(Path::new) else {
            Desk::renamed(self.env)?;
            return Ok(None);
        };
        if folder.components().any(|part| part == Component::ParentDir) {
            return Err(Refusal::new(format!(
                "CO_STORE {}: name the folder without `..`",
                folder.display()
            )));
        }
        let Ok(main) = self.main_checkout() else {
            return Ok(Some(Copied { folder, live: None }));
        };
        let store = Store::company_folder(&main);
        let live = LiveStore::at(&store);
        match live.is_some_and(|live| live.holds(folder)) {
            true => Err(Refusal::new(format!(
                "CO_STORE names the company's store, {}, or a folder in it: it takes a copy",
                store.display()
            ))),
            false => Ok(Some(Copied { folder, live })),
        }
    }

    /// The company's config, from the build folder.
    pub fn config(&self) -> Result<&Config, Refusal> {
        if let Some(config) = self.config.get() {
            return Ok(config);
        }
        let config = Config::load(&self.build)?;
        Ok(self.config.get_or_init(|| config))
    }

    /// The co daemon serving the store.
    pub fn daemon(&self) -> Result<&dyn Daemon, Refusal> {
        Ok(self.socket()?)
    }

    /// Has the daemon write `line` into `file`, a file of this session's start.
    pub(crate) fn starts(&self, file: EnvFile, line: StartLine) -> Result<(), Refusal> {
        Ok(file.asks(self.socket()?, line)?)
    }

    /// The socket of the daemon serving the store, where [`Socket::of`] names it: a `CO_STORE` copy's under the
    /// home `HOME` names, the company's under the user database's.
    pub fn socket(&self) -> Result<&Socket, Refusal> {
        if let Some(socket) = self.daemon.get() {
            return Ok(socket);
        }
        let (id, kind) = self.served()?;
        let socket = Socket::of(&id, kind)?;
        Ok(self.daemon.get_or_init(|| socket))
    }

    /// The store the servers serve, and which one it is.
    pub(crate) fn served(&self) -> Result<(StoreId, StoreKind<'_>), Refusal> {
        let id = StoreId::of(self.reader()?.root())?;
        let kind = match self.copy()? {
            Some(_) => StoreKind::Copy(self.home()?),
            None => StoreKind::Company,
        };
        Ok((id, kind))
    }

    /// The caller's open items, as the daemon names them.
    pub fn queue(&self) -> Result<Vec<Item>, Refusal> {
        daemon::ask::<OpenRoute>(self.daemon()?, &(), QUEUE_DEADLINE)
            .map_err(|e| Refusal::new(format!("cannot read your queue: {e}")))
    }
}
