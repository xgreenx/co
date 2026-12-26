//! `task`, `queue` and `publish`: the task store's commands.

use std::fmt;
use std::io;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::{Duration, Instant};

use clap::{Args, Subcommand};
use co_core::company::OWNER;
use co_core::{ChatTaskId, DecisionId, Home, MANAGER, Refusal, TaskId, daemon};
use co_github::github::GitHub;
use co_ledger::{Projects, Reminders};
use co_messages::awaited::{Item, ListRoute};
use co_messages::envelope::{UnpublishedAsk, UnpublishedRoute};
use co_messages::queue::{QueueCheck, Stop};
use co_review::company::{Merges, NewTask, Pin};
use co_review::decided::Holdings as _;
use co_review::split::{Splits as _, UNREAD};
use co_store::Plan;
use co_store::board::{BoardRoute, Form};
use co_store::origin::Origin;
use co_store::page::{Page, RowStages};
use co_store::publish::{AppLogin, Pause, Publisher, Stall};
use co_store::queue::Queue;
use co_store::raised::TellsQuestions as _;
use co_store::roster::{Directory, Roster};
use co_store::store::{ReadStore, Store};
use co_store::task::{NoCarry, Task, TaskFile, Tasks, Telling};
use co_usage::stamp::UtcDay as _;
use co_watch::kernel::Kernel;
use co_watch::queues::{QueueRoute, Queued};
use co_watch::stillneeded::{Asking, Kept, Stops};
use co_watch::watcher::{Input, Next, Watch};
use jiff::Timestamp;

use crate::cmd::msg::ANSWER;
use crate::cmd::order::{MoveArgs, OrderArgs};
use crate::cmd::slack::handed::HandedFile;
use crate::main_head::MainHead;
use crate::{Checked, Command, Company, Context};

/// How long `co task list` waits for the daemon: it folds every task's log and, for the table, asks GitHub once, and
/// the company board gives the command a minute.
const LIST: Duration = Duration::from_secs(50);
/// How long the publisher's notice to the managers may take.
const TELL_DEADLINE: Duration = Duration::from_secs(10);
/// How many later looks that ended a task's page shows, the last ones.
const LOOKED_SHOWN: usize = 5;

/// `task`, `queue` and `publish`: the task store's commands.
#[derive(Debug, Subcommand)]
pub enum TaskArgs {
    /// the task store
    #[command(subcommand)]
    Task(TaskCommand),
    /// for each review seat type, the PRs waiting on it, the oldest wait first, and how many no member holds
    Queue(QueueArgs),
    /// the open tasks in the order their work is offered, or one task's open rows; the first line is the base that a new
    /// order is made from
    Order(OrderArgs),
    /// Push the task store's commits to origin's `tasks` branch as the company's App while any wait, then exit. Each
    /// write that leaves commits unpublished starts it; a second one exits at once.
    Publish,
}

/// `co task`: the task store.
#[derive(Debug, Subcommand)]
pub enum TaskCommand {
    /// every task with its step, open ones in the manager's order; before the first one, by orbit
    List(ListArgs),
    /// one task on one screen: its step, members, open PRs, blockers and open rows
    Show(ShowArgs),
    /// each open task without a move for five days, whose lead is asked whether it is still needed, then those spared
    Quiet,
    /// say whether an open task that nothing moves is still needed (its team lead or manager)
    Needed(NeededArgs),
    /// give an open task another title, in plain words (its manager or team lead)
    Title(TitleArgs),
    /// put an open task first or last among the tasks, or an open row of one first or last in it (manager)
    Move(MoveArgs),
    /// let a task be told of in the chat (its manager or team lead)
    Release(TellArgs),
    /// tell of a task in no chat any more (its manager or team lead, or a security auditor)
    KeepBack(TellArgs),
    /// whether the owner is asked before each merge of a task: off by any member, on by the manager's decision
    Merges(MergesArgs),
    /// add repos to a running task, or take them off (manager)
    Repos(ReposArgs),
    /// open a task folder; this session becomes its manager (the manager of an open task, or anyone in an empty store)
    New(NewArgs),
    /// copy the task store for a trial: its last commit, as a repository of its own in a missing or empty folder that
    /// no git run there can take back to the company's tasks
    Copy(CopyArgs),
}

