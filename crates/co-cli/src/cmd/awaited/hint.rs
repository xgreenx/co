//! What may make the owner ask back about an item, told to its writer.

use std::collections::BTreeSet;

use co_core::{
    Fold as _,
    PullRequestRef,
    details::Details,
};

/// What may make the owner ask back about whole details.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Hint {
    /// The step of this place, from 1, asks to read, open or approve, and no step has given a link by then.
    #[error("step {0} says to read, open or approve something: give its link there")]
    Unlinked(usize),
    /// The steps link this many pull requests, and one answer is for all of them.
    #[error(
        "the steps link {0} pull requests: one answer is for all of them, so give each its own item"
    )]
    Several(usize),
    /// A text sends the owner to the chat for a reason.
    #[error("a text points to the chat: say it here in full")]
    Elsewhere,
}

impl Hint {
    /// The hints on `details`, those on a step first.
    pub fn of(details: &Details) -> Vec<Hint> {
        let asks = |step: &str| {
            let step = step.fold();
            let mut words = step.split(|c: char| !c.is_alphanumeric());
            words.any(|word| ["read", "open", "approve"].contains(&word))
        };
        let steps = (1..)
            .zip(&details.act)
            .take_while(|(_, step)| !step.contains("https://"));
        let unlinked = steps
            .filter(|(_, step)| asks(step))
            .map(|(n, _)| Hint::Unlinked(n));
        let linked: BTreeSet<String> = details
            .act
            .iter()
            .flat_map(|step| PullRequestRef::linked(step))
            .map(|pr| pr.to_string())
            .collect();
        let said = [&details.step, &details.why, &details.because].into_iter();
        let mut said = said.chain(details.choices.iter().map(|choice| &choice.then));
        let elsewhere = said.any(|text| text.fold().contains("in the chat"));
        unlinked
            .chain((linked.len() > 1).then_some(Hint::Several(linked.len())))
            .chain(elsewhere.then_some(Hint::Elsewhere))
            .collect()
    }
}
