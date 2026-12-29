//! What an answer to somebody outside the team may draw on: listed files at one commit, pull requests and pages. What
//! is not listed does not exist for its look-ups, and none of them asks the network.

use std::{
    fmt::{
        self,
        Display,
        Formatter,
        Write as _,
    },
    path::{
        Path,
        PathBuf,
    },
    sync::LazyLock,
    time::Duration,
};

use crate::source::{
    SlackLevel,
    SlackOpen,
};
use co_core::{
    Approvals,
    At,
    Command,
    CommandRunner,
    Env,
    OneLine as _,
    PrState,
    PullRequestRef,
    Repo,
    Sha,
    pattern,
};
use regex::Regex;
use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    leaving::Proof,
    look::{
        ANSWER,
        FOUND,
        LINES,
        Lines,
        LookError,
        World,
    },
    server::Looks,
};

/// Each look-up's name, description and arguments, as a tool list holds them.
const LOOKS: &str = include_str!("sources.json");
/// How long one git command may take.
const DEADLINE: Duration = Duration::from_secs(20);
/// The most hits of one file.
const A_FILE: &str = "--max-count=20";
/// What stands for anything that is not there or not listed. It repeats nothing of the question, whose words would
/// else count as shown.
const NONE: &str = "none: nothing of that name is there";

/// The first word of an answer, by which [`Shelf::place`] knows how to read its lines.
const FILE: &str = "file";
const FOLDER: &str = "folder";
const HITS: &str = "found";
const REQUESTS: &str = "requests";
const PAGE: &str = "page";

/// A search's hit behind its number: repository, path and line.
static HIT: LazyLock<Regex> = pattern!(r"^(\S+) ([^:]+):(\d+): ");

/// What questions are answered from.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Shelf {
    /// The files.
    pub files: Vec<Files>,
    /// The repositories that can't be read now, each with whose questions it would answer.
    pub out: Vec<(Repo, SlackLevel)>,
    /// The pull requests, newest first.
    pub requests: Vec<Request>,
    /// The pages.
    pub pages: Vec<Page>,
}

/// The version of a repository that its files are read at.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReadVersion {
    /// Its main branch.
    Main,
    /// What its users have.
    Live {
        /// When it was deployed.
        deployed: At,
        /// Whether a deployment that began later has not succeeded, so that newer code may be live.
        unsettled: bool,
    },
}

impl Display for ReadVersion {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            ReadVersion::Main => f.write_str("the newest code"),
            ReadVersion::Live {
                deployed,
                unsettled,
            } => {
                write!(f, "live, deployed {deployed}")?;
                match unsettled {
                    true => f.write_str(
                        "; a later deployment has not succeeded, so newer code may be live",
                    ),
                    false => Ok(()),
                }
            }
        }
    }
}

/// Open files of one repository, as one commit holds them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Files {
    /// The repository.
    pub repository: Repo,
    /// What of it is open, and nothing beside it.
    pub open: SlackOpen,
    /// The version that the commit is.
    pub version: ReadVersion,
    /// The git folder that holds the commit.
    pub git_dir: PathBuf,
    /// The commit.
    pub commit: Sha,
}

/// A pull request that may be told of.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    /// The pull request.
    pub link: PullRequestRef,
    /// Its title.
    pub title: String,
    /// Its state.
    pub state: PrState,
    /// Since when it is in that state.
    pub since: At,
}

/// A text the program wrote for telling, such as where a task stands.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Page {
    /// Its name.
    pub name: String,
    /// Its text.
    pub text: String,
    /// Whose questions it answers.
    pub level: SlackLevel,
}

impl Files {
    /// The open paths at or below `path`: `path` itself inside an open one, else each open one inside `path`.
    fn open_at(&self, path: &str) -> Vec<String> {
        let asked = Path::new(path);
        if self.open.holds(asked) {
            return vec![path.to_owned()];
        }
        let paths = self.open.paths.iter();
        let paths = paths.map(|open| open.strip_prefix(".").unwrap_or(open));
        paths
            .filter(|open| open.starts_with(asked))
            .map(|open| open.display().to_string())
            .collect()
    }
}

impl Shelf {
    /// What of it whoever asks at `level` may read: a pull request goes with a source that tells of its repository's.
    pub(crate) fn open_to(&self, level: SlackLevel) -> Shelf {
        let files: Vec<Files> = self
            .files
            .iter()
            .filter(|files| files.open.level <= level)
            .cloned()
            .collect();
        let told = |request: &&Request| {
            let of = |files: &Files| {
                files.open.requests && files.repository == request.link.repo
            };
            files.iter().any(of)
        };
        Shelf {
            requests: self.requests.iter().filter(told).cloned().collect(),
            pages: self
                .pages
                .iter()
                .filter(|page| page.level <= level)
                .cloned()
                .collect(),
            out: self
                .out
                .iter()
                .filter(|(_, least)| *least <= level)
                .cloned()
                .collect(),
            files,
        }
    }

