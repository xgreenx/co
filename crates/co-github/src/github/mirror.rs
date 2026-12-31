//! Bare copies of repositories, in which git alone says what a merge would give. Each holds the bases and the pull
//! requests' heads it was last asked for, and reads no setting but its own.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
        HashMap,
        HashSet,
    },
    ffi::OsStr,
    fs,
    io,
    iter,
    path::{
        Path,
        PathBuf,
    },
    sync::Arc,
    time::Duration,
};

use co_core::{
    Ancestry,
    Command,
    CommandRunner as _,
    Done,
    FileStamp,
    Fork,
    Holds,
    Home,
    IfThere as _,
    PrState,
    PullRequestRef,
    RefFiles,
    Repo,
    RunError,
    Sha,
    Wording,
    company::Place,
};
use co_sys::{
    FileLock,
    OwnFolder as _,
};

use crate::{
    act::TakenBack,
    github::{
        Result,
        error::GitHubError,
        forks::Forks,
        gh::Gh,
        merging::Merging,
        object::GitObjects,
        process::{
            Run,
            Tool,
        },
        pull_request::MergeMethod,
        stamp::Stamp,
    },
};

mod compared;

use compared::{
    AS_THEY_STAND,
    SHALLOW,
};

/// What git says of a commit that the repository lacks.
const NOT_THERE: Wording = Wording::new(
    "not our ref",
    "git ends with 128 for each failure of a fetch",
);

/// How long one fetch may take, the first of a repository included.
const DEADLINE: Duration = Duration::from_secs(300);
/// How many bytes of files one read of a copy gives at most: whoever writes a change says how large they are.
const LONGEST: u64 = 16 * 1024 * 1024;
/// How many commits a list of them holds at most, as many as GitHub lists of a pull request: whoever pushes says how many
/// there are.
pub(crate) const MOST_COMMITS: usize = 250;
/// How much a copy grows, in KiB, before it is made anew.
const GROWN: u64 = 1024 * 1024;
/// The file in a copy that holds its size after its first fetch, in KiB.
const FIRST: &str = "first-size";
/// Where a pull request's head is kept.
const HEADS: &str = "refs/requests/";
/// A commit's id, the moment it was committed, and what a copy of it keeps: its author, their moment and its subject.
const WRITTEN: &str = "--format=%H %ct %ae %at %s";
/// Where a commit is kept that was asked for by its id.
const COMMITS: &str = "refs/commits/";
/// Where each branch is kept, where all of them are.
const BRANCHES: &str = "refs/branches/";
/// Where a base is kept.
const BASES: &str = "refs/heads/";
/// A fetch of what is named and nothing beside it.
const FETCH: [&str; 5] = [
    "fetch",
    "--quiet",
    "--no-tags",
    "--no-recurse-submodules",
    "--no-write-fetch-head",
];

/// The settings of a fetch by who does not own the copy, behind which its owner's next fetch tidies up: a fetch that is ended at
/// its deadline leaves its tidying running, beside whoever fetches next.
const UNTIDIED: [&str; 4] = ["-c", "maintenance.auto=false", "-c", "gc.auto=0"];

/// How git reads a checkout on this computer: from its folder alone, where nobody signs in.
static CHECKOUTS: Source = Source {
    address: String::new(),
    protocol: "file",
    login: FetchLogin::Nobody,
    checkouts: BTreeMap::new(),
};

/// The commits that one commit holds and another lacks.
#[derive(Clone, Debug)]
pub(crate) enum Commits {
    /// All of them, the oldest first.
    Listed(Vec<Sha>),
    /// More than [`MOST_COMMITS`].
    TooMany,
}

/// Which refs of a copy a fetch lets stand beside those that it brings. That of a base that is gone goes in either case.
#[derive(Clone, Debug)]
enum Stays {
    /// Those that hold one of these commits.
    Of(BTreeSet<Sha>),
    /// Every one.
    All,
}

impl Stays {
    /// Whether a ref that holds `commit` stands.
    fn holds(&self, commit: &str) -> bool {
        match self {
            Stays::Of(commits) => commits.iter().any(|one| one.as_str() == commit),
            Stays::All => true,
        }
    }
}

/// Where two commits of a copy part.
enum Parted {
    At(Sha),
    /// They share no commit.
    Apart,
    /// The copy lacks one of them.
    NotHere,
}

/// Who signs in for a fetch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FetchLogin {
    /// Whoever the home folder's `.netrc` names, which git reads by itself, else git's credential helper of this name.
    Helper(String),
    /// Nobody.
    Nobody,
}

/// Where the copies are fetched from.
#[derive(Clone, Debug)]
pub struct Source {
    /// What stands before `<owner>/<name>.git` in a repository's address.
    pub address: String,
    /// The one protocol git may speak.
    pub protocol: &'static str,
    /// Who signs in.
    pub login: FetchLogin,
    /// The repositories that stand on this computer: each is fetched from its checkout, and from nowhere else.
    pub checkouts: BTreeMap<Repo, Checkout>,
}

/// The checkout of a repository that no server holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Checkout {
    /// Its folder.
    pub folder: PathBuf,
    /// The full name of its main branch, whichever one is checked out.
    pub main: String,
}

impl Source {
    /// GitHub over https.
    pub fn github(login: FetchLogin) -> Source {
        Source {
            address: "https://github.com/".to_owned(),
            protocol: "https",
            login,
            checkouts: BTreeMap::new(),
        }
    }

    /// The same, with the checkouts of `places` below `home`.
    pub fn with_places(self, places: &[Place], home: &Home) -> Source {
        let checkouts = places.iter().map(|place| {
            let checkout = Checkout {
                folder: place.folder(home),
                main: place.main_ref(),
            };
            (place.repo.clone(), checkout)
        });
        Source {
            checkouts: checkouts.collect(),
            ..self
        }
    }

