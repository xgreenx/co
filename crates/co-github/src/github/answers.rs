//! What a read of many pull requests answers: each one read, not shown by GitHub, or not read.

use std::{
    collections::BTreeSet,
    fmt,
    sync::Arc,
};

use co_core::PullRequestRef;
use serde::{
    Deserialize,
    Serialize,
};

use crate::github::{
    ByPr,
    Result,
    error::{
        Cause,
        GitHubError,
    },
};

/// An answer for each pull request asked about: what GitHub told of it, or why it was not read. GitHub does not show one
/// that is in neither.
///
/// It gives what it holds by [`Answers::whole`] or [`Answers::apart`] alone, so that nobody takes one that was not read
/// for one that is gone.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Answers<T> {
    told: ByPr<T>,
    unread: Unread,
}

impl<T> Answers<T> {
    /// Those `told`, beside those `unread`.
    pub fn new(told: ByPr<T>, unread: Unread) -> Answers<T> {
        Answers { told, unread }
    }

    /// What `read` answered on `asked`; none of them is read where it failed.
    pub fn of(read: Result<Answers<T>>, asked: &[PullRequestRef]) -> Answers<T> {
        read.unwrap_or_else(|error| Answers::new(ByPr::new(), Unread::all(asked, error)))
    }

    /// What `read` answered on `asked`; none of them is read where a limit is used up. Any other failure stays one.
    pub fn past_limit(
        read: Result<Answers<T>>,
        asked: &[PullRequestRef],
    ) -> Result<Answers<T>> {
        match read {
            Err(error) if !error.limited() => Err(error),
            read => Ok(Answers::of(read, asked)),
        }
    }

    /// What was told; the error of one that was not read, where there is one: for who can do nothing with a part.
    pub fn whole(self) -> Result<ByPr<T>> {
        match self.unread.0.into_values().next() {
            Some(error) => Err(GitHubError::Kept(error)),
            None => Ok(self.told),
        }
    }

    /// What was told, and what was not read.
    pub fn apart(self) -> (ByPr<T>, Unread) {
        (self.told, self.unread)
    }

    /// The same with `read` made of each answer, but for those it makes nothing of, which GitHub then does not show.
    pub fn map<U>(
        self,
        mut read: impl FnMut(&PullRequestRef, T) -> Option<U>,
    ) -> Answers<U> {
        let told = self.told.into_iter();
        Answers {
            told: told
                .filter_map(|(pr, one)| Some((pr.clone(), read(&pr, one)?)))
                .collect(),
            unread: self.unread,
        }
    }
}

impl<T> From<ByPr<T>> for Answers<T> {
    /// A read that lacks none.
    fn from(told: ByPr<T>) -> Self {
        Answers::new(told, Unread::default())
    }
}

/// The pull requests that a read of many did not read, such as those of an account whose limit is used up, each with why.
/// Another process hears each [`Cause`].
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(from = "ByPr<Cause>", into = "ByPr<Cause>")]
pub struct Unread(ByPr<Arc<GitHubError>>);

impl Unread {
    /// Each of `prs`, for `error`.
    pub fn all(prs: &[PullRequestRef], error: GitHubError) -> Unread {
        let error = Arc::new(error);
        Unread(
            prs.iter()
                .map(|pr| (pr.clone(), Arc::clone(&error)))
                .collect(),
        )
    }

    /// Whether everything was read.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Why `pr` was not read; none where it was, or was not asked about.
    pub fn why(&self, pr: &PullRequestRef) -> Option<&Arc<GitHubError>> {
        self.0.get(pr)
    }

    /// Why the first was not read that neither waits for its turn nor for a limit that is used up.
    pub fn fault(&self) -> Option<&GitHubError> {
        let mut errors = self.0.values().map(|error| &**error);
        errors.find(|error| !error.limited() && !matches!(error, GitHubError::Unasked))
    }

    /// Those it holds.
    pub fn prs(&self) -> impl Iterator<Item = &PullRequestRef> {
        self.0.keys()
    }

    /// Takes out those that take the owner's login, which this process does not use.
    pub(crate) fn take_closed(&mut self) -> Vec<PullRequestRef> {
        let closed = self.0.extract_if(.., |_, error| error.closed());
        closed.map(|(pr, _)| pr).collect()
    }

    /// Takes in `other`.
    pub fn extend(&mut self, other: Unread) {
        self.0.extend(other.0);
    }
}

impl From<Unread> for ByPr<Cause> {
    fn from(unread: Unread) -> Self {
        let causes = unread.0.into_iter();
        causes
            .map(|(pr, error)| (pr, Cause::from(&*error)))
            .collect()
    }
}

impl From<ByPr<Cause>> for Unread {
    fn from(causes: ByPr<Cause>) -> Self {
        let causes = causes.into_iter();
        Unread(
            causes
                .map(|(pr, cause)| (pr, Arc::new(GitHubError::Told(cause))))
                .collect(),
        )
    }
}

impl fmt::Display for Unread {
    /// Why, once for each repository.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut said = BTreeSet::new();
        for (pr, error) in self.0.iter().filter(|(pr, _)| said.insert(&pr.repo)) {
            writeln!(f, "requests of {} were not read: {error}", pr.repo)?;
        }
        Ok(())
    }
}
