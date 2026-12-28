//! The names of changes as a stored record holds them.

use std::{
    borrow::Cow,
    collections::{
        BTreeMap,
        BTreeSet,
    },
    mem,
    sync::Arc,
};

use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    ChangeId,
    ChangeName,
    PullRequestRef,
    PushRef,
    ReleaseRef,
    Subject,
};

/// Knows which pull request shows which numbered change.
pub trait Shows {
    /// The number of the change that `link` shows.
    fn number_of(&self, link: &PullRequestRef) -> Option<ChangeId>;
    /// The pull request that shows the change `number`.
    fn link_of_number(&self, number: ChangeId) -> Option<&PullRequestRef>;
}

impl<T: Shows> Shows for Arc<T> {
    fn number_of(&self, link: &PullRequestRef) -> Option<ChangeId> {
        T::number_of(self, link)
    }

    fn link_of_number(&self, number: ChangeId) -> Option<&PullRequestRef> {
        T::link_of_number(self, number)
    }
}

/// A name that a record holds. The same change has a number and, once a pull request shows it, a link, and the record
/// holds the one it was written with. So it is compared, matched and shown only as [`Stored::of`] gives it, by whoever
/// knows both:
///
/// ```compile_fail
/// # use co_core::{PrLinked, PullRequestRef};
/// fn links(linked: &PrLinked, pr: &PullRequestRef) -> bool {
///     linked.url.pull_request() == Some(pr)
/// }
/// ```
///
/// ```compile_fail
/// # use co_core::PrLinked;
/// fn same(one: &PrLinked, other: &PrLinked) -> bool {
///     one.url == other.url
/// }
/// ```
///
/// ```
/// # use co_core::{PrLinked, PullRequestRef, Shows};
/// fn links(linked: &PrLinked, pr: &PullRequestRef, task: &impl Shows) -> bool {
///     linked.url.of(task).link() == Some(pr)
/// }
/// ```
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Stored<N>(N);

/// What a stored name names, by whoever knows its second name.
#[derive(Clone, Copy, Debug)]
pub struct Opened<'n, N, S> {
    held: &'n N,
    by: &'n S,
}

#[expect(
    private_bounds,
    reason = "a name of a change is one of two kinds, and no other crate adds one"
)]
impl<'n, N: Names, S: Shows> Opened<'n, N, S> {
    /// The name that every table goes by: the number of a change that has one, else the name as it was written.
    pub fn first(&self) -> Cow<'n, N> {
        let number = self.held.link().and_then(|link| self.by.number_of(link));
        number.map_or(Cow::Borrowed(self.held), |number| {
            Cow::Owned(N::numbered(number))
        })
    }

    /// The pull request that it is or that shows it.
    pub fn link(&self) -> Option<&'n PullRequestRef> {
        let shown = || self.by.link_of_number(self.held.number()?);
        self.held.link().or_else(shown)
    }
}

/// A name of a change, or of something else that has one name alone.
trait Names: Clone {
    /// The pull request that it is.
    fn link(&self) -> Option<&PullRequestRef>;
    /// The number that it is.
    fn number(&self) -> Option<ChangeId>;
    /// The change `number`, by this kind of name.
    fn numbered(number: ChangeId) -> Self;
}

impl Names for ChangeName {
    fn link(&self) -> Option<&PullRequestRef> {
        self.pull_request()
    }

    fn number(&self) -> Option<ChangeId> {
        match self {
            ChangeName::Number(number) => Some(*number),
            ChangeName::PullRequest(_) => None,
        }
    }

    fn numbered(number: ChangeId) -> ChangeName {
        number.into()
    }
}

impl Names for Subject {
    fn link(&self) -> Option<&PullRequestRef> {
        self.pull_request()
    }

    fn number(&self) -> Option<ChangeId> {
        match self {
            Subject::Change(number) => Some(*number),
            Subject::PullRequest(_)
            | Subject::Release(_)
            | Subject::Push(_)
            | Subject::Route => None,
        }
    }

    fn numbered(number: ChangeId) -> Subject {
        Subject::Change(number)
    }
}

