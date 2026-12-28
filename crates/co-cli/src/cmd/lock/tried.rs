//! `co lock try`: the daemon, which no lock holds, runs the usual commands under the lock of a commit.

use std::{
    path::PathBuf,
    sync::Arc,
    time::Duration,
};

use co_command::lock::trial::{
    Otherwise,
    Usuals,
};
use co_core::{
    Build,
    Env,
    Home,
    Refusal,
    Sha,
    System,
    daemon::Route,
};
use co_messages::{
    answer::Answer,
    envelope::Asking,
};
use co_store::store::ReadStore;

use crate::{
    cmd::hook::shelltoml::{
        FILE,
        ShellToml,
    },
    main_head::MainHead,
};

/// How long the daemon may take: two runs of a command that ends late, and the laying.
pub(super) const TRIED: Duration = Duration::from_secs(120);

/// The commands a lock is tried with, in the build folder.
const USUAL: &str = "lock-usual.toml";

/// `lock.try`: names each usual command that ends otherwise than it should under the lock of a commit.
pub struct TryRoute;

impl Route for TryRoute {
    const NAME: &'static str = "lock.try";
    type Ask = Sha;
    type Answer = Vec<Otherwise>;
    /// What it lays goes with the try.
    const WRITES: bool = false;
}

/// The locks that the commits of the main checkout hold.
pub struct Tries {
    /// The main checkout.
    pub main: PathBuf,
    /// The home that the lock's paths stand in.
    pub home: Home,
    /// What the commands start with.
    pub env: Env,
    /// The staff, whose roles say whom the laid lock holds.
    pub store: Arc<ReadStore>,
}

impl Tries {
    fn refused(error: impl std::fmt::Display) -> Refusal {
        Refusal::new(format!("co lock try: {error}"))
    }
}

impl Answer<TryRoute> for Tries {
    /// The commands come from the checkout as it stands, the lock alone from `commit`. A member whom the laid lock leaves
    /// out may ask.
    fn answer(&self, asking: &Asking, commit: Sha) -> Result<Vec<Otherwise>, Refusal> {
        let build = Build::at(self.main.join("build"));
        let laid = ShellToml::of(&build).map_err(Tries::refused)?.lock;
        let roster = self.store.roster()?;
        let member = roster.by_session(asking.member.as_str());
        let free = member.is_some_and(|member| {
            laid.is_none_or(|lock| !lock.who.holds(&member.name, &member.role))
        });
        if !free {
            return Err(Tries::refused(
                "the lock holds your commands, so ask a team lead to try one",
            ));
        }
        let table = MainHead::of(&self.env, &self.main)
            .file(commit.as_str(), &format!("build/{FILE}"))?;
        let table: ShellToml = Build::parse(FILE, &table).map_err(Tries::refused)?;
        let lock = table.lock.ok_or_else(|| {
            Tries::refused(format!("build/{FILE} there has no `[lock]`"))
        })?;
        let usuals: Usuals = build
            .read_if_there(USUAL)
            .map_err(Tries::refused)?
            .unwrap_or_default();
        let env = self.env.clone().without_tokens();
        lock.tried(&self.home, &usuals, &env, &System::default())
            .map_err(Tries::refused)
    }
}
