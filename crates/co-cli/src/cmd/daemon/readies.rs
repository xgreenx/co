//! What marks a draft in line ready for its author: the checks of their own `gh pr ready`, made anew in the daemon.

use std::{
    path::PathBuf,
    sync::Arc,
};

use co_core::{
    Build,
    Env,
    PullRequestRef,
    Refusal,
    Sha,
    ShortSha as _,
    daemon::Serves as _,
};
use co_github::{
    Gh,
    GitHub as _,
};
use co_lints::LintRules;
use co_review::company::Company;
use co_store::{
    settings::Settings,
    store::ReadStore,
};
use co_watch::{
    callersindex::Reviewed,
    crowded::{
        Marks,
        Stands,
    },
    lints::{
        LintAsk,
        LintsServed,
    },
    standings::OpenRequests,
};

use super::Daemon;
use crate::cmd::{
    daemon::serves::Serves,
    update::live::CompanyRequests,
};

/// Marks drafts ready through the company's App.
pub struct Readies {
    /// Reads the request.
    pub github: Arc<Gh>,
    /// Look at its change.
    pub lints: LintsServed,
    /// The tasks, which hold what its author is asked.
    pub store: Arc<ReadStore>,
    /// The settings that stand.
    pub settings: Settings,
    /// Their folder, which says what each lint does.
    pub build: Build,
    /// The company's checkout.
    pub main: PathBuf,
    /// Whether it serves the company: a copy or a rehearsal marks nothing on GitHub.
    pub acts: bool,
}

impl Readies {
    /// That of `daemon`, which reads a request on `github`; `standings` tells whose head is built.
    pub(crate) fn of(
        daemon: &Daemon,
        github: &Arc<Gh>,
        standings: &Arc<OpenRequests>,
    ) -> Readies {
        Readies {
            github: Arc::clone(github),
            lints: LintsServed {
                linter: daemon.linter.clone(),
                reviewed: Arc::clone(standings) as Arc<dyn Reviewed>,
            },
            store: Arc::clone(daemon.store.reading()),
            settings: daemon.settings.clone(),
            build: daemon.build.clone(),
            main: daemon.main.clone(),
            acts: daemon.serves == Serves::Company,
        }
    }
}

impl Marks for Readies {
    fn stands(&self, pr: &PullRequestRef, head: &Sha) -> Result<Stands, Refusal> {
        let read = self.github.pull_request(
            Some(&pr.to_string()),
            Some(&pr.repo),
            &self.main,
        )?;
        if read.head_sha != *head {
            return Ok(Stands::Held(format!(
                "you asked at {}, and its last commit is {} now",
                head.short_sha(),
                read.head_sha.short_sha()
            )));
        }
        let rules = LintRules::of(&self.build).map_err(Refusal::of)?;
        // Lints that did not look found nothing out: the draft waits for the next look.
        let linted = LintAsk::of(&read).map(|ask| self.lints.serve(ask));
        let linted = linted.transpose().map_err(Refusal::of)?;
        if let Some(linted) = &linted {
            if linted.is_unlooked(&rules) {
                return Ok(Stands::Unbuilt);
            }
            if let Some(refused) = linted.refused(&rules) {
                return Ok(Stands::Held(format!(
                    "each of these is mended first:\n{refused}"
                )));
            }
        }
        let set = self.settings.now();
        let company = Company::watcher(&set.config, &set.build, &*self.store);
        let linted = linted.as_ref().filter(|_| rules.ask());
        let why = company
            .stays_draft(&*self.github, &read, linted)
            .map_err(Refusal::of)?;
        Ok(why.map_or(Stands::Free, Stands::Held))
    }

    fn ready(&self, pr: &PullRequestRef) -> Result<(), Refusal> {
        if !self.acts {
            return Err(Refusal::new("this daemon marks no request ready"));
        }
        let env = Env::current();
        CompanyRequests {
            main: &self.main,
            env: &env,
        }
        .ready(pr)
    }
}
