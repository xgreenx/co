//! What sends a member's question straight to the owner: a topic of the owner's, a decision that keeps it for the owner,
//! or an answer that ends a decision of the owner's.

use co_core::{
    DecisionId,
    Refusal,
    Routing,
    company::OWNER_WORD,
    details::His,
};
use co_ledger::{
    Projects,
    decisions::{
        Ledger,
        Moment,
    },
};
use jiff::tz::TimeZone;

use super::{
    QuestionError,
    Questioning,
    Scene,
};
use crate::question::Asking;

/// Whose a question is to answer.
pub(crate) enum Answerer {
    /// The next role of its asker's chain, or its topic's owner.
    Member,
    /// The owner, with what makes it so where that is not one of its answers.
    Owner(Option<His>),
}

impl Questioning {
    /// Whose `ask` is to answer by what it names; refused where it names a decision that keeps nothing there.
    pub(crate) fn answerer(
        &self,
        scene: &Scene,
        ask: &Asking,
        routing: &Routing,
    ) -> Result<Answerer, Refusal> {
        if let Some(id) = ask.kept_by {
            self.kept(scene, ask, id)?;
            return Ok(Answerer::Owner(Some(His::Decision(id))));
        }
        let topic = ask.topic.as_ref();
        if let Some(topic) = topic
            .filter(|topic| routing.topic.get(*topic).is_some_and(|to| to == OWNER_WORD))
        {
            return Ok(Answerer::Owner(Some(His::Topic(topic.clone()))));
        }
        match ask.choices.iter().any(|choice| choice.replaces.is_some()) {
            true => Ok(Answerer::Owner(None)),
            false => Ok(Answerer::Member),
        }
    }

    /// Refused unless the decision `id` holds where `ask` is asked and keeps something for the owner.
    fn kept(&self, scene: &Scene, ask: &Asking, id: DecisionId) -> Result<(), Refusal> {
        let refused = |why: String| QuestionError::NotKept { id, why };
        let ledger = Ledger::of(&*self.store)?;
        let projects = Projects::of(&self.build)?;
        let today = self.sending.clock.now().to_zoned(TimeZone::UTC).date();
        let holding =
            ledger.holding(&scene.task, &projects, &Moment::at(&*self.store, today));
        let decision = holding
            .holds_for(id, ask.about.row.as_slice())
            .ok_or_else(|| refused(format!("it does not hold for {}", ask.about)))?;
        match decision.keeps {
            Some(_) => Ok(()),
            None => {
                Err(refused("it does not say that it keeps anything".to_owned()).into())
            }
        }
    }
}
