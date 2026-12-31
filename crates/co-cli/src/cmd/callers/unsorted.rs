//! `co callers unsorted`: which files of a repository some entry points reach that no review rule names.

use std::{
    collections::BTreeSet,
    fmt::Write as _,
    fs,
    path::PathBuf,
    slice,
};

use clap::Args;
use co_callers::{
    Shelf,
    Starts,
};
use co_core::{
    Refusal,
    Repo,
};
use co_github::{
    GitHub,
    Landed,
};

use jiff::{
    SignedDuration,
    Timestamp,
};

use crate::Context;

/// How long the commit after the newest index may wait for its own before that is said.
const LATE: SignedDuration = SignedDuration::from_hours(24);

/// `co callers unsorted <owner/name> <list> --importance <name> [--carried <file>]`
#[derive(Debug, Args)]
pub struct UnsortedArgs {
    /// The repository, whose main branch the daemon reads.
    repo: Repo,
    /// The file there that names the entry points, as the commit has it whose index is read: `commands`, `duties`, `routes` and
    /// `files`, each a list.
    list: String,
    /// An importance whose files are sorted, as a `[[review.path]]` of routing.toml gives it; once for each of several.
    #[arg(long, required = true, value_name = "NAME")]
    importance: Vec<String>,
    /// A file here with the paths that are sorted beside those, split by white space.
    #[arg(long, value_name = "FILE")]
    carried: Option<PathBuf>,
}

impl UnsortedArgs {
    pub fn text(&self, ctx: &Context<'_>) -> Result<String, Refusal> {
        let UnsortedArgs { repo, list, .. } = self;
        let place = &ctx.company;
        let github = place.github()?.with_reserve();
        let main = self.main(&github)?;
        let commits = main.iter().map(|landed| landed.commit.clone());
        let shelf = Shelf::of(&place.state_dir()?, repo);
        let Some((index, written)) = shelf.first_with_callers(commits)? else {
            return Ok(format!(
                "Nobody can tell which files the entry points of `{list}` reach in `{repo}`: none of the newest commits of its \
                 main branch has an index. Does the daemon still read them?\n"
            ));
        };
        let commit = index.commit();
        let mut text = String::new();
        let next = main
            .iter()
            .take_while(|landed| landed.commit != *commit)
            .last();
        if let Some(next) = next {
            let since = match &next.pr {
                Some(pr) => {
                    let settled = github.settlements(slice::from_ref(pr))?.whole()?;
                    settled.get(pr).and_then(|settled| settled.at)
                }
                None => None,
            };
            // Of a commit that no request brought nobody says when it came.
            let since = since.map_or(Timestamp::try_from(written), |at| Ok(at.into()));
            let waited = place.now().duration_since(since.map_err(Refusal::of)?);
            if waited > LATE {
                let _ = writeln!(
                    text,
                    "The newest index of `{repo}` is of {commit}, and the commit after it has waited {} hours for one. Does \
                     the daemon still read its main branch?",
                    waited.as_hours()
                );
            }
        }
        let starts = github.file_text(repo, list, commit.as_str())?;
        let starts = starts.ok_or_else(|| {
            Refusal::new(format!("co callers: {repo} has no `{list}` at {commit}"))
        })?;
        let starts: Starts = toml::from_str(&starts)
            .map_err(|error| Refusal::new(format!("co callers: {list}: {error}")))?;
        let reached = match starts.reaches(&index) {
            Ok(reached) => reached,
            Err(why) => {
                let _ = writeln!(
                    text,
                    "Nobody can tell which files the entry points of `{list}` reach in `{repo}` at {commit}: {why}."
                );
                return Ok(text);
            }
        };
        let unsorted = self.unsorted(&reached, ctx)?;
        if !unsorted.is_empty() {
            let _ = writeln!(
                text,
                "**The entry points of `{list}` newly reach {} files of `{repo}` that nobody has sorted,** at {commit}:",
                unsorted.len()
            );
            for file in unsorted {
                let _ = writeln!(text, "- `{file}`");
            }
        }
        Ok(text)
    }

    /// The commits of the main branch, the newest first and each the first parent of the one before.
    fn main(&self, github: &impl GitHub) -> Result<Vec<Landed>, Refusal> {
        let branch = github.repo_default_branch(&self.repo)?;
        let landed = github.merged(&self.repo, &format!("refs/heads/{branch}"), None)?;
        let mut next = landed.first().map(|first| first.commit.clone());
        let mut main = Vec::new();
        for one in landed {
            if next.as_ref() == Some(&one.commit) {
                next = one.parent.clone();
                main.push(one);
            }
        }
        Ok(main)
    }

    /// Those of `reached` in a folder `src` that nobody sorted.
    fn unsorted<'r>(
        &self,
        reached: &'r BTreeSet<String>,
        ctx: &Context<'_>,
    ) -> Result<Vec<&'r String>, Refusal> {
        let routing = &ctx.company.config()?.routing;
        let carried = match &self.carried {
            Some(file) => fs::read_to_string(file).map_err(|error| {
                Refusal::new(format!("co callers: {}: {error}", file.display()))
            })?,
            None => String::new(),
        };
        let carried: BTreeSet<&str> = carried.split_whitespace().collect();
        let repo = self.repo.to_string();
        let is_sorted = |file: &str| {
            carried.contains(file) || routing.gives(&repo, file, &self.importance)
        };
        Ok(reached
            .iter()
            .filter(|file| {
                (file.starts_with("src/") || file.contains("/src/")) && !is_sorted(file)
            })
            .collect())
    }
}
