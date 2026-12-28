//! What the lints say of a pull request: the daemon's answer, with the guards of its contracts where it is ours, and the
//! process in which the daemon reads the files.

use std::{
    env,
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
    PullRequestRef,
    Refusal,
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
    /// What the lints say of `pr` where it is not known to be ours; none of one that is, or where its base was not read. No
    /// test runs for it.
    pub(crate) fn linted_outside(
        &self,
        pr: &PullRequest,
    ) -> Result<Option<Linted>, Refusal> {
        let asked = LintAsk::of(pr).map(|change| self.linted_at(&change));
        let linted = asked.transpose()?;
        Ok(linted.filter(|linted| linted.outside || !pr.author.opened_by_us()))
    }

    /// What the lints say of `pr`; none where its base was not read. The tests of its contracts run here for a request of ours
    /// alone.
    pub(crate) fn linted(&self, pr: &PullRequest) -> Result<Option<Linted>, Refusal> {
        let Some(change) = LintAsk::of(pr) else {
            return Ok(None);
        };
        let mut linted = self.linted_at(&change)?;
        if linted.outside || !pr.author.opened_by_us() {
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

    /// The files of `pr` that the tool keeps from a lint which refuses, and the commit that a pass of them holds at alone: its
    /// last where it is from outside, none where it is ours.
    pub(crate) fn unread_by_tool(
        &self,
        pr: &PullRequestRef,
    ) -> Result<(UnreadFiles, Option<Sha>), Refusal> {
        let folder = Path::new(".");
        let request = self
            .github()?
            .pull_request(Some(&pr.to_string()), None, folder)?;
        let Some(change) = LintAsk::of(&request) else {
            return Ok((UnreadFiles::default(), None));
        };
        let linted = self.linted_at(&change)?;
        let unread = linted.unread_by_tool(&self.lint_rules()?);
        Ok((unread, linted.outside.then_some(change.head)))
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
        match self.answer(io::stdout()) {
            Ok(()) => ExitCode::SUCCESS,
            Err(refusal) => {
                // Standard error may be closed; the exit code still tells.
                writeln!(io::stderr(), "co: {refusal}").ok();
                ExitCode::FAILURE
            }
        }
    }

    fn answer(&self, out: impl Write) -> Result<(), Refusal> {
        Sides::answer(io::stdin().lock(), out)
            .map_err(|e| Refusal::new(format!("co {}: {e}", Self::NAME)))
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
        self.answer(&mut ctx.out)?;
        Ok(ExitCode::SUCCESS)
    }
}
