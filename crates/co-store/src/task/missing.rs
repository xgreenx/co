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
    /// both stand now. Its merge and the call of its reviewers go by this one list. A merge takes no manager's verdict.
    pub fn needs(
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

impl<F: ChangedPaths> OwnChecks<'_, F> {
    /// The groups `pr` of `task` needs whatever it changes, without those a path of it, a pinned line's file among them,
    /// or a tag asks for. None where GitHub's list of its files may be cut short.
    fn whatever_it_changes(
        &self,
        pr: &PullRequestRef,
        task: &Task,
    ) -> Result<Option<Vec<&Group>>, GitHubError> {
        let Some(paths) = self.files.paths(pr)? else {
            return Ok(None);
        };
        let pins = self.config.approvals.merge.pins.iter();
        let pinned = pins.filter(|pin| pin.repo == pr.repo && paths.contains(&pin.path));
        let mut asked = task.tagged_groups(pr);
        asked.extend(pinned.map(|pin| &pin.requires));
        Ok(Some(
            self.config.whatever_it_changes(&pr.repo, &paths, &asked),
        ))
    }

    /// The groups that `pr` of `task` needs, by [`Task::needs`]; `recorded`, which its reviews wrote down, where it is merged,
    /// where GitHub's list of its files may be cut short, and for a change of a file with a pinned line alone, whose reviews
    /// judged the line.
    fn required(
        &self,
        pr: &PullRequestRef,
        task: &Task,
        recorded: Vec<Group>,
    ) -> Result<Vec<Group>, GitHubError> {
        if self.is_merged && !recorded.is_empty() {
            return Ok(recorded);
        }
        let Some(paths) = self.files.paths(pr)? else {
            return Ok(recorded);
        };
        let mut pins = self.config.approvals.merge.pins.iter();
        let is_pinned = pins.any(|pin| pin.repo == pr.repo && *paths == [&*pin.path]);
        Ok(match is_pinned && !recorded.is_empty() {
            true => recorded,
            false => task.needs(self.config, (pr, &pr.repo), &paths),
        })
    }

    /// The `missing` groups of `pr` in `task`, those a path of it or a tag asks for before those every PR needs.
    pub fn asked_first(
        &self,
        pr: &PullRequestRef,
        task: &Task,
        mut missing: Vec<Group>,
    ) -> Result<Vec<Group>, GitHubError> {
        if missing.len() > 1
            && let Some(every) = self.whatever_it_changes(pr, task)?
        {
            missing.sort_by_key(|group| every.contains(&group));
        }
        Ok(missing)
    }
}

impl<C: Carries + ?Sized> Turns<'_, '_, C> {
    /// The review groups `pr` needs that no approve counted at `sha` meets, by the settings and the tags of now. None while no
    /// approve counts there, or none was given that names a group, or that was given on the push that the request was opened
    /// from. Where `own` allows it, the author's approve meets
    /// the groups every PR needs, but for those a path it changes or a tag asks for too.
    pub fn missing<F: ChangedPaths>(
        &mut self,
        pr: &PullRequestRef,
        sha: &Sha,
        own: &OwnChecks<'_, F>,
    ) -> Result<Option<Vec<Group>>, MissingError<C::Error>> {
        let subject = pr.into();
        let task = self.task;
        let thread = task.thread(&subject);
        let ballots = self
            .ballots(&subject, Some(sha), None)
            .map_err(MissingError::Carry)?;
        let approves = || {
            let ballots = ballots.everyones().rev();
            ballots.filter(|(_, verdict)| verdict.decision == Decision::Approve)
        };
        let required = iter::once(Some(sha))
            .chain(approves().map(|(_, verdict)| verdict.sha.as_ref()))
            .map(|sha| task.required_at(&subject, &thread, sha))
            .find(|required| !required.is_empty());
        let of_push = || approves().any(|(_, verdict)| verdict.subject.push().is_some());
        let required = match required {
            None if !of_push() => Vec::new(),
            recorded => own.required(pr, task, recorded.unwrap_or_default())?,
        };
        if required.is_empty() {
            return Ok(None);
        }
        let reviews = self.reviews(pr, Some(sha)).map_err(MissingError::Carry)?;
        let reviews = Cast(reviews.into_values().collect());
        let mut missing = reviews.unmet(&required, &[]);
        if !own.allowed || missing.is_empty() {
            return Ok(Some(missing));
        }
        // What its author said as a peer, before it was theirs, stands for no review.
        let word = self.own(pr, Some(sha)).map_err(MissingError::Carry)?;
        if word.is_none_or(|word| word.decision != Decision::Approve) {
            return Ok(Some(missing));
        }
        if let Some(met) = own.whatever_it_changes(pr, task)? {
            missing.retain(|group| !met.contains(&group));
        }
        Ok(Some(missing))
    }
}
