//! What the lints say of a pull request: the daemon's answer, with the guards of its contracts where it is ours, and the
//! process in which the daemon reads the files.

use std::{
    env,
    fmt,
    io::{
        self,
        Write,
    },
    path::{
        Path,
        PathBuf,
    },
    process::ExitCode,
    sync::Arc,
    time::Duration,
};

use clap::Args;
use co_callers::Shelf;
use co_core::{
    ChangeName,
    NamesChange as _,
    PullRequestRef,
    Refusal,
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
use co_store::{
    store::ReadStore,
    task::Tasks as _,
};
use co_watch::{
    guests::{
        GuestTexts,
        Guests,
        READ,
    },
    lints::{
        Contracts,
        Given,
        LintAsk,
        LintRoute,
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
pub mod kept;

use self::guards::Guards;
use crate::{
    Company,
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
    /// What a reader of `pr` posts of the lints and the kept checks where it is not known to be ours; none where there is
    /// nothing.
    pub(crate) fn posted_outside(
        &self,
        pr: &PullRequest,
    ) -> Result<Option<String>, Refusal> {
        let rules = self.lint_rules()?;
        let linted = self.linted_outside(pr)?;
        let linted = linted.map(|linted| linted.to_post(&rules));
        let said = [linted, self.kept_outside(pr)?];
        let said: Vec<String> = said.into_iter().flatten().collect();
        Ok((!said.is_empty()).then(|| said.concat()))
    }

    /// What the lints say of `pr` where it is not known to be ours; none of one that is, or where its base was not read. No
    /// test runs for it.
    fn linted_outside(&self, pr: &PullRequest) -> Result<Option<Linted>, Refusal> {
        let asked = LintAsk::of(pr).map(|change| self.linted_at(&change));
        let linted = asked.transpose()?;
        Ok(linted.filter(|linted| !linted.origin.is_ours() || !pr.author.opened_by_us()))
    }

    /// What the lints say of `pr`; none where its base was not read. The tests of its contracts run here for a request of ours
    /// alone.
    pub(crate) fn linted(&self, pr: &PullRequest) -> Result<Option<Linted>, Refusal> {
        let Some(change) = LintAsk::of(pr) else {
            return Ok(None);
        };
        let mut linted = self.linted_at(&change)?;
        if !linted.origin.is_ours() || !pr.author.opened_by_us() {
            return Ok(Some(linted));
        }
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

    /// What the daemon says of `change`.
    pub(crate) fn linted_at(&self, change: &LintAsk) -> Result<Linted, Refusal> {
        Ok(ask::<LintRoute>(self.daemon()?, change, JUDGED)?)
    }

    /// The files of `change` that the tool keeps from a lint which refuses, and the commit that a pass of them holds at alone:
    /// its last where it is from outside, none where it is ours. `store` tells what stands behind a number; one that no task
    /// gave has none.
    pub(crate) fn unread_by_tool(
        &self,
        change: &ChangeName,
        store: &ReadStore,
    ) -> Result<(UnreadFiles, Option<Sha>), Refusal> {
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
            return Ok((UnreadFiles::default(), None));
        };
        let linted = self.linted_at(&change)?;
        let unread = linted.unread_by_tool(&self.lint_rules()?);
        Ok((unread, (!linted.origin.is_ours()).then_some(change.head)))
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

/// What the lints say at the end of `co pr diff`.
pub(crate) trait ToPost {
    /// Each place that a lint which asks or refuses by `rules` finds, and what did not read, for its reviewer to post; empty for
    /// a change that no lint reads.
    fn to_post(self, rules: &LintRules) -> String;
}

impl ToPost for Linted {
    fn to_post(self, rules: &LintRules) -> String {
        let is_read = !self.looks.is_empty();
        let by_hand = self.by_hand().map_or_else(String::new, |by_hand| {
            format!("look at these by hand, which no lint tries:\n{by_hand}")
        });
        let says = match self.held(rules).to_string() {
            says if !says.is_empty() => format!(
                "what the lints find in what this request adds, to post with your review:\n{says}"
            ),
            _ if is_read => {
                "the lints find nothing in what this request adds\n".to_owned()
            }
            _ => String::new(),
        };
        says + &by_hand
    }
}

/// `co free-functions`: what the daemon starts to have the files of a change parsed.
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

    /// The same for the requests from outside, which it reads in a fence whose own folder is `folder`.
    pub(crate) fn guests(folder: PathBuf) -> io::Result<Guests> {
        let program = env::current_exe()?;
        Ok(Guests::by(READ, move |time| {
            let words = vec![Self::NAME.to_owned()];
            GuestTexts::reader(&folder, (&program, words), time)
        }))
    }

    /// Answers as a process that reads nothing but its standard input; 1 with `co: <why>` where that does not read.
    pub(crate) fn alone(&self) -> ExitCode {
        match Sides::answer(io::stdin().lock(), io::stdout()) {
            Ok(()) => ExitCode::SUCCESS,
            Err(why) => {
                // Standard error may be closed; the exit code still tells.
                writeln!(io::stderr(), "co: co {}: {why}", Self::NAME).ok();
                ExitCode::FAILURE
            }
        }
    }
}
