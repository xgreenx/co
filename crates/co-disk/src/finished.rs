//! The folders in which somebody worked on what is done: a clone or a work tree goes once its pull request is merged or
//! closed, or once nobody changed it for long, and only where GitHub holds all that it has. One without git is named to
//! its owner and stays. What ended tests left goes too, and so do the checkouts that cargo made and nobody needs.

use std::{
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
    Home,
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

mod answers;
mod checkouts;
mod holds;
mod needed;
mod tests;

pub use answers::Answers;
pub(crate) use answers::Holds;
use answers::{
    Answer,
    Says,
    Stood,
};
pub use checkouts::Checkouts;
use needed::Borrowed;

/// The file in a folder in which its owner says, in a line, why it stays. It goes with the folder.
pub const REASON: &str = ".co-keep";
/// The file in a folder by which its owner lets it go with all in it, whatever it says.
pub const GIVEN_UP: &str = ".co-done";

/// How long git has for each question.
const DEADLINE: Duration = Duration::from_secs(60);

/// Why a folder stays in which the lock of the members' commands closes a path.
const CLOSED: &str = "no member may delete all that is in it";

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
    /// Where the folders of tests stand, of which those go whose test ended; none where each stays.
    tests: Option<PathBuf>,
    /// Which of cargo's checkouts go; none where each stays.
    checkouts: Option<Checkouts>,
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
    tests: Option<PathBuf>,
    checkouts: Option<Checkouts>,
}

impl TryFrom<Written> for FinishedRules {
    type Error = String;

