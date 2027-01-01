//! Where two commits part, kept from the first time that git told it.

use std::{
    collections::HashMap,
    num::NonZeroUsize,
    sync::{
        Arc,
        Mutex,
    },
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

/// Two commits of a repository.
pub(crate) type Pair = (Repo, Sha, Sha);

/// The last commit that two commits of a repository both hold, by the three: it never changes. The one asked for longest
/// ago goes first.
#[derive(Debug)]
pub struct Forks {
    told: Mutex<LruCache<Pair, Told>>,
    turns: Turns,
}

/// What git told of two commits.
#[derive(Clone, Debug)]
struct Told {
    fork: Sha,
    /// When the copy was made that told it last, and so held both commits.
    by: Option<FileStamp>,
}

impl Default for Forks {
    fn default() -> Forks {
        Forks {
            told: Mutex::new(LruCache::new(KEPT)),
            turns: Turns::default(),
        }
    }
}

impl Forks {
    /// Where the head of `pair` left its base in `repo`; none where nobody asked yet.
    pub(crate) fn of(&self, repo: &Repo, pair: (&Sha, &Sha)) -> Option<Sha> {
        self.told(repo, pair).map(|told| told.fork)
    }

    /// The same, told by the copy that was made at `made`: another one, or one made anew, may lack the two.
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
        let told = Told {
            fork: fork.clone(),
            by,
        };
        let pair = (repo.clone(), base.clone(), head.clone());
        self.told.lock().whole().put(pair, told);
    }

    /// What `ask` tells of `pair` in `repo`, while nobody else asks for the same two.
    pub(crate) fn in_turn<T>(
        &self,
        repo: &Repo,
        (base, head): (&Sha, &Sha),
        ask: impl FnOnce() -> T,
    ) -> T {
        let pair = (repo.clone(), base.clone(), head.clone());
        self.turns.with(&pair, ask)
    }

    /// How many pairs somebody asks of now.
    #[cfg(feature = "test-helpers")]
    pub fn asked(&self) -> usize {
        self.turns.0.lock().whole().len()
    }

    fn told(&self, repo: &Repo, (base, head): (&Sha, &Sha)) -> Option<Told> {
        let pair = (repo.clone(), base.clone(), head.clone());
        self.told.lock().whole().get(&pair).cloned()
    }
}

/// Whoever asks git of a pair, one at a time for each: the next finds what the one before kept.
#[derive(Debug, Default)]
pub(crate) struct Turns(Mutex<HashMap<Pair, Arc<Mutex<()>>>>);

impl Turns {
    /// Runs `ask` once nobody else asks of `pair`.
    pub(crate) fn with<T>(&self, pair: &Pair, ask: impl FnOnce() -> T) -> T {
        let place = Arc::clone(self.0.lock().whole().entry(pair.clone()).or_default());
        let turn = place.lock().whole();
        let told = ask();
        drop(turn);
        let mut places = self.0.lock().whole();
        drop(place);
        // The list holds the last one: nobody waits for it, and of two that end together the second lets it go.
        if places
            .get(pair)
            .is_some_and(|place| Arc::strong_count(place) == 1)
        {
            places.remove(pair);
        }
        told
    }
}
