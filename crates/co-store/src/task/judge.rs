//! Whose merge a pull request is, judged one way for its merge and for all that tell of it.

use std::{
    collections::BTreeMap,
    fmt,
    sync::{
        Arc,
        Mutex,
    },
    time::Duration,
};

use co_core::{
    Changed,
    Critical,
    Decision,
    Group,
    HeldBy,
    MergeTable,
    NamesChange,
    PullRequestRef,
    Repo,
    Ruling,
    Sha,
    Verdict,
    VersionMove,
    Whole as _,
    company::OWNER_WORD,
};
use co_github::{
    Commit,
    CommitError,
    FileDiff,
    GitHub,
    GitHubError,
    Proof,
};
use indexmap::IndexMap;
use jiff::Timestamp;

use super::{
    Carries,
    Task,
    Turns,
    pins::PinMove,
};

/// What the tasks that link a pull request say of its merge.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Said {
    /// The checks that each approve counted at its head says, by its reviewer's role.
    approves: BTreeMap<String, Vec<String>>,
    /// Why a task asks the owner about it.
    asking: Option<Critical>,
    /// The version to which it moves the company and nothing else, tried at its head.
    version: Option<VersionMove>,
}

impl Said {
    /// Whether an approve of `role` says `check`.
    pub fn holds(&self, role: &str, check: &str) -> bool {
        let checks = self.approves.get(role);
        checks.is_some_and(|checks| checks.iter().any(|said| said == check))
    }

    /// Whether `role` approved its head.
    pub fn has_approved(&self, role: &str) -> bool {
        self.approves.contains_key(role)
    }

    /// The version to which it moves the company and nothing else, tried at its head, where `table` has one merge into `repo`
    /// with no review.
    pub fn version(&self, table: &MergeTable, repo: &Repo) -> Option<&VersionMove> {
        let tried = self.version.as_ref();
        tried.filter(|_| table.takes_tried_versions(repo))
    }

    /// Whether nothing waits for `check` of `role` by `table` in `repo`: an approve says it, or it is a version that needs no
    /// review.
    pub fn passes(
        &self,
        (table, repo): (&MergeTable, &Repo),
        role: &str,
        check: &str,
    ) -> bool {
        self.version(table, repo).is_some() || self.holds(role, check)
    }

    /// Whether the owner said yes to its head.
    pub fn is_by_the_owner(&self) -> bool {
        self.approves.contains_key(OWNER_WORD)
    }

    /// Whose merge one is by the table's `ruling`: the owner's too while a task asks them.
    pub fn over(&self, ruling: Ruling) -> Ruling {
        match ruling {
            Ruling::Owner(why) => Ruling::Owner(why),
            others => self.unasked(others),
        }
    }

