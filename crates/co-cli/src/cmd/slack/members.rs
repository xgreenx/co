//! What a member does in the chat: `co slack say`, `co slack done`, `co slack drop` and `co slack forget`.

use std::{
    collections::BTreeSet,
    fmt,
    process::ExitCode,
    str::FromStr,
    sync::Arc,
};

use clap::Args;
use co_core::{
    ChatTaskId,
    IdError,
    PullRequestRef,
    Refusal,
    RowIdError,
    TaskId,
    daemon::{
        Handler,
        Route,
        ask,
    },
};
use co_messages::{
    answer::{
        Answer,
        Asking,
        Identify,
        Served,
    },
    members::Staff as _,
    messages::room::Part,
    word::Company as _,
};
use co_reader::Leaving;
use co_slack::{
    NewsKind,
    QuestionNewsKind,
    SlackLink,
    TaskNews,
    TaskNewsKind,
};
use co_store::{
    Row,
    order::{
        Subtask,
        SubtaskError,
    },
};
use serde::{
    Deserialize,
    Serialize,
};

use super::{
    answer::{
        Bounds,
        TeamAnswer,
    },
    context::Reads,
    handed::{
        Forgotten,
        Opened,
        TeamEnd,
    },
    released::ReleasedTasks,
    tasks::ChatTasks,
};
use crate::{
    Context,
    cmd::msg::{
        ANSWER,
        BodyFile,
        Print as _,
    },
};

/// The role whose members read for the manager and act on nothing.
const ASSISTANT: &str = "assistant";

/// A task from the chat, by the store's id, by the row that does its work or by its number in the chat.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ChatTaskName {
    /// An open one, `T-0007`.
    Task(TaskId),
    /// The message whose work this row of an open one does, `T-0007/Door`.
    Row(Subtask),
    /// One that may wait to be opened, `S-0007`.
    Given(ChatTaskId),
}

/// A text that names no task.
#[derive(Debug, thiserror::Error)]
pub enum ChatTaskNameError {
    /// It is no task's id.
    #[error(transparent)]
    Task(#[from] IdError),
    /// It is no row.
    #[error(transparent)]
    Row(#[from] SubtaskError),
    /// It is no number of the chat's.
    #[error(transparent)]
    Given(#[from] RowIdError),
}

impl FromStr for ChatTaskName {
    type Err = ChatTaskNameError;

    fn from_str(text: &str) -> Result<ChatTaskName, ChatTaskNameError> {
        Ok(match text.starts_with("S-") {
            true => ChatTaskName::Given(text.parse()?),
            false if text.contains('/') => ChatTaskName::Row(text.parse()?),
            false => ChatTaskName::Task(text.parse()?),
        })
    }
}

impl fmt::Display for ChatTaskName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ChatTaskName::Task(id) => write!(f, "{id}"),
            ChatTaskName::Row(of) => write!(f, "{of}"),
            ChatTaskName::Given(id) => write!(f, "{id}"),
        }
    }
}

/// `co slack say`.
#[derive(Debug, Args)]
pub struct Say {
    /// The task, `T-…`, `T-…/<row>` or `S-…`, or the question, `S-…`.
    task: ChatTaskName,
    /// The words; - reads standard input. Lists by `- ` and `1. ` and bold by `**` show in Slack as such.
    #[arg(long)]
    body_file: BodyFile,
    /// Of an answer to a question: a pull request that proves it, by its link; one for each.
    #[arg(long = "proof", value_name = "LINK")]
    proofs: Vec<PullRequestRef>,
    /// Post the answer that a call without this showed, by the letters it printed.
    #[arg(long, value_name = "LETTERS")]
    post: Option<String>,
}

/// `co slack done`.
#[derive(Debug, Args)]
pub struct Finishes {
    /// The task, `S-…`.
    task: ChatTaskId,
}

/// `co slack drop`.
#[derive(Debug, Args)]
pub struct Drops {
    /// The task or the question, `S-…`.
    task: ChatTaskId,
}

/// `co slack thread`.
#[derive(Debug, Args)]
pub struct Threads {
    /// The task or the question, `S-…`.
    task: ChatTaskId,
}

