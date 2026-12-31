//! What a task command judges by: the merge gate, the holds, the open questions and the earlier verdicts that count, and
//! the logins it reads GitHub on.

use std::{
    path::PathBuf,
    sync::Arc,
    time::Duration,
};

use co_command::ghapp::{
    AppConfig,
    handed::ByDaemon,
};
use co_core::{
    Build,
    ChangeName,
    Config,
    PullRequestRef,
    QuestionId,
    Refusal,
    Sha,
    TaskId,
    UnreadFiles,
    daemon::{
        Socket,
        ask,
    },
};
use co_github::{
    Carry,
    DaemonReads,
    Gh,
    Git,
    Lent,
    LoginFile as _,
    MainRow,
};
use co_ledger::stages::{
    self,
    Stages,
    StagesRoute,
};
use co_lints::Gap;
use co_messages::{
    question::{
        self,
        Change,
    },
    queue::{
        HeldPr,
        HoldsRoute,
    },
};
use co_review::{
    answers::AsksOwner,
    at_rest::{
        EachMoves,
        EachMovesRoute,
    },
    company::Company,
    holds::{
        HeadLints,
        Holds,
        TellsMoves,
        TellsStages,
    },
    tested::{
        TellsTested,
        Tested,
        TestedRoute,
        UncheckedHead,
    },
};
use co_store::{
    raised::{
        TaskQuestions,
        TellsQuestions,
    },
    roster::{
        Roster,
        Session,
        TellsConversation,
    },
    store::{
        ReadStore,
        Store,
    },
};
use co_watch::{
    lints::{
        LintStopsRoute,
        StopsAsk,
    },
    ownlogin::Refused,
};

use crate::{
    cmd::{
        msg::ANSWER,
        reading::AppReads,
    },
    main_head::MainHead,
};

/// How long a command waits for the stages, which it prints beside its own lines: the daemon has them at once, unless it
/// hangs.
const STAGES: Duration = Duration::from_secs(1);

/// The holds and the lints as the daemon tells them.
struct Told<'c, 'a>(&'c crate::Company<'a>);

impl Holds for Told<'_, '_> {
    fn on(&self, pr: &PullRequestRef) -> Result<Vec<HeldPr>, Refusal> {
        let asked = ask::<HoldsRoute>(self.0.daemon()?, &vec![pr.clone()], ANSWER);
        asked.map_err(|e| Refusal::new(format!("cannot tell whether {pr} is held: {e}")))
    }
}

impl HeadLints for Told<'_, '_> {
    fn stops(
        &self,
        change: &ChangeName,
        head: &Sha,
        passed: &UnreadFiles,
    ) -> Result<Option<Gap>, Refusal> {
        let head = StopsAsk {
            name: change.clone(),
            sha: head.clone(),
            passed: passed.clone(),
        };
        let asked = ask::<LintStopsRoute>(self.0.daemon()?, &head, ANSWER);
        asked.map_err(|e| {
            Refusal::new(format!("whether the lints read it is not known: {e}"))
        })
    }
}

impl TellsTested for Told<'_, '_> {
    fn tested(&self, head: &UncheckedHead) -> Tested {
        let asked = self.0.daemon();
        let asked =
            asked.and_then(|daemon| Ok(ask::<TestedRoute>(daemon, head, ANSWER)?));
        asked.unwrap_or_else(|error| {
            Tested::Owed(format!("whether its tests passed is not known: {error}"))
        })
    }
}

impl TellsQuestions for crate::Company<'_> {
    fn of(&self, tasks: &[TaskId]) -> Result<TaskQuestions, Refusal> {
        let asked = ask::<question::RaisedRoute>(self.daemon()?, &tasks.to_vec(), ANSWER);
        asked.map_err(|e| Refusal::new(format!("cannot tell the open questions: {e}")))
    }
}