fn by_number<N: Names>(
    name: &mut N,
    number_of: &impl Fn(&PullRequestRef) -> Option<ChangeId>,
) {
    if let Some(number) = name.link().and_then(number_of) {
        *name = N::numbered(number);
    }
}

impl Stored<ChangeName> {
    /// What it names, as `by` knows it.
    pub fn of<'n, S: Shows>(&'n self, by: &'n S) -> Opened<'n, ChangeName, S> {
        Opened { held: &self.0, by }
    }

    pub(crate) fn by_number(
        &mut self,
        number_of: &impl Fn(&PullRequestRef) -> Option<ChangeId>,
    ) {
        by_number(&mut self.0, number_of);
    }
}

impl Stored<Subject> {
    /// What it names, as `by` knows it.
    pub fn of<'n, S: Shows>(&'n self, by: &'n S) -> Opened<'n, Subject, S> {
        Opened { held: &self.0, by }
    }

    pub(crate) fn by_number(
        &mut self,
        number_of: &impl Fn(&PullRequestRef) -> Option<ChangeId>,
    ) {
        by_number(&mut self.0, number_of);
    }
}

impl Stored<Subject> {
    /// The push that it is, which has this one name.
    pub fn push(&self) -> Option<&PushRef> {
        match &self.0 {
            Subject::Push(push) => Some(push),
            Subject::PullRequest(_)
            | Subject::Change(_)
            | Subject::Release(_)
            | Subject::Route => None,
        }
    }
}

impl Stored<Subject> {
    /// The release that it is, which has this one name.
    pub fn release(&self) -> Option<&ReleaseRef> {
        match &self.0 {
            Subject::Release(release) => Some(release),
            Subject::PullRequest(_)
            | Subject::Change(_)
            | Subject::Push(_)
            | Subject::Route => None,
        }
    }
}

impl Stored<BTreeSet<ChangeName>> {
    /// What each names, as `by` knows it.
    pub fn of<'n, S: Shows>(
        &'n self,
        by: &'n S,
    ) -> impl Iterator<Item = Opened<'n, ChangeName, S>> {
        self.0.iter().map(move |held| Opened { held, by })
    }

    pub(crate) fn by_number(
        &mut self,
        number_of: &impl Fn(&PullRequestRef) -> Option<ChangeId>,
    ) {
        let named = mem::take(&mut self.0).into_iter().map(|mut name| {
            by_number(&mut name, number_of);
            name
        });
        self.0 = named.collect();
    }
}

impl Stored<BTreeMap<ChangeName, String>> {
    /// What each names, as `by` knows it, with what is told of it.
    pub fn of<'n, S: Shows>(
        &'n self,
        by: &'n S,
    ) -> impl Iterator<Item = (Opened<'n, ChangeName, S>, &'n str)> {
        self.0
            .iter()
            .map(move |(held, told)| (Opened { held, by }, told.as_str()))
    }

    /// Whether it holds none.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(crate) fn by_number(
        &mut self,
        number_of: &impl Fn(&PullRequestRef) -> Option<ChangeId>,
    ) {
        let named = mem::take(&mut self.0).into_iter().map(|(mut name, told)| {
            by_number(&mut name, number_of);
            (name, told)
        });
        self.0 = named.collect();
    }
}

impl<N: Default> Default for Stored<N> {
    fn default() -> Stored<N> {
        Stored(N::default())
    }
}

impl<N> From<N> for Stored<N> {
    fn from(name: N) -> Stored<N> {
        Stored(name)
    }
}

impl From<PullRequestRef> for Stored<ChangeName> {
    fn from(link: PullRequestRef) -> Stored<ChangeName> {
        Stored(link.into())
    }
}

impl From<ChangeId> for Stored<ChangeName> {
    fn from(number: ChangeId) -> Stored<ChangeName> {
        Stored(number.into())
    }
}

impl From<&PullRequestRef> for Stored<Subject> {
    fn from(link: &PullRequestRef) -> Stored<Subject> {
        Stored(link.into())
    }
}

impl From<PullRequestRef> for Stored<Subject> {
    fn from(link: PullRequestRef) -> Stored<Subject> {
        Stored(Subject::PullRequest(link))
    }
}