    /// The copy of `repo` in the bare repository at `path`.
    fn at(&self, repo: &Repo, path: PathBuf) -> Mirror<'_> {
        let (source, address, tip) = match self.checkouts.get(repo) {
            Some(Checkout { folder, main }) => {
                (&CHECKOUTS, folder.display().to_string(), main.clone())
            }
            None => {
                let address = format!("{}{repo}.git", self.address);
                (self, address, "HEAD".to_owned())
            }
        };
        let mut git = Tool::own_git().with_deadline(DEADLINE);
        let settings = AS_THEY_STAND.map(|(name, value)| (name.into(), value.into()));
        git.env.0.extend(settings);
        if source.login == FetchLogin::Nobody {
            // The copy's folder holds no `.netrc`.
            git.env.0.insert("HOME".into(), path.clone().into());
        }
        Mirror {
            source,
            repo: repo.clone(),
            address,
            tip,
            path,
            git,
            forks: None,
            stays: Stays::Of(BTreeSet::new()),
        }
    }

    /// Brings `commits` of `repo`, with what they stand on, into the bare repository at `path`, where no ref holds them.
    pub fn bring(&self, repo: &Repo, commits: &[&Sha], path: &Path) -> Result<()> {
        let commits: Vec<String> = commits
            .iter()
            .map(|commit| commit.as_str().to_owned())
            .collect();
        self.at(repo, path.to_owned())
            .asks(&FETCH, &commits)
            .map(drop)
    }

    /// The settings of a fetch: this protocol alone and no other address than the one named, every object checked, and
    /// git's tidying done before it ends.
    fn settings(&self) -> Vec<String> {
        let allowed = format!("protocol.{}.allow=always", self.protocol);
        let mut settings = vec!["protocol.allow=never", &allowed];
        settings.extend([
            "http.followRedirects=false",
            "fetch.fsckObjects=true",
            // Nobody else tidies the copy up.
            "maintenance.auto=true",
            "gc.autoDetach=false",
            "maintenance.autoDetach=false",
            // What no ref holds goes at once: a merge tried meanwhile fails, and nobody keeps one.
            "gc.pruneExpire=now",
            "credential.helper=",
            "credential.useHttpPath=true",
        ]);
        let mut settings: Vec<String> = settings.into_iter().map(str::to_owned).collect();
        if let FetchLogin::Helper(helper) = &self.login {
            settings.push(format!("credential.helper={helper}"));
        }
        settings
    }
}

/// How many merges of the base one mended request may take between two looks.
const STEPS: usize = 20;

/// How many commits of a branch are tried for the one that a squash was made of.
const OWN: usize = 200;

/// The folder of the copies, one for each repository. A clone keeps in the same place where two commits part.
#[derive(Clone, Debug)]
pub struct Mirrors {
    /// The folder.
    pub folder: PathBuf,
    /// Where they are fetched from.
    pub source: Source,
    /// Where they keep what git tells of where two commits part; the copies of several folders may share it.
    pub forks: Arc<Forks>,
}

impl Mirrors {
    /// The copy of `repo`, which its first fetch makes.
    pub fn of(&self, repo: &Repo) -> Mirror<'_> {
        Mirror {
            forks: Some(&self.forks),
            ..self.source.at(repo, Mirrors::git_dir(&self.folder, repo))
        }
    }

    /// Where the copy of `repo` stands among those in `folder`.
    pub fn git_dir(folder: &Path, repo: &Repo) -> PathBuf {
        folder.join(format!("{repo}.git"))
    }

    /// The newest commit of `pr`, as `github` and its copy show it, where that brings nothing of its own since `covered`
    /// but merges of `base` and the conflicts they mend. None where it still ends at `covered`, and where it isn't open
    /// or brings more. Nor of a fork's: a stranger pushes there, and what mends a conflict is theirs to write.
    pub fn mended(
        &self,
        github: &Gh,
        pr: &PullRequestRef,
        covered: &Sha,
        base: &str,
    ) -> Result<Option<Sha>> {
        let pull = github.pulled(pr)?;
        let ours = pull.head.repo.is_some_and(|repo| repo.full_name == pr.repo);
        if pull.state != PrState::Open || pull.head.sha == *covered || !ours {
            return Ok(None);
        }
        let mirror = self.of(&pr.repo);
        mirror.fetch(
            &BTreeSet::from([base.to_owned()]),
            &BTreeSet::from([pr.number]),
        )?;
        let head = mirror.head(pr.number)?;
        let mends = mirror.only_takes_the_base(covered, &head, &mirror.base(base)?)?;
        Ok(mends.then_some(head))
    }

    /// Why merging `head`, the newest commit of `pr`, into `base` is more than `back`, as `github` and the copy show the
    /// two. None where it leaves the very files that git's own revert of that merge does.
    pub fn takes_back(
        &self,
        github: &Gh,
        (pr, head): (&PullRequestRef, &Sha),
        base: &str,
        TakenBack { undone, said }: TakenBack<'_>,
    ) -> Result<Option<String>> {
        let pull = github.pulled(undone)?;
        let here = pull.merged && undone.repo == pr.repo && pull.base.name == base;
        let Some(landed) = pull.merge_commit_sha.filter(|_| here) else {
            return Ok(Some(format!(
                "{undone} is not merged into {base} of {}",
                pr.repo
            )));
        };
        if said
            .is_some_and(|said| pull.merged_at.is_none_or(|merged| Stamp(said) < merged))
        {
            return Ok(Some(format!(
                "the word for it is older than the merge of {undone}, and links that request alone"
            )));
        }
        if landed == pull.head.sha && pull.commits != 1 {
            return Ok(Some(format!(
                "the commits of {undone} were pushed to {base} as they are, and where they begin is not known"
            )));
        }
        let mirror = self.of(&pr.repo);
        mirror.fetch(
            &BTreeSet::from([base.to_owned()]),
            &BTreeSet::from([pr.number, undone.number]),
        )?;
        let (newest, tip) = (mirror.head(pr.number)?, mirror.base(base)?);
        if newest != *head {
            return Ok(Some(format!("its newest commit is {newest} now")));
        }
        if mirror.fork(&tip, &landed)?.as_ref() != Some(&landed) {
            return Ok(Some(format!(
                "{landed}, which merged {undone}, is not on {base}"
            )));
        }
        let Some(start) = mirror.start(&landed, &mirror.head(undone.number)?)? else {
            return Ok(Some(format!(
                "no commit of {base} shows where the merge of {undone} began"
            )));
        };
        let way = (start.as_str(), landed.as_str());
        let Merging::Clean(without) = Merging::without(&mirror.path, tip.as_str(), way)?
        else {
            return Ok(Some(format!(
                "later commits changed the lines of {undone}, so git alone can't take it back"
            )));
        };
        Ok(match mirror.merge(&tip, head)? {
            Merging::Clean(gives) if gives == without => None,
            _ => Some(format!(
                "it does not leave what git's own revert of {undone} does"
            )),
        })
    }
}