    /// Whether the merge of a change of `files` in `repo` is the owner's by `table`, whatever the roles that did not approve
    /// yet say.
    pub fn is_owners(
        &self,
        table: &MergeTable,
        repo: &Repo,
        files: &[Changed<'_>],
    ) -> bool {
        self.at_best(table, repo, files).is_owners()
    }

    /// The roles that may still leave the merge of a change of `files` in `repo` to the company by `table`: it waits for a check
    /// of theirs, and they did not approve its head yet. None where it is the owner's whatever they say.
    pub fn awaited(
        &self,
        table: &MergeTable,
        repo: &Repo,
        files: &[Changed<'_>],
    ) -> Vec<Group> {
        if self.is_owners(table, repo, files) {
            return Vec::new();
        }
        let roles = table.awaited(repo, files, |role, check| {
            self.passes((table, repo), role, check)
        });
        let silent = roles.into_iter().filter(|role| !self.has_approved(role));
        silent.map(|role| vec![role]).collect()
    }

    /// Whose merge a change of `files` in `repo` is by `table`, where each role that did not approve yet says every check.
    pub fn at_best(
        &self,
        table: &MergeTable,
        repo: &Repo,
        files: &[Changed<'_>],
    ) -> Ruling {
        self.over(table.ruling(repo, files, |role, check| {
            !self.has_approved(role) || self.passes((table, repo), role, check)
        }))
    }

    /// Whose merge a change of `files` in `repo` is by `table` and by what the approves say; the owner's where the list may be
    /// cut short. `pin` tells the facts of a pinned line's move, asked only where the table leaves the merge to the owner.
    pub fn ruled(
        &self,
        table: &MergeTable,
        repo: &Repo,
        files: Option<&[FileDiff]>,
        pin: impl FnOnce(&[FileDiff]) -> Result<Pin, GitHubError>,
    ) -> Result<Ruling, GitHubError> {
        let Some(files) = files else {
            return Ok(Ruling::Owner(Critical::Unlisted));
        };
        let changed: Vec<Changed<'_>> = files.iter().map(Changed::from).collect();
        let ruling = table.ruling(repo, &changed, |role, check| {
            self.passes((table, repo), role, check)
        });
        let asked = matches!(
            ruling,
            Ruling::Owner(Critical::Path {
                why: HeldBy::Asked { .. },
                ..
            })
        );
        Ok(match ruling {
            _ if asked && pin(files)?.groups().is_some() => self.unasked(Ruling::Company),
            ruling => self.over(ruling),
        })
    }

    /// Whose merge one is that the table does not leave to the owner, by its `ruling`: the owner's while a task asks them.
    fn unasked(&self, ruling: Ruling) -> Ruling {
        match &self.asking {
            Some(why) => Ruling::Owner(why.clone()),
            None => ruling,
        }
    }
}

impl<C: Carries + ?Sized, N> Turns<'_, '_, C, N> {
    /// What counts at `sha` of `pr`: the checks that the last review of each role says there, where it approves of what the
    /// request changes there and of nothing less, and the reason of the first of `tasks`, open or closed, that links it and
    /// asks the owner about its merge.
    pub fn said<'a>(
        &mut self,
        pr: &impl NamesChange,
        sha: Option<&Sha>,
        tasks: impl IntoIterator<Item = &'a Task>,
    ) -> Result<Said, C::Error> {
        let tally = self.tally(&pr.subject(), sha, None)?;
        let reviews = tally.whole.reviews();
        let last: IndexMap<&str, &Verdict> = reviews
            .map(|((_, role), verdict)| (role, verdict))
            .collect();
        let approves = last
            .into_iter()
            .filter(|(_, last)| last.decision == Decision::Approve);
        Ok(Said {
            approves: approves
                .map(|(role, last)| (role.to_owned(), last.checks.clone()))
                .collect(),
            asking: tasks.into_iter().find_map(|task| task.owner_asked_for(pr)),
            version: self.task.version_tried(pr, sha).cloned(),
        })
    }
}

/// Who merges: the merge table over the files GitHub lists.
pub struct Judge<'a, G: ?Sized> {
    /// The table.
    pub table: &'a MergeTable,
    /// What lists the files.
    pub github: &'a G,
}

/// What the company's reviews say of a merged pull request.
pub trait Approvals {
    /// Whether `pr` had at `head` the approvals of every seat it needed; the error says why they were not read.
    fn approved(&self, pr: &PullRequestRef, head: &Sha) -> Result<bool, String>;
}

/// Approvals not read: where the store's reviews are not at hand, no pinned line moves on its own reviews.
#[derive(Clone, Copy, Debug)]
pub struct NoReviews;

impl Approvals for NoReviews {
    fn approved(&self, _: &PullRequestRef, _: &Sha) -> Result<bool, String> {
        Err("the company's reviews are not read here".to_owned())
    }
}

/// Approvals taken as given, for telling of a merge already made: whose merge it was by the four facts GitHub proves.
/// Never for a merge to come.
#[derive(Clone, Copy, Debug)]
pub struct MergedAlready;

impl Approvals for MergedAlready {
    fn approved(&self, _: &PullRequestRef, _: &Sha) -> Result<bool, String> {
        Ok(true)
    }
}

/// The most commits [`GitHub::merged`] lists: a longer way from the old commit to the new one is not read to its end.
const MERGED_MOST: usize = 100;

impl<G: ?Sized> fmt::Debug for Judge<'_, G> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Judge")
            .field("table", self.table)
            .finish_non_exhaustive()
    }
}

