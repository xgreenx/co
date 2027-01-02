//! What marks a draft in line ready for its author: the checks of their own `gh pr ready`, made anew in the daemon.

use std::{
    fmt,
    path::PathBuf,
    sync::Arc,
};

use co_callers::{
    Answer,
    Asked,
    Found,
    Shelf,
};
use co_core::{
    Build,
    Env,
    Globs,
    Home,
    PullRequestRef,
    Refusal,
    Sha,
    ShortSha as _,
    System,
    daemon::Serves as _,
};
use co_github::{
    Gh,
    GitHub as _,
};
use co_lints::{
    Gap,
    KeptRules,
    LintRules,
};
use co_review::{
    answers::{
        Callers,
        CodeChecks,
    },
    company::Company,
};
use co_run::Runs;
use co_store::{
    settings::Settings,
    store::ReadStore,
    task::Tasks as _,
};
use co_watch::{
    callersindex::Reviewed,
    crowded::{
        DraftPlaces,
        Marks,
        NewDraft,
        Stands,
    },
    lints::{
        KeptServed,
        LintAsk,
        LintError,
        Linter,
        LintsServed,
        ToDraft,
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
    /// Run the checks that its repository keeps on it.
    pub kept: KeptServed,
    /// The tasks, which hold what its author is asked.
    pub store: Arc<ReadStore>,
    /// The settings that stand.
    pub settings: Settings,
    /// Their folder, which says what each lint does.
    pub build: Build,
    /// Whose queue tells which pushes are still checked.
    pub home: Home,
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
                looks: daemon.head_looks.clone(),
            },
            kept: KeptServed {
                linter: daemon.linter.clone(),
                reviewed: Arc::clone(standings) as Arc<dyn Reviewed>,
                runs: Arc::clone(&daemon.kept_runs),
            },
            store: Arc::clone(daemon.store.reading()),
            settings: daemon.settings.clone(),
            build: daemon.build.clone(),
            home: daemon.home.clone(),
            main: daemon.main.clone(),
            acts: daemon.serves == Serves::Company,
        }
    }
}

/// What a change reaches, followed in the daemon's copy of its repository.
struct InCopies<'a> {
    linter: &'a Linter,
    /// The commit of the branch it goes into; none where GitHub did not tell.
    base: Option<&'a Sha>,
}

impl fmt::Debug for InCopies<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("InCopies")
            .field("base", &self.base)
            .finish()
    }
}

impl Callers for InCopies<'_> {
    fn reaches(&self, pr: &PullRequestRef, head: &Sha) -> Option<Answer> {
        let read = self.linter.copies.reading(
            &pr.repo,
            (self.base?, head),
            |clone, start, _| {
                let asked = Asked {
                    clone,
                    base: start.clone(),
                    head: head.clone(),
                };
                let shelf =
                    Shelf::of(&self.linter.state, &pr.repo).telling(pr.number, head)?;
                shelf.reaches(&asked, &System::default())
            },
        );
        let read = read
            .map_err(Refusal::of)
            .and_then(|read| read.map_err(Refusal::of));
        read.inspect_err(|error| tracing::warn!(%pr, %error, "readies: a draft in line is not followed"))
            .ok()
    }

    /// Told at the link and in the diff: it holds no draft back.
    fn uses(&self, _: &PullRequestRef, _: &Sha, _: &Globs) -> Option<Found> {
        None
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
        // Its push goes out within minutes, and the next look finds another last commit.
        let runs = Runs::home(&self.home)?;
        if !runs.pushing_to(&pr.repo, &read.head_branch)?.is_empty() {
            return Ok(Stands::Unbuilt);
        }
        let rules = LintRules::of(&self.build).map_err(Refusal::of)?;
        // Lints that did not look found nothing out: the draft waits for the next look.
        let linted = LintAsk::of(&read).map(|ask| self.lints.serve(ask));
        let linted = linted.transpose().map_err(Refusal::of)?;
        if let Some(linted) = &linted {
            let tasks = self.store.tasks().map_err(Refusal::of)?;
            let passed = tasks.lints_passed(pr, head);
            match linted.stops(&rules, &passed) {
                Some(Gap::NotYet(_)) => return Ok(Stands::Unbuilt),
                Some(gap) => return Ok(Stands::Held(gap.told(pr))),
                None => {}
            }
        }
        let of_all = KeptRules::of(&self.build).map_err(Refusal::of)?;
        let of = of_all.of_repo(&read.reference.repo);
        let of = of.filter(|of| !of.checks.is_empty());
        let asks = of.and_then(|of| Some((of, LintAsk::of(&read)?)));
        let kept = asks.map(|(of, ask)| Ok::<_, LintError>((of, self.kept.serve(ask)?)));
        let kept = kept.transpose().map_err(Refusal::of)?;
        match kept.as_ref().and_then(|(of, kept)| kept.stops(of)) {
            Some(Gap::NotYet(_)) => return Ok(Stands::Unbuilt),
            Some(gap) => return Ok(Stands::Held(gap.told(pr))),
            None => {}
        }
        let kept = kept.as_ref().map(|(_, kept)| kept);
        let followed = InCopies {
            linter: &self.lints.linter,
            base: read.base_sha.as_ref(),
        };
        let set = self.settings.now();
        let company = Company::watcher(&set.config, &set.build, &*self.store);
        let linted = linted.as_ref().filter(|_| rules.ask());
        let why = company
            .stays_draft(&*self.github, &read, &followed, CodeChecks { linted, kept })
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

/// Turns requests back into drafts through the company's App.
pub struct TurnedBack {
    /// The program that calls GitHub: `co`.
    pub co: String,
    /// The company's checkout.
    pub main: PathBuf,
    /// Whether it serves the company, as for [`Readies`].
    pub acts: bool,
    /// Tells why there may be no draft more.
    pub places: Arc<DraftPlaces>,
}

impl ToDraft for TurnedBack {
    fn to_draft(&self, pr: &PullRequestRef) -> Result<(), Refusal> {
        if !self.acts {
            return Err(Refusal::new("this daemon turns no request back"));
        }
        let full = self.places.serve(NewDraft::Back(pr.clone()));
        if let Some(why) = full.map_err(Refusal::of)? {
            tracing::debug!(%pr, %why, "co daemon: it stays ready");
            return Ok(());
        }
        let env = Env::current();
        CompanyRequests {
            main: &self.main,
            env: &env,
        }
        .to_draft(&self.co, pr)
    }
}