/// One commit as [`WRITTEN`] prints it.
struct Step<'a> {
    commit: &'a str,
    /// When it was committed.
    moment: &'a str,
    /// What a copy of it keeps.
    written: &'a str,
}

impl<'a> Step<'a> {
    fn of(line: &'a str) -> Option<Step<'a>> {
        let (commit, rest) = line.split_once(' ')?;
        let (moment, written) = rest.split_once(' ')?;
        Some(Step {
            commit,
            moment,
            written,
        })
    }
}

/// A commit that brought a base on, and the files it changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Arrived {
    /// The commit.
    pub commit: Sha,
    /// The files, from the repository's root.
    pub files: Vec<String>,
}

/// Where the bases and the heads of a copy stood at one moment.
pub struct Refs(BTreeMap<String, Sha>);

impl Refs {
    /// The commit `base` stood at; none where the copy holds no such base.
    pub fn base(&self, base: &str) -> Option<&Sha> {
        self.0.get(&format!("{BASES}{base}"))
    }

    /// The head of the pull request `n`; none where the copy holds none.
    pub fn head(&self, n: u64) -> Option<&Sha> {
        self.0.get(&format!("{HEADS}{n}"))
    }
}

/// The copy of one repository.
pub struct Mirror<'m> {
    source: &'m Source,
    repo: Repo,
    /// Where git finds the repository.
    address: String,
    /// The ref of its newest commit there.
    tip: String,
    path: PathBuf,
    git: Tool,
    /// Where it keeps what git tells of where two commits part.
    forks: Option<&'m Forks>,
    /// The refs that a fetch lets stand.
    stays: Stays,
}

impl Ancestry for Mirror<'_> {
    fn ran(&self, args: &[&str]) -> std::result::Result<Done, RunError> {
        self.git.process.run(&self.command(args))
    }
}