impl<G: GitHub + ?Sized> Judge<'_, G> {
    /// Whose merge `pr` is, when `said` holds the checks that count at its head. A list of files GitHub may have cut
    /// short leaves it to the owner.
    pub fn ruling(
        &self,
        pr: &PullRequestRef,
        said: &Said,
        approvals: &dyn Approvals,
    ) -> Result<Ruling, GitHubError> {
        self.over(pr, said, self.github.whole_files(pr)?.as_deref(), approvals)
    }

    /// Whose merge a change of `files` is, when `said` holds the checks that count; the owner's where the list may be cut
    /// short. A pinned line whose five facts hold, as `approvals` tells the fifth, waits for no check of a reviewer.
    pub fn over(
        &self,
        pr: &PullRequestRef,
        said: &Said,
        files: Option<&[FileDiff]>,
        approvals: &dyn Approvals,
    ) -> Result<Ruling, GitHubError> {
        said.ruled(self.table, &pr.repo, files, |files| {
            self.pin(&pr.repo, files, approvals)
        })
    }

    /// What [`Said::awaited`] tells of `pr`, which changes `files` and is the owner's so far; none where the list may be cut
    /// short.
    pub fn awaited(
        &self,
        pr: &PullRequestRef,
        said: &Said,
        files: Option<&[FileDiff]>,
    ) -> Vec<Group> {
        let files = files.unwrap_or_default();
        let changed: Vec<Changed<'_>> = files.iter().map(Changed::from).collect();
        said.awaited(self.table, &pr.repo, &changed)
    }

    /// What [`Judge::pin`] finds of a request in `repo`, whose list of files is read only where the table names a line
    /// of that repository; not a move of one where GitHub may have cut the list short.
    pub fn pin_of<F: AsRef<[FileDiff]>>(
        &self,
        repo: &Repo,
        files: impl FnOnce() -> Result<Option<F>, GitHubError>,
        approvals: &dyn Approvals,
    ) -> Result<Pin, GitHubError> {
        if !self.table.pins.iter().any(|pin| pin.repo == *repo) {
            return Ok(Pin::Not);
        }
        match files()? {
            Some(files) => self.pin(repo, files.as_ref(), approvals),
            None => Ok(Pin::Not),
        }
    }

    /// The five facts on which a change of `files` in `repo` moves a pinned line on that line's reviews alone: the four
    /// GitHub proves of the move and its new commit, and that each merge between its two commits had its reviews, as
    /// `approvals` says.
    pub fn pin(
        &self,
        repo: &Repo,
        files: &[FileDiff],
        approvals: &dyn Approvals,
    ) -> Result<Pin, GitHubError> {
        let proven = match self.moved(repo, files)? {
            Pin::Proven(proven) => proven,
            other => return Ok(other),
        };
        Ok(
            match self.unreviewed(&proven.commit, &proven.from, approvals)? {
                Some(lack) => Pin::Unproven(lack.to_string()),
                None => Pin::Proven(proven),
            },
        )
    }

    /// The four facts GitHub proves of a pinned line's move: it changes that one line and nothing else, its new commit is
    /// on main of the line's repository, only ahead of the one it named, and every check passed there, or passed on the
    /// same files before the merge ([`Commit::prove_early`]).
    fn moved(&self, repo: &Repo, files: &[FileDiff]) -> Result<Pin, GitHubError> {
        let pinned = |file: &FileDiff| {
            self.table
                .pins
                .iter()
                .find(|pin| pin.repo == *repo && pin.path == file.filename)
        };
        let Some(line) = files.iter().find_map(pinned) else {
            return Ok(Pin::Not);
        };
        let made = match files {
            [file] => PinMove::made(self.table, repo, file),
            _ => None,
        };
        let Some(PinMove { line, from, to }) = made else {
            return Ok(Pin::Unproven(format!(
                "it changes more than the `{}` line of {}",
                line.key, line.path
            )));
        };
        if !self.github.contains(&line.of, &from, to.as_str())? {
            return Ok(Pin::Unproven(format!(
                "{}@{to} is not only ahead of {from}",
                line.of
            )));
        }
        let commit = Commit {
            repo: line.of.clone(),
            rev: to,
        };
        let proof = match commit.prove_early(self.github) {
            Ok(proof) => proof,
            Err(CommitError::Unread { error, .. }) => return Err(*error),
            Err(why) => return Ok(Pin::Unproven(why.to_string())),
        };
        Ok(Pin::Proven(Proven {
            path: line.path.clone(),
            key: line.key.clone(),
            from,
            commit,
            proof,
            // `requires = []` asks for no review: an empty group would wait for an approve nobody can give.
            groups: Some(line.requires.clone())
                .filter(|group| !group.is_empty())
                .into_iter()
                .collect(),
        }))
    }

    /// The fact that fails of the version to which `moves` takes the company, in words, by which it would need its reviews after
    /// all; none where each holds: it is only ahead of the one before it, and each merge between the two had its reviews, as
    /// `approvals` says. One that the company goes back to has served, and is asked neither. An error where that was not read,
    /// which says nothing of the version.
    pub fn unfit(
        &self,
        moves: &VersionMove,
        approvals: &dyn Approvals,
    ) -> Result<Option<String>, UnfitError> {
        let VersionMove { of, from, to, .. } = moves;
        if moves.back {
            return Ok(None);
        }
        if !self.github.contains(of, from, to.as_str())? {
            return Ok(Some(format!("{of}@{to} is not only ahead of {from}")));
        }
        let commit = Commit {
            repo: of.clone(),
            rev: to.clone(),
        };
        match self.unreviewed(&commit, from, approvals)? {
            Some(Lack::Fact(fact)) => Ok(Some(fact)),
            Some(Lack::Unread(why)) => Err(UnfitError::Unread(why)),
            None => Ok(None),
        }
    }

    /// The merge into `commit`'s main after `from` that lacked its reviews, in words; none where each had them. A commit
    /// that came through no request counts as one without them.
    fn unreviewed(
        &self,
        commit: &Commit,
        from: &Sha,
        approvals: &dyn Approvals,
    ) -> Result<Option<Lack>, GitHubError> {
        let landed = self
            .github
            .merged(&commit.repo, commit.rev.as_str(), Some(from))?;
        if landed.len() >= MERGED_MOST {
            return Ok(Some(Lack::Fact(format!(
                "{} holds {MERGED_MOST} commits or more after {from}, too many to read their reviews",
                commit.rev
            ))));
        }
        let mut prs = Vec::new();
        for one in &landed {
            match &one.pr {
                Some(pr) if !prs.contains(pr) => prs.push(pr.clone()),
                Some(_) => {}
                None => {
                    return Ok(Some(Lack::Fact(format!(
                        "{} came to main through no pull request",
                        one.commit
                    ))))
                }
            }
        }
        let settled = self.github.settlements(&prs)?.whole()?;
        for pr in &prs {
            let Some(merge) = settled.get(pr) else {
                let why = format!("GitHub did not say how {pr} merged");
                return Ok(Some(Lack::Unread(why)));
            };
            match approvals.approved(pr, &merge.head) {
                Ok(true) => {}
                Ok(false) => {
                    let fact = format!("{pr} merged without the reviews it needed");
                    return Ok(Some(Lack::Fact(fact)));
                }
                Err(why) => {
                    let why = format!("the reviews of {pr} were not read: {why}");
                    return Ok(Some(Lack::Unread(why)));
                }
            }
        }
        Ok(None)
    }
}