/// `co task copy <folder>`.
#[derive(Debug, Args)]
pub struct CopyArgs {
    /// the folder of the copy: missing or empty
    pub to: PathBuf,
}

/// `co task new <title> --repo <owner/name>… [--pin <commit>] [--slack <S-…>]`.
#[derive(Debug, Args)]
pub struct NewArgs {
    /// the task's title
    pub title: String,
    /// each `owner/name`; repeat per repository
    #[arg(long = "repo", required = true, value_name = "owner/name")]
    pub repos: Vec<String>,
    /// the company commit its prompts come from; default: origin's main, fetched now
    #[arg(long, value_name = "commit")]
    pub pin: Option<Pin>,
    /// the task from Slack it is, by its number: its thread hears of it from then on
    #[arg(long, value_name = "S-…")]
    pub slack: Option<ChatTaskId>,
}

impl NewArgs {
    /// Opens the task through `store` as the caller's, pinned to the commit named or to main's head fetched now, and
    /// returns it with its pin.
    fn write(self, company: &Company<'_>, store: &Store) -> Result<(Task, Pin), Refusal> {
        let main = company.main_checkout()?;
        let head = MainHead::of(company.env(), &main);
        let pin = match self.pin {
            Some(pin) => pin,
            None => company.head_pin(&head)?,
        };
        let mut co = company.acting(store)?;
        let handed = |id| HandedFile::of(&company.state_dir()?).read()?.chatted(id);
        let chatted = self.slack.map(handed).transpose()?;
        let new = NewTask {
            title: &self.title,
            repos: &self.repos,
            pin: &pin,
            chatted: chatted.as_ref(),
        };
        let task = co.new_task(&new, head.git(), &main)?;
        Ok((task, pin))
    }
}

impl Company<'_> {
    /// Main's head, fetched now, as the pin of a task to open.
    pub(crate) fn new_pin(&self) -> Result<Pin, Refusal> {
        let main = self.main_checkout()?;
        let head = MainHead::of(self.env(), &main);
        let pin = self.head_pin(&head)?;
        pin.merged(head.git(), &main)?;
        Ok(pin)
    }

    /// Main's head as `head` fetches it. Beside a `CO_STORE` folder nothing is fetched: a clone of `co` itself with the
    /// sample's settings has an `origin` that is not the sample company's.
    fn head_pin(&self, head: &MainHead) -> Result<Pin, Refusal> {
        match self.copy_folder() {
            Some(_) => head.pin()?.parse(),
            None => head.fetched()?.parse(),
        }
    }
}

/// `co task repos <id> add|remove <owner/name>…`.
#[derive(Debug, Args)]
pub struct ReposArgs {
    /// the task
    pub id: TaskId,
    /// add or remove
    pub action: ReposAction,
    /// each `owner/name`
    #[arg(required = true, value_name = "owner/name")]
    pub repos: Vec<String>,
}

/// What `co task repos` does to the named repos.
#[derive(Clone, Copy, Debug, clap::ValueEnum)]
pub enum ReposAction {
    /// The task's PRs may link there, and its members' gh and git writes reach them.
    Add,
    /// Its members' gh and git writes stop reaching them.
    Remove,
}

impl ReposArgs {
    /// Writes the change through `store` as the caller's, refused unless it manages the task, and returns the task's
    /// repos after it.
    fn write(&self, company: &Company<'_>, store: &Store) -> Result<Vec<String>, Refusal> {
        let mut co = company.acting(store)?;
        let task = match self.action {
            ReposAction::Add => co.add_repos(self.id.as_str(), &self.repos),
            ReposAction::Remove => co.remove_repos(self.id.as_str(), &self.repos),
        }?;
        Ok(task.repos)
    }
}

/// `co task list`.
#[derive(Debug, Args)]
pub struct ListArgs {
    /// every task with its steps, members, PRs and open blockers, as JSON for the company board
    #[arg(long)]
    pub json: bool,
}

/// `co task show`.
#[derive(Debug, Args)]
pub struct ShowArgs {
    /// the task
    pub id: TaskId,
}

