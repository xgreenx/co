//! What git itself holds of a repository: its commits, what two of them differ by, and which holds which. A copy of the
//! repository tells it. GitHub's own routes for it stand behind [`Uncopied`], which only a read that no copy answers is
//! handed.

use std::{
    collections::{
        HashMap,
        HashSet,
    },
    slice,
};

use co_core::{
    PullRequestRef,
    Repo,
    Sha,
    UrlPath,
};
use serde::de::DeserializeOwned;

use crate::{
    carry::TellsCompares,
    github::{
        ByPr,
        Result,
        answers::{
            Answers,
            Unread,
        },
        api::Api,
        error::GitHubError,
        gh::{
            COMPARE_FILES,
            Gh,
            PR_FILES,
        },
        graphql::{
            EndsRaw,
            FilesAt,
            PathsRaw,
        },
        pull_request::{
            Compare,
            FileDiff,
        },
        rest::{
            CommitName,
            Compared,
            GitCommit,
        },
    },
};

/// Where the two ends of a PR stand, and how many files GitHub counts between them.
#[derive(Clone, Debug)]
pub(crate) struct Ends {
    /// The commit of its base that GitHub compares it with.
    pub(crate) base: Sha,
    /// Its head.
    pub(crate) head: Sha,
    /// The files it changes, as GitHub counts them.
    pub(crate) files: u64,
}

impl Ends {
    /// Every file of `pr` as `copy` tells them. An error where they are not as many as GitHub counts: one of the two is of
    /// another moment, or the copy is not what GitHub holds.
    pub(crate) fn files(
        &self,
        copy: &dyn TellsCompares,
        pr: &PullRequestRef,
    ) -> Result<Vec<FileDiff>> {
        let pair = (&self.base, &self.head);
        self.counted(&copy.compare(&pr.repo, pair)?.files, pr)
    }

    /// The same without their lines, for who asks only which they are.
    pub(crate) fn listed(
        &self,
        copy: &dyn TellsCompares,
        pr: &PullRequestRef,
    ) -> Result<Vec<FileDiff>> {
        let pair = (&self.base, &self.head);
        self.counted(&copy.listed(&pr.repo, pair)?.files, pr)
    }

    /// `files`, where they are as many as GitHub counts.
    fn counted(&self, files: &[FileDiff], pr: &PullRequestRef) -> Result<Vec<FileDiff>> {
        if files.len() as u64 != self.files {
            return Err(GitHubError::Miscounted {
                url: pr.to_string(),
                head: self.head.clone(),
                counted: self.files,
                source_list: "the copy of its repository".to_owned(),
                listed: files.len(),
            });
        }
        Ok(files.to_vec())
    }
}

/// The text of each of `paths` as `read` gives them for some at once: for half as many where they are too long together.
pub(crate) fn in_parts(
    paths: &[&str],
    mut read: impl FnMut(&[&str]) -> Result<HashMap<String, Option<String>>>,
) -> Result<HashMap<String, Option<String>>> {
    let mut texts = HashMap::new();
    let mut left = vec![paths];
    while let Some(some) = left.pop() {
        match read(some) {
            Err(GitHubError::TooLong { .. }) if some.len() > 1 => {
                let (first, second) = some.split_at(some.len() / 2);
                left.extend([second, first]);
            }
            told => texts.extend(told?),
        }
    }
    Ok(texts)
}

/// GitHub's routes for what git holds of one repository, for a read that no copy answers.
pub(crate) struct Uncopied<'a> {
    api: &'a Api,
    repo: &'a Repo,
}

impl Uncopied<'_> {
    /// GitHub's compare of `base...head`, read as a `T`.
    pub(crate) fn compared<T: DeserializeOwned>(
        &self,
        base: &str,
        head: &str,
    ) -> Result<T> {
        let (repo, base, head) = (self.repo, UrlPath(base), UrlPath(head));
        self.api
            .of(repo)
            .rest(&format!("repos/{repo}/compare/{base}...{head}"))
    }

    /// The same with its files; an error where it lists as many as GitHub does at most.
    pub(crate) fn compare(&self, base: &str, head: &str) -> Result<Compare> {
        let compare: Compare = self.compared::<Compared>(base, head)?.into();
        if compare.files.len() >= COMPARE_FILES {
            return Err(GitHubError::Capped {
                what: format!("{}'s compare of {base} with {head}", self.repo),
                listed: compare.files.len(),
                cap: COMPARE_FILES,
            });
        }
        Ok(compare)
    }

    /// The own list of the PR `number`; an error where it is as long as GitHub makes one at most.
    pub(crate) fn files(&self, number: u64) -> Result<Vec<FileDiff>> {
        let repo = self.repo;
        let route = format!("repos/{repo}/pulls/{number}/files?per_page=100");
        let files: Vec<FileDiff> = self.api.of(repo).list(&route)?;
        if files.len() >= PR_FILES {
            return Err(GitHubError::Capped {
                what: format!("https://github.com/{repo}/pull/{number}"),
                listed: files.len(),
                cap: PR_FILES,
            });
        }
        Ok(files)
    }

    /// The commits of the PR `number`, oldest first.
    pub(crate) fn commits(&self, number: u64) -> Result<Vec<Sha>> {
        let repo = self.repo;
        let route = format!("repos/{repo}/pulls/{number}/commits?per_page=100");
        let commits: Vec<CommitName> = self.api.of(repo).list(&route)?;
        Ok(commits.into_iter().map(|commit| commit.sha).collect())
    }

    /// The parents of `commit`, first parent first.
    pub(crate) fn parents(&self, commit: &Sha) -> Result<Vec<Sha>> {
        let repo = self.repo;
        let route = format!("repos/{repo}/git/commits/{commit}");
        let commit: GitCommit = self.api.of(repo).rest(&route)?;
        let parents = commit.parents.into_iter();
        Ok(parents.map(|parent| parent.sha).collect())
    }

    /// The text of each of `paths` at `git_ref`, in one query.
    pub(crate) fn texts(
        &self,
        paths: &[&str],
        git_ref: &str,
    ) -> Result<HashMap<String, Option<String>>> {
        let repo = self.repo;
        let mut texts = HashMap::new();
        let fields = FilesAt::fields(git_ref, paths);
        let fields: Vec<(&str, &str)> = fields
            .iter()
            .map(|(name, at)| (name.as_str(), at.as_str()))
            .collect();
        let query = FilesAt::query(paths.len());
        let mut found: FilesAt = self.api.repository(
            repo,
            &query,
            &[&[("ref", git_ref)], &fields[..]].concat(),
        )?;
        if found.commit.is_none() {
            return Err(GitHubError::NoRef {
                repo: repo.to_owned(),
                refs: git_ref.to_owned(),
            });
        }
        for ((name, _), path) in fields.iter().zip(paths) {
            // GitHub names each file it was asked for, null for one that is not there.
            let file = found
                .files
                .remove(*name)
                .ok_or_else(|| GitHubError::Shape {
                    what: format!("{path} of {repo} at {git_ref}"),
                    answer: "no answer for this file".to_owned(),
                })?;
            let text = match file {
                Some(blob) => Some(blob.text.ok_or_else(|| GitHubError::NoText {
                    repo: repo.to_owned(),
                    path: (*path).to_owned(),
                })?),
                None => None,
            };
            texts.insert((*path).to_owned(), text);
        }
        Ok(texts)
    }
}

