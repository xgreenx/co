//! Task actions: assign, take, plan writes, route, step, link, verdict, block and resolve.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
        HashMap,
    },
    path::Path,
    str::FromStr,
    sync::Arc,
};

use co_core::{
    Assigned,
    At,
    Body,
    Build,
    CODE_OWNER,
    Cell as _,
    ChangeName,
    ChatMessage,
    Chatted,
    CompanyRoles,
    Config,
    ConfigError,
    Created,
    DEVELOPER,
    DecisionId,
    DifferenceId,
    Event,
    GateName,
    Joined,
    KeptBack,
    LearnedOwed,
    MANAGER,
    MergesWithoutOwner,
    Needed,
    OneLine as _,
    Pinned,
    PointAnswered,
    PrLinked,
    PrRow,
    PullRequestRef,
    REVIEWER,
    Refusal,
    Released,
    Repo,
    ReposAdded,
    ReposRemoved,
    RowOpened,
    SECURITY_AUDITOR,
    SessionRecords,
    Sha,
    TEAM_LEAD,
    TakeSaid,
    Taken,
    TaskId,
    Titled,
    Unassigned,
    WATCHER,
    WentBack,
    company::OWNER,
};
use co_github::{
    Carry,
    GitHubError,
    GitReads,
    PinState,
};
use co_ledger::{
    LogError,
    decisions::{
        Ledger,
        Moment,
        WordGiven,
    },
};
use co_messages::button::fixed::FixedError;
use co_store::{
    LastPlanned,
    Need,
    Plan,
    Row,
    RowState,
    Stands,
    Wait,
    Waits,
    What,
    called::called,
    exchanges::Exchanges,
    goal::Goal,
    order::{
        OrderError,
        PutError,
        Subtask,
    },
    raised::{
        TaskQuestions,
        TellsQuestions,
    },
    roster::{
        Absent,
        DirectoryError,
        Member,
        Roster,
        RosterError,
        Session,
        TellsConversation,
    },
    spec,
    stamp::UtcDay as _,
    steps::StepsError,
    store::{
        ReadStore,
        Store,
        StoreError,
        Write,
        Writer,
    },
    task::{
        Carries,
        CarryError,
        LoadError,
        MissingError,
        Of,
        Task,
        TaskFile,
        Tasks,
        Telling,
        UnfitError,
    },
    worked_on::WorkedOn,
};
use jiff::{
    SignedDuration,
    Timestamp,
};
use thiserror::Error;

use crate::{
    allowance::InWork,
    at_work::{
        Handing,
        Known,
    },
    before_code::{
        BeforeCode,
        Built,
        PointsTaken,
    },
    beside::{
        Area,
        Group,
    },
    free::FreeRow,
    fresh::{
        Begins,
        FreshStart,
    },
    holds::{
        HeadLints,
        Holds,
        TellsMoves,
        TellsStages,
        Untold,
    },
    last_row::Open,
    live::ReadFirst,
    plan::{
        HandFile,
        PastCo,
        Planned,
        Rewrite,
    },
    sets::QuestionsError,
    split::{
        SplitAnswer,
        Unanswered,
    },
    take::{
        Taker,
        Takes,
        Taking,
    },
    tested::TellsTested,
    wanted::{
        Filled,
        Wanted,
    },
};

/// The name of the row that a task opened outside every session begins with.
const FIRST_ROW: &str = "First";

/// Who merges what `[gate.merge]` leaves to the company, in one task.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Merges {
    /// The company, by this decision of the owner.
    Company(DecisionId),
    /// Nobody before the owner is asked.
    AskOwner,
}

/// What a take gave.
#[derive(Clone, Debug)]
pub struct Took {
    /// The task, with the takes.
    pub task: Task,
    /// The row it named, as the plan has it now.
    pub row: Row,
    /// The others: those named with it, then those that joined.
    pub joined: Vec<Row>,
    /// Why it gave none of these, which the member named too.
    pub gone: Vec<Refusal>,
    /// Whether they go on in another conversation than its member runs.
    pub anew: bool,
}

impl Took {
    /// The open requests of its rows, each once.
    pub fn requests(&self) -> Vec<&ChangeName> {
        let mut requests: Vec<&ChangeName> = Vec::new();
        for row in [&self.row].into_iter().chain(&self.joined) {
            for change in self.task.open_requests_of(row.id(), Of::Work) {
                if !requests.contains(&change) {
                    requests.push(change);
                }
            }
        }
        requests
    }

    /// The ids of the other rows, as a text lists them; none where it gave one row.
    pub fn with(&self) -> Option<String> {
        let ids: Vec<&str> = self.joined.iter().map(Row::id).collect();
        (!ids.is_empty()).then(|| ids.join(", "))
    }
}

/// A plan whose rows a name does not tell apart.
pub(crate) trait NotOne {
    /// Why `words` name no one row of the task's plan, `found` the rows they name.
    fn not_one(&self, words: &[&str], found: &[Row]) -> Refusal;
}

impl NotOne for TaskId {
    fn not_one(&self, words: &[&str], found: &[Row]) -> Refusal {
        let wanted = words
            .iter()
            .map(|word| Row::id_of(word))
            .collect::<Vec<_>>()
            .join(" ");
        let many = found.len();
        if many < 2 {
            return Refusal::new(format!(
                "{self}'s plan.md has {many} rows named '{wanted}', not one."
            ));
        }
        let rows: Vec<String> = found
            .iter()
            .map(|row| format!("- {}", Row::cut(&row.label)))
            .collect();
        Refusal::new(format!(
            "{self}'s plan.md has {many} rows named '{wanted}': name one by more words of its label.\n{}",
            rows.join("\n")
        ))
    }
}

