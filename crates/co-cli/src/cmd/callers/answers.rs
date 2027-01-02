//! `co callers make --answers`: what came of a commit, as an answer to the machine that asked for it.

use std::{
    collections::BTreeSet,
    fs::File,
    path::Path,
    str::FromStr,
};

use co_callers::{
    Answered,
    Index,
    MAKER,
    NoPart,
    Question,
    ReadBy,
};
use co_core::{
    NotASha,
    Refusal,
    Repo,
    RepoError,
    Sha,
};

/// A commit of a repository, by the names that the machine which asks knows them by.
#[derive(Clone, Debug)]
pub(crate) struct Answers {
    repo: Repo,
    commit: Sha,
}

/// Why a text names no commit of a repository.
#[derive(Debug, thiserror::Error)]
pub(crate) enum NoAnswers {
    /// It has no `@`.
    #[error("it is not `<owner>/<name>@<commit>`")]
    Form,
    /// What stands before that is no repository.
    #[error(transparent)]
    Repo(#[from] RepoError),
    /// What stands after it is no commit.
    #[error(transparent)]
    Commit(#[from] NotASha),
}

impl FromStr for Answers {
    type Err = NoAnswers;

    fn from_str(text: &str) -> Result<Answers, NoAnswers> {
        let (repo, commit) = text.split_once('@').ok_or(NoAnswers::Form)?;
        Ok(Answers {
            repo: repo.parse()?,
            commit: commit.parse()?,
        })
    }
}

impl Answers {
    /// Writes to `file` what came of the commit, whose files were those of `tree`, read as `by` says. Whoever reads it may keep it
    /// for good, so what another try may give is refused.
    pub(crate) fn write(
        &self,
        index: Result<Index, NoPart>,
        by: &ReadBy,
        tree: Sha,
        file: &Path,
    ) -> Result<(), Refusal> {
        let question = Question {
            repo: self.repo.clone(),
            commit: self.commit.clone(),
            tree,
            maker: MAKER.to_owned(),
            features: by.features.clone(),
            functions: by.functions,
            // What this machine lends a build is its own matter: the one that asks can't know it.
            lent: BTreeSet::new(),
            target: env!("CO_TARGET").to_owned(),
        };
        let answered = match index {
            Ok(index) => Answered::of(index, &question),
            Err(NoPart::InCommit(why) | NoPart::Ignored(why)) => Answered::Never(why),
            Err(why) => return Err(why.into()),
        };
        if let Answered::NotNow(why) = answered {
            return Err(Refusal::new(format!(
                "co callers: another try may give more: {why}"
            )));
        }
        let written =
            File::create(file).and_then(|file| question.answer(&answered, file));
        written.map_err(|error| {
            Refusal::new(format!("co callers: {}: {error}", file.display()))
        })
    }
}
