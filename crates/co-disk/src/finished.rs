//! The folders in which somebody worked on what is done: a clone or a work tree goes once its pull request is merged or
//! closed, or once nobody changed it for long, and only where GitHub holds all that it has. One without git is named to
//! its owner and stays.

use std::{
    cell::LazyCell,
    cmp::Reverse,
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fs,
    io,
    os::unix::fs::MetadataExt as _,
    path::{
        Path,
        PathBuf,
    },
    time::Duration,
};

use co_core::{
    At,
    GitDir,
    IfThere as _,
    PrState,
    PullRequestRef,
    RefFiles,
    Refusal,
    Repo,
    RunError,
    Sha,
};
use co_github::{
    ByPr,
    Carrier,
    GitHub,
};
use co_run::{
    Heads,
    LentError,
    LentRepo,
    Stays,
};
use co_sys::{
    OwnFolder as _,
    Size,
};
use jiff::{
    SignedDuration,
    Timestamp,
};
use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    lent::Lent,
    log::{
        Record,
        RunLog,
        Take,
    },
    look::{
        Disk,
        KindName,
        Stay,
    },
    run::ASIDE,
    unpressed::WORKED,
    users::{
        Users,
        UsersError,
    },
};

/// The file in a folder in which its owner says, in a line, why it stays. It goes with the folder.
pub const REASON: &str = ".co-keep";
/// The file in a folder by which its owner lets it go with all in it, whatever it says.
pub const GIVEN_UP: &str = ".co-done";

/// How long git has for each question.
const DEADLINE: Duration = Duration::from_secs(60);

/// What git leaves in a checkout's own folder while a step of it waits for its user.
const UNDER_WAY: [&str; 6] = [
    "rebase-merge",
    "rebase-apply",
    "MERGE_HEAD",
    "CHERRY_PICK_HEAD",
    "REVERT_HEAD",
    "BISECT_LOG",
];

/// Why a folder stays in which the lock of the members' commands closes a path.
const CLOSED: &str = "no member may delete all that is in it";

/// How many paths a reason names at most.
const NAMED: usize = 3;

/// `[finished]` of `disk.toml`: when a folder of work that is done goes.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(try_from = "Written")]
pub struct FinishedRules {
    /// Whether it is only named, and nothing goes.
    pub only_names: bool,
    /// How long nobody changed one whose pull request ended.
    rests: SignedDuration,
    /// How long nobody changed one without a pull request.
    trial: SignedDuration,
    /// The names of the folders that programs write again: what git ignores elsewhere counts as unsaved.
    rebuilt: BTreeSet<String>,
}

/// [`FinishedRules`] as the settings write them.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Written {
    #[serde(default)]
    only_names: bool,
    rests: SignedDuration,
    trial: SignedDuration,
    rebuilt: BTreeSet<String>,
}

impl TryFrom<Written> for FinishedRules {
    type Error = String;

    fn try_from(
        Written {
            only_names,
            rests,
            trial,
            rebuilt,
        }: Written,
    ) -> Result<FinishedRules, String> {
        if !rests.is_positive() || !trial.is_positive() {
            return Err("`rests` and `trial` of `[finished]` are times above 0".to_owned());
        }
        Ok(FinishedRules {
            only_names,
            rests,
            trial,
            rebuilt,
        })
    }
}

/// The members' folders, and what tells whether the work in each is done.
pub struct Finished<'a> {
    /// The disk under the rules of what may go. Nothing holds back what a press did not ask for: this does so itself.
    pub disk: &'a Disk<'a>,
    /// The rules of finished folders.
    pub rules: &'a FinishedRules,
    /// Says which pull requests a commit belongs to, and how each stands.
    pub github: &'a dyn GitHub,
    /// Where git asks for the commits that GitHub holds.
    pub address: &'a str,
    /// Who uses what at this moment.
    pub users: &'a dyn Fn() -> Result<Users, UsersError>,
    /// Whether no command of a member may remove a path.
    pub closed: &'a dyn Fn(&Path) -> bool,
    /// Whether nothing more may go.
    pub stopped: &'a dyn Fn() -> bool,
    /// The work that goes on.
    pub work: &'a Work,
    /// The time.
    pub now: Timestamp,
}

/// The work that goes on, whose folders stay.
#[derive(Clone, Debug, Default)]
pub struct Work {
    /// The clones that a run of the queue reads, by their paths without links.
    pub queued: BTreeSet<PathBuf>,
    /// The pull requests of the rows that are open.
    pub requests: BTreeSet<PullRequestRef>,
    /// What each open row says: a folder that it names stays.
    pub rows: Vec<String>,
}

/// Goes over the members' folders on this machine.
pub trait EndsFolders: Send + Sync {
    /// A round beside `work`, but for the folders of `asked`, which their owners know of. None where the settings have no
    /// `[finished]`, or the owner's stop stands.
    fn round(
        &self,
        work: &Work,
        asked: &BTreeMap<String, u64>,
        github: &dyn GitHub,
    ) -> Result<Option<Round>, Refusal>;
}