/// Why a task action wrote nothing.
#[derive(Debug, Error)]
pub enum CompanyError {
    /// The company refuses it, for a reason the member reads.
    #[error(transparent)]
    Refused(#[from] Refusal),
    /// A verdict is refused until its reviewer read something.
    #[error(transparent)]
    ReadFirst(#[from] ReadFirst),
    /// The task does not load.
    #[error(transparent)]
    Load(#[from] LoadError),
    /// The store could not be read or written.
    #[error(transparent)]
    Store(#[from] StoreError),
    /// The steps of a task's rows do not read.
    #[error(transparent)]
    Steps(#[from] StepsError),
    /// The orders of the work do not read, or one is not written.
    #[error(transparent)]
    Order(#[from] OrderError),
    /// A task or a row was not put at its place.
    #[error(transparent)]
    Put(#[from] PutError),
    /// The staff's roster does not read.
    #[error(transparent)]
    Roster(#[from] RosterError),
    /// The build's config does not read.
    #[error(transparent)]
    Config(#[from] ConfigError),
    /// A row of the notes log that does not read.
    #[error(transparent)]
    Log(#[from] LogError),
    /// The members' names do not read.
    #[error(transparent)]
    Directory(#[from] DirectoryError),
    /// GitHub has not worked out yet whether this PR merges.
    #[error("GitHub is working out whether {0} merges: run it again.")]
    Unsettled(PullRequestRef),
    /// GitHub named two heads of this PR in two answers, twice: somebody pushed just now.
    #[error("The head of {pr} moved while GitHub was asked. Run it again.")]
    Moved {
        /// The PR.
        pr: PullRequestRef,
        /// The two heads; the answers do not say which is newer.
        heads: [Sha; 2],
    },
    /// GitHub did not answer.
    #[error(transparent)]
    GitHub(#[from] GitHubError),
    /// Nobody can tell whether a fact of a version fails.
    #[error(transparent)]
    Unfit(#[from] UnfitError),
    /// The settings of the questions a change is asked do not read.
    #[error(transparent)]
    Questions(#[from] QuestionsError),
    /// An act of a run or a release can't be read.
    #[error(transparent)]
    Fixed(#[from] FixedError),
    /// GitHub did not tell which earlier verdicts count, and the action rests on one of them.
    #[error(transparent)]
    Carry(#[from] CarryError),
    /// A plan's rows are split anew, and nobody said why no other split is faster.
    #[error(transparent)]
    Unanswered(#[from] Box<Unanswered>),
}

impl From<MissingError> for CompanyError {
    fn from(error: MissingError) -> CompanyError {
        match error {
            MissingError::Carry(error) => error.into(),
            MissingError::GitHub(error) => error.into(),
        }
    }
}

impl From<CompanyError> for Refusal {
    /// The refusal a member reads: the company's own reason, else what failed under it.
    fn from(error: CompanyError) -> Refusal {
        match error {
            CompanyError::Refused(refusal) => refusal,
            other => Refusal::of(other),
        }
    }
}

/// A task's pin: a full 40-character company commit, which the task reads its prompts from for life.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pin(Sha);

/// A task to open.
#[derive(Clone, Copy, Debug)]
pub struct NewTask<'a> {
    /// Its title.
    pub title: &'a str,
    /// Each repository it works in, `owner/name`.
    pub repos: &'a [String],
    /// The commit of the company's checkout its prompts come from.
    pub pin: &'a Pin,
    /// The message of a chat that gave it, if one did.
    pub chatted: Option<&'a Chatted>,
    /// What it is for, which its intake holds as its `Goal`.
    pub goal: &'a Goal,
    /// What differs from the open tasks and rows its goal is near to, where the opener said it.
    pub differs: Option<&'a str>,
    /// The open task that takes the chat's message in place of a new one, where the opener named it.
    pub into: Option<&'a str>,
    /// How the opener gives what differs, which a refusal for the missing answer names: its command again, or its file.
    pub again: &'a str,
}

impl Pin {
    /// The commit.
    pub fn commit(&self) -> &Sha {
        &self.0
    }

    /// Refused unless `checkout` finds it on origin's main in the `main` checkout, since only main's commits passed
    /// review.
    pub fn merged(&self, checkout: &impl GitReads, main: &Path) -> Result<(), Refusal> {
        let Pin(commit) = self;
        let pin = commit.as_str();
        let state = checkout.pin_state(main, commit).map_err(|e| {
            Refusal::new(format!("cannot read {pin} in {}: {e}", main.display()))
        })?;
        match state {
            PinState::Merged => Ok(()),
            PinState::Unmerged => Err(Refusal::new(format!(
                "{pin} is not on origin's main; a pin is a merged commit, main's head at intake"
            ))),
            PinState::Unknown => Err(Refusal::new(format!(
                "{pin} is not a commit of this repository; a pin is a company commit on main"
            ))),
        }
    }
}

impl FromStr for Pin {
    type Err = Refusal;

    fn from_str(text: &str) -> Result<Pin, Refusal> {
        text.parse().map(Pin).map_err(|_| {
            Refusal::new(format!(
                "a pin is a full 40-character company commit, not {text:?}"
            ))
        })
    }
}

/// One role given to one session on a task, as `co assign` names it.
#[derive(Clone, Copy, Debug)]
pub struct Assignment<'a> {
    /// The task's id.
    pub task_id: &'a TaskId,
    /// The role.
    pub role: &'a str,
    /// The session's id.
    pub member: &'a str,
    /// The session's name in the sidebar, under which its clones live.
    pub name: &'a str,
    /// The one repo this member works for; a code owner names one.
    pub repo: Option<&'a str>,
    /// A peer developer's author, by name: the member whose PRs it reviews.
    pub reviews: Option<&'a str>,
}

/// The company as one session acts on its tasks.
pub struct Company<'a, S = Store> {
    /// The build's config.
    pub config: &'a Config,
    /// The build: which roles are briefed, and the templates new tasks take.
    pub build: &'a Build,
    /// The task store: a [`ReadStore`] for who only looks, so nothing it does can write.
    pub store: &'a S,
    /// The session acting.
    pub session: Session,
    /// Which earlier verdicts count at a PR's commit, for the `status.md` each write leaves.
    pub carry: Box<dyn Carries<Error = CarryError> + 'a>,
    /// Which pull requests members hold back from their merge.
    pub holds: Box<dyn Holds + 'a>,
    /// What the lints keep from its merge.
    pub lints: Box<dyn HeadLints + 'a>,
    /// Whether the tests of a request passed that GitHub runs no check of.
    pub tests: Box<dyn TellsTested + 'a>,
    /// The open questions of a task, which keep it from closing.
    pub questions: Box<dyn TellsQuestions + 'a>,
    /// How far the open rows are.
    pub stages: Box<dyn TellsStages + 'a>,
    /// What moves the members' rows on beside their own work.
    pub moves: Box<dyn TellsMoves + 'a>,
    /// Which conversation the session acts from.
    pub conversation: Box<dyn TellsConversation + 'a>,
}

impl<'a, S> Company<'a, S> {
    /// The watcher's company over `store`: it carries no verdict, and holds, questions, stages and moves tell nothing.
    pub fn watcher(config: &'a Config, build: &'a Build, store: &'a S) -> Company<'a, S> {
        Company {
            config,
            build,
            store,
            session: Session::watcher(),
            carry: Box::new(None::<Carry<'_>>),
            holds: Box::new(Untold),
            lints: Box::new(Untold),
            tests: Box::new(Untold),
            questions: Box::new(Untold),
            stages: Box::new(Untold),
            moves: Box::new(Untold),
            conversation: Box::new(Untold),
        }
    }
}

/// Which open tasks' questions must be asked of the daemon before a write.
pub(crate) trait QuestionTasks: Tasks {
    /// The open tasks of `tasks` whose questions a row waits for; empty when no open task has a left row, a point put to
    /// the owner, no order a difference from it, or a row waiting on a question.
    fn question_tasks(&self, tasks: &[Arc<Task>]) -> Result<Vec<TaskId>, CompanyError> {
        let open: Vec<&Arc<Task>> = tasks.iter().filter(|task| task.open()).collect();
        let differs = Ledger::of(self)?.has_differences();
        let mut named = false;
        for task in &open {
            let question = |need: &Need| matches!(need.what, What::Question { .. });
            let rows = self.plan(&task.id)?.rows();
            named = !task.row_lefts.is_empty()
                || differs
                || task.points_asked().next().is_some()
                || rows.iter().flat_map(|row| &row.needs).any(question);
            if named {
                break;
            }
        }
        if !named {
            return Ok(Vec::new());
        }
        // A question's id does not say which task it was asked in.
        Ok(open
            .iter()
            .filter_map(|task| task.id.parse().ok())
            .collect())
    }
}

impl<T: Tasks + ?Sized> QuestionTasks for T {}

/// The questions that rows wait for, of whoever tells them.
pub trait Named: TellsQuestions {
    /// How the questions stand that the open ones of `tasks`, all of `store`, wait for, which every wait of a row reads.
    /// Asked before a write, which holds the store while it lasts, and only where one of them has a row that names a
    /// question.
    fn named_in(
        &self,
        store: &ReadStore,
        tasks: &[Arc<Task>],
    ) -> Result<TaskQuestions, CompanyError> {
        let open = store.question_tasks(tasks)?;
        if open.is_empty() {
            return Ok(TaskQuestions::default());
        }
        Ok(self.of(&open)?)
    }
}

impl<T: TellsQuestions + ?Sized> Named for T {}

/// Why a locked write stops before committing: it needs something asked or read outside the lock, or it failed.
pub(crate) enum AskFirst {
    /// Ask the daemon for these tasks' questions outside the lock, then try again.
    Questions(Vec<TaskId>),
    /// Read outside the lock what whoever takes these rows is asked before their code, then try again.
    BeforeCode(Built),
    /// The write failed.
    Error(CompanyError),
}

impl From<StoreError> for AskFirst {
    fn from(error: StoreError) -> AskFirst {
        AskFirst::Error(error.into())
    }
}

impl From<CompanyError> for AskFirst {
    fn from(error: CompanyError) -> AskFirst {
        AskFirst::Error(error)
    }
}

impl From<LogError> for AskFirst {
    fn from(error: LogError) -> AskFirst {
        AskFirst::Error(error.into())
    }
}

impl From<LoadError> for AskFirst {
    fn from(error: LoadError) -> AskFirst {
        AskFirst::Error(error.into())
    }
}

impl From<Refusal> for AskFirst {
    fn from(error: Refusal) -> AskFirst {
        AskFirst::Error(error.into())
    }
}

/// What a retryable write asked and read outside the lock already.
#[derive(Default)]
pub(crate) struct AskedQuestions {
    ids: Vec<TaskId>,
    questions: TaskQuestions,
    /// Whether the settings ask anything before the code.
    asks_before_code: bool,
    before_code: Option<(Built, Option<BeforeCode>)>,
}

impl AskedQuestions {
    /// What whoever takes the rows of `built` is asked before their code, or [`AskFirst::BeforeCode`] where it was not
    /// read yet, or for rows that stood otherwise.
    pub(crate) fn before_code(
        &self,
        built: Built,
    ) -> Result<Option<&BeforeCode>, AskFirst> {
        if built.is_empty() || !self.asks_before_code {
            return Ok(None);
        }
        match &self.before_code {
            Some((read, asks)) if *read == built => Ok(asks.as_ref()),
            _ => Err(AskFirst::BeforeCode(built)),
        }
    }

    /// The questions for `needed`, or [`AskFirst::Questions`] when a task in `needed` was not asked yet.
    pub(crate) fn for_tasks(
        &self,
        needed: Vec<TaskId>,
    ) -> Result<TaskQuestions, AskFirst> {
        if needed.is_empty() {
            return Ok(TaskQuestions::default());
        }
        match needed.iter().all(|id| self.ids.contains(id)) {
            true => Ok(self.questions.clone()),
            false => Err(AskFirst::Questions(needed)),
        }
    }
}

impl Company<'_> {
    /// Runs `decide` under the store lock, supplying what the daemon must answer or the ledger holds outside the lock.
    /// A pass that needs such returns [`AskFirst::Questions`] or [`AskFirst::BeforeCode`] before writing anything, so the
    /// lock drops without committing and `decide` runs again with it.
    pub(crate) fn write_with_questions<T>(
        &mut self,
        mut decide: impl FnMut(
            &mut Self,
            &mut Write<'_>,
            &AskedQuestions,
        ) -> Result<T, AskFirst>,
    ) -> Result<T, CompanyError> {
        let store = self.store;
        let mut asked = AskedQuestions {
            asks_before_code: self.asks_before_code(),
            ..AskedQuestions::default()
        };
        loop {
            match store.write(|write| decide(self, write, &asked)) {
                Ok(done) => return Ok(done),
                Err(AskFirst::Questions(ids)) => {
                    asked.questions = self.questions.of(&ids)?;
                    asked.ids = ids;
                }
                Err(AskFirst::BeforeCode(built)) => {
                    let asks = self.before_code(&built)?;
                    asked.before_code = Some((built, asks));
                }
                Err(AskFirst::Error(error)) => return Err(error),
            }
        }
    }
}

impl<S: AsRef<ReadStore>> Company<'_, S> {
    /// [`Named::named_in`], as whoever tells the company its questions knows them, with the rows that an ask waits at. Where
    /// no row names a question, whoever does not answer keeps nothing from being offered: the asked rows only come first.
    pub fn questions_of(
        &self,
        tasks: &[Arc<Task>],
    ) -> Result<TaskQuestions, CompanyError> {
        let open = self.store.as_ref().question_tasks(tasks)?;
        Ok(match open.is_empty() {
            true => self.questions.of(&[]).unwrap_or_default(),
            false => self.questions.of(&open)?,
        })
    }

    /// The member of `roster` this session is, refused to one that is none.
    pub fn standing<'r>(&self, roster: &'r Roster) -> Result<&'r Member, Refusal> {
        roster.by_session(&self.session.id).ok_or_else(|| {
            Refusal::new(format!(
                "session {} is no standing member, and only a standing member takes a row.",
                self.session.id
            ))
        })
    }

    /// The staff as its log stands, refused when this session left it: whatever task still lists it, it writes to none.
    pub(crate) fn staff(&self) -> Result<Arc<Roster>, CompanyError> {
        let roster = self.store.as_ref().roster()?;
        match roster.left(&self.session.id) {
            Some(left) => Err(left.refusal().into()),
            None => Ok(roster),
        }
    }

    /// Who of the staff runs no task and gets no notice, as the build's limits have it.
    pub fn gone(&self) -> Result<Absent, CompanyError> {
        Ok(self.staff()?.gone(&self.build.limits()?))
    }

    /// This session as `task` knows it: without its conversation where that joined the task as a member that has left
    /// the staff since, so it holds nothing of that member's.
    pub(crate) fn known(&self, task: &Task, staff: &Roster) -> Session {
        let joined_as = task.member_of(&self.session);
        let left = joined_as.is_some_and(|member| staff.fired.contains(member));
        Session {
            id: self.session.id.clone(),
            claude: self.session.claude.clone().filter(|_| !left),
        }
    }

    /// The member of `task` this session is, as the task knows it ([`Company::known`]).
    pub(crate) fn member_of<'t>(
        &self,
        task: &'t Task,
        staff: &Roster,
    ) -> Option<&'t str> {
        task.member_of(&self.known(task, staff))
    }

    /// The role this session holds in `task`, as the task knows it ([`Company::known`]).
    pub(crate) fn role<'t>(&self, task: &'t Task, staff: &Roster) -> Option<&'t str> {
        task.role_of(&self.known(task, staff))
    }

    /// Whether this session leads `task`: it is one of its team leads or managers, as the task knows it.
    pub(crate) fn leads(&self, task: &Task, staff: &Roster) -> bool {
        matches!(self.role(task, staff), Some(TEAM_LEAD | MANAGER))
    }

    /// The role this session holds in `task`, refused when it left the staff or holds none, or none of `roles` when any
    /// are named.
    pub(crate) fn member<'t>(
        &self,
        task: &'t Task,
        roles: &[&str],
    ) -> Result<&'t str, CompanyError> {
        Ok(self.member_in(task, &*self.staff()?, roles)?)
    }

    /// [`Company::member`] with the staff read already.
    pub(crate) fn member_in<'t>(
        &self,
        task: &'t Task,
        staff: &Roster,
        roles: &[&str],
    ) -> Result<&'t str, Refusal> {
        let Some(role) = self.role(task, staff) else {
            return Err(Refusal::new(format!(
                "session {} is not a member of {}; a member joins it by taking a row: co take {} <row>.",
                self.session.id, task.id, task.id
            )));
        };
        if !roles.is_empty() && !roles.contains(&role) {
            return Err(Refusal::new(format!(
                "this belongs to {}; this session is {role} in {}.",
                roles
                    .iter()
                    .map(|role| called(role).to_string())
                    .collect::<Vec<_>>()
                    .join(" or "),
                task.id,
                role = called(role)
            )));
        }
        Ok(role)
    }

    /// The position a record is written as: `role`, this session's own, or with `on_behalf` the position of a subagent
    /// the manager ran, which `name` names in lowercase letters, digits and dashes.
    pub(crate) fn position<'r>(
        &self,
        role: &'r str,
        on_behalf: Option<&'r str>,
        name: &str,
    ) -> Result<&'r str, Refusal> {
        if !name.is_empty() && on_behalf.is_none() {
            return Err(Refusal::new(format!(
                "--name names a subagent the {} ran; pass it with --for <position>.",
                called(MANAGER)
            )));
        }
        if !name.is_empty() && !Session::is_name(name) {
            return Err(Refusal::new(format!(
                "the name {name:?} is not lowercase letters, digits and dashes."
            )));
        }
        let held = |position: &str| {
            self.config
                .approvals
                .roles
                .iter()
                .any(|held| held == position)
        };
        let Some(on_behalf) = on_behalf else {
            if !held(role) {
                return Err(Refusal::new(format!(
                    "the {} holds no position and records no verdict: it reports by message.",
                    called(role)
                )));
            }
            return Ok(role);
        };
        if role != MANAGER {
            return Err(Refusal::new(format!(
                "only the {} records for a subagent it ran, since a subagent shares its session.",
                called(MANAGER)
            )));
        }
        if !held(on_behalf) {
            return Err(Refusal::new(format!("no position {on_behalf:?}")));
        }
        Ok(on_behalf)
    }

    /// Refused when `text` holds a credential: task files are pushed to the tasks branch.
    pub(crate) fn clean(&self, text: &str) -> Result<(), Refusal> {
        match self.config.approvals.secret(text) {
            Some(found) => Err(Refusal::new(format!(
                "the text holds a credential ({found}); task files are pushed to the tasks branch, so remove it."
            ))),
            None => Ok(()),
        }
    }
}

impl Company<'_> {
    /// Writes a task's hand file whole, for the task's own manager or team lead; the text it replaced and the one
    /// written. A row that names a member anew is refused while the task is paused, and one that says what only `co`
    /// may, [`Plan::typed`], always. A file that moved since the
    /// rewrite's base (another lead's write, a member's take) is refused under the store lock, naming the lines that
    /// moved, so no write reverts them.
    pub fn plan(&mut self, rewrite: &Rewrite<'_>) -> Result<Planned, CompanyError> {
        let store = self.store;
        let known = self.known_for(rewrite)?;
        let planned = store.write(|write| {
            let planned = self.written(write, rewrite, known.clone())?;
            let planned = self.says_shares(rewrite.task_id, planned)?;
            self.says_risk(write, rewrite.task_id, planned)
        });
        planned.map_err(|error| self.counted(error))
    }

    /// [`Company::planned`], refused where it gives a row to a member with a piece in work, as `known` tells it.
    pub(crate) fn written(
        &mut self,
        write: &mut Write<'_>,
        rewrite: &Rewrite<'_>,
        known: Option<Handing>,
    ) -> Result<Planned, CompanyError> {
        if let Some(known) = known
            && let Some(refusal) = self.hands_to_busy(write, rewrite, known)?
        {
            return Err(refusal.into());
        }
        self.planned(write, rewrite)
    }

    /// The write itself, inside `write`.
    pub(crate) fn planned(
        &mut self,
        write: &mut Write<'_>,
        rewrite: &Rewrite<'_>,
    ) -> Result<Planned, CompanyError> {
        let task = write.load(rewrite.task_id.as_str())?;
        self.member(&task, rewrite.file.writers())?;
        self.clean(rewrite.text)?;
        if let SplitAnswer::Given(answer) = rewrite.split {
            self.clean(answer)?;
        }
        let past = self.past_co(rewrite)?;
        let refused = |refusal: Refusal| CompanyError::from(past.beside(refusal));
        if let Some(refusal) = rewrite.refusal() {
            return Err(refused(refusal));
        }
        let file = rewrite.file.file();
        let roster = task
            .paused
            .map(|_| self.store.as_ref().roster())
            .transpose()?;
        let id = rewrite.task_id.as_str();
        let last = self.edited_plan(rewrite)?;
        // What an edit past `co` left was judged by nobody yet, so each check compares with the plan before it.
        let before = match &last {
            Some(last) => last.text().to_owned(),
            None => write.text(id, file)?,
        };
        let names = self.build.role_names()?;
        // A missing plan reads as an empty text, so each fault here is one of the store.
        let others = |id: &str| Ok::<_, CompanyError>(self.store.as_ref().plan(id)?);
        let over = |held: &str| -> Result<String, CompanyError> {
            let given = |roster: &Roster| rewrite.pause_refusal(&before, &task, roster);
            if let Some(refusal) = roster.as_deref().and_then(given) {
                return Err(refused(refusal));
            }
            if let Some(refusal) = rewrite.noted(&before) {
                return Err(refused(refusal));
            }
            let text = rewrite.over(held)?;
            if let Some(refusal) = rewrite.typed(&before, others)? {
                return Err(refused(refusal));
            }
            if let Some(refusal) = self.stepless(rewrite, &before) {
                return Err(refused(refusal));
            }
            Ok(rewrite.keyed(text, &names))
        };
        if let Some(refusal) = Company::unknown_features(write, rewrite, &before)? {
            return Err(refused(refusal));
        }
        if let Some(refusal) = self.unbound(write, rewrite, (&task, &before))? {
            return Err(refused(refusal));
        }
        let split = match rewrite.file {
            HandFile::Plan if self.config.routing.asks_split => {
                let held = write.text(id, file)?;
                let text = over(&held)?;
                let split = rewrite
                    .split_line(&task, &before, &text)
                    .map_err(|lacks| Box::new(lacks.after(past.clone())))?;
                if let Some(split) = &split
                    && let Some(lacks) =
                        self.answers_near(rewrite, split, (&before, &text))?
                {
                    return Err(Box::new(lacks.after(past.clone())).into());
                }
                split
            }
            _ => None,
        };
        let words = match rewrite.file {
            HandFile::Plan => {
                let after = over(&write.text(id, file)?)?;
                self.words_on_rows(write, rewrite, (&before, &after))?
            }
            _ => {
                Company::no_word(rewrite)?;
                Vec::new()
            }
        };
        let steps = match rewrite.steps.is_empty() {
            true => Vec::new(),
            false => {
                let held = write.text(id, file)?;
                self.step_rows(write, rewrite, &over(&held)?)?
            }
        };
        let (held, after) = write.replace(id, file, over, file.name())?;
        // The plan reads so by a hand edit, which decides nothing until `co plan` wrote it.
        if held == after && last.is_some() {
            write.records(id, file, file.name())?;
        }
        let took_over = last
            .as_ref()
            .and_then(|last| last.taken_over(&held, &after));
        let lost = Company::steps_lost(write, rewrite.task_id, &steps)?;
        write.add_task_rows(id, &steps, "steps")?;
        let mut owes = Vec::new();
        if let Some(split) = split {
            if split.answer.is_none() {
                owes.clone_from(&split.rows);
            }
            self.append(write, id, split.into(), None)?;
        }
        let worded: Vec<DecisionId> = words.iter().map(|word| word.order).collect();
        if !words.is_empty() {
            let lines: Vec<_> = words.iter().map(WordGiven::line).collect();
            write.add_rows(&lines, "what will be otherwise than an order says")?;
            let new = words.iter().flat_map(|word| &word.otherwise);
            let new: Vec<DifferenceId> = new.map(|one| one.id).collect();
            self.can_ask(write, &new, None)?;
        }
        if rewrite.file == HandFile::Plan {
            self.tells_opened(write, rewrite.task_id, (&before, &after))?;
            self.print_decisions(write, rewrite.task_id.as_str())?;
        }
        if rewrite.file == HandFile::Spec {
            self.said_anew(write, rewrite, (&before, &after))?;
        }
        Ok(Planned {
            file: rewrite.file,
            before,
            after,
            took_over,
            owes,
            lost,
            audits: Vec::new(),
            worded,
        })
    }

    /// The plan that `rewrite` goes over as `co plan` last wrote it, where its file was edited past `co` since; none for any other
    /// file. The file on the disk tells, since a write may have changed the plan itself before.
    pub(crate) fn edited_plan<'r>(
        &self,
        rewrite: &Rewrite<'r>,
    ) -> Result<Option<LastPlanned<'r>>, CompanyError> {
        if rewrite.file != HandFile::Plan {
            return Ok(None);
        }
        let id = rewrite.task_id.as_str();
        let last = LastPlanned::of(self.store, id)?;
        let is_edited = !last.is(&self.store.text(id, TaskFile::Plan)?);
        Ok(is_edited.then_some(last))
    }

    /// What an edit past `co` left in the plan that `rewrite` goes over.
    pub(crate) fn past_co(&self, rewrite: &Rewrite<'_>) -> Result<PastCo, CompanyError> {
        let Some(last) = self.edited_plan(rewrite)? else {
            return Ok(PastCo::default());
        };
        let held = self.store.text(rewrite.task_id.as_str(), TaskFile::Plan)?;
        Ok(PastCo(last.edited(&held)))
    }

    /// What `rewrite` over `held` is judged by: the text of [`Company::edited_plan`] where there is one, else `held`.
    pub(crate) fn judged_from(
        &self,
        rewrite: &Rewrite<'_>,
        held: String,
    ) -> Result<String, CompanyError> {
        let last = self.edited_plan(rewrite)?;
        Ok(last.map_or(held, |last| last.text().to_owned()))
    }

    /// Records each row that was over in the plan `before` and is open in the one `after`, which `write` put in its place.
    pub(crate) fn tells_opened(
        &mut self,
        write: &mut Write<'_>,
        task: &TaskId,
        (before, after): (&str, &str),
    ) -> Result<(), CompanyError> {
        for row in Plan::from(after).opened_since(&Plan::from(before)) {
            let opened = RowOpened {
                row: row.id().to_owned(),
            };
            self.append(write, task.as_str(), opened.into(), None)?;
        }
        Ok(())
    }
}

