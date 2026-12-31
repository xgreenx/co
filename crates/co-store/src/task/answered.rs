//! What a change's author says of the findings of its reviews.

use co_core::{
    Answer,
    Decision,
    NamesChange,
    Severity,
    Verdict,
};

use super::{
    OpenFinding,
    Task,
    Voice,
};

impl Task {
    /// What the author of `pr` says of the finding `one` in its newest review of its own: an answer lives as long as the
    /// review that it stands in.
    pub fn answer_to(
        &self,
        pr: &impl NamesChange,
        one: &OpenFinding<'_>,
    ) -> Option<&Answer> {
        one.answer_in(self.self_reviews(pr).last()?)
    }

    /// What the author of `pr` last said of `one`, in whichever review of its own.
    pub fn last_answer_to(
        &self,
        pr: &impl NamesChange,
        one: &OpenFinding<'_>,
    ) -> Option<&Answer> {
        let mut reviews = self.self_reviews(pr).into_iter().rev();
        reviews.find_map(|review| one.answer_in(review))
    }

    /// Whether the author of `pr` answered `given`, a `changes` there, in a later review of the same commit: with nothing
    /// to push, it is its reader's turn all the same.
    pub fn answered_here(&self, pr: &impl NamesChange, given: &Verdict) -> bool {
        let author = self.self_reviewer(pr);
        let thread = self.thread(&pr.subject()).into_iter();
        let later = thread.skip_while(|entry| !entry.records(given)).skip(1);
        let mut own = later.filter(|entry| self.voice(entry).is_authors(author));
        own.any(|entry| {
            entry.verdict().is_some_and(|own| {
                own.sha == given.sha
                    && own.decision == Decision::Approve
                    && !own.answered.is_empty()
            })
        })
    }

    /// The reviews of `pr` by its author, oldest first.
    fn self_reviews(&self, pr: &impl NamesChange) -> Vec<&Verdict> {
        let author = self.self_reviewer(pr);
        let thread = self.thread(&pr.subject()).into_iter();
        let own = thread.filter(|entry| self.voice(entry).is_authors(author));
        own.filter_map(|entry| entry.verdict()).collect()
    }

    /// The open findings on `pr` of a medium or high severity: an approve over one is refused.
    pub fn open_faults(&self, pr: &impl NamesChange) -> Vec<OpenFinding<'_>> {
        let mut open = self.open_findings(pr);
        open.retain(|one| one.severity > Severity::Low);
        open
    }

    /// Those that others than its author raised, on it or on a change that went into it: the author answers each in every
    /// review of its own.
    pub fn faults_to_answer(&self, pr: &impl NamesChange) -> Vec<OpenFinding<'_>> {
        let author = self.self_reviewer(pr);
        let mut open = self.kept_findings(pr);
        open.retain(|one| {
            one.severity > Severity::Low && !one.voice().is_authors(author)
        });
        open
    }
}

impl OpenFinding<'_> {
    /// Who raised it.
    pub fn voice(&self) -> Voice<'_> {
        Voice {
            member: &self.raised.by,
            act: self.act,
        }
    }

    /// What `review` says of it.
    fn answer_in<'v>(&self, review: &'v Verdict) -> Option<&'v Answer> {
        let mut answered = review.answered.iter();
        let said = answered.find(|said| said.raised == self.raised)?;
        Some(&said.answer)
    }
}