/// What keeps the merges between two commits from counting as reviewed.
enum Lack {
    /// A fact of one of them, which no later look changes.
    Fact(String),
    /// What was not read of one: a later look may read it.
    Unread(String),
}

impl fmt::Display for Lack {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (Lack::Fact(why) | Lack::Unread(why)) = self;
        f.write_str(why)
    }
}

/// Why nobody can tell whether a fact of a version fails.
#[derive(Debug, thiserror::Error)]
pub enum UnfitError {
    /// GitHub gave no answer.
    #[error(transparent)]
    GitHub(#[from] GitHubError),
    /// What was not read of a merge that the version brings.
    #[error("{0}")]
    Unread(String),
}

/// What [`Judge::pin`] found of a change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pin {
    /// It changes no pinned line's file.
    Not,
    /// It changes one, and a fact fails: which.
    Unproven(String),
    /// All five facts hold.
    Proven(Proven),
}

impl Pin {
    /// The review groups the change needs in place of all others; none unless all five facts hold.
    pub fn groups(self) -> Option<Vec<Group>> {
        match self {
            Pin::Proven(proven) => Some(proven.groups),
            Pin::Not | Pin::Unproven(_) => None,
        }
    }
}

/// A pinned line's move whose five facts hold, in the words its thread keeps.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Proven {
    /// The line's file.
    pub path: String,
    /// The line's key.
    pub key: String,
    /// The commit it named.
    pub from: Sha,
    /// The commit it names now.
    pub commit: Commit,
    /// On what that one is proven.
    pub proof: Proof,
    /// The review groups the move needs in place of all others.
    pub groups: Vec<Group>,
}

