//! What a checkout has that its deletion would destroy.

use std::{
    collections::BTreeSet,
    fs,
    path::Path,
};

use co_core::{
    IfThere as _,
    RefFiles,
    Sha,
};
use co_run::{
    LentError,
    LentRepo,
};

use super::{
    Checkout,
    Finished,
    Named,
    Told,
    Unread,
};

/// What git leaves in a checkout's own folder while a step of it waits for its user.
const UNDER_WAY: [&str; 6] = [
    "rebase-merge",
    "rebase-apply",
    "MERGE_HEAD",
    "CHERRY_PICK_HEAD",
    "REVERT_HEAD",
    "BISECT_LOG",
];

/// How many paths a reason names at most.
const NAMED: usize = 3;

impl Finished<'_> {
    /// The commits that go with `checkout`, by the names that hold them: a work tree leaves its clone's.
    pub(super) fn commits(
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
    pub(super) fn is_on_main(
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
        let beyond = lent.fed(&words, asked)?;
        Ok(beyond.checked()?.stdout.is_empty())
    }

    /// What `checkout` has that its deletion would destroy, GitHub `lacks` the commits with these names; none where that is
    /// nothing.
    pub(super) fn unsaved(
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
    pub(super) fn beyond(
        told: &Told,
        commits: &[Named],
        lent: &LentRepo<'_>,
    ) -> Result<Vec<Named>, Unread> {
        let asked: String = told.commits.iter().map(|one| format!("{one}\n")).collect();
        let here = lent.fed(&["cat-file", "--batch-check=%(objectname)"], asked)?;
        // Of one that it lacks git says `<id> missing`.
        let here = String::from_utf8_lossy(&here.checked()?.stdout).into_owned();
        let here = here.lines().filter(|line| !line.contains(' '));
        let own = commits.iter().map(|(_, commit)| format!("{commit}\n"));
        let asked: String = own.chain(here.map(|head| format!("^{head}\n"))).collect();
        let beyond = lent.fed(&["rev-list", "--stdin"], asked)?.checked()?;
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
}
