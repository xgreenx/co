//! A repository of `co`'s own that borrows a clone's objects.

use std::{
    env,
    ffi::OsString,
    io,
    path::{
        Path,
        PathBuf,
    },
    rc::Rc,
    time::Duration,
};

use co_core::{
    Command,
    CommandRunner,
    Done,
    Env,
    RunError,
    Sha,
};
use tempfile::TempDir;

/// An empty bare repository that borrows the objects of a clone. Git reads none of the clone's settings, attributes and
/// hooks there, so no program that they name starts, and it needs no sandbox: macOS allows none inside another.
pub struct LentRepo<'a> {
    runner: &'a dyn CommandRunner,
    deadline: Duration,
    /// The repository, one for all that lend to it.
    own: Rc<TempDir>,
    /// What git reads of the clone, by the variables that name it.
    lent: Vec<(OsString, OsString)>,
    /// The top folder of the files that git compares with the index; none where it compares none.
    files: Option<PathBuf>,
    /// What git's answer holds, and the most bytes that it may take.
    most: Option<(&'static str, u64)>,
}

/// Why there is none.
#[derive(Debug, thiserror::Error)]
pub enum LentError {
    /// Its folder is not made.
    #[error("no folder for an empty repository: {0}")]
    Folder(#[from] io::Error),
    /// Git does not make it, or does not answer in the clone.
    #[error(transparent)]
    Git(#[from] RunError),
    /// The path of a clone holds the sign that parts one path from the next.
    #[error("git takes no such path: {0}")]
    Path(#[from] env::JoinPathsError),
    /// The clone names no index and no objects.
    #[error("git does not tell where it keeps its files")]
    Untold,
}

impl<'a> LentRepo<'a> {
    /// One that borrows nothing yet; git has `deadline` for each question.
    pub fn empty(
        runner: &'a dyn CommandRunner,
        deadline: Duration,
    ) -> Result<LentRepo<'a>, LentError> {
        let repo = LentRepo {
            runner,
            deadline,
            own: Rc::new(tempfile::tempdir()?),
            lent: Vec::new(),
            files: None,
            most: None,
        };
        repo.git(&["init", "--quiet", "--bare", "--template=", "."])?
            .checked()?;
        Ok(repo)
    }

    /// The same one, borrowing from the folder `objects`.
    pub fn borrows(&self, objects: &Path) -> LentRepo<'a> {
        LentRepo {
            own: Rc::clone(&self.own),
            lent: vec![("GIT_ALTERNATE_OBJECT_DIRECTORIES".into(), objects.into())],
            files: None,
            ..*self
        }
    }

    /// The same one, borrowing from the bare repository at `bare` too.
    pub fn borrows_too(mut self, bare: &Path) -> Result<LentRepo<'a>, LentError> {
        const LENT: &str = "GIT_ALTERNATE_OBJECT_DIRECTORIES";
        let objects = bare.join("objects");
        match self.lent.iter_mut().find(|(name, _)| name == LENT) {
            Some((_, lent)) => {
                let all = env::split_paths(lent).chain([objects]);
                *lent = env::join_paths(all.collect::<Vec<_>>())?;
            }
            None => self.lent.push((LENT.into(), objects.into())),
        }
        Ok(self)
    }

    /// The text of each of the files `asked`, a commit and a path; none for one that is not here, or is a folder.
    pub fn texts(
        &self,
        asked: &[(&Sha, &str)],
    ) -> Result<Vec<Option<String>>, LentError> {
        let words = asked
            .iter()
            .map(|(commit, path)| match path.contains('\n') {
                // Git reads a name a line, and finds nothing by an empty one.
                true => "\n".to_owned(),
                false => format!("{commit}:{path}\n"),
            });
        let words: String = words.collect();
        let told =
            self.fed(&["cat-file", "--batch=%(objecttype) %(objectsize)"], words)?;
        let told = told.checked()?.stdout;
        let mut rest = &told[..];
        let mut texts = Vec::new();
        for _ in asked {
            let end = rest.iter().position(|byte| *byte == b'\n');
            let (line, behind) = rest.split_at(end.ok_or(LentError::Untold)?);
            rest = &behind[1..];
            // Of one that it lacks it says `<name> missing`.
            let line = String::from_utf8_lossy(line);
            let object = line
                .split_once(' ')
                .and_then(|(kind, size)| Some((kind, size.parse::<usize>().ok()?)));
            let Some((kind, size)) = object else {
                texts.push(None);
                continue;
            };
            let (text, behind) = rest.split_at_checked(size).ok_or(LentError::Untold)?;
            let is_file = kind == "blob";
            texts.push(is_file.then(|| String::from_utf8_lossy(text).into_owned()));
            rest = behind.get(1..).ok_or(LentError::Untold)?;
        }
        Ok(texts)
    }

