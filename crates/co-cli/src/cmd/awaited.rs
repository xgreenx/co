//! `co wait`: the owner's list, asked of the store's daemon. A manager puts an item on it, writes it anew and takes it
//! off, every member reads it, and a manager's session follows it.

use std::env;
use std::fmt;
use std::io::Write;
use std::os::unix::process::CommandExt as _;
use std::process::{self, ExitCode};
use std::str::FromStr;

use clap::{Args, Subcommand};
use co_command::ghapp::AppConfig;
use co_core::daemon::{Daemon, Unanswered, ask};
use co_core::details::{Belongs, Choice, Details, Draft, His, Hold, Say};
use co_core::{Build, MANAGER, PullRequestRef, Refusal, Repo, RunRef};
use co_ledger::decisions::RowName;
use co_messages::awaited::{
    Add, AddRoute, BlockersRoute, DoneRoute, Edit, EditRoute, Follow, FollowRoute, Followed, Item, Join, JoinRoute,
    Line, Link, ListRoute, NotListed, OwnersBlocker,
};
use co_messages::question::{About, AboutError};
use co_messages::queue::QueueCheck;

use self::button::{Acts, ButtonArgs, Now};
use self::hint::Hint;
use super::msg::{ANSWER, ANSWER_MARGIN, Print as _, Wait};
use super::question::{AlikeArgs, Joined};
use crate::{Checked, Command, Context, NO};
use co_store::called::called;

pub mod button;
pub mod hint;

/// `co wait`'s subcommands.
#[derive(Debug, Subcommand)]
pub enum WaitCommand {
    /// Put an item on the owner's list; a manager's alone. With an open task and neither a link nor a button it is a
    /// question of that task: the task doesn't close before the answer, and `co answer` takes it off in place of
    /// `co wait done`. An answer goes to whom `--holds` names too.
    Add(WaitAdd),
    /// Write an item on the owner's list anew, what you leave out as it stands; a manager's alone.
    Edit(WaitEdit),
    /// Take an item off the owner's list; a manager's alone.
    Done(WaitDone),
    /// Print the owner's list.
    List(WaitList),
    /// Print one item of it with all the owner needs to decide.
    Show(WaitShow),
}

/// `co wait add`.
#[derive(Debug, Args)]
pub struct WaitAdd {
    /// What the owner is to do, in one sentence.
    pub what: String,
    /// The answer you recommend, one of the choices. Left out with `--choice`, the item is an act alone: the owner does
    /// it and says `done`.
    #[arg(long, required_unless_present = "act")]
    pub recommend: Option<Say>,
    /// The subtask it belongs to, `T-0001/Menu`, or `none`. A task alone is taken while it has no open subtask.
    #[arg(long, value_name = "TASK/ROW")]
    pub task: Option<Under>,
    /// What the owner needs to decide on it: each option of it but `--holds`.
    #[command(flatten)]
    pub details: DetailsArgs,
    /// The pull request it is about: its merge, its close or the owner's approval takes the item off and tells you.
    #[arg(long)]
    pub pr: Option<PullRequestRef>,
    /// The workflow run it is about: its approval, once it waits for no other, else its end takes the item off. After an
    /// approval you hear of the run's end too.
    #[arg(long, conflicts_with = "pr")]
    pub run: Option<RunRef>,
    /// The button it gets on the owner's page.
    #[command(flatten)]
    pub button: ButtonArgs,
    /// What you say of the open items that may ask the same. `--holds` doesn't go with `--same-as`: `co wait edit` writes
    /// it on that item.
    #[command(flatten)]
    pub alike: AlikeArgs,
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

/// `co wait edit`.
#[derive(Debug, Args)]
pub struct WaitEdit {
    /// The item's number.
    pub n: u32,
    /// What the owner is to do, in one sentence.
    #[arg(long)]
    pub what: Option<String>,
    /// The answer you recommend, one of the choices.
    #[arg(long)]
    pub recommend: Option<Say>,
    /// The subtask it belongs to, `T-0001/Menu`, or `none`. A task alone is taken while it has no open subtask.
    #[arg(long, value_name = "TASK/ROW")]
    pub task: Option<Under>,
    /// What the owner needs to decide on it.
    #[command(flatten)]
    pub details: DetailsArgs,
    /// Nothing stands still any more.
    #[arg(long, conflicts_with = "holds")]
    pub holds_nothing: bool,
    /// Its button, read from GitHub anew: about the pull request or the run the item is about.
    #[command(flatten)]
    pub button: ButtonArgs,
    /// It has no button any more.
    #[arg(long, conflicts_with = "button")]
    pub no_button: bool,
}

/// `co wait show`.
#[derive(Debug, Args)]
pub struct WaitShow {
    /// The item's number.
    pub n: u32,
}

/// What the owner needs to decide without asking back.
#[derive(Debug, Default, Args)]
pub struct DetailsArgs {
    /// Where the task stands.
    #[arg(long)]
    pub step: Option<String>,
    /// The situation.
    #[arg(long)]
    pub why: Option<String>,
    /// What the owner does; once a click, in order.
    #[arg(long)]
    pub act: Vec<String>,
    /// Why you advise it.
    #[arg(long)]
    pub because: Option<String>,
    /// An answer and what follows it, such as `yes: the menu goes live`; once for each answer, two or more.
    #[arg(long = "choice")]
    pub choices: Vec<Choice>,
    /// What it takes of the owner, such as `one press`.
    #[arg(long)]
    pub takes: Option<String>,
    /// Until when an answer helps, or `no hurry`.
    #[arg(long)]
    pub by: Option<String>,
    /// How it is taken back, or that it can't be.
    #[arg(long)]
    pub undo: Option<String>,
    /// What stands still until the answer: a member, a row as `T-0001/Menu`, or another item's number; as often as
    /// needed. The answer goes to that member and to who owns that row too.
    #[arg(long)]
    pub holds: Vec<Hold>,
}

/// What an item belongs to: a task or a row of it, or `none`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Under {
    /// To this one.
    Task(About),
    /// To none.
    None,
}

