//! `co callers lints`: what the lints find in what a change adds.

use std::{
    collections::BTreeSet,
    env,
    fmt,
    path::{
        Path,
        PathBuf,
    },
    thread,
};

use clap::Args;
use co_core::{
    Ancestry as _,
    PrState,
    PullRequestRef,
    Refusal,
    System,
    daemon::{
        Socket,
        Unanswered,
        ask,
    },
};
use co_github::GitHub as _;
use co_lints::{
    Gap,
    Lint,
    LintRules,
    Linted,
};
use co_watch::{
    clonetexts::{
        CloneTexts,
        TextsRead,
        TextsRoute,
    },
    lints::{
        HeadBuild,
        LintAsk,
        Linter,
        Written,
    },
    pointed::Pointed,
};

use super::followed::{
    Change,
    Followed,
    Waits,
};
use crate::{
    Company,
    Context,
};

/// `co callers lints [<head or link>] [--since <base>]`
#[derive(Debug, Args)]
pub struct LintsArgs {
    /// The change's last commit, or the link of a pull request, which is read in any folder.
    #[arg(default_value = "HEAD")]
    of: Change,
    /// The commit it starts from, in place of where it left origin's main, or the base of the request.
    #[arg(long)]
    since: Option<String>,
}

/// A change of a clone whose texts the daemon parses.
struct AtDaemon<'c> {
    daemon: &'c Socket,
    /// The folder of the members' own files.
    members: PathBuf,
    clone: &'c Path,
    texts: CloneTexts,
}

impl<'c> AtDaemon<'c> {
    fn of(followed: &'c Followed, company: &'c Company<'_>) -> Result<Self, Refusal> {
        Ok(AtDaemon {
            daemon: company.socket()?,
            members: company.members_dir()?,
            clone: &followed.here.clone,
            texts: CloneTexts(Pointed {
                repo: followed.here.repo.clone(),
                base: followed.base.clone(),
                head: followed.head.clone(),
            }),
        })
    }

    fn gap(why: impl fmt::Display) -> Gap {
        Gap::Tool(format!(
            "a clone's texts are parsed by the daemon alone, in a sandbox: {why}"
        ))
    }

    fn read(&self) -> Result<TextsRead, Gap> {
        ask::<TextsRoute>(self.daemon, &self.texts, CloneTexts::DEADLINE).map_err(
            |error| match error {
                Unanswered::NotRunning => {
                    AtDaemon::gap("none runs. `co daemon` starts one")
                }
                error => AtDaemon::gap(error),
            },
        )
    }

    /// What the lints that parse texts say of it; else why nobody parsed them.
    fn said(&self) -> Result<Linted, Gap> {
        if let TextsRead::Said(linted) = self.read()? {
            return Ok(linted);
        }
        self.texts
            .hand_over(self.clone, &self.members, &System::default())
            .map_err(AtDaemon::gap)?;
        match self.read()? {
            TextsRead::Said(linted) => Ok(linted),
            TextsRead::Unknown => Err(AtDaemon::gap(
                "another command had the same change read meanwhile. Ask again",
            )),
        }
    }
}

impl LintsArgs {
    pub(crate) fn text(&self, ctx: &Context<'_>) -> Result<String, Refusal> {
        let rules = ctx.company.lint_rules()?;
        if !rules.ask() {
            return Ok("No lint is on: `build/lints.toml` turns them on.\n".to_owned());
        }
        let linted = match &self.of {
            Change::Commit(_) => {
                let followed = self.of.followed(self.since.as_deref(), ctx)?;
                LintsArgs::between(&followed, &rules, ctx)?
            }
            Change::Request(pr) => self.of_request(pr, &rules, ctx)?,
        };
        let unread = linted.unread_code.as_ref();
        let unread = unread.map_or_else(String::new, |line| format!("- {line}\n"));
        if linted.looks.is_empty() && linted.by_hand.is_empty() {
            return Ok(format!("No lint reads a file that it changes.\n{unread}"));
        }
        let by_hand = linted.by_hand().unwrap_or_default();
        let says = match format!("{linted}{by_hand}") {
            says if says.is_empty() => {
                "The lints find nothing in what it adds.\n".to_owned()
            }
            says => says,
        };
        Ok(says + &unread)
    }

