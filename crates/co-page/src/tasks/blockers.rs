//! A task's open blockers.

use co_core::{At, Line, MemberName, Repo};
use co_store::task::Task;
use serde::{Deserialize, Serialize};

use crate::reader::Reader;

/// A blocker nobody has resolved yet.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenBlocker {
    /// Its id in its task, `B1`.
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
    /// The open blockers of `task`, in the order raised. One is missing where any text of it, or its member's name, names
    /// what the page never shows.
    pub(super) fn blockers(&self, task: &Task, repos: &[Repo]) -> Vec<OpenBlocker> {
        let open = task
            .blockers
            .iter()
            .filter(|(id, _)| !task.resolutions.contains_key(*id));
        open.filter_map(|(_, raised)| {
            let blocker = &raised.body;
            let by = self.member(&raised.session);
            let texts = [task.id.as_str()].into_iter().chain(blocker.texts());
            let name = by.as_ref().map(MemberName::as_str);
            (!self.screen.names(texts.chain(name), repos)).then(|| OpenBlocker {
                id: self.line(&blocker.id, repos),
                by,
                what: self.line(&blocker.what, repos),
                to: self.line(&blocker.to, repos),
                since: raised.at,
            })
        })
        .collect()
    }
}