    fn try_from(
        Written {
            only_names,
            rests,
            trial,
            rebuilt,
            tests,
            checkouts,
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
            tests,
            checkouts,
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
pub(crate) enum Unread {
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error(transparent)]
    Lent(#[from] LentError),
    #[error("git: {0}")]
    Git(#[from] RunError),
    #[error("git names a commit that is none")]
    NoCommit,
    #[error("git lists a file in another form")]
    NoEntry,
}

/// What one folder is.
pub(crate) enum Judged {
    Ends(String),
    /// What is saved nowhere else; none for a folder without git.
    Unsaved(Option<Holds>),
    /// Somebody outside it needs it.
    Needed(Holds),
    /// It stays as an earlier round found it.
    Known(Answer),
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

/// A commit with the name that holds it.
pub(crate) type Named = (String, Sha);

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
pub(crate) struct Checkout {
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
    /// How it stood before it was judged, where a later round may go by that.
    stood: Option<Stood>,
}

/// What a round wrote down so far.
pub(crate) struct Notes {
    round: Round,
    answers: Answers,
}

/// A checkout before its judgement, with the folder that its owner has it in.
struct Weighed {
    owner: String,
    checkout: Checkout,
    /// None where GitHub did not say what it holds.
    stood: Option<Stood>,
    due: Result<Due, Unread>,
}

/// What GitHub says of one repository's commits.
pub(crate) struct Told {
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
}

impl Finished<'_> {
    /// Judges each folder, but for those of `asked` without git, which their owners know of. With a `log` it deletes each
    /// that goes right after it was judged, and first what an earlier round moved aside. One that stays by the `answers` of
    /// earlier rounds is not looked into; this round's take their place.
    pub fn round(
        &self,
        asked: &BTreeMap<String, u64>,
        answers: &mut Answers,
        log: Option<&RunLog>,
    ) -> io::Result<Round> {
        if let Some(log) = log {
            log.finish()?;
        }
        let mut notes = Notes {
            round: Round {
                at: self.now.into(),
                only_names: log.is_none(),
                ends: Vec::new(),
                asks: Vec::new(),
                stays: Vec::new(),
            },
            answers: Answers::default(),
        };
        let folders = self.folders()?;
        let lent = self.lent();
        let empty =
            LentRepo::empty(self.disk.runner, DEADLINE).map_err(io::Error::other)?;
        let mut checkouts = Vec::new();
        for (owner, path) in folders {
            let name = self.disk.name(&path);
            let mut stood = None;
            let folder = self.folder(&path, (&owner, &name));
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
                        stood: None,
                    };
                    self.settle(&mut notes, of, judged, log);
                    continue;
                }
                Ok(Folder::Plain) => Stood::plain(&path)
                    .and_then(|now| {
                        let now = stood.insert(now);
                        match self.known(answers, &name, now, None)? {
                            Some(answer) if asked.get(&name).is_none() => {
                                Ok(Judged::Known(answer))
                            }
                            _ => self.plain(&path, asked.get(&name)),
                        }
                    })
                    .map_err(Unread::from),
            };
            let of = Of {
                owner,
                name,
                path: &path,
                checkout: None,
                stood,
            };
            self.settle(&mut notes, of, judged, log);
        }
        let told = self.told(checkouts.iter().map(|(_, checkout)| checkout));
        let states = self.states(checkouts.iter().map(|(_, one)| one), &told);
        let due = checkouts.into_iter().map(|(owner, checkout)| {
            let mut stood = None;
            let due = match (&told[&checkout.repo], &states) {
                (Err(why), _) | (_, Err(why)) => {
                    // The next round that GitHub answers sees whether it still holds.
                    if let Some(answer) = answers.0.get(&checkout.name) {
                        let name = checkout.name.clone();
                        notes.answers.0.insert(name, answer.clone());
                    }
                    Ok(Due::Judged(Judged::Stays(why.clone())))
                }
                (Ok(told), Ok(states)) => Stood::checkout(&checkout, told, states)
                    .and_then(|now| {
                        let now = stood.insert(now);
                        self.known(answers, &checkout.name, now, Some(told))
                    })
                    .map_err(Unread::from)
                    .and_then(|known| match known {
                        Some(answer) => Ok(Due::Judged(Judged::Known(answer))),
                        None => self.due(&checkout, told, states, &empty),
                    }),
            };
            Weighed {
                owner,
                checkout,
                stood,
                due,
            }
        });
        let mut due: Vec<Weighed> = due.collect();
        let carriers = self.carriers_beyond(&due);
        // The clones come last. What is lent is read right before the first work tree goes, and again before the first clone.
        due.sort_by_key(|one| !one.checkout.is_linked());
        let (by_trees, by_clones) = (self.lent(), self.lent());
        for Weighed {
            owner,
            checkout,
            stood,
            due,
        } in due
        {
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
                        let mut lacks = beyond;
                        lacks.retain(|(_, commit)| !is_known(commit));
                        let ends = (why, rests);
                        let lent = match checkout.is_linked() {
                            true => &by_trees,
                            false => &by_clones,
                        };
                        self.judged(&checkout, ends, (&commits, &lacks), (&empty, lent))
                    }
                },
            };
            let of = Of {
                owner,
                name: checkout.name.clone(),
                path: &checkout.top,
                checkout: Some(&checkout),
                stood,
            };
            self.settle(&mut notes, of, judged, log);
        }
        self.end_tests(&mut notes, log);
        self.end_checkouts(&mut notes.round, log);
        let Notes {
            mut round,
            answers: found,
        } = notes;
        *answers = found;
        round.asks.sort_by_key(|ask| Reverse(ask.bytes));
        Ok(round)
    }

    /// Writes down in `notes` what was `judged` of a folder, and deletes it where it goes and there is a `log`.
    fn settle(
        &self,
        Notes { round, answers }: &mut Notes,
        Of {
            owner,
            name,
            path,
            checkout,
            stood,
        }: Of<'_>,
        judged: Result<Judged, Unread>,
        log: Option<&RunLog>,
    ) {
        let why = match judged {
            Ok(Judged::Lives) => return,
            Ok(Judged::Stays(why)) => why,
            Ok(Judged::Known(answer)) => {
                answers.0.insert(name.clone(), answer.clone());
                match answer.says {
                    Says::Unsaved { holds, bytes } => {
                        round.asks.push(Asks {
                            owner,
                            name,
                            ino: answer.stood.ino,
                            unsaved: holds.map(|holds| holds.why),
                            bytes,
                        });
                        return;
                    }
                    Says::Needed(holds) => holds.why,
                }
            }
            Ok(Judged::Needed(holds)) => {
                let why = holds.why.clone();
                let at = round.at;
                if let Some(stood) = stood {
                    let says = Says::Needed(holds);
                    answers.0.insert(name.clone(), Answer { at, stood, says });
                }
                why
            }
            Ok(Judged::Unsaved(holds)) => {
                let held = fs::symlink_metadata(path)
                    .and_then(|held| Ok((held.ino(), Size::of(&[path.to_owned()])?)));
                match held {
                    Ok((ino, bytes)) => {
                        let unsaved = holds.as_ref().map(|holds| holds.why.clone());
                        let at = round.at;
                        if let Some(stood) = stood {
                            let says = Says::Unsaved { holds, bytes };
                            answers.0.insert(name.clone(), Answer { at, stood, says });
                        }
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
            if let Some(holds) = checkout.serves()? {
                return Ok(Judged::Stays(holds.why));
            }
        }
        // The owner's word speaks for their own work, and a clone may stand deeper in the folder.
        if let Some(holds) = Finished::lends(&fs::canonicalize(path)?, borrowed)? {
            return Ok(Judged::Stays(holds.why));
        }
        Ok(match self.walked(path, None)? {
            Walked::Closed => Judged::Stays(CLOSED.to_owned()),
            Walked::New | Walked::Old => {
                self.unless_used(path, "its owner let it go".to_owned())?
            }
        })
    }

    /// What becomes of the folder `path` without git: its owner is asked where they were not `asked` of it and nobody
    /// changed it for long.
    fn plain(&self, path: &Path, asked: Option<&u64>) -> io::Result<Judged> {
        let is_new = asked != Some(&fs::symlink_metadata(path)?.ino());
        let rests =
            is_new && matches!(self.walked(path, Some(self.rules.trial))?, Walked::Old);
        Ok(match rests {
            true => Judged::Unsaved(None),
            false => Judged::Lives,
        })
    }

    /// What stands directly in each folder of `clones`, with that folder's name. A name that begins with a dot is a
    /// program's, and the folder of forms is `co`'s own.
    fn folders(&self) -> io::Result<Vec<(String, PathBuf)>> {
        let mut folders = Vec::new();
        for beside in &self.disk.rules.clones {
            let owner = beside.file_name().unwrap_or_default().to_string_lossy();
            let beside = self.disk.home.join(beside);
            for entry in fs::read_dir(&beside).if_there()?.into_iter().flatten() {
                let entry = entry?;
                let last = entry.file_name();
                let own = last == Home::FORMS || last.to_string_lossy().starts_with('.');
                if !own && entry.file_type()?.is_dir() {
                    folders.push((owner.clone().into_owned(), entry.path()));
                }
            }
        }
        folders.sort();
        Ok(folders)
    }

    /// What stands at `path`, the folder of `owner` with this name from the home on.
    fn folder(&self, path: &Path, (owner, name): (&str, &str)) -> io::Result<Folder> {
        if let Some(why) = self.disk.fenced(path)? {
            return Ok(Folder::Stays(why));
        }
        if let Some(why) = fs::read_to_string(path.join(REASON)).if_there()? {
            let why = why.lines().next().unwrap_or_default().trim();
            if !why.is_empty() {
                return Ok(Folder::Stays(format!("its owner keeps it: {why}")));
            }
        }
        let last = path.file_name().unwrap_or_default().to_string_lossy();
        let mut rows = self.work.rows.iter();
        if rows.any(|row| Finished::is_named(row, (owner, &last))) {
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
        due: &[Weighed],
    ) -> BTreeMap<Repo, Result<Carriers, String>> {
        let mut asked: BTreeMap<&Repo, BTreeSet<Sha>> = BTreeMap::new();
        for Weighed { checkout, due, .. } in due {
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
        let (mut prs, carried) = told.of(checkout);
        let open = |pr: &PullRequestRef| states.get(pr) == Some(&PrState::Open);
        if prs.iter().chain(&carried).any(open) {
            return Ok(Due::Judged(Judged::Lives));
        }
        // A commit of the main branch belongs to the request that brought it, and a clone that stands there to none.
        if prs.is_empty()
            && !carried.is_empty()
            && !Finished::is_on_main(checkout, told, &empty.borrows_of(&checkout.top)?.0)?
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
        let (lent, _) = empty.borrows_of(&checkout.top)?;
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
    /// unsaved. It had `commits`, and GitHub `lacks` those. Git reads it from the repository `empty`; `borrowed` is what
    /// clones borrow.
    fn judged(
        &self,
        checkout: &Checkout,
        ends: (String, SignedDuration),
        commits: (&[Named], &[Named]),
        (empty, borrowed): (&LentRepo<'_>, &Borrowed<'_>),
    ) -> Result<Judged, Unread> {
        // What clones borrow takes minutes to read, so it is asked only of one that goes otherwise.
        let judged = self.looked_into(checkout, ends.clone(), commits, empty)?;
        if !matches!(judged, Judged::Ends(_)) {
            return Ok(judged);
        }
        if let Some(holds) = Finished::lends(&checkout.top, borrowed)? {
            return Ok(Judged::Needed(holds));
        }
        // Somebody may have worked there in those minutes.
        self.looked_into(checkout, ends, commits, empty)
    }

    /// [`Finished::judged`] by the folder alone.
    fn looked_into(
        &self,
        checkout: &Checkout,
        (why, rests): (String, SignedDuration),
        (commits, lacks): (&[Named], &[Named]),
        empty: &LentRepo<'_>,
    ) -> Result<Judged, Unread> {
        let (lent, _) = empty.borrows_of(&checkout.top)?;
        // GitHub was asked meanwhile of what it had before.
        if self.worked(checkout, rests)?
            || Finished::commits(checkout, &lent)?.as_slice() != commits
        {
            return Ok(Judged::Lives);
        }
        if let Some(holds) = checkout.serves()? {
            return Ok(Judged::Needed(holds));
        }
        if let Some(unsaved) = self.unsaved(checkout, lacks, lent)? {
            return Ok(Judged::Unsaved(Some(unsaved)));
        }
        match self.walked(&checkout.top, Some(rests))? {
            Walked::New => return Ok(Judged::Lives),
            Walked::Closed => return Ok(Judged::Stays(CLOSED.to_owned())),
            Walked::Old => {}
        }
        // Asked last: a program may start there while the rest is read.
        Ok(self.unless_used(&checkout.top, why)?)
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

    /// Whether anything in `folder` changed within `rests`, or is closed to members. Without `rests` no change counts, and
    /// the walk goes through all of it. The objects of a clone say nothing: a fetch writes them too. Refused where another
    /// disk is mounted in it, which no deletion takes.
    fn walked(&self, folder: &Path, rests: Option<SignedDuration>) -> io::Result<Walked> {
        let mut left = vec![folder.to_owned()];
        let git = folder.join(".git");
        let disk = fs::symlink_metadata(folder)?.dev();
        while let Some(path) = left.pop() {
            let Some(held) = fs::symlink_metadata(&path).if_there()? else {
                continue;
            };
            if held.dev() != disk {
                let path = path.display();
                return Err(io::Error::other(format!("{path} stands on another disk")));
            }
            if (self.closed)(&path) {
                return Ok(Walked::Closed);
            }
            if path == git {
                continue;
            }
            if rests.is_some_and(|rests| self.is_new(&held, rests)) {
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
        log.delete(&take)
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
