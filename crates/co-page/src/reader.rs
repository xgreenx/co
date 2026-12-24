//! How a record of the store goes out to the page.

use std::sync::Arc;

use co_core::{MemberName, Refusal, Repo, TaskId};
use co_messages::members::{KeptStaff, Members};
use co_shown::{Line, PageScreen, Screens};
use co_store::index::Index;
use co_store::roster::Directory;
use co_store::task::Task;

/// Reads the store's records as the page shows them.
pub(crate) struct Reader {
    /// The judge of what the page never shows.
    pub(crate) screen: Arc<PageScreen>,
    /// The members.
    pub(crate) directory: Arc<Directory>,
}

impl Reader {
    /// A reader of what `staff` keeps, under the list as it stands now.
    pub(crate) fn of(staff: &KeptStaff, screens: &dyn Screens) -> Result<Reader, Refusal> {
        let Members { directory, .. } = staff.members()?;
        // Outside a read of the staff, which the judge itself reads.
        let screen = screens.screen()?;
        Ok(Reader { screen, directory })
    }

    /// Refuses an ask of `route` for `task`, whose title is `title`, where the page never shows it: in the words for one
    /// that does not exist, which has no title.
    pub(crate) fn may_show(
        &self,
        route: &str,
        task: &TaskId,
        title: Option<&str>,
        repos: &[Repo],
    ) -> Result<(), Refusal> {
        match title {
            Some(title) if !self.screen.names([task.as_str(), title], repos) => Ok(()),
            Some(_) | None => Err(Refusal::new(format!("{route}: no task {task}"))),
        }
    }

    /// Each task whose log does not load, by its id, but those the page never names.
    pub(crate) fn unread<'i>(&self, index: &'i Index) -> impl Iterator<Item = &'i str> {
        let broken = index.broken().keys().map(String::as_str);
        broken.filter(|id| !self.screen.names([*id], &[]))
    }

    /// The name of the member with session `session`, one that left too.
    pub(crate) fn member(&self, session: &str) -> Option<MemberName> {
        let Directory { names, former, .. } = &*self.directory;
        names.get(session).or_else(|| former.get(session))?.parse().ok()
    }

    /// `text` as the page shows it.
    pub(crate) fn line(&self, text: &str, repos: &[Repo]) -> Option<Line> {
        Line::of(text, &self.screen, repos).ok()
    }
}

/// The repositories of `task`: a bare `#7` in its texts is a pull request of one of them.
pub(crate) fn repos(task: &Task) -> Vec<Repo> {
    task.repos.iter().filter_map(|repo| repo.parse().ok()).collect()
}
