use std::{
    hash::{
        BuildHasher as _,
        Hasher as _,
        RandomState,
    },
    sync::Arc,
};

use co_core::{
    Build,
    PullRequestRef,
    Refusal,
};
use co_ledger::Projects;
use co_review::{
    answers::AuthorsSides,
    company::CompanyError,
    design::Briefs as _,
};
use co_store::store::ReadStore;
use co_watch::{
    calls::{
        self,
        Calls,
        KnowsSides,
    },
    duty::Records,
    recalls::Pushes,
};

use super::Starting;
use crate::cmd::daemon::{
    common::Common,
    designs::ToldDesigns,
    serves::Serves,
};

/// What a call says beside the request: the other sides of its bonds, by its author's answers, or what a design is of.
struct Bonded {
    store: Arc<ReadStore>,
    build: Build,
}

impl KnowsSides for Bonded {
    fn sides(&self, task: &str, pr: &PullRequestRef) -> Vec<String> {
        let sides = AuthorsSides::of(&*self.store, task, pr).unwrap_or_else(|error| {
            tracing::warn!(%error, %pr, "co daemon: what a request does one thing with did not read");
            AuthorsSides::default()
        });
        sides.0.iter().map(ToString::to_string).collect()
    }

    fn brief(&self, task: &str, rows: &[String]) -> String {
        let brief = Projects::of(&self.build)
            .map_err(CompanyError::from)
            .and_then(|projects| self.store.brief(task, rows, &projects));
        brief.unwrap_or_else(|error| {
            tracing::warn!(%error, task, "co daemon: what a design is of did not read");
            format!("What it is of did not read: `co plan {task}` and `co decision list {task}` print it.")
        })
    }
}

impl Starting<'_> {
    /// Starts [`Calls`], where the settings have reviewers called.
    pub(crate) fn calls(&mut self) -> Result<(), Refusal> {
        let Common {
            daemon,
            staff,
            calls,
            board,
            drafts,
            checks,
            next,
            idle,
            ..
        } = self.common;
        let calls = Calls {
            staff: Arc::clone(staff),
            store: Arc::clone(&daemon.store),
            sends: self.duties.sends.clone(),
            github: daemon.github(),
            checks: Arc::clone(checks),
            carry: Arc::clone(&daemon.carry),
            settings: daemon.settings.clone(),
            attendance: self.present()?,
            news: calls.clone(),
            board: board.clone(),
            pushes: Pushes(
                Records::of(&daemon.home, &daemon.id)
                    .folder
                    .join(Pushes::FILE),
            ),
            sides: Arc::new(Bonded {
                store: Arc::clone(daemon.store.reading()),
                build: daemon.build.clone(),
            }),
            designs: Arc::new(ToldDesigns {
                store: Arc::clone(&daemon.store),
                settings: daemon.settings.clone(),
                asks: daemon.serves == Serves::Company,
            }),
            yes: daemon.yes(),
            drafts: Arc::clone(drafts),
            sizes: Arc::new(daemon.machine(staff)),
            idle: Arc::clone(idle),
            exchange: next.clone(),
            // The standard library seeds its hashers by chance.
            seed: RandomState::new().build_hasher().finish(),
            looked: calls::Looked::default(),
        };
        self.start(calls)?;
        Ok(())
    }
}
