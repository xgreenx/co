//! What two commits differ by, told from the daemon's own copies of the repositories. GitHub's compare lists at most 300
//! files, leaves out long patches and takes from an hourly limit.

use std::{
    collections::HashMap,
    fmt::Debug,
    num::NonZeroUsize,
    path::Path,
    sync::{
        Arc,
        Mutex,
        RwLock,
        RwLockWriteGuard,
    },
    time::{
        Duration,
        Instant,
    },
};

use co_core::{
    Repo,
    Sha,
    Whole as _,
};
use lru::LruCache;

use super::{
    Compares,
    Entered as _,
    KEPT_PATCHES,
    Weighed,
    Weighs,
    told::ToldFiles,
};
use crate::github::{
    Result,
    error::GitHubError,
    forks::{
        KEPT,
        Pair,
        Turns,
    },
    mirror::{
        Commits,
        MOST_COMMITS,
        Mirror,
        Mirrors,
    },
    pull_request::Compare,
};

/// How long a fetch may take: whoever compares in that repository waits for it.
const FETCH: Duration = Duration::from_secs(60);

/// How long a repository whose fetch ran out of time is asked of GitHub alone: each fetch would wait as long again.
const LATE_REST: Duration = Duration::from_secs(60 * 60);

/// How many texts of files are kept, those of files that are not there too.
const KEPT_TEXTS: NonZeroUsize = NonZeroUsize::new(16_384).expect("not zero");
/// How many bytes they and their paths hold at most.
const KEPT_BYTES: usize = 16 << 20;

/// Who tells of commits in place of the GitHub at hand.
pub trait TellsCompares: Debug + Send + Sync {
    /// The compare of the base and the head of `pair` in `repo`.
    fn compare(&self, repo: &Repo, pair: (&Sha, &Sha)) -> Result<Arc<Compare>>;

    /// The same for who reads no line of any file.
    fn listed(&self, repo: &Repo, pair: (&Sha, &Sha)) -> Result<Arc<Compare>>;

    /// Whether the history of `newer` holds `older`.
    fn holds(&self, repo: &Repo, newer: &Sha, older: &Sha) -> Result<bool>;

    /// The commit that the two of `pair` share.
    fn fork(&self, repo: &Repo, pair: (&Sha, &Sha)) -> Result<Sha>;

    /// The parents of `commit`, first parent first.
    fn parents(&self, repo: &Repo, commit: &Sha) -> Result<Vec<Sha>>;

    /// The commits that the head of `pair` holds and its base lacks, the oldest first; an error where they are too many for
    /// a list.
    fn commits(&self, repo: &Repo, pair: (&Sha, &Sha)) -> Result<Vec<Sha>>;

    /// How many commits the head of `pair` holds that its base lacks.
    fn ahead(&self, repo: &Repo, pair: (&Sha, &Sha)) -> Result<u64>;

    /// The text of each of `paths` of `repo` at `commit`; none for a file that is not there.
    fn texts(
        &self,
        repo: &Repo,
        commit: &Sha,
        paths: &[&str],
    ) -> Result<HashMap<String, Option<String>>>;
}

/// What git told of two commits of a repository, by the three: it never changes, so whoever asks for the same two again
/// starts no git. The one asked for longest ago goes first.
#[derive(Debug)]
struct Kept<T> {
    told: Mutex<LruCache<Pair, T>>,
    turns: Turns,
}

impl<T: Clone> Kept<T> {
    fn new() -> Kept<T> {
        Kept {
            told: Mutex::new(LruCache::new(KEPT)),
            turns: Turns::default(),
        }
    }

    /// What is kept of `pair` in `repo`, else what `ask` answers, kept from then on. Of several who ask at once, one runs
    /// `ask`.
    fn or(
        &self,
        repo: &Repo,
        (one, other): (&Sha, &Sha),
        ask: impl FnOnce() -> Result<T>,
    ) -> Result<T> {
        let pair = (repo.clone(), one.clone(), other.clone());
        let kept = || self.told.enter().get(&pair).cloned();
        if let Some(kept) = kept() {
            return Ok(kept);
        }
        self.turns.with(&pair, || {
            if let Some(kept) = kept() {
                return Ok(kept);
            }
            let told = ask()?;
            self.told.enter().put(pair.clone(), told.clone());
            Ok(told)
        })
    }
}

