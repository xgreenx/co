//! What GitHub shows to a stranger.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    path::Path,
    sync::Arc,
    time::Duration,
};

use co_core::{
    Command,
    CommandRunner,
    Done,
    Env,
    Repo,
    Sha,
    SteadyGit,
    System,
    Wording,
};

use super::{
    GITHUB as ADDRESS,
    Stays,
    git::Git,
};
use crate::begun::Begun;

/// How long GitHub has to name its branches, and to hand out a commit.
const NAMES: Duration = Duration::from_secs(20);
const FETCH: Duration = Duration::from_secs(60);

/// What git says where GitHub asks a stranger to sign in: the repository is private, or there is none.
const HIDDEN: Wording = Wording::new("could not read Username", EXIT);

/// What git says where GitHub knows who asks, and does not let them read the repository or refuses the sign-in.
const UNREAD: [Wording; 2] = [
    Wording::new("Repository not found", EXIT),
    Wording::new("Authentication failed", EXIT),
];
/// Why git's words are read.
const EXIT: &str = "git ends with 128 for each failure of a question";

/// GitHub, asked as somebody it does not know.
pub(crate) struct GitHub<'a> {
    pub(crate) address: &'a str,
    pub(crate) runner: &'a dyn CommandRunner,
}

/// What it shows of a repository now.
#[derive(Clone)]
pub(crate) struct Shown {
    /// The head of `main`, or of the default branch where there is no `main`. The clone holds it then.
    pub(crate) main: Sha,
    /// The commit of each ref, by its name: of the branches, the tags and the pull requests, closed ones too.
    refs: BTreeMap<String, Sha>,
    /// Whether no stranger reads the repository.
    pub(crate) private: bool,
}

impl Shown {
    /// The commits of all of them.
    pub(crate) fn heads(&self) -> BTreeSet<Sha> {
        self.refs.values().cloned().collect()
    }

    /// The branch whose head `commit` is, else the pull request, as `pull/7`.
    pub(crate) fn headed(&self, commit: &Sha) -> Option<String> {
        let branch = self.branches().find(|(_, head)| *head == commit);
        let branch = branch.map(|(name, _)| name.to_owned());
        branch.or_else(|| {
            let mut requests = self.requests();
            let (number, _) = requests.find(|(_, head)| *head == commit)?;
            Some(format!("pull/{number}"))
        })
    }

    /// Each branch with its head.
    fn branches(&self) -> impl Iterator<Item = (&str, &Sha)> {
        let refs = self.refs.iter();
        refs.filter_map(|(name, head)| Some((name.strip_prefix("refs/heads/")?, head)))
    }

    /// The head of each branch and the commit of each tag: who may write to the repository alone makes one.
    fn written(&self) -> BTreeSet<Sha> {
        let tags = self.refs.iter().filter_map(|(name, id)| {
            name.strip_prefix("refs/tags/")?;
            // A tag with a text of its own is no commit: the name with `^{}` has the one that it stands on.
            let is_text = self.refs.contains_key(&format!("{name}^{{}}"));
            (!is_text).then_some(id)
        });
        let heads = self.branches().map(|(_, head)| head);
        heads.chain(tags).cloned().collect()
    }

    /// Each pull request with its head.
    fn requests(&self) -> impl Iterator<Item = (u64, &Sha)> {
        Heads::numbered(&self.refs)
    }
}

/// The commit at which GitHub holds each branch, tag and pull request of a repository, closed ones too.
#[derive(Clone, Debug)]
pub struct Heads(BTreeMap<String, Sha>);

impl Heads {
    /// Those of `repo` at `address`, asked with `runner`: of a private one as this machine's user.
    pub fn now(
        address: &str,
        runner: &dyn CommandRunner,
        repo: &Repo,
    ) -> Result<Heads, Stays> {
        let github = GitHub { address, runner };
        // No clone is asked: git runs outside each.
        let git = Git::of(Path::new("/"), runner);
        github.refs(&git, (repo, true)).map(|(refs, _)| Heads(refs))
    }

    /// The commits of all of them.
    pub fn commits(&self) -> BTreeSet<Sha> {
        self.0.values().cloned().collect()
    }

    /// That of the default branch; none in an empty repository.
    pub fn main(&self) -> Option<&Sha> {
        self.0.get("HEAD")
    }

    /// The numbers of the pull requests whose head is `commit`.
    pub fn requests(&self, commit: &Sha) -> Vec<u64> {
        let requests = Heads::numbered(&self.0).filter(|(_, head)| *head == commit);
        requests.map(|(number, _)| number).collect()
    }

    /// Each pull request among `refs`, with its head.
    fn numbered(refs: &BTreeMap<String, Sha>) -> impl Iterator<Item = (u64, &Sha)> {
        refs.iter().filter_map(|(name, head)| {
            let number = name.strip_prefix("refs/pull/")?.strip_suffix("/head")?;
            Some((number.parse().ok()?, head))
        })
    }
}

