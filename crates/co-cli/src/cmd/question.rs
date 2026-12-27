//! `co ask` and `co answer`: a question of a task, asked of the store's daemon, which carries it to who answers it.

use std::{
    fmt,
    process::ExitCode,
    str::FromStr,
};

use clap::Args;
use co_core::{
    DecisionId,
    MemberName,
    QuestionId,
    Refusal,
    TaskId,
    WordId,
    daemon::{
        Daemon,
        ask,
    },
    details::{
        Choice,
        Draft,
        Say,
    },
};
use co_ledger::{
    Older,
    Projects,
};
use co_messages::{
    awaited::{
        Item,
        Join,
        JoinRoute,
        Others,
    },
    question::{
        About,
        AnswerRoute,
        Answered,
        Answering,
        AskRoute,
        Asking,
        Placed,
        Reply,
        Whom,
    },
    queue::{
        QueueCheck,
        Stop,
    },
};

use co_store::task::Tasks as _;

use super::{
    awaited::DetailsArgs,
    msg::{
        ANSWER,
        Print as _,
    },
};
use crate::{
    Checked,
    Command,
    Company,
    Context,
};

/// Ask a question of a subtask, a row of its task's plan. It goes to whom your role escalates to and stays in the task
/// until it is answered; the task doesn't close before. A security hole is no question: send it as a message, to the
/// one who mends it.
#[derive(Debug, Args)]
pub struct AskArgs {
    /// The subtask it is asked for, `T-0001/Menu`; the task alone, `T-0001`, only while it has no open subtask.
    pub about: About,
    /// The question, in one line.
    pub what: String,
    /// The situation, so that it is answered without asking back.
    #[arg(long)]
    pub why: String,
    /// An answer and what it settles, such as `yes: The menu goes live.`; once for each answer, two or more. Without
    /// one the answer is free words. `yes (replaces P-0001): …` ends that decision once the owner presses it.
    #[arg(long = "choice")]
    pub choices: Vec<Choice>,
    /// The answer you recommend.
    #[arg(long, requires = "because")]
    pub recommend: Option<Say>,
    /// Why you recommend it.
    #[arg(long, requires = "recommend")]
    pub because: Option<String>,
    /// The topic whose owner answers it, instead of the role's chain.
    #[arg(long)]
    pub topic: Option<String>,
    /// The decision that keeps it for the owner, as `co decision show` tells.
    #[arg(long, value_name = "P-…", conflicts_with = "topic")]
    pub kept_by: Option<DecisionId>,
    /// Who else is blocked until the answer, and reads it at once: a member, `role:<role>` or `row:<row>`; once for
    /// each. You always do.
    #[arg(long)]
    pub needs: Vec<Whom>,
    /// Who else hears the answer at the next turn; once for each. The task's lead always does.
    #[arg(long = "tell")]
    pub told: Vec<Whom>,
    /// Where the task stands, for the owner. A question goes on the owner's list at once, with this, `--by` and
    /// `--undo`, when a manager asks it, its topic is the owner's, a decision keeps it for the owner, or one of its
    /// answers ends a decision.
    #[arg(long)]
    pub step: Option<String>,
    /// Until when the owner's answer helps, or `no hurry`.
    #[arg(long)]
    pub by: Option<String>,
    /// How the owner's answer is taken back, or that it can't be.
    #[arg(long)]
    pub undo: Option<String>,
    /// What you say of the open items that may ask the same.
    #[command(flatten)]
    pub alike: AlikeArgs,
}

/// What an asker says of the items on the owner's list that may ask the same.
#[derive(Debug, Default, Args)]
pub struct AlikeArgs {
    /// The item of the owner's list that asks the same: nothing is added, and its answer goes to you too.
    #[arg(long, value_name = "N", conflicts_with = "unlike")]
    pub same_as: Option<u32>,
    /// An item of the owner's list that you read and that asks something else; once for each.
    #[arg(long, value_name = "N")]
    pub unlike: Vec<u32>,
}

/// Ask a question that holds its task: until the answer the task has no other move. For the rest it is `co ask`.
#[derive(Debug, Args)]
pub struct BlockArgs {
    /// The question.
    #[command(flatten)]
    pub ask: AskArgs,
    /// Taken by no blocker.
    #[arg(long = "option", hide = true)]
    pub options: Vec<NoOption>,
}

/// What `--option` of `co block` gives: nothing.
#[derive(Clone, Debug)]
pub enum NoOption {}