impl ShowArgs {
    /// The task's page, with what the owner decided for all of it. One whose texts stay with its members is refused to
    /// any other caller, a member that left the staff too.
    fn page(&self, company: &Company<'_>) -> Result<String, Refusal> {
        let refused = |e: &dyn fmt::Display| Refusal::new(format!("co task show: {e}"));
        let store = company.reader()?;
        let id = self.id.as_str();
        let task = store.load(id).map_err(|e| refused(&e))?;
        let closed = company.build().closed_tasks().map_err(|e| refused(&e))?;
        let staff = Directory::load(store).map_err(|e| refused(&e))?;
        if !staff.shows(&task, company.session()?, &closed) {
            return Err(refused(&format!("{id} stays with its members")));
        }
        let github = company.pr_states()?;
        let github = github.as_ref().map(|github| github as &dyn GitHub);
        let questions = task
            .id
            .parse()
            .map_err(|e| refused(&e))
            .and_then(|id| company.of(&[id]));
        let questions = questions.inspect_err(|error| tracing::warn!(%error, "co task show: the questions"));
        let stages = company.stages(Some(&self.id));
        let stages = stages.inspect_err(|error| tracing::warn!(%error, "co task show: how far its rows are"));
        let stages = stages.ok().map(|stages| RowStages {
            sum: stages.counted(&self.id).to_string(),
            old: stages.old(Timestamp::now()),
            untold: stages.failed.clone(),
            rows: stages
                .rows
                .iter()
                .map(|(key, row)| (key.row.clone(), row.to_string()))
                .collect(),
        });
        let page = Page::of(store, &task, github, questions.as_ref().ok(), stages.as_ref()).map_err(|e| refused(&e))?;
        let projects = Projects::of(company.build()).map_err(|e| refused(&e))?;
        let decided = store.whole_task(&task, &projects).map_err(|e| refused(&e))?;
        let split = match task.last_split() {
            Some(last) => {
                let plan = store.text(id, TaskFile::Plan).map_err(|e| refused(&e))?;
                let split = company.looking()?.split_of(&self.id, &plan);
                let split = split.inspect_err(|error| tracing::warn!(%error, "co task show: the counts of its split"));
                let split = split.map_or(UNREAD.to_owned(), |split| split.to_string());
                let answer = match &last.answer {
                    Some(why) => format!(
                        "- First: {}\n- Side by side: {}\n- Tests: {}\n",
                        why.first, why.beside, why.tests
                    ),
                    None => "- Nobody said yet why no other split is faster.\n".to_owned(),
                };
                format!("The split of its rows, as the plan stands:\n{split}What its planner said of it:\n{answer}")
            }
            None => String::new(),
        };
        let reminders = Reminders::of(&**store).map_err(|e| refused(&e))?;
        let mut looks = String::new();
        for (reminder, look) in reminders.looks() {
            if look.row.task.as_str() == id {
                looks += &format!(
                    "  {}, by {} on {}: {}\n",
                    look.row, look.by, reminder.due, reminder.text
                );
            }
        }
        for (look, found) in reminders.looked(id).take(LOOKED_SHOWN) {
            looks += &format!("  {} {found}\n", look.row);
        }
        if !looks.is_empty() {
            looks.insert_str(0, "Later looks at rows that ended:\n");
        }
        Ok(format!("{page}{looks}{split}{}", decided.page()))
    }
}

/// `co task quiet`: each open task as the question whether it is still needed reads it.
struct Quieted(Vec<QuietTask>);

/// An open task, its lead, and whether that lead is asked.
struct QuietTask {
    id: String,
    lead: String,
    asking: Asking,
}