    /// The same one, borrowing from each of these folders of objects.
    pub(crate) fn borrows_all(
        &self,
        objects: &[PathBuf],
    ) -> Result<LentRepo<'a>, LentError> {
        Ok(self.borrows(Path::new(&env::join_paths(objects)?)))
    }

    /// The same one, whose new objects go into the folder `objects`, which outlives it.
    pub(crate) fn keeps_in(mut self, objects: &Path) -> LentRepo<'a> {
        let own = ("GIT_OBJECT_DIRECTORY".into(), objects.into());
        self.lent.push(own);
        self
    }

    /// The same one for the files in `top`, a repository of `co`'s own: what git writes there are its objects, its index and
    /// its files, each with the bytes that a tree holds. Its settings and hooks stay unread, since what ran there could write
    /// them.
    pub(crate) fn writes_to(&self, top: &Path) -> LentRepo<'a> {
        let git = top.join(".git");
        let own = [
            ("GIT_OBJECT_DIRECTORY", git.join("objects")),
            ("GIT_INDEX_FILE", git.join("index")),
        ];
        let lent = own.map(|(name, path)| (name.into(), path.into()));
        LentRepo {
            own: Rc::clone(&self.own),
            lent: lent.into(),
            files: None,
            ..*self
        }
        .over(top)
    }

    /// What git answers to `words` in the repository of the folder `top`.
    pub(crate) fn asks_in(&self, top: &Path, words: &[&str]) -> Result<Done, RunError> {
        self.asks_by(&top.join(".git"), top, words)
    }

    /// Git's own folder of the repository `at`, a clone or a bare one.
    fn git_dir(at: &Path) -> PathBuf {
        let own = at.join(".git");
        if own.exists() { own } else { at.to_owned() }
    }

    /// The folder with the objects of the repository `at`, a clone or a bare one; none where git knows no repository there.
    pub(crate) fn objects_of(&self, at: &Path) -> Result<Option<PathBuf>, LentError> {
        let git_dir = LentRepo::git_dir(at);
        let words = [
            "rev-parse",
            "--path-format=absolute",
            "--git-path",
            "objects",
        ];
        let told = self.asks_by(&git_dir, at, &words)?;
        let path =
            String::from_utf8(told.stdout.clone()).map_err(|_| LentError::Untold)?;
        Ok(told
            .succeeded()
            .then(|| PathBuf::from(path.trim_end_matches('\n'))))
    }

    /// What git answers to `words` in `folder` of the repository whose own folder is `git_dir`.
    fn asks_by(
        &self,
        git_dir: &Path,
        folder: &Path,
        words: &[&str],
    ) -> Result<Done, RunError> {
        let git = format!("--git-dir={}", git_dir.display());
        let words = [&[git.as_str()], words].concat();
        self.runner.run(&self.asks(&words, folder, &[]))
    }

    /// The same one, borrowing from the clone whose top folder is `top`, or from the bare repository there, and its commit; none
    /// before its first.
    /// It lists the files of the clone's index, which git only reads.
    pub fn borrows_of(
        &self,
        top: &Path,
    ) -> Result<(LentRepo<'a>, Option<Sha>), LentError> {
        let git = format!("--git-dir={}", LentRepo::git_dir(top).display());
        let paths = [
            "--path-format=absolute",
            "--git-path",
            "index",
            "--git-path",
            "objects",
            "--git-path",
            "shallow",
        ];
        let asked = [
            &[git.as_str(), "rev-parse"],
            &paths[..],
            &["--default", "HEAD"],
        ]
        .concat();
        let done = self.asks(&asked, top, &[]);
        let done = self.runner.run(&done)?.checked()?;
        let told = String::from_utf8_lossy(&done.stdout).into_owned();
        let mut told = told.lines();
        let (Some(index), Some(objects), Some(shallow)) =
            (told.next(), told.next(), told.next())
        else {
            return Err(LentError::Untold);
        };
        let head = told.next().map(str::parse).transpose();
        let head = head.map_err(|_| LentError::Untold)?;
        let mut repo = self.borrows(Path::new(objects));
        repo.lent
            .push(("GIT_INDEX_FILE".into(), PathBuf::from(index).into()));
        // It names the commits at which the history of a clone with a part of it begins.
        if Path::new(shallow).exists() {
            repo.lent.push(("GIT_SHALLOW_FILE".into(), shallow.into()));
        }
        Ok((repo, head))
    }

    /// The same one over the files below `top`. Their attributes name filters that no settings here define, so none starts.
    pub fn over(mut self, top: &Path) -> LentRepo<'a> {
        self.lent.push(("GIT_WORK_TREE".into(), top.into()));
        self.files = Some(top.to_owned());
        self
    }

    /// The same one, where an answer to [`LentRepo::git`] or [`LentRepo::fed`], which holds `what`, is refused past `most`
    /// bytes.
    pub fn at_most(mut self, what: &'static str, most: u64) -> LentRepo<'a> {
        self.most = Some((what, most));
        self
    }

    /// The same one, where git has `deadline` for each question.
    pub fn ends_within(mut self, deadline: Duration) -> LentRepo<'a> {
        self.deadline = deadline;
        self
    }

    /// The commits of the refs of the clone whose top folder is `top`, by name, but for those that stand for a remote's. A tag
    /// with a text of its own has the commit that it stands on.
    pub fn refs_of(&self, top: &Path) -> Result<Vec<(String, Sha)>, LentError> {
        let git = format!("--git-dir={}", top.join(".git").display());
        let format = "--format=%(refname) %(objectname) %(*objectname)";
        let asked = self.asks(&[&git, "for-each-ref", format], top, &[]);
        let done = self.runner.run(&asked)?.checked()?;
        let told = String::from_utf8_lossy(&done.stdout).into_owned();
        let refs = told
            .lines()
            .filter(|line| !line.starts_with("refs/remotes/"));
        let read = refs.map(|line| {
            let mut words = line.split_whitespace();
            let name = words.next().ok_or(LentError::Untold)?;
            let commit = words.last().ok_or(LentError::Untold)?;
            let commit = commit.parse().map_err(|_| LentError::Untold)?;
            Ok((name.to_owned(), commit))
        });
        read.collect()
    }

    /// What git answers to `words`.
    pub fn git(&self, words: &[&str]) -> Result<Done, RunError> {
        self.fed(words, "")
    }

    /// What git answers to `words` about `commits` of the clone at `clone`, which this borrows from. Where it fails and the
    /// clone lacks files of theirs, the error says how to fetch them.
    pub fn git_about(
        &self,
        (clone, commits): (&Path, &[&Sha]),
        words: &[&str],
    ) -> Result<Done, RunError> {
        let done = self.git(words)?;
        if done.succeeded() || !self.lacks(commits)? {
            return Ok(done);
        }
        Err(RunError::Partial {
            clone: clone.to_owned(),
            said: done.said(),
        })
    }

    /// Whether a folder or a file of one of `commits` is not here. Of a commit that is not here itself this tells nothing.
    pub fn lacks(&self, commits: &[&Sha]) -> Result<bool, RunError> {
        let asked = ["rev-list", "--objects", "--no-walk", "--missing=print"];
        let commits = commits.iter().map(|commit| commit.as_str());
        let words: Vec<&str> = asked.into_iter().chain(commits).collect();
        let told = self.runner.run(&self.question(&words, ""))?;
        // Each that is not here stands on a line of its own, behind this sign.
        Ok(told
            .stdout
            .split(|byte| *byte == b'\n')
            .any(|line| line.starts_with(b"?")))
    }

    /// What git answers to `words` with `input` on its standard input.
    pub fn fed(
        &self,
        words: &[&str],
        input: impl Into<Vec<u8>>,
    ) -> Result<Done, RunError> {
        let mut asked = self.question(words, input);
        if let Some((what, most)) = self.most {
            asked = asked.at_most(what, most);
        }
        self.runner.run(&asked)
    }

    /// `words` to git in this repository, with `input` on its standard input.
    fn question(&self, words: &[&str], input: impl Into<Vec<u8>>) -> Command<'static> {
        let own = self.own.path();
        let more = [&self.lent[..], &[("GIT_DIR".into(), own.into())]].concat();
        let folder = self.files.as_deref().unwrap_or(own);
        self.asks(words, folder, &more).input(input)
    }

    /// A question to git in `folder`, with the same switches wherever it is asked: it takes no variable of the caller's
    /// that git reads but `more`, fetches nothing, runs no hook and takes no replacement of an object.
    fn asks(
        &self,
        words: &[&str],
        folder: &Path,
        more: &[(OsString, OsString)],
    ) -> Command<'static> {
        let mut env = Env::current().real().own_git();
        for (name, value) in [
            ("GIT_NO_LAZY_FETCH", "1"),
            ("GIT_NO_REPLACE_OBJECTS", "1"),
            ("GIT_OPTIONAL_LOCKS", "0"),
        ] {
            env.0.insert(name.into(), value.into());
        }
        env.0.extend(more.iter().cloned());
        let own = ["-c", "protocol.allow=never"];
        Command::steady_git(&[&own, words].concat(), self.deadline)
            .cwd(folder)
            .env(env)
    }
}
