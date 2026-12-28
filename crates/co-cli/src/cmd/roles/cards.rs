//! Who lays the role cards of a checkout: the daemon those of the company's main one, a command those of any other.

use std::{
    path::{
        Path,
        PathBuf,
    },
    sync::Arc,
    time::Duration,
};

use co_core::{
    Build,
    Env,
    Refusal,
    Sha,
    company::CHECKOUT,
    daemon::{
        Caller,
        Handler,
        Reply,
        Route,
        ask,
    },
};
use co_github::{
    Git,
    GitReads as _,
};
use co_messages::answer::Identify;
use co_roles::roles::{
    Catalog,
    Lay,
    Members,
    Pass,
    Personality,
    PinStateError,
    Roles,
    Served,
};
use co_store::store::ReadStore;
use serde_json::value::RawValue;

use super::Run;
use crate::Company;

/// How long the daemon may take, which fetches a new version of the texts first.
const LAID: Duration = Duration::from_secs(60);

/// `roles.lay`: lays cards of the main checkout.
pub struct CardsRoute;

impl Route for CardsRoute {
    const NAME: &'static str = "roles.lay";
    type Ask = Lay;
    type Answer = Served;
    /// Asked again it finds them laid.
    const WRITES: bool = false;
}

/// The cards of the company's main checkout.
pub struct Cards {
    /// The main checkout.
    pub main: PathBuf,
    /// The tasks and the staff, whom the cards are kept for.
    pub store: Arc<ReadStore>,
    /// Names the member who asks.
    pub identify: Arc<dyn Identify>,
}

impl Cards {
    fn lay(&self, lay: &Lay) -> Result<Served, Refusal> {
        let build = Build::at(self.main.join("build"));
        let catalog = Catalog::load(&build).map_err(Run::refuse)?;
        let personality = Personality::new(&self.main, catalog.texts.clone(), None)
            .map_err(Run::refuse)?;
        let git = Git::new(Env::current().real_tool("git", &self.main));
        let states = |root: &Path, commit: &Sha| {
            git.pin_state(root, commit).map_err(PinStateError::from)
        };
        let roles = Roles {
            root: &self.main,
            personality: &personality,
            pin_state: &states,
        };
        Run::lay_in(&roles, lay, || {
            Ok(Members {
                store: &self.store,
                catalog: &catalog,
                called: build.role_names().map_err(Run::refuse)?,
            })
        })
    }
}

impl Handler for Cards {
    fn routes(&self) -> &'static [&'static str] {
        &[CardsRoute::NAME]
    }

    /// What is laid of the checkout's own pins is the same whoever asks: a session of nobody on the staff starts there
    /// too. Whom a pin is kept for is a member's to say.
    fn handle(&self, caller: &Caller, _: &str, ask: &RawValue) -> Reply<Box<RawValue>> {
        CardsRoute::reply(ask, |lay| {
            if let Lay::Kept { .. } | Lay::Released(_) = lay {
                self.identify.asking(caller)?;
            }
            self.lay(&lay)
        })
    }
}

impl Run<'_, '_> {
    /// Lays `lay` in the checkout of `roles`, by this process itself.
    fn lay_in<'m>(
        roles: &Roles<'_>,
        lay: &Lay,
        members: impl FnOnce() -> Result<Members<'m>, Refusal>,
    ) -> Result<Served, Refusal> {
        match lay {
            Lay::Missing => roles.serve(Pass::New).map_err(Run::refuse),
            Lay::Differing => roles.serve(Pass::Verify).map_err(Run::refuse),
            Lay::Kept { commit, name } => {
                members()?.keep(roles, commit, name).map_err(Run::refuse)
            }
            Lay::Released(task) => members()?.let_go(roles, task).map_err(Run::refuse),
        }
    }
}

impl Company<'_> {
    /// Whether `root` is the company's main checkout, whose cards every member reads.
    fn is_main(&self, root: &Path) -> Result<bool, Refusal> {
        let main = self.home()?.path().join(&*CHECKOUT).canonicalize().ok();
        Ok(main.is_some() && main == root.canonicalize().ok())
    }

    /// Has `lay` laid in the checkout of `roles`, for members in the positions of `catalog`. In the main one the daemon
    /// does it, and nobody where all of it is laid; beside a copy of the store no daemon serves that one.
    pub(super) fn lays(
        &self,
        roles: &Roles<'_>,
        lay: &Lay,
        catalog: Option<&Catalog>,
    ) -> Result<Served, Refusal> {
        if self.copy_folder().is_some() || !self.is_main(roles.root)? {
            return Run::lay_in(roles, lay, || {
                let catalog = catalog.ok_or_else(|| Run::refuse("no roles are read"))?;
                self.members_in(catalog)
            });
        }
        let laid = match lay {
            Lay::Missing => roles.laid(),
            Lay::Kept { commit, name } => roles.keeps(commit, name),
            Lay::Differing | Lay::Released(_) => Ok(false),
        };
        if laid.map_err(Run::refuse)? {
            return Ok(Served::default());
        }
        ask::<CardsRoute>(self.daemon()?, lay, LAID).map_err(|e| {
            Run::refuse(format_args!(
                "the daemon alone lays the cards of the main checkout: {e}"
            ))
        })
    }

    /// The members in the store, in the positions of `catalog`.
    pub(super) fn members_in<'m>(
        &'m self,
        catalog: &'m Catalog,
    ) -> Result<Members<'m>, Refusal> {
        Ok(Members {
            store: self.reader()?,
            catalog,
            called: self.build().role_names().map_err(Run::refuse)?,
        })
    }
}
