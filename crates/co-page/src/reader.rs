//! How a record of the store goes out to the page.

use std::{
    collections::BTreeSet,
    sync::Arc,
};

use co_core::{
    At,
    Build,
    MemberName,
    PrState,
    PullRequestRef,
    Refusal,
    Repo,
    TaskId,
};
use co_ledger::Projects;
use co_messages::members::{
    KeptStaff,
    Members,
};
use co_shown::{
    Line,
    PageScreen,
    Screens,
};
use co_store::{
    index::Index,
    roster::Directory,
    task::Task,
};

use crate::decisions::Places;

/// Reads the store's records as the page shows them.
pub(crate) struct Reader {
    /// The judge of what the page never shows.
    pub(crate) screen: Arc<PageScreen>,
    /// The members.
    pub(crate) directory: Arc<Directory>,
}

impl Reader {
    /// A reader of what `staff` keeps, under the list as it stands now.
    pub(crate) fn of(
        staff: &KeptStaff,
        screens: &dyn Screens,
    ) -> Result<Reader, Refusal> {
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

    /// Those of `merges`, of a task with the repositories `repos`, that the page may name.
    pub(crate) fn shown_merges(
        &self,
        merges: Vec<(PullRequestRef, At)>,
        repos: &[Repo],
    ) -> Vec<(PullRequestRef, At)> {
        let shown = |(pr, _): &(PullRequestRef, At)| {
            !self.screen.names([pr.to_string().as_str()], repos)
        };
        merges.into_iter().filter(shown).collect()
    }

    /// Each task whose log does not load, by its id, but those the page never names.
    pub(crate) fn unread<'i>(&self, index: &'i Index) -> impl Iterator<Item = &'i str> {
        let broken = index.broken().keys().map(String::as_str);
        broken.filter(|id| !self.screen.names([*id], &[]))
    }

    /// The name of the member with session `session`, one that left too.
    pub(crate) fn member(&self, session: &str) -> Option<MemberName> {
        let Directory { names, former, .. } = &*self.directory;
        names
            .get(session)
            .or_else(|| Some(&former.get(session)?.name))?
            .parse()
            .ok()
    }

    /// The member that a record names `name`, or by the session of one.
    pub(crate) fn named(&self, name: &str) -> Option<MemberName> {
        let Directory { names, former, .. } = &*self.directory;
        let mut known = names
            .values()
            .chain(former.values().map(|former| &former.name));
        known
            .find(|known| *known == name)
            .and_then(|name| name.parse().ok())
            .or_else(|| self.member(name))
    }

    /// `text` as the page shows it.
    pub(crate) fn line(&self, text: &str, repos: &[Repo]) -> Option<Line> {
        Line::of(text, &self.screen, repos).ok()
    }
}

/// What the page keeps to itself of the staff's tasks.
pub trait HiddenTasks {
    /// The open tasks that the page never shows, by their ids, under the list as it stands now.
    fn hidden_tasks(
        &self,
        screens: &dyn Screens,
        build: &Build,
    ) -> Result<BTreeSet<String>, Refusal>;
}

impl HiddenTasks for KeptStaff {
    fn hidden_tasks(
        &self,
        screens: &dyn Screens,
        build: &Build,
    ) -> Result<BTreeSet<String>, Refusal> {
        let reader = Reader::of(self, screens)?;
        let projects = Projects::of(build)?;
        let hidden = self.read(|index, _| {
            let places = Places::of(index, projects);
            let hides = |task: &&Task| {
                let repos = places.of_task(&task.id).unwrap_or_default();
                reader
                    .screen
                    .names([task.id.as_str(), task.title.as_str()], repos)
            };
            index
                .open()
                .filter(hides)
                .map(|task| task.id.clone())
                .collect()
        })?;
        Ok(hidden)
    }
}

/// What a task names on GitHub.
pub(crate) trait Links {
    /// Its repositories: a bare `#7` in its texts is a pull request of one of them.
    fn repos(&self) -> Vec<Repo>;

    /// Each pull request that it links and that merged, with when its log wrote that down.
    fn merges(&self) -> Vec<(PullRequestRef, At)>;
}

impl Links for Task {
    fn repos(&self) -> Vec<Repo> {
        self.repos
            .iter()
            .filter_map(|repo| repo.parse().ok())
            .collect()
    }

    fn merges(&self) -> Vec<(PullRequestRef, At)> {
        let settled = self.settled.values();
        let merged = settled.filter(|settled| {
            settled.body.state == PrState::Merged
                && self.prs.contains_key(&settled.body.url)
        });
        merged
            .filter_map(|end| Some((end.body.url.pull_request()?.clone(), end.at)))
            .collect()
    }
}