impl<S: AsRef<ReadStore>> Company<'_, S> {
    /// Appends `body` to `task_id` as this session, inside `write`, and `text` to the PR's thread for a message or a
    /// verdict on a PR the task links; a manager's first write to the task keeps its
    /// conversation as an alias first, since the owner's word to it is read from there and the app's record of it goes
    /// when its process exits.
    pub(crate) fn append(
        &mut self,
        write: &mut Write<'_>,
        task_id: &str,
        body: Body,
        text: Option<&str>,
    ) -> Result<Task, CompanyError> {
        if let Some(claude) = self.session.claude.clone()
            && !matches!(body, Body::Joined(_))
        {
            let task = write.load(task_id)?;
            if !task.aliases.contains_key(&claude)
                && task.role_of(&self.session) == Some(MANAGER)
            {
                self.append(
                    write,
                    task_id,
                    Joined {
                        claude_session: claude,
                    }
                    .into(),
                    None,
                )?;
            }
        }
        Ok(write.append(task_id, body, self.writer(), text)?)
    }

    /// This session, as the writer of a task's events.
    pub(crate) fn writer(&mut self) -> Writer<'_, dyn Carries<Error = CarryError> + '_> {
        Writer {
            session: &self.session,
            routing: &self.config.routing,
            carry: self.carry.as_mut(),
        }
    }
}