/// The copies of the repositories that commits are compared in, trusted with the comparisons kept in them. A copy that
/// lacks a commit fetches it, once.
#[derive(Debug)]
pub struct Copies {
    /// Nobody else fetches into them.
    mirrors: Mirrors,
    /// How many fetches each repository's copy had. A fetch may make the copy anew, so it waits for whoever reads it.
    turns: Mutex<HashMap<Repo, Arc<RwLock<u64>>>>,
    /// How long a fetch may take.
    fetch: Duration,
    /// When a fetch of each repository last ran out of its time.
    late: Mutex<HashMap<Repo, Instant>>,
    /// Each compare with its lines, by the commit where its two part and the head: a head is compared with many bases, and
    /// what it changes is told by where it left them.
    compares: Mutex<Compares>,
    /// Whoever makes one that is not kept; begun only by who reads in the copy already, else two wait for each other.
    comparing: Turns,
    /// The same on disk, for the next start and for those that memory let go.
    files: ToldFiles,
    /// Each without them.
    lists: Kept<Arc<Compare>>,
    /// Whether the first holds the second.
    holds: Kept<bool>,
    /// The commits that the second holds and the first lacks.
    commits: Kept<Commits>,
    /// How many they are.
    ahead: Kept<u64>,
    /// The text of each file that was read, none for one that is not there, by its commit and path: it never changes.
    texts: Mutex<Weighed<At, Option<Arc<str>>>>,
}

/// A path of a repository at a commit.
type At = (Repo, Sha, String);

impl Weighs<At> for Option<Arc<str>> {
    fn weight(&self, (_, _, path): &At) -> usize {
        path.len() + self.as_ref().map_or(0, |text| text.len())
    }
}

impl Copies {
    /// Those in `mirrors`, a folder of their own.
    pub fn of(mirrors: Mirrors) -> Copies {
        Copies {
            mirrors,
            turns: Mutex::default(),
            fetch: FETCH,
            late: Mutex::default(),
            compares: Mutex::new(Compares::of(KEPT, KEPT_PATCHES)),
            comparing: Turns::default(),
            files: ToldFiles::new(),
            lists: Kept::new(),
            holds: Kept::new(),
            commits: Kept::new(),
            ahead: Kept::new(),
            texts: Mutex::new(Weighed::of(KEPT_TEXTS, KEPT_BYTES)),
        }
    }

    /// The same, where memory holds up to `bytes` of the compares' patches, and as many of the texts.
    #[cfg(feature = "test-helpers")]
    pub fn holding(self, bytes: usize) -> Copies {
        Copies {
            compares: Mutex::new(Compares::of(KEPT, bytes)),
            texts: Mutex::new(Weighed::of(KEPT_TEXTS, bytes)),
            ..self
        }
    }

    /// The same, whose fetches may take `fetch`.
    #[cfg(feature = "test-helpers")]
    pub fn fetching_within(self, fetch: Duration) -> Copies {
        Copies { fetch, ..self }
    }

    /// The same, whose compares on disk hold up to `bytes` for each copy.
    #[cfg(feature = "test-helpers")]
    pub fn filing(self, bytes: u64) -> Copies {
        Copies {
            files: self.files.holding(bytes),
            ..self
        }
    }

    /// The same, whose compares on disk are written in the shape that `shape` tells.
    #[cfg(feature = "test-helpers")]
    pub fn filed_as(self, shape: fn() -> serde_json::Result<String>) -> Copies {
        Copies {
            files: self.files.shaped(shape),
            ..self
        }
    }

    /// The same, whose compares on disk are told to come from `git`.
    #[cfg(feature = "test-helpers")]
    pub fn filed_by(self, git: &Path) -> Copies {
        Copies {
            files: self.files.made_with(git),
            ..self
        }
    }

    /// The compare of the base and the head of `pair` in `repo`.
    pub fn compared(
        &self,
        repo: &Repo,
        (base, head): (&Sha, &Sha),
    ) -> Result<Arc<Compare>> {
        if let Some(kept) = self.kept(repo, (base, head)) {
            return Ok(kept);
        }
        self.told(repo, &[base, head], |copy| {
            match self.filed(copy, repo, (base, head))? {
                Some(filed) => Ok(Some(filed)),
                None => self.compared_in(copy, repo, (base, head)),
            }
        })
    }

    /// The compare of `pair` in `copy`, that of `repo`; none where it lacks one of the two. git tells where the two part
    /// unless this copy did since it was made, and compares only what is not kept; of several who ask at once, one starts it.
    fn compared_in(
        &self,
        copy: &Mirror<'_>,
        repo: &Repo,
        (base, head): (&Sha, &Sha),
    ) -> Result<Option<Arc<Compare>>> {
        let Some(start) = copy.shared(base, head)? else {
            return Ok(None);
        };
        // The next start finds the compare by where the two part, and asks git of neither.
        if start != *base {
            self.files
                .keep_start(copy.git_dir(), repo, (base, head), &start);
        }
        let since = (repo.clone(), start.clone(), head.clone());
        let kept = || self.compares.enter().get(&since)?.ok();
        if let Some(kept) = kept() {
            return Ok(Some(kept));
        }
        self.comparing.with(&since, || {
            if let Some(kept) = kept() {
                return Ok(Some(kept));
            }
            if let Some(filed) = self.filed(copy, repo, (&start, head))? {
                return Ok(Some(filed));
            }
            let Some(told) = copy.compare(base, head)?.map(Arc::new) else {
                return Ok(None);
            };
            let kept = Ok(Arc::clone(&told));
            self.compares.enter().put(since.clone(), kept);
            self.files.keep(copy.git_dir(), repo, (&start, head), &told);
            Ok(Some(told))
        })
    }