/// `co slack forget`.
#[derive(Debug, Args)]
pub struct Forgets {
    /// The message's link, as Slack copies it.
    message: SlackLink,
}

impl Say {
    /// Runs it.
    pub fn run(self, ctx: &mut Context<'_>) -> Result<ExitCode, Refusal> {
        let words = self.body_file.read()?;
        let said = Said {
            task: self.task,
            words,
            proofs: self.proofs,
            post: self.post,
        };
        let task = &said.task;
        let told = match ask::<SayRoute>(ctx.company.daemon()?, &said, ANSWER)? {
            Saying::Said => format!("the thread of {task} hears it\n"),
            Saying::Shown { readers, post } => format!(
                "nothing is posted yet. This answer to {task} is read by {readers}.\nIf all of it may be told there, give the \
                 same words again: `co slack say {task} --body-file - --post {post}`{}\n",
                match said.proofs.is_empty() {
                    true => "",
                    false => ", with the same `--proof`",
                }
            ),
        };
        ctx.out.print(told)?;
        Ok(ExitCode::SUCCESS)
    }
}

impl Finishes {
    /// Runs it.
    pub fn run(self, ctx: &mut Context<'_>) -> Result<ExitCode, Refusal> {
        ask::<DoneRoute>(ctx.company.daemon()?, &self.task, ANSWER)?;
        ctx.out
            .print(format!("{} is done; its thread hears it\n", self.task))?;
        Ok(ExitCode::SUCCESS)
    }
}

impl Drops {
    /// Runs it.
    pub fn run(self, ctx: &mut Context<'_>) -> Result<ExitCode, Refusal> {
        ask::<DropRoute>(ctx.company.daemon()?, &self.task, ANSWER)?;
        ctx.out
            .print(format!("dropped {}; its thread hears it\n", self.task))?;
        Ok(ExitCode::SUCCESS)
    }
}

impl Threads {
    /// Runs it.
    pub fn run(self, ctx: &mut Context<'_>) -> Result<ExitCode, Refusal> {
        let thread = ask::<ThreadRoute>(ctx.company.daemon()?, &self.task, ANSWER)?;
        ctx.out.print(thread)?;
        Ok(ExitCode::SUCCESS)
    }
}

impl Forgets {
    /// Runs it.
    pub fn run(self, ctx: &mut Context<'_>) -> Result<ExitCode, Refusal> {
        let quoted = ask::<ForgetRoute>(ctx.company.daemon()?, &self.message, ANSWER)?;
        ctx.out
            .print("its words and its files are let go; the application takes its answer out of the chat and deletes its record\n\
                    a copy that a later message passed on is let go too where Slack named its source, and what was said of it stays; \
                    any other copy, such as one kept by an earlier version, goes only when that message is forgotten\n")?;
        if !quoted.is_empty() {
            ctx.out
                .print("what a session has read of it already stays there\n")?;
        }
        for id in quoted {
            ctx.out.print(format!(
                "the message from {id} to the team may still quote it, or what was said after it\n"
            ))?;
        }
        Ok(ExitCode::SUCCESS)
    }
}

/// `slack.say`: words for the thread of a task or a question.
pub struct SayRoute;

/// What a member says, and in which task's thread.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Said {
    /// The task or the question.
    pub task: ChatTaskName,
    /// The words.
    pub words: String,
    /// The pull requests that prove an answer.
    pub proofs: Vec<PullRequestRef>,
    /// The letters of an answer whose readers the member has seen.
    pub post: Option<String>,
}

/// What became of a member's words.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Saying {
    /// The thread hears them.
    Said,
    /// They are an answer to a question, and nothing is posted before the member has seen who reads it.
    Shown {
        /// Who reads it.
        readers: String,
        /// The letters that post it.
        post: String,
    },
}

impl Route for SayRoute {
    const NAME: &'static str = "slack.say";
    type Ask = Said;
    type Answer = Saying;
}

/// `slack.done`: the team did a task that nobody opened.
pub struct DoneRoute;

impl Route for DoneRoute {
    const NAME: &'static str = "slack.done";
    type Ask = ChatTaskId;
    type Answer = ();
}

/// `slack.drop`: the team does not take a task on, or gives no answer to a question.
pub struct DropRoute;