/// What GitHub shows of a repository, asked for on a thread of its own while the files of a run are read.
#[derive(Clone)]
pub struct Look {
    shown: Begun<Result<Shown, Stays>>,
    /// Where it is asked, by what, and for which repository.
    address: String,
    runner: Arc<dyn CommandRunner + Send + Sync>,
    repo: Repo,
}

impl Look {
    /// Asks `address` for `repo` with `runner`; the clone gets the head of its default branch. A private one may leave where the settings
    /// say which ones stay: `privately`.
    pub fn begin(
        address: &str,
        runner: Arc<dyn CommandRunner + Send + Sync>,
        clone: &Path,
        (repo, privately): (&Repo, bool),
    ) -> Look {
        let asked = (address.to_owned(), Arc::clone(&runner), repo.clone());
        let clone = clone.to_owned();
        let shown = Begun::by(move || {
            let (address, runner, repo) = asked;
            let github = GitHub {
                address: &address,
                runner: &*runner,
            };
            github.shown(&Git::of(&clone, &*runner), (&repo, privately))
        });
        Look {
            shown,
            address: address.to_owned(),
            runner,
            repo: repo.clone(),
        }
    }

    /// Asks GitHub itself for `repo`, the repository of `clone`, a private one as this machine's user.
    pub fn now(clone: &Path, repo: &Repo) -> Look {
        let runner = Arc::new(System::default());
        Look::begin(ADDRESS, runner, clone, (repo, true))
    }

    /// What it shows, once it said so.
    pub(crate) fn came(&self) -> Result<Shown, Stays> {
        let came = self.shown.came().cloned();
        came.unwrap_or_else(|| Err(Stays::Shut("GitHub does not answer".to_owned())))
    }

    /// `commit` and those before it that no branch and no tag of the repository holds: who may write there alone makes one,
    /// and anybody a pull request of its commits. One whose commit `clone` lacks counts for nothing.
    pub fn beyond_branches(
        &self,
        clone: &Path,
        commit: &Sha,
    ) -> Result<BTreeSet<Sha>, Stays> {
        let shown = self.came()?;
        Git::of(clone, &SteadyGit::default()).beyond(commit, &shown.written())
    }

    /// The same, once `clone` has the commit of each branch and tag: it fetches those that it lacks, and no ref of it changes.
    pub fn beyond_every_branch(
        &self,
        clone: &Path,
        commit: &Sha,
    ) -> Result<BTreeSet<Sha>, Stays> {
        let shown = self.came()?;
        let heads = shown.written();
        let git = Git::of(clone, &*self.runner);
        let held = git.here_of(&heads)?;
        let lacks: Vec<&Sha> = heads.difference(&held).collect();
        if !lacks.is_empty() {
            let github = GitHub {
                address: &self.address,
                runner: &*self.runner,
            };
            github.fetch(&git, (&self.repo, shown.private), &lacks)?;
        }
        git.beyond(commit, &heads)
    }

    /// Those of `own`, `commit` and some before it, that no pull request says whose they are, by its head or below, and that
    /// were not made in `clone` either. None in a private repository, where no stranger pushes.
    pub fn unclaimed(
        &self,
        clone: &Path,
        commit: &Sha,
        own: &BTreeSet<Sha>,
    ) -> Result<BTreeSet<Sha>, Stays> {
        let shown = self.came()?;
        if shown.private {
            return Ok(BTreeSet::new());
        }
        let heads = shown.requests().map(|(_, head)| head);
        let heads = heads.filter(|head| own.contains(*head)).cloned().collect();
        let git = Git::of(clone, &*self.runner);
        let (beyond, made) = (git.beyond(commit, &heads)?, git.made()?);
        let left = own
            .iter()
            .filter(|one| beyond.contains(*one) && !made.contains(*one));
        Ok(left.cloned().collect())
    }

    /// The numbers of the pull requests, closed ones too, whose head is one of `commits`.
    pub fn requests(&self, commits: &BTreeSet<Sha>) -> Result<Vec<u64>, Stays> {
        let shown = self.came()?;
        let headed = shown.requests().filter(|(_, head)| commits.contains(*head));
        Ok(headed.map(|(number, _)| number).collect())
    }
}

