//! Where two commits part, kept from the first time that git told it.

use std::{
    num::NonZeroUsize,
    sync::Mutex,
};

use co_core::{
    FileStamp,
    Repo,
    Sha,
    Whole as _,
};
use lru::LruCache;

/// How many answers of a kind on two commits are kept: a few pairs for each open request there is.
pub(crate) const KEPT: NonZeroUsize = NonZeroUsize::new(2048).expect("not zero");

/// The last commit that two commits of a repository both hold, by the three: it never changes. The one asked for longest
/// ago goes first.
#[derive(Debug)]
pub struct Forks(Mutex<LruCache<(Repo, Sha, Sha), Told>>);

/// What a copy told of two commits.
#[derive(Clone, Debug)]
struct Told {
    fork: Sha,
    /// When the copy was made that told it, and so held both commits.
    by: Option<FileStamp>,
}

impl Default for Forks {
    fn default() -> Forks {
        Forks(Mutex::new(LruCache::new(KEPT)))
    }
}

impl Forks {
    /// Where the head of `pair` left its base in `repo`; none where nobody asked yet.
    pub(crate) fn of(&self, repo: &Repo, pair: (&Sha, &Sha)) -> Option<Sha> {
        self.told(repo, pair).map(|told| told.fork)
    }

    /// The same, told by the copy that was made at `made`: a copy made anew may lack the two.
    pub(crate) fn told_by(
        &self,
        made: &FileStamp,
        repo: &Repo,
        pair: (&Sha, &Sha),
    ) -> Option<Sha> {
        let told = self.told(repo, pair)?;
        (told.by.as_ref() == Some(made)).then_some(told.fork)
    }

    /// Keeps `fork` as what the copy made at `by` told of `pair`.
    pub(crate) fn keep(
        &self,
        repo: &Repo,
        (base, head): (&Sha, &Sha),
        (fork, by): (&Sha, Option<FileStamp>),
    ) {
        let fork = fork.clone();
        self.0.lock().whole().put(
            (repo.clone(), base.clone(), head.clone()),
            Told { fork, by },
        );
    }

    fn told(&self, repo: &Repo, (base, head): (&Sha, &Sha)) -> Option<Told> {
        let pair = (repo.clone(), base.clone(), head.clone());
        self.0.lock().whole().get(&pair).cloned()
    }
}