impl fmt::Display for Proven {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Proven {
            path,
            key,
            from,
            commit,
            proof,
            ..
        } = self;
        writeln!(
            f,
            "It moves the `{key}` line of {path} to {commit}, as GitHub says:"
        )?;
        writeln!(f, "- it changes that line and nothing else;")?;
        writeln!(f, "- {} is on main of {};", commit.rev, commit.repo)?;
        writeln!(
            f,
            "- it is only ahead of {from}, the commit the line named;"
        )?;
        writeln!(f, "- {proof};")?;
        write!(f, "- each merge since {from} had its reviews.")
    }
}

/// How long a list of files is kept: a new base changes it at the same head.
const KEPT: Duration = Duration::from_secs(60 * 60);

/// The files of each pull request asked about, read from GitHub once for each head and hour, whoever asks.
#[derive(Debug, Default)]
pub struct KeptFiles(Mutex<BTreeMap<PullRequestRef, Arc<FilesAt>>>);

/// The files a pull request changes at a head, as GitHub listed them at a moment.
#[derive(Debug)]
pub struct FilesAt {
    head: Option<Sha>,
    at: Timestamp,
    files: Option<Vec<FileDiff>>,
    /// The paths of `files`.
    paths: Option<Vec<String>>,
}

impl FilesAt {
    /// The head they were listed at.
    pub fn head(&self) -> Option<&Sha> {
        self.head.as_ref()
    }

    /// Each file; none where GitHub may have cut the list short.
    pub fn files(&self) -> Option<&[FileDiff]> {
        self.files.as_deref()
    }

    /// The path of each, and the old path of each that was renamed; none where GitHub may have cut the list short.
    pub fn paths(&self) -> Option<&[String]> {
        self.paths.as_deref()
    }

    /// The bytes its buffers own: every file's diff, whose patch text is most of them, and the separate list of their
    /// paths. For a count of what a daemon keeps resident.
    pub fn diff_bytes(&self) -> usize {
        let files = self.files().unwrap_or_default();
        let paths = self.paths().unwrap_or_default();
        files.iter().map(FileDiff::diff_bytes).sum::<usize>()
            + paths.iter().map(String::len).sum::<usize>()
    }
}

impl KeptFiles {
    /// The files of `pr` at `head`: the ones read there within the hour before `now`, else read of `github`.
    pub fn list<G: GitHub + ?Sized>(
        &self,
        github: &G,
        pr: &PullRequestRef,
        head: Option<&Sha>,
        now: Timestamp,
    ) -> Result<Arc<FilesAt>, GitHubError> {
        let mut kept = self.0.lock().whole();
        kept.retain(|_, listed| now.duration_since(listed.at).unsigned_abs() < KEPT);
        if let Some(listed) = kept.get(pr).filter(|listed| listed.head.as_ref() == head) {
            return Ok(Arc::clone(listed));
        }
        let files = github.whole_files(pr)?;
        let listed = Arc::new(FilesAt {
            paths: files.as_deref().map(FileDiff::all_paths),
            files,
            head: head.cloned(),
            at: now,
        });
        kept.insert(pr.clone(), Arc::clone(&listed));
        Ok(listed)
    }

    /// What `judge` rules on `pr` at `head` where `said` and `approvals` tell its reviews, by the files read there
    /// within the hour before `now`, else read by it.
    pub fn ruling<G: GitHub + ?Sized>(
        &self,
        judge: &Judge<'_, G>,
        (pr, head): (&PullRequestRef, Option<&Sha>),
        (said, approvals): (&Said, &dyn Approvals),
        now: Timestamp,
    ) -> Result<Ruling, GitHubError> {
        let listed = self.list(judge.github, pr, head, now)?;
        judge.over(pr, said, listed.files.as_deref(), approvals)
    }
}