/// The refusal of `--option`.
#[derive(Clone, Debug, thiserror::Error)]
#[error(
    "a blocker is a question: give each answer as `--choice \"yes: <what it settles>\"`, and the situation as `--why`"
)]
pub struct NoOptionError;

impl FromStr for NoOption {
    type Err = NoOptionError;

    fn from_str(_: &str) -> Result<NoOption, NoOptionError> {
        Err(NoOptionError)
    }
}

/// Answer a question that is with you, pass it on, or take back your own.
#[derive(Debug, Args)]
pub struct AnswerArgs {
    /// The question, `Q-0001`.
    pub id: QuestionId,
    /// The answer: one of its choices, or your own words.
    #[arg(required_unless_present_any = ["up", "take_back", "decision", "word", "same_as"], conflicts_with_all = ["up", "take_back", "decision", "word", "same_as"])]
    pub answer: Option<String>,
    /// Somebody its asker named who doesn't get the answer; once for each.
    #[arg(long, conflicts_with_all = ["up", "take_back", "decision", "word"])]
    pub strike: Vec<Whom>,
    /// Pass it to the next in line, with what you advise. A manager's goes on the owner's list, with `--step`, `--by`
    /// and `--undo`; the rest comes from the question where you leave it out.
    #[arg(long, value_name = "ADVICE", conflicts_with = "take_back")]
    pub up: Option<String>,
    /// The answer you recommend to the owner, where it is not the asker's.
    #[arg(long, requires = "up")]
    pub recommend: Option<Say>,
    /// What the owner needs beside the question; a manager's alone.
    #[command(flatten)]
    pub details: DetailsArgs,
    /// End it with a decision the owner took elsewhere since it was asked; a manager's alone.
    #[arg(long, value_name = "P-…", conflicts_with_all = ["up", "take_back"])]
    pub decision: Option<DecisionId>,
    /// End it with what the owner wrote to it on the page, where the words decide it though they are none of its
    /// answers; for its asker or a manager.
    #[arg(long, value_name = "W-…", conflicts_with_all = ["up", "take_back", "decision"])]
    pub word: Option<WordId>,
    /// Take back your own question, or as a manager one that is with the owner; it is answered by nobody then.
    #[arg(long)]
    pub take_back: bool,
    /// What you say of the open items that may ask the same. `--same-as` ends the question: its asker and who needs it
    /// hear that item's answer, and what `--up` says is left out.
    #[command(flatten)]
    pub alike: AlikeArgs,
}

impl Command for AskArgs {
    fn queue(&self) -> QueueCheck {
        QueueCheck::Stop(Stop::Block)
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        _checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        let daemon = ctx.company.daemon()?;
        match self.alike.same_as {
            Some(n) => {
                let About { task, .. } = self.about;
                let whom: Vec<Whom> = self.needs.into_iter().chain(self.told).collect();
                let others = (!whom.is_empty()).then_some(Others { task, whom });
                let item = ask::<JoinRoute>(daemon, &Join { n, others }, ANSWER)?;
                ctx.out.print(Joined(&item))?;
            }
            None => {
                let task = self.about.task.clone();
                let placed = self.put(daemon, false)?;
                ctx.out.print(Asked::of(&placed, &task, &ctx.company))?;
            }
        }
        Ok(ExitCode::SUCCESS)
    }
}

impl AskArgs {
    /// Asks it of `daemon`, whose task's other moves wait for the answer where it `blocks`: where it is.
    pub(crate) fn put(
        self,
        daemon: &dyn Daemon,
        blocks: bool,
    ) -> Result<Placed, Refusal> {
        let owner = Draft {
            step: self.step,
            by: self.by,
            undo: self.undo,
            ..Draft::default()
        };
        let asking = Asking {
            about: self.about,
            what: self.what,
            why: self.why,
            choices: self.choices,
            recommend: self.recommend,
            because: self.because,
            topic: self.topic,
            kept_by: self.kept_by,
            needs: self.needs,
            told: self.told,
            owner: (owner != Draft::default()).then(|| Box::new(owner)),
            unlike: self.alike.unlike,
            blocks,
        };
        Ok(ask::<AskRoute>(daemon, &asking, ANSWER)?)
    }
}

impl Command for BlockArgs {
    fn queue(&self) -> QueueCheck {
        self.ask.queue()
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        _checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        if self.ask.alike.same_as.is_some() {
            return Err(Refusal::new(
                "a blocker holds its task with a question of its own: hear that item's answer with `co ask --same-as`",
            ));
        }
        let task = self.ask.about.task.clone();
        let placed = self.ask.put(ctx.company.daemon()?, true)?;
        ctx.out.print(Asked::of(&placed, &task, &ctx.company))?;
        Ok(ExitCode::SUCCESS)
    }
}

