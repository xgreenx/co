//! The question whether a point of a decision may be built otherwise than the owner said: his words from the ledger, what
//! is proposed in their place, why, a yes and a no. It is the owner's alone to answer.

use co_core::{
    Refusal,
    TooLong,
    details::{
        Choice,
        Draft,
        His,
    },
};
use co_ledger::decisions::Ledger;

use super::{
    QuestionError,
    Questioning,
};
use crate::{
    answer::{
        self,
        Answer,
    },
    question::{
        Asking,
        Change,
        ChangeRoute,
        Placed,
    },
};

impl Change {
    /// Refused where no question can put it to the owner, `words` being his on its point: where they or the proposal are
    /// too long for one, or it is not whole.
    pub fn check(&self, words: &str) -> Result<(), Refusal> {
        self.clone().asking(words)?.whole()
    }

    /// It as a question that shows `said`, the owner's words on its point.
    fn asking(self, said: &str) -> Result<Asking, Refusal> {
        let Change {
            about,
            point,
            proposed,
            why,
            request,
            told,
        } = self;
        let said = format!("You said: “{}”", said.trim());
        TooLong::check(&said).map_err(|_| {
            Refusal::new(format!(
                "the owner's words on {point} are too long for one question, and co cuts none of them: have a lead of the \
                 task or a manager name the part that the point answers, `co decision work {decision} --feature \
                 \"<each of its features>\" --asked \"<the point's feature>=<the owner's words>\"`, then answer it again.",
                decision = point.decision
            ))
        })?;
        let proposed = proposed.trim().trim_end_matches('.');
        let (step, by) = match request {
            Some(pr) => (
                format!("{pr} builds it so and waits for the answer."),
                "before it merges",
            ),
            None => (
                "Nothing of it is built yet; the piece waits for the answer.".to_owned(),
                "before the work on it begins",
            ),
        };
        let choices: Vec<Choice> = vec![
            format!("yes: it is built so: {proposed}.").parse()?,
            "no: it is built as you said.".parse()?,
        ];
        Ok(Asking {
            about,
            what: format!(
                "May it be built otherwise than you said in {point}, so: {proposed}?"
            ),
            why: said,
            recommend: choices.first().map(|choice| choice.say.clone()),
            choices,
            because: Some(why.trim().to_owned()),
            topic: None,
            kept_by: None,
            needs: Vec::new(),
            told,
            owner: Some(Box::new(Draft {
                step: Some(step),
                by: Some(by.to_owned()),
                undo: Some(
                    "A later word changes it again, by a request of its own.".to_owned(),
                ),
                ..Draft::default()
            })),
            unlike: Vec::new(),
            blocks: false,
        })
    }
}

impl Answer<ChangeRoute> for Questioning {
    /// Asks the owner as the caller, beside whatever the list holds; a question that is open there already is not asked
    /// twice.
    fn answer(&self, by: &answer::Asking, change: Change) -> Result<Placed, Refusal> {
        let point = change.point;
        let scene = self.scene(&change.about.task)?;
        if !scene.task.open() {
            return Err(QuestionError::Closed(change.about.task).into());
        }
        scene.one_subtask(&change.about)?;
        let ledger = Ledger::of(&*self.store)?;
        let newest = ledger.newest();
        let decision = newest
            .iter()
            .find(|decision| decision.id == point.decision)
            .filter(|decision| decision.points().iter().any(|one| one.id == point))
            .ok_or_else(|| Refusal::new(format!("no decision in force has {point}")))?;
        let points = decision.points();
        let said = points
            .iter()
            .find(|one| one.id == point)
            .and_then(|one| one.words)
            .unwrap_or(&decision.words);
        let ask = change.asking(said)?;
        self.sending.check(&ask.texts())?;
        ask.whole()?;
        let (stands, listed) = self.sending.room.read(|mailroom| {
            let same = mailroom.questions().open().find_map(|open| {
                let question = &open.question;
                (question.about.task == ask.about.task && question.what == ask.what)
                    .then_some(Placed::with_the_owner(question.id, open.item?))
            });
            let listed: Vec<u32> = mailroom.awaited_items().map(|item| item.n).collect();
            (same, listed)
        });
        if let Some(stands) = stands {
            return Ok(stands);
        }
        self.straight(
            by,
            &scene,
            Asking {
                unlike: listed,
                ..ask
            },
            Some(His::Decision(point.decision)),
        )
    }
}