impl Route for DropRoute {
    const NAME: &'static str = "slack.drop";
    type Ask = ChatTaskId;
    type Answer = ();
}

/// `slack.thread`: what was said before a task or a question.
pub struct ThreadRoute;

impl Route for ThreadRoute {
    const NAME: &'static str = "slack.thread";
    type Ask = ChatTaskId;
    type Answer = String;
    const WRITES: bool = false;
}

/// `slack.forget`: a message and its answer are to go.
pub struct ForgetRoute;

impl Route for ForgetRoute {
    const NAME: &'static str = "slack.forget";
    type Ask = SlackLink;
    /// The numbers under which the team's own messages may still quote it, or what was said after it.
    type Answer = Vec<ChatTaskId>;
}

/// What the daemon does in the chat for its members.
#[derive(Clone)]
pub struct Members {
    /// The tasks from the chat.
    pub tasks: Arc<ChatTasks>,
}

impl Members {
    /// Everything it answers; `identify` names the member.
    pub fn handlers(self, identify: &Arc<dyn Identify>) -> Vec<Arc<dyn Handler>> {
        vec![
            Arc::new(Served::<SayRoute, _>::of(
                self.clone(),
                Arc::clone(identify),
            )),
            Arc::new(Served::<DoneRoute, _>::of(
                self.clone(),
                Arc::clone(identify),
            )),
            Arc::new(Served::<DropRoute, _>::of(
                self.clone(),
                Arc::clone(identify),
            )),
            Arc::new(Served::<ThreadRoute, _>::of(
                self.clone(),
                Arc::clone(identify),
            )),
            Arc::new(Served::<ForgetRoute, _>::of(self, Arc::clone(identify))),
        ]
    }

    fn manages(&self, asking: &Asking) -> Result<bool, Refusal> {
        let reach = self.tasks.now.staff.reach()?;
        Ok(reach.directory.is_manager(asking.member.as_str()))
    }

    /// Refuses anybody but the manager.
    fn only_manager(&self, asking: &Asking, what: &str) -> Result<(), Refusal> {
        match self.manages(asking)? {
            true => Ok(()),
            false => Err(Refusal::new(format!("only the manager {what}."))),
        }
    }

    /// Ends the task `id`, which nobody opened, as `end` says: its ask leaves the list, and its thread hears it.
    fn end_task(&self, id: ChatTaskId, end: TeamEnd) -> Result<(), Refusal> {
        let now = self.tasks.clock.now().into();
        let opened = ChatTasks::opened(&self.tasks.now.staff)?;
        self.tasks.file.change(|handed| {
            let message = &handed.waiting(id)?.message;
            if let Some(there) = opened
                .iter()
                .find(|there| there.chatted.message == *message)
            {
                let there = &there.id;
                let how = match end {
                    TeamEnd::Done => "its thread reads that it is done once that is",
                    TeamEnd::Dropped => {
                        "close that with a note that begins with `stopped:`"
                    }
                };
                return Err(Refusal::new(format!("{id} is {there}: {how}.")));
            }
            handed.end_task(id, end, now)
        })??;
        self.tasks.tend();
        self.announced();
        Ok(())
    }

    /// Lets the application hear what was announced.
    fn announced(&self) {
        self.tasks.now.room.moved(Part::Chat);
    }

    /// The number of the question that `task` names; none where it names a task.
    fn question(&self, task: &ChatTaskName) -> Result<Option<ChatTaskId>, Refusal> {
        let ChatTaskName::Given(id) = task else {
            return Ok(None);
        };
        let handed = self.tasks.file.read()?;
        let is_asked = handed.asked().iter().any(|question| question.id == *id);
        Ok(is_asked.then_some(*id))
    }