impl Quieted {
    /// Every open task of `store`, at its clock's now.
    fn read(store: &ReadStore, listed: &[Item]) -> Result<Quieted, Refusal> {
        let refused = |e: &dyn fmt::Display| Refusal::new(format!("co task quiet: {e}"));
        let index = store.index().map_err(|e| refused(&e))?;
        let roster = Roster::of(store).map_err(|e| refused(&e))?;
        let (now, stops) = (store.now(), Stops::from(&roster));
        let mut tasks = Vec::new();
        for task in index.open() {
            let text = store.text(&task.id, TaskFile::Plan).map_err(|e| refused(&e))?;
            let plan = Plan::from(text.as_str());
            let changed = Kept::changed(&store.root().join(&task.id)).map_err(|e| refused(&e))?;
            let kept = Kept {
                task,
                plan: &plan,
                changed,
                listed: listed.iter().any(|item| {
                    let of = item.details.as_ref().and_then(|details| details.task.as_ref());
                    of.is_some_and(|of| of.as_str() == task.id)
                }),
            };
            tasks.push(QuietTask {
                id: task.id.clone(),
                lead: task.standing_lead(&roster).unwrap_or(MANAGER).to_owned(),
                asking: kept.asking(&stops, now),
            });
        }
        tasks.sort_by_key(|task| match task.asking {
            Asking::Due { last, .. } => (0, Some(last)),
            Asking::Spared(_) => (1, None),
            Asking::Moving { last } => (2, Some(last)),
        });
        Ok(Quieted(tasks))
    }
}

impl fmt::Display for Quieted {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for task in &self.0 {
            let QuietTask { id, lead, asking } = task;
            match asking {
                Asking::Due { last, unsure: false } => {
                    writeln!(f, "{id}: asks {lead}; last move {}", last.utc_day())?;
                }
                Asking::Due { last, unsure: true } => {
                    writeln!(
                        f,
                        "{id}: asks {OWNER}, its lead can't say; last move {}",
                        last.utc_day()
                    )?;
                }
                Asking::Spared(spared) => writeln!(f, "{id}: not asked, {spared}")?,
                Asking::Moving { last } => writeln!(f, "{id}: moves; last move {}", last.utc_day())?,
            }
        }
        Ok(())
    }
}

/// `co queue`.
#[derive(Debug, Args)]
pub struct QueueArgs {
    /// the queue as JSON
    #[arg(long)]
    pub json: bool,
}

impl QueueArgs {
    /// The review queue: folded here with no carry on a `CO_STORE` folder, whose PRs GitHub does not hold, else
    /// the daemon's, which holds what GitHub last told of each PR.
    fn read(&self, company: &Company<'_>) -> Result<Queued, Refusal> {
        match company.copy_folder() {
            Some(_) => {
                let limits = company
                    .build()
                    .limits()
                    .map_err(|e| Refusal::new(format!("co queue: {e}")))?;
                let queue = Queue::read(company.reader()?, &limits, &mut NoCarry)
                    .map_err(|e| Refusal::new(format!("co queue: {e}")))?;
                Ok(Queued { queue, behind: None })
            }
            None => Ok(daemon::ask::<QueueRoute>(company.daemon()?, &(), ANSWER)?),
        }
    }

    /// `queue` as this command prints it: JSON on one line, else a line per seat type with its waiting PRs.
    fn printed(&self, queue: &Queued) -> Result<String, Refusal> {
        if self.json {
            let json = serde_json::to_string(queue).map_err(|e| Refusal::new(format!("co queue: {e}")))?;
            return Ok(format!("{json}\n"));
        }
        Ok(queue.to_string())
    }
}

/// `co task release` and `co task keep-back`.
#[derive(Debug, Args)]
pub struct TellArgs {
    /// the task
    pub id: TaskId,
}

impl TellArgs {
    /// Writes `telling` through `ctx`'s store as the caller's and prints it.
    fn run(&self, ctx: &mut Context<'_>, checked: &Checked<TaskArgs>, telling: Telling) -> Result<ExitCode, Refusal> {
        let company = &ctx.company;
        let mut co = company.acting(company.store(checked)?)?;
        co.tell(self.id.as_str(), telling)?;
        ctx.out
            .write_all(format!("{} is {telling}\n", self.id).as_bytes())
            .map_err(|e| Refusal::new(format!("co task: {e}")))?;
        Ok(ExitCode::SUCCESS)
    }
}

/// `co task title <id> <title>`.
#[derive(Debug, Args)]
pub struct TitleArgs {
    /// the task
    pub id: TaskId,
    /// its new title: what it is for, in words a reader outside it knows
    pub title: String,
}