impl FromStr for Under {
    type Err = AboutError;

    fn from_str(text: &str) -> Result<Under, AboutError> {
        match text {
            "none" => Ok(Under::None),
            about => about.parse().map(Under::Task),
        }
    }
}

impl Under {
    /// The task, and the row where it names one.
    fn parts(self) -> (Belongs, Option<RowName>) {
        match self {
            Under::Task(About { task, row }) => (Belongs::Task(task), row),
            Under::None => (Belongs::None, None),
        }
    }
}

impl DetailsArgs {
    /// The details given, of `task`.
    pub fn draft(self, task: Option<Belongs>) -> Draft {
        Draft {
            task,
            step: self.step,
            why: self.why,
            act: (!self.act.is_empty()).then_some(self.act),
            because: self.because,
            choices: (!self.choices.is_empty()).then_some(self.choices),
            takes: self.takes,
            by: self.by,
            undo: self.undo,
            holds: (!self.holds.is_empty()).then_some(self.holds),
        }
    }
}

impl Command for WaitCommand {
    fn queue(&self) -> QueueCheck {
        match self {
            WaitCommand::Add(_) | WaitCommand::Edit(_) | WaitCommand::Done(_) => QueueCheck::Resolve,
            WaitCommand::List(_) | WaitCommand::Show(_) => QueueCheck::Read,
        }
    }

    fn run(self, ctx: &mut Context<'_>, _checked: Checked<Self>) -> Result<ExitCode, Refusal> {
        self.answer(ctx.company.daemon()?, ctx.company.build(), &ctx.company, ctx.out)
    }
}

impl WaitCommand {
    /// Whether it prints for as long as somebody reads.
    pub(crate) fn follows(&self) -> bool {
        matches!(self, WaitCommand::List(WaitList { follow: true, .. }))
    }

    /// Asks `daemon` and prints what it answers on `out`, in the company `build` holds the settings of. `acts` reads what
    /// a button does.
    pub fn answer(
        self,
        daemon: &dyn Daemon,
        build: &Build,
        acts: &impl Acts,
        out: &mut dyn Write,
    ) -> Result<ExitCode, Refusal> {
        match self {
            WaitCommand::Add(add) => {
                let printed = add.run(daemon, build, acts)?;
                out.print(printed)?;
            }
            WaitCommand::Edit(edit) => {
                let edit = edit.read(daemon, acts)?;
                let item = ask::<EditRoute>(daemon, &edit, ANSWER)?;
                let hinted = Hinted(item.details.as_ref());
                let unnamed = Unnamed(&item);
                let button = Now::of(acts, item.button.as_ref());
                out.print(format_args!(
                    "on the owner's list now: {}\n{button}{hinted}{unnamed}",
                    Whole(&item)
                ))?;
            }
            WaitCommand::Show(WaitShow { n }) => {
                let items = ask::<ListRoute>(daemon, &(), ANSWER)?;
                let item = items.iter().find(|item| item.n == n).ok_or(NotListed(n))?;
                let button = Now::of(acts, item.button.as_ref());
                out.print(format_args!("{}\n{button}", Whole(item)))?;
            }
            WaitCommand::Done(WaitDone { n }) => {
                let item = ask::<DoneRoute>(daemon, &n, ANSWER)?;
                out.print(format_args!("off the owner's list: {}\n", Shown(&item)))?;
            }
            WaitCommand::List(WaitList { follow: true, .. }) => {
                return daemon.follow(|line| out.print(line.to_json()?));
            }
            WaitCommand::List(WaitList { json: as_json, .. }) => {
                let items = ask::<ListRoute>(daemon, &(), ANSWER)?;
                let blockers = ask::<BlockersRoute>(daemon, &(), ANSWER)?;
                match as_json {
                    true => out.print(Line::of(items, blockers).to_json()?)?,
                    false if items.is_empty() && blockers.is_empty() => out.print("the owner's list is empty\n")?,
                    false => {
                        out.print(Listed(Some(&items)))?;
                        for blocker in &blockers {
                            out.print(format_args!("{}\n", Blocking(blocker)))?;
                        }
                    }
                }
            }
        }
        Ok(ExitCode::SUCCESS)
    }
}