    /// Answers the question `id` with `answer` where `post` names it, else says who would read it.
    fn answers(
        &self,
        asking: &Asking,
        id: ChatTaskId,
        answer: TeamAnswer,
        post: Option<&str>,
    ) -> Result<Saying, Refusal> {
        self.only_manager(asking, "answers a question from the chat")?;
        let settings = self.tasks.settings.now()?.value;
        let handed = self.tasks.file.read()?;
        let question = handed.question(id)?;
        let Some(grant) = question.by.grant(&settings) else {
            return Err(Refusal::new(format!(
                "whoever asked {id} may ask nothing there any more: `co slack drop {id}`."
            )));
        };
        let opened = ChatTasks::opened(&self.tasks.now.staff)?;
        if let Some(there) = opened
            .iter()
            .find(|there| there.kept_back && there.chatted.thread == question.thread)
        {
            return Err(Refusal::new(format!(
                "{id} stands in the thread of {0}, which is kept back from the chat: `co task release {0}` comes first.",
                there.id
            )));
        }
        let released = ReleasedTasks::ids(&self.tasks.now.staff)?;
        let reach = self.tasks.now.staff.reach()?;
        Bounds {
            level: grant.level,
            settings: &settings,
            approvals: &self.tasks.tables.now().config.approvals,
            directory: &reach.directory,
            released: &released,
        }
        .allow(&answer)
        .map_err(|why| Refusal::new(format!("this answer does not leave: {why}.")))?;
        let seen = question.letters(&answer);
        match post {
            None => {
                return Ok(Saying::Shown {
                    readers: question.readers(&settings),
                    post: seen,
                });
            }
            Some(post) if post != seen => {
                return Err(Refusal::new(format!(
                    "--post {post} names another answer than this one: without it you see who reads these words."
                )));
            }
            Some(_) => {}
        }
        let TeamAnswer { words, requests } = answer;
        let kind = QuestionNewsKind::Answered { words, requests };
        let now = self.tasks.clock.now().into();
        self.tasks
            .file
            .change(|handed| handed.answer(id, kind, now))??;
        self.tasks.tend();
        self.announced();
        Ok(Saying::Said)
    }

    /// `kind` for the thread of `task`, which `asking` leads or whose company they manage.
    fn news(
        &self,
        asking: &Asking,
        task: &ChatTaskName,
        kind: TaskNewsKind,
    ) -> Result<TaskNews, Refusal> {
        let handed = self.tasks.file.read()?;
        let opened = ChatTasks::opened(&self.tasks.now.staff)?;
        let there = match task {
            ChatTaskName::Task(id) => {
                let mut taken = opened.into_iter().filter(|there| there.id == *id);
                let there = taken
                    .next()
                    .ok_or_else(|| Refusal::new(format!("{id} came from no chat.")))?;
                if taken.next().is_some() {
                    return Err(Refusal::new(format!(
                        "{id} took several messages of the chat, each with a thread of its own: name the message by its \
                             row, {id}/<row>, or by its number, S-…, in place of {id}."
                    )));
                }
                Some(there)
            }
            ChatTaskName::Row(of) => {
                let does = |there: &Opened| {
                    let row = there.chatted.row.as_deref();
                    there.id == of.task
                        && row.is_some_and(|row| Row::id_of(row) == Row::id_of(&of.row))
                };
                opened.into_iter().find(does)
            }
            ChatTaskName::Given(id) => {
                let message = handed
                    .given()
                    .iter()
                    .find(|given| given.id == *id)
                    .map(|given| &given.message);
                opened
                    .into_iter()
                    .find(|there| Some(&there.chatted.message) == message)
            }
        };
        let leads = match &there {
            Some(there) => {
                self.tasks.now.lead(&there.id)?.as_deref() == Some(asking.member.as_str())
            }
            None => false,
        };
        if !leads && !self.manages(asking)? {
            return Err(Refusal::new(format!(
                "only the team lead of {task} and the manager say something in its thread."
            )));
        }
        match (there, task) {
            (Some(there), _) if there.kept_back => Err(Refusal::new(format!(
                "{0} is kept back from the chat: `co task release {0}` comes first.",
                there.id
            ))),
            (Some(there), _) => Ok(TaskNews {
                thread: there.chatted.thread,
                from: there.chatted.from,
                kind,
            }),
            (None, ChatTaskName::Given(id)) => Ok(handed.task(*id)?.news(kind)),
            (None, ChatTaskName::Task(id)) => {
                Err(Refusal::new(format!("{id} came from no chat.")))
            }
            (None, ChatTaskName::Row(of)) => Err(Refusal::new(format!(
                "nobody named {of} for a message of the chat."
            ))),
        }
    }
}

