//! The reviews a pull request still needs, counted one way for its merge and for the notice of approved
//! requests.

use std::iter;

use co_core::{Config, Decision, Group, MergeTable, PullRequestRef};
use co_github::{CarryError, GitHub, GitHubError};
use thiserror::Error;

use super::{Carries, Cast, Task, Turns};

/// Why it is not known which reviews a pull request lacks.
#[derive(Debug, Error)]
pub enum MissingError {
    /// GitHub did not tell which earlier verdicts count.
    #[error(transparent)]
    Carry(#[from] CarryError),
    /// GitHub did not tell the files.
    #[error(transparent)]
    GitHub(#[from] GitHubError),
}

/// Whether a pull request's author may stand for the reviews each one needs, and what tells which those are.
#[derive(Clone, Copy, Debug)]
pub struct OwnChecks<'a, G> {
    /// The tables.
    pub config: &'a Config,
    /// What tells the files it changes.
    pub github: &'a G,
    /// Whether the merge table lets its tasks do so ([`OwnChecks::allowed`]).
    pub allowed: bool,
}

impl<G> OwnChecks<'_, G> {
    /// Whether `table` lets the author of `pr` stand for them: every task of `links`, those that link it, is open and
    /// named there.
    pub fn allowed<'t>(table: &MergeTable, pr: &PullRequestRef, links: impl IntoIterator<Item = &'t Task>) -> bool {
        let mut links = links.into_iter().peekable();
        links.peek().is_some() && links.all(|task| task.open() && table.on_own_checks(&pr.repo, &task.id))
    }
}

impl<C: Carries<Error = CarryError> + ?Sized> Turns<'_, '_, C> {
    /// The review groups `pr` needs that no approve counted at `sha` meets: those recorded there, else those recorded
    /// where the last approve counted there was given, since a merge of the base records none. None while no approve
    /// counts there or none names a group. Where `own` allows it, the author's approve meets the groups every PR
    /// needs, but for those a path it changes or a tag asks for too.
    pub fn missing<G: GitHub>(
        &mut self,
        pr: &PullRequestRef,
        sha: &str,
        own: &OwnChecks<'_, G>,
    ) -> Result<Option<Vec<Group>>, MissingError> {
        let url = pr.to_string();
        let task = self.task;
        let thread = task.thread(&url);
        let ballots = self.ballots(&url, Some(sha), None)?;
        let approves = || {
            let ballots = ballots.iter().rev();
            ballots.filter(|(_, verdict)| verdict.decision == Decision::Approve)
        };
        let required = iter::once(Some(sha))
            .chain(approves().map(|(_, verdict)| verdict.sha.as_deref()))
            .map(|sha| task.required_at(&url, &thread, sha))
            .find(|required| !required.is_empty());
        let Some(required) = required else { return Ok(None) };
        let reviews = Cast(self.reviews(&url, Some(sha))?.into_values().collect());
        let mut missing = reviews.unmet(&required, &[]);
        let author = task.self_reviewer(&url);
        let stands = own.allowed && approves().any(|((member, _), _)| Some(*member) == author);
        if !stands || missing.is_empty() {
            return Ok(Some(missing));
        }
        let files = match own.github.pr_files(pr) {
            // A list that may be cut short names not every path.
            Err(GitHubError::Capped { .. }) => return Ok(Some(missing)),
            read => read?,
        };
        let paths = files
            .into_iter()
            .flat_map(|file| iter::once(file.filename).chain(file.previous_filename));
        let paths: Vec<String> = paths.collect();
        let met = own
            .config
            .whatever_it_changes(&pr.repo, &paths, &task.tagged_groups(&url));
        missing.retain(|group| !met.contains(&group));
        Ok(Some(missing))
    }
}
