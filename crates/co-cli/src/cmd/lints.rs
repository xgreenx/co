//! What the lints say of a pull request: the daemon's answer for a member's, the reviewer's own read for one from
//! outside the company, and the process in which either reads the files.

use std::{
    collections::BTreeSet,
    env,
    io,
    path::Path,
    process::ExitCode,
    sync::Arc,
    time::Duration,
};

use clap::Args;
use co_callers::{
    Asked,
    Shelf,
};
use co_core::{
    PullRequestRef,
    Refusal,
    Repo,
    Sha,
    System,
    UnreadFiles,
    daemon::ask,
};
use co_github::{
    GitHub,
    github::pull_request::PullRequest,
};
use co_lints::{
    Gap,
    Lint,
    LintRules,
    Linted,
    Program,
    Reader,
    Sides,
};
use co_review::diff::Whole;
use co_watch::{
    lints::{
        Contracts,
        Given,
        HeadBuild,
        LintAsk,
        LintRoute,
        Linter,
        Whose,
    },
    turns::{
        Head,
        TurnRoute,
        Wait,
    },
};

pub(crate) mod guards;

use self::guards::Guards;
use crate::{
    Checked,
    Command,
    Company,
    Context,
    QueueCheck,
};

/// How long the daemon may take: it may have to fetch the repository first.
const JUDGED: Duration = Duration::from_secs(60);

/// What a change says without the lint of its guards, which no merge or approve waits for.
trait WithoutGuards {
    /// The same, with `why` that lint has not looked at the contracts among `files`.
    fn without_guards(self, files: &[String], why: &str) -> Self;
}

impl WithoutGuards for Linted {
    fn without_guards(mut self, files: &[String], why: &str) -> Linted {
        let lint = Lint::UNTESTED_GUARD;
        for file in files.iter().filter(|file| lint.reads(file)) {
            self.miss(lint.name(), file, Gap::Tool(why.to_owned()));
        }
        self
    }
}

impl Company<'_> {
    /// What the lints say of `pr`; none where they don't read it.
    pub(crate) fn linted(&self, pr: &PullRequest) -> Result<Option<Linted>, Refusal> {
        let Some(change) = LintAsk::of(pr) else {
            return Ok(None);
        };
        let mut linted = self.linted_at(&change)?;
        let folder = env::current_dir()
            .map_err(|e| Refusal::new(format!("the working folder: {e}")))?;
        let shelf = Shelf::of(&self.state_dir()?, &change.repo);
        let contracts = Contracts {
            folder: &folder,
            whose: Whose::ByClone,
            shelf: &shelf,
            runner: &System::default(),
        };
        let rules = self.lint_rules()?;
        let given = match contracts.given(&change, &rules) {
            Ok(Some(given)) => given,
            Ok(None) => return Ok(Some(linted)),
            // The other lints have looked all the same.
            Err(away) => {
                let away = format!("the guards of the contracts: {away}");
                return Ok(Some(match self.github()?.changed_files(pr) {
                    Ok(files) => linted.without_guards(&files, &away),
                    Err(why) => {
                        let why = Gap::Tool(format!("{away}; its files: {why}"));
                        let request = pr.reference.to_string();
                        linted.miss(Lint::UNTESTED_GUARD.name(), &request, why);
                        linted
                    }
                }));
            }
        };
        let Given {
            unread,
            changed,
            switched,
            clone,
            waits: _,
        } = given;
        if let Some(why) = unread {
            let why = format!("the guards of the contracts: {why}");
            return Ok(Some(linted.without_guards(&changed, &why)));
        }
        let guards = Guards {
            company: self,
            clone: &clone,
            runner: &System::default(),
        };
        let tried = guards.linted(&change, &switched, !linted.has_gaps());
        // The other lints have looked all the same.
        Ok(Some(match tried {
            Ok(tried) => linted.join(tried),
            Err(why) => linted.without_guards(&changed, &format!("the guards: {why}")),
        }))
    }

    /// What they say of `change`, which nobody outside the company wrote.
    pub(crate) fn linted_at(&self, change: &LintAsk) -> Result<Linted, Refusal> {
        Ok(ask::<LintRoute>(self.daemon()?, change, JUDGED)?)
    }

    /// The files of `pr` that the tool keeps from a lint which refuses. None is said of a request from outside, which no merge
    /// waits for.
    pub(crate) fn unread_by_tool(
        &self,
        pr: &PullRequestRef,
    ) -> Result<UnreadFiles, Refusal> {
        let folder = Path::new(".");
        let request = self
            .github()?
            .pull_request(Some(&pr.to_string()), None, folder)?;
        let Some(change) = LintAsk::of(&request) else {
            return Ok(UnreadFiles::default());
        };
        Ok(self.linted_at(&change)?.unread_by_tool(&self.lint_rules()?))
    }

    /// How long the author of `pr` waits for the index of its head, which the daemon builds before what nobody waits for from
    /// now on; none where it waits for no build.
    pub(crate) fn turn(&self, pr: &PullRequest) -> Result<Option<Wait>, Refusal> {
        let head = Head {
            pr: pr.reference.clone(),
            sha: pr.head_sha.clone(),
        };
        Ok(ask::<TurnRoute>(self.daemon()?, &head, JUDGED)?)
    }

    /// What each lint does here.
    pub(crate) fn lint_rules(&self) -> Result<LintRules, Refusal> {
        LintRules::of(self.build()).map_err(Refusal::of)
    }
}