impl Answer<SayRoute> for Members {
    /// Has the words said in the task's thread, or the question answered. The application reads them again before they
    /// leave.
    fn answer(&self, asking: &Asking, said: Said) -> Result<Saying, Refusal> {
        let Said {
            task,
            words,
            proofs,
            post,
        } = said;
        if let Some(id) = self.question(&task)? {
            let answer = TeamAnswer {
                words,
                requests: proofs,
            };
            return self.answers(asking, id, answer, post.as_deref());
        }
        if !proofs.is_empty() || post.is_some() {
            return Err(Refusal::new(format!(
                "{task} is a task: --proof and --post are for the answer to a question."
            )));
        }
        Leaving::of(
            &words,
            Vec::new(),
            [],
            &self.tasks.settings.now()?.value.sites,
            &self.tasks.tables.now().config.approvals,
        )
        .map_err(|why| Refusal::new(format!("these words do not leave: {why}.")))?;
        let news = self.news(asking, &task, TaskNewsKind::Says { words })?;
        let now = self.tasks.clock.now().into();
        self.tasks
            .file
            .change(|handed| handed.announce(NewsKind::Task(news), now))?;
        self.announced();
        Ok(Saying::Said)
    }
}

impl Answer<DoneRoute> for Members {
    fn answer(&self, asking: &Asking, id: ChatTaskId) -> Result<(), Refusal> {
        self.only_manager(asking, "ends what came from the chat")?;
        self.end_task(id, TeamEnd::Done)
    }
}

impl Answer<DropRoute> for Members {
    fn answer(&self, asking: &Asking, id: ChatTaskId) -> Result<(), Refusal> {
        self.only_manager(asking, "drops what came from the chat")?;
        if self.question(&ChatTaskName::Given(id))?.is_some() {
            let now = self.tasks.clock.now().into();
            self.tasks
                .file
                .change(|handed| handed.answer(id, QuestionNewsKind::Declined, now))??;
            self.tasks.tend();
            self.announced();
            return Ok(());
        }
        self.end_task(id, TeamEnd::Dropped)
    }
}

impl Answer<ThreadRoute> for Members {
    /// An assistant acts for nobody, so it alone reads what the settings keep from the manager.
    fn answer(&self, asking: &Asking, id: ChatTaskId) -> Result<String, Refusal> {
        let reach = self.tasks.now.staff.reach()?;
        let member = asking.member.as_str();
        let mut roles = reach.directory.held_by(member);
        let reads = match roles.any(|role| role == ASSISTANT)
            && !reach.directory.is_manager(member)
        {
            true => Reads::All,
            false => Reads::Allowed,
        };
        self.tasks.thread(id, reads)
    }
}

impl Answer<ForgetRoute> for Members {
    /// A link does not say whose workspace its address is, so each one of ours is told: a conversation's id stands in
    /// one alone.
    fn answer(
        &self,
        asking: &Asking,
        link: SlackLink,
    ) -> Result<Vec<ChatTaskId>, Refusal> {
        self.only_manager(asking, "has a message forgotten")?;
        // Words that did not reach the team yet go there first.
        self.tasks.deliver()?;
        let settings = self.tasks.settings.now()?.value;
        let messages: Vec<_> = settings
            .workspaces()
            .map(|workspace| link.in_workspace(workspace))
            .collect::<Result<_, _>>()
            .map_err(Refusal::of)?;
        let now = self.tasks.clock.now().into();
        let Forgotten { passed_on, files } = self
            .tasks
            .file
            .change(|handed| handed.forget(messages, now))?;
        self.announced();
        // Under the file's lock again: whoever posts one of them anew meanwhile stores it after this.
        self.tasks
            .file
            .change(|_| self.tasks.words.let_go(&files))?
            .map_err(Refusal::of)?;
        let room = &self.tasks.now.room;
        let quoted: BTreeSet<ChatTaskId> = passed_on
            .into_iter()
            .filter(|(id, since)| {
                let id = id.to_string();
                room.read(|mailroom| {
                    !mailroom.traffic().sent_since(&id, *since).is_empty()
                })
            })
            .map(|(id, _)| id)
            .collect();
        Ok(quoted.into_iter().collect())
    }
}