impl Company<'_> {
    /// Ends `old`'s place on each open task it manages once `new` manages it too, as
    /// when the owner moves the manager to
    /// another session, and on each closed task whose close left `old` owing its answer
    /// on what it learned, whose record then names
    /// `new` in its place; a line per task. The caller manages every such task, and all of it is checked before the
    /// first write. `old`'s verdicts, threads and PRs stay its own, and the conversations `records` holds for it stay
    /// the task's aliases of it, so the owner's word to it is still read once its process is gone.
    pub fn handover(
        &mut self,
        old: &str,
        new: &str,
        records: &SessionRecords,
    ) -> Result<Vec<String>, CompanyError> {
        if old == new {
            return Err(Refusal::new(format!(
                "a handover moves the {} to another session; both are {old}.",
                called(MANAGER)
            ))
            .into());
        }
        let store = self.store;
        store.write(|write| {
            let staff = self.staff()?;
            let listing = write.tasks()?;
            let tasks = listing
                .tasks
                .into_iter()
                .filter(|task| (task.open() || task.left_owing(old)) && task.members.contains_key(old));
            let tasks = tasks.collect::<Vec<_>>();
            for task in &tasks {
                let held = task.members.get(old).map(String::as_str).unwrap_or_default();
                if self.role(task, &staff) != Some(MANAGER) {
                    return Err(Refusal::new(format!(
                        "{old} is {held} in {}, which this session does not manage: its {manager} runs the handover.",
                        task.id,
                        held = called(held),
                        manager = called(MANAGER)
                    ))
                    .into());
                }
                if held != MANAGER {
                    return Err(Refusal::new(format!(
                        "{old} is {held} in {}: a handover moves the {manager}; a team member's work stays with its \
                         session.",
                        task.id,
                        held = called(held),
                        manager = called(MANAGER)
                    ))
                    .into());
                }
                if task.members.get(new).map(String::as_str) != Some(MANAGER) {
                    let line = Event {
                        at: write.now().into(),
                        session: old.to_owned(),
                        body: Body::from(Assigned {
                            role: MANAGER.to_owned(),
                            member: new.to_owned(),
                            name: MANAGER.to_owned(),
                            repo: None,
                            reviews: String::new(),
                        }),
                    };
                    let line = line
                        .to_json()
                        .map_err(|error| Refusal::new(format!("the line that names {new}: {error}")))?;
                    return Err(Refusal::new(format!(
                        "{new} does not manage {id}, and no `co` command makes a {manager}: {OWNER} first adds this line \
                         at the end of {log}, and commits it there:\n{line}",
                        id = task.id,
                        log = store.root().join(&task.id).join("events.jsonl").display(),
                        manager = called(MANAGER)
                    ))
                    .into());
                }
            }
            let former = Session {
                id: old.to_owned(),
                claude: None,
            };
            let conversations = records.conversations_of(old).map_err(Refusal::from)?;
            let mut lines = Vec::new();
            for task in tasks {
                for claude in conversations
                    .iter()
                    .filter(|claude| !task.aliases.contains_key(*claude))
                {
                    let writer = Writer {
                        session: &former,
                        routing: &self.config.routing,
                        carry: self.carry.as_mut(),
                    };
                    let joined = Joined {
                        claude_session: claude.clone(),
                    };
                    write.append(&task.id, joined.into(), writer, None)?;
                }
                let mut task = self.append(write, &task.id, Unassigned { member: old.to_owned() }.into(), None)?;
                if task.left_owing(old) {
                    let owed = task.learned_owed.iter().flatten();
                    let members = owed
                        .filter(|member| task.left_owing(member))
                        .map(|member| if member == old { new } else { member.as_str() }.to_owned())
                        .collect();
                    task = self.append(write, &task.id, LearnedOwed { members }.into(), None)?;
                }
                let read = task.aliases.iter().filter(|(_, member)| *member == old);
                let read = read.map(|(claude, _)| claude.as_str()).collect::<BTreeSet<_>>();
                let read = match read.is_empty() {
                    true => "no conversation: none was recorded, so a veto typed only there is not read".to_owned(),
                    false => read.into_iter().collect::<Vec<_>>().join(", "),
                };
                lines.push(format!(
                    "{}: {} {old} -> {new}; {OWNER}'s words to {old} read from {read}",
                    task.id,
                    called(MANAGER)
                ));
            }
            Ok(lines)
        })
    }

    /// Gives this standing member the open row of the task's plan whose owner cell reads `free (<its role>)` or names it
    /// alone, named by its id or, where rows share it, by more of its label's first words, with or without the marks a
    /// label carries: the cell then says that it took the row, under the name the task knows it by, and it holds the
    /// row's review position on the task in the repos the row works in. The first take wins. Refused for a row that waits,
    /// with what it waits for. Small free rows of the task join it, as many as fit, but for one that another member has
    /// just been offered. Of several named rows it gives those that are still free. It writes nothing where it asks why the
    /// rows come to more points than the member should have in work, or to less while others fit, or why a big one stays
    /// whole.
    pub fn take(
        &mut self,
        task_id: &TaskId,
        wanted: impl Into<Wanted>,
    ) -> Result<Took, CompanyError> {
        let wanted = wanted.into();
        let TakeSaid {
            alone,
            because,
            whole,
            mend,
            joins,
        } = &wanted.said;
        for said in [alone, because, whole, mend, joins].into_iter().flatten() {
            if said.trim().is_empty() {
                return Err(Refusal::new(
                    "say why in a few words: it is kept with the take.",
                )
                .into());
            }
            self.clean(said)?;
        }
        for point in &wanted.points {
            self.clean(&point.answer.to_string())?;
        }
        let roster = self.staff()?;
        let (member, limits) = (
            self.standing(&roster)?,
            self.build.limits_by(&self.config.routing)?,
        );
        let stages = self.stages.stages();
        let exchanges = Exchanges::of(self.build)?;
        self.write_with_questions(|co, write, asked| {
            let open = Open::of(write)?;
            let questions = asked.for_tasks(write.question_tasks(open.tasks())?)?;
            let listing = write.tasks()?;
            let fresh = FreshStart {
                roster: &roster,
                exchanges: exchanges.as_ref(),
            };
            let (mut worked, mut next) = (WorkedOn::default(), None);
            if wanted.said.joins.is_none() {
                let session = &member.session;
                worked = fresh.worked_in(&listing.tasks, session);
                next = fresh.next(&*write, &listing.tasks, session)?;
            }
            let known = Known {
                questions,
                stages: stages.clone(),
            };
            let board = co.board_of(write, open, &roster, known)?;
            if let Some(took) = &next {
                return Err(Refusal::new(format!(
                    "you took {took} and begin it in another conversation: take the next row there."
                ))
                .into());
            }
            let taking = Taking {
                member,
                limits: &limits,
                staff: co.sharing(&roster, write.now()),
                wanted: &wanted,
                waits: &board.waits,
                board: Some(&board),
                fresh: Some((&fresh, &worked)),
                asked,
            };
            co.take_in(write, task_id, &taking)
        })
    }

    /// Why nobody takes `row` of `task` yet: a question it waits for since its member let it go is open.
    fn awaits_answer(waits: &Waits, task: &Task, row: &Row) -> Option<Refusal> {
        let left = task.row_lefts.get(row.id())?;
        let needed = waits.needed(&task.id, row);
        let open: Vec<String> = needed
            .iter()
            .filter(|one| {
                one.stands == Stands::Open && left.waits.contains(&one.need.text)
            })
            .map(ToString::to_string)
            .collect();
        (!open.is_empty()).then(|| {
            Refusal::new(format!(
                "row {} of {} waits for {} since {} let it go: it is offered once that is answered.",
                row.id(),
                task.id,
                open.join(", "),
                left.name
            ))
        })
    }

    /// The take `taking` of rows of `task_id`, within `write`.
    pub(crate) fn take_in(
        &mut self,
        write: &mut Write<'_>,
        task_id: &TaskId,
        taking: &Taking<'_>,
    ) -> Result<Took, AskFirst> {
        let Taking {
            member,
            limits,
            staff,
            wanted,
            waits,
            board,
            fresh,
            asked,
        } = *taking;
        let one_named = |plan: &Plan, words: &str| {
            let words: Vec<&str> = words.split_whitespace().collect();
            let count = |found: Vec<Row>| task_id.not_one(&words, &found);
            <[Row; 1]>::try_from(plan.named(&words))
                .map(|[row]| row)
                .map_err(count)
        };
        let task = write.load(task_id.as_str())?;
        let roster = self.staff()?;
        let hold = roster.hold.as_ref();
        let session = self.known(&task, &roster);
        let id = task.member_of(&session).unwrap_or(&session.id).to_owned();
        let name = task.names.get(&id).unwrap_or(&member.name).clone();
        let plan = TaskFile::Plan;
        let last = LastPlanned::of(self.store, task_id.as_str())?;
        let now = write.now();
        let joins = match &wanted.said.joins {
            Some(joins) => {
                let row = one_named(&*write.plan(task_id.as_str())?, joins)?;
                if row.ended() || !row.owned_by(&name) {
                    return Err(Refusal::new(format!(
                        "row {} of {task_id} is no open row of yours, so nothing joins its request.",
                        row.id()
                    ))
                    .into());
                }
                Some(row.id().to_owned())
            }
            None => None,
        };
        let mut answered = Vec::new();
        let mut given: Vec<(&str, Row)> = Vec::new();
        let (mut joined, mut gone, mut said) =
            (Vec::new(), Vec::new(), TakeSaid::default());
        let mut claim = |text: &str| -> Result<String, AskFirst> {
            let plan = Plan::from(text);
            let named: Vec<(&str, Row)> = wanted
                .rows
                .iter()
                .map(|words| Ok((words.as_str(), one_named(&plan, words)?)))
                .collect::<Result<_, Refusal>>()?;
            if let Some(refusal) = last.refusal(text) {
                return Err(refusal.into());
            }
            // Why `row` can't be taken in one piece with the rows `beside` it.
            let refusal = |row: &Row, beside: &[&Row]| {
                let taker = Taker {
                    member,
                    session: &session,
                    limits,
                    staff,
                };
                if let Some(refusal) = task.take_refusal(&taker, row) {
                    return Some(task.refused_take(refusal, &plan, waits, &taker));
                }
                if let Some(refusal) = Company::awaits_answer(waits, &task, row) {
                    return Some(refusal);
                }
                // Work that has begun goes on past what the row waits for, and past its other open requests.
                let state = waits.state(&task.id, row);
                let stops = match state {
                    // What is built before the word on its order is built before the owner knows of it.
                    RowState::Held(_)
                    | RowState::Waits {
                        wait: Wait::Word { .. },
                        ..
                    } => true,
                    // Its member builds the rows of one feature in their order, in one request.
                    RowState::Waits { ref wait, .. }
                        if wait.is_for(task_id, |id| {
                            plan.took_beside(&name, id, row)
                                || beside.iter().any(|one| one.id() == id)
                        }) =>
                    {
                        false
                    }
                    RowState::Waits { .. } | RowState::InReview { .. } => board.is_some(),
                    RowState::Done
                    | RowState::Dropped
                    | RowState::Taken(_)
                    | RowState::Ready(_) => false,
                };
                if stops {
                    return Some(Refusal::new(format!(
                        "row {} of {task_id} {state}.",
                        row.id()
                    )));
                }
                let hold =
                    hold.filter(|hold| board.is_some() && hold.stops(&task, row))?;
                Some(Refusal::of(hold))
            };
            for (words, row) in named {
                match refusal(&row, &[]) {
                    Some(refusal) => gone.push(refusal),
                    None if given.iter().any(|(_, one)| one.line == row.line) => {}
                    None => given.push((words, row)),
                }
            }
            let Some((_, first)) = given.first() else {
                let why: Vec<&str> = gone.iter().map(Refusal::reason).collect();
                return Err(Refusal::new(why.join("\n")).into());
            };
            let points_of = |joined: &[Row]| -> Result<PointsTaken, AskFirst> {
                let rows = || given.iter().map(|(_, row)| row).chain(joined);
                Ok(match asked.before_code(Built::of(&task, rows()))? {
                    Some(asks) => asks.of_take(&task, &plan, rows(), &wanted.points)?,
                    None => PointsTaken::unasked(&wanted.points)?,
                })
            };
            // The rows of a request that goes along are one piece.
            let goes: BTreeSet<ChangeName> = given
                .iter()
                .flat_map(|(_, row)| task.goes_with(row.id()))
                .collect();
            let mut along = plan.open_rows();
            along.retain(|row| {
                task.goes_with(row.id()).iter().any(|pr| goes.contains(pr))
                    && !given.iter().any(|(_, one)| one.line == row.line)
            });
            if let Some(board) = board {
                let rows = || given.iter().map(|(_, row)| row);
                let hand = board.in_hand(member, &wanted.moves);
                let before =
                    rows().fold(hand, |sum, row| sum.without(task_id.as_str(), row));
                // Whose chat is on the row goes on with it, whatever else they have.
                let is_on = |row: &Row| roster.is_on(member, task_id, row.id());
                if wanted.said.mend.is_none()
                    && joins.is_none()
                    && let Some(refusal) = rows()
                        .filter(|row| !is_on(row))
                        .find_map(|row| before.refuses(&task, row))
                {
                    let unnamed = board.unnamed(&before, member, &wanted.moves);
                    return Err(
                        Refusal::new(format!("{}{unnamed}", refusal.reason())).into()
                    );
                }
                let open = plan.open_rows();
                let on_offer = board.on_offer(member, (&task.id, first.id()), now, &[]);
                let free =
                    FreeRow::among(member, &open, &task, limits, None).filter(|row| {
                        waits.state(&task.id, row).ready()
                            && plan.named(&[row.id()]).len() == 1
                            && Company::awaits_answer(waits, &task, row).is_none()
                            && board.goes_on(&task, row)
                            && board.meets_needs(&task, row)
                            && !on_offer.contains(&(task.id.clone(), row.id().to_owned()))
                            && !task.gave_back(row.id(), &member.name)
                            && !rows().any(|one| one.line == row.line)
                    });
                let mut free: Vec<Row> = free.cloned().collect();
                free.sort_by_cached_key(|row| board.places.of(&task.id, row));
                let group = Group {
                    task: &task,
                    first,
                    left: before.clone().with(task_id.as_str(), rows().skip(1)).left(),
                    routing: &self.config.routing,
                };
                // Whoever says why it takes a row alone gets that row alone.
                if wanted.said.alone.is_none() {
                    joined = group.beside(free.clone());
                }
                let mut along = along;
                along.retain(|row| !joined.iter().any(|one| one.line == row.line));
                let named = given.iter().map(|(_, row)| row);
                let piece: Vec<&Row> = named.chain(&along).collect();
                let refused = along.iter().find_map(|row| refusal(row, &piece));
                if let Some(refused) = refused {
                    return Err(refused.into());
                }
                joined.extend(along);
                free.retain(|row| !joined.iter().any(|one| one.line == row.line));
                let area = Area::of(first, &task.repos);
                free.sort_by_cached_key(|row| area.near(&Area::of(row, &task.repos)));
                let points = points_of(&joined)?;
                let filled = Filled {
                    task: task_id,
                    named: given.iter().map(|(words, row)| (*words, row)).collect(),
                    gone: &gone,
                    in_work: before.with(task_id.as_str(), rows().chain(&joined)),
                    others: free,
                    big: rows()
                        .chain(&joined)
                        .filter(|row| self.config.routing.asks_split && InWork::big(row))
                        .filter(|row| !task.kept_whole().any(|kept| kept == row.id()))
                        .collect(),
                    said: &wanted.said,
                    points,
                };
                (said, answered) = filled.asks()?;
            } else if let Some(beside) = along.first()
                && let Some(change) = task
                    .goes_with(beside.id())
                    .iter()
                    .find(|pr| goes.contains(pr))
            {
                let beside: Vec<String> = along
                    .iter()
                    .filter(|row| task.goes_with(row.id()).contains(change))
                    .map(|row| row.id().to_owned())
                    .collect();
                return Err(task.goes_whole(first.id(), &beside, change).into());
            } else {
                answered = points_of(&[])?.all()?;
            }
            let rows = given.iter().map(|(_, row)| row).chain(&joined);
            let owners: HashMap<String, String> = rows
                .map(|row| (row.line.clone(), row.taken_by(&name)))
                .collect();
            Ok(plan.with_owners(&owners))
        };
        let (_, after) =
            write.replace(task_id.as_str(), plan, &mut claim, plan.name())?;
        let after = Plan::from(after.as_str());
        let mut rows = given
            .iter()
            .map(|(words, _)| one_named(&after, words))
            .collect::<Result<Vec<Row>, Refusal>>()?;
        rows.extend(joined.iter().flat_map(|row| after.named(&[row.id()])));
        let mut goes: BTreeMap<ChangeName, Vec<String>> = BTreeMap::new();
        for row in &rows {
            for url in task.goes_with(row.id()) {
                goes.entry(url).or_default().push(row.id().to_owned());
            }
        }
        let begins = match (fresh, board) {
            (Some((fresh, worked)), Some(_)) if joins.is_none() => {
                let first = Subtask {
                    task: task_id.clone(),
                    row: rows[0].id().to_owned(),
                };
                fresh.begins((member, &worked.rows), &first)
            }
            _ => Begins::First,
        };
        // The first row stands for the piece.
        let running = roster.running.get(&member.session);
        let running = running.filter(|_| begins == Begins::Anew);
        let mut left = running.map(|running| running.conversation.clone());
        let mut now = task;
        for row in &rows {
            let taken = Taken {
                role: CompanyRoles::position_of(&member.role).to_owned(),
                member: id.clone(),
                name: name.clone(),
                row: row.id().to_owned(),
                repos: row
                    .repos_in(&now.repos)
                    .iter()
                    .map(Repo::to_string)
                    .collect(),
                word: None,
                leaves: left.take(),
                said: TakeSaid {
                    alone: said.alone.take(),
                    because: said.because.take(),
                    whole: said.whole.clone().filter(|_| InWork::big(row)),
                    mend: said.mend.take(),
                    // What one take gives is one piece, and the request that takes its row by a link is work under way.
                    joins: match row.id() == rows[0].id() && board.is_some() {
                        true => joins.clone(),
                        false => Some(rows[0].id().to_owned()),
                    },
                },
            };
            now = self.append(write, task_id.as_str(), taken.into(), None)?;
            for said in
                answered.extract_if(.., |said: &mut PointAnswered| said.row == row.id())
            {
                now = self.append(write, task_id.as_str(), said.into(), None)?;
            }
        }
        for (url, ids) in goes {
            let linked = PrLinked {
                url: url.clone().into(),
                author: String::new(),
            };
            self.append(write, task_id.as_str(), linked.into(), None)?;
            // One line names them all, since each takes the place of the one before.
            if let [row, beside @ ..] = ids.as_slice() {
                let named = PrRow {
                    url: url.into(),
                    row: row.clone(),
                    beside: beside.to_vec(),
                };
                now = self.append(write, task_id.as_str(), named.into(), None)?;
            }
        }
        let row = rows.remove(0);
        Ok(Took {
            task: now,
            row,
            joined: rows,
            gone,
            anew: begins == Begins::Anew,
        })
    }

    /// The open row of `task_id` that `named` gives, where this session's member has it already, with the other open rows of its
    /// piece that the member has. One that begins in another conversation still does, and is given alone. One whose conversation is stored, while the member runs
    /// another that does not know it, goes on in its own, which this writes down.
    pub fn has_taken(
        &mut self,
        task_id: &TaskId,
        named: &str,
    ) -> Result<Option<Took>, CompanyError> {
        let Some((mut took, leaves)) = self.its_take(task_id, named)? else {
            return Ok(None);
        };
        if let Some(leaves) = leaves {
            let back = WentBack {
                row: took.row.id().to_owned(),
                leaves,
            };
            took.task = self.store.write(|write| {
                self.append(write, task_id.as_str(), back.clone().into(), None)
            })?;
            took.anew = true;
        }
        Ok(Some(took))
    }

    /// The same where the member's chat runs the conversation of the row; none where it goes on in another one. Nothing is
    /// written down.
    pub fn at_home(
        &self,
        task_id: &TaskId,
        named: &str,
    ) -> Result<Option<Took>, CompanyError> {
        Ok(match self.its_take(task_id, named)? {
            Some((took, None)) if !took.anew => Some(took),
            _ => None,
        })
    }

    /// The open row of `task_id` that `named` gives, where this session's member has it, and the conversation that its chat
    /// leaves for the row's own, where it runs another one.
    fn its_take(
        &self,
        task_id: &TaskId,
        named: &str,
    ) -> Result<Option<(Took, Option<String>)>, CompanyError> {
        let words: Vec<&str> = named.split_whitespace().collect();
        let store = self.store;
        let task = store.load(task_id.as_str())?;
        let plan = store.plan(task_id.as_str())?;
        let [row] = &plan.named(&words)[..] else {
            return Ok(None);
        };
        if row.ended() || self.its_builder(&task, row).is_err() {
            return Ok(None);
        }
        let roster = self.staff()?;
        let session = &self.session.id;
        let of = Subtask {
            task: task_id.clone(),
            row: row.id().to_owned(),
        };
        let anew = FreshStart::leaves_for(&roster, (&task, &plan), session, row.id());
        let leaves = match roster.by_session(session).filter(|_| !anew) {
            Some(member) => self.elsewhere((member, &roster), [of.clone()])?.remove(&of),
            None => None,
        };
        let mut joined = Vec::new();
        if !anew && leaves.is_none() {
            let piece = task.piece_of(row.id()).into_iter();
            let others = piece.filter(|one| *one != row.id());
            joined.extend(others.filter_map(|one| plan.open_row(one)));
            joined.retain(|row| self.its_builder(&task, row).is_ok());
        }
        let took = Took {
            task,
            row: row.clone(),
            joined,
            gone: Vec::new(),
            anew,
        };
        Ok(Some((took, leaves)))
    }

    /// Opens the task `new`, which this session manages. Only the manager of an open task opens one; an empty store takes
    /// its first from any session. One message of a chat gives one task. Refuses a title that holds a credential, and a
    /// pin that `checkout` does not find on origin's main in the `main` checkout, since only main's commits passed review.
    pub fn new_task(
        &mut self,
        new: &NewTask<'_>,
        checkout: &impl GitReads,
        main: &Path,
    ) -> Result<Task, CompanyError> {
        new.pin.merged(checkout, main)?;
        let store = self.store;
        store.write(|write| self.open_task(write, new))
    }

    /// [`Company::new_task`] inside `write`, its pin read already ([`Pin::merged`]).
    pub(crate) fn open_task(
        &mut self,
        write: &mut Write<'_>,
        new: &NewTask<'_>,
    ) -> Result<Task, CompanyError> {
        let NewTask {
            title,
            repos,
            pin: Pin(commit),
            chatted,
            goal,
            differs,
            into,
            again,
        } = *new;
        self.clean(title)?;
        self.clean(&goal.whole)?;
        if let Some(differs) = differs {
            self.clean(differs)?;
        }
        let names = named_repos(repos)?;
        let staff = self.staff()?;
        let listing = write.tasks()?;
        let empty = listing.tasks.is_empty() && listing.broken.is_empty();
        let manages = listing
            .tasks
            .iter()
            .any(|task| task.open() && self.role(task, &staff) == Some(MANAGER));
        // The first task may stand without a manager: the first session that opens another one manages both, unless the
        // staff has a manager already.
        let managers = |task: &Task| task.members.values().any(|role| role == MANAGER);
        let standing = staff
            .members()
            .iter()
            .any(|member| member.role == MANAGER && member.session != self.session.id);
        let unmanaged = listing.broken.is_empty()
            && !listing.tasks.iter().any(|task| managers(task))
            && !standing
            && self.session.id != WATCHER;
        if !empty && !manages && !unmanaged {
            return Err(Refusal::new(format!(
                "only the {} opens a task: this session manages no open task.",
                called(MANAGER)
            ))
            .into());
        }
        let given = |task: &Task| {
            let mut messages = task.chatted.iter().map(|of| &of.message);
            chatted.is_some_and(|of| messages.any(|message| *message == of.message))
        };
        if let Some(task) = listing.tasks.iter().find(|task| given(task)) {
            return Err(Refusal::new(format!(
                "{} is open for that message already.",
                task.id
            ))
            .into());
        }
        if let Some(into) = into {
            return self.extend_task(write, into, chatted);
        }
        let differs = differs.map(str::trim).filter(|differs| !differs.is_empty());
        if differs.is_none() {
            let near = self.near_tasks(write, goal)?;
            if !near.is_empty() {
                return Err(Refusal::new(format!(
                    "its goal is near open work:\n{near}Extend that task in place of a new one, `--into <task>` with \
                     the chat's message, or say what differs: {again}"
                ))
                .into());
            }
        }
        if unmanaged {
            for task in listing.tasks.iter().filter(|task| task.open()) {
                let manager = Assigned {
                    role: MANAGER.to_owned(),
                    member: self.session.id.clone(),
                    name: MANAGER.to_owned(),
                    repo: None,
                    reviews: String::new(),
                };
                self.append(write, &task.id, manager.into(), None)?;
            }
        }
        let build = self.build;
        let created = Created {
            title: title.to_owned(),
            repos: names.iter().map(Repo::to_string).collect(),
            differs: differs.map(str::to_owned),
        };
        let task = write.create(created, &goal.whole, self.writer(), build)?;
        // Nobody manages it who could write its plan, and a member joins a task by a row.
        if self.session.id == WATCHER {
            let label = format!("{FIRST_ROW}: {}", goal.sentence).cell();
            let owner = format!("free ({DEVELOPER})");
            let row = |held: &str| -> Result<String, CompanyError> {
                let cells = [("owner", owner.as_str()), ("state", "open")];
                // Nobody could name its feature either.
                let more = [("points", "1"), (spec::COLUMNS[1], spec::SERVES_NONE)];
                Ok(Plan::from(held).with_new_row(&label, &cells, &more))
            };
            let plan = HandFile::Plan;
            write.replace(&task.id, plan.file(), row, plan.name())?;
        }
        // In the write that opens it: a task without it would never be told of in its thread.
        if let Some(chatted) = chatted {
            self.append(write, &task.id, chatted.clone().into(), None)?;
        }
        let pinned = Pinned {
            commit: commit.clone(),
        };
        self.append(write, &task.id, pinned.into(), None)
    }

    /// The open task `into`, given the chat's message that would have opened a new one: its thread hears of it.
    fn extend_task(
        &mut self,
        write: &mut Write<'_>,
        into: &str,
        chatted: Option<&Chatted>,
    ) -> Result<Task, CompanyError> {
        let Some(chatted) = chatted else {
            return Err(Refusal::new(
                "--into carries the chat's message to an open task: name the message with --slack.",
            )
            .into());
        };
        let task = write.load(into)?;
        if !task.open() {
            return Err(Refusal::new(format!(
                "{into} is closed: extend an open task, or open a new one."
            ))
            .into());
        }
        match &chatted.row {
            Some(row) => {
                if write.plan(into)?.open_row(row).is_none() {
                    return Err(Refusal::new(format!(
                        "{into} has no open row `{row}`: name the one that does the message's work."
                    ))
                    .into());
                }
                Company::no_other_message_has(&task, chatted, row)?;
            }
            // The thread of a second message without a row would hear nothing, and nobody knew what its cancel ends.
            None if !task.chatted.is_empty() => {
                return Err(Refusal::new(format!(
                    "{into} came from another message of the chat, or took one: name the row that does the work of this \
                     one with --row, or open a new task for it, saying what differs."
                ))
                .into());
            }
            None => {}
        }
        self.append(write, &task.id, chatted.clone().into(), None)
    }

    /// Refuses `row` for `chatted`, a message that `task` takes, where it, or a row that a design split off it, does the work of
    /// another one: a cancel of one would end both.
    fn no_other_message_has(
        task: &Task,
        chatted: &Chatted,
        row: &str,
    ) -> Result<(), Refusal> {
        let mut others = task
            .chatted
            .iter()
            .filter(|other| other.message != chatted.message);
        let rows = task.with_parts(row);
        let is_theirs = |other: &Chatted| {
            let theirs = other.row.as_deref();
            let theirs = theirs.map_or_else(Vec::new, |theirs| task.with_parts(theirs));
            theirs.iter().any(|theirs| rows.contains(theirs))
        };
        match others.any(is_theirs) {
            false => Ok(()),
            true => Err(Refusal::new(format!(
                "row `{row}` of {} does the work of another message of the chat: each has a row of its own.",
                task.id
            ))),
        }
    }

    /// Has the thread of a chat's message that the task of `of` took hear of that row alone, for the task's manager:
    /// `message`, or where that is none the only one the task took, or the only one without a row. The row may have ended
    /// since the message came: the thread then hears so.
    pub fn name_thread_row(
        &mut self,
        of: &Subtask,
        message: Option<&ChatMessage>,
    ) -> Result<Task, CompanyError> {
        let Subtask { task: id, row } = of;
        let store = self.store;
        store.write(|write| {
            let task = write.load(id.as_str())?;
            self.member(&task, &[MANAGER])?;
            if !task.open() {
                return Err(Refusal::new(format!(
                    "{id} is closed: its thread heard so and hears no more."
                ))
                .into());
            }
            let taken = &task.chatted;
            let bare: Vec<&Chatted> = taken.iter().filter(|of| of.row.is_none()).collect();
            let chatted = match (message, &taken[..], &bare[..]) {
                (_, [], _) => Err("took no message of a chat: no thread hears of it."),
                (Some(message), all, _) => all
                    .iter()
                    .find(|of| of.message == *message)
                    .ok_or("did not take that message of the chat."),
                (None, [only], _) => Ok(only),
                (None, _, [only]) => Ok(*only),
                (None, _, _) => Err(
                    "took several messages of a chat: say with --slack which one's thread is to hear of the row.",
                ),
            };
            let chatted =
                chatted.map_err(|why| Refusal::new(format!("{id} {why}")))?;
            Company::no_other_message_has(&task, chatted, row)?;
            let is_open = write.plan(id.as_str())?.open_row(row).is_some();
            if !is_open && task.ended_since(&chatted.message).of(row).is_none() {
                return Err(Refusal::new(format!(
                    "{id} has no row `{row}` that is open or ended after the message came: its thread would hear nothing."
                ))
                .into());
            }
            let chatted = Chatted {
                row: Some(row.clone()),
                ..chatted.clone()
            };
            self.append(write, id.as_str(), chatted.into(), None)
        })
    }

    /// Gives the session `assignment.member` a role on a task, as its manager: one role per session per task, a role
    /// of the company's positions or one on a company brief, never the manager's, and a code owner bound to one of the
    /// task's repos. A peer developer is bound by `reviews` to the author, by name, whose PRs it reviews. A paused task
    /// takes only a reviewer, while a PR of it is open.
    pub fn assign(&mut self, assignment: &Assignment<'_>) -> Result<Task, CompanyError> {
        let Assignment {
            task_id,
            role,
            member,
            name,
            repo,
            reviews,
        } = *assignment;
        let names = self.build.role_names()?;
        let role = names.key(role).unwrap_or(role);
        let store = self.store;
        store.write(|write| {
            let task = write.load(task_id.as_str())?;
            self.member(&task, &[MANAGER])?;
            if let Some(refusal) = task.pause_refusal() {
                // A developer without `reviews` comes to write, whatever groups hold its role.
                let reader = reviews.is_some() || role != DEVELOPER && self.config.routing.reviews(role);
                if !reader || task.prs_to_review().next().is_none() {
                    let reason = refusal.reason();
                    return Err(Refusal::new(format!(
                        "{reason} Only a {} joins it, while a pull request of it is open.",
                        called(REVIEWER)
                    ))
                    .into());
                }
            }
            let bound = match reviews {
                Some(reviews) => self.author(&task, role, reviews)?,
                None => String::new(),
            };
            if !Session::is_id(member) {
                return Err(Refusal::new(format!("{member:?} is no session id: {}", Session::ID_FORMS)).into());
            }
            if !Session::is_name(name) {
                return Err(Refusal::new(format!("session name {name:?}: {}", Session::NAME_FORM)).into());
            }
            let repo = repo
                .map(|repo| repo.parse::<Repo>())
                .transpose()
                .map_err(Refusal::from)?;
            if role == CODE_OWNER && repo.is_none() {
                return Err(
                    Refusal::new(format!("a {:#} owns one repo: --repo <owner/name>", called(CODE_OWNER))).into(),
                );
            }
            if let Some(repo) = repo.as_ref().filter(|repo| !task.repos.contains(repo)) {
                return Err(Refusal::new(format!(
                    "{repo} is not a repo of {task_id} ({}).",
                    task.repos.join(", ")
                ))
                .into());
            }
            self.assignable(role)?;
            if let Some(held) = task.members.get(member) {
                return Err(Refusal::new(format!(
                    "{member} is already {held} in {task_id}; one role per session per task."
                ))
                .into());
            }
            let assigned = Assigned {
                role: role.to_owned(),
                member: member.to_owned(),
                name: name.to_owned(),
                repo: repo.map(String::from),
                reviews: bound,
            };
            self.append(write, task_id.as_str(), assigned.into(), None)
        })
    }
}