/// A change in a clone, whose files the lints read there.
pub(crate) struct Sought<'c> {
    /// Its ends and the clone.
    pub(crate) asked: Asked<'c>,
    /// The paths that it changes; a renamed file counts as a deletion and an addition.
    pub(crate) touched: BTreeSet<&'c str>,
}

impl Sought<'_> {
    /// Whether a lint of `rules` or one that a compiler runs reads a file of it.
    pub(crate) fn is_read(&self, rules: &LintRules) -> bool {
        self.touched
            .iter()
            .any(|path| rules.read(path) || Lint::is_compiled(path))
    }

    /// What the lints of `rules` find. A process of its own parses the files, with a time limit, so a text that ends it stops
    /// nothing. What a compiler finds tells the build of the head, on `shelf`; `built` is when that comes.
    pub(crate) fn linted(
        &self,
        shelf: &Shelf,
        rules: &LintRules,
        built: HeadBuild,
    ) -> Result<Linted, String> {
        let reader = FreeFunctionsArgs::reader()
            .map_err(|error| format!("this binary's path: {error}"))?;
        let Asked { clone, base, head } = &self.asked;
        let sides = self.touched.iter().map(|path| (*path, *path));
        let mut linted = Linter::read((rules, &reader), clone, (base, head), sides)
            .map_err(|error| error.to_string())?;
        Linter::by_compiler(
            (shelf, rules, &built),
            &self.asked,
            &self.touched,
            &mut linted,
        );
        Ok(linted)
    }
}

/// The lint over a request by a person outside the company, which the daemon does not parse: its reviewer's command
/// reads it from the reviewer's clone.
pub(crate) trait LintsHere {
    /// The lines for the end of `co pr diff`: each place that a lint which asks or refuses by `rules` finds, and
    /// each file that did not read; nothing for a change that no lint reads. What a compiler finds tells the build of the
    /// head, on `shelf`.
    fn linted_here(&self, of: (&Repo, &Path), shelf: &Shelf, rules: &LintRules)
    -> String;
}

impl LintsHere for Whole {
    fn linted_here(
        &self,
        of: (&Repo, &Path),
        shelf: &Shelf,
        rules: &LintRules,
    ) -> String {
        let sha = |text: &str| text.parse::<Sha>().map_err(|error| error.to_string());
        let (start, head) = self.sides();
        let read = sha(start).and_then(|base| {
            let sought = Sought {
                asked: Asked {
                    clone: of.1,
                    base,
                    head: sha(head)?,
                },
                touched: self.paths().collect(),
            };
            sought
                .is_read(rules)
                .then(|| sought.linted(shelf, rules, HeadBuild::Last))
                .transpose()
        });
        let read = match read {
            Ok(None) => return String::new(),
            Ok(Some(linted)) => Ok(linted),
            Err(why) => Err(why),
        };
        match read.map(|linted| linted.held(rules).to_string()) {
            Ok(says) if says.is_empty() => {
                "the lints find nothing in what this request adds\n".to_owned()
            }
            Ok(says) => format!(
                "what the lints find in what this request adds, to post with your review:\n{says}"
            ),
            Err(why) => format!("the lints did not read this request: {why}\n"),
        }
    }
}

/// `co free-functions`: what the daemon and the reviewer's `co pr diff` start to have the files of a change parsed.
#[derive(Debug, Args)]
pub struct FreeFunctionsArgs {}

impl FreeFunctionsArgs {
    /// The command below `co`.
    pub(crate) const NAME: &'static str = "free-functions";

    /// The lint's reader that starts this binary's `co free-functions` for each file it parses.
    pub(crate) fn reader() -> io::Result<Reader> {
        let words = vec![
            env::current_exe()?.display().to_string(),
            Self::NAME.to_owned(),
        ];
        Ok(Reader(Arc::new(Program(words))))
    }
}

impl Command for FreeFunctionsArgs {
    /// It reads its standard input alone, so it never waits on a queue.
    fn queue(&self) -> QueueCheck {
        QueueCheck::Read
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        _checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        Sides::answer(io::stdin().lock(), &mut ctx.out)
            .map_err(|e| Refusal::new(format!("co {}: {e}", FreeFunctionsArgs::NAME)))?;
        Ok(ExitCode::SUCCESS)
    }
}
