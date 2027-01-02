//! What was raised in a task and waits, or waited, for a word: the blockers in its own log and the questions the
//! company's messages hold.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt,
};

use co_core::{
    At,
    Blocker,
    Decision,
    PullRequestRef,
    QuestionId,
    Refusal,
    TaskId,
    details::Say,
};
use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    difference::DifferenceStates,
    order::Subtask,
    task::{
        Recorded,
        Task,
    },
};

/// What names a thing raised in a task.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RaisedId {
    /// A blocker, `B1`: a name in its task alone.
    Blocker(String),
    /// A question.
    Question(QuestionId),
}

impl RaisedId {
    /// The question; none for a blocker.
    pub fn question(&self) -> Option<QuestionId> {
        match self {
            RaisedId::Question(id) => Some(*id),
            RaisedId::Blocker(_) => None,
        }
    }

    /// It with what it is: `blocker B1`, `question Q-0001`.
    pub fn named(&self) -> String {
        match self {
            RaisedId::Blocker(id) => format!("blocker {id}"),
            RaisedId::Question(id) => format!("question {id}"),
        }
    }
}

impl fmt::Display for RaisedId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RaisedId::Blocker(id) => f.write_str(id),
            RaisedId::Question(id) => id.fmt(f),
        }
    }
}

/// A blocker or a question of a task.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Raised {
    /// What names it.
    pub id: RaisedId,
    /// Whom it waits on, or waited on last: a role, or the owner.
    pub to: String,
    /// Since when it waits on them.
    pub since: At,
    /// Whether the task's other moves wait for its end.
    pub blocks: bool,
    /// Whether it still waits.
    pub stands: Stands,
}

impl Raised {
    /// Its line while it waits.
    pub fn what(&self) -> Option<&str> {
        match &self.stands {
            Stands::Open { what, .. } => Some(what),
            Stands::Ended(_) => None,
        }
    }
}

/// Whether a thing raised still waits.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stands {
    /// It waits.
    Open {
        /// The session of the member that raised it.
        asker: String,
        /// Its line.
        what: String,
        /// Its other texts, for whoever judges whether it may show.
        beside: Vec<String>,
    },
    /// It ended then.
    Ended(At),
}

/// How an ended question was answered, as a row that waits for one answer judges it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Answer {
    /// The owner chose this one of the answers that the question offered.
    Chosen {
        /// The answer.
        say: Say,
        /// It with what follows it, for a reader.
        words: String,
    },
    /// The words that answered it: a member's, or the owner's own on the page or in a decision.
    Words(String),
    /// Answered, with no words kept to judge it by: the owner's files alone, or a line an earlier co wrote.
    Wordless,
    /// Taken back by its asker.
    TakenBack,
}

impl Answer {
    /// The answer that agrees to what a question of co's own proposes.
    pub const YES: &str = "yes";

    /// The words that answered; none where none were kept.
    pub fn words(&self) -> Option<&str> {
        match self {
            Answer::Chosen { words, .. } | Answer::Words(words) => Some(words),
            Answer::Wordless | Answer::TakenBack => None,
        }
    }

    /// Whether it is `answer` and nothing beside it: the choice itself, or words that are it alone. `Yes, but not today` is no `yes`.
    pub fn is_plainly(&self, answer: &str) -> bool {
        match self {
            Answer::Chosen { say, .. } => say.is_given_by(answer),
            Answer::Words(words) => words
                .trim()
                .trim_end_matches(['.', '!'])
                .eq_ignore_ascii_case(answer),
            Answer::Wordless | Answer::TakenBack => false,
        }
    }

    /// It without what follows the choice, and without free words.
    fn bare(&self) -> Answer {
        match self {
            Answer::Chosen { say, .. } => Answer::Chosen {
                say: say.clone(),
                words: say.as_str().to_owned(),
            },
            Answer::Words(_) => Answer::Wordless,
            Answer::Wordless | Answer::TakenBack => self.clone(),
        }
    }

    /// Whether it is `answer`: the choice itself, `yes` and not `yes, for a week`. Free words and a line that an earlier co
    /// wrote name no choice, so theirs begin with it, in any case: `Yes: the menu goes live` begins with `yes`.
    pub fn says(&self, answer: &str) -> bool {
        if let Answer::Chosen { say, .. } = self {
            return say.is_given_by(answer);
        }
        let words = self.words().unwrap_or_default().trim_start();
        let Some((head, rest)) = words.split_at_checked(answer.len()) else {
            return false;
        };
        head.eq_ignore_ascii_case(answer) && !rest.starts_with(char::is_alphanumeric)
    }
}

/// The questions asked in some tasks, by task.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskQuestions {
    /// The questions, by task.
    asked: BTreeMap<TaskId, Vec<Raised>>,
    /// How each ended question was answered, by its id.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    answers: BTreeMap<QuestionId, Answer>,
    /// The rows that a message waits at.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    asks_wait: BTreeSet<Subtask>,
    /// How each difference stands that was ever put to the owner, whatever task it was asked in, since an order reaches over
    /// tasks; none where nobody told them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    differences: Option<DifferenceStates>,
}

impl FromIterator<(TaskId, Raised)> for TaskQuestions {
    fn from_iter<I: IntoIterator<Item = (TaskId, Raised)>>(
        questions: I,
    ) -> TaskQuestions {
        let mut told = TaskQuestions::default();
        for (task, raised) in questions {
            told.asked.entry(task).or_default().push(raised);
        }
        told
    }
}

impl TaskQuestions {
    /// The questions asked in the task `task_id`, ended or not.
    pub fn asked(&self, task_id: &str) -> impl Iterator<Item = &Raised> {
        let of_task = self
            .asked
            .iter()
            .filter(move |(id, _)| id.as_str() == task_id);
        of_task.flat_map(|(_, asked)| asked)
    }

