//! The files of a tree on their way to another machine: one pack of what it lacks of them.

use std::{
    fs,
    path::{
        Path,
        PathBuf,
    },
};

use co_core::{
    CommandRunner,
    Sha,
};

use super::{
    SUBMODULE,
    Stays,
    git::DEADLINE,
};
use crate::lent::LentRepo;

/// How long a tree with the files of submodules in it stays after the last run that sent it, as git names a time.
const RESTS: &str = "--expire=2.weeks.ago";

/// What a machine that holds one tree lacks of another.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pack {
    /// The tree that it is for, with the files of each submodule in it.
    pub tree: Sha,
    /// The pack, as `git pack-objects` writes it.
    pub bytes: Vec<u8>,
}

/// A repository whose files stand in the tree: the clone's own, or a submodule's.
struct Subtree {
    /// Its folder.
    top: PathBuf,
    /// The folder of its files in the tree, empty or ended by a slash.
    below: String,
    /// Its tree, or its commit.
    tree: Sha,
}

impl Subtree {
    /// The submodule of an entry of `git ls-tree`, given by what stands before its path and by that path; none for a file.
    fn within(&self, kind: &str, path: &str) -> Result<Option<Subtree>, Stays> {
        let mut words = kind.split(' ');
        if words.next() != Some(SUBMODULE) {
            return Ok(None);
        }
        let commit = words.nth(1).unwrap_or_default();
        Ok(Some(Subtree {
            top: self.top.join(path),
            below: format!("{}{path}/", self.below),
            tree: commit.parse().map_err(Stays::unread)?,
        }))
    }

    /// That the clone does not hold it.
    fn lacks(&self) -> Stays {
        Stays::Here(match self.below.as_str() {
            "" => format!("the clone lacks the tree {}", self.tree),
            below => format!("the clone lacks {} of the submodule {below}", self.tree),
        })
    }
}

impl Pack {
    /// What a machine that holds the tree `held` lacks of `tree` in `clone`; all of it where it holds none, or one that neither
    /// this clone nor `joined` knows. Git reads the objects of the clone and of its submodules, and none of their settings.
    /// The folder `joined` keeps the trees with the files of submodules in them, which no clone holds.
    pub fn of(
        clone: &Path,
        tree: &Sha,
        held: Option<&Sha>,
        joined: &Path,
        runner: &dyn CommandRunner,
    ) -> Result<Pack, Stays> {
        let empty = LentRepo::empty(runner, DEADLINE).map_err(Stays::unread)?;
        let mut subtrees = vec![Subtree {
            top: clone.to_owned(),
            below: String::new(),
            tree: tree.clone(),
        }];
        let (mut objects, mut files) = (Vec::new(), String::new());
        while let Some(subtree) = subtrees.pop() {
            let from = empty.objects_of(&subtree.top).map_err(Stays::unread)?;
            let from = from.ok_or_else(|| subtree.lacks())?;
            let words = ["ls-tree", "-r", "-z", subtree.tree.as_str()];
            let told = empty.borrows(&from).git(&words).map_err(Stays::unread)?;
            if !told.succeeded() {
                return Err(subtree.lacks());
            }
            let told = String::from_utf8(told.stdout).map_err(Stays::unread)?;
            for entry in told.split_terminator('\0') {
                let (kind, path) = entry
                    .split_once('\t')
                    .ok_or_else(|| Stays::unread(format!("{entry:?} is no file")))?;
                match subtree.within(kind, path)? {
                    Some(module) => subtrees.push(module),
                    None => files.push_str(&format!("{kind}\t{}{path}\0", subtree.below)),
                }
            }
            objects.push(from);
        }
        let own = empty.borrows_all(&objects).map_err(Stays::unread)?;
        if objects.len() == 1 {
            return Pack::lacking(&own, tree.clone(), held);
        }
        let keeps = || -> Result<Pack, Stays> {
            fs::create_dir_all(joined).map_err(Stays::unread)?;
            let repo = empty.borrows_all(&objects).map_err(Stays::unread)?;
            let repo = repo.keeps_in(joined);
            let pack = Pack::joining(&repo, files.clone(), held)?;
            // What was written again counts as new.
            if let Err(why) = Pack::told(&repo, &["prune", RESTS], String::new()) {
                tracing::warn!(path = %joined.display(), %why, "old trees of submodules stay");
            }
            Ok(pack)
        };
        keeps().or_else(|why| {
            tracing::warn!(path = %joined.display(), %why, "the trees kept of submodules go: all files of the repository go again");
            // A damaged one would fail each later run too.
            if let Err(error) = fs::remove_dir_all(joined) {
                tracing::warn!(path = %joined.display(), %error, "the trees kept of submodules stay");
            }
            Pack::joining(&own, files, held)
        })
    }

    /// The pack of the tree of `files`, as `git update-index` reads them, which `repo` writes.
    fn joining(
        repo: &LentRepo<'_>,
        files: String,
        held: Option<&Sha>,
    ) -> Result<Pack, Stays> {
        Pack::told(repo, &["update-index", "-z", "--index-info"], files)?;
        let tree = Pack::told(repo, &["write-tree"], String::new())?;
        let tree = String::from_utf8_lossy(&tree);
        let tree = tree.trim().parse().map_err(Stays::unread)?;
        Pack::lacking(repo, tree, held)
    }

    /// The pack of what `held` lacks of `tree`, both read in `repo`.
    fn lacking(
        repo: &LentRepo<'_>,
        tree: Sha,
        held: Option<&Sha>,
    ) -> Result<Pack, Stays> {
        let mut asked = format!("{tree}\n");
        if let Some(held) = held {
            let name = format!("{held}^{{tree}}");
            let known = repo.git(&["rev-parse", "--quiet", "--verify", &name]);
            if known.map_err(Stays::unread)?.succeeded() {
                asked.push_str(&format!("^{held}\n"));
            }
        }
        let packs = [
            "pack-objects",
            "--quiet",
            "--revs",
            "--delta-base-offset",
            "--stdout",
        ];
        let bytes = Pack::told(repo, &packs, asked)?;
        Ok(Pack { tree, bytes })
    }

    /// What git prints for `words` in `repo`, which reads `input`.
    fn told(
        repo: &LentRepo<'_>,
        words: &[&str],
        input: String,
    ) -> Result<Vec<u8>, Stays> {
        let done = repo.fed(words, input).and_then(|done| done.checked());
        done.map(|done| done.stdout).map_err(Stays::unread)
    }
}