    /// The compare of `pair` that `copy`, that of `repo`, keeps on disk. It does not show that the copy still holds the two.
    fn filed(
        &self,
        copy: &Mirror<'_>,
        repo: &Repo,
        (base, head): (&Sha, &Sha),
    ) -> Result<Option<Arc<Compare>>> {
        if !copy.whole()? {
            return Ok(None);
        }
        let (files, folder) = (&self.files, copy.git_dir());
        let told = files.read(folder, repo, (base, head)).or_else(|| {
            let start = files.start(folder, repo, (base, head))?;
            files.read(folder, repo, (&start, head))
        });
        let Some(told) = told else {
            return Ok(None);
        };
        let start = told.start(repo, (base, head))?;
        let told = Arc::new(told);
        let forks = &self.mirrors.forks;
        if forks.of(repo, (base, head)).is_none() {
            forks.keep(repo, (base, head), (&start, None));
        }
        let since = (repo.clone(), start, head.clone());
        self.compares.enter().put(since, Ok(Arc::clone(&told)));
        Ok(Some(told))
    }

    /// The compare that is kept of `pair` in `repo`; none too where it is not known where the two part.
    fn kept(&self, repo: &Repo, (base, head): (&Sha, &Sha)) -> Option<Arc<Compare>> {
        let start = self.mirrors.forks.of(repo, (base, head))?;
        let since = (repo.clone(), start, head.clone());
        self.compares.enter().get(&since)?.ok()
    }

    /// What `read` makes of the copy of `repo`, by its git folder, the commit that the two of `pair` share and what the
    /// head changes since. The copy holds all three while it reads.
    pub fn reading<T>(
        &self,
        repo: &Repo,
        (base, head): (&Sha, &Sha),
        read: impl Fn(&Path, &Sha, &Compare) -> T,
    ) -> Result<T> {
        self.told(repo, &[base, head], |copy| {
            let Some(compare) = self.compared_in(copy, repo, (base, head))? else {
                return Ok(None);
            };
            let start = compare.start(repo, (base, head))?;
            Ok(Some(read(copy.git_dir(), &start, &compare)))
        })
    }

    /// The commit where `head` left the main branch of `repo` as it stands now; none where the two share none.
    pub fn left_main(&self, repo: &Repo, head: &Sha) -> Result<Option<Sha>> {
        let turn = self.turns.enter().entry(repo.clone()).or_default().clone();
        let copy = self.mirrors.of(repo).within(self.fetch);
        let fetching = turn.write().whole();
        self.fetched(repo, || copy.fetch_main())?;
        drop(fetching);
        self.told(repo, &[head], |copy| match copy.has(&[head])? {
            true => Ok(Some(copy.fork(&copy.newest()?, head)?)),
            false => Ok(None),
        })
    }