    /// The questions of every task, ended or not.
    pub fn all(&self) -> impl Iterator<Item = &Raised> {
        self.asked.values().flatten()
    }

    /// These, with how each of `answers` was answered.
    pub fn answered(
        mut self,
        answers: impl IntoIterator<Item = (QuestionId, Answer)>,
    ) -> TaskQuestions {
        self.answers.extend(answers);
        self
    }

    /// These, with each of `rows` noted as one that a message waits at.
    pub fn with_asks_at(mut self, rows: impl IntoIterator<Item = Subtask>) -> Self {
        self.asks_wait.extend(rows);
        self
    }

    /// These, with how the differences stand that were put to the owner.
    pub fn with_differences(self, states: DifferenceStates) -> TaskQuestions {
        TaskQuestions {
            differences: Some(states),
            ..self
        }
    }

    /// How each difference stands, one that was never put as not asked; none where nobody told them.
    pub fn differences(&self) -> Option<&DifferenceStates> {
        self.differences.as_ref()
    }

    /// The rows that a message waits at.
    pub fn asks_wait(&self) -> &BTreeSet<Subtask> {
        &self.asks_wait
    }

    /// How `question` was answered; none while it is open.
    pub fn answer(&self, question: &QuestionId) -> Option<&Answer> {
        self.answers.get(question)
    }

    /// These, with the line of each open question of `task` replaced by one that says who may read it, and without its rows
    /// that a message waits at.
    pub fn without_texts(mut self, task: &TaskId) -> TaskQuestions {
        self.asks_wait.retain(|row| row.task != *task);
        for raised in self.asked.get_mut(task).into_iter().flatten() {
            if let Stands::Open { what, beside, .. } = &mut raised.stands {
                *what = format!("its text stays with the members of {task}");
                beside.clear();
            }
            if let RaisedId::Question(id) = &raised.id {
                self.answers.remove(id);
            }
        }
        self
    }

    /// Whether they hold `question`, ended or not.
    pub fn holds(&self, question: QuestionId) -> bool {
        let mut all = self.asked.values().flatten();
        all.any(|raised| raised.id.question() == Some(question))
    }

    /// These, with `instead` in the place of the texts of `question` while it is open, and its bare answer once it ended.
    pub fn without_text(mut self, question: QuestionId, instead: &str) -> TaskQuestions {
        let all = self.asked.values_mut().flatten();
        for raised in all.filter(|raised| raised.id.question() == Some(question)) {
            if let Stands::Open { what, beside, .. } = &mut raised.stands {
                instead.clone_into(what);
                beside.clear();
            }
        }
        if let Some(answer) = self.answers.get_mut(&question) {
            *answer = answer.bare();
        }
        self
    }

    /// The ids of the open questions of the task `task_id`.
    pub fn open(&self, task_id: &str) -> Vec<&RaisedId> {
        let open = self.asked(task_id).filter(|raised| raised.what().is_some());
        open.map(|raised| &raised.id).collect()
    }

    /// What was raised in `task` and holds its other moves, while it waits.
    pub fn holding(&self, task: &Task) -> Vec<Raised> {
        let blockers = task.open_blockers().into_iter().map(Raised::from);
        let questions = self
            .asked(&task.id)
            .filter(|raised| raised.blocks && raised.what().is_some());
        blockers.chain(questions.cloned()).collect()
    }

    /// Whether an open blocker or blocking question of `task` links `pr`, which waits on that word.
    pub fn blocks(&self, task: &Task, pr: &PullRequestRef) -> bool {
        let holding = self.holding(task);
        let mut linked = holding
            .iter()
            .filter_map(Raised::what)
            .flat_map(PullRequestRef::linked);
        linked.any(|other| other == *pr)
    }

    /// Whether `task` links a PR, no verdict was `changes` and nothing held its other moves, ended or not.
    pub fn quiet(&self, task: &Task) -> bool {
        let changes = task
            .verdicts()
            .any(|v| v.body.decision == Decision::Changes);
        !task.prs.is_empty()
            && !changes
            && !self.raised(task).iter().any(|raised| raised.blocks)
    }

    /// All that was raised in `task`, ended or not: its blockers, then its questions.
    pub fn raised(&self, task: &Task) -> Vec<Raised> {
        let blockers = task.blockers.iter().map(|(id, raised)| {
            let open = Raised::from(raised);
            match task.resolutions.get(id) {
                Some(resolved) => Raised {
                    stands: Stands::Ended(resolved.at),
                    ..open
                },
                None => open,
            }
        });
        blockers.chain(self.asked(&task.id).cloned()).collect()
    }
}

/// A blocker nobody resolved.
impl From<&Recorded<Blocker>> for Raised {
    fn from(raised: &Recorded<Blocker>) -> Raised {
        let blocker = &raised.body;
        Raised {
            id: RaisedId::Blocker(blocker.id.clone()),
            to: blocker.to.clone(),
            since: raised.at,
            blocks: true,
            stands: Stands::Open {
                asker: raised.session.clone(),
                what: blocker.what.clone(),
                beside: blocker.texts().map(str::to_owned).collect(),
            },
        }
    }
}

/// Who tells the questions of tasks.
pub trait TellsQuestions {
    /// The questions of `tasks`, the ended ones too, in the order asked. An error where nobody tells them.
    fn of(&self, tasks: &[TaskId]) -> Result<TaskQuestions, Refusal>;
}

impl<T: TellsQuestions + ?Sized> TellsQuestions for &T {
    fn of(&self, tasks: &[TaskId]) -> Result<TaskQuestions, Refusal> {
        T::of(self, tasks)
    }
}
