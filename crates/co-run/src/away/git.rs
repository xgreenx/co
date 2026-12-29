//! What a clone's git holds, read as the commits have it.

use std::{
    cell::RefCell,
    collections::{
        BTreeMap,
        BTreeSet,
    },
    ffi::OsStr,
    fmt::Display,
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
    GitDir,
    Holds,
    IfThere as _,
    RunError,
    Sha,
    pattern,
};
use jiff::Timestamp;
use regex::Regex;

use super::{
    Joins,
    Stays,
    TEXT,
};
use crate::lent::LentRepo;

/// How long git has for each step.
const DEADLINE: Duration = Duration::from_secs(120);
/// The line before the bytes of a file that is no text.
const PACKED: &[u8] = b"GIT binary patch";

/// A line of `HEAD`'s log on which the clone left a branch.
static LEFT: LazyLock<Regex> =
    pattern!(r"^HEAD@\{(\d+)\} checkout: moving from (\S+) to .*$");
/// A line of `FETCH_HEAD`: a commit, and the branch it came from.
static CAME: LazyLock<Regex> = pattern!(r"^(\w+)\t.*branch '([^']+)' of ");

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

/// The words of git before two trees whose difference `git apply` takes, byte for byte.
const PATCH: [&str; 10] = [
    "diff",
    "--binary",
    "--full-index",
    "--no-renames",
    "--no-color",
    "--no-ext-diff",
    "--no-textconv",
    "--src-prefix=a/",
    "--dst-prefix=b/",
    "--end-of-options",
];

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

    /// Whether the clone holds each of `commits`; asked once for all, with their trees.
    fn holds_each(&self, commits: [&Sha; 2]) -> Result<bool, Stays> {
        let asked = commits
            .map(|commit| format!("{commit}^{{tree}}\n"))
            .concat();
        let told = self.told(&["cat-file", "--batch-check=%(objectname)"], &asked)?;
        // Of one that it lacks it says `<name> missing`.
        if told.lines().any(|line| line.contains(' ')) {
            return Ok(false);
        }
        for (commit, tree) in commits.into_iter().zip(told.lines()) {
            self.trees
                .borrow_mut()
                .insert(commit.clone(), Git::id(tree)?);
        }
        Ok(true)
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

    /// `commit` with all its files and without those before it, as git packs them.
    pub(crate) fn packed(&self, commit: &Sha) -> Result<Vec<u8>, Stays> {
        let objects =
            self.read(&["rev-list", "--objects", "--no-walk", commit.as_str()])?;
        let ids = objects.lines().filter_map(|line| line.split(' ').next());
        let ids: String = ids.map(|id| format!("{id}\n")).collect();
        let done = self.run(&["pack-objects", "--quiet", "--stdout"], &ids, &[])?;
        Ok(done.checked().map_err(Stays::unread)?.stdout)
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
        let asked: String = heads.iter().map(|head| format!("{head}\n")).collect();
        let here = [("GIT_NO_LAZY_FETCH", OsStr::new("1"))];
        let told = Git::text(self.run(
            &["cat-file", "--batch-check=%(objectname)"],
            &asked,
            &here,
        )?)?;
        // Of one that it lacks it says `<id> missing`.
        let held = told.lines().filter(|line| !line.contains(' '));
        let held: String = held.map(|head| format!("^{head}\n")).collect();
        Ok(format!("{name}\n{held}"))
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

    /// A file that `git archive` puts through a filter of the clone's.
    pub(crate) fn filtered(&self, commit: &Sha) -> Result<Option<String>, Stays> {
        let files = self.paths(commit)?.into_iter();
        let files: String = files.map(|file| file + "\0").collect();
        let source = format!("--source={commit}");
        let told =
            self.told(&["check-attr", &source, "-z", "--stdin", "filter"], &files)?;
        let told: Vec<&str> = told.split_terminator('\0').collect();
        // Each file is three words: its path, the attribute and its value.
        let filtered = told
            .as_chunks::<3>()
            .0
            .iter()
            .find(|[_, _, value]| !["unspecified", "unset"].contains(value));
        Ok(filtered.map(|[path, ..]| (*path).to_owned()))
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

/// The commits of a clone as another machine gets them, read in a [`LentRepo`].
pub(crate) struct Objects<'a> {
    git: &'a Git<'a>,
    lent: LentRepo<'a>,
}

impl Ancestry for Objects<'_> {
    fn ran(&self, args: &[&str]) -> Result<Done, RunError> {
        self.lent.git(args)
    }
}

impl<'a> Objects<'a> {
    pub(crate) fn of(git: &'a Git<'a>) -> Result<Objects<'a>, Stays> {
        let unmade = |error: &dyn Display| {
            Stays::Here(format!("the commit is not packed: {error}"))
        };
        let shared =
            GitDir::shared(git.clone, git.runner).map_err(|error| unmade(&error))?;
        let empty =
            LentRepo::empty(git.runner, DEADLINE).map_err(|error| unmade(&error))?;
        Ok(Objects {
            git,
            lent: empty.borrows(&shared.join("objects")),
        })
    }

    fn run(&self, words: &[&str]) -> Result<Done, Stays> {
        self.ran(words).map_err(Stays::unread)
    }

    /// What it writes to `words` for another machine.
    fn written(&self, words: &[&str]) -> Result<Vec<u8>, Stays> {
        let done = self.run(words)?.checked();
        let done = done.map_err(|error| {
            Stays::Here(format!("git does not write the commit: {error}"))
        })?;
        Ok(done.stdout)
    }

    /// The files of `commit` as a tar.
    pub(crate) fn archive(&self, commit: &Sha) -> Result<Vec<u8>, Stays> {
        self.written(&[
            "archive",
            "--format=tar",
            "--end-of-options",
            commit.as_str(),
        ])
    }

    /// The files that run in place of those of `commit` where the machine holds `main`: where that has something which the
    /// commit lacks, those of a merge, so that the difference is the commit's own change alone and what the machine built of
    /// `main` serves for the rest.
    pub(crate) fn joined(&self, main: &Sha, commit: &Sha) -> Result<(Sha, Joins), Stays> {
        if self.before(main, commit)? {
            return Ok((commit.clone(), Joins::Nothing));
        }
        let done = self.run(&[
            "merge-tree",
            "--write-tree",
            "--no-messages",
            "--end-of-options",
            main.as_str(),
            commit.as_str(),
        ])?;
        if done.code == Some(0) {
            let merged = Git::id(&String::from_utf8_lossy(&done.stdout))?;
            if merged != self.git.tree_of(main)? {
                return Ok((merged, Joins::With(main.clone())));
            }
        }
        Ok((commit.clone(), Joins::Not(main.clone())))
    }

    /// The files that `commit` holds otherwise than the tree `ran`, by their paths.
    pub(crate) fn differs(
        &self,
        commit: &Sha,
        ran: &Sha,
    ) -> Result<BTreeSet<String>, Stays> {
        let differs = self.written(&[
            "diff",
            "--name-only",
            "--no-renames",
            "-z",
            "--end-of-options",
            commit.as_str(),
            ran.as_str(),
        ])?;
        let differs = String::from_utf8_lossy(&differs);
        Ok(differs.split_terminator('\0').map(str::to_owned).collect())
    }

    /// What `commit` changes in the files of `base`, byte for byte, as `git apply` takes it; none where it holds a file's
    /// bytes as git packs them, which no search for secrets reads.
    pub(crate) fn difference(
        &self,
        base: &Sha,
        commit: &Sha,
    ) -> Result<Option<Vec<u8>>, Stays> {
        let words = [&PATCH[..], &[base.as_str(), commit.as_str()]].concat();
        let difference = self.written(&words)?;
        // A line of a file's text stands behind a sign or a space.
        let packed = difference
            .split(|byte| *byte == b'\n')
            .any(|line| line == PACKED);
        Ok((!packed).then_some(difference))
    }

    /// Whether `commit` is `head` or one before it.
    fn before(&self, commit: &Sha, head: &Sha) -> Result<bool, Stays> {
        let holds = self.holds(head.as_str(), commit.as_str());
        Ok(holds.map_err(Stays::unread)? == Holds::Yes)
    }

    /// Whether `commit` goes as a difference from `base`: that starts from an earlier commit of the same line, its own or
    /// that of the shown `main`, and is not empty.
    pub(crate) fn compares(
        &self,
        base: &Sha,
        commit: &Sha,
        main: &Sha,
    ) -> Result<bool, Stays> {
        Ok(self.git.holds_each([base, commit])?
            && self.git.tree_of(base)? != self.git.tree_of(commit)?
            && (self.before(base, commit)? || self.before(base, main)?))
    }
}
