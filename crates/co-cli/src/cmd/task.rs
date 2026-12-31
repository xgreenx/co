//! `task`, `queue` and `publish`: the task store's commands.

use std::{
    fmt,
    io,
    path::{
        Path,
        PathBuf,
    },
    process::ExitCode,
    time::{
        Duration,
        Instant,
    },
};

use clap::{
    Args,
    Subcommand,
};
use co_core::{
    ChatTaskId,
    Chatted,
    DecisionId,
    Home,
    MANAGER,
    Refusal,
    Repo,
    StaffLimits,
    System,
    TaskId,
    company::OWNER,
    daemon,
};
use co_messages::{
    awaited::{
        Item,
        ListRoute,
    },
    envelope::{
        UnpublishedAsk,
        UnpublishedRoute,
    },
    queue::{
        QueueCheck,
        Stop,
    },
};
use co_review::company::{
    Merges,
    NewTask,
    Pin,
};
use co_store::{
    board::{
        BoardRoute,
        Form,
    },
    goal::Goal,
    order::Subtask,
    origin::Origin,
    publish::{
        AppLogin,
        Pause,
        Publisher,
        Stall,
        Woke,
    },
    queue::Queue,
    roster::Roster,
    stamp::UtcDay as _,
    store::{
        ReadStore,
        Store,
        Writers,
    },
    task::{
        ByThread,
        NoCarry,
        Task,
        Tasks as _,
        Telling,
    },
};
use co_watch::{
    kernel::Kernel,
    queues::{
        QueueRoute,
        Queued,
    },
    stillneeded::{
        Asking,
        Kept,
        Stops,
    },
    watcher::{
        Input,
        Next,
        Watch,
    },
};

use crate::{
    Checked,
    Command,
    Company,
    Context,
    cmd::{
        hook::shelltoml::{
            FILE,
            ShellToml,
        },
        msg::ANSWER,
        order::{
            MoveArgs,
            OrderArgs,
        },
        slack::handed::HandedFile,
    },
    main_head::MainHead,
};

/// How long `co task list` waits for the daemon: it folds every task's log and, for the table, asks GitHub once, and
/// the company board gives the command a minute.
const LIST: Duration = Duration::from_secs(50);
/// How long the publisher's notice to the managers may take.
const TELL_DEADLINE: Duration = Duration::from_secs(10);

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
    /// name the row that does the work of the message from Slack that its task took: the message's thread hears of that
    /// row's pull requests and end alone (manager)
    Thread(ThreadArgs),
    /// whether the owner is asked before each merge of a task: off by any member, on by the manager's decision
    Merges(MergesArgs),
    /// add repos to a running task, or take them off (manager)
    Repos(ReposArgs),
    /// open a task folder; this session becomes its manager (the manager of an open task, or anyone in an empty store)
    New(NewArgs),
    /// copy the task store for a trial: its last commit, as a repository of its own in a missing or empty folder that
    /// no git run there can take back to the company's tasks
    Copy(CopyArgs),
    /// say where the task store's commits lie: `own` gives them a repository in the store's folder, `shared` takes them
    /// back into the main checkout's; none is lost on either way (a team lead or the manager)
    Repository(RepositoryArgs),
}

/// `co task repository <own|shared>`.
#[derive(Debug, Args)]
pub struct RepositoryArgs {
    /// whose repository holds the commits
    #[arg(value_enum)]
    pub whose: Whose,
}

/// Whose repository holds the store's commits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub enum Whose {
    /// The store's own, `.git` in its folder.
    Own,
    /// The main checkout's, of whose branches the store's is one.
    Shared,
}

impl RepositoryArgs {
    /// Moves `store`'s commits where they are to lie, and says where they are then.
    fn run(&self, company: &Company<'_>, store: &Store) -> Result<String, Refusal> {
        if company.copy_folder().is_none() && !company.is_lead_or_terminal()? {
            return Err(Refusal::new(
                "a team lead or the manager moves the task store's repository",
            ));
        }
        // A copy opens as a plain folder, and only a branch moves.
        let copy = company
            .copy()?
            .map(|copied| Store::branch(copied.folder, Writers::Any, System::default()));
        let around = copy.as_ref().and_then(|copy| copy.root().parent());
        let around = around.and_then(|folder| folder.canonicalize().ok());
        let main = company.main_checkout().ok();
        let main = main.and_then(|main| main.canonicalize().ok());
        if around.is_some() && around == main {
            return Err(Refusal::new(
                "CO_STORE lies in the company's checkout, whose repository this would change",
            ));
        }
        let store = copy.as_ref().unwrap_or(store);
        store.writes_itself()?;
        let (moved, place) = match self.whose {
            Whose::Own => (store.own_repository()?, "a repository of its own"),
            Whose::Shared => {
                (store.shared_repository()?, "the main checkout's repository")
            }
        };
        Ok(format!(
            "the task store is at {commit} in {place}. Start the daemon anew: it follows the old place's files\n\
             before the store's lock: {fetched:.1} s the commits, {indexed:.1} s the search of a path; under it: {locked:.2} s\n",
            commit = moved.commit,
            fetched = moved.fetched.as_secs_f64(),
            indexed = moved.indexed.as_secs_f64(),
            locked = moved.locked.as_secs_f64(),
        ))
    }

