//! What an agent with an architect's card answered about the design of plan rows.

use co_core::{
    At,
    ChangeName,
    NamesChange,
    Sha,
    ShapeAsked,
    ShapeSettled,
};

use super::Task;

/// One question about the design of a row, and what became of it.
#[derive(Clone, Debug)]
pub struct ShapeTold {
    /// The question's answer.
    pub asked: ShapeAsked,
    /// When it came.
    pub at: At,
    /// What became of it; none while nobody did.
    pub settled: Option<ShapeSettled>,
}

impl Task {
    /// What was answered about the shape of `row` in words. None where nobody asked, or no answer came in time.
    pub fn shape_in_words(&self, row: &str) -> Option<&ShapeTold> {
        self.shapes
            .iter()
            .rfind(|told| self.shape_is(told, row, None) && told.asked.answer.is_some())
    }

    /// What was answered about the code of `pr`, for all of its rows, the newest one. None where nobody asked, or no answer
    /// came in time.
    pub fn shape_in_code(&self, pr: &impl NamesChange) -> Option<&ShapeTold> {
        self.tries_in_code(pr)
            .rfind(|told| told.asked.answer.is_some())
    }

    /// What was answered about the code of `pr` at the commit `head`, the newest one. None where nobody asked, or no answer
    /// came in time.
    pub fn shape_at(&self, pr: &impl NamesChange, head: &Sha) -> Option<&ShapeTold> {
        self.tries_in_code(pr).rfind(|told| {
            told.asked.answer.is_some() && told.asked.head.as_ref() == Some(head)
        })
    }

    /// Each question about the code of `pr`, with an answer or without, the oldest first.
    pub fn tries_in_code(
        &self,
        pr: &impl NamesChange,
    ) -> impl DoubleEndedIterator<Item = &ShapeTold> {
        self.shapes.iter().filter(move |told| {
            let asked = told.asked.pr.as_ref();
            asked.is_some_and(|asked| self.is_one(pr, asked.of(self).first().as_ref()))
        })
    }

    /// What was answered about the code of `row` on another request than `pr`, the newest one.
    pub fn shape_elsewhere(
        &self,
        row: &str,
        pr: &impl NamesChange,
    ) -> Option<&ShapeTold> {
        self.shapes.iter().rfind(|told| {
            let asked = &told.asked;
            asked.row == row
                && asked.answer.is_some()
                && asked.pr.as_ref().is_some_and(|other| {
                    !self.is_one(pr, other.of(self).first().as_ref())
                })
        })
    }

    /// The answer about `row` that nobody has spoken to yet, the newest one.
    pub fn open_shape(&self, row: &str) -> Option<&ShapeTold> {
        self.shapes.iter().rfind(|told| {
            told.asked.row == row && told.asked.answer.is_some() && told.settled.is_none()
        })
    }

    pub(crate) fn shape_asked(&mut self, asked: &ShapeAsked, at: At) {
        self.shapes.push(ShapeTold {
            asked: asked.clone(),
            at,
            settled: None,
        });
    }

    pub(crate) fn shape_settled(&mut self, settled: &ShapeSettled) {
        let ShapeSettled { row, pr, .. } = settled;
        let pr = pr.as_ref().map(|pr| pr.of(&*self).first().into_owned());
        let of_pr = |told: &ShapeTold| {
            told.asked.answer.is_some() && self.shape_is(told, row, pr.as_ref())
        };
        let told = self.shapes.iter().rposition(of_pr);
        if let Some(told) = told.and_then(|at| self.shapes.get_mut(at)) {
            told.settled = Some(settled.clone());
        }
    }

    /// Whether `told` is about `row` at the moment that `pr` gives.
    fn shape_is(&self, told: &ShapeTold, row: &str, pr: Option<&ChangeName>) -> bool {
        let asked = told.asked.pr.as_ref().map(|asked| asked.of(self).first());
        told.asked.row == row && asked.as_deref() == pr
    }
}
