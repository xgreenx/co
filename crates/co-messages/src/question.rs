//! A question of a task on the wire: a member asks it, the next role up its chain answers it or passes it on, and its
//! task stays open until it ends.

use std::{
    fmt,
    str::FromStr,
};

use co_core::{
    At,
    DecisionId,
    DifferenceId,
    Instead,
    MemberName,
    PointId,
    PullRequestRef,
    QuestionId,
    REVIEWER,
    Refuses,
    TaskId,
    WordId,
    daemon::Route,
    details::{
        Choice,
        Draft,
        Hold,
        Say,
    },
};
use co_ledger::decisions::{
    DifferenceStates,
    RowName,
    RowNameError,
};
use co_store::{
    called::{
        called,
        names,
    },
    raised::TaskQuestions,
};
use serde::{
    Deserialize,
    Serialize,
};

use crate::messages::record::MessageId;

/// What a question is asked for: a task, or one row of its plan.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct About {
    /// The task.
    pub task: TaskId,
    /// Its row; none for the whole task.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub row: Option<RowName>,
}

/// A text that names no task and no row of one.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{0:?} is no task, such as `T-0001`, and no task's row, such as `T-0001/Menu`")]
pub struct AboutError(String);

impl Refuses for AboutError {}

impl FromStr for About {
    type Err = AboutError;

    fn from_str(text: &str) -> Result<About, AboutError> {
        let refused = || AboutError(text.to_owned());
        let (task, row) = match text.split_once('/') {
            Some((task, row)) => (task, Some(row.parse().map_err(|_| refused())?)),
            None => (text, None),
        };
        Ok(About {
            task: task.parse().map_err(|_| refused())?,
            row,
        })
    }
}

impl fmt::Display for About {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.row {
            Some(row) => write!(f, "{}/{row}", self.task),
            None => self.task.fmt(f),
        }
    }
}

/// Who gets an answer. A role and a row are looked up when it is given, so a handover loses nobody.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Whom {
    /// The member of this name.
    Member(MemberName),
    /// Who owns this row of the question's task.
    Row(RowName),
    /// Who has this role in the question's task, or on the staff where nobody has it there.
    Role(String),
}

impl Whom {
    /// Whom `hold` names in `task`; none for another task's row and for an item of the owner's list.
    pub fn held(hold: &Hold, task: &TaskId) -> Option<Result<Whom, RowNameError>> {
        match hold {
            Hold::Member(name) => Some(Ok(Whom::Member(name.clone()))),
            Hold::Row { task: of, row } if of == task => Some(row.parse().map(Whom::Row)),
            Hold::Row { .. } | Hold::Wait(_) => None,
        }
    }
}

/// A text that names nobody to give an answer to.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error(
    "{0:?} names nobody: a member such as `ada`, `role:{reviewer}`, or `row:Menu` for who owns that row",
    reviewer = called(REVIEWER)
)]
pub struct WhomError(String);

impl FromStr for Whom {
    type Err = WhomError;

    fn from_str(text: &str) -> Result<Whom, WhomError> {
        let refused = || WhomError(text.to_owned());
        match text.split_once(':') {
            Some(("role", role)) if !role.is_empty() => {
                let key = names().ok().and_then(|names| names.key(role));
                Ok(Whom::Role(key.unwrap_or(role).to_owned()))
            }
            Some(("row", row)) => row.parse().map(Whom::Row).map_err(|_| refused()),
            Some(_) => Err(refused()),
            None => text.parse().map(Whom::Member).map_err(|_| refused()),
        }
    }
}

impl fmt::Display for Whom {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Whom::Member(name) => name.fmt(f),
            Whom::Row(row) => write!(f, "row:{row}"),
            Whom::Role(role) => write!(f, "role:{}", called(role)),
        }
    }
}

/// `question.ask`: a member asks a question of a task.
pub struct AskRoute;

impl Route for AskRoute {
    const NAME: &'static str = "question.ask";
    type Ask = Asking;
    type Answer = Placed;
}

/// A question to ask.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Asking {
    /// What it is asked for.
    pub about: About,
    /// The question, in one line.
    pub what: String,
    /// The situation.
    pub why: String,
    /// The answers it offers.
    pub choices: Vec<Choice>,
    /// The answer the asker recommends.
    pub recommend: Option<Say>,
    /// Why.
    pub because: Option<String>,
    /// The topic whose owner answers it; none asks whom the asker's role escalates to.
    pub topic: Option<String>,
    /// The decision that keeps it for the owner.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kept_by: Option<DecisionId>,
    /// Who else is blocked until the answer.
    pub needs: Vec<Whom>,
    /// Who else hears the answer.
    pub told: Vec<Whom>,
    /// What the owner needs beside the question; for one that goes to the owner alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<Box<Draft>>,
    /// The open items of the owner's list that the asker read and that ask something else.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unlike: Vec<u32>,
    /// Whether the task's other moves wait for the answer. A daemon older than this field refuses a question with it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub blocks: bool,
}

/// `question.change`: whether a point of a decision may be built otherwise than the owner said, which the owner alone
/// answers. The same question asked again while it is open answers where it is.
pub struct ChangeRoute;

impl Route for ChangeRoute {
    const NAME: &'static str = "question.change";
    type Ask = Change;
    type Answer = Placed;
}

/// A point that somebody would build otherwise than the owner said.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Change {
    /// The row that builds it.
    pub about: About,
    /// The point.
    pub point: PointId,
    /// What is proposed in place of the owner's words, in one line.
    pub proposed: String,
    /// Why, in one line.
    pub why: String,
    /// The request that builds it; none before any code.
    pub request: Option<PullRequestRef>,
    /// Who hears his answer beside the asker and the task's lead.
    pub told: Vec<Whom>,
}

