//! What a clone's git holds, read as the commits have it.

use std::{
    cell::RefCell,
    collections::{
        BTreeMap,
        BTreeSet,
    },
    ffi::OsStr,
    fs,
    io,
    path::Path,
    rc::Rc,
    sync::LazyLock,
    time::Duration,
};

use co_core::{
    Ancestry,
    At,
    Command,
    CommandRunner,
    Done,
    Env,
    IfThere as _,
    RunError,
    Sha,
    Wording,
    pattern,
};
use jiff::Timestamp;
use regex::Regex;

use super::{
    Stays,
    TEXT,
};

/// How long git has for each step.
pub(crate) const DEADLINE: Duration = Duration::from_secs(120);

/// A line of `HEAD`'s log on which the clone left a branch.
static LEFT: LazyLock<Regex> =
    pattern!(r"^HEAD@\{(\d+)\} checkout: moving from (\S+) to .*$");
/// A line of `FETCH_HEAD`: a commit, and the branch it came from.
static CAME: LazyLock<Regex> = pattern!(r"^(\w+)\t.*branch '([^']+)' of ");

/// What a log says of a commit that git made in the clone, before the commit's own words. A `git pull` that rebases writes
/// the options and the branch that it was called with.
static MADE: LazyLock<Regex> = pattern!(
    r"^(?:commit(?: \([a-z-]+\))?|cherry-pick|revert|(?:rebase|pull)(?: .*)? \((?:pick|reword|edit|squash|fixup|continue)\)): (.*)$"
);
/// What it says of a merge that git made there.
const MERGED: Wording = Wording::new(
    ": Merge made by",
    "a log of git has a commit and a text, and no field for how it came",
);
/// What it says in their place where git took a commit that was there.
const TAKEN: &str = "fast-forward";

/// The message of a commit that no branch holds.
const MESSAGE: &str = "Changes\n";
/// The variables by which git dates a commit.
const DATES: [&str; 2] = ["GIT_AUTHOR_DATE", "GIT_COMMITTER_DATE"];

/// The git of a clone. It reads a commit's own files, where a replacement of the clone's could stand for them, and without
/// the colours that its settings may ask for. What it said once of a commit or a tree, which never change, it is not asked again.
pub(crate) struct Git<'a> {
    pub(crate) clone: &'a Path,
    pub(crate) runner: &'a dyn CommandRunner,
    /// The tree of each commit that was asked for.
    trees: RefCell<BTreeMap<Sha, Sha>>,
    /// The files of each tree that was asked for, as `ls-tree` prints them.
    listed: RefCell<BTreeMap<Sha, Rc<str>>>,
}

/// A file that differs between two trees, as the second one has it.
pub(crate) struct Change {
    pub(crate) mode: String,
    pub(crate) blob: String,
    pub(crate) path: String,
}

impl Ancestry for Git<'_> {
    fn ran(&self, args: &[&str]) -> Result<Done, RunError> {
        self.runner.run(&self.command(args, &[], DEADLINE))
    }
}

impl<'a> Git<'a> {
    pub(crate) fn of(clone: &'a Path, runner: &'a dyn CommandRunner) -> Git<'a> {
        Git {
            clone,
            runner,
            trees: RefCell::default(),
            listed: RefCell::default(),
        }
    }
}

