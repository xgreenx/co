//! What a checkout has that its deletion would destroy.

use std::{
    collections::BTreeSet,
    fs,
    io,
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
    Holds,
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

/// A file that the index of a checkout lists.
struct Listed {
    path: String,
    /// What it holds there.
    object: String,
    /// Whether it is the commit of another repository.
    is_module: bool,
    /// Whether git was told to take it for unchanged: it compares none of these.
    is_passed_over: bool,
}

impl Listed {
    /// An `entry` of `git ls-files -v --stage`: `<tag> <mode> <object> <stage>`, a tab and the path.
    fn of(entry: &str) -> Option<Listed> {
        let (told, path) = entry.split_once('\t')?;
        let mut told = told.split(' ');
        let (tag, mode, object) = (told.next()?, told.next()?, told.next()?);
        Some(Listed {
            path: path.to_owned(),
            object: object.to_owned(),
            is_module: mode == "160000",
            is_passed_over: tag == "S" || tag.chars().all(char::is_lowercase),
        })
    }
}

impl Finished<'_> {
    /// The commits that go with `checkout`, by the names that hold them: a work tree leaves its clone's.
    pub(crate) fn commits(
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
    pub(crate) fn is_on_main(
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

    /// What `checkout` has that its deletion would destroy, `lacks` the commits that GitHub does not have; none where that is
    /// nothing.
    pub(crate) fn unsaved(
        &self,
        checkout: &Checkout,
        lacks: &[Named],
        lent: LentRepo<'_>,
    ) -> Result<Option<Holds>, Unread> {
        let own = checkout.git.own();
        if let Some(step) = UNDER_WAY.iter().find(|step| own.join(step).exists()) {
            let why = format!("a step of git waits in it: `{step}`");
            return Ok(Some(Holds::by(why, &own.join(step))));
        }
        let listed = Finished::listed(&lent)?;
        if let Some(module) = Finished::module(&checkout.top, &listed)? {
            let why = format!("it holds a repository of its own: `{module}`");
            return Ok(Some(Holds::by(why, &checkout.top.join(module))));
        }
        if !lacks.is_empty() {
            let named: BTreeSet<String> = lacks
                .iter()
                .map(|(name, _)| {
                    format!("`{}`", name.strip_prefix("refs/heads/").unwrap_or(name))
                })
                .collect();
            let names = Finished::names(named.iter().map(String::as_str));
            return Ok(Some(Holds {
                why: format!("GitHub lacks commits of {names}"),
                by: None,
                lacks: lacks.iter().map(|(_, commit)| commit.clone()).collect(),
            }));
        }
        let lent = lent.over(&checkout.top);
        let mut changed = self.changed(checkout, &lent)?;
        changed.extend(Finished::passed_over(&checkout.top, &listed, &lent)?);
        if changed.is_empty() {
            return Ok(None);
        }
        let names = Finished::names(changed.iter().map(String::as_str));
        // One that was deleted tells nothing by its absence.
        let mut paths = changed.iter().map(|path| checkout.top.join(path));
        let by = paths.find(|path| fs::symlink_metadata(path).is_ok());
        Ok(Some(Holds {
            why: format!("in no commit: {names}"),
            by: by.map(|by| by.to_string_lossy().into_owned()),
            lacks: Vec::new(),
        }))
    }

    /// Those of `commits` that no branch, tag or pull request at GitHub holds, by what GitHub `told`.
    pub(crate) fn beyond(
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

    /// What the index of the checkout that `lent` borrows from lists, with what git was told of each.
    fn listed(lent: &LentRepo<'_>) -> Result<Vec<Listed>, Unread> {
        let listed = lent.git(&["ls-files", "-v", "--stage", "-z"])?.checked()?;
        let listed = String::from_utf8_lossy(&listed.stdout).into_owned();
        let listed = listed.split_terminator('\0');
        listed
            .map(|entry| Listed::of(entry).ok_or(Unread::NoEntry))
            .collect()
    }

    /// The first repository of its own that the checkout at `top` holds by what its index has `listed`, and that holds anything.
    fn module<'l>(top: &Path, listed: &'l [Listed]) -> io::Result<Option<&'l str>> {
        for module in listed.iter().filter(|one| one.is_module) {
            let holds = fs::read_dir(top.join(&module.path)).if_there()?;
            if holds.is_some_and(|mut holds| holds.next().is_some()) {
                return Ok(Some(&module.path));
            }
        }
        Ok(None)
    }

    /// The files at `top` that git passes over, by what the index has `listed`, and that are not as it has them.
    fn passed_over(
        top: &Path,
        listed: &[Listed],
        lent: &LentRepo<'_>,
    ) -> Result<Vec<String>, Unread> {
        let (mut edited, mut asked) = (Vec::new(), Vec::new());
        for one in listed.iter().filter(|one| one.is_passed_over) {
            match fs::symlink_metadata(top.join(&one.path)).if_there()? {
                None => {}
                Some(held) if held.is_file() => asked.push(one),
                // Git would read what a link leads to.
                Some(_) => edited.push(one.path.clone()),
            }
        }
        if asked.is_empty() {
            return Ok(edited);
        }
        let paths: String = asked.iter().map(|one| format!("{}\n", one.path)).collect();
        let hashed = lent.fed(&["hash-object", "--stdin-paths"], paths)?;
        let hashed = String::from_utf8_lossy(&hashed.checked()?.stdout).into_owned();
        let mut hashed = hashed.lines();
        let differ = asked
            .into_iter()
            .filter(|one| hashed.next() != Some(&*one.object));
        edited.extend(differ.map(|one| one.path.clone()));
        Ok(edited)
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
