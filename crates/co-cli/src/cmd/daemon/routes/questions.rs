//! The tasks' questions and the owner's words.

use std::sync::Arc;

use co_messages::{
    answer::Served,
    awaited,
    files::Handing,
    question,
    word::{
        self,
        TakesFiles,
    },
};

use super::Handlers;
use crate::cmd::daemon::common::Common;

impl Common<'_> {
    /// The handlers of the questions, the items the owner's list holds, and his words.
    pub fn questions(&self) -> Handlers {
        let identify = &self.identify;
        let questioning = self.questioning();
        let takes_files = TakesFiles {
            words: self.words.clone(),
            handing: Handing::of(&self.daemon.home, &self.daemon.id),
        };
        vec![
            Arc::new(Served::<awaited::AddRoute, _>::of(
                questioning.clone(),
                identify.clone(),
            )),
            Arc::new(Served::<awaited::EditRoute, _>::of(
                questioning.clone(),
                identify.clone(),
            )),
            Arc::new(Served::<word::ShowRoute, _>::of(
                self.words.clone(),
                identify.clone(),
            )),
            Arc::new(Served::<word::TakeFileRoute, _>::of(
                takes_files,
                identify.clone(),
            )),
            Arc::new(Served::<question::AskRoute, _>::of(
                questioning.clone(),
                identify.clone(),
            )),
            Arc::new(Served::<question::ChangeRoute, _>::of(
                questioning.clone(),
                identify.clone(),
            )),
            Arc::new(Served::<question::DifferRoute, _>::of(
                questioning.clone(),
                identify.clone(),
            )),
            Arc::new(Served::<question::StatesRoute, _>::of(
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
            Arc::new(Served::<question::MineRoute, _>::of(
                questioning,
                identify.clone(),
            )),
        ]
    }
}
