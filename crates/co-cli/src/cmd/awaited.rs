//! `co wait`: the owner's list, asked of the store's daemon. A manager puts an item on it and takes it off, every member
//! reads it, and a manager's session follows it.

use std::env;
use std::fmt;
use std::io::Write;
use std::os::unix::process::CommandExt as _;
use std::process::{self, ExitCode};

use clap::{Args, Subcommand, ValueEnum};
use co_command::ghapp::AppConfig;
use co_core::daemon::{Daemon, Unanswered, ask};
use co_core::{Build, PullRequestRef, Refusal, Repo, RunRef};
use co_messages::awaited::{
    Add, AddRoute, DoneRoute, Follow, FollowRoute, Followed, Item, Line, Link, ListRoute, Recommend,
};
use co_messages::queue::QueueCheck;

use super::msg::{ANSWER, ANSWER_MARGIN, Print as _, Wait};
use crate::{Checked, Command, Context};

/// What `--follow` exits with in a session that is no manager's.
const NOT_MANAGER: u8 = 3;

/// `co wait`'s subcommands.
#[derive(Debug, Subcommand)]
pub enum WaitCommand {
    /// Put an item on the owner's list; a manager's alone.
    Add(WaitAdd),
    /// Take an item off the owner's list; a manager's alone.
    Done(WaitDone),
    /// Print the owner's list.
    List(WaitList),
}

/// `co wait add`.
#[derive(Debug, Args)]
pub struct WaitAdd {
    /// What the owner is to do, in one sentence.
    pub what: String,
    /// What you recommend.
    #[arg(long, value_enum)]
    pub recommend: RecommendArg,
    /// The pull request it is about: its merge, its close or the owner's approval takes the item off and tells you.
    #[arg(long)]
    pub pr: Option<PullRequestRef>,
    /// The workflow run it is about: its approval, for one that waits for it, else its end takes the item off. After an
    /// approval you hear of the run's end too.
    #[arg(long, conflicts_with = "pr")]
    pub run: Option<RunRef>,
}

/// `co wait done`.
#[derive(Debug, Args)]
pub struct WaitDone {
    /// The item's number.
    pub n: u32,
}

/// `co wait list`.
#[derive(Debug, Args)]
pub struct WaitList {
    /// The list as one JSON line.
    #[arg(long)]
    pub json: bool,
    /// The JSON line now and again at each change, until stopped; in a session that is no manager's, exit code 3 and no
    /// line.
    #[arg(long)]
    pub follow: bool,
}

/// A recommendation, as `co wait add` reads it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum RecommendArg {
    /// Do it.
    Yes,
    /// Leave it.
    No,
}

impl From<RecommendArg> for Recommend {
    fn from(recommend: RecommendArg) -> Recommend {
        match recommend {
            RecommendArg::Yes => Recommend::Yes,
            RecommendArg::No => Recommend::No,
        }
    }
}

impl Command for WaitCommand {
    fn queue(&self) -> QueueCheck {
        match self {
            WaitCommand::Add(_) | WaitCommand::Done(_) => QueueCheck::Resolve,
            WaitCommand::List(_) => QueueCheck::Read,
        }
    }

    fn run(self, ctx: &mut Context<'_>, _checked: Checked<Self>) -> Result<ExitCode, Refusal> {
        self.answer(ctx.company.daemon()?, ctx.company.build(), ctx.out)
    }
}

impl WaitCommand {
    /// Asks `daemon` and prints what it answers on `out`, in the company `build` holds the settings of.
    pub fn answer(self, daemon: &dyn Daemon, build: &Build, out: &mut dyn Write) -> Result<ExitCode, Refusal> {
        match self {
            WaitCommand::Add(add) => {
                let printed = add.run(daemon, build)?;
                out.print(printed)?;
            }
            WaitCommand::Done(WaitDone { n }) => {
                let item = ask::<DoneRoute>(daemon, &n, ANSWER)?;
                out.print(format_args!("off the owner's list: {}\n", Shown(&item)))?;
            }
            WaitCommand::List(WaitList { follow: true, .. }) => {
                return daemon.follow(|items| out.print(Line::from(items).to_json()?));
            }
            WaitCommand::List(WaitList { json: as_json, .. }) => {
                let items = ask::<ListRoute>(daemon, &(), ANSWER)?;
                match as_json {
                    true => out.print(Line::from(items).to_json()?)?,
                    false if items.is_empty() => out.print("the owner's list is empty\n")?,
                    false => out.print(Listed(Some(&items)))?,
                }
            }
        }
        Ok(ExitCode::SUCCESS)
    }
}