impl GitHub<'_> {
    /// Runs git in `folder` with no helper, no settings and no question, so it has no sign-in to offer. It goes by the
    /// address's scheme alone, which is https for GitHub.
    fn ask(
        &self,
        folder: &Path,
        words: &[&str],
        deadline: Duration,
    ) -> Result<Done, Stays> {
        let scheme = self.address.split(':').next().unwrap_or_default();
        let env = [
            ("PATH", "/usr/bin:/bin"),
            ("HOME", "/var/empty"),
            ("GIT_CONFIG_GLOBAL", "/dev/null"),
            ("GIT_CONFIG_NOSYSTEM", "1"),
            ("GIT_TERMINAL_PROMPT", "0"),
            ("GIT_ASKPASS", "/usr/bin/false"),
            ("GIT_ALLOW_PROTOCOL", scheme),
        ];
        let env = Env(env
            .map(|(name, value)| (name.into(), value.into()))
            .into_iter()
            .collect());
        let argv = ["/usr/bin/git", "-c", "credential.helper="]
            .iter()
            .chain(words);
        let command = Command::new(argv.map(|word| (*word).to_owned()), deadline);
        let done = self.runner.run(&command.cwd(folder).env(env));
        done.map_err(|error| {
            tracing::warn!(%error, "co run: GitHub does not say what it shows");
            Stays::Shut("GitHub does not answer".to_owned())
        })
    }

    /// Where `repo` is, what git says to a stranger who asks for its names, and whether it hides them.
    fn named(&self, repo: &Repo) -> Result<(String, Done, bool), Stays> {
        let from = format!("{}/{repo}", self.address);
        let asked = self.ask(Path::new("/"), &["ls-remote", &from], NAMES)?;
        let private = HIDDEN.is_in(&asked.said());
        Ok((from, asked, private))
    }

    /// Whether no stranger reads `repo`.
    pub(crate) fn hides(&self, repo: &Repo) -> Result<bool, Stays> {
        let (_, asked, private) = self.named(repo)?;
        match private || asked.succeeded() {
            true => Ok(private),
            false => Err(Stays::Shut("GitHub does not answer".to_owned())),
        }
    }

    /// What it shows of `repo`. The head of its default branch is in the clone then: without it, what the clone has of that
    /// branch would count as shown to nobody. `privately` asks for a private one once more as this machine's user,
    /// who signs in.
    pub(crate) fn shown(
        &self,
        git: &Git<'_>,
        (repo, privately): (&Repo, bool),
    ) -> Result<Shown, Stays> {
        let (refs, private) = self.refs(git, (repo, privately))?;
        let Some(main) = refs.get("HEAD").cloned() else {
            return Err(Stays::here("its repository has no default branch"));
        };
        if !git.holds(&main)? {
            self.fetch(git, (repo, private), &[&main])?;
        }
        Ok(Shown {
            main,
            refs,
            private,
        })
    }

    /// The commit of each ref of `repo`, by its name, and whether no stranger reads it. `privately` is as for
    /// [`GitHub::shown`].
    fn refs(
        &self,
        git: &Git<'_>,
        (repo, privately): (&Repo, bool),
    ) -> Result<(BTreeMap<String, Sha>, bool), Stays> {
        let (from, mut asked, private) = self.named(repo)?;
        if private && !privately {
            return Err(Stays::here("GitHub shows its repository to no stranger"));
        }
        if private {
            asked = git.signed_in(Path::new("/"), &["ls-remote", &from], NAMES)?;
            let said = asked.said();
            if HIDDEN.is_in(&said) {
                // What the program that signs in said comes first: it is there, and failed.
                let errors = String::from_utf8_lossy(&asked.stderr);
                let before = errors
                    .lines()
                    .map(str::trim)
                    .take_while(|line| !HIDDEN.is_in(line))
                    .find(|line| !line.is_empty());
                if let Some(why) = before {
                    let why: String = why.chars().take(200).collect();
                    return Err(Stays::Unsigned(why));
                }
                return Err(Stays::here(
                    "git has no sign-in for https at GitHub on this machine, and its repository is private",
                ));
            }
            if UNREAD.iter().any(|unread| unread.is_in(&said)) {
                return Err(Stays::here(
                    "this machine's sign-in to GitHub does not read its repository",
                ));
            }
        }
        if !asked.succeeded() {
            return Err(Stays::Shut("GitHub does not answer".to_owned()));
        }
        let named = String::from_utf8_lossy(&asked.stdout);
        let refs: BTreeMap<String, Sha> = named
            .lines()
            .filter_map(|line| line.split_once('\t'))
            .filter_map(|(commit, name)| Some((name.to_owned(), commit.parse().ok()?)))
            .collect();
        Ok((refs, private))
    }

    /// Brings `commits` of `repo` into the clone. It writes no ref and no FETCH_HEAD, so a member's clone looks as before.
    fn fetch(
        &self,
        git: &Git<'_>,
        (repo, private): (&Repo, bool),
        commits: &[&Sha],
    ) -> Result<(), Stays> {
        let from = format!("{}/{repo}", self.address);
        let mut words = vec![
            "-c",
            "gc.auto=0",
            "fetch",
            "--quiet",
            "--no-tags",
            "--no-write-fetch-head",
            "--no-recurse-submodules",
            &from,
        ];
        words.extend(commits.iter().map(|commit| commit.as_str()));
        let fetched = match private {
            true => git.signed_in(git.clone, &words, FETCH)?,
            false => self.ask(git.clone, &words, FETCH)?,
        };
        match fetched.succeeded() {
            true => Ok(()),
            false => Err(Stays::Shut(
                "GitHub does not hand out its branches".to_owned(),
            )),
        }
    }
}
