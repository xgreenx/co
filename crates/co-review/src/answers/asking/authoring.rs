//! What the author of a change is asked at its head before the request is handed in, and their answers checked before one is
//! recorded.

use co_github::GitHub;
use co_store::store::ReadStore;

use super::{
    AskedAt,
    HeadTexts,
};
use crate::{
    answers::{
        AskedPlace,
        GivenAnswers,
        Question,
        SetName,
        Standing,
        bonded::Sides,
        traces::Reached,
    },
    company::{
        Company,
        CompanyError,
    },
    form::Asks,
    outside::QuestionName,
};

/// A question that its author has not answered.
#[derive(Clone, Debug)]
pub(crate) struct AuthorPut {
    pub(crate) set: SetName,
    pub(crate) question: QuestionName,
    /// The number of its place.
    pub(crate) place: usize,
    /// The place and the question, in words.
    pub(crate) asks: String,
}

/// What the author of a change has yet to answer at its head.
#[derive(Debug, Default)]
pub struct ToAuthor {
    /// The questions within the limit.
    pub(crate) answers: Vec<AuthorPut>,
    /// The changed functions that callers reach, where the author has not said which of them refuse more than before.
    pub(crate) reached: Vec<String>,
}

impl<S: AsRef<ReadStore>> Company<'_, S> {
    /// What the author of the change at `at` has yet to answer once its task links it for `rows`. Nothing is recorded.
    /// Empty where no questions are on, and where nobody of the staff wrote it.
    pub fn asks_of_author(
        &self,
        github: &impl GitHub,
        at: AskedAt<'_>,
        rows: &[String],
    ) -> Result<ToAuthor, CompanyError> {
        let Some(questions) = self.questions_asked()? else {
            return Ok(ToAuthor::default());
        };
        if self.by_outsider(at)? {
            return Ok(ToAuthor::default());
        }
        let mut texts = HeadTexts::new(github, at).linking(rows);
        let head = match self.head_now(&mut texts, &questions, Sides::Newest) {
            Ok(head) => head,
            Err(why) if !questions.held() => {
                tracing::warn!(pr = %at.pr, %why, "co-review: its author is asked nothing");
                None
            }
            Err(why) => return Err(why),
        };
        let Some(head) = head else {
            return Ok(ToAuthor::default());
        };
        let words = |place: &AskedPlace, question: &Question| {
            let of_lint = question.set == SetName::lints();
            let text = questions.words(of_lint, &question.question);
            Asks::words(place, &text.unwrap_or_default())
        };
        let answers = (1..)
            .zip(&head.points)
            .flat_map(|(number, (place, asked))| {
                let open = asked.iter().filter(|(question, standing)| {
                    *standing == Standing::Open && !head.is_later(question)
                });
                open.map(move |(question, _)| AuthorPut {
                    set: question.set.clone(),
                    question: question.question.clone(),
                    place: number,
                    asks: words(place, question),
                })
            });
        let followed = head.followed.as_ref();
        let reached = followed.filter(|_| questions.traces().is_some() && !head.marked);
        let reached = reached.map_or(&[][..], |followed| &followed.reached);
        Ok(ToAuthor {
            answers: answers.collect(),
            reached: reached
                .iter()
                .map(|Reached { name, .. }| name.to_string())
                .collect(),
        })
    }

    /// Refused where [`Company::ask_author`] would refuse `given` at `at` once its task links it for `rows`, whoever is its
    /// author. Nothing is recorded, and the
    /// owner is asked nothing.
    pub fn may_answer(
        &self,
        github: &impl GitHub,
        at: AskedAt<'_>,
        rows: &[String],
        given: &GivenAnswers,
    ) -> Result<(), CompanyError> {
        let Some(questions) = self.questions_asked()? else {
            return Ok(());
        };
        let mut texts = HeadTexts::new(github, at).linking(rows);
        match self.head_now(&mut texts, &questions, Sides::Newest)? {
            Some(head) => self.answers_of(&mut texts, &head, given).map(drop),
            None => Ok(()),
        }
    }
}
