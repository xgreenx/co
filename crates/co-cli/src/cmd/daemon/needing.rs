//! What asks the owner whether a task is still needed.

use std::{
    collections::BTreeSet,
    sync::Arc,
};

use co_core::{
    Build,
    QuestionId,
    Refusal,
};
use co_messages::{
    members::KeptStaff,
    msg::question::Questioning,
    question::Asking,
};
use co_page::HiddenTasks as _;
use co_watch::{
    stillneeded::Owner,
    unnamed::StoreScreens,
};

/// The daemon's questions and the page's list of what is never shown.
pub struct Needing {
    pub(crate) questions: Questioning,
    pub(crate) staff: Arc<KeptStaff>,
    pub(crate) screens: Arc<StoreScreens>,
    pub(crate) build: Build,
}

impl Owner for Needing {
    fn hidden(&self) -> Result<BTreeSet<String>, Refusal> {
        self.staff.hidden_tasks(&*self.screens, &self.build)
    }

    fn ask(&self, question: Asking) -> Result<QuestionId, Refusal> {
        Ok(self.questions.for_the_program(question)?.id)
    }
}