impl WaitAdd {
    /// The item `daemon` added, and what ends it. No event of a repository whose account `build` names no installation of
    /// the GitHub App for reaches the daemon.
    fn run(self, daemon: &dyn Daemon, build: &Build, acts: &impl Acts) -> Result<String, Refusal> {
        if let Some(n) = self.alike.same_as {
            if !self.details.holds.is_empty() {
                return Err(Refusal::new(format!(
                    "nothing is added with --same-as: write who else waits on that item, `co wait edit {n} --holds …`"
                )));
            }
            let item = ask::<JoinRoute>(daemon, &Join { n, others: None }, ANSWER)?;
            return Ok(Joined(&item).to_string());
        }
        let link = self.pr.map(Link::PullRequest).or(self.run.map(Link::Run));
        let wanted = self.button.wanted(link.as_ref())?;
        let (task, row) = self.task.map(Under::parts).unzip();
        let mut details = self.details.draft(task);
        let recommend = match self.recommend {
            Some(recommend) => recommend,
            None if details.choices.is_none() => {
                details.choices = Some(vec![Choice::done()]);
                Say::done()
            }
            None => return Err(Refusal::new("say which of the choices you recommend: add --recommend")),
        };
        let add = Add {
            what: self.what,
            recommend,
            link,
            details,
            row: row.flatten(),
            button: wanted.map(|wanted| acts.act(&wanted)).transpose()?,
            unlike: self.alike.unlike,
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
        let ends = match (&item.link, item.question) {
            (Some(Link::PullRequest(pr)), _) if heard(&pr.repo) => {
                "it ends with the pull request's merge, close or approval by the owner".to_owned()
            }
            (Some(Link::Run(run)), _) if heard(&run.repo) => {
                "it ends once the run is approved and waits for no other approval, or with the run".to_owned()
            }
            (_, Some(id)) => format!(
                "it is the question {id} of its task, which doesn't close before the owner's answer: `co answer {id} \
                 --take-back` takes it off, `co answer {id} --decision P-…` ends it with what the owner said elsewhere"
            ),
            _ => "nothing tells when it is done: take it off with `co wait done`".to_owned(),
        };
        Ok(format!(
            "on the owner's list: {}\n{ends}\n{}{}{}",
            Shown(&item),
            Now::of(acts, item.button.as_ref()),
            Hinted(item.details.as_ref()),
            Unnamed(&item)
        ))
    }
}

impl WaitEdit {
    /// The edit `daemon` is asked for, its button about what the item is about there.
    fn read(self, daemon: &dyn Daemon, acts: &impl Acts) -> Result<Edit, Refusal> {
        let button = match self.button.button {
            Some(_) => {
                let items = ask::<ListRoute>(daemon, &(), ANSWER)?;
                let item = items.iter().find(|item| item.n == self.n).ok_or(NotListed(self.n))?;
                let wanted = self.button.wanted(item.link.as_ref())?;
                wanted.map(|wanted| acts.act(&wanted)).transpose()?
            }
            None => None,
        };
        let (task, row) = self.task.map(Under::parts).unzip();
        let mut details = self.details.draft(task);
        if self.holds_nothing {
            details.holds = Some(Vec::new());
        }
        Ok(Edit {
            n: self.n,
            what: self.what,
            recommend: self.recommend,
            details,
            row: row.flatten(),
            button,
            no_button: self.no_button,
        })
    }
}

/// The owner's list, followed.
trait Follows {
    /// Hands `print` the owner's list as its JSON line now and at each change, one poll of the daemon after another. It
    /// ends only when the session is no manager's, or the daemon or `print` refuses. A poll answered late is asked
    /// again: it changes nothing. One refused after an update started another daemon runs the binary that update built,
    /// in this one's place.
    fn follow(&self, print: impl FnMut(Line) -> Result<(), Refusal>) -> Result<ExitCode, Refusal>;
}

impl Follows for dyn Daemon + '_ {
    fn follow(&self, mut print: impl FnMut(Line) -> Result<(), Refusal>) -> Result<ExitCode, Refusal> {
        let mut known = None;
        let mut held = Vec::new();
        loop {
            let poll = FollowRoute::POLL;
            let follow = Follow {
                known,
                blockers: Some(held.clone()),
                poll,
            };
            match ask::<FollowRoute>(self, &follow, poll + ANSWER_MARGIN) {
                Ok(Followed::List {
                    changes,
                    items,
                    blockers,
                }) => {
                    known = Some(changes);
                    held = blockers.iter().map(|blocker| blocker.blocker.clone()).collect();
                    print(Line::of(items, blockers))?;
                }
                Ok(Followed::Unchanged) => {}
                Ok(Followed::NotManager) => return Ok(ExitCode::from(NO)),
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
            details: _,
            button: _,
            until,
            question: _,
        } = self.0;
        match recommend.is_done() {
            true => write!(f, "{n}. {what} They say `done` when it is.")?,
            false => write!(f, "{n}. {what} Recommended: {recommend}.")?,
        }
        if let Some(link) = link {
            write!(f, " {link}")?;
        }
        write!(f, " Since {since}.")?;
        match until {
            Some(until) => write!(f, " Put off until {until}."),
            None => Ok(()),
        }
    }
}

/// A blocker to the owner as a line for a chat.
struct Blocking<'a>(&'a OwnersBlocker);

