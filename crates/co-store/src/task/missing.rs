//! The reviews a pull request still needs, counted one way for its merge and for the notice of approved
//! requests.

use std::{
    error::Error,
    iter,
};

use co_core::{
    Config,
    Decision,
    GateName,
    Group,
    MANAGER,
    MergeTable,
    NamesChange,
    PullRequestRef,
    Repo,
    Sha,
    Verdict,
};
use co_github::{
    CarryError,
    FileDiff,
    GitHub,
    GitHubError,
};
use thiserror::Error as Thrown;

use super::{
    Carries,
    Cast,
    Facts,
    Task,
    Turns,
};

/// Why it is not known which reviews a pull request lacks.
#[derive(Debug, Thrown)]
pub enum MissingError<E: Error + 'static = CarryError> {
    /// The carry did not tell which earlier verdicts count.
    #[error(transparent)]
    Carry(E),
    /// GitHub did not tell the files.
    #[error(transparent)]
    GitHub(#[from] GitHubError),
}

impl From<CarryError> for MissingError {
    fn from(error: CarryError) -> MissingError {
        MissingError::Carry(error)
    }
}

/// What tells the files a pull request changes: GitHub, or what was kept of it.
pub trait ChangedPaths {
    /// Each path of `pr`, a renamed file's old one too. None where GitHub's list of its files may be cut short.
    fn paths(&self, pr: &PullRequestRef) -> Result<Option<Vec<String>>, GitHubError>;
}

impl<G: GitHub> ChangedPaths for G {
    fn paths(&self, pr: &PullRequestRef) -> Result<Option<Vec<String>>, GitHubError> {
        let files = self.whole_files(pr)?;
        Ok(files.as_deref().map(FileDiff::all_paths))
    }
}

/// Whether a pull request's author may stand for the reviews each one needs, and what tells which those are.
#[derive(Clone, Copy, Debug)]
pub struct OwnChecks<'a, F> {
    /// The tables.
    pub config: &'a Config,
    /// What tells the files it changes.
    pub files: &'a F,
    /// Whether the merge table lets its tasks do so ([`OwnChecks::allowed`]).
    pub allowed: bool,
    /// Whether it is merged: it needed what its reviews wrote down, whatever the settings ask for since.
    pub is_merged: bool,
}

impl<F> OwnChecks<'_, F> {
    /// Whether `table` lets the author of `pr` stand for them: every task of `links`, those that link it, is open and
    /// named there.
    pub fn allowed<'t>(
        table: &MergeTable,
        pr: &PullRequestRef,
        links: impl IntoIterator<Item = &'t Task>,
    ) -> bool {
        let mut links = links.into_iter().peekable();
        links.peek().is_some()
            && links.all(|task| task.open() && table.on_own_checks(&pr.repo, &task.id))
    }
}

impl Task {
    /// The groups that `change` of `repo`, which changes `paths`, needs to merge: by the settings `config` and by the tags as
    /// both stand now. A merge takes no manager's verdict.
    pub(crate) fn needs(
        &self,
        config: &Config,
        (change, repo): (&impl NamesChange, &Repo),
        paths: &[String],
    ) -> Vec<Group> {
        let tags: Vec<Group> = self.tagged_groups(change).into_iter().cloned().collect();
        let mut groups = config.required(repo, paths, GateName::Merge, &tags);
        groups.retain(|group| *group != [MANAGER]);
        groups
    }
}

impl<'a, F: ChangedPaths> OwnChecks<'a, F> {
    /// What is known of `pr`, which changes `paths`; none where GitHub's list of them may be cut short.
    pub fn facts<'f>(
        &self,
        pr: &'f PullRequestRef,
        paths: Option<&'f [String]>,
    ) -> Facts<'f>
    where
        'a: 'f,
    {
        Facts {
            config: self.config,
            repo: &pr.repo,
            paths,
            own: self.allowed,
            is_merged: self.is_merged,
        }
    }

    /// The `missing` groups of `pr` in `task`, those a path of it or a tag asks for before those every PR needs.
    pub fn asked_first(
        &self,
        pr: &PullRequestRef,
        task: &Task,
        mut missing: Vec<Group>,
    ) -> Result<Vec<Group>, GitHubError> {
        if missing.len() > 1 {
            let paths = self.files.paths(pr)?;
            let facts = self.facts(pr, paths.as_deref());
            let every = facts.whatever_it_changes(task, pr);
            missing.sort_by_key(|group| every.contains(&group));
        }
        Ok(missing)
    }
}

impl<C: Carries + ?Sized, N> Turns<'_, '_, C, N> {
    /// The review groups `pr` needs that no approve counted at `sha` meets, by [`Task::needed`]. None while no
    /// approve counts there, or none was given that names a group, or that was given on the push that the request was opened
    /// from. Where `own` allows it, the author's approve meets the groups every PR needs, but for those a path it changes or a
    /// tag asks for too. None too where its files are not all known and nothing was written down; and where the settings ask
    /// for no review, until somebody else than its author approves. A version that was tried there lacks none, while the
    /// settings take one without reviews.
    pub fn missing<F: ChangedPaths>(
        &mut self,
        pr: &PullRequestRef,
        sha: &Sha,
        own: &OwnChecks<'_, F>,
    ) -> Result<Option<Vec<Group>>, MissingError<C::Error>> {
        let subject = pr.into();
        let task = self.task;
        let table = &own.config.approvals.merge;
        if task.version_tried(pr, Some(sha)).is_some()
            && table.takes_tried_versions(&pr.repo)
        {
            return Ok(Some(Vec::new()));
        }
        let thread = task.thread(&subject);
        let ballots = self
            .ballots(&subject, Some(sha), None)
            .map_err(MissingError::Carry)?;
        let approves = || {
            let ballots = ballots.everyones().rev();
            ballots.filter(|(_, verdict)| verdict.decision == Decision::Approve)
        };
        let recorded = iter::once(Some(sha))
            .chain(approves().map(|(_, verdict)| verdict.sha.as_ref()))
            .map(|sha| task.required_at(&subject, &thread, sha))
            .find(|recorded| !recorded.is_empty());
        let of_push = || approves().any(|(_, verdict)| verdict.subject.push().is_some());
        if recorded.is_none() && !of_push() {
            return Ok(None);
        }
        let recorded = recorded.unwrap_or_default();
        // What a merged one needed was written down, so its files tell nothing more.
        let paths = match own.is_merged && !recorded.is_empty() && !own.allowed {
            true => None,
            false => own.files.paths(pr)?,
        };
        // One of its files may ask for a review that nobody wrote down.
        if paths.is_none() && recorded.is_empty() {
            return Ok(None);
        }
        let facts = own.facts(pr, paths.as_deref());
        let needed = task.needed((pr, Some(sha)), recorded, Some(facts));
        let reviews = self.reviews(pr, Some(sha)).map_err(MissingError::Carry)?;
        let approved = |given: &&Verdict| given.decision == Decision::Approve;
        if needed.groups().is_empty() && !reviews.values().any(approved) {
            return Ok(None);
        }
        // What its author said as a peer, before it was theirs, stands for no review.
        let word = self.own(pr, Some(sha)).map_err(MissingError::Carry)?;
        let reviews = Cast(reviews.into_values().collect());
        let approves = word.is_some_and(|word| word.decision == Decision::Approve);
        let due = match approves {
            true => needed.of_others(),
            false => needed.groups().to_vec(),
        };
        Ok(Some(reviews.unmet(&due, &[])))
    }
}
