//! What a member does in the chat: `co slack say`, `co slack drop` and `co slack forget`.

use std::{
    fmt,
    process::ExitCode,
    str::FromStr,
    sync::Arc,
};

use clap::Args;
use co_core::{
    ChatTaskId,
    IdError,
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
    SlackLink,
    TaskNews,
    TaskNewsKind,
};
use serde::{
    Deserialize,
    Serialize,
};

use super::tasks::ChatTasks;
use crate::{
    Context,
    cmd::msg::{
        ANSWER,
        BodyFile,
        Print as _,
    },
};

/// A task from the chat, by the store's id or by its number in the chat.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ChatTaskName {
    /// An open one, `T-0007`.
    Task(TaskId),
    /// One that may wait to be opened, `S-0007`.
    Given(ChatTaskId),
}

/// A text that names no task.
#[derive(Debug, thiserror::Error)]
pub enum ChatTaskNameError {
    /// It is no task's id.
    #[error(transparent)]
    Task(#[from] IdError),
    /// It is no number of the chat's.
    #[error(transparent)]
    Given(#[from] RowIdError),
}

impl FromStr for ChatTaskName {
    type Err = ChatTaskNameError;

    fn from_str(text: &str) -> Result<ChatTaskName, ChatTaskNameError> {
        Ok(match text.starts_with("S-") {
            true => ChatTaskName::Given(text.parse()?),
            false => ChatTaskName::Task(text.parse()?),
        })
    }
}

impl fmt::Display for ChatTaskName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ChatTaskName::Task(id) => write!(f, "{id}"),
            ChatTaskName::Given(id) => write!(f, "{id}"),
        }
    }
}

/// `co slack say`.
#[derive(Debug, Args)]
pub struct Say {
    /// The task, `T-…` or `S-…`.
    task: ChatTaskName,
    /// The words; - reads standard input.
    #[arg(long)]
    body_file: BodyFile,
}

/// `co slack drop`.
#[derive(Debug, Args)]
pub struct Drops {
    /// The task, `S-…`.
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
        };
        ask::<SayRoute>(ctx.company.daemon()?, &said, ANSWER)?;
        ctx.out
            .print(format!("the thread of {} hears it\n", said.task))?;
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

impl Forgets {
    /// Runs it.
    pub fn run(self, ctx: &mut Context<'_>) -> Result<ExitCode, Refusal> {
        let quoted = ask::<ForgetRoute>(ctx.company.daemon()?, &self.message, ANSWER)?;
        ctx.out
            .print("its words are let go; the application takes its answer out of the chat and deletes its record\n")?;
        for id in quoted {
            ctx.out.print(format!(
                "the message from {id}, which brought it to the team, still quotes it\n"
            ))?;
        }
        Ok(ExitCode::SUCCESS)
    }
}

/// `slack.say`: words for a task's thread.
pub struct SayRoute;

/// What a member says, and in which task's thread.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Said {
    /// The task.
    pub task: ChatTaskName,
    /// The words.
    pub words: String,
}

impl Route for SayRoute {
    const NAME: &'static str = "slack.say";
    type Ask = Said;
    type Answer = ();
}

/// `slack.drop`: the team does not take a task on.
pub struct DropRoute;

impl Route for DropRoute {
    const NAME: &'static str = "slack.drop";
    type Ask = ChatTaskId;
    type Answer = ();
}

/// `slack.forget`: a message and its answer are to go.
pub struct ForgetRoute;

impl Route for ForgetRoute {
    const NAME: &'static str = "slack.forget";
    type Ask = SlackLink;
    /// The numbers under which the team's own messages still quote it.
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
            Arc::new(Served::<DropRoute, _>::of(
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

    /// Lets the application hear what was announced.
    fn announced(&self) {
        self.tasks.now.room.moved(Part::Chat);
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
        let there =
            match task {
                ChatTaskName::Task(id) => {
                    let there = opened.into_iter().find(|there| there.id == *id);
                    Some(there.ok_or_else(|| {
                        Refusal::new(format!("{id} came from no chat."))
                    })?)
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
            (None, ChatTaskName::Given(id)) => Ok(handed.waiting(*id)?.news(kind)),
            (None, ChatTaskName::Task(id)) => {
                Err(Refusal::new(format!("{id} came from no chat.")))
            }
        }
    }
}

impl Answer<SayRoute> for Members {
    /// Has the words said in the task's thread. The application reads them again before they leave.
    fn answer(&self, asking: &Asking, Said { task, words }: Said) -> Result<(), Refusal> {
        Leaving::of(
            &words,
            Vec::new(),
            [],
            &self.tasks.tables.now().config.approvals,
        )
        .map_err(|why| Refusal::new(format!("these words do not leave: {why}.")))?;
        let news = self.news(asking, &task, TaskNewsKind::Says { words })?;
        let now = self.tasks.clock.now().into();
        self.tasks
            .file
            .change(|handed| handed.announce(NewsKind::Task(news), now))?;
        self.announced();
        Ok(())
    }
}

impl Answer<DropRoute> for Members {
    fn answer(&self, asking: &Asking, id: ChatTaskId) -> Result<(), Refusal> {
        self.only_manager(asking, "drops a task from the chat")?;
        let opened = ChatTasks::opened(&self.tasks.now.staff)?;
        let now = self.tasks.clock.now().into();
        self.tasks.file.change(|handed| {
            let message = &handed.waiting(id)?.message;
            if let Some(there) = opened
                .iter()
                .find(|there| there.chatted.message == *message)
            {
                return Err(Refusal::new(format!(
                    "{id} is {}: close that with a note that begins with `stopped:`.",
                    there.id
                )));
            }
            handed.drop_task(id, now)
        })??;
        self.announced();
        Ok(())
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
        let mut quoted = self
            .tasks
            .file
            .change(|handed| handed.forget(messages, now))?;
        self.announced();
        let room = &self.tasks.now.room;
        quoted.retain(|id| room.read(|mailroom| mailroom.sent_chat(*id)));
        Ok(quoted)
    }
}