impl Change {
    /// The one by which `row` of `task` would build `instead` of the owner's words on `point`, before any code.
    pub fn before_code(
        task: &str,
        row: &str,
        point: PointId,
        instead: &Instead,
    ) -> Result<Change, AboutError> {
        Ok(Change {
            about: format!("{task}/{row}").parse()?,
            point,
            proposed: instead.proposed.clone(),
            why: instead.why.clone(),
            request: None,
            told: Vec::new(),
        })
    }
}

/// `question.differ`: whether something may be done otherwise than an order of the owner's says, which the owner alone
/// answers. Asked again it gives the question that is out.
pub struct DifferRoute;

impl Route for DifferRoute {
    const NAME: &'static str = "question.differ";
    type Ask = Differ;
    type Answer = QuestionId;
}

/// A difference to put to the owner: the ledger holds what it says.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Differ {
    /// The difference.
    pub difference: DifferenceId,
    /// The task that the question stands under, and the row that waits for it.
    pub about: About,
}

/// `question.states`: how differences from the owner's orders stand, whoever asks and whatever task they are of: bare, with
/// none of their words.
pub struct StatesRoute;

impl Route for StatesRoute {
    const NAME: &'static str = "question.states";
    type Ask = Vec<DifferenceId>;
    type Answer = DifferenceStates;
    const WRITES: bool = false;
}

/// Where a question is now.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Placed {
    /// The question.
    pub id: QuestionId,
    /// The role that answers it.
    pub to: String,
    /// The members its ask reached.
    pub members: Vec<MemberName>,
    /// The item of the owner's list that asks it; none while a member has it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item: Option<u32>,
}

/// `question.answer`: who has a question ends it or passes it on, and its asker takes it back.
pub struct AnswerRoute;

impl Route for AnswerRoute {
    const NAME: &'static str = "question.answer";
    type Ask = Answering;
    type Answer = Answered;
}

/// What becomes of a question.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Answering {
    /// The question.
    pub id: QuestionId,
    /// What the caller does with it.
    pub act: Reply,
}

/// What a member does with a question.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reply {
    /// Answers it.
    Answer {
        /// The answer: one of the choices, or free words.
        words: String,
        /// Whom the asker named and the answer does not go to.
        strike: Vec<Whom>,
    },
    /// Passes it to the next role up the chain; from a manager to the owner.
    Up {
        /// What the caller advises.
        advice: String,
        /// What the owner needs beside the question itself; empty but from a manager.
        #[serde(default)]
        details: Box<Draft>,
        /// The answer the manager recommends, where it is not the asker's.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        recommend: Option<Say>,
        /// The open items of the owner's list that the caller read and that ask something else.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        unlike: Vec<u32>,
    },
    /// Ends it with an item of the owner's list that asks the same: its asker and who needs it hear that item's answer.
    Same {
        /// The item.
        item: u32,
    },
    /// Ends it with a decision the owner took elsewhere since it was asked; a manager's alone.
    Decision {
        /// The decision.
        decision: DecisionId,
    },
    /// Ends it with what the owner wrote to its item, which was none of its answers and decides it all the same; for
    /// its asker, whom the words went to, and a manager.
    Word {
        /// The word.
        word: WordId,
    },
    /// Takes it back; its asker's alone.
    TakeBack,
}

/// What became of a question.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Answered {
    /// It ended.
    Ended {
        /// The members that heard so.
        heard: Vec<MemberName>,
        /// Whom its asker named and nobody is now.
        nobody: Vec<Whom>,
    },
    /// The next role has it.
    Passed(Placed),
}

/// `question.raised`: the questions of tasks, the ended ones too, in the order asked.
pub struct RaisedRoute;

impl Route for RaisedRoute {
    const NAME: &'static str = "question.raised";
    type Ask = Vec<TaskId>;
    type Answer = TaskQuestions;
    const WRITES: bool = false;
}

/// `question.mine`: the open questions its caller asked, in the order asked.
pub struct MineRoute;

impl Route for MineRoute {
    const NAME: &'static str = "question.mine";
    type Ask = ();
    type Answer = Vec<Mine>;
    const WRITES: bool = false;
}

/// An open question of its asker.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mine {
    /// The question.
    pub id: QuestionId,
    /// Its line.
    pub what: String,
}

/// Who tells a member's next moves of the open questions.
pub trait Waits: Send + Sync {
    /// The open questions in `member`'s next moves, the ones that wait too long first: each it answers, and of its own
    /// those that wait too long.
    fn waiting(&self, member: &str) -> Vec<Waiting>;
}

/// An open question in its member's next moves.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Waiting {
    /// The question.
    pub id: QuestionId,
    /// What it is asked for.
    pub about: About,
    /// Its line.
    pub what: String,
    /// The role that has it.
    pub to: String,
    /// Since when.
    pub since: At,
    /// The ask that carries it.
    pub ask: MessageId,
    /// Whether the member answers it; else the member asked it.
    pub mine: bool,
    /// Whether it waits too long.
    pub late: bool,
}

impl fmt::Display for Waiting {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Waiting {
            id,
            about,
            what,
            to,
            since,
            mine,
            ..
        } = self;
        match mine {
            true => write!(
                f,
                "question: {id} of {about}, with you since {since}: {what} (co answer {id} <answer>, or --up \"<advice>\")"
            ),
            false => write!(
                f,
                "question: {id} of {about}, yours, with the {} since {since}: {what}",
                called(to)
            ),
        }
    }
}