impl Command for AnswerArgs {
    fn queue(&self) -> QueueCheck {
        QueueCheck::Resolve
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        _checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        let id = self.id;
        let answered =
            ask::<AnswerRoute>(ctx.company.daemon()?, &self.answering()?, ANSWER)?;
        ctx.out.print(format_args!("{}\n", Became(id, &answered)))?;
        Ok(ExitCode::SUCCESS)
    }
}

impl AnswerArgs {
    /// What it does with the question; refused where it gives the owner's details to anything but `--up`.
    fn answering(self) -> Result<Answering, Refusal> {
        let details = self.details.draft(None);
        if self.up.is_none() && details != Draft::default() {
            return Err(Refusal::new(
                "what the owner needs beside a question goes with `--up \"<your advice>\"`",
            ));
        }
        if let Some(item) = self.alike.same_as {
            return Ok(Answering {
                id: self.id,
                act: Reply::Same { item },
            });
        }
        let act = match (self.up, self.decision, self.word) {
            (Some(advice), ..) => Reply::Up {
                advice,
                details: Box::new(details),
                recommend: self.recommend,
                unlike: self.alike.unlike,
            },
            (None, Some(decision), _) => Reply::Decision { decision },
            (None, None, Some(word)) => Reply::Word { word },
            (None, None, None) if self.take_back => Reply::TakeBack,
            (None, None, None) => Reply::Answer {
                words: self.answer.unwrap_or_default(),
                strike: self.strike,
            },
        };
        Ok(Answering { id: self.id, act })
    }
}

/// Where a question is that was just asked, and beside one on the owner's list where its project's older answers stand.
struct Asked<'p> {
    placed: &'p Placed,
    older: Vec<Older>,
}

impl<'p> Asked<'p> {
    /// The question `placed`, of `task`. It is asked by now, so what does not read here is told as a warning alone.
    fn of(placed: &'p Placed, task: &TaskId, company: &Company<'_>) -> Asked<'p> {
        let older = match placed.item {
            Some(_) => Self::older(task, company).unwrap_or_else(|error| {
                tracing::warn!(%task, %error, "co ask: where older answers stand was not read");
                Vec::new()
            }),
            None => Vec::new(),
        };
        Asked { placed, older }
    }

    /// Where the older answers of `task`'s projects stand.
    fn older(task: &TaskId, company: &Company<'_>) -> Result<Vec<Older>, Refusal> {
        let task = company.reader()?.load(task.as_str())?;
        let repos = task.repos.iter().map(String::as_str);
        Ok(Projects::of(company.build())?.older(repos, company.build())?)
    }
}

impl fmt::Display for Asked<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "{}", At(self.placed))?;
        self.older
            .iter()
            .try_for_each(|older| writeln!(f, "{older}"))
    }
}

/// Where a question is.
struct At<'p>(&'p Placed);

impl fmt::Display for At<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Placed {
            id,
            to,
            members,
            item,
        } = self.0;
        match item {
            Some(n) => write!(f, "{id} is item {n} of the owner's list"),
            None => write!(f, "{id} is with {} ({to})", Names(members)),
        }
    }
}

/// An item of the owner's list whose answer goes to the caller too.
pub(crate) struct Joined<'i>(pub(crate) &'i Item);

impl fmt::Display for Joined<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Item {
            n, what, question, ..
        } = self.0;
        write!(f, "nothing is added: item {n} of the owner's list asks it")?;
        if let Some(id) = question {
            write!(f, " as {id}")?;
        }
        writeln!(f, ", and its answer goes to you too: {what}")
    }
}

/// What became of a question.
struct Became<'a>(QuestionId, &'a Answered);

impl fmt::Display for Became<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Became(id, answered) = self;
        match answered {
            Answered::Passed(placed) => At(placed).fmt(f),
            Answered::Ended { heard, nobody } => {
                write!(f, "{id} has ended; told {}", Names(heard))?;
                nobody
                    .iter()
                    .try_for_each(|whom| write!(f, "\n{whom} is nobody now"))
            }
        }
    }
}

/// Members, by their names.
struct Names<'n>(&'n [MemberName]);

impl fmt::Display for Names<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let names: Vec<&str> = self.0.iter().map(MemberName::as_str).collect();
        match names.is_empty() {
            true => f.write_str("nobody"),
            false => f.write_str(&names.join(", ")),
        }
    }
}