impl fmt::Display for Blocking<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let OwnersBlocker {
            blocker,
            what,
            recommend,
            since,
            details: _,
        } = self.0;
        match what {
            Some(what) => write!(f, "{blocker}. {what}")?,
            None => write!(f, "{blocker}. What it says stays with the task's members.")?,
        }
        if !recommend.is_empty() {
            write!(f, " Recommended: {recommend}.")?;
        }
        write!(f, " Since {since}. `co resolve {blocker} \"<answer>\"` ends it.")
    }
}

/// A line on an item that names no member and no row as waiting for its answer.
struct Unnamed<'a>(&'a Item);

impl fmt::Display for Unnamed<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut holds = self.0.details.iter().flat_map(|details| &details.holds);
        match holds.any(|hold| matches!(hold, Hold::Member(_) | Hold::Row { .. })) {
            true => Ok(()),
            false => writeln!(
                f,
                "hint: it names nobody who waits for the answer: `co wait edit {} --holds <a member, or a row as \
                 T-0001/Menu>` sends it to them too",
                self.0.n
            ),
        }
    }
}

/// A line for each thing that may make the owner ask back.
pub(crate) struct Hinted<'a>(pub(crate) Option<&'a Details>);

impl fmt::Display for Hinted<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let hints = self.0.map(Hint::of).unwrap_or_default();
        hints.iter().try_for_each(|hint| writeln!(f, "hint: {hint}"))
    }
}

/// An item with all the owner needs to decide on it, no newline at its end.
struct Whole<'a>(&'a Item);

impl fmt::Display for Whole<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let item = self.0;
        write!(f, "{}", Shown(item))?;
        let Some(details) = &item.details else {
            return write!(
                f,
                "\nNo details yet: a {} gives them with `co wait edit {}`.",
                called(MANAGER),
                item.n
            );
        };
        let Details {
            task,
            step,
            why,
            act,
            because,
            choices,
            takes,
            by,
            undo,
            holds,
            his,
        } = details;
        if let Some(task) = task {
            write!(f, "\nTask: {task}")?;
        }
        match his {
            Some(His::Topic(topic)) => write!(f, "\nThe owner decides on: {topic}")?,
            Some(His::Decision(id)) => write!(f, "\nKept for the owner by: {id}")?,
            Some(His::Act(why)) => write!(f, "\nThe owner's to do for: {why}")?,
            None => {}
        }
        write!(f, "\nStep: {step}\nSituation: {why}\nWhat to do, {takes}:")?;
        for (click, act) in (1..).zip(act) {
            write!(f, "\n  {click}. {act}")?;
        }
        write!(f, "\nWhy it is advised: {because}\nWhat follows:")?;
        for choice in choices {
            write!(f, "\n  {choice}")?;
        }
        if let Some(by) = by {
            write!(f, "\nBy when: {by}")?;
        }
        write!(f, "\nTo take it back: {undo}")?;
        for (nth, hold) in holds.iter().enumerate() {
            let before = match nth {
                0 => "\nStands still until then: ",
                _ => ", ",
            };
            write!(f, "{before}{hold}")?;
        }
        Ok(())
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