impl Mirror<'_> {
    /// Where [`Mirror::fetch_newest`] keeps the commit.
    pub const NEWEST: &'static str = "refs/heads/newest";

    /// Fetches `bases` and the newest head of each of `requests`, and lets every other one go. Answers those of `bases`
    /// that the repository has no longer, of which nothing stays either.
    pub fn fetch(
        &self,
        bases: &BTreeSet<String>,
        requests: &BTreeSet<u64>,
    ) -> Result<BTreeSet<String>> {
        let held = self.open()?;
        let branches = bases
            .iter()
            .map(|base| (format!("{BASES}{base}"), format!("{BASES}{base}")));
        let heads = requests
            .iter()
            .map(|n| (format!("refs/pull/{n}/head"), format!("{HEADS}{n}")));
        let mut wanted: BTreeMap<String, String> =
            branches.chain(heads).map(|(from, to)| (to, from)).collect();
        let mut gone = BTreeSet::new();
        self.keep(&wanted, &gone)?;
        if let Err(error) = self.bring(&wanted) {
            // git brings nothing where one branch is not there, such as the base that a merge deleted.
            gone = self.gone(bases).unwrap_or_default();
            if gone.is_empty() {
                return Err(error);
            }
            wanted.retain(|to, _| !Mirror::is_of(to, &gone));
            self.keep(&wanted, &gone)?;
            self.bring(&wanted)?;
        }
        if !wanted.is_empty() {
            self.weighed()?;
        }
        drop(held);
        Ok(gone)
    }

    /// Fetches the newest commit of the repository's main branch alone, without what it stands on, as
    /// [`Mirror::NEWEST`].
    pub fn fetch_newest(mut self) -> Result<()> {
        // git notes there that this commit's parents are left out.
        self.git.env.0.remove(OsStr::new(SHALLOW));
        let held = self.open()?;
        let call = [&FETCH[..], &["--depth", "1"]].concat();
        self.asks(&call, &[format!("+{}:{}", self.tip, Mirror::NEWEST)])?;
        self.weighed()?;
        drop(held);
        Ok(())
    }

    /// Fetches the newest commit of the repository's main branch with what it stands on, as [`Mirror::NEWEST`].
    pub(crate) fn fetch_main(&self) -> Result<()> {
        let held = self.open()?;
        self.asks(&FETCH, &[format!("+{}:{}", self.tip, Mirror::NEWEST)])?;
        self.weighed()?;
        drop(held);
        Ok(())
    }

    /// Fetches every branch, and the newest commit of the main one as [`Mirror::NEWEST`].
    pub fn fetch_branches(&self) -> Result<()> {
        let held = self.open()?;
        let call = [&FETCH[..], &["--prune"]].concat();
        let newest = format!("+{}:{}", self.tip, Mirror::NEWEST);
        self.asks(&call, &[newest, format!("+{BASES}*:{BRANCHES}*")])?;
        self.weighed()?;
        drop(held);
        Ok(())
    }

    /// The newest commit of the main branch, as [`Mirror::fetch_branches`] found it last.
    pub fn newest(&self) -> Result<Sha> {
        self.commit(Mirror::NEWEST)
    }

    /// Whether the main branch holds `commit`, as [`Mirror::fetch_branches`] found it last.
    pub fn main_holds(&self, commit: &Sha) -> Result<bool> {
        if !Mirror::has_newest(&self.path) {
            return Ok(false);
        }
        let newest = self.newest()?;
        Ok(self.holds(&newest, commit)? == Some(true))
    }

    /// Whether each of `commits` stands on a branch, as [`Mirror::fetch_branches`] found them last.
    pub fn branches_hold(&self, commits: &BTreeSet<Sha>) -> Result<bool> {
        let commits: Vec<&Sha> = commits.iter().collect();
        if commits.is_empty() {
            return Ok(true);
        }
        if !self.whole()? || !self.has(&commits)? {
            return Ok(false);
        }
        let mut args = vec!["rev-list", "--max-count=1"];
        args.extend(commits.into_iter().map(Sha::as_str));
        let branches = format!("--glob={BRANCHES}*");
        args.extend(["--not", &branches]);
        Ok(self.git(&args)?.trim().is_empty())
    }

    /// Whether the copy in `git_dir` holds [`Mirror::NEWEST`].
    pub fn has_newest(git_dir: &Path) -> bool {
        let folder = format!("--git-dir={}", git_dir.display());
        let git = Tool::own_git();
        let asked =
            git.command(&[&folder, "rev-parse", "--verify", "--quiet", Mirror::NEWEST]);
        git.process
            .run(&asked)
            .is_ok_and(|done| done.code == Some(0))
    }

    /// The path of every file that [`Mirror::NEWEST`] holds in the copy of `repo` below `copies`; none where no copy holds
    /// it.
    pub fn newest_files(copies: &Path, repo: &Repo) -> Option<BTreeSet<String>> {
        let folder = format!("--git-dir={}", Mirrors::git_dir(copies, repo).display());
        let git = Tool::own_git();
        let list = [&folder, "ls-tree", "-rz", "--name-only", Mirror::NEWEST];
        let listed = git.command(&list).answer(&git.process).ok()?;
        let files = listed.split_terminator('\0').map(str::to_owned);
        Some(files.collect())
    }

    /// Keeps what it weighs after its first fetch.
    fn weighed(&self) -> Result<()> {
        let first = self.path.join(FIRST);
        match first.exists() {
            true => Ok(()),
            false => fs::write(&first, self.size()?.to_string())
                .map_err(|error| self.unmade(&error)),
        }
    }

    /// The same, each of its gits ended after `deadline`.
    pub fn within(self, deadline: Duration) -> Self {
        Self {
            git: self.git.with_deadline(deadline),
            ..self
        }
    }

    /// The same, whose fetches let go of no ref that holds one of `commits` but that of a base that is gone.
    pub fn keeping(self, commits: impl IntoIterator<Item = Sha>) -> Self {
        Self {
            stays: Stays::Of(commits.into_iter().collect()),
            ..self
        }
    }

    /// The same, whose fetches let go of no ref but that of a base that is gone: for who does not know which commits are still
    /// read.
    pub fn keeping_all(self) -> Self {
        Self {
            stays: Stays::All,
            ..self
        }
    }

    /// Fetches `commits` by their ids and holds them beside what it holds.
    pub fn hold(&self, commits: &[&Sha]) -> Result<()> {
        let held = self.open()?;
        self.take(&FETCH, commits)?;
        drop(held);
        Ok(())
    }

    /// The same for who does not own the copy: one that does not stand yet, or grew by [`GROWN`], is left to its owner, whose
    /// readers would lose it, and so is its tidying. Answers whether it holds them now.
    pub fn adds(&self, commits: &[&Sha]) -> Result<bool> {
        let held = self.locks()?;
        let serves = self.serves()?;
        if serves {
            self.take(&[&UNTIDIED[..], &FETCH].concat(), commits)?;
        }
        drop(held);
        Ok(serves)
    }

    /// Fetches `commits` by git's `call` into the copy that stands.
    fn take(&self, call: &[&str], commits: &[&Sha]) -> Result<()> {
        let refs: Vec<String> = commits
            .iter()
            .map(|one| format!("+{one}:{COMMITS}{one}"))
            .collect();
        match self.asks(call, &refs) {
            Err(GitHubError::Failed { stderr, .. }) if NOT_THERE.is_in(&stderr) => {
                Err(GitHubError::Shape {
                    what: format!("a fetch from {}", self.repo),
                    answer: stderr,
                })
            }
            fetched => fetched.map(drop),
        }?;
        self.weighed()
    }

    /// Whether it is made, and holds all its objects itself.
    pub(crate) fn whole(&self) -> Result<bool> {
        if self.made() && self.path.join("objects/info/alternates").exists() {
            return Err(
                self.unmade(&io::Error::other("it borrows from another repository"))
            );
        }
        Ok(self.made())
    }

    /// Whether the history of `newer` holds `older`; none where it lacks one of them.
    pub fn holds(&self, newer: &Sha, older: &Sha) -> Result<Option<bool>> {
        if !self.whole()? {
            return Ok(None);
        }
        let held =
            Ancestry::holds(self, newer.as_str(), older.as_str()).map_err(|source| {
                GitHubError::Run {
                    command: format!("git merge-base --is-ancestor {older} {newer}"),
                    source,
                }
            })?;
        Ok(match held {
            Holds::Yes => Some(true),
            Holds::No => Some(false),
            Holds::NotHere => None,
        })
    }

    /// The path of every file at `commit`, which [`Mirror::hold`] holds.
    pub fn paths(&self, commit: &Sha) -> Result<Vec<String>> {
        let list = ["ls-tree", "-rz", "--name-only", commit.as_str()];
        let listed = self.git(&list)?;
        Ok(listed.split_terminator('\0').map(str::to_owned).collect())
    }

    /// The text of each of `paths` at `commit`, none for a file that is not there; none at all where it lacks the commit.
    pub fn texts(
        &self,
        commit: &Sha,
        paths: &[&str],
    ) -> Result<Option<HashMap<String, Option<String>>>> {
        if !self.whole()? {
            return Ok(None);
        }
        let what = || format!("the files of {commit} in the copy of {}", self.repo);
        // A line is a name to git, so a path of two lines would ask for two objects.
        if let Some(path) = paths.iter().find(|path| path.contains('\n')) {
            return Err(GitHubError::Shape {
                what: what(),
                answer: format!("{path:?} is no path of one line"),
            });
        }
        let names = paths.iter().map(|path| format!("{commit}:{path}\n"));
        let asks: String = iter::once(format!("{commit}\n")).chain(names).collect();
        // The sizes come before the bytes.
        let bytes = self.sizes(&asks)?;
        if bytes > LONGEST {
            return Err(GitHubError::TooLong {
                what: what(),
                bytes,
                most: LONGEST,
            });
        }
        let told = self.objects("--batch", &asks)?;
        let mut objects = GitObjects::of(&told);
        let mut next = || {
            objects.read().map_err(|error| GitHubError::Shape {
                what: what(),
                answer: error.to_string(),
            })
        };
        if next()?.is_none() {
            return Ok(None);
        }
        let mut texts = HashMap::new();
        for path in paths {
            // As GitHub tells it: a folder holds no text, nor does a file with a zero byte.
            let text = match next()? {
                Some(object) => {
                    let blob = Some(object).filter(|object| object.kind == "blob");
                    let text = blob.and_then(|blob| String::from_utf8(blob.data).ok());
                    Some(text.filter(|text| !text.contains('\0')).ok_or_else(|| {
                        GitHubError::NoText {
                            repo: self.repo.clone(),
                            path: (*path).to_owned(),
                        }
                    })?)
                }
                None => None,
            };
            texts.insert((*path).to_owned(), text);
        }
        Ok(Some(texts))
    }

    /// An answer on `base` and `head` that does not read.
    fn odd(&self, base: &Sha, head: &Sha, answer: &str) -> GitHubError {
        GitHubError::Shape {
            what: format!("the copy of {} for {base} and {head}", self.repo),
            answer: answer.to_owned(),
        }
    }

    /// The last commit that `base` and `head` both hold; none where it lacks one of them.
    pub fn shared(&self, base: &Sha, head: &Sha) -> Result<Option<Sha>> {
        if !self.whole()? {
            return Ok(None);
        }
        let made = self.made_at()?;
        let kept = |forks: &Forks| {
            made.as_ref()
                .and_then(|made| forks.told_by(made, &self.repo, (base, head)))
        };
        match self.parted((base, head), made, kept)? {
            Parted::At(commit) => Ok(Some(commit)),
            Parted::Apart => Err(self.odd(base, head, "they share no commit")),
            Parted::NotHere => Ok(None),
        }
    }

    /// Whether it holds each of `commits`.
    pub fn has(&self, commits: &[&Sha]) -> Result<bool> {
        if !self.whole()? {
            return Ok(false);
        }
        for commit in commits {
            let named = Ancestry::named(self, commit.as_str());
            let named = named.map_err(|source| GitHubError::Run {
                command: format!("git rev-parse {commit}"),
                source,
            })?;
            if named.is_none() {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// The parents of `commit`, first parent first; none where it lacks that one.
    pub fn parents(&self, commit: &Sha) -> Result<Option<Vec<Sha>>> {
        if !self.has(&[commit])? {
            return Ok(None);
        }
        let printed =
            self.git(&["rev-list", "--parents", "--max-count=1", commit.as_str()])?;
        let parents = printed.split_whitespace().skip(1);
        parents
            .map(|parent| self.sha(parent))
            .collect::<Result<_>>()
            .map(Some)
    }

    /// The commits that `head` holds and `base` lacks, the oldest first, as GitHub lists those of a request; none where it
    /// lacks one of the two.
    pub(crate) fn commits(&self, base: &Sha, head: &Sha) -> Result<Option<Commits>> {
        if !self.has(&[base, head])? {
            return Ok(None);
        }
        // One more than a list holds tells that there are too many.
        let most = format!("--max-count={}", MOST_COMMITS + 1);
        let printed = self.git(&[
            "rev-list",
            "--reverse",
            &most,
            head.as_str(),
            &format!("^{base}"),
        ])?;
        if printed.lines().count() > MOST_COMMITS {
            return Ok(Some(Commits::TooMany));
        }
        let listed = printed.lines().map(|commit| self.sha(commit));
        listed
            .collect::<Result<_>>()
            .map(|listed| Some(Commits::Listed(listed)))
    }

    /// How many commits `head` holds that `base` lacks; none where it lacks one of the two.
    pub(crate) fn ahead(&self, base: &Sha, head: &Sha) -> Result<Option<u64>> {
        if !self.has(&[base, head])? {
            return Ok(None);
        }
        let printed =
            self.git(&["rev-list", "--count", head.as_str(), &format!("^{base}")])?;
        let count = printed.trim().parse();
        count
            .map(Some)
            .map_err(|_| self.odd(base, head, printed.trim()))
    }

    /// Whether the ref `name` is that of one of `bases`.
    fn is_of(name: &str, bases: &BTreeSet<String>) -> bool {
        name.strip_prefix(BASES)
            .is_some_and(|base| bases.contains(base))
    }

    /// Lets go what it holds beside `wanted` and the commits that stay. The name of a base that is `gone` goes with them: its
    /// commit would pass for the newest one.
    fn keep(
        &self,
        wanted: &BTreeMap<String, String>,
        gone: &BTreeSet<String>,
    ) -> Result<()> {
        let held = self.git(&["for-each-ref", "--format=%(objectname) %(refname)"])?;
        let held = held.lines().filter_map(|line| line.split_once(' '));
        let goes = held.filter(|(commit, name)| {
            let stays = self.stays.holds(commit) && !Mirror::is_of(name, gone);
            !wanted.contains_key(*name) && !stays
        });
        for (_, name) in goes {
            self.git(&["update-ref", "-d", name])?;
        }
        Ok(())
    }

    /// Fetches each of `wanted`, by the name it gets here.
    fn bring(&self, wanted: &BTreeMap<String, String>) -> Result<()> {
        if wanted.is_empty() {
            return Ok(());
        }
        let refs: Vec<String> = wanted
            .iter()
            .map(|(to, from)| format!("+{from}:{to}"))
            .collect();
        self.asks(&FETCH, &refs).map(drop)
    }

    /// Those of `bases` that the repository has not.
    fn gone(&self, bases: &BTreeSet<String>) -> Result<BTreeSet<String>> {
        let refs: Vec<String> =
            bases.iter().map(|base| format!("{BASES}{base}")).collect();
        let stand = self.asks(&["ls-remote", "--quiet"], &refs)?;
        let stand: BTreeSet<&str> = stand
            .lines()
            .filter_map(|line| line.split_once('\t')?.1.strip_prefix(BASES))
            .collect();
        let gone = bases.iter().filter(|base| !stand.contains(base.as_str()));
        Ok(gone.cloned().collect())
    }

    /// Runs git's `call` against the repository for `refs`.
    fn asks(&self, call: &[&str], refs: &[String]) -> Result<String> {
        let settings = self.source.settings();
        let mut args: Vec<&str> = settings
            .iter()
            .flat_map(|one| ["-c", one.as_str()])
            .collect();
        args.extend(call);
        args.push(&self.address);
        args.extend(refs.iter().map(String::as_str));
        self.git(&args)
    }

    /// The git folder that holds it.
    pub fn git_dir(&self) -> &Path {
        &self.path
    }

    /// Where each base and each head it holds stood when it was fetched last.
    pub fn refs(&self) -> Result<Refs> {
        let held = self.git(&["for-each-ref", "--format=%(objectname) %(refname)"])?;
        let refs = held.lines().filter_map(|line| line.split_once(' '));
        let refs = refs.map(|(commit, name)| Ok((name.to_owned(), self.sha(commit)?)));
        Ok(Refs(refs.collect::<Result<_>>()?))
    }

    /// The commit `base` stood at when it was fetched last.
    pub fn base(&self, base: &str) -> Result<Sha> {
        self.commit(&format!("{BASES}{base}"))
    }

    /// The head of the pull request `n` when it was fetched last.
    pub fn head(&self, n: u64) -> Result<Sha> {
        self.commit(&format!("{HEADS}{n}"))
    }

    /// What merging `head` into `base` gives.
    pub fn merge(&self, base: &Sha, head: &Sha) -> Result<Merging> {
        Merging::of(&self.path, base.as_str(), head.as_str())
    }

    /// What merging the second into the first of each of `pairs` gives, an answer for each in their order.
    pub fn merges(&self, pairs: &[(&Sha, &Sha)]) -> Result<Vec<Result<Merging>>> {
        Merging::all(&self.path, pairs)
    }

    /// Whether `head` holds what the squash `landed` brought: merging one of its own commits into the base before `landed`
    /// gives exactly the files of `landed`. Of these the newest [`OWN`] are tried.
    pub fn holds_squash(&self, landed: &Sha, head: &Sha) -> Result<bool> {
        let printed = self.git(&["rev-list", "--parents", "-n", "1", landed.as_str()])?;
        let Some(before) = printed.split_whitespace().nth(1) else {
            return Ok(false);
        };
        let before = self.sha(before)?;
        let tree = self.git(&["rev-parse", "--verify", &format!("{landed}^{{tree}}")])?;
        let (most, since) = (format!("--max-count={OWN}"), format!("^{before}"));
        let own = self.git(&["rev-list", &most, head.as_str(), &since])?;
        let own: Vec<Sha> = own
            .lines()
            .map(|commit| self.sha(commit))
            .collect::<Result<_>>()?;
        let pairs: Vec<(&Sha, &Sha)> =
            own.iter().map(|commit| (&before, commit)).collect();
        for merging in self.merges(&pairs)? {
            if matches!(merging?, Merging::Clean(gives) if gives == tree.trim()) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// The commit that `head` merged into `base` by `method` would give, which no ref holds; none where the two conflict.
    pub fn merged(
        &self,
        base: &Sha,
        head: &Sha,
        method: MergeMethod,
    ) -> Result<Option<Sha>> {
        let Merging::Clean(tree) = self.merge(base, head)? else {
            return Ok(None);
        };
        let mut args = vec![
            "-c",
            "user.name=co",
            "-c",
            "user.email=co@localhost",
            "commit-tree",
            &tree,
        ];
        args.extend(["-m", "A merge that is tried", "-p", base.as_str()]);
        if method == MergeMethod::Merge {
            args.extend(["-p", head.as_str()]);
        }
        self.sha(self.git(&args)?.trim()).map(Some)
    }

    /// The commit of the base on which the request that ended at `head` landed, the last of it as `landed`. A squash and
    /// a merge add one commit there. A rebase adds a copy of each of the request's own, which keeps its author, moment
    /// and subject, all at one moment. None where a copy has another moment, since a merge before this one may have
    /// brought it, and where merging `head` there doesn't give the files of `landed`.
    fn start(&self, landed: &Sha, head: &Sha) -> Result<Option<Sha>> {
        let before = self.commit(&format!("{landed}^1"))?;
        let parents = self.git(&["rev-list", "--parents", "-n", "1", landed.as_str()])?;
        if parents.split_whitespace().nth(2).is_some() {
            return Ok(Some(before));
        }
        let Some(met) = self.fork(&before, head)? else {
            return Ok(None);
        };
        let since = format!("^{met}");
        let own = self.git(&["log", WRITTEN, head.as_str(), &since])?;
        let own: BTreeSet<&str> = own
            .lines()
            .filter_map(Step::of)
            .map(|step| step.written)
            .collect();
        let printed =
            self.git(&["log", "--first-parent", WRITTEN, landed.as_str(), &since])?;
        let steps: Vec<Step<'_>> = printed.lines().filter_map(Step::of).collect();
        let Some((last, below)) = steps.split_first() else {
            return Ok(None);
        };
        let copies = below
            .iter()
            .take_while(|step| own.contains(step.written))
            .count();
        let (copies, below) = below.split_at(copies);
        if copies.iter().any(|step| step.moment != last.moment) {
            return Ok(None);
        }
        let start = match below.first() {
            Some(step) => self.sha(step.commit)?,
            None => met,
        };
        let tree = self.git(&["rev-parse", "--verify", &format!("{landed}^{{tree}}")])?;
        let lands = matches!(self.merge(&start, head)?, Merging::Clean(gives) if gives == tree.trim());
        Ok(lands.then_some(start))
    }

    /// Whether `head` brings nothing of its own beyond `covered`: each step from there merges commits of the base in, which
    /// stands at `tip`, and differs from git's own merge in no file but those that conflict.
    fn only_takes_the_base(&self, covered: &Sha, head: &Sha, tip: &Sha) -> Result<bool> {
        let most = format!("--max-count={}", STEPS + 1);
        let printed = self.git(&[
            "log",
            "--first-parent",
            "--format=%H %T %P",
            &most,
            head.as_str(),
        ])?;
        for step in printed.lines() {
            let parts: Vec<&str> = step.split(' ').collect();
            match parts[..] {
                [commit, ..] if commit == covered.as_str() => return Ok(true),
                [_, tree, ours, theirs]
                    if self.is_mended(
                        tree,
                        &self.sha(ours)?,
                        &self.sha(theirs)?,
                        tip,
                    )? => {}
                _ => return Ok(false),
            }
        }
        Ok(false)
    }

    /// Whether `tree` is what merging `theirs`, a commit of the base that stands at `tip`, into `ours` gives, but for the
    /// files that conflict there.
    fn is_mended(&self, tree: &str, ours: &Sha, theirs: &Sha, tip: &Sha) -> Result<bool> {
        if self.fork(tip, theirs)?.as_ref() != Some(theirs) {
            return Ok(false);
        }
        Ok(match self.merge(ours, theirs)? {
            Merging::Clean(merged) => merged == tree,
            Merging::Conflicts { tree: left, files } => {
                let other =
                    self.git(&["diff-tree", "-r", "-z", "--name-only", &left, tree])?;
                let mut other = other.split('\0').filter(|file| !file.is_empty());
                other.all(|file| files.iter().any(|conflicts| conflicts == file))
            }
        })
    }

    /// Where `head` left `base`, as `kept` finds it, else as git tells it, kept from then on as told by the copy that was
    /// made at `made`. Of several who ask at once, one asks git.
    fn parted(
        &self,
        pair: (&Sha, &Sha),
        made: Option<FileStamp>,
        kept: impl Fn(&Forks) -> Option<Sha>,
    ) -> Result<Parted> {
        let Some(forks) = self.forks else {
            return self.asked(pair);
        };
        if let Some(kept) = kept(forks) {
            return Ok(Parted::At(kept));
        }
        forks.in_turn(&self.repo, pair, || {
            if let Some(kept) = kept(forks) {
                return Ok(Parted::At(kept));
            }
            let parted = self.asked(pair)?;
            if let Parted::At(commit) = &parted {
                forks.keep(&self.repo, pair, (commit, made));
            }
            Ok(parted)
        })
    }

    /// Where git tells that `head` left `base`.
    fn asked(&self, (base, head): (&Sha, &Sha)) -> Result<Parted> {
        let failed = |source| GitHubError::Run {
            command: format!("git merge-base {base} {head}"),
            source,
        };
        Ok(
            match Ancestry::fork(self, base.as_str(), head.as_str()).map_err(failed)? {
                Fork::At(commit) => Parted::At(self.sha(&commit)?),
                Fork::Apart => Parted::Apart,
                Fork::NotHere => Parted::NotHere,
            },
        )
    }

    /// Where `head` left `base`; none where the two share no commit. What another copy told of them is told also where this
    /// one lacks them: [`Mirror::has`] says whether it does.
    pub fn fork(&self, base: &Sha, head: &Sha) -> Result<Option<Sha>> {
        let kept = |forks: &Forks| forks.of(&self.repo, (base, head));
        match self.parted((base, head), self.made_at()?, kept)? {
            Parted::At(commit) => Ok(Some(commit)),
            Parted::Apart => Ok(None),
            Parted::NotHere => Err(GitHubError::Shape {
                what: format!("the copy of {} for {base} and {head}", self.repo),
                answer: "it lacks one of them".to_owned(),
            }),
        }
    }

    /// What `git grep` with `how` prints of the files that `paths` name at `commit`, which [`Mirror::hold`] holds, a
    /// line each without the commit's name; none where nothing matches.
    pub fn grep(
        &self,
        commit: &Sha,
        paths: &[&str],
        how: &[&str],
    ) -> Result<Vec<String>> {
        let mut args = vec!["grep", "--no-color", "-I"];
        args.extend(how);
        args.extend(["--end-of-options", commit.as_str(), "--"]);
        args.extend(paths);
        let failed = |source| GitHubError::Run {
            command: format!("git {}", args.join(" ")),
            source,
        };
        let done = self.git.process.run(&self.command(&args)).map_err(failed)?;
        if done.code == Some(1) && done.stderr.is_empty() {
            return Ok(Vec::new());
        }
        let done = done.checked().map_err(failed)?;
        let prefix = format!("{commit}:");
        let printed = String::from_utf8_lossy(&done.stdout);
        let line = |line: &str| line.strip_prefix(&prefix).unwrap_or(line).to_owned();
        Ok(printed.lines().map(line).collect())
    }

    /// Every commit that the one named `commit` holds, itself too.
    pub fn history(&self, commit: &str) -> Result<HashSet<Sha>> {
        let printed = self.git(&["rev-list", "--end-of-options", commit])?;
        printed.lines().map(|held| self.sha(held)).collect()
    }

    /// The commits that brought the base from `since` to `tip`, the oldest first: of a merge its own commit alone.
    pub fn landings(&self, since: &Sha, tip: &Sha) -> Result<Vec<Sha>> {
        let range = format!("{since}..{tip}");
        let printed = self.git(&["rev-list", "--first-parent", "--reverse", &range])?;
        printed.lines().map(|commit| self.sha(commit)).collect()
    }

    /// The commits that brought the base from `since` to `tip`, the oldest first, with the files each changed.
    pub fn brought(&self, since: &str, tip: &str) -> Result<Vec<Arrived>> {
        let range = format!("{since}..{tip}");
        let shape = [
            "--first-parent",
            "-m",
            "--reverse",
            "--name-only",
            "-z",
            "--format=%x00%H",
        ];
        let printed =
            self.git(&[&["log"], &shape[..], &["--end-of-options", &range]].concat())?;
        // Nothing stands before the name of each, and each file and the name end with a zero byte.
        let mut words = printed.split('\0');
        let mut landed: Vec<(&str, Vec<String>)> = Vec::new();
        while let Some(word) = words.next() {
            match landed.last_mut() {
                Some((_, files)) if !word.is_empty() => {
                    files.push(word.strip_prefix('\n').unwrap_or(word).to_owned());
                }
                _ => landed.extend(words.next().map(|commit| (commit, Vec::new()))),
            }
        }
        let arrived = landed.into_iter().map(|(commit, files)| {
            self.sha(commit).map(|commit| Arrived { commit, files })
        });
        arrived.collect()
    }

    /// The file that says that the copy stands. It is written last and removed first, so a copy whose making or removal was
    /// cut short is made again.
    fn stands(&self) -> PathBuf {
        self.path.join("info/attributes")
    }

    /// The file that says that the copy stands, as it was written when the copy was made; none where there is no copy.
    pub(crate) fn made_at(&self) -> Result<Option<FileStamp>> {
        FileStamp::of(&self.stands()).map_err(|error| self.unmade(&error))
    }

    /// Whether the copy stands.
    fn made(&self) -> bool {
        self.stands().exists()
    }

    /// The turn to write to the copy, which one has at a time: another's fetch may make it anew, or throw away what no ref holds
    /// yet. It is waited for as long as one git may take. Its file lies beside the copy, which goes as a whole.
    fn locks(&self) -> Result<FileLock> {
        let path = self.path.with_extension("lock");
        if let Some(folder) = path.parent() {
            folder.make_own().map_err(|error| self.unmade(&error))?;
        }
        let lock = FileLock::open_within(&path, self.git.deadline);
        lock.map_err(|error| self.unmade(&error))?.ok_or_else(|| {
            self.unmade(&io::Error::new(
                io::ErrorKind::TimedOut,
                "another fetch into it goes on",
            ))
        })
    }

    /// Whether the copy stands and did not grow by [`GROWN`] since its first fetch.
    fn serves(&self) -> Result<bool> {
        if !self.made() {
            return Ok(false);
        }
        let first = fs::read_to_string(self.path.join(FIRST)).unwrap_or_default();
        Ok(self.size()? < first.parse().unwrap_or(0) + GROWN)
    }

    /// Makes the copy where there is none, and anew where it grew by [`GROWN`] since its first fetch. Nobody else writes to it
    /// until the lock goes.
    fn open(&self) -> Result<FileLock> {
        let held = self.locks()?;
        if self.serves()? {
            return Ok(held);
        }
        let stood = fs::remove_file(self.stands()).if_there();
        stood.map_err(|error| self.unmade(&error))?;
        let gone = fs::remove_dir_all(&self.path).if_there();
        gone.map_err(|error| self.unmade(&error))?;
        self.path.make_own().map_err(|error| self.unmade(&error))?;
        self.git(&["init", "--quiet", "--bare", "--template=", "."])?;
        Merging::prepare(&self.path).map_err(|error| self.unmade(&error))?;
        Ok(held)
    }

    /// How much its objects take, in KiB.
    fn size(&self) -> Result<u64> {
        let counted = self.git(&["count-objects", "-v"])?;
        let sizes = counted.lines().filter_map(|line| line.split_once(": "));
        let sizes = sizes
            .filter(|(name, _)| ["size", "size-pack", "size-garbage"].contains(name));
        Ok(sizes.filter_map(|(_, size)| size.parse::<u64>().ok()).sum())
    }

    fn unmade(&self, error: &io::Error) -> GitHubError {
        GitHubError::Failed {
            command: format!("making {}", self.path.display()),
            stderr: error.to_string(),
        }
    }

    /// The commit that `name` stands for: a ref is read from its file, and git asked for any other word.
    fn commit(&self, name: &str) -> Result<Sha> {
        if let Some(commit) = RefFiles(&self.path).commit(name) {
            return Ok(commit);
        }
        let printed =
            self.git(&["rev-parse", "--verify", &format!("{name}^{{commit}}")])?;
        self.sha(printed.trim())
    }

    fn sha(&self, printed: &str) -> Result<Sha> {
        printed.parse().map_err(|_| GitHubError::Shape {
            what: format!("a commit of {}", self.path.display()),
            answer: printed.to_owned(),
        })
    }

    fn git(&self, args: &[&str]) -> Result<String> {
        self.command(args).answer(&self.git.process)
    }

    fn command(&self, args: &[&str]) -> Command<'_> {
        self.git.command(args).cwd(&self.path)
    }
}
