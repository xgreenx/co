//! What the lints say of a pull request: the daemon's answer for a member's, the reviewer's own read for one from
//! outside the company, and the process in which either reads the files.

use std::{
    collections::BTreeSet,
    env,
    fmt,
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
    ChangeName,
    NamesChange as _,
    PullRequestRef,
    Refusal,
    Repo,
    Sha,
    System,
    UnreadFiles,
    daemon::{
        Route,
        ask,
    },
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
use co_store::{
    store::ReadStore,
    task::Tasks as _,
};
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
        MergeTurnRoute,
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
    cmd::msg::ANSWER,
};

/// How long the daemon may take: it may have to fetch the repository first.
const JUDGED: Duration = Duration::from_secs(60);

/// When the build comes that a head waits for, as the daemon tells it; none where it waits for no build.
pub(crate) struct BuildTurn(Result<Option<Wait>, Refusal>);

impl fmt::Display for BuildTurn {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.0 {
            Ok(Some(wait)) => wait.fmt(f),
            Ok(None) => f.write_str(
                "its build has just ended, or the daemon has not read this commit yet",
            ),
            Err(why) => write!(f, "how long its build takes is not known: {why}"),
        }
    }
}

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

    /// The files of `change` that the tool keeps from a lint which refuses; `store` tells what stands behind a number. None
    /// is said of a request from outside, which no merge waits for, and of a number that no task gave.
    pub(crate) fn unread_by_tool(
        &self,
        change: &ChangeName,
        store: &ReadStore,
    ) -> Result<UnreadFiles, Refusal> {
        let of_request = |pr: &PullRequestRef| -> Result<Option<LintAsk>, Refusal> {
            let folder = Path::new(".");
            let github = self.github()?;
            let request = github.pull_request(Some(&pr.to_string()), None, folder)?;
            Ok(LintAsk::of(&request))
        };
        let ask = match change.pull_request() {
            Some(pr) => of_request(pr)?,
            None => {
                let (tasks, subject) = (store.tasks()?, change.subject());
                let task = tasks.task_of(&subject);
                match task.and_then(|task| task.link_of(&subject)) {
                    Some(pr) => of_request(&pr)?,
                    None => task
                        .and_then(|task| task.unshown(&subject))
                        .map(LintAsk::of_change),
                }
            }
        };
        let Some(change) = ask else {
            return Ok(UnreadFiles::default());
        };
        Ok(self.linted_at(&change)?.unread_by_tool(&self.lint_rules()?))
    }

    /// When the build of the index of `pr`'s head comes, for its author: before what nobody waits for from now on.
    pub(crate) fn turn(&self, pr: &PullRequest) -> BuildTurn {
        let head = Head {
            name: pr.reference.clone().into(),
            sha: pr.head_sha.clone(),
        };
        self.turn_by::<TurnRoute>(&head, JUDGED)
    }

    /// When the build of the index of `head` comes, which a merge by hand waits for: before all others from now on.
    pub(crate) fn merge_turn(&self, head: &Head) -> BuildTurn {
        self.turn_by::<MergeTurnRoute>(head, ANSWER)
    }

    fn turn_by<R: Route<Ask = Head, Answer = Option<Wait>>>(
        &self,
        head: &Head,
        deadline: Duration,
    ) -> BuildTurn {
        BuildTurn(
            self.daemon()
                .and_then(|daemon| Ok(ask::<R>(daemon, head, deadline)?)),
        )
    }

    /// What each lint does here.
    pub(crate) fn lint_rules(&self) -> Result<LintRules, Refusal> {
        LintRules::of(self.build()).map_err(Refusal::of)
    }
}

/// The lint over a request by a person outside the company, which the daemon does not parse: its reviewer's command
/// reads it from the reviewer's clone.
pub(crate) trait LintsHere {
    /// The lines for the end of `co pr diff`: each place that a lint which asks or refuses by `rules` finds, and
    /// each file that did not read; nothing for a change that no lint reads. A process of its own parses the files, with a
    /// time limit, so a text that ends it stops nothing. What a compiler finds tells the build of the head, on `shelf`.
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
        let touched: BTreeSet<&str> = self.paths().collect();
        if !touched
            .iter()
            .any(|path| rules.read(path) || Lint::is_compiled(path))
        {
            return String::new();
        }
        let read = (|| {
            let reader = FreeFunctionsArgs::reader()
                .map_err(|e| format!("this binary's path: {e}"))?;
            let (start, head) = self.sides();
            let sha = |text: &str| text.parse::<Sha>().map_err(|e| e.to_string());
            let (start, head) = (sha(start)?, sha(head)?);
            let sides = self.paths().map(|path| (path, path));
            let mut linted = Linter::read((rules, &reader), of.1, (&start, &head), sides)
                .map_err(|e| e.to_string())?;
            let asked = Asked {
                clone: of.1,
                base: start,
                head,
            };
            Linter::by_compiler(
                (shelf, rules, HeadBuild::Last),
                &asked,
                &touched,
                &mut linted,
            );
            Ok::<Linted, String>(linted)
        })();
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
