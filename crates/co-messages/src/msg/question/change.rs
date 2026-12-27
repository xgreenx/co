//! The question whether a point of a decision may be built otherwise than the owner said: his words from the ledger, what
//! is proposed in their place, why, a yes and a no. It is the owner's alone to answer.

use co_core::{
    LONGEST_TEXT,
    OneLine as _,
    Refusal,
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

/// How much of the owner's words the question shows, so that it stays a text the owner reads whole.
const SHOWN: usize = LONGEST_TEXT - 50;

impl Change {
    /// It as a question that shows `said`, the owner's words on its point.
    fn asking(self, said: &str) -> Result<Asking, Refusal> {
        let Change {
            about,
            point,
            proposed,
            why,
            request,
        } = self;
        let mut said = said.one_line();
        if let Some((end, _)) = said.char_indices().nth(SHOWN) {
            said.truncate(end);
            said.push('…');
        }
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
        let choice = |text: String| {
            text.parse::<Choice>()
                .map_err(|error| Refusal::new(error.to_string()))
        };
        let choices = vec![
            choice(format!("yes: {point} is built so: {proposed}."))?,
            choice(format!("no: {point} is built as it was said."))?,
        ];
        Ok(Asking {
            about,
            what: format!(
                "May {point} be built otherwise than you said, so: {proposed}?"
            ),
            why: format!("You said of {point}: “{said}”"),
            recommend: choices.first().map(|choice| choice.say.clone()),
            choices,
            because: Some(why.trim().to_owned()),
            topic: None,
            kept_by: None,
            needs: Vec::new(),
            told: Vec::new(),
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