    fn of(&self, repository: &str) -> impl Iterator<Item = &Files> {
        self.files.iter().filter(move |files| {
            let repo = &files.repository;
            repo.as_str().eq_ignore_ascii_case(repository)
                || repo.name().eq_ignore_ascii_case(repository)
        })
    }

    /// The place that the line numbered `line` of `answer`, a look-up's, shows; none where it shows no such line.
    pub(crate) fn place(&self, answer: &str, line: usize) -> Option<Proof> {
        let (head, lines) = answer.split_once('\n')?;
        let number = format!("{line}: ");
        let shown = lines.lines().find_map(|text| text.strip_prefix(&number))?;
        let (kind, name) = head.split_once(' ').unwrap_or((head, ""));
        match kind {
            FILE => {
                let (repo, path) = name.split_once(' ')?;
                self.file(repo, path, line)
            }
            HITS => {
                let hit = HIT.captures(shown)?;
                self.file(&hit[1], &hit[2], hit[3].parse().ok()?)
            }
            REQUESTS => {
                let link = shown.split(' ').next()?.parse().ok()?;
                let listed = self.requests.iter().any(|request| request.link == link);
                listed.then_some(Proof::Request(link))
            }
            PAGE => {
                let page = self.pages.iter().find(|page| page.name == name)?;
                Some(Proof::Page(page.name.clone()))
            }
            _ => None,
        }
    }

    fn file(&self, repository: &str, path: &str, line: usize) -> Option<Proof> {
        let files = self
            .of(repository)
            .find(|files| files.open.holds(Path::new(path)))?;
        Some(Proof::File {
            repo: files.repository.clone(),
            at: files.commit.clone(),
            path: path.to_owned(),
            line,
        })
    }
}