impl TitleArgs {
    /// Writes the title through `ctx`'s store as the caller's.
    fn run(self, ctx: &mut Context<'_>, checked: &Checked<TaskArgs>) -> Result<ExitCode, Refusal> {
        let company = &ctx.company;
        let mut co = company.acting(company.store(checked)?)?;
        let task = co.retitle(self.id.as_str(), &self.title)?;
        ctx.out
            .write_all(format!("{}: {}\n", task.id, task.title).as_bytes())
            .map_err(|e| Refusal::new(format!("co task title: {e}")))?;
        Ok(ExitCode::SUCCESS)
    }
}

/// `co task needed`.
#[derive(Debug, Args)]
pub struct NeededArgs {
    /// the task
    pub id: TaskId,
    /// the answer
    #[command(flatten)]
    pub answer: NeededAnswer,
}

/// Whether a task is still needed, as its lead says it.
#[derive(Debug, Args)]
#[group(required = true, multiple = false)]
pub struct NeededAnswer {
    /// it is needed, and why: the owner's words or the open row that asks for it; you are asked again after two weeks at
    /// the earliest
    #[arg(long, value_name = "why")]
    pub because: Option<String>,
    /// you can't say: the owner is asked
    #[arg(long)]
    pub unsure: bool,
}

impl NeededArgs {
    /// Records the answer through `ctx`'s store as the caller's and prints what follows.
    fn run(self, ctx: &mut Context<'_>, checked: &Checked<TaskArgs>) -> Result<ExitCode, Refusal> {
        let company = &ctx.company;
        let mut co = company.acting(company.store(checked)?)?;
        let follows = match self.answer.unsure {
            true => format!("{OWNER} is asked whether {} is still needed", self.id),
            false => format!("{} is needed", self.id),
        };
        co.needed(self.id.as_str(), self.answer.because)?;
        ctx.out
            .write_all(format!("{follows}\n").as_bytes())
            .map_err(|e| Refusal::new(format!("co task needed: {e}")))?;
        Ok(ExitCode::SUCCESS)
    }
}

/// `co task merges <id> on --by <decision>|off`.
#[derive(Debug, Args)]
pub struct MergesArgs {
    /// the task
    pub id: TaskId,
    /// on: the company merges what the table of `approvals.toml` leaves to it (manager); off: the owner is asked first
    pub to: MergesSwitch,
    /// the owner's decision that switches it on, for the whole of this task and newer than its off
    #[arg(long, value_name = "decision", required_if_eq("to", "on"))]
    pub by: Option<DecisionId>,
}

/// What `co task merges` sets.
#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub enum MergesSwitch {
    /// The company merges without the owner.
    On,
    /// The owner is asked about each merge.
    Off,
}

impl MergesArgs {
    /// Writes the switch through `store` as the caller's, and returns how it stands after it.
    fn write(&self, company: &Company<'_>, store: &Store) -> Result<&'static str, Refusal> {
        let to = match (self.to, self.by) {
            (MergesSwitch::On, Some(id)) => Merges::Company(id),
            (MergesSwitch::Off, None) => Merges::AskOwner,
            (MergesSwitch::On, None) => return Err(Refusal::new("on needs --by <decision>")),
            (MergesSwitch::Off, Some(_)) => return Err(Refusal::new("--by goes with on alone")),
        };
        let mut co = company.acting(store)?;
        let task = co.set_merges(&self.id, to)?;
        Ok(match task.merges_without_owner() {
            true => "the company merges what approvals.toml leaves to it",
            false => "the owner is asked about each merge",
        })
    }
}

impl Command for TaskArgs {
    fn queue(&self) -> QueueCheck {
        match self {
            TaskArgs::Task(TaskCommand::List(_)) => QueueCheck::Read,
            TaskArgs::Task(TaskCommand::Show(_)) => QueueCheck::Read,
            TaskArgs::Task(TaskCommand::Quiet) => QueueCheck::Read,
            TaskArgs::Task(TaskCommand::Needed(_)) => QueueCheck::Resolve,
            TaskArgs::Queue(_) => QueueCheck::Read,
            TaskArgs::Order(order) => order.queue(),
            TaskArgs::Task(TaskCommand::Move(_)) => QueueCheck::Forward,
            TaskArgs::Task(TaskCommand::Title(_)) => QueueCheck::Forward,
            TaskArgs::Task(TaskCommand::Repos(_)) => QueueCheck::Forward,
            TaskArgs::Task(TaskCommand::KeepBack(_)) => QueueCheck::Stop(Stop::Hold),
            TaskArgs::Task(TaskCommand::Release(_)) => QueueCheck::Forward,
            TaskArgs::Task(TaskCommand::Merges(_)) => QueueCheck::Forward,
            TaskArgs::Task(TaskCommand::New(_)) => QueueCheck::Forward,
            TaskArgs::Task(TaskCommand::Copy(_)) => QueueCheck::Read,
            // A process each write starts, which waits on no one's queue.
            TaskArgs::Publish => QueueCheck::Read,
        }
    }

