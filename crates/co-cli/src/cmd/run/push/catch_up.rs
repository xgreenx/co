//! Whether a push brings nothing but the newest main branch, merged in without a conflict.

use std::{
    fmt,
    path::Path,
};

use co_command::git::{
    GitCall,
    GitShim,
    GitShimError,
};
use co_core::Sha;
use co_github::Merging;

/// A merge of two commits, as git prints it: these and the tree that it left.
struct Joined {
    ours: Sha,
    theirs: Sha,
    tree: String,
}

/// A push of a branch whose only news is this main branch.
pub(crate) struct CatchUp<'m> {
    main: &'m str,
}

impl Joined {
    /// The one that `line` tells of: its tree, then its parents. None where it has not two.
    fn of(line: &str) -> Option<Joined> {
        let mut words = line.split(' ');
        let (tree, ours, theirs) = (words.next()?, words.next()?, words.next()?);
        words.next().is_none().then_some(())?;
        Some(Joined {
            ours: ours.parse().ok()?,
            theirs: theirs.parse().ok()?,
            tree: tree.to_owned(),
        })
    }
}

impl<'m> CatchUp<'m> {
    /// The push of `commit` to `branch` where all that the clone does not know to be there, or on `main`, are merges of
    /// `main` that git makes the same by itself. None for any other push, and where git does not say.
    pub(crate) fn of(
        (git, call, clone): (GitShim<'_>, &GitCall, &Path),
        (branch, commit): (&str, &Sha),
        main: &'m str,
    ) -> Result<Option<CatchUp<'m>>, GitShimError> {
        let there = format!("refs/remotes/origin/{branch}");
        let base = format!("refs/remotes/origin/{main}");
        let own = [
            "log",
            "--ignore-missing",
            "--format=%T %P",
            commit.as_str(),
            "--not",
            &base,
            &there,
        ];
        let printed = git.ask(call, &own)?;
        let printed = String::from_utf8_lossy(&printed.stdout);
        let joined: Option<Vec<Joined>> = printed.lines().map(Joined::of).collect();
        let Some(joined) = joined.filter(|joined| !joined.is_empty()) else {
            return Ok(None);
        };
        // What of the second parents main lacks came from elsewhere.
        let mut foreign = vec!["rev-list", "--max-count=1"];
        foreign.extend(joined.iter().map(|merge| merge.theirs.as_str()));
        foreign.extend(["--not", &base]);
        let foreign = git.ask(call, &foreign)?;
        if !foreign.succeeded() || !foreign.stdout.is_empty() {
            return Ok(None);
        }
        let pairs: Vec<(&Sha, &Sha)> = joined
            .iter()
            .map(|merge| (&merge.ours, &merge.theirs))
            .collect();
        let made = Merging::all(clone, &pairs).unwrap_or_default();
        let same = made.len() == joined.len()
            && made.iter().zip(&joined).all(|(made, merge)| {
                matches!(made, Ok(Merging::Clean(tree)) if *tree == merge.tree)
            });
        Ok(same.then_some(CatchUp { main }))
    }
}

impl fmt::Display for CatchUp<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let CatchUp { main } = self;
        write!(
            f,
            "this push only takes `{main}` in, and nothing conflicted. It starts all checks of its request anew. Next time \
             leave `{main}` out until it conflicts, or until a check needs what came there."
        )
    }
}
