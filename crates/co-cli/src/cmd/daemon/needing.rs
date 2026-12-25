//! What asks the owner whether a task is still needed.

use std::collections::BTreeSet;
use std::sync::Arc;

use co_core::{Build, QuestionId, Refusal};
use co_messages::members::KeptStaff;
use co_messages::msg::question::Questioning;
use co_messages::question::Asking;
use co_page::hidden_tasks;
use co_watch::stillneeded::Owner;
use co_watch::unnamed::StoreScreens;

/// The daemon's questions and the page's list of what is never shown.
pub(crate) struct Needing {
    pub(crate) questions: Questioning,
    pub(crate) staff: Arc<KeptStaff>,
    pub(crate) screens: Arc<StoreScreens>,
    pub(crate) build: Build,
}

impl Owner for Needing {
    fn hidden(&self) -> Result<BTreeSet<String>, Refusal> {
        hidden_tasks(&self.staff, &*self.screens, &self.build)
    }

    fn ask(&self, question: Asking) -> Result<QuestionId, Refusal> {
        Ok(self.questions.for_the_program(question)?.id)
    }
}
