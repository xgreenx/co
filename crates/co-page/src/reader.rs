//! Who may ask for the page's records, and how a text of one goes out.

use std::sync::Arc;

use co_core::{Line, MemberName, PageScreen, Refusal, Repo, Screens};
use co_messages::answer::Asking;
use co_messages::members::{KeptStaff, Members};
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
    /// A reader for `asking`, refused unless it is a manager.
    pub(crate) fn of(asking: &Asking, staff: &KeptStaff, screens: &dyn Screens) -> Result<Reader, Refusal> {
        let Members { directory, .. } = staff.members()?;
        if !directory.is_manager(asking.member.as_str()) {
            return Err(Refusal::new("the page's records are a manager's to read"));
        }
        // Outside a read of the staff, which the judge itself reads.
        let screen = screens.screen()?;
        Ok(Reader { screen, directory })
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