/// One look-up, as a tool call names it.
#[derive(Debug, Deserialize)]
#[serde(tag = "name", content = "arguments", rename_all = "lowercase")]
enum Call {
    Search(Search),
    Read(Read),
    Pulls(Pulls),
    Page(Named),
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Search {
    text: String,
    #[serde(default)]
    repository: Option<String>,
    #[serde(default)]
    path: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Read {
    repository: String,
    path: String,
    #[serde(default)]
    start: Option<usize>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Pulls {
    #[serde(default)]
    words: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Named {
    name: String,
}

/// The look-ups over a [`Shelf`].
pub struct ShelfLooks<'s> {
    /// What they show.
    pub shelf: &'s Shelf,
    /// The patterns of a credential: an answer that holds one is refused.
    pub approvals: &'s Approvals,
    /// What runs git.
    pub runner: &'s dyn CommandRunner,
    /// The git program.
    pub git: PathBuf,
    /// The caller's environment, in which git reads no settings but its folder's.
    pub env: Env,
    /// The folder git runs in.
    pub folder: PathBuf,
}

impl Looks for ShelfLooks<'_> {
    fn list(&self) -> String {
        LOOKS.to_owned()
    }

    fn called(&self, params: &str) -> Result<String, LookError> {
        let call = serde_json::from_str(params)
            .map_err(|e| LookError::refused(e.to_string()))?;
        let text = match call {
            Call::Search(search) => self.search(&search),
            Call::Read(read) => self.read(&read),
            Call::Pulls(pulls) => Ok(self.pulls(&pulls)),
            Call::Page(page) => Ok(self.page(&page)),
        }?;
        LookError::unless_secret(text, self.approvals)
    }
}

impl ShelfLooks<'_> {
    /// `lines`, each behind its number, under a head of its `kind` and `name`.
    fn numbered(
        kind: &str,
        name: &str,
        lines: impl Iterator<Item = (usize, impl Display)>,
        most: usize,
    ) -> String {
        let shown = Lines(lines.map(|(number, line)| format!("{number}: {line}")))
            .cut("lines", most);
        match name {
            "" => format!("{kind}\n{shown}"),
            name => format!("{kind} {name}\n{shown}"),
        }
    }

    /// What git prints of `files`; `fine` are the exit codes of an answer.
    fn git(
        &self,
        files: &Files,
        args: &[&str],
        fine: &[i32],
    ) -> Result<String, LookError> {
        let program = [
            self.git.display().to_string(),
            "--literal-pathspecs".to_owned(),
        ];
        let folder = ["--git-dir".to_owned(), files.git_dir.display().to_string()];
        let settings = ["-c", "core.quotePath=false"].map(str::to_owned);
        let args = args.iter().map(|word| (*word).to_owned());
        let argv: Vec<String> = program
            .into_iter()
            .chain(folder)
            .chain(settings)
            .chain(args)
            .collect();
        // A session hands its key to every program it starts; git is told none of it.
        let mut env = self.env.clone();
        env.0.retain(|name, _| name == "PATH" || name == "LANG");
        let mut env = env.own_git();
        env.0.insert("GIT_OPTIONAL_LOCKS".into(), "0".into());
        let done = self
            .runner
            .run(&Command::new(argv, DEADLINE).cwd(&self.folder).env(env))?;
        let done = match done.code {
            Some(code) if fine.contains(&code) => done,
            _ => done.checked()?,
        };
        Ok(String::from_utf8_lossy(&done.stdout).into_owned())
    }

    fn search(&self, search: &Search) -> Result<String, LookError> {
        if search.text.trim().is_empty() || search.text.contains(char::is_control) {
            return Err(LookError::refused("give one line of text to search"));
        }
        let path = World::inside(search.path.as_deref())?.unwrap_or_default();
        let listed: Vec<&Files> = match &search.repository {
            Some(repository) => self.shelf.of(repository).collect(),
            None => self.shelf.files.iter().collect(),
        };
        let mut hits = Vec::new();
        for files in listed {
            let open = files.open_at(&path);
            // Without a path git would search the whole commit.
            if open.is_empty() {
                continue;
            }
            let commit = files.commit.as_str();
            let mut args = vec![
                "grep",
                "-n",
                "-I",
                "-i",
                "-F",
                "--no-color",
                A_FILE,
                "-e",
                &search.text,
                commit,
                "--",
            ];
            // An open path of `.` is the whole commit, which git takes without a path.
            args.extend(
                open.iter()
                    .map(String::as_str)
                    .filter(|open| !open.is_empty()),
            );
            let found = self.git(files, &args, &[0, 1])?;
            let repo = &files.repository;
            hits.extend(found.lines().filter_map(|line| {
                let mut parts =
                    line.strip_prefix(commit)?.strip_prefix(':')?.splitn(3, ':');
                let (path, line, text) = (parts.next()?, parts.next()?, parts.next()?);
                let line: usize = line.parse().ok()?;
                Some(format!("{repo} {path}:{line}: {}", text.trim()))
            }));
        }
        Ok(Self::numbered(HITS, "", (1..).zip(hits), FOUND))
    }

    fn read(&self, read: &Read) -> Result<String, LookError> {
        let path = World::inside(Some(&read.path))?.unwrap_or_default();
        let mut open = Vec::new();
        for files in self.shelf.of(&read.repository) {
            if !files.open.holds(Path::new(&path)) {
                let below = files.open_at(&path);
                // The repository's root is no path of its own, and all of it is open.
                if below.iter().any(String::is_empty) {
                    return self.folder_of(files, "");
                }
                open.extend(below);
                continue;
            }
            let commit = files.commit.as_str();
            let entry = self.git(files, &["ls-tree", commit, "--", &path], &[0])?;
            let repo = &files.repository;
            let object = format!("{commit}:{path}");
            // A link, whose mode is 120000, would name a place outside the list.
            return match entry.split(' ').next() {
                Some("040000") => self.folder_of(files, &path),
                Some("100644" | "100755") => {
                    let text = self.git(files, &["cat-file", "blob", &object], &[0])?;
                    let start = read.start.unwrap_or(1).max(1);
                    let lines = (1..).zip(text.lines()).skip(start - 1).take(LINES);
                    let mut shown =
                        Self::numbered(FILE, &format!("{repo} {path}"), lines, ANSWER);
                    _ = write!(shown, "({} lines in all)", text.lines().count());
                    Ok(shown)
                }
                _ => Ok(NONE.to_owned()),
            };
        }
        match open.is_empty() {
            true => Ok(NONE.to_owned()),
            false => Ok(format!(
                "{FOLDER}\n{}",
                Lines(open.iter()).cut("entries", ANSWER)
            )),
        }
    }

    /// The entries of the folder `path` of `files`.
    fn folder_of(&self, files: &Files, path: &str) -> Result<String, LookError> {
        let object = format!("{}:{path}", files.commit.as_str());
        let entries =
            self.git(files, &["ls-tree", "-z", "--name-only", &object], &[0])?;
        let entries = Lines(entries.split_terminator('\0')).cut("entries", ANSWER);
        let head = format!("{FOLDER} {} {path}", files.repository);
        Ok(format!("{}\n{entries}", head.trim_end()))
    }

    fn pulls(&self, pulls: &Pulls) -> String {
        let words: Vec<String> = pulls
            .words
            .split_whitespace()
            .map(str::to_lowercase)
            .collect();
        let held = |request: &&Request| {
            let text = format!("{} {}", request.link.repo, request.title).to_lowercase();
            words.iter().all(|word| text.contains(word))
        };
        let lines = self.shelf.requests.iter().filter(held).map(|request| {
            let title = request.title.one_line();
            format!(
                "{} ({} since {}) {title}",
                request.link, request.state, request.since
            )
        });
        Self::numbered(REQUESTS, "", (1..).zip(lines), ANSWER)
    }

    fn page(&self, named: &Named) -> String {
        let pages = &self.shelf.pages;
        match pages
            .iter()
            .find(|page| page.name.eq_ignore_ascii_case(named.name.trim()))
        {
            Some(page) => {
                Self::numbered(PAGE, &page.name, (1..).zip(page.text.lines()), ANSWER)
            }
            None => NONE.to_owned(),
        }
    }
}