/// A folder that goes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ends {
    /// Its path from the home on.
    pub name: String,
    /// Why, as its owner reads it.
    pub why: String,
    /// The bytes it held; none where it is only named.
    pub bytes: Option<u64>,
}

/// A folder that stays until its owner says what becomes of it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Asks {
    /// The folder that its owner has it in, by whose name they are known.
    pub owner: String,
    /// Its path from the home on.
    pub name: String,
    /// Its number on the disk: another folder may come to the same path.
    pub ino: u64,
    /// What is saved nowhere else; none for a folder without git, of which nothing is.
    pub unsaved: Option<String>,
    /// The bytes it holds.
    pub bytes: u64,
}

/// What a round over the folders came to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Round {
    /// When it began.
    pub at: At,
    /// Whether it only named what would go.
    pub only_names: bool,
    /// What goes, or went.
    pub ends: Vec<Ends>,
    /// What only its owner can end, the biggest first.
    pub asks: Vec<Asks>,
    /// What stays for another reason. Of a folder that somebody works in there is nothing to say.
    pub stays: Vec<Stay>,
}

impl Round {
    /// The file of the last one, in the daemon's folder.
    pub const FILE: &str = "disk-finished.json";
    /// The file of what the rounds moved aside and deleted, beside it.
    pub const LOG: &str = "disk-finished.jsonl";
}

/// Why nobody can tell what a folder holds, so that it stays.
#[derive(Debug, thiserror::Error)]
enum Unread {
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error(transparent)]
    Lent(#[from] LentError),
    #[error("git: {0}")]
    Git(#[from] RunError),
    #[error("git names a commit that is none")]
    NoCommit,
}

/// What one folder is.
enum Judged {
    Ends(String),
    /// What is saved nowhere else; none for a folder without git.
    Unsaved(Option<String>),
    Stays(String),
    /// Somebody works there, or its pull request is open.
    Lives,
}

/// What a checkout is before GitHub was asked of the commits that none of its branches holds.
enum Due {
    /// What it is, whatever GitHub says of them.
    Judged(Judged),
    /// It goes for the reason `why`, unless it holds something that GitHub lacks.
    Ends {
        why: String,
        /// How long nobody changed it.
        rests: SignedDuration,
        /// Its commits by the names that hold them.
        commits: Vec<Named>,
        /// Those of them that no branch, tag or pull request at GitHub holds.
        beyond: Vec<Named>,
    },
}

/// What the clones borrow from each other, read once it is asked for: that takes minutes.
type Borrowed<'f> =
    LazyCell<Result<Lent, String>, Box<dyn FnOnce() -> Result<Lent, String> + 'f>>;

/// A commit with the name that holds it.
type Named = (String, Sha);

/// The open and merged pull requests of each commit that GitHub knows.
type Carriers = BTreeMap<Sha, Vec<PullRequestRef>>;

/// What a walk through a folder met first.
enum Walked {
    /// Something that changed lately.
    New,
    /// Something that no member may remove.
    Closed,
    /// Neither.
    Old,
}

/// What a member's folder is.
enum Folder {
    /// It stays in any case, for this reason.
    Stays(String),
    /// Its owner let it go. A work tree has its own git folder elsewhere.
    GivenUp(Option<Checkout>),
    /// Nothing on GitHub can hold what is in it.
    Plain,
    Checkout(Checkout),
}

/// A clone or a work tree in a member's folder.
struct Checkout {
    /// Its path without links.
    top: PathBuf,
    name: String,
    git: GitDir,
    /// The git folder that its work trees share.
    common: PathBuf,
    repo: Repo,
    head: Sha,
}

/// Which folder was judged.
struct Of<'c> {
    /// The folder that its owner has it in, by whose name they are known.
    owner: String,
    /// Its path from the home on.
    name: String,
    path: &'c Path,
    /// What it is where git tells.
    checkout: Option<&'c Checkout>,
}

/// What GitHub says of one repository's commits.
struct Told {
    heads: Heads,
    commits: BTreeSet<Sha>,
    /// The open and merged pull requests of each commit at which a checkout stands.
    carriers: Carriers,
}

impl Checkout {
    /// Whether it is a work tree of a clone elsewhere, which keeps its branches and its stash.
    fn is_linked(&self) -> bool {
        self.git.own() != self.common
    }

    /// The commit at which `git` stands; none before the first.
    fn head(git: &GitDir, common: &Path) -> io::Result<Option<Sha>> {
        let text = fs::read_to_string(git.own().join("HEAD"))?;
        let text = text.trim_end();
        Ok(match text.strip_prefix("ref: ") {
            Some(branch) => RefFiles(common).commit(branch),
            None => text.parse().ok(),
        })
    }