    /// Refuses where a lock leaves open the place of the store's own repository, or the one where a move prepares it:
    /// decisions read their record there, and git runs outside the lock by the settings it finds in either.
    fn kept(company: &Company<'_>) -> Result<(), Refusal> {
        let shell = ShellToml::of(company.build()).map_err(Refusal::of)?;
        let Some(lock) = shell.lock else {
            return Ok(());
        };
        let home = company.home()?.path();
        let main = company.main_checkout()?;
        // A checkout is found by its real path, and the table may go through a link.
        let real = |path: &Path| path.canonicalize().unwrap_or_else(|_| path.to_owned());
        let places = |main: &Path| {
            let own = Store::company_folder(main).join(".git");
            [own, Store::aside_folder(main)]
        };
        for (place, really) in places(&main).into_iter().zip(places(&real(&main))) {
            if !lock.keeps(&place, home) && !lock.keeps(&really, &real(home)) {
                return Err(Refusal::new(format!(
                    "`[lock]` of {FILE} leaves {place} open, where the store's record would lie: add \"{place}\" to \
                     `kept` first",
                    place = place.display()
                )));
            }
        }
        Ok(())
    }
}

/// `co task copy <folder>`.
#[derive(Debug, Args)]
pub struct CopyArgs {
    /// the folder of the copy: missing or empty
    pub to: PathBuf,
}

/// `co task new <title> --repo <owner/name>… --goal <what it is for> [--differs <…>] [--into <task>] [--pin <commit>]
/// [--slack <S-…>] [--row <row>]`.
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
    /// what the task is for, in the owner's words: its intake's Goal, held against the open tasks and rows
    #[arg(long, value_name = "words")]
    pub goal: Option<String>,
    /// what differs from the open tasks and rows its goal is near to
    #[arg(long, value_name = "words")]
    pub differs: Option<String>,
    /// the open task that takes the Slack message in place of a new task
    #[arg(
        long,
        value_name = "T-…",
        conflicts_with = "differs",
        requires = "slack"
    )]
    pub into: Option<String>,
    /// the open row of that task that does the message's work: the message's thread hears of its pull requests and its
    /// end alone
    #[arg(long, value_name = "row", requires = "into")]
    pub row: Option<String>,
}

impl NewArgs {
    /// Opens the task through `store` as the caller's, pinned to the commit named or to main's head fetched now, and
    /// returns it with its pin.
    fn write(self, company: &Company<'_>, store: &Store) -> Result<(Task, Pin), Refusal> {
        // An open task that takes a message keeps its own goal.
        let said = self
            .goal
            .as_deref()
            .or_else(|| self.into.is_some().then_some(self.title.as_str()));
        let Some(goal) = said.and_then(Goal::said) else {
            return Err(Refusal::new(format!(
                "a new task says what it is for, in the owner's words: {}",
                self.again("--goal")
            )));
        };
        let again = self.again("--differs");
        let main = company.main_checkout()?;
        let head = MainHead::of(company.env(), &main);
        let pin = match self.pin {
            Some(pin) => pin,
            None => company.head_pin(&head)?,
        };
        let mut co = company.opening(store)?;
        let handed = |id| HandedFile::of(&company.state_dir()?).read()?.chatted(id);
        let chatted = self.slack.map(handed).transpose()?;
        let chatted = chatted.map(|chatted| Chatted {
            row: self.row.clone(),
            ..chatted
        });
        let new = NewTask {
            title: &self.title,
            repos: &self.repos,
            pin: &pin,
            chatted: chatted.as_ref(),
            goal: &goal,
            differs: self.differs.as_deref(),
            into: self.into.as_deref(),
            again: &again,
        };
        let task = co.new_task(&new, head.git(), &main)?;
        Ok((task, pin))
    }