    fn run(self, ctx: &mut Context<'_>, checked: Checked<Self>) -> Result<ExitCode, Refusal> {
        match self {
            TaskArgs::Task(TaskCommand::List(list)) => {
                let form = if list.json { Form::Json } else { Form::Table };
                let printed = daemon::ask::<BoardRoute>(ctx.company.daemon()?, &form, LIST)?;
                let newline = if list.json { "\n" } else { "" };
                ctx.out
                    .write_all(format!("{}{newline}", printed.0).as_bytes())
                    .map_err(|e| Refusal::new(format!("co task list: {e}")))?;
                Ok(ExitCode::SUCCESS)
            }
            TaskArgs::Task(TaskCommand::Show(show)) => {
                let page = show.page(&ctx.company)?;
                ctx.out
                    .write_all(page.as_bytes())
                    .map_err(|e| Refusal::new(format!("co task show: {e}")))?;
                Ok(ExitCode::SUCCESS)
            }
            TaskArgs::Task(TaskCommand::Quiet) => {
                let printed = {
                    let listed = daemon::ask::<ListRoute>(ctx.company.daemon()?, &(), LIST)?;
                    Quieted::read(ctx.company.reader()?, &listed)?
                };
                ctx.out
                    .write_all(printed.to_string().as_bytes())
                    .map_err(|e| Refusal::new(format!("co task quiet: {e}")))?;
                Ok(ExitCode::SUCCESS)
            }
            TaskArgs::Task(TaskCommand::Needed(needed)) => needed.run(ctx, &checked),
            TaskArgs::Task(TaskCommand::Title(title)) => title.run(ctx, &checked),
            TaskArgs::Queue(args) => {
                let printed = args.printed(&args.read(&ctx.company)?)?;
                ctx.out
                    .write_all(printed.as_bytes())
                    .map_err(|e| Refusal::new(format!("co queue: {e}")))?;
                Ok(ExitCode::SUCCESS)
            }
            TaskArgs::Order(order) => {
                let printed = order.run(&ctx.company, &checked)?;
                ctx.out
                    .write_all(printed.as_bytes())
                    .map_err(|e| Refusal::new(format!("co order: {e}")))?;
                Ok(ExitCode::SUCCESS)
            }
            TaskArgs::Task(TaskCommand::Repos(repos)) => {
                let after = repos.write(&ctx.company, ctx.company.store(&checked)?)?;
                ctx.out
                    .write_all(format!("{} repos: {}\n", repos.id, after.join(", ")).as_bytes())
                    .map_err(|e| Refusal::new(format!("co task repos: {e}")))?;
                Ok(ExitCode::SUCCESS)
            }
            TaskArgs::Task(TaskCommand::Release(told)) => told.run(ctx, &checked, Telling::Released),
            TaskArgs::Task(TaskCommand::KeepBack(told)) => told.run(ctx, &checked, Telling::KeptBack),
            TaskArgs::Task(TaskCommand::Merges(merges)) => {
                let now = merges.write(&ctx.company, ctx.company.store(&checked)?)?;
                ctx.out
                    .write_all(format!("{}: {now}\n", merges.id).as_bytes())
                    .map_err(|e| Refusal::new(format!("co task merges: {e}")))?;
                Ok(ExitCode::SUCCESS)
            }
            TaskArgs::Task(TaskCommand::New(new)) => {
                let store = ctx.company.store(&checked)?;
                let (task, pin) = new.write(&ctx.company, store)?;
                let folder = store.root().join(&task.id);
                ctx.out
                    .write_all(format!("{}  {}  pinned at {}\n", task.id, folder.display(), pin.commit()).as_bytes())
                    .map_err(|e| Refusal::new(format!("co task new: {e}")))?;
                Ok(ExitCode::SUCCESS)
            }
            TaskArgs::Task(TaskCommand::Move(moved)) => {
                let said = moved.write(&ctx.company, ctx.company.store(&checked)?)?;
                ctx.out
                    .write_all(said.as_bytes())
                    .map_err(|e| Refusal::new(format!("co task move: {e}")))?;
                Ok(ExitCode::SUCCESS)
            }
            TaskArgs::Task(TaskCommand::Copy(copy)) => {
                let commit = ctx.company.reader()?.copy(&copy.to)?;
                let said = format!(
                    "{to}: the task store at {commit}, a repository of its own; nothing done there reaches the company's \
                     tasks. Run co on it with CO_STORE={to}\n",
                    to = copy.to.display()
                );
                ctx.out
                    .write_all(said.as_bytes())
                    .map_err(|e| Refusal::new(format!("co task copy: {e}")))?;
                Ok(ExitCode::SUCCESS)
            }
            TaskArgs::Publish => Heard(Watch::new()).publish(&ctx.company, ctx.company.reader()?),
        }
    }
}

/// The deadline of a failed push's next try.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Retry;

/// The kernel's word on the store's ref folder, and the next try's deadline.
struct Heard(Watch<Retry>);

impl Heard {
    /// Pushes `store`'s branch until origin's has every commit, waking on the branch's ref folder and on a retry's
    /// deadline, and tells the managers of a stall through the daemon. A refusal is a failing publish: each write
    /// starts a publisher that refuses the same way, and the daemon tells the managers once the backlog is late.
    fn publish(mut self, company: &Company<'_>, store: &ReadStore) -> Result<ExitCode, Refusal> {
        let daemon = company.daemon()?;
        let mut tell = |stall: Stall| {
            if let Err(e) = daemon::ask::<UnpublishedRoute>(daemon, &UnpublishedAsk { stall }, TELL_DEADLINE) {
                tracing::warn!(?stall, "co publish: the managers were not told: {e}");
            }
        };
        let ran = self.publisher(company, store).and_then(|(mut publisher, kernel)| {
            let ran = publisher.run(&mut self, &mut tell).map_err(|e| Heard::refused(&e));
            drop(kernel);
            ran
        });
        ran.inspect_err(|_| tell(Stall::Failing))?;
        Ok(ExitCode::SUCCESS)
    }