impl Gh {
    /// What holds a copy of `repo`: only those of the App's accounts are copied, since a copy holds the whole history.
    fn copy_of(&self, repo: &Repo) -> Option<&dyn TellsCompares> {
        let copies = self.copies.as_deref()?;
        self.api.app(repo.owner()).map(|_| copies)
    }

    /// What `copy` reads of the copy of `repo`; where there is none, or it does not tell, what `github` reads. That there are
    /// too many commits for a list is an answer.
    pub(crate) fn held<T>(
        &self,
        repo: &Repo,
        copy: impl FnOnce(&dyn TellsCompares) -> Result<T>,
        github: impl FnOnce(&Uncopied<'_>) -> Result<T>,
    ) -> Result<T> {
        if let Some(copies) = self.copy_of(repo) {
            match copy(copies) {
                Ok(told) => return Ok(told),
                // GitHub would list the first of them and not say so.
                Err(why @ GitHubError::TooMany { .. }) => return Err(why),
                Err(why) => {
                    tracing::warn!(%repo, %why, "co: GitHub is asked for what the copy does not tell");
                }
            }
        }
        github(&Uncopied {
            api: &self.api,
            repo,
        })
    }

    /// The same of two commits. Where a branch stands is GitHub's to say, so it is asked where one of `ends` is no
    /// commit's id.
    pub(crate) fn held_between<T>(
        &self,
        repo: &Repo,
        ends: (&str, &str),
        copy: impl FnOnce(&dyn TellsCompares, (&Sha, &Sha)) -> Result<T>,
        github: impl FnOnce(&Uncopied<'_>) -> Result<T>,
    ) -> Result<T> {
        match ends.0.parse().ok().zip(ends.1.parse().ok()) {
            Some((base, head)) => {
                self.held(repo, |copies| copy(copies, (&base, &head)), github)
            }
            None => github(&Uncopied {
                api: &self.api,
                repo,
            }),
        }
    }

    /// Where the ends of `pr` stand now.
    pub(crate) fn ends(&self, pr: &PullRequestRef) -> Result<Ends> {
        let mut read = self
            .api
            .each::<EndsRaw, Ends>(slice::from_ref(pr))?
            .whole()?;
        read.remove(pr).ok_or_else(|| GitHubError::Shape {
            what: format!("the ends of {pr}"),
            answer: "GitHub shows none".to_owned(),
        })
    }

    /// Every path that each of `prs` changes, with the old path of each rename: of a repository with a copy from there,
    /// after one question of where they all stand.
    pub(crate) fn paths(
        &self,
        prs: &[PullRequestRef],
    ) -> Result<Answers<Option<Vec<String>>>> {
        let mut copied: HashSet<&Repo> = prs.iter().map(|pr| &pr.repo).collect();
        copied.retain(|repo| self.copy_of(repo).is_some());
        let (here, mut left): (Vec<PullRequestRef>, Vec<PullRequestRef>) = prs
            .iter()
            .cloned()
            .partition(|pr| copied.contains(&pr.repo));
        let mut told = ByPr::new();
        let mut unread = Unread::default();
        if !here.is_empty() {
            let (ends, missing) =
                Answers::of(self.api.each::<EndsRaw, Ends>(&here), &here).apart();
            unread = missing;
            for (pr, ends) in ends {
                let files = self.copy_of(&pr.repo).map(|copy| ends.listed(copy, &pr));
                match files {
                    Some(Ok(files)) => {
                        let paths = files.iter().flat_map(FileDiff::paths);
                        told.insert(pr, Some(paths.map(str::to_owned).collect()));
                    }
                    Some(Err(why)) => {
                        tracing::warn!(%pr, %why, "co: GitHub is asked for what the copy does not tell");
                        left.push(pr);
                    }
                    None => left.push(pr),
                }
            }
        }
        if !left.is_empty() {
            let (more, missing) =
                Answers::of(self.api.each::<PathsRaw, _>(&left), &left).apart();
            told.extend(more);
            unread.extend(missing);
        }
        Ok(Answers::new(told, unread))
    }
}