impl AsksOwner for crate::Company<'_> {
    fn change(&self, change: &Change) -> Result<QuestionId, Refusal> {
        Ok(ask::<question::ChangeRoute>(self.daemon()?, change, ANSWER)?.id)
    }
}

impl TellsStages for &crate::Company<'_> {
    fn stages(&self) -> Option<Stages> {
        crate::Company::stages(self, None).ok()
    }
}

impl TellsConversation for &crate::Company<'_> {
    fn conversation(&self, roster: &Roster) -> Option<String> {
        self.conversation_by(roster)
            .inspect_err(|error| tracing::warn!(%error, "co: which conversation runs the command is not known"))
            .ok()
            .flatten()
    }
}

impl TellsMoves for &crate::Company<'_> {
    fn moves(&self) -> EachMoves {
        let daemon = self.daemon();
        let told =
            daemon.and_then(|daemon| Ok(ask::<EachMovesRoute>(daemon, &(), ANSWER)?));
        told.inspect_err(|error| tracing::warn!(%error, "co: whose rows wait for an answer or a run is not known"))
            .unwrap_or_default()
    }
}

impl crate::Company<'_> {
    /// The company co-review acts on: this call's config, build and session over `store`. It carries no earlier
    /// verdicts, which only a verdict and a PR's commands read; the status.md each other write leaves asks the carry
    /// about none.
    pub(crate) fn acting<'s>(&'s self, store: &'s Store) -> Result<Company<'s>, Refusal> {
        self.over(store)
    }

    /// How far each open row of `task` is, or of every open task without one, as the daemon tells it.
    pub(crate) fn stages(&self, task: Option<&TaskId>) -> Result<Stages, Refusal> {
        let asked = ask::<StagesRoute>(
            self.daemon()?,
            &stages::Ask {
                task: task.cloned(),
            },
            STAGES,
        );
        asked.map_err(|e| {
            Refusal::new(format!(
                "how far the subtasks are is not known yet, so ask again in a minute: {e}"
            ))
        })
    }

    /// [`crate::Company::acting`] with the verdicts that count, for a record that a merge judges again.
    pub(crate) fn judging<'s>(
        &'s self,
        store: &'s Store,
    ) -> Result<Company<'s>, Refusal> {
        Ok(Company {
            carry: Box::new(self.carry()?.map(Lent::lenient)),
            ..self.acting(store)?
        })
    }

    /// [`Company::acting`] for who only looks.
    pub(crate) fn looking(&self) -> Result<Company<'_, ReadStore>, Refusal> {
        self.over(&**self.reader()?)
    }

    /// [`crate::Company::looking`] for a look that decides nothing: without the daemon's answer it is shown all the same,
    /// under a line that says which earlier verdicts are not known.
    pub(crate) fn showing(&self) -> Result<Company<'_, ReadStore>, Refusal> {
        Ok(Company {
            carry: Box::new(self.carry()?.map(Lent::lenient)),
            ..self.looking()?
        })
    }

    /// [`crate::Company::looking`] with the verdicts that count.
    pub(crate) fn reviewing(&self) -> Result<Company<'_, ReadStore>, Refusal> {
        Ok(Company {
            carry: Box::new(self.carry()?),
            ..self.looking()?
        })
    }

    /// [`crate::Company::acting`] for who opens a task. In a terminal outside every session the first task of an empty
    /// store is opened in the daemon's name, and waits for its manager.
    pub(crate) fn opening<'s>(
        &'s self,
        store: &'s Store,
    ) -> Result<Company<'s>, Refusal> {
        let Err(refused) = self.session() else {
            return self.acting(store);
        };
        // In the company's own store the kernel names the session, so variables that still name one there count for nothing.
        match self.copy_folder().is_none() && store.is_new()? {
            true => self.over_as(store, Session::watcher()),
            false => Err(refused),
        }
    }

    fn over<'s, S>(&'s self, store: &'s S) -> Result<Company<'s, S>, Refusal> {
        self.over_as(store, self.session()?.clone())
    }

    fn over_as<'s, S>(
        &'s self,
        store: &'s S,
        session: Session,
    ) -> Result<Company<'s, S>, Refusal> {
        Ok(Company {
            config: self.config()?,
            build: self.build(),
            store,
            session,
            carry: Box::new(None::<Carry<'_>>),
            holds: Box::new(Told(self)),
            lints: Box::new(Told(self)),
            tests: Box::new(Told(self)),
            questions: Box::new(self),
            stages: Box::new(self),
            moves: Box::new(self),
            conversation: Box::new(self),
        })
    }

    /// This call's config with the merge gate as origin/main holds it: what decides a merge.
    pub(crate) fn gated(&self) -> Result<Config, Refusal> {
        MainHead::of(self.env(), &self.main_checkout()?).gated(self.config()?)
    }

    /// The main branches whose checks are watched, as origin/main holds them.
    pub(crate) fn mains(&self) -> Result<Vec<MainRow>, Refusal> {
        let checkout = self.main_checkout()?;
        let main = MainHead::of(self.env(), &checkout);
        main.mains(&main.pin()?)
    }

    /// The company's App: the daemon hands out its tokens.
    pub(crate) fn app(&self) -> ByDaemon<Socket, Build> {
        let socket = self.socket().inspect_err(
            |error| tracing::debug!(%error, "co: no daemon to ask for a token"),
        );
        ByDaemon {
            daemon: socket.ok().cloned(),
            own: self.build().clone(),
            call: None,
        }
    }

    /// GitHub for a member's command: read as the App where that shows all, else by the daemon, which holds the owner's
    /// login.
    pub(crate) fn github(&self) -> Result<DaemonReads<Socket, Gh>, Refusal> {
        let named = AppConfig::named(self.build());
        let daemon = self
            .socket()
            .inspect_err(|error| tracing::debug!(%error, "co: no daemon to read GitHub"));
        Ok(DaemonReads {
            app: self.owners_github()?.app_alone(),
            // A company without an App has no accounts whose repositories the daemon could read for a member.
            daemon: daemon.ok().filter(|_| named).cloned(),
            open: (!self.env().login_closed())
                .then(|| self.owners_github())
                .transpose()?,
        })
    }

    /// GitHub through the main checkout's own `gh`, never a member's shim, read as the App where it is installed and on
    /// the owner's login for the rest: for what acts on that login, and for what no member's session starts.
    pub(crate) fn owners_github(&self) -> Result<Gh, Refusal> {
        let reads = AppReads {
            build: self.build().clone(),
            app: Arc::new(self.app()),
            refused: Refused::default(),
        };
        Ok(reads.github(self.real_tool("gh")?))
    }

    /// A checkout through the main checkout's own `git`, never a member's shim.
    pub(crate) fn git(&self) -> Result<Git, Refusal> {
        Ok(Git::new(self.real_tool("git")?))
    }

    /// The program `name` the main checkout finds past the company's shims.
    fn real_tool(&self, name: &str) -> Result<PathBuf, Refusal> {
        Ok(self.env().real_tool(name, &self.main_checkout()?))
    }

    /// The GitHub a read of PR states asks: none on a `CO_STORE` folder, whose PRs GitHub does not hold.
    pub(crate) fn pr_states(&self) -> Result<Option<DaemonReads<Socket, Gh>>, Refusal> {
        match self.copy_folder() {
            Some(_) => Ok(None),
            None => self.github().map(Some),
        }
    }

    /// Which earlier verdicts count at a PR's commit, as the daemon tells it; none on a `CO_STORE` folder, whose PRs
    /// GitHub does not hold.
    pub(crate) fn carry(&self) -> Result<Option<Lent<'_>>, Refusal> {
        Ok(match self.copy_folder() {
            Some(_) => None,
            None => Some(Lent::new(self.daemon()?, Carry::monotonic())),
        })
    }
}