impl<S: AsRef<ReadStore>> Company<'_, S> {
    /// The session of `task`'s member named `reviews` that links PRs, whom a peer developer assigned as `role` reviews.
    fn author(
        &self,
        task: &Task,
        role: &str,
        reviews: &str,
    ) -> Result<String, CompanyError> {
        let linkers = self
            .config
            .approvals
            .gate(GateName::Ready)
            .map(|gate| gate.owners.clone())
            .unwrap_or_default();
        let linking: BTreeMap<&String, &String> = task
            .names
            .iter()
            .filter(|(member, _)| {
                task.members
                    .get(*member)
                    .is_some_and(|held| linkers.contains(held))
            })
            .collect();
        let author = linking.iter().find(|(_, name)| name.as_str() == reviews);
        match author {
            Some((member, _)) if role == DEVELOPER => Ok((*member).clone()),
            _ => {
                let mut names: Vec<&str> =
                    linking.values().map(|name| name.as_str()).collect();
                names.sort_unstable();
                Err(Refusal::new(format!(
                    "--reviews binds a peer {developer} to a member of {} that links PRs, by name; {reviews:?} is none of \
                     {names:?}",
                    task.id,
                    developer = called(DEVELOPER)
                ))
                .into())
            }
        }
    }

    /// Refused unless a member may be assigned `role`: one of the company's positions or a role on a company brief,
    /// never the manager.
    fn assignable(&self, role: &str) -> Result<(), CompanyError> {
        let positioned = self.config.approvals.roles.iter().any(|held| held == role);
        if role != MANAGER && (positioned || self.build.briefed(role)?) {
            return Ok(());
        }
        let mut positions: Vec<&str> = self
            .config
            .approvals
            .roles
            .iter()
            .map(String::as_str)
            .filter(|position| *position != MANAGER)
            .collect();
        positions.sort_unstable();
        positions.dedup();
        let mut briefs = Vec::new();
        for staff in self.build.staff_roles()? {
            if self.build.briefed(&staff)? {
                briefs.push(staff);
            }
        }
        let tail = match briefs.is_empty() {
            true => String::new(),
            false => format!(", or a role on a company brief ({})", briefs.join(", ")),
        };
        Err(Refusal::new(format!(
            "no assignable role {role:?}; roles: {positions:?}{tail}"
        ))
        .into())
    }
}

