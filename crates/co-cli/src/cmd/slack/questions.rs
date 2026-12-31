//! The questions that the application passed on to the team, as the file of what came from the chat keeps them.

use co_core::{
    At,
    ChatMessage,
    ChatTaskId,
    Refusal,
};
use co_slack::{
    Asked,
    ChatAsker,
    ChatContext,
    ChatWords,
    QuestionNews,
    QuestionNewsKind,
    TalkBefore,
    TeamQuestion,
    Threaded,
};
use jiff::{
    SignedDuration,
    Timestamp,
};
use serde::{
    Deserialize,
    Serialize,
};

use super::{
    handed::Terms,
    posted::Posted,
};

/// The span whose questions count against an hour's.
const HOUR: SignedDuration = SignedDuration::from_hours(1);

/// A question somebody asked the team.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Question {
    /// Its number, by which the manager answers it.
    pub id: ChatTaskId,
    /// When it came.
    pub at: At,
    /// The message.
    pub message: ChatMessage,
    /// The first message of its thread.
    pub thread: ChatMessage,
    /// Who asks.
    pub by: ChatAsker,
    /// What was said; none where it was refused, or is forgotten.
    pub said: Option<Wording>,
    /// What it was answered at the door, and is again however often it comes, until it is
    /// forgotten.
    pub answer: Asked,
    /// How the team ended it; none while the team owes an answer.
    pub end: Option<QuestionEnd>,
}

/// The words of a question.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Wording {
    /// The question; empty once its words are let go and its files stay.
    pub words: ChatWords,
    /// What was said before it; none of it where neither that nor an earlier file is kept.
    #[serde(flatten)]
    pub context: ChatContext,
    /// The asker's files.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<Posted>,
}

/// How the team ended a question.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QuestionEnd {
    /// It answered.
    Answered,
    /// It gives no answer.
    Dropped,
    /// Its message was forgotten first.
    Forgotten,
}

impl Question {
    /// `ask` as the question `id`, which came at `at` and was `judged`.
    pub fn of(
        id: ChatTaskId,
        ask: &TeamQuestion,
        judged: Result<Wording, Asked>,
        at: At,
    ) -> Question {
        let (said, answer) = match judged {
            Ok(said) => (Some(said), Asked::Taken),
            Err(refused) => (None, refused),
        };
        Question {
            id,
            at,
            message: ask.message.clone(),
            thread: ask.thread.clone(),
            by: ask.by.clone(),
            said,
            answer,
            end: None,
        }
    }

    /// Its files; none once it is forgotten.
    pub fn files(&self) -> &[Posted] {
        self.said.as_ref().map_or(&[], |said| &said.files)
    }

    /// Whether the team still owes an answer.
    pub fn waits(&self) -> bool {
        self.answer == Asked::Taken && self.end.is_none()
    }

    /// Lets go of what was said and posted before it where `message` stood in that talk, and of each copy of `message`
    /// that was passed on there; whether it held any of it.
    pub fn forget_before(&mut self, message: &Threaded) -> bool {
        let talk = TalkBefore {
            message: self.message.clone(),
            thread: self.thread.clone(),
        };
        let Some(said) = &mut self.said else {
            return false;
        };
        let rests = message.stood_in(&talk) && said.context.forget();
        if rests {
            said.files.retain(|file| !file.earlier);
        }
        let copied = said.context.forget_copies(|one| *one == message.message);
        rests || copied
    }

    /// `kind` as news for its thread.
    pub fn news(&self, kind: QuestionNewsKind) -> QuestionNews {
        QuestionNews {
            question: self.message.clone(),
            thread: self.thread.clone(),
            from: self.by.person.clone(),
            kind,
        }
    }

    /// Refuses one that the team has ended or never took.
    pub fn open(&self) -> Result<&Question, Refusal> {
        let id = self.id;
        match (&self.answer, self.end) {
            (Asked::Taken, None) => Ok(self),
            (Asked::Taken, Some(QuestionEnd::Answered)) => {
                Err(Refusal::new(format!("{id} is answered.")))
            }
            (Asked::Taken, Some(QuestionEnd::Dropped)) => {
                Err(Refusal::new(format!("{id} was dropped.")))
            }
            (Asked::Taken, Some(QuestionEnd::Forgotten)) => {
                Err(Refusal::new(format!("{id} is forgotten.")))
            }
            (_, _) => Err(Refusal::new(format!("{id} never reached the team."))),
        }
    }
}

impl Wording {
    /// The words of `ask`, with what may be kept of what was said before it, and no file yet.
    fn of(ask: &TeamQuestion, terms: Terms<'_>) -> Wording {
        Wording {
            words: ask.words.clone(),
            context: ask.context.clone().kept(terms.keeps.approvals),
            files: Vec::new(),
        }
    }

    /// Lets go of every word. What its earlier files rest on stays, so that they go with it.
    pub fn let_words_go(&mut self) {
        self.words = ChatWords::from(String::new());
        self.context.let_words_go();
    }
}

impl Terms<'_> {
    /// What the team keeps of `ask`, or what it refuses it with; `before` are the questions that came until `now`.
    pub fn judge(
        self,
        ask: &TeamQuestion,
        before: &[Question],
        now: At,
    ) -> Result<Wording, Asked> {
        let Some(grant) = ask.by.grant(self.settings) else {
            return Err(Asked::NoRight);
        };
        if ask.words.hold_secret(self.keeps.approvals) {
            return Err(Asked::Credential);
        }
        let limits = &self.settings.limits;
        let most = limits.task_characters.get();
        if ask.words.characters() > most {
            return Err(Asked::TooLong { most });
        }
        let since = Timestamp::from(now) - HOUR;
        let taken = || {
            before.iter().filter(|question| {
                question.answer == Asked::Taken && Timestamp::from(question.at) > since
            })
        };
        let kept = match grant.tasks {
            true => 0,
            false => limits.team_reserve(),
        };
        let is_left = |count: usize, most: u32| {
            u32::try_from(count).is_ok_and(|count| count < most)
        };
        let theirs = taken().filter(|question| question.by.person == ask.by.person);
        match is_left(taken().count(), limits.team_an_hour.saturating_sub(kept))
            && is_left(theirs.count(), limits.team_person_an_hour)
        {
            true => Ok(Wording::of(ask, self)),
            false => Err(Asked::TooMany),
        }
    }
}