    /// Whether its git folder is its own: the one of a copied work tree is still that of the first.
    fn owns_git(&self) -> io::Result<bool> {
        let own = self.git.own();
        let Some(at) = fs::read_to_string(own.join("gitdir")).if_there()? else {
            return Ok(false);
        };
        let at = fs::canonicalize(own.join(at.trim_end())).if_there()?;
        Ok(at.is_some_and(|at| at == self.top.join(".git")))
    }

    /// Why a clone that borrows from it by `lent` needs its git folder; none where none does. Of a work tree none does.
    fn lends(&self, lent: &Borrowed<'_>) -> io::Result<Option<String>> {
        if self.is_linked() {
            return Ok(None);
        }
        let lent = lent.as_ref().map_err(|why| io::Error::other(why.clone()))?;
        let is_lent = lent.to_others(&self.common.join("objects"), &self.top);
        Ok(is_lent.then(|| "another clone borrows its objects".to_owned()))
    }

    /// Which work tree stands on its git folder; none where none does. On a work tree none does.
    fn serves(&self) -> io::Result<Option<String>> {
        if self.is_linked() {
            return Ok(None);
        }
        let Some(trees) = fs::read_dir(self.common.join("worktrees")).if_there()? else {
            return Ok(None);
        };
        for tree in trees {
            let at = fs::read_to_string(tree?.path().join("gitdir")).if_there()?;
            let at = at.map(|at| PathBuf::from(at.trim_end()));
            if let Some(at) = at.filter(|at| at.exists()) {
                let at = at.parent().unwrap_or(&at).display().to_string();
                return Ok(Some(format!("the work tree {at} stands on it")));
            }
        }
        Ok(None)
    }
}

