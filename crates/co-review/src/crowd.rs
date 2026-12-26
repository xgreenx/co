//! The open pull requests of a repository, as one more is to be opened or to go to its reviewers: whether as many are
//! ready or finished as may be, and which lies nearest to a change.

use std::fmt;

use co_core::PullRequestRef;
use co_github::OpenPull;
use co_github::crowd::{ALONE, Change};
use co_store::store::ReadStore;
use co_store::task::{Task, Tasks as _};

use crate::company::{Company, CompanyError};

/// Why no further pull request is opened or goes to its reviewers: its repository has as many as it may have.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Crowded {
    /// How many others are ready or finished drafts, without those of forks.
    pub done: usize,
    /// How many may.
    pub most: usize,
    /// The one to join.
    pub nearest: OpenPull,
    /// The files both change.
    pub shared: Vec<String>,
    /// Who opened it, by name; none where no task has it.
    pub author: Option<String>,
}

impl fmt::Display for Crowded {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let OpenPull { pr, title, .. } = &self.nearest;
        let (repo, done, most) = (&pr.repo, self.done, self.most);
        write!(
            f,
            "{repo} has {done} open requests that are ready or finished, and at most {most} may be. Yours goes into another: \
             nearest is {pr} ({title})"
        )?;
        if let Some(author) = &self.author {
            write!(f, ", {author}'s")?;
        }
        match self.shared.as_slice() {
            [] => f.write_str(", which changes no file of yours")?,
            [one] => write!(f, ", which changes {one} too")?,
            [one, rest @ ..] => write!(f, ", which changes {one} and {} more of your files", rest.len())?,
        }
        write!(
            f,
            ". `co pr join {pr}`, from the folder of your branch, puts your commits onto its branch and tells its author. \
             What is not finished stays on your branch, without a request. One that mends a gap or a standstill, a version, or a file that the manager alone pushes stands alone: say why \
             in a line of its text, `{ALONE} <why>`"
        )
    }
}

impl<S: AsRef<ReadStore>> Company<'_, S> {
    /// Why `change` goes into another of `open`, the open pull requests of its repository, in place of being opened or
    /// going to its reviewers: `most` others are ready, or finished drafts. None for one that stands alone, and where each of the others does.
    pub fn crowded(
        &self,
        change: &Change<'_>,
        open: &[OpenPull],
        most: usize,
    ) -> Result<Option<Crowded>, CompanyError> {
        let own = change.own.map(|own| &own.pr);
        let others: Vec<&OpenPull> = open.iter().filter(|one| !one.fork && Some(&one.pr) != own).collect();
        let now = self.store.as_ref().now();
        let done = others.iter().filter(|one| one.done(now)).count();
        if done < most || change.alone() {
            return Ok(None);
        }
        let joinable: Vec<&OpenPull> = others.into_iter().filter(|one| !one.change().alone()).collect();
        let Some(nearest) = change.nearest(&joinable) else {
            return Ok(None);
        };
        Ok(Some(Crowded {
            done,
            most,
            shared: change.shares(nearest).into_iter().map(str::to_owned).collect(),
            author: self.author_of(&nearest.pr)?.map(|(_, name)| name),
            nearest: nearest.clone(),
        }))
    }

    /// Whether the caller is on an open task that works in `repo`.
    pub fn works_in(&self, repo: &str) -> Result<bool, CompanyError> {
        let listing = self.store.as_ref().tasks()?;
        let named = |task: &Task| task.repos.iter().any(|one| one.eq_ignore_ascii_case(repo));
        let mine = |task: &Task| task.open() && task.member_of(&self.session).is_some() && named(task);
        Ok(listing.tasks.iter().any(|task| mine(task)))
    }

    /// The member that linked `pr` to an open task, by session and name.
    pub fn author_of(&self, pr: &PullRequestRef) -> Result<Option<(String, String)>, CompanyError> {
        let listing = self.store.as_ref().tasks()?;
        let open = listing.tasks.iter().filter(|task| task.open());
        Ok(open
            .filter_map(|task| {
                let member = task.self_reviewer(pr)?;
                let name = task.names.get(member).map_or(member, String::as_str);
                Some((member.to_owned(), name.to_owned()))
            })
            .next())
    }
}