    /// What `tell` says of the commits `of` in the copy of `repo`, which fetches them once where `tell` finds one
    /// lacking.
    fn told<T>(
        &self,
        repo: &Repo,
        of: &[&Sha],
        tell: impl Fn(&Mirror<'_>) -> Result<Option<T>>,
    ) -> Result<T> {
        let turn = self.turns.enter().entry(repo.clone()).or_default().clone();
        let copy = self.mirrors.of(repo).within(self.fetch);
        let reading = turn.read().whole();
        let (held, mut seen) = (tell(&copy)?, *reading);
        drop(reading);
        if let Some(told) = held {
            return Ok(told);
        }
        let brought = loop {
            let mut fetching = turn.write().whole();
            let fetches = *fetching == seen;
            if fetches {
                *fetching += 1;
                self.fetched(repo, || copy.hold(of))?;
            }
            // Whoever fetched meanwhile may have brought them. To tell may take long, and keeps no other reader waiting.
            let reading = RwLockWriteGuard::downgrade(fetching);
            let brought = tell(&copy)?;
            if fetches || brought.is_some() {
                break brought;
            }
            seen = *reading;
            drop(reading);
        };
        brought.ok_or_else(|| {
            let of: Vec<&str> = of.iter().map(|one| one.as_str()).collect();
            GitHubError::Shape {
                what: format!("the copy of {repo} for {}", of.join(" and ")),
                answer: "it lacks one after a fetch of each".to_owned(),
            }
        })
    }
}

impl Copies {
    /// Has `fetch` bring something into the copy of `repo`; refused without a fetch for an hour after one that ran out of time.
    fn fetched(&self, repo: &Repo, fetch: impl FnOnce() -> Result<()>) -> Result<()> {
        let since = self.late.enter().get(repo).copied();
        if let Some(left) = since.and_then(|since| LATE_REST.checked_sub(since.elapsed()))
        {
            return Err(GitHubError::Resting {
                repo: repo.clone(),
                left,
            });
        }
        let fetched = fetch();
        match &fetched {
            Err(why) if why.late() => {
                self.late.enter().insert(repo.clone(), Instant::now())
            }
            _ => self.late.enter().remove(repo),
        };
        fetched
    }
}

impl Compare {
    /// The commit where the two of `pair` in `repo` part, whose compare this is.
    fn start(&self, repo: &Repo, (base, head): (&Sha, &Sha)) -> Result<Sha> {
        self.merge_base.parse().map_err(|_| GitHubError::Shape {
            what: format!("the copy of {repo} for {base} and {head}"),
            answer: format!("{} is no commit", self.merge_base),
        })
    }
}

impl TellsCompares for Copies {
    fn compare(&self, repo: &Repo, pair: (&Sha, &Sha)) -> Result<Arc<Compare>> {
        self.compared(repo, pair)
    }

    fn listed(&self, repo: &Repo, (base, head): (&Sha, &Sha)) -> Result<Arc<Compare>> {
        if let Some(kept) = self.kept(repo, (base, head)) {
            return Ok(kept);
        }
        self.lists.or(repo, (base, head), || {
            self.told(repo, &[base, head], |copy| {
                match self.filed(copy, repo, (base, head))? {
                    Some(filed) => Ok(Some(Arc::new(filed.without_patches()))),
                    None => Ok(copy.listed(base, head)?.map(Arc::new)),
                }
            })
        })
    }

    fn holds(&self, repo: &Repo, newer: &Sha, older: &Sha) -> Result<bool> {
        let forks = &self.mirrors.forks;
        let fork = forks
            .of(repo, (newer, older))
            .or_else(|| forks.of(repo, (older, newer)));
        if let Some(fork) = fork {
            return Ok(fork == *older);
        }
        self.holds.or(repo, (newer, older), || {
            self.told(repo, &[newer, older], |copy| copy.holds(newer, older))
        })
    }

    fn fork(&self, repo: &Repo, (base, head): (&Sha, &Sha)) -> Result<Sha> {
        if let Some(kept) = self.mirrors.forks.of(repo, (base, head)) {
            return Ok(kept);
        }
        self.told(repo, &[base, head], |copy| copy.shared(base, head))
    }

    fn parents(&self, repo: &Repo, commit: &Sha) -> Result<Vec<Sha>> {
        self.told(repo, &[commit], |copy| copy.parents(commit))
    }

    fn commits(&self, repo: &Repo, (base, head): (&Sha, &Sha)) -> Result<Vec<Sha>> {
        let commits = self.commits.or(repo, (base, head), || {
            self.told(repo, &[base, head], |copy| copy.commits(base, head))
        })?;
        match commits {
            Commits::Listed(commits) => Ok(commits),
            Commits::TooMany => Err(GitHubError::TooMany {
                what: format!("{repo} from {base} to {head}"),
                most: MOST_COMMITS,
            }),
        }
    }

    fn ahead(&self, repo: &Repo, (base, head): (&Sha, &Sha)) -> Result<u64> {
        self.ahead.or(repo, (base, head), || {
            self.told(repo, &[base, head], |copy| copy.ahead(base, head))
        })
    }

    fn texts(
        &self,
        repo: &Repo,
        commit: &Sha,
        paths: &[&str],
    ) -> Result<HashMap<String, Option<String>>> {
        let at = |path: &str| (repo.clone(), commit.clone(), path.to_owned());
        let kept = {
            let mut kept = self.texts.enter();
            // One that lacks is asked for with all the others: what one read may give is bounded for them together.
            let texts = paths.iter().map(|path| {
                let text = kept.get(&at(path))?;
                Some(((*path).to_owned(), text.as_deref().map(str::to_owned)))
            });
            texts.collect::<Option<HashMap<_, _>>>()
        };
        if let Some(kept) = kept {
            return Ok(kept);
        }
        let texts = self.told(repo, &[commit], |copy| copy.texts(commit, paths))?;
        let mut kept = self.texts.enter();
        for (path, text) in &texts {
            kept.put(at(path), text.as_deref().map(Arc::from));
        }
        Ok(texts)
    }
}