impl Finished<'_> {
    /// Judges each folder, but for those of `asked` without git, which their owners know of. With a `log` it deletes each
    /// that goes right after it was judged, and first what an earlier round moved aside.
    pub fn round(
        &self,
        asked: &BTreeMap<String, u64>,
        log: Option<&RunLog>,
    ) -> io::Result<Round> {
        if let Some(log) = log {
            log.finish()?;
        }
        let mut round = Round {
            at: self.now.into(),
            only_names: log.is_none(),
            ends: Vec::new(),
            asks: Vec::new(),
            stays: Vec::new(),
        };
        let folders = self.folders()?;
        let lent = self.lent();
        let empty =
            LentRepo::empty(self.disk.runner, DEADLINE).map_err(io::Error::other)?;
        let mut checkouts = Vec::new();
        for (owner, path) in folders {
            let name = self.disk.name(&path);
            let folder = self.folder(&path, &name);
            let judged = match folder {
                Err(error) => Err(error.into()),
                Ok(Folder::Checkout(checkout)) => {
                    checkouts.push((owner, checkout));
                    continue;
                }
                Ok(Folder::Stays(why)) => Ok(Judged::Stays(why)),
                Ok(Folder::GivenUp(checkout)) => {
                    let judged = self.given_up(&path, checkout.as_ref(), (&empty, &lent));
                    let of = Of {
                        owner,
                        name,
                        path: &path,
                        checkout: checkout.as_ref(),
                    };
                    self.settle(&mut round, of, judged, log);
                    continue;
                }
                Ok(Folder::Plain) => {
                    self.plain(&path, asked.get(&name)).map_err(Unread::from)
                }
            };
            let of = Of {
                owner,
                name,
                path: &path,
                checkout: None,
            };
            self.settle(&mut round, of, judged, log);
        }
        let told = self.told(checkouts.iter().map(|(_, checkout)| checkout));
        let states = self.states(checkouts.iter().map(|(_, one)| one), &told);
        let due = checkouts.into_iter().map(|(owner, checkout)| {
            let due = match (&told[&checkout.repo], &states) {
                (Err(why), _) | (_, Err(why)) => {
                    Ok(Due::Judged(Judged::Stays(why.clone())))
                }
                (Ok(told), Ok(states)) => self.due(&checkout, told, states, &empty),
            };
            (owner, checkout, due)
        });
        let mut due: Vec<(String, Checkout, Result<Due, Unread>)> = due.collect();
        let carriers = self.carriers_beyond(&due);
        // The clones come last, so that what they lend is read right before the first of them goes.
        due.sort_by_key(|(_, checkout, _)| !checkout.is_linked());
        let lent = self.lent();
        for (owner, checkout, due) in due {
            let judged = match due {
                Err(error) => Err(error),
                Ok(Due::Judged(judged)) => Ok(judged),
                Ok(Due::Ends {
                    why,
                    rests,
                    commits,
                    beyond,
                }) => match carriers.get(&checkout.repo) {
                    Some(Err(why)) => Ok(Judged::Stays(why.clone())),
                    known => {
                        // Its request may have gone on since the clone last heard of it.
                        let known = known.and_then(|known| known.as_ref().ok());
                        let is_known = |commit: &Sha| {
                            known
                                .and_then(|known| known.get(commit))
                                .is_some_and(|of| !of.is_empty())
                        };
                        let lacks: Vec<&str> = beyond
                            .iter()
                            .filter(|(_, commit)| !is_known(commit))
                            .map(|(name, _)| name.as_str())
                            .collect();
                        let ends = (why, rests);
                        self.judged(&checkout, ends, (&commits, &lacks), (&empty, &lent))
                    }
                },
            };
            let of = Of {
                owner,
                name: checkout.name.clone(),
                path: &checkout.top,
                checkout: Some(&checkout),
            };
            self.settle(&mut round, of, judged, log);
        }
        round.asks.sort_by_key(|ask| Reverse(ask.bytes));
        Ok(round)
    }

    /// Writes down in `round` what was `judged` of a folder, and deletes it where it goes and there is a `log`.
    fn settle(
        &self,
        round: &mut Round,
        Of {
            owner,
            name,
            path,
            checkout,
        }: Of<'_>,
        judged: Result<Judged, Unread>,
        log: Option<&RunLog>,
    ) {
        let why = match judged {
            Ok(Judged::Lives) => return,
            Ok(Judged::Stays(why)) => why,
            Ok(Judged::Unsaved(unsaved)) => {
                let held = fs::symlink_metadata(path)
                    .and_then(|held| Ok((held.ino(), Size::of(&[path.to_owned()])?)));
                match held {
                    Ok((ino, bytes)) => {
                        round.asks.push(Asks {
                            owner,
                            name,
                            ino,
                            unsaved,
                            bytes,
                        });
                        return;
                    }
                    Err(error) => format!("it does not read: {error}"),
                }
            }
            Ok(Judged::Ends(_)) if log.is_some() && (self.stopped)() => {
                "all work is stopped".to_owned()
            }
            Ok(Judged::Ends(why)) => {
                let gone = log.map(|log| self.remove(path, &name, checkout, log));
                match gone.transpose() {
                    Ok(bytes) => {
                        round.ends.push(Ends { name, why, bytes });
                        return;
                    }
                    Err(error) => format!("it does not go: {error}"),
                }
            }
            Err(error) => format!("it does not read: {error}"),
        };
        round.stays.push(Stay { name, why });
    }

    /// What the clones below the members' folders borrow, read once it is asked for.
    fn lent(&self) -> Borrowed<'_> {
        LazyCell::new(Box::new(|| {
            let clones = self.disk.rules.clones.iter();
            Lent::below(clones.map(|beside| self.disk.home.join(beside)))
                .map_err(|why| format!("we can't tell which clones borrow: {why}"))
        }))
    }

    /// Whether the folder at `path`, which its owner let go, may go.
    fn given_up(
        &self,
        path: &Path,
        checkout: Option<&Checkout>,
        (empty, borrowed): (&LentRepo<'_>, &Borrowed<'_>),
    ) -> Result<Judged, Unread> {
        if let Some(checkout) = checkout {
            // One that came with the code is no word of the owner's.
            let (lent, _) = empty.borrows_of(&checkout.top)?;
            let tracked = lent.git(&["ls-files", "-z", "--", GIVEN_UP])?.checked()?;
            if !tracked.stdout.is_empty() {
                return Ok(Judged::Stays(format!("its code has a file `{GIVEN_UP}`")));
            }
            if let Some(why) = checkout.serves()? {
                return Ok(Judged::Stays(why));
            }
            if let Some(why) = checkout.lends(borrowed)? {
                return Ok(Judged::Stays(why));
            }
        }
        Ok(match self.walked(path, SignedDuration::ZERO)? {
            Walked::Closed => Judged::Stays(CLOSED.to_owned()),
            Walked::New | Walked::Old => {
                self.unless_used(path, "its owner let it go".to_owned())?
            }
        })
    }

    /// That the folder at `path` goes for the reason `why`, unless a program uses it.
    fn unless_used(&self, path: &Path, why: String) -> io::Result<Judged> {
        let used = Disk::used(&fs::canonicalize(path)?, &(self.users)());
        Ok(used.map_or(Judged::Ends(why), Judged::Stays))
    }

    /// What becomes of the folder `path` without git: its owner is asked where they were not `asked` of it and nobody
    /// changed it for long.
    fn plain(&self, path: &Path, asked: Option<&u64>) -> io::Result<Judged> {
        let is_new = asked != Some(&fs::symlink_metadata(path)?.ino());
        let rests = is_new && matches!(self.walked(path, self.rules.trial)?, Walked::Old);
        Ok(match rests {
            true => Judged::Unsaved(None),
            false => Judged::Lives,
        })
    }

    /// What stands directly in each folder of `clones`, with that folder's name. A name that begins with a dot is a
    /// program's.
    fn folders(&self) -> io::Result<Vec<(String, PathBuf)>> {
        let mut folders = Vec::new();
        for beside in &self.disk.rules.clones {
            let owner = beside.file_name().unwrap_or_default().to_string_lossy();
            let beside = self.disk.home.join(beside);
            for entry in fs::read_dir(&beside).if_there()?.into_iter().flatten() {
                let entry = entry?;
                let hidden = entry.file_name().to_string_lossy().starts_with('.');
                if !hidden && entry.file_type()?.is_dir() {
                    folders.push((owner.clone().into_owned(), entry.path()));
                }
            }
        }
        folders.sort();
        Ok(folders)
    }

    /// What stands at `path`.
    fn folder(&self, path: &Path, name: &str) -> io::Result<Folder> {
        if let Some(why) = self.disk.fenced(path)? {
            return Ok(Folder::Stays(why));
        }
        if let Some(why) = fs::read_to_string(path.join(REASON)).if_there()? {
            let why = why.lines().next().unwrap_or_default().trim();
            if !why.is_empty() {
                return Ok(Folder::Stays(format!("its owner keeps it: {why}")));
            }
        }
        if self.work.rows.iter().any(|row| row.contains(name)) {
            return Ok(Folder::Stays("an open row names it".to_owned()));
        }
        let top = fs::canonicalize(path)?;
        if self.work.queued.contains(&top) {
            return Ok(Folder::Stays("a run of the queue reads it".to_owned()));
        }
        let given_up = fs::symlink_metadata(top.join(GIVEN_UP))
            .if_there()?
            .is_some();
        let Some(git) = GitDir::of(&top).filter(|git| git.checkout() == top) else {
            // One whose `.git` does not read may be a checkout all the same.
            let is_there = fs::symlink_metadata(top.join(".git")).if_there()?.is_some();
            return Ok(match (is_there, given_up) {
                (true, _) => Folder::Stays("its git folder does not read".to_owned()),
                (false, true) => Folder::GivenUp(None),
                (false, false) => Folder::Plain,
            });
        };
        if git.own().join("locked").exists() {
            return Ok(Folder::Stays("its work tree is locked".to_owned()));
        }
        let common = GitDir::shared(&top, self.disk.runner).map_err(io::Error::other)?;
        let known = git.github_origin().zip(Checkout::head(&git, &common)?);
        let Some((repo, head)) = known else {
            return Ok(match given_up {
                true => Folder::Stays(
                    "only its owner can delete a repository that GitHub does not have"
                        .to_owned(),
                ),
                false => Folder::Plain,
            });
        };
        let checkout = Checkout {
            name: name.to_owned(),
            top,
            git,
            common,
            repo,
            head,
        };
        Ok(match given_up {
            true => Folder::GivenUp(Some(checkout)),
            false => Folder::Checkout(checkout),
        })
    }

    /// What GitHub says of each repository, asked once for all of its checkouts; why it is not known where it does not say.
    fn told<'c>(
        &self,
        checkouts: impl Iterator<Item = &'c Checkout>,
    ) -> BTreeMap<Repo, Result<Told, String>> {
        let mut at: BTreeMap<Repo, BTreeSet<Sha>> = BTreeMap::new();
        for checkout in checkouts {
            let commits = at.entry(checkout.repo.clone()).or_default();
            commits.insert(checkout.head.clone());
        }
        let told = at.into_iter().map(|(repo, commits)| {
            let heads = Heads::now(self.address, self.disk.runner, &repo).map_err(
                |why: Stays| format!("GitHub does not say what it holds: {why}"),
            );
            let told = heads.and_then(|heads| {
                Ok(Told {
                    commits: heads.commits(),
                    heads,
                    carriers: self.carriers(&repo, &commits)?,
                })
            });
            (repo, told)
        });
        told.collect()
    }

    /// The pull requests of `commits`; why they are not known where GitHub does not say.
    fn carriers(&self, repo: &Repo, commits: &BTreeSet<Sha>) -> Result<Carriers, String> {
        let carriers = self.github.carriers(repo, commits);
        let carriers = carriers
            .map_err(|why| format!("GitHub does not say whose its commit is: {why}"))?;
        let prs = |of: Vec<Carrier>| of.into_iter().map(|one| one.pr).collect();
        let carriers = carriers.into_iter();
        Ok(carriers.map(|(commit, of)| (commit, prs(of))).collect())
    }

    /// The pull requests of the commits of `due` that nothing else at GitHub holds, asked once for each repository.
    fn carriers_beyond(
        &self,
        due: &[(String, Checkout, Result<Due, Unread>)],
    ) -> BTreeMap<Repo, Result<Carriers, String>> {
        let mut asked: BTreeMap<&Repo, BTreeSet<Sha>> = BTreeMap::new();
        for (_, checkout, due) in due {
            let Ok(Due::Ends { beyond, .. }) = due else {
                continue;
            };
            if !beyond.is_empty() {
                let commits = beyond.iter().map(|(_, commit)| commit.clone());
                asked.entry(&checkout.repo).or_default().extend(commits);
            }
        }
        let asked = asked.into_iter();
        asked
            .map(|(repo, commits)| (repo.clone(), self.carriers(repo, &commits)))
            .collect()
    }

    /// How each pull request stands that a checkout may be of.
    fn states<'c>(
        &self,
        checkouts: impl Iterator<Item = &'c Checkout>,
        told: &BTreeMap<Repo, Result<Told, String>>,
    ) -> Result<ByPr<PrState>, String> {
        let prs: BTreeSet<PullRequestRef> = checkouts
            .filter_map(|checkout| Some((checkout, told[&checkout.repo].as_ref().ok()?)))
            .flat_map(|(checkout, told)| {
                let (headed, carried) = told.of(checkout);
                headed.into_iter().chain(carried)
            })
            .collect();
        let prs: Vec<PullRequestRef> = prs.into_iter().collect();
        let states = self
            .github
            .pr_states(&prs)
            .and_then(|states| states.whole());
        states.map_err(|why| {
            format!("GitHub does not say how its pull request stands: {why}")
        })
    }

    /// Whether `checkout` ends, by what GitHub `told` and the `states` of its pull requests. Git reads it from the
    /// repository `empty`.
    fn due(
        &self,
        checkout: &Checkout,
        told: &Told,
        states: &ByPr<PrState>,
        empty: &LentRepo<'_>,
    ) -> Result<Due, Unread> {
        let (lent, _) = empty.borrows_of(&checkout.top)?;
        let (mut prs, carried) = told.of(checkout);
        let open = |pr: &PullRequestRef| states.get(pr) == Some(&PrState::Open);
        if prs.iter().chain(&carried).any(open) {
            return Ok(Due::Judged(Judged::Lives));
        }
        // A commit of the main branch belongs to the request that brought it, and a clone that stands there to none.
        if prs.is_empty()
            && !carried.is_empty()
            && !Finished::is_on_main(checkout, told, &lent)?
        {
            prs = carried;
        }
        if let Some(pr) = prs.iter().find(|pr| self.work.requests.contains(*pr)) {
            let why = format!("the work of {pr} goes on");
            return Ok(Due::Judged(Judged::Stays(why)));
        }
        let last = prs.last().map(|pr| (pr, states.get(pr)));
        let (why, rests) = match last {
            Some((pr, None)) => {
                let why = format!("GitHub does not say how {pr} stands");
                return Ok(Due::Judged(Judged::Stays(why)));
            }
            Some((pr, Some(state))) => (format!("{pr} is {state}"), self.rules.rests),
            None => (
                "no pull request is of it, and nobody changed it lately".to_owned(),
                self.rules.trial,
            ),
        };
        if self.worked(checkout, rests)? {
            return Ok(Due::Judged(Judged::Lives));
        }
        let commits = Finished::commits(checkout, &lent)?;
        let beyond = Finished::beyond(told, &commits, &lent)?;
        Ok(Due::Ends {
            why,
            rests,
            commits,
            beyond,
        })
    }

    /// What becomes of `checkout`, which goes for a reason after a time that nobody changed it, unless it holds something
    /// unsaved. It had `commits`, and GitHub `lacks` those with these names. Git reads it from the repository `empty`;
    /// `borrowed` is what clones borrow.
    fn judged(
        &self,
        checkout: &Checkout,
        (why, rests): (String, SignedDuration),
        (commits, lacks): (&[Named], &[&str]),
        (empty, borrowed): (&LentRepo<'_>, &Borrowed<'_>),
    ) -> Result<Judged, Unread> {
        // Asked first: somebody may work there in the minutes that it takes.
        if let Some(why) = checkout.lends(borrowed)? {
            return Ok(Judged::Stays(why));
        }
        let (lent, _) = empty.borrows_of(&checkout.top)?;
        // GitHub was asked meanwhile of what it had before.
        if self.worked(checkout, rests)?
            || Finished::commits(checkout, &lent)?.as_slice() != commits
        {
            return Ok(Judged::Lives);
        }
        if let Some(why) = checkout.serves()? {
            return Ok(Judged::Stays(why));
        }
        if let Some(unsaved) = self.unsaved(checkout, lacks, lent)? {
            return Ok(Judged::Unsaved(Some(unsaved)));
        }
        match self.walked(&checkout.top, rests)? {
            Walked::New => return Ok(Judged::Lives),
            Walked::Closed => return Ok(Judged::Stays(CLOSED.to_owned())),
            Walked::Old => {}
        }
        // Asked last: a program may start there while the rest is read.
        Ok(self.unless_used(&checkout.top, why)?)
    }

    /// The commits that go with `checkout`, by the names that hold them: a work tree leaves its clone's.
    fn commits(
        checkout: &Checkout,
        lent: &LentRepo<'_>,
    ) -> Result<Vec<Named>, LentError> {
        let mut commits = vec![("HEAD".to_owned(), checkout.head.clone())];
        if !checkout.is_linked() {
            commits.extend(lent.refs_of(&checkout.top)?);
        }
        Ok(commits)
    }

    /// Whether the commit of `checkout` stands on the default branch: as GitHub has it, where the clone holds that, or as the
    /// clone last heard of it.
    fn is_on_main(
        checkout: &Checkout,
        told: &Told,
        lent: &LentRepo<'_>,
    ) -> Result<bool, Unread> {
        let heard = checkout
            .git
            .origin_main()
            .and_then(|main| RefFiles(&checkout.common).commit(&main.in_clone()));
        let mains = heard.into_iter().chain(told.heads.main().cloned());
        let mains: String = mains.map(|main| format!("^{main}\n")).collect();
        let asked = format!("{}\n{mains}", checkout.head);
        let words = ["rev-list", "--ignore-missing", "--max-count=1", "--stdin"];
        let beyond = lent.fed(&words, &asked)?;
        Ok(beyond.checked()?.stdout.is_empty())
    }

    /// Whether git wrote to `checkout` within `rests`.
    fn worked(&self, checkout: &Checkout, rests: SignedDuration) -> io::Result<bool> {
        for file in WORKED {
            let held = fs::symlink_metadata(checkout.git.own().join(file)).if_there()?;
            if held.is_some_and(|held| self.is_new(&held, rests)) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn is_new(&self, held: &fs::Metadata, rests: SignedDuration) -> bool {
        held.mtime().max(held.ctime()) > (self.now - rests).as_second()
    }

    /// What `checkout` has that its deletion would destroy, GitHub `lacks` the commits with these names; none where that is
    /// nothing.
    fn unsaved(
        &self,
        checkout: &Checkout,
        lacks: &[&str],
        lent: LentRepo<'_>,
    ) -> Result<Option<String>, Unread> {
        let own = checkout.git.own();
        if let Some(step) = UNDER_WAY.iter().find(|step| own.join(step).exists()) {
            return Ok(Some(format!("a step of git waits in it: `{step}`")));
        }
        if checkout.top.join(".gitmodules").exists()
            && let Some(module) = Finished::module(&checkout.top, &lent)?
        {
            return Ok(Some(format!(
                "it holds a repository of its own: `{module}`"
            )));
        }
        if !lacks.is_empty() {
            let lacks: BTreeSet<String> = lacks
                .iter()
                .map(|name| {
                    format!("`{}`", name.strip_prefix("refs/heads/").unwrap_or(name))
                })
                .collect();
            let names = Finished::names(lacks.iter().map(String::as_str));
            return Ok(Some(format!("GitHub lacks commits of {names}")));
        }
        let lent = lent.over(&checkout.top);
        let changed = self.changed(checkout, &lent)?;
        Ok((!changed.is_empty()).then(|| {
            let names = Finished::names(changed.iter().map(String::as_str));
            format!("in no commit: {names}")
        }))
    }

    /// Those of `commits` that no branch, tag or pull request at GitHub holds, by what GitHub `told`.
    fn beyond(
        told: &Told,
        commits: &[Named],
        lent: &LentRepo<'_>,
    ) -> Result<Vec<Named>, Unread> {
        let asked: String = told.commits.iter().map(|one| format!("{one}\n")).collect();
        let here = lent.fed(&["cat-file", "--batch-check=%(objectname)"], &asked)?;
        // Of one that it lacks git says `<id> missing`.
        let here = String::from_utf8_lossy(&here.checked()?.stdout).into_owned();
        let here = here.lines().filter(|line| !line.contains(' '));
        let own = commits.iter().map(|(_, commit)| format!("{commit}\n"));
        let asked: String = own.chain(here.map(|head| format!("^{head}\n"))).collect();
        let beyond = lent.fed(&["rev-list", "--stdin"], &asked)?.checked()?;
        let beyond = String::from_utf8_lossy(&beyond.stdout).into_owned();
        let beyond: BTreeSet<Sha> = beyond
            .lines()
            .map(|line| line.parse().map_err(|_| Unread::NoCommit))
            .collect::<Result<_, _>>()?;
        let named = commits.iter().filter(|(_, commit)| beyond.contains(commit));
        Ok(named.cloned().collect())
    }

    /// The paths in `checkout` that stand in no commit, but for what programs write again.
    fn changed(
        &self,
        checkout: &Checkout,
        lent: &LentRepo<'_>,
    ) -> Result<BTreeSet<String>, Unread> {
        let head = checkout.head.as_str();
        let staged = [
            "diff-index",
            "--cached",
            "--name-only",
            "--no-renames",
            "-z",
            head,
        ];
        let staged = lent.git(&staged)?.checked()?;
        let staged = String::from_utf8_lossy(&staged.stdout).into_owned();
        let mut changed: BTreeSet<String> =
            staged.split_terminator('\0').map(str::to_owned).collect();
        let status = [
            "status",
            "--porcelain",
            "--no-renames",
            "--ignore-submodules=all",
            "--untracked-files=normal",
            "--ignored=traditional",
            "-z",
        ];
        let status = lent.git(&status)?.checked()?;
        let status = String::from_utf8_lossy(&status.stdout).into_owned();
        // Two letters, a space and the path. The first is of the index beside a commit, of which the borrowing repository
        // has none.
        for entry in status.split_terminator('\0') {
            let (Some(kind), Some(path)) = (entry.get(..2), entry.get(3..)) else {
                continue;
            };
            let last = path.trim_end_matches('/').rsplit('/').next();
            let again = kind == "!!"
                && last.is_some_and(|last| self.rules.rebuilt.contains(last));
            if !again && !kind.ends_with(' ') {
                changed.insert(path.to_owned());
            }
        }
        Ok(changed)
    }

    /// The first submodule of the checkout at `top` that holds anything.
    fn module(top: &Path, lent: &LentRepo<'_>) -> Result<Option<String>, Unread> {
        let listed = lent.git(&["ls-files", "-z", "--stage"])?.checked()?;
        let listed = String::from_utf8_lossy(&listed.stdout).into_owned();
        // `<mode> <commit> <stage>`, a tab and the path.
        for entry in listed.split_terminator('\0') {
            let Some(path) = entry
                .strip_prefix("160000 ")
                .and_then(|entry| Some(entry.split_once('\t')?.1))
            else {
                continue;
            };
            let holds = fs::read_dir(top.join(path)).if_there()?;
            if holds.is_some_and(|mut holds| holds.next().is_some()) {
                return Ok(Some(path.to_owned()));
            }
        }
        Ok(None)
    }

    /// The first few of `names`, and how many more there are.
    fn names<'n>(names: impl Iterator<Item = &'n str>) -> String {
        let names: Vec<&str> = names.collect();
        let more = names.len().saturating_sub(NAMED);
        let first = names[..names.len() - more].join(", ");
        match more {
            0 => first,
            more => format!("{first} and {more} more"),
        }
    }

    /// Whether anything in `folder` changed within `rests`, or is closed to members. The objects of a clone say nothing: a
    /// fetch writes them too.
    fn walked(&self, folder: &Path, rests: SignedDuration) -> io::Result<Walked> {
        let mut left = vec![folder.to_owned()];
        let git = folder.join(".git");
        while let Some(path) = left.pop() {
            let Some(held) = fs::symlink_metadata(&path).if_there()? else {
                continue;
            };
            if (self.closed)(&path) {
                return Ok(Walked::Closed);
            }
            if path == git {
                continue;
            }
            if self.is_new(&held, rests) {
                return Ok(Walked::New);
            }
            if held.is_dir() {
                for entry in fs::read_dir(&path).if_there()?.into_iter().flatten() {
                    left.push(entry?.path());
                }
            }
        }
        Ok(Walked::Old)
    }

    /// Moves the folder `top` with this name aside in one step, deletes it, and gives its bytes. The clone of a work tree
    /// then forgets it.
    fn remove(
        &self,
        top: &Path,
        name: &str,
        checkout: Option<&Checkout>,
        log: &RunLog,
    ) -> io::Result<u64> {
        let last = top.file_name().unwrap_or_default().to_string_lossy();
        let aside = top.with_file_name(format!("{ASIDE}-{last}"));
        if fs::symlink_metadata(&aside).if_there()?.is_some() {
            return Err(io::Error::other(format!("{} is there", aside.display())));
        }
        let held = fs::symlink_metadata(top)?;
        let take = Take {
            kind: KindName::Folders,
            name: name.to_owned(),
            aside: aside.clone(),
            dev: held.dev(),
            ino: held.ino(),
            paths: vec![top.to_owned()],
        };
        let bytes = Size::of(&[top.to_owned()])?;
        let tree = checkout.filter(|checkout| checkout.is_linked());
        let owned = match tree {
            Some(tree) if tree.owns_git()? => Some(tree.git.own()),
            _ => None,
        };
        log.add(&Record::Takes(take.clone()))?;
        fs::rename(top, &aside)?;
        if let Some(owned) = owned {
            owned.remove_own()?;
        }
        log.delete(&take)?;
        Ok(bytes)
    }
}

impl Told {
    /// The pull requests whose head is the commit of `checkout`, and the other open and merged ones that it belongs to.
    fn of(&self, checkout: &Checkout) -> (Vec<PullRequestRef>, Vec<PullRequestRef>) {
        let headed = self.heads.requests(&checkout.head).into_iter();
        let headed = headed.map(|number| PullRequestRef {
            repo: checkout.repo.clone(),
            number,
        });
        let carried = self
            .carriers
            .get(&checkout.head)
            .cloned()
            .unwrap_or_default();
        (headed.collect(), carried)
    }
}