impl WaitAdd {
    /// The item `daemon` added, and what ends it. No event of a repository whose account `build` names no installation of
    /// the GitHub App for reaches the daemon.
    fn run(self, daemon: &dyn Daemon, build: &Build) -> Result<String, Refusal> {
        let add = Add {
            what: self.what,
            recommend: self.recommend.into(),
            link: self.pr.map(Link::PullRequest).or(self.run.map(Link::Run)),
        };
        let item = ask::<AddRoute>(daemon, &add, ANSWER)?;
        let heard = |repo: &Repo| {
            let app = AppConfig::load(build).map_err(|e| {
                tracing::warn!(error = %e, "co wait add: whether GitHub reports this repository was not read");
            });
            app.is_ok_and(|app| {
                app.installations
                    .keys()
                    .any(|account| account.eq_ignore_ascii_case(repo.owner()))
            })
        };
        let ends = match &item.link {
            Some(Link::PullRequest(pr)) if heard(&pr.repo) => {
                "it ends with the pull request's merge, close or approval by the owner"
            }
            Some(Link::Run(run)) if heard(&run.repo) => {
                "it ends once the run waits for no approval, or with the run when it waits for none now"
            }
            _ => "nothing tells when it is done: take it off with `co wait done`",
        };
        Ok(format!("on the owner's list: {}\n{ends}\n", Shown(&item)))
    }
}

/// The owner's list, followed.
trait Follows {
    /// Hands `print` the owner's list now and at each change, one poll of the daemon after another. It ends only when
    /// the session is no manager's, or the daemon or `print` refuses. A poll answered late is asked again: it changes
    /// nothing. One refused after an update started another daemon runs the binary that update built, in this one's
    /// place.
    fn follow(&self, print: impl FnMut(Vec<Item>) -> Result<(), Refusal>) -> Result<ExitCode, Refusal>;
}

impl Follows for dyn Daemon + '_ {
    fn follow(&self, mut print: impl FnMut(Vec<Item>) -> Result<(), Refusal>) -> Result<ExitCode, Refusal> {
        let mut known = None;
        loop {
            let poll = FollowRoute::POLL;
            match ask::<FollowRoute>(self, &Follow { known, poll }, poll + ANSWER_MARGIN) {
                Ok(Followed::List { changes, items }) => {
                    known = Some(changes);
                    print(items)?;
                }
                Ok(Followed::Unchanged) => {}
                Ok(Followed::NotManager) => return Ok(ExitCode::from(NOT_MANAGER)),
                Err(Unanswered::Late(after)) => {
                    tracing::warn!(
                        ?after,
                        "co wait list: the daemon answered no poll in time; asking again"
                    );
                }
                Err(Unanswered::Refused(reason)) => {
                    let Some(current) = Wait::rebuilt() else {
                        return Err(Refusal::new(reason));
                    };
                    let failed = process::Command::new(&current).args(env::args_os().skip(1)).exec();
                    return Err(Refusal::new(format!(
                        "{reason}; and {} did not start: {failed}",
                        current.display()
                    )));
                }
                Err(unanswered) => return Err(unanswered.into()),
            }
        }
    }
}

/// An item as a line for a chat.
struct Shown<'a>(&'a Item);

impl fmt::Display for Shown<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Item {
            n,
            what,
            recommend,
            link,
            since,
        } = self.0;
        write!(f, "{n}. {what} Recommended: {recommend}.")?;
        if let Some(link) = link {
            write!(f, " {link}")?;
        }
        write!(f, " Since {since}.")
    }
}

/// The owner's list as lines for a chat: nothing for an empty one, and for one not read, that it was not.
pub(crate) struct Listed<'a>(pub(crate) Option<&'a [Item]>);

impl fmt::Display for Listed<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Some(items) = self.0 else {
            return writeln!(f, "Waits now: not read, the co daemon did not give it");
        };
        if items.is_empty() {
            return Ok(());
        }
        writeln!(f, "Waits now")?;
        items.iter().try_for_each(|item| writeln!(f, "{}", Shown(item)))
    }
}
