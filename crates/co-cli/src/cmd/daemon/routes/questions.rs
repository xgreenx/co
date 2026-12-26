//! The tasks' questions and the owner's words.

use std::sync::Arc;

use super::Handlers;
use crate::cmd::daemon::common::Common;
use co_messages::answer::Served;
use co_messages::awaited;
use co_messages::envelope::ShowRoute;
use co_messages::question;
use co_messages::word;

impl Common<'_> {
    /// The handlers of the questions, the items the owner's list holds, and his words.
    pub fn questions(&self) -> Handlers {
        let identify = &self.identify;
        let questioning = self.questioning();
        vec![
            Arc::new(Served::<awaited::AddRoute, _>::of(
                questioning.clone(),
                identify.clone(),
            )),
            Arc::new(Served::<awaited::EditRoute, _>::of(
                questioning.clone(),
                identify.clone(),
            )),
            Arc::new(Served::<word::ShowRoute, _>::of(self.words.clone(), identify.clone())),
            Arc::new(Served::<word::AnswerRoomRoute, _>::of(
                self.words.clone(),
                identify.clone(),
            )),
            Arc::new(Served::<question::AskRoute, _>::of(
                questioning.clone(),
                identify.clone(),
            )),
            Arc::new(Served::<question::AnswerRoute, _>::of(
                questioning.clone(),
                identify.clone(),
            )),
            Arc::new(Served::<question::RaisedRoute, _>::of(
                questioning.clone(),
                identify.clone(),
            )),
            Arc::new(Served::<awaited::JoinRoute, _>::of(
                questioning.clone(),
                identify.clone(),
            )),
            Arc::new(Served::<question::MineRoute, _>::of(questioning, identify.clone())),
        ]
    }
}