impl Git<'_> {
    fn command(
        &self,
        words: &[&str],
        more: &[(&str, &OsStr)],
        deadline: Duration,
    ) -> Command<'_> {
        let mut env = Env::current().real().for_repo();
        env.0.extend(
            more.iter()
                .map(|&(name, value)| (name.into(), value.into())),
        );
        let settings = [
            "--no-replace-objects",
            "-c",
            "color.ui=false",
            "-c",
            "core.quotePath=false",
        ];
        let command = Command::git(settings.iter().chain(words), deadline);
        command.cwd(self.clone).env(env)
    }

    /// Runs git with `more` in its environment.
    fn run(
        &self,
        words: &[&str],
        input: &str,
        more: &[(&str, &OsStr)],
    ) -> Result<Done, Stays> {
        let done = self
            .runner
            .run(&self.command(words, more, DEADLINE).input(input));
        done.map_err(Stays::unread)
    }

    /// Asks GitHub with `words` as this machine's user, without a question for a sign-in that they lack. In a `folder`
    /// outside the clone no setting of the clone counts, such as another address for GitHub's.
    pub(crate) fn signed_in(
        &self,
        folder: &Path,
        words: &[&str],
        deadline: Duration,
    ) -> Result<Done, Stays> {
        let quiet = [("GIT_TERMINAL_PROMPT", OsStr::new("0"))];
        let command = self.command(words, &quiet, deadline).cwd(folder);
        let asked = self.runner.run(&command);
        asked.map_err(|error| {
            tracing::warn!(%error, "co run: GitHub does not say what a private repository holds");
            Stays::Shut("GitHub does not answer".to_owned())
        })
    }

    fn text(done: Done) -> Result<String, Stays> {
        let done = done.checked();
        let done = done.map_err(Stays::unread)?;
        Ok(String::from_utf8_lossy(&done.stdout).into_owned())
    }

    /// What it says to `words`.
    pub(crate) fn read(&self, words: &[&str]) -> Result<String, Stays> {
        self.told(words, "")
    }

    /// What it says to `words` with `input` on its standard input.
    fn told(&self, words: &[&str], input: &str) -> Result<String, Stays> {
        Git::text(self.run(words, input, &[])?)
    }

    /// What it says to `words`; nothing where it ends with 1, by which it says that there is nothing.
    pub(crate) fn or_none(&self, words: &[&str]) -> Result<String, Stays> {
        let done = self.run(words, "", &[])?;
        match done.code {
            Some(1) => Ok(String::new()),
            _ => Git::text(done),
        }
    }

    /// The paths it prints to `words`, each ended by a zero byte.
    pub(crate) fn names(&self, words: &[&str]) -> Result<BTreeSet<String>, Stays> {
        Ok(self
            .read(words)?
            .split_terminator('\0')
            .map(str::to_owned)
            .collect())
    }

    pub(crate) fn id(text: &str) -> Result<Sha, Stays> {
        let id = text.trim().parse();
        id.map_err(Stays::unread)
    }

    /// The id that `name` stands for.
    pub(crate) fn sha(&self, name: &str) -> Result<Sha, Stays> {
        Git::id(&self.read(&["rev-parse", "--verify", name])?)
    }

    /// The tree of `commit`.
    pub(crate) fn tree_of(&self, commit: &Sha) -> Result<Sha, Stays> {
        let known = self.trees.borrow().get(commit).cloned();
        if let Some(tree) = known {
            return Ok(tree);
        }
        let tree = self.sha(&format!("{commit}^{{tree}}"))?;
        self.trees.borrow_mut().insert(commit.clone(), tree.clone());
        Ok(tree)
    }

    /// The files of `tree`, or of a commit's, as `ls-tree` prints them: each is its mode, its kind and its id, then a tab and its
    /// path, and a zero byte.
    pub(crate) fn listed(&self, tree: &Sha) -> Result<Rc<str>, Stays> {
        let of_commit = self.trees.borrow().get(tree).cloned();
        let tree = of_commit.unwrap_or_else(|| tree.clone());
        let known = self.listed.borrow().get(&tree).cloned();
        if let Some(listed) = known {
            return Ok(listed);
        }
        let listed: Rc<str> = self.read(&["ls-tree", "-r", "-z", tree.as_str()])?.into();
        self.listed.borrow_mut().insert(tree, Rc::clone(&listed));
        Ok(listed)
    }

    /// The paths of all that `tree`, or a commit's, holds.
    pub(crate) fn paths(&self, tree: &Sha) -> Result<BTreeSet<String>, Stays> {
        let listed = self.listed(tree)?;
        let paths = listed
            .split_terminator('\0')
            .filter_map(|entry| entry.split_once('\t'));
        Ok(paths.map(|(_, path)| path.to_owned()).collect())
    }

    /// A commit of no files, on which every file of another is a change.
    pub(crate) fn nothing(&self) -> Result<Sha, Stays> {
        let tree = Git::id(&self.told(&["mktree"], "")?)?;
        self.committed(
            None,
            &tree,
            MESSAGE,
            &DATES.map(|name| (name, OsStr::new("@0 +0000"))),
        )
    }

    /// Whether the clone holds `commit`.
    pub(crate) fn holds(&self, commit: &Sha) -> Result<bool, Stays> {
        let name = format!("{commit}^{{commit}}");
        Ok(!self
            .or_none(&["rev-parse", "--quiet", "--verify", &name])?
            .is_empty())
    }

    /// `commit` and those before it that none of `heads` holds. A head that the clone lacks is left out: what it alone
    /// holds counts as held by none.
    pub(crate) fn beyond(
        &self,
        commit: &Sha,
        heads: &BTreeSet<Sha>,
    ) -> Result<BTreeSet<Sha>, Stays> {
        let asked = self.but_for(commit.as_str(), heads)?;
        let held = self.told(&["rev-list", "--stdin"], &asked)?;
        held.lines().map(Git::id).collect()
    }

    /// What asks `rev-list` for `name` without what those of `heads` hold that the clone has. A clone that fetches on
    /// demand would fetch each other one by itself.
    fn but_for(&self, name: &str, heads: &BTreeSet<Sha>) -> Result<String, Stays> {
        let held = self.here_of(heads)?;
        let held: String = held.iter().map(|head| format!("^{head}\n")).collect();
        Ok(format!("{name}\n{held}"))
    }

    /// Those of `commits` that the clone has.
    pub(crate) fn here_of(
        &self,
        commits: &BTreeSet<Sha>,
    ) -> Result<BTreeSet<Sha>, Stays> {
        let asked: String = commits.iter().map(|head| format!("{head}\n")).collect();
        let here = [("GIT_NO_LAZY_FETCH", OsStr::new("1"))];
        let told = Git::text(self.run(
            &["cat-file", "--batch-check=%(objectname)"],
            &asked,
            &here,
        )?)?;
        // Of one that it lacks it says `<id> missing`.
        let held = told.lines().filter(|line| !line.contains(' '));
        held.map(Git::id).collect()
    }

    /// The commits that were made in this clone, as the logs of its branches and of `HEAD` tell.
    pub(crate) fn made(&self) -> Result<BTreeSet<Sha>, Stays> {
        let log = self.run(&["log", "-g", "--all", "--format=%H %gs"], "", &[])?;
        // In a clone without a log git says so by an error.
        if !log.succeeded() {
            return Ok(BTreeSet::new());
        }
        let log = String::from_utf8_lossy(&log.stdout);
        let made = log.lines().filter_map(|line| line.split_once(' '));
        let made = made.filter(|(_, how)| {
            MADE.captures(how).is_some_and(|made| &made[1] != TAKEN) || MERGED.is_in(how)
        });
        made.map(|(commit, _)| Git::id(commit)).collect()
    }

    /// The commits right below all of `own`.
    pub(crate) fn below(&self, own: &BTreeSet<Sha>) -> Result<BTreeSet<Sha>, Stays> {
        let asked: String = own.iter().map(|one| format!("{one}\n")).collect();
        let lines =
            self.told(&["rev-list", "--no-walk", "--parents", "--stdin"], &asked)?;
        let parents = lines.lines().flat_map(|line| line.split(' ').skip(1));
        let mut below = parents
            .map(Git::id)
            .collect::<Result<BTreeSet<Sha>, Stays>>()?;
        below.retain(|parent| !own.contains(parent));
        Ok(below)
    }

    /// The branches that the clone stands on, whose rebase goes on in it, that it left since `since`, and from which a
    /// commit of `own` was fetched.
    pub(crate) fn stood(
        &self,
        since: At,
        own: &BTreeSet<Sha>,
    ) -> Result<Vec<String>, Stays> {
        let mut stood = vec![
            self.or_none(&["symbolic-ref", "--quiet", "--short", "HEAD"])?
                .trim()
                .to_owned(),
        ];
        let [merge, apply, fetched] = self.kept([
            "rebase-merge/head-name",
            "rebase-apply/head-name",
            "FETCH_HEAD",
        ])?;
        let rebased = [merge, apply].into_iter().flatten();
        stood.extend(rebased.map(|name| name.trim().to_owned()));
        // In a clone that never stood on a commit git has no log to read, and says so by an error.
        let log = self.run(
            &["log", "-g", "--date=unix", "--format=%gd %gs", "HEAD"],
            "",
            &[],
        )?;
        let is_none = !log.succeeded()
            && self.run(&["reflog", "exists", "HEAD"], "", &[])?.code == Some(1);
        let log = if is_none {
            String::new()
        } else {
            Git::text(log)?
        };
        for left in log.lines().filter_map(|line| LEFT.captures(line)) {
            // A time that does not read counts as a late one.
            if left[1]
                .parse()
                .map_or(true, |at: i64| at >= Timestamp::from(since).as_second())
            {
                stood.push(left[2].to_owned());
            }
        }
        let fetched = fetched.unwrap_or_default();
        for came in fetched.lines().filter_map(|line| CAME.captures(line)) {
            if own.iter().any(|own| own.as_str() == &came[1]) {
                stood.push(came[2].to_owned());
            }
        }
        Ok(stood)
    }

    /// The text of each of these files of git's own; none where there is none.
    fn kept<const N: usize>(
        &self,
        names: [&str; N],
    ) -> Result<[Option<String>; N], Stays> {
        let asked = names.map(|name| ["--git-path", name]);
        let told = self.read(&[&["rev-parse"], asked.as_flattened()].concat())?;
        // Each is relative to the clone, or whole in a linked work tree.
        let paths = told.lines().map(|path| self.clone.join(path));
        let texts = paths.map(|path| {
            let text = fs::read(&path).if_there().map_err(|error| {
                Stays::Here(format!("{} does not read: {error}", path.display()))
            })?;
            Ok(text.map(|text| String::from_utf8_lossy(&text).into_owned()))
        });
        let texts = texts.collect::<Result<Vec<_>, Stays>>()?;
        texts
            .try_into()
            .map_err(|_| Stays::here("git does not name its own files"))
    }

    /// The ids of the commits, folders and files of `branches` that none of `heads` holds.
    pub(crate) fn objects(
        &self,
        branches: &[&str],
        heads: &BTreeSet<Sha>,
    ) -> Result<BTreeSet<String>, Stays> {
        let asked = self.but_for(&branches.join("\n"), heads)?;
        let held = self.told(&["rev-list", "--objects", "--stdin"], &asked)?;
        let ids = held.lines().filter_map(|line| line.split(' ').next());
        Ok(ids.map(str::to_owned).collect())
    }

    /// Puts `patch` into the clone's files, or into none of them. False where one no longer fits.
    pub(crate) fn applies(&self, patch: &str) -> Result<bool, Stays> {
        let done = self.run(&["apply", "--whitespace=nowarn"], patch, &[])?;
        Ok(done.succeeded())
    }

    /// Whether the clone's files hold what `patch` puts into them.
    pub(crate) fn has_applied(&self, patch: &str) -> Result<bool, Stays> {
        let done = self.run(&["apply", "--reverse", "--check"], patch, &[])?;
        Ok(done.succeeded())
    }

    /// The files of `tree`, or of a commit's, by their paths, each with its id.
    pub(crate) fn files(&self, tree: &Sha) -> Result<BTreeMap<String, String>, Stays> {
        self.held_as(tree, |_| true)
    }

    /// The same without its links and submodules, whose text is no file's.
    pub(crate) fn plain_files(
        &self,
        tree: &Sha,
    ) -> Result<BTreeMap<String, String>, Stays> {
        self.held_as(tree, |mode| mode.starts_with("100"))
    }

    /// The files of `tree` whose mode is one that `asked` takes.
    fn held_as(
        &self,
        tree: &Sha,
        asked: impl Fn(&str) -> bool,
    ) -> Result<BTreeMap<String, String>, Stays> {
        let entries = self.listed(tree)?;
        let files = entries.split_terminator('\0').filter_map(|entry| {
            let (meta, path) = entry.split_once('\t')?;
            let mut words = meta.split(' ');
            words.next().filter(|mode| asked(mode))?;
            Some((path.to_owned(), words.nth(1)?.to_owned()))
        });
        Ok(files.collect())
    }

    /// The files that differ from `base` in `tree`.
    pub(crate) fn changed(&self, base: &Sha, tree: &Sha) -> Result<Vec<Change>, Stays> {
        let told = self.read(&[
            "diff-tree",
            "-r",
            "--no-renames",
            "--raw",
            "-z",
            base.as_str(),
            tree.as_str(),
        ])?;
        let told: Vec<&str> = told.split_terminator('\0').collect();
        let changes = told.as_chunks::<2>().0.iter().map(|[meta, path]| {
            // The modes before and now, the ids before and now, and the kind of the change.
            let words: Vec<&str> = meta.split(' ').collect();
            let [_, mode, _, blob, _] = words[..] else {
                return Err(Stays::Here(format!(
                    "git does not read the commit: {meta:?}"
                )));
            };
            Ok(Change {
                mode: mode.to_owned(),
                blob: blob.to_owned(),
                path: (*path).to_owned(),
            })
        });
        changes.collect()
    }

    /// What each of these files holds, in their order, read by one git for all.
    pub(crate) fn held<'i>(
        &self,
        ids: impl IntoIterator<Item = &'i str>,
    ) -> Result<Vec<Vec<u8>>, Stays> {
        let asked: String = ids.into_iter().map(|id| format!("{id}\n")).collect();
        let done = self.run(&["cat-file", "--batch"], &asked, &[])?.checked();
        let told = done.map_err(|error| {
            Stays::Here(format!("git does not read the files: {error}"))
        })?;
        let mut rest = told.stdout.as_slice();
        let mut held = Vec::new();
        for id in asked.lines() {
            let (text, below) = Git::one(rest)
                .ok_or_else(|| Stays::Here(format!("git does not read the file {id}")))?;
            held.push(text.to_vec());
            rest = below;
        }
        Ok(held)
    }

    /// The first file of what `cat-file` says, and what stands below it: a line with its id, its kind and its length, the
    /// file, and the end of a line.
    fn one(told: &[u8]) -> Option<(&[u8], &[u8])> {
        let end = told.iter().position(|byte| *byte == b'\n')?;
        let length: usize = std::str::from_utf8(&told[..end])
            .ok()?
            .split(' ')
            .nth(2)?
            .parse()
            .ok()?;
        let (text, below) = told[end + 1..].split_at_checked(length)?;
        Some((text, below.strip_prefix(b"\n")?))
    }

    /// `tree` without the files `left`.
    pub(crate) fn without(&self, tree: &Sha, left: &[String]) -> Result<Sha, Stays> {
        if left.is_empty() {
            return Ok(tree.clone());
        }
        let paths: String = left.iter().map(|path| format!("{path}\0")).collect();
        self.indexed(tree, &["--force-remove", "-z", "--stdin"], &paths)
    }

    /// `tree` with `files`, each by its path with its text.
    pub(crate) fn with(
        &self,
        tree: &Sha,
        files: &BTreeMap<String, String>,
    ) -> Result<Sha, Stays> {
        let unlaid =
            |error: io::Error| Stays::Here(format!("the files are not laid: {error}"));
        let folder = tempfile::tempdir().map_err(unlaid)?;
        let mut texts = String::new();
        for (number, text) in files.values().enumerate() {
            let file = folder.path().join(number.to_string());
            fs::write(&file, text).map_err(unlaid)?;
            texts.push_str(&format!("{}\n", file.display()));
        }
        let hash = ["hash-object", "-w", "--no-filters", "--stdin-paths"];
        let blobs = self.told(&hash, &texts)?;
        let entries = files.keys().zip(blobs.lines());
        let entries: String = entries
            .map(|(path, blob)| format!("{} {blob}\t{path}\0", TEXT[0]))
            .collect();
        self.indexed(tree, &["-z", "--index-info"], &entries)
    }

    /// `tree` once `git update-index` did `words` with `input` to it, in an index of its own.
    fn indexed(&self, tree: &Sha, words: &[&str], input: &str) -> Result<Sha, Stays> {
        let folder = tempfile::tempdir()
            .map_err(|error| Stays::Here(format!("no index for the files: {error}")))?;
        let index = folder.path().join("index");
        let index = [("GIT_INDEX_FILE", index.as_os_str())];
        let on = |words: &[&str], input: &str| Git::text(self.run(words, input, &index)?);
        on(&["read-tree", tree.as_str()], "")?;
        on(&[&["update-index"], words].concat(), input)?;
        Git::id(&on(&["write-tree"], "")?)
    }

    /// A commit of `tree` on `base` that no branch holds, made now: another one at each second.
    pub(crate) fn commit_now(&self, base: &Sha, tree: &Sha) -> Result<Sha, Stays> {
        self.committed(Some(base), tree, MESSAGE, &[])
    }

    /// The commit of `tree` on `base`, that no branch holds and that has the date of `base`: the same one whenever it is made.
    pub(crate) fn commit(&self, base: &Sha, tree: &Sha) -> Result<Sha, Stays> {
        let shown = [
            "show",
            "-s",
            "--no-show-signature",
            "--format=@%ct +0000",
            base.as_str(),
        ];
        let date = self.read(&shown)?;
        let date = OsStr::new(date.trim());
        self.committed(Some(base), tree, MESSAGE, &DATES.map(|name| (name, date)))
    }

    /// The files and the message of `commit` on a commit of no files: all that its pack tells.
    pub(crate) fn by_itself(&self, commit: &Sha) -> Result<(Sha, Sha), Stays> {
        let said = [
            "show",
            "-s",
            "--no-show-signature",
            "--format=%B",
            commit.as_str(),
        ];
        let (nothing, message) = (self.nothing()?, self.read(&said)?);
        let whole =
            self.committed(Some(&nothing), &self.tree_of(commit)?, &message, &[])?;
        Ok((nothing, whole))
    }

    /// A commit of `tree` on `base`, or on none, with `message`, made with `more` in git's environment.
    fn committed(
        &self,
        base: Option<&Sha>,
        tree: &Sha,
        message: &str,
        more: &[(&str, &OsStr)],
    ) -> Result<Sha, Stays> {
        let mut words = vec!["commit-tree", "--no-gpg-sign", "-F", "-"];
        words.extend(base.into_iter().flat_map(|base| ["-p", base.as_str()]));
        words.push(tree.as_str());
        let made = Git::id(&Git::text(self.run(&words, message, more)?)?)?;
        self.trees.borrow_mut().insert(made.clone(), tree.clone());
        Ok(made)
    }
}
