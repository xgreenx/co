//! What a push tells beside what Clippy finds, by the same build of its commit: what our lints find in it, and what reaches
//! the code that it changes.

use std::{
    collections::BTreeSet,
    time::Duration,
};

use co_callers::{
    Asked,
    Shelf,
};
use co_core::{
    Ancestry as _,
    Holds,
    Refusal,
    Sha,
    System,
    daemon::ask,
};
use co_github::github::pull_request::Compare;
use co_lints::{
    Gap,
    Kept,
    LintMode,
    Origin,
};
use co_run::{
    Target,
    What,
};
use co_watch::lints::{
    BelowRoute,
    HeadBuild,
    LintError,
    Linter,
    PushedTo,
    Written,
};

use crate::{
    Company,
    cmd::{
        callers::{
            Here,
            TracesArgs,
        },
        lints::{
            FreeFunctionsArgs,
            kept::KeptChecksArgs,
        },
    },
};

/// How long the daemon may take to name the open requests of a repository, which it holds.
const BELOW: Duration = Duration::from_secs(10);

/// A commit that this machine built for its push.
pub(crate) struct Built<'c, 'e> {
    company: &'c Company<'e>,
    here: Here,
    /// Where its branch left the main one.
    base: Sha,
    head: Sha,
    shelf: Shelf,
}

/// What the lints say of it.
#[derive(Debug, Default)]
pub(crate) struct Finds {
    /// What is to be mended before it goes, a line each.
    pub(crate) refused: Option<String>,
    /// What its author is asked, and what was not read, a line each.
    pub(crate) asked: String,
}

impl<'c, 'e> Built<'c, 'e> {
    /// The commit of `what`; none where no build here read it as our own code.
    pub(crate) fn of(
        company: &'c Company<'e>,
        what: &What,
    ) -> Result<Option<Built<'c, 'e>>, Refusal> {
        let (Some(repo), Some(head)) = (&what.repo, &what.commit) else {
            return Ok(None);
        };
        let shelf = Shelf::of(&company.state_dir()?, repo);
        // Clippy's word is kept of our own code alone.
        if shelf.remarks(head)?.is_none() {
            return Ok(None);
        }
        let here = Here {
            clone: what.clone.clone(),
            repo: repo.clone(),
        };
        Ok(Some(Built {
            company,
            base: here.base(head)?,
            head: head.clone(),
            here,
            shelf,
        }))
    }

    /// The change that begins at `since`.
    fn asked(&self, since: &Sha) -> Asked<'_> {
        Asked {
            clone: &self.here.clone,
            base: since.clone(),
            head: self.head.clone(),
        }
    }

    /// What the lints say of all that its branch changes, which a push takes to `to`: a request that it stands on answers for
    /// its own.
    pub(crate) fn finds(&self, to: &Target) -> Result<Finds, Refusal> {
        let kept = self.kept().unwrap_or_else(|why| Finds {
            refused: None,
            asked: format!(
                "- the checks that the repository keeps did not look: {why}\n"
            ),
        });
        let rules = self.company.lint_rules()?;
        if !rules.ask() {
            return Ok(kept);
        }
        let ends = (&self.base, &self.head);
        let compare = Compare::listed(&self.here.clone, ends, &System::default())?;
        let reader = FreeFunctionsArgs::reader()
            .map_err(|error| Refusal::new(format!("this program's file: {error}")))?;
        let by = (&rules, &reader, (&self.shelf, &HeadBuild::Soon));
        let asked = self.asked(&self.base);
        let made = Written::of(
            &self.here.clone,
            (Some(&self.base), Some(&self.head)),
            compare.sides(),
        )
        .map_err(Refusal::of)?;
        let linted = Linter::of_ours(by, &asked, (&compare, &made), || self.below(to))
            .map_err(Refusal::of)?;
        let asked = [linted.asked(&rules), linted.unread(), Some(kept.asked)];
        let refused = [linted.refused(&rules), kept.refused];
        let refused: Vec<String> = refused.into_iter().flatten().collect();
        Ok(Finds {
            refused: (!refused.is_empty()).then(|| refused.concat()),
            asked: asked.into_iter().flatten().collect(),
        })
    }

    /// What the checks that its repository keeps say of all that its branch changes: this process starts them, as the daemon
    /// knows no request of the commit yet.
    fn kept(&self) -> Result<Finds, Refusal> {
        let rules = self.company.kept_rules()?;
        let repo = &self.here.repo;
        let of = rules.of_repo(repo);
        let Some(of) = of.filter(|of| !of.checks.is_empty()) else {
            return Ok(Finds::default());
        };
        let runs = KeptChecksArgs::runs()
            .map_err(|error| Refusal::new(format!("this program's file: {error}")))?;
        let here = (&*self.here.clone, &self.shelf);
        let looked = runs.looks((repo, of), here, (&self.base, &self.head));
        let kept = match looked.map_err(Refusal::of)? {
            Ok(checks) => Kept {
                origin: Origin::Ours,
                checks,
                told: of.told(),
            },
            Err(gap) => {
                let waits = || Gap::NotYet("its code is not read yet".to_owned());
                Kept::none_of(of, Origin::Ours, &gap.unwrap_or_else(waits))
            }
        };
        let asked = kept.asks(of, |strength| strength < LintMode::Refuse);
        Ok(Finds {
            refused: kept.asks(of, |strength| strength == LintMode::Refuse),
            asked: [asked, kept.unread()].into_iter().flatten().collect(),
        })
    }

    /// The last commits of the open requests that the branch of `to` may stand on.
    fn below(&self, to: &Target) -> Result<BTreeSet<Sha>, LintError> {
        let lacks = |why: String| LintError::Below(why);
        let daemon = self.company.daemon();
        let pushed = PushedTo {
            repo: self.here.repo.clone(),
            refs: to.refs.clone(),
        };
        ask::<BelowRoute>(
            daemon.map_err(|error| lacks(error.to_string()))?,
            &pushed,
            BELOW,
        )
        .map_err(|error| lacks(error.to_string()))?
        .ok_or_else(|| lacks("the daemon did not read them yet".to_owned()))
    }

    /// What reaches the code that a push to `to` changes there; none where it changes none that is reached.
    pub(crate) fn reached(&self, to: &Target) -> Result<Option<String>, Refusal> {
        let since = self.held(to)?;
        let since = since.as_ref().unwrap_or(&self.base);
        let traces = self.shelf.traces(&self.asked(since), &System::default())?;
        let traces = traces.filter(|traces| traces.changed().next().is_some());
        traces
            .map(|traces| TracesArgs::brief(&traces, since))
            .transpose()
    }

    /// The commit that the branch of `to` holds before the push, as the clone was told, where this one adds to it alone.
    fn held(&self, to: &Target) -> Result<Option<Sha>, Refusal> {
        let branch = format!("refs/remotes/origin/{to}");
        let held = self
            .here
            .commit(&["rev-parse", "--verify", "--quiet", &branch])?;
        let Some(held) = held.filter(|held| *held != self.head) else {
            return Ok(None);
        };
        let holds = self.here.holds(self.head.as_str(), held.as_str())?;
        // With a newer main in it, others' changes would be told as its own.
        let adds = holds == Holds::Yes && self.here.base(&held)? == self.base;
        Ok(adds.then_some(held))
    }
}