    /// What the daemon says of `pr`, whose texts it reads itself. One from outside it reads from its own base alone, and one
    /// that is open no more as a change of a clone.
    fn of_request(
        &self,
        pr: &PullRequestRef,
        rules: &LintRules,
        ctx: &Context<'_>,
    ) -> Result<Linted, Refusal> {
        let from = Change::since(self.since.as_deref(), pr)?;
        let cwd = env::current_dir()
            .map_err(|error| Refusal::new(format!("co callers: {error}")))?;
        let github = ctx.company.github()?.with_reserve();
        let pull = github.pull_request(Some(&pr.to_string()), None, &cwd)?;
        if pull.state != PrState::Open {
            let followed = Followed::pulled(&pull, self.since.as_deref(), ctx)?;
            return LintsArgs::between(&followed, rules, ctx);
        }
        let base = from.clone().or_else(|| pull.base_sha.clone());
        let linted = ctx.company.linted_at(&LintAsk {
            repo: pr.repo.clone(),
            base: base.ok_or_else(|| Change::no_start(pr))?,
            head: pull.head_sha,
            pr: Some(pr.clone()),
        })?;
        if !linted.origin.is_ours() && from.is_some() {
            return Err(Refusal::new(format!(
                "co callers: {pr} is not known to be ours, and the lints read such a request from its own base alone: ask \
                 without `--since`"
            )));
        }
        Ok(linted)
    }

    /// What the lints of `rules` find in the change `followed`, which is no open request's.
    fn between(
        followed: &Followed,
        rules: &LintRules,
        ctx: &Context<'_>,
    ) -> Result<Linted, Refusal> {
        let ends = [followed.base.as_str(), followed.head.as_str()];
        let list = [
            "diff",
            "--name-only",
            "--no-renames",
            "-z",
            ends[0],
            ends[1],
            "--",
        ];
        let changed = followed.here.ran(&list)?.checked()?.stdout;
        let changed = String::from_utf8_lossy(&changed);
        let paths = changed.split('\0').filter(|path| !path.is_empty());
        let touched: BTreeSet<&str> = paths.collect();
        let reads = |lint: &Lint| touched.iter().any(|path| lint.reads_compiled(path));
        let is_built = rules.compiled().any(reads);
        let at_daemon = touched
            .iter()
            .any(|path| rules.read(path))
            .then(|| AtDaemon::of(followed, &ctx.company).map_err(AtDaemon::gap));
        let (compared, texts) = thread::scope(|both| {
            // Each may take over a minute, and a harness ends a command that says nothing for two.
            let texts = at_daemon.map(|at| both.spawn(|| at?.said()));
            let compared = match is_built {
                true => followed.compared(ctx),
                false => followed
                    .knowing(&followed.head)
                    .map(|shelf| (shelf.clone(), None)),
            };
            let panicked = |_| Err(AtDaemon::gap("the ask panicked"));
            let texts = texts.map_or_else(
                || Ok(Linted::default()),
                |said| said.join().unwrap_or_else(panicked),
            );
            (compared, texts)
        });
        let (shelf, waits) = compared?;
        let built = match waits {
            None => HeadBuild::Never,
            Some(Waits::Soon) => HeadBuild::Soon,
            Some(Waits::UnderWay) => HeadBuild::Pointed,
            Some(Waits::Behind(before)) => HeadBuild::Behind(before),
            Some(waits @ (Waits::Ended(_) | Waits::NoDaemon | Waits::NotKnown)) => {
                HeadBuild::Not(waits.to_string())
            }
        };
        let of = (&shelf, rules, &built);
        let asked = followed.asked();
        let made = Written::of(
            asked.clone,
            (Some(&asked.base), Some(&asked.head)),
            touched.iter().map(|path| (*path, *path)),
        )
        .map_err(Refusal::of)?;
        Ok(Linter::in_clone(of, &asked, (&touched, &made), texts))
    }
}