    /// This command as typed, `flag` given last with a place for its words.
    fn again(&self, flag: &str) -> String {
        let mut words = vec![
            "co".to_owned(),
            "task".to_owned(),
            "new".to_owned(),
            self.title.clone(),
        ];
        for repo in &self.repos {
            words.extend(["--repo".to_owned(), repo.clone()]);
        }
        let given = [
            ("--goal", self.goal.clone()),
            (
                "--pin",
                self.pin.as_ref().map(|pin| pin.commit().to_string()),
            ),
            ("--slack", self.slack.as_ref().map(ToString::to_string)),
            ("--into", self.into.clone()),
            ("--row", self.row.clone()),
        ];
        for (name, value) in given {
            if let Some(value) = value.filter(|_| name != flag) {
                words.extend([name.to_owned(), value]);
            }
        }
        let typed = shlex::try_join(words.iter().map(String::as_str))
            .unwrap_or_else(|_| words.join(" "));
        format!("`{typed} {flag} \"<…>\"`")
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
    fn write(&self, company: &Company<'_>, store: &Store) -> Result<Vec<Repo>, Refusal> {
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
    fn read(
        store: &ReadStore,
        limits: &StaffLimits,
        listed: &[Item],
    ) -> Result<Quieted, Refusal> {
        let refused = |e: &dyn fmt::Display| Refusal::new(format!("co task quiet: {e}"));
        let index = store.index().map_err(|e| refused(&e))?;
        let roster = Roster::of(store).map_err(|e| refused(&e))?;
        let gone = roster.gone(limits);
        let (now, stops) = (store.now(), Stops::from(&roster));
        let mut tasks = Vec::new();
        for task in index.open() {
            let plan = store.plan(&task.id).map_err(|e| refused(&e))?;
            let changed =
                Kept::changed(&store.root().join(&task.id)).map_err(|e| refused(&e))?;
            let kept = Kept {
                task,
                plan: &plan,
                changed,
                listed: listed.iter().any(|item| {
                    let of = item
                        .details
                        .as_ref()
                        .and_then(|details| details.task.as_ref());
                    of.is_some_and(|of| of.as_str() == task.id)
                }),
            };
            tasks.push(QuietTask {
                id: task.id.clone(),
                lead: task.lead(&gone).unwrap_or(MANAGER).to_owned(),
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
                Asking::Due {
                    last,
                    unsure: false,
                } => {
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
                Asking::Moving { last } => {
                    writeln!(f, "{id}: moves; last move {}", last.utc_day())?
                }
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
                let queue = Queue::read(
                    company.reader()?,
                    &limits,
                    (&mut NoCarry, &ByThread),
                    &|_| false,
                )
                .map_err(|e| Refusal::new(format!("co queue: {e}")))?;
                Ok(Queued {
                    queue,
                    behind: None,
                })
            }
            None => Ok(daemon::ask::<QueueRoute>(company.daemon()?, &(), ANSWER)?),
        }
    }

    /// `queue` as this command prints it: JSON on one line, else a line per seat type with its waiting PRs.
    fn printed(&self, queue: &Queued) -> Result<String, Refusal> {
        if self.json {
            let json = serde_json::to_string(queue)
                .map_err(|e| Refusal::new(format!("co queue: {e}")))?;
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
    fn run(
        &self,
        ctx: &mut Context<'_>,
        checked: &Checked<TaskArgs>,
        telling: Telling,
    ) -> Result<ExitCode, Refusal> {
        let company = &ctx.company;
        let mut co = company.acting(company.store(checked)?)?;
        co.tell(self.id.as_str(), telling)?;
        ctx.out
            .write_all(format!("{} is {telling}\n", self.id).as_bytes())
            .map_err(|e| Refusal::new(format!("co task: {e}")))?;
        Ok(ExitCode::SUCCESS)
    }
}

/// `co task thread <task>/<row> [--slack <S-…>]`.
#[derive(Debug, Args)]
pub struct ThreadArgs {
    /// the row, such as T-0001/Menu
    pub row: Subtask,
    /// the message, by its number, where the task took several
    #[arg(long, value_name = "S-…")]
    pub slack: Option<ChatTaskId>,
}

impl ThreadArgs {
    /// Writes the row through `ctx`'s store as the caller's.
    fn run(
        &self,
        ctx: &mut Context<'_>,
        checked: &Checked<TaskArgs>,
    ) -> Result<ExitCode, Refusal> {
        let company = &ctx.company;
        let mut co = company.acting(company.store(checked)?)?;
        let handed = |id| HandedFile::of(&company.state_dir()?).read()?.chatted(id);
        let message = self.slack.map(handed).transpose()?.map(|of| of.message);
        co.name_thread_row(&self.row, message.as_ref())?;
        ctx.out
            .write_all(
                format!("the message's thread hears of {} alone\n", self.row).as_bytes(),
            )
            .map_err(|e| Refusal::new(format!("co task thread: {e}")))?;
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
    fn run(
        self,
        ctx: &mut Context<'_>,
        checked: &Checked<TaskArgs>,
    ) -> Result<ExitCode, Refusal> {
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
    fn run(
        self,
        ctx: &mut Context<'_>,
        checked: &Checked<TaskArgs>,
    ) -> Result<ExitCode, Refusal> {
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
    fn write(
        &self,
        company: &Company<'_>,
        store: &Store,
    ) -> Result<&'static str, Refusal> {
        let to = match (self.to, self.by) {
            (MergesSwitch::On, Some(id)) => Merges::Company(id),
            (MergesSwitch::Off, None) => Merges::AskOwner,
            (MergesSwitch::On, None) => {
                return Err(Refusal::new("on needs --by <decision>"))
            }
            (MergesSwitch::Off, Some(_)) => {
                return Err(Refusal::new("--by goes with on alone"))
            }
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
            TaskArgs::Task(TaskCommand::Thread(_)) => QueueCheck::Forward,
            TaskArgs::Task(TaskCommand::Merges(_)) => QueueCheck::Forward,
            TaskArgs::Task(TaskCommand::New(_)) => QueueCheck::Forward,
            TaskArgs::Task(TaskCommand::Copy(_)) => QueueCheck::Read,
            TaskArgs::Task(TaskCommand::Repository(_)) => QueueCheck::Upkeep,
            TaskArgs::Publish => QueueCheck::Upkeep,
        }
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        match self {
            TaskArgs::Task(TaskCommand::List(list)) => {
                let form = if list.json { Form::Json } else { Form::Table };
                let printed =
                    daemon::ask::<BoardRoute>(ctx.company.daemon()?, &form, LIST)?;
                let newline = if list.json { "\n" } else { "" };
                ctx.out
                    .write_all(format!("{}{newline}", printed.0).as_bytes())
                    .map_err(|e| Refusal::new(format!("co task list: {e}")))?;
                Ok(ExitCode::SUCCESS)
            }
            TaskArgs::Task(TaskCommand::Show(show)) => {
                let page = ctx.company.page_of(&show.id)?;
                ctx.out
                    .write_all(page.as_bytes())
                    .map_err(|e| Refusal::new(format!("co task show: {e}")))?;
                Ok(ExitCode::SUCCESS)
            }
            TaskArgs::Task(TaskCommand::Quiet) => {
                let printed = {
                    let listed =
                        daemon::ask::<ListRoute>(ctx.company.daemon()?, &(), LIST)?;
                    let limits = ctx.company.build().limits().map_err(Refusal::of)?;
                    Quieted::read(ctx.company.reader()?, &limits, &listed)?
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
                    .write_all(
                        format!("{} repos: {}\n", repos.id, after.join(", ")).as_bytes(),
                    )
                    .map_err(|e| Refusal::new(format!("co task repos: {e}")))?;
                Ok(ExitCode::SUCCESS)
            }
            TaskArgs::Task(TaskCommand::Release(told)) => {
                told.run(ctx, &checked, Telling::Released)
            }
            TaskArgs::Task(TaskCommand::KeepBack(told)) => {
                told.run(ctx, &checked, Telling::KeptBack)
            }
            TaskArgs::Task(TaskCommand::Thread(thread)) => thread.run(ctx, &checked),
            TaskArgs::Task(TaskCommand::Merges(merges)) => {
                let now = merges.write(&ctx.company, ctx.company.store(&checked)?)?;
                ctx.out
                    .write_all(format!("{}: {now}\n", merges.id).as_bytes())
                    .map_err(|e| Refusal::new(format!("co task merges: {e}")))?;
                Ok(ExitCode::SUCCESS)
            }
            TaskArgs::Task(TaskCommand::New(new)) => {
                let store = ctx.company.store(&checked)?;
                let (into, row) = (new.into.is_some(), new.row.clone());
                let (task, pin) = new.write(&ctx.company, store)?;
                let folder = store.root().join(&task.id);
                let said = match (into, row) {
                    (true, Some(row)) => format!(
                        "{0}  takes the message; no task was opened. Its thread hears of {0}/{row} alone\n",
                        task.id
                    ),
                    (true, None) => format!(
                        "{0}  takes the message; no task was opened. No row is named, so its thread hears nothing until \
                         {0} is over: `co task thread {0}/<row>` names the one that does its work\n",
                        task.id
                    ),
                    (false, _) => format!(
                        "{}  {}  pinned at {}\n",
                        task.id,
                        folder.display(),
                        pin.commit()
                    ),
                };
                ctx.out
                    .write_all(said.as_bytes())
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
            TaskArgs::Task(TaskCommand::Repository(whose)) => {
                if whose.whose == Whose::Own && ctx.company.copy_folder().is_none() {
                    RepositoryArgs::kept(&ctx.company)?;
                }
                let said = whose.run(&ctx.company, ctx.company.store(&checked)?)?;
                ctx.out
                    .write_all(said.as_bytes())
                    .map_err(|e| Refusal::new(format!("co task repository: {e}")))?;
                Ok(ExitCode::SUCCESS)
            }
            TaskArgs::Publish => {
                Heard(Watch::new()).publish(&ctx.company, ctx.company.store(&checked)?)
            }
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
    /// starts a publisher that refuses the same way, and the daemon tells the managers once the backlog is late. In a
    /// company without a remote there is nothing to publish.
    fn publish(
        mut self,
        company: &Company<'_>,
        store: &Store,
    ) -> Result<ExitCode, Refusal> {
        let Some(origin) = Origin::company(company.env()) else {
            return Ok(ExitCode::SUCCESS);
        };
        let daemon = company.daemon()?;
        let mut tell = |stall: Stall| {
            if let Err(e) = daemon::ask::<UnpublishedRoute>(
                daemon,
                &UnpublishedAsk { stall },
                TELL_DEADLINE,
            ) {
                tracing::warn!(?stall, "co publish: the managers were not told: {e}");
            }
        };
        let ran =
            self.publisher(company, store, origin)
                .and_then(|(mut publisher, kernel)| {
                    let ran = publisher
                        .run(&mut self, &mut tell)
                        .map_err(|e| Heard::refused(&e));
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

    /// Leaves the statuses of `store`, which no push will: whoever publishes hears of the missing App, not of this.
    fn left(company: &Company<'_>, store: &Store) {
        let left = company.config().and_then(|config| {
            let left = store.leave_unpushed_statuses(&config.routing);
            left.map_err(|e| Heard::refused(&e))
        });
        if let Err(error) = left {
            tracing::warn!(%error, "co publish: each status.md stays as it was");
        }
    }

    /// `store`'s publisher on the App's login, and the kernel that tells this of its branch's ref folder.
    fn publisher<'s>(
        &self,
        company: &'s Company<'_>,
        store: &'s Store,
        origin: Origin,
    ) -> Result<(Publisher<'s>, Kernel), Refusal> {
        let main = company.main_checkout()?;
        let user = Home::of_user().map_err(|e| Heard::refused(&e))?;
        let login = AppLogin::of(&main, user.path()).map_err(|e| {
            Heard::left(company, store);
            Heard::refused(&e)
        })?;
        let publisher = Publisher::new(store, &company.config()?.routing, login, origin);
        let kernel = Kernel::start(self.0.sender()).map_err(|e| Heard::refused(&e))?;
        kernel
            .follow(&publisher.ref_folder().map_err(|e| Heard::refused(&e))?)
            .map_err(|e| Heard::refused(&e))?;
        Ok((publisher, kernel))
    }
}

impl Pause for Heard {
    fn until_change(&mut self, until: Option<Instant>) -> io::Result<Woke> {
        match until {
            Some(at) => self.0.deadlines().set(Retry, at),
            None => self.0.deadlines().cancel(&Retry),
        }
        match self.0.next() {
            Some(Next::Input(Input::Stopped(source))) => {
                Err(io::Error::other(format!("{source} stopped")))
            }
            Some(Next::Input(Input::Dropped(path))) => Err(io::Error::other(format!(
                "{} is no longer followed",
                path.display()
            ))),
            Some(Next::Due(_)) => Ok(Woke::Due),
            Some(Next::Input(_)) => Ok(Woke::Changed),
            None => Err(io::Error::other("the kernel tells of no more changes")),
        }
    }
}
