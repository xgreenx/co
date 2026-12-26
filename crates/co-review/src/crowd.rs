//! The open pull requests of a repository, as one more is to go to its reviewers: whether as many did as may, and which
//! lies nearest to a change.

use std::cmp::Reverse;
use std::collections::BTreeSet;
use std::fmt;

use co_core::PullRequestRef;
use co_github::{MainRow, OpenPull};
use co_store::store::ReadStore;
use co_store::task::Tasks as _;

use crate::company::{Company, CompanyError};

/// How the text of a pull request begins the line that says why it is joined with no other.
const ALONE: &str = "Alone:";

/// A change that is to be reviewed.
#[derive(Clone, Copy, Debug)]
pub struct Change<'a> {
    /// Its pull request, where one is open.
    pub own: Option<&'a OpenPull>,
    /// The paths it changes.
    pub files: &'a [String],
    /// The text of its pull request.
    pub text: &'a str,
}

impl Change<'_> {
    /// Whether its text says why it stands alone.
    fn alone(&self) -> bool {
        let why = |line: &str| {
            line.trim()
                .strip_prefix(ALONE)
                .is_some_and(|why| !why.trim().is_empty())
        };
        self.text.lines().any(why)
    }

    /// The paths of `other` that it changes too.
    fn shares<'o>(&self, other: &'o OpenPull) -> Vec<&'o str> {
        let own = |path: &&String| self.files.contains(path);
        other.files.iter().filter(own).map(String::as_str).collect()
    }

    /// How many of its folders `other` changes files in.
    fn folders(&self, other: &OpenPull) -> usize {
        let of = |files: &[String]| -> BTreeSet<String> {
            let folder = |path: &String| path.rsplit_once('/').map(|(folder, _)| folder.to_owned());
            files.iter().filter_map(folder).collect()
        };
        of(self.files).intersection(&of(&other.files)).count()
    }

    /// The one of `others` that it is best joined with: the one that shares the most files, then the most folders, one
    /// that is ready before a draft, the oldest first.
    fn nearest<'o>(&self, others: &[&'o OpenPull]) -> Option<&'o OpenPull> {
        others.iter().copied().max_by_key(|one| {
            (
                self.shares(one).len(),
                self.folders(one),
                !one.draft,
                Reverse(one.opened),
            )
        })
    }
}

/// Why no further pull request goes to its reviewers: its repository has as many there as it may have.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Crowded {
    /// How many are ready, without those of forks.
    pub ready: usize,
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
        let (repo, ready, most) = (&pr.repo, self.ready, self.most);
        write!(
            f,
            "{repo} has {ready} open requests that are ready, and at most {most} may be. Yours goes into another: nearest \
             is {pr} ({title})"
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
             A draft may wait until one of them merged. One that mends a gap or a standstill, a version, or a file that the manager alone pushes stands alone: say why \
             in a line of its text, `{ALONE} <why>`"
        )
    }
}

impl<S: AsRef<ReadStore>> Company<'_, S> {
    /// Why `change` goes into another of `open`, the open pull requests of its repository, in place of its reviewers: as
    /// many others as `most` are ready. None for one that stands alone.
    pub fn crowded(
        &self,
        change: &Change<'_>,
        open: &[OpenPull],
        most: usize,
    ) -> Result<Option<Crowded>, CompanyError> {
        let own = change.own.map(|own| &own.pr);
        let others: Vec<&OpenPull> = open.iter().filter(|one| !one.fork && Some(&one.pr) != own).collect();
        let ready = others.iter().filter(|one| !one.draft).count();
        if ready < most || change.alone() {
            return Ok(None);
        }
        let Some(nearest) = change.nearest(&others) else {
            return Ok(None);
        };
        Ok(Some(Crowded {
            ready,
            most,
            shared: change.shares(nearest).into_iter().map(str::to_owned).collect(),
            author: self.author_of(&nearest.pr)?.map(|(_, name)| name),
            nearest: nearest.clone(),
        }))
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

/// How the ready pull requests of a repository are kept few.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Few {
    /// The branch they merge into.
    pub base: String,
    /// How many of them are ready at most.
    pub most: usize,
}

impl Few {
    /// For the repository `repo`, by its row of `rows`.
    pub fn of(rows: &[MainRow], repo: &str) -> Few {
        let row = rows.iter().find(|row| row.repo.as_str().eq_ignore_ascii_case(repo));
        Few {
            base: row.map_or_else(|| "main".to_owned(), |row| row.branch.clone()),
            most: row.map_or(MainRow::most_ready(), |row| row.most_ready),
        }
    }
}
