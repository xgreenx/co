//! A task's open blockers.

use co_core::{
    At,
    MemberName,
    Repo,
};
use co_shown::Line;
use co_store::{
    raised::{
        Stands,
        TaskQuestions,
    },
    task::Task,
};
use serde::{
    Deserialize,
    Serialize,
};

use crate::reader::Reader;

/// A blocker nobody has resolved yet.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenBlocker {
    /// Its id: `B1` in its task, or a question's, `Q-0007`.
    pub id: Option<Line>,
    /// The member that raised it.
    pub by: Option<MemberName>,
    /// What blocks.
    pub what: Option<Line>,
    /// Whom it goes to: a role, or the owner.
    pub to: Option<Line>,
    /// When it was raised.
    pub since: At,
}

impl Reader {
    /// What holds the other moves of `task`: its open blockers, then those of `questions` that block. One is missing where
    /// any text of it, or its member's name, names what the page never shows.
    pub(crate) fn blockers(
        &self,
        task: &Task,
        questions: &TaskQuestions,
        repos: &[Repo],
    ) -> Vec<OpenBlocker> {
        let open = questions.holding(task).into_iter().filter_map(|raised| {
            let Stands::Open {
                asker,
                what,
                beside,
            } = &raised.stands
            else {
                return None;
            };
            let (id, by) = (raised.id.to_string(), self.member(asker));
            let texts = [task.id.as_str(), &id, what, &raised.to].into_iter();
            let texts = texts.chain(beside.iter().map(String::as_str));
            let name = by.as_ref().map(MemberName::as_str);
            (!self.screen.names(texts.chain(name), repos)).then(|| OpenBlocker {
                id: self.line(&id, repos),
                by,
                what: self.line(what, repos),
                to: self.line(&raised.to, repos),
                since: raised.since,
            })
        });
        open.collect()
    }
}
