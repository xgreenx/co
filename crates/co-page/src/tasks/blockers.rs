//! A task's open blockers.

use co_core::details::Details;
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
    /// The open blockers of `task`, in the order raised. One with any text, or the name of a member, that names what the page never shows is
    /// missing.
    pub(super) fn blockers(&self, task: &Task, repos: &[Repo]) -> Vec<OpenBlocker> {
        let open = task
            .blockers
            .iter()
            .filter(|(id, _)| !task.resolutions.contains_key(*id));
        open.filter_map(|(_, raised)| {
            let blocker = &raised.body;
            let by = self.member(&raised.session);
            let texts = [
                &task.id,
                &blocker.id,
                &blocker.role,
                &blocker.what,
                &blocker.to,
                &blocker.recommend,
            ];
            let texts = texts.into_iter().chain(&blocker.options).map(String::as_str);
            let details = blocker.details.iter().flat_map(Details::texts);
            let name = by.as_ref().map(MemberName::as_str);
            (!self.screen.names(texts.chain(details).chain(name), repos)).then(|| OpenBlocker {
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