    /// `e` as `co publish`'s refusal.
    fn refused(e: &dyn fmt::Display) -> Refusal {
        Refusal::new(format!("co publish: {e}"))
    }

    /// `store`'s publisher on the App's login, and the kernel that tells this of its branch's ref folder.
    fn publisher<'s>(&self, company: &Company<'_>, store: &'s ReadStore) -> Result<(Publisher<'s>, Kernel), Refusal> {
        let main = company.main_checkout()?;
        let user = Home::of_user().map_err(|e| Heard::refused(&e))?;
        let login = AppLogin::of(&main, user.path()).map_err(|e| Heard::refused(&e))?;
        let publisher = Publisher::new(store, login, Origin::company(company.env()));
        let kernel = Kernel::start(self.0.sender()).map_err(|e| Heard::refused(&e))?;
        kernel
            .follow(&publisher.ref_folder().map_err(|e| Heard::refused(&e))?)
            .map_err(|e| Heard::refused(&e))?;
        Ok((publisher, kernel))
    }
}

impl Pause for Heard {
    fn until_change(&mut self, until: Option<Instant>) -> io::Result<()> {
        match until {
            Some(at) => self.0.deadlines().set(Retry, at),
            None => self.0.deadlines().cancel(&Retry),
        }
        match self.0.next() {
            Some(Next::Input(Input::Stopped(source))) => Err(io::Error::other(format!("{source} stopped"))),
            Some(Next::Input(Input::Dropped(path))) => {
                Err(io::Error::other(format!("{} is no longer followed", path.display())))
            }
            _ => Ok(()),
        }
    }
}