impl Company<'_> {
    /// Adds repos to a running task, after those named at intake: its PRs may link there and its members' gh and git
    /// writes reach them. A name that is not `owner/name`, one the task holds, or a closed task is refused.
    pub fn add_repos(
        &mut self,
        task_id: &str,
        repos: &[String],
    ) -> Result<Task, CompanyError> {
        let names = named_repos(repos)?;
        let store = self.store;
        store.write(|write| {
            let task = write.load(task_id)?;
            self.member(&task, &[MANAGER])?;
            if !task.open() {
                return Err(Refusal::new(format!(
                    "{task_id} is closed; a new task names its repos at intake."
                ))
                .into());
            }
            let held: Vec<&str> = names
                .iter()
                .filter(|name| task.repos.contains(name))
                .map(Repo::as_str)
                .collect();
            if !held.is_empty() {
                return Err(Refusal::new(format!(
                    "{} is already a repo of {task_id} ({}).",
                    held.join(", "),
                    task.repos.join(", ")
                ))
                .into());
            }
            self.append(
                write,
                task_id,
                ReposAdded {
                    repos: names.iter().map(Repo::to_string).collect(),
                }
                .into(),
                None,
            )
        })
    }

    /// Sets who merges the pull requests of an open task, and writes nothing where it stands so already. Any member may
    /// have the owner asked, since that only makes the company ask more. The company merges them again on the manager's
    /// word alone, by a decision that holds for the whole of this task and that the owner took since they are asked.
    pub fn set_merges(
        &mut self,
        task_id: &TaskId,
        to: Merges,
    ) -> Result<Task, CompanyError> {
        let store = self.store;
        store.write(|write| {
            let task = write.load(task_id.as_str())?;
            let (roles, on): (&[&str], _) = match to {
                Merges::AskOwner => (&[], false),
                Merges::Company(_) => (&[MANAGER], true),
            };
            self.member(&task, roles)?;
            if !task.open() {
                return Err(Refusal::new(format!("{task_id} is closed; it merges nothing more")).into());
            }
            if let Merges::Company(id) = to {
                let ledger = Ledger::of(write)?;
                let now = store.now();
                let today = now.utc_day();
                let decision = ledger.whole_task(id, task_id, &Moment::at(&*write, today))?;
                // The ledger keeps the minute it was said in, not the second.
                let from = |since: At| Timestamp::from(since).saturating_sub(SignedDuration::from_mins(1));
                if let Some(since) = task.asks_owner_since()
                    && !decision.said.between(from(since).unwrap_or(since.into()), now)
                {
                    let why = format!("{id} is from before {since}, when {task_id} was set to ask {OWNER}");
                    return Err(Refusal::new(why).into());
                }
            }
            if task.merges_without_owner() == on {
                return Ok(task);
            }
            let set = MergesWithoutOwner {
                on,
                decision: match to {
                    Merges::AskOwner => None,
                    Merges::Company(id) => Some(id),
                },
                word: None,
            };
            self.append(write, task_id.as_str(), set.into(), None)
        })
    }

    /// Sets whether a task may be told of in a chat with people outside this tool, closed ones too. Its manager and its
    /// team lead release it; a security auditor keeps it back as well, on the task or not, since a pull request's title
    /// can name an open hole, and then the manager alone releases it. Anybody else is refused.
    pub fn tell(
        &mut self,
        task_id: &str,
        telling: Telling,
    ) -> Result<Task, CompanyError> {
        let store = self.store;
        store.write(|write| {
            let task = write.load(task_id)?;
            let staff = self.staff()?;
            let standing = staff.by_session(&self.session.id);
            let roles = [
                self.role(&task, &staff),
                standing.map(|member| member.role.as_str()),
            ];
            let has = |role: &str| roles.contains(&Some(role));
            let manages = has(MANAGER);
            let leads = roles[0] == Some(TEAM_LEAD);
            let body = match (telling, &task.kept_by) {
                (Telling::Released, Some(auditor)) if leads && !manages => {
                    return Err(Refusal::new(format!(
                        "{auditor}, a {:#}, keeps {task_id} back: its {} releases it.",
                        called(SECURITY_AUDITOR),
                        called(MANAGER)
                    ))
                    .into());
                }
                (Telling::Released, _) if manages || leads => Released {}.into(),
                (Telling::Released, _) => {
                    return Err(Refusal::new(format!(
                        "its {} or its {:#} releases {task_id}.",
                        called(MANAGER),
                        called(TEAM_LEAD)
                    ))
                    .into());
                }
                (Telling::KeptBack, _) if manages || leads => KeptBack::default().into(),
                (Telling::KeptBack, _) if has(SECURITY_AUDITOR) => {
                    let name = standing
                        .map(|member| &member.name)
                        .or(task.names.get(&self.session.id));
                    KeptBack {
                        auditor: Some(name.unwrap_or(&self.session.id).clone()),
                    }
                    .into()
                }
                (Telling::KeptBack, _) => {
                    return Err(Refusal::new(format!(
                        "its {}, its {:#} or a {:#} keeps back {task_id}.",
                        called(MANAGER),
                        called(TEAM_LEAD),
                        called(SECURITY_AUDITOR)
                    ))
                    .into());
                }
            };
            self.append(write, task_id, body, None)
        })
    }

    /// Gives an open task the title `title`, for its manager or team lead.
    pub fn retitle(&mut self, task_id: &str, title: &str) -> Result<Task, CompanyError> {
        let title = title.trim();
        self.clean(title)?;
        if title.is_empty() || !title.is_one_line() {
            return Err(Refusal::new("a title is one line of words").into());
        }
        let store = self.store;
        store.write(|write| {
            let task = write.load(task_id)?;
            self.member(&task, &[MANAGER, TEAM_LEAD])?;
            if !task.open() {
                return Err(Refusal::new(format!(
                    "{task_id} is closed; its title stays as it was."
                ))
                .into());
            }
            if task.title == title {
                return Ok(task);
            }
            let title = title.to_owned();
            self.append(write, task_id, Titled { title }.into(), None)
        })
    }

    /// Records whether an open task is still needed: `because` says why, and none that whoever leads it can't say. Its
    /// team lead or its manager alone answers.
    pub fn needed(
        &mut self,
        task_id: &str,
        because: Option<String>,
    ) -> Result<Task, CompanyError> {
        if let Some(because) = &because {
            self.clean(because)?;
            if because.trim().is_empty() {
                return Err(Refusal::new("say why it is needed, or --unsure").into());
            }
        }
        let store = self.store;
        store.write(|write| {
            let task = write.load(task_id)?;
            if !task.open() {
                return Err(Refusal::new(format!("{task_id} is closed")).into());
            }
            let role = self.role(&task, &*self.staff()?).map(str::to_owned);
            if !matches!(role.as_deref(), Some(MANAGER | TEAM_LEAD)) {
                let (manager, lead) = (called(MANAGER), called(TEAM_LEAD));
                return Err(Refusal::new(format!(
                    "its {lead:#} or its {manager} says whether {task_id} is needed."
                ))
                .into());
            }
            self.append(
                write,
                task_id,
                Needed {
                    because: because.clone(),
                }
                .into(),
                None,
            )
        })
    }

    /// Takes repos off a running task: its members' gh and git writes stop reaching them. A closed task, a name the
    /// task does not hold, the task's last repo, and a repo where the task links an open PR, whose members' gh would
    /// break, are refused.
    pub fn remove_repos(
        &mut self,
        task_id: &str,
        repos: &[String],
    ) -> Result<Task, CompanyError> {
        let names = named_repos(repos)?;
        let store = self.store;
        store.write(|write| {
            let task = write.load(task_id)?;
            self.member(&task, &[MANAGER])?;
            if !task.open() {
                return Err(Refusal::new(format!("{task_id} is closed; its repos stay as they were.")).into());
            }
            let missing: Vec<&str> = names
                .iter()
                .filter(|name| !task.repos.contains(name))
                .map(Repo::as_str)
                .collect();
            if !missing.is_empty() {
                return Err(Refusal::new(format!(
                    "{} is not a repo of {task_id} ({}).",
                    missing.join(", "),
                    task.repos.join(", ")
                ))
                .into());
            }
            if task.repos.iter().all(|repo| names.contains(repo)) {
                return Err(Refusal::new(format!(
                    "{task_id} keeps at least one repo; a task done with all of them is closed instead."
                ))
                .into());
            }
            let linked: Vec<String> = task
                .unsettled_prs()
                .filter(|pr| names.contains(&pr.repo))
                .map(PullRequestRef::to_string)
                .collect();
            if !linked.is_empty() {
                return Err(Refusal::new(format!(
                    "{task_id} links the open {}; its repo comes off once that settles.",
                    linked.join(", ")
                ))
                .into());
            }
            self.append(write, task_id, ReposRemoved { repos: names.iter().map(Repo::to_string).collect() }.into(), None)
        })
    }

    /// Ends one member's role on a running task, named by its session or its name: the gate stops serving it the
    /// task's repos, and its role's messages stop ringing it; its verdicts, threads and PRs stay its
    /// own. The free cells of the open rows it took come back in the same write. Returns what it did.
    pub fn unassign(
        &mut self,
        task_id: &TaskId,
        named: &str,
    ) -> Result<String, CompanyError> {
        let store = self.store;
        store.write(|write| {
            let task = write.load(task_id.as_str())?;
            self.member(&task, &[MANAGER])?;
            if !task.open() {
                return Err(Refusal::new(format!("{task_id} is closed; its members stay as they were.")).into());
            }
            let known = |session: &str| task.names.get(session).map_or(session, String::as_str).to_owned();
            let found: Vec<(&String, &String)> = task
                .members
                .iter()
                .filter(|(session, _)| **session == named || task.names.get(*session).is_some_and(|n| n == named))
                .collect();
            let [(session, role)] = found.as_slice() else {
                let mut names: Vec<String> = task
                    .members
                    .iter()
                    .map(|(session, role)| format!("{} ({})", known(session), called(role)))
                    .collect();
                names.sort();
                return Err(Refusal::new(format!(
                    "'{named}' names {} members of {task_id}, not one: {}",
                    found.len(),
                    names.join(", ")
                ))
                .into());
            };
            let (session, role, shown) = ((*session).clone(), (*role).clone(), known(session));
            let name = task.names.get(&session).map_or("", String::as_str);
            if role == MANAGER {
                return Err(Refusal::new(format!(
                    "{shown} manages {task_id}: a handover moves the {} (co handover).",
                    called(MANAGER)
                ))
                .into());
            }
            let last = LastPlanned::of(store, task_id.as_str())?;
            let restore = |text: &str| {
                let plan = Plan::from(text);
                let owners: HashMap<String, String> = plan
                    .open_rows()
                    .into_iter()
                    .filter_map(|row| Some((row.line.clone(), row.took(name)?.to_owned())))
                    .collect();
                if owners.is_empty() {
                    return Ok(text.to_owned());
                }
                last.refusal(text).map_or_else(|| Ok(plan.with_owners(&owners)), Err)
            };
            let file = HandFile::Plan;
            let (_, after) = write.replace(
                task_id.as_str(),
                file.file(),
                |text| restore(text).map_err(CompanyError::from),
                file.name(),
            )?;
            let owned: Vec<String> = Plan::from(after.as_str())
                .open_rows()
                .into_iter()
                .filter(|row| row.owned_by(name))
                .map(|row| row.id().to_owned())
                .collect();
            if !owned.is_empty() {
                return Err(Refusal::new(format!(
                    "{name} owns the open rows {} of {task_id}'s plan.md; give them to another member or close them \
                     first.",
                    owned.join(", ")
                ))
                .into());
            }
            let opened: Vec<String> = task
                .unsettled_links()
                .filter(|(_, by)| *by == session)
                .map(|(pr, _)| pr.to_string())
                .collect();
            if !opened.is_empty() {
                return Err(Refusal::new(format!(
                    "{shown} opened the unsettled {}; it leaves once that settles.",
                    opened.join(", ")
                ))
                .into());
            }
            self.append(
                write,
                task_id.as_str(),
                Unassigned {
                    member: session.clone(),
                }
                .into(),
                None,
            )?;
            Ok(format!(
                "{task_id}: {shown} ({session}) is no longer its {}",
                called(&role)
            ))
        })
    }
}

/// `repos` lowercase, as the company keeps them (GitHub matches names without case); a name that is not `owner/name`,
/// or one named twice, is refused.
fn named_repos(repos: &[String]) -> Result<Vec<Repo>, Refusal> {
    let mut names: Vec<Repo> = Vec::with_capacity(repos.len());
    for repo in repos {
        let name: Repo = repo.parse().map_err(Refusal::from)?;
        if names.contains(&name) {
            return Err(Refusal::new(format!("{name} is named twice")));
        }
        names.push(name);
    }
    Ok(names)
}
