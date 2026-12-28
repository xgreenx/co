//! The look-ups that prove or refute a note. They only read: each argument is checked here, and git, gh and a
//! command's help get a list of words, never a shell.

use std::{
    collections::BTreeMap,
    ffi::OsString,
    fmt::Write as _,
    iter,
    path::PathBuf,
    time::Duration,
};

use co_core::{
    Approvals,
    Beginning as _,
    ClosedTasks,
    Command,
    CommandRunner,
    DecisionId,
    DefaultBranch,
    Env,
    GitDir,
    NamedBy,
    OneLine as _,
    PullRequestRef,
    RunError,
    company::{
        self,
        OWNER,
        REPOSITORY,
    },
};
use co_github::{
    GitHub,
    GitHubError,
    Head,
    LoginFile as _,
    SearchHit,
    SearchKind,
};
use co_ledger::{
    LogError,
    decisions::{
        Decision,
        Ledger,
    },
};
use co_store::store::ReadStore;
use serde::Deserialize;
use thiserror::Error;

use crate::server::Looks;

/// Each look-up's name, description and arguments, as a tool list holds them, the owner's name written `{owner}`.
const LOOKS: &str = include_str!("looks.json");
/// How long one git command or one command's help may take.
const DEADLINE: Duration = Duration::from_secs(60);
/// The most characters one answer holds, a search's, which only points at the lines to read, and one line of either.
pub(crate) const ANSWER: usize = 5_000;
pub(crate) const FOUND: usize = 2_000;
const LINE: usize = 300;
/// The most decisions, commits and lines of a file one answer holds.
const DECISIONS: usize = 25;
const COMMITS: &str = "-30";
pub(crate) const LINES: usize = 400;
/// The programs whose help is read. A program that starts what stands behind its own words, such as
/// `docker run alpine reboot --help`, is asked by its `help` command, or for one command alone.
const PROGRAMS: [Program; 9] = [
    Program::new("co", Asks::Help, 4),
    Program::new("gh", Asks::Help, 3),
    // `git help <command>` opens a manual page; `-h` prints the options, and exits 129.
    Program::new("git", Asks::Short, 1),
    // `cargo help <command>` opens a manual page too.
    Program::new("cargo", Asks::Short, 1),
    Program::new("kubectl", Asks::Help, 3),
    Program::new("docker", Asks::Help, 2),
    Program::new("forge", Asks::Help, 2),
    Program::new("cast", Asks::Help, 2),
    Program::new("anvil", Asks::Help, 1),
];

/// A program whose help is read.
struct Program {
    name: &'static str,
    asks: Asks,
    /// The most words its command has.
    words: usize,
}

impl Program {
    const fn new(name: &'static str, asks: Asks, words: usize) -> Program {
        Program { name, asks, words }
    }
}

/// How a program is asked about a command.
enum Asks {
    /// `help` before the command.
    Help,
    /// `-h` behind it.
    Short,
}

/// One look-up, as a tool call names it.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(tag = "name", content = "arguments", rename_all = "lowercase")]
pub enum Call {
    /// Lines that hold a text.
    Search(Search),
    /// A file's lines, or a folder's entries.
    Read(Read),
    /// The commits that touched a path or a text.
    History(History),
    /// The owner's decisions, by id or by words.
    Decisions(Decisions),
    /// A command's own help.
    Help(Help),
    /// One pull request: whether it is merged, and what it changes.
    Pull(Pull),
    /// The open pull requests that hold some words.
    Pulls(Pulls),
}

/// `search`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Search {
    text: String,
    #[serde(default)]
    repository: Option<String>,
    #[serde(default)]
    path: Option<String>,
    #[serde(default)]
    regex: bool,
    #[serde(default)]
    any_case: bool,
}

impl Search {
    /// A hit's line, `<path>:<number>:<text>`. Where what was searched stands past [`LINE`], the text starts shortly
    /// before it.
    fn around(&self, line: &str) -> String {
        let mut parts = line.splitn(3, ':');
        let (Some(path), Some(number), Some(text)) =
            (parts.next(), parts.next(), parts.next())
        else {
            return line.to_owned();
        };
        let at = match self.regex {
            true => None,
            false => text.to_lowercase().find(&self.text.to_lowercase()),
        };
        // A byte of the folded text can be off by a letter or two in the text itself: it only sets where the cut is.
        let before = at.map_or(0, |at| {
            text.bytes()
                .take(at)
                .filter(|byte| (*byte & 0xC0) != 0x80)
                .count()
        });
        match before + self.text.chars().count() > LINE {
            true => {
                let shown: String =
                    text.chars().skip(before.saturating_sub(LINE / 3)).collect();
                format!("{path}:{number}:… {shown}")
            }
            false => line.to_owned(),
        }
    }
}

/// `read`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Read {
    repository: String,
    #[serde(default)]
    path: String,
    #[serde(default)]
    start: Option<usize>,
}

/// `history`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct History {
    repository: String,
    #[serde(default)]
    path: Option<String>,
    #[serde(default)]
    changed: Option<String>,
    #[serde(default)]
    message: Option<String>,
}

/// `decisions`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Decisions {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    words: Option<String>,
}

/// `help`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Help {
    command: String,
}

/// `pull`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pull {
    link: PullRequestRef,
    #[serde(default)]
    path: Option<String>,
}

/// `pulls`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pulls {
    repository: String,
    #[serde(default)]
    words: String,
}

/// Why a look-up has no answer. Neither proves anything about the note.
#[derive(Debug, Error)]
pub enum LookError {
    /// An argument no look-up takes, or a place out of reach.
    #[error("refused, which proves nothing: {0}")]
    Refused(String),
    /// git or a command did not answer.
    #[error("failed, which proves nothing: {0}")]
    Run(#[from] RunError),
    /// GitHub did not answer.
    #[error("failed, which proves nothing: {0}")]
    GitHub(#[from] GitHubError),
    /// The decisions could not be read.
    #[error("failed, which proves nothing: {0}")]
    Decisions(#[from] LogError),
}

impl LookError {
    pub(crate) fn refused(why: impl Into<String>) -> LookError {
        LookError::Refused(why.into())
    }

    /// A look-up's answer `text`, refused where it holds a credential.
    pub(crate) fn unless_secret(
        text: String,
        approvals: &Approvals,
    ) -> Result<String, LookError> {
        match approvals.note_secret(&text) {
            Some(_) => Err(LookError::refused(
                "the answer holds a credential: ask for another part",
            )),
            None => Ok(text),
        }
    }
}

/// What the look-ups read: the clones at their main, the store's decisions, GitHub, and the commands' help.
pub struct World<'w> {
    /// Each repository's clone, by `<owner>/<name>`.
    pub clones: BTreeMap<String, PathBuf>,
    /// The store that holds the decisions.
    pub store: &'w ReadStore,
    /// GitHub.
    pub github: &'w dyn GitHub,
    /// The patterns of a credential: an answer that holds one is refused.
    pub approvals: &'w Approvals,
    /// The tasks whose decisions stay with their members.
    pub closed: ClosedTasks,
    /// The repositories of this computer, whose default branches the settings name.
    pub places: &'w [company::Place],
    /// What runs git and the commands.
    pub runner: &'w dyn CommandRunner,
    /// The co whose help is read.
    pub co: PathBuf,
    /// The caller's environment, in which git and the commands run past the company's shims.
    pub env: Env,
}

impl Looks for World<'_> {
    fn list(&self) -> String {
        LOOKS.replace("{owner}", &OWNER)
    }

    fn called(&self, params: &str) -> Result<String, LookError> {
        let call = serde_json::from_str(params)
            .map_err(|e| LookError::refused(e.to_string()))?;
        self.answer(&call)
    }
}

/// A repository's clone.
struct Place<'p> {
    name: &'p str,
    clone: &'p PathBuf,
}

/// The lines of an answer, cut where it is full.
pub(crate) struct Lines<I>(pub(crate) I);

impl<I: Iterator<Item = S>, S: AsRef<str>> Lines<I> {
    /// The first lines that fit in `most` characters, each cut at [`LINE`]; the last
    /// says how many `what` are left, and none says so.
    pub(crate) fn cut(self, what: &str, most: usize) -> String {
        let mut text = String::new();
        let mut lines = self.0;
        while let Some(line) = lines.next() {
            let kept = line.as_ref().beginning(LINE);
            if text.len() + kept.len() > most {
                text.push_str(&format!(
                    "… {} more {what}: ask more narrowly",
                    lines.count() + 1
                ));
                return text;
            }
            text.push_str(&kept);
            text.push('\n');
        }
        match text.is_empty() {
            true => format!("none: no {what} found"),
            false => text,
        }
    }
}

impl World<'_> {
    /// The default branch of `place`: of a repository of this computer as the settings have it, of any other as the clone
    /// was told.
    fn main(&self, place: &Place<'_>) -> Result<DefaultBranch, LookError> {
        let held = self
            .places
            .iter()
            .find(|held| place.name == held.repo.as_str());
        let main = match held {
            Some(held) => Some(held.default_branch()),
            None => GitDir::of(place.clone).and_then(|clone| clone.origin_main()),
        };
        main.ok_or_else(|| {
            LookError::refused(format!(
                "the clone of {} does not know the default branch of its origin",
                place.name
            ))
        })
    }

    /// Brings the default branch of origin up to date in each clone, and names those it could not reach. A repository of
    /// this computer has no origin that is ahead of it.
    pub fn fetch(&self) -> Vec<String> {
        self.clones
            .iter()
            .filter(|(name, clone)| {
                let place = Place { name, clone };
                let fetched = self.main(&place).and_then(|main| {
                    if main.by == NamedBy::Settings {
                        return Ok(String::new());
                    }
                    let words = ["fetch", "--quiet", "--no-tags", "origin", &main.name];
                    self.git(&place, &words, &[0])
                });
                fetched.is_err()
            })
            .map(|(name, _)| name.clone())
            .collect()
    }

    /// What `call` finds.
    pub fn answer(&self, call: &Call) -> Result<String, LookError> {
        let text = match call {
            Call::Search(search) => self.search(search),
            Call::Read(read) => self.read(read),
            Call::History(history) => self.history(history),
            Call::Decisions(asked) => self.decisions(asked),
            Call::Help(help) => self.help(help),
            Call::Pull(pull) => self.pull(pull),
            Call::Pulls(pulls) => self.pulls(pulls),
        }?;
        LookError::unless_secret(text, self.approvals)
    }

    fn place(&self, repository: &str) -> Result<Place<'_>, LookError> {
        self.clones
            .iter()
            .find(|(name, _)| {
                let short = name.rsplit('/').next().unwrap_or(name);
                name.eq_ignore_ascii_case(repository)
                    || short.eq_ignore_ascii_case(repository)
            })
            .map(|(name, clone)| Place { name, clone })
            .ok_or_else(|| {
                let known = self
                    .clones
                    .keys()
                    .map(String::as_str)
                    .collect::<Vec<_>>()
                    .join(", ");
                LookError::refused(format!("{repository} is none of {known}"))
            })
    }

    /// A path inside a repository, as git takes it; none is the whole repository.
    pub(crate) fn inside(path: Option<&str>) -> Result<Option<String>, LookError> {
        let path = path
            .unwrap_or_default()
            .trim_start_matches("./")
            .trim_matches('/');
        if path.starts_with([':', '-'])
            || path.split('/').any(|part| part == "..")
            || path.contains(char::is_control)
        {
            return Err(LookError::refused(format!(
                "{path:?} is no path in a repository"
            )));
        }
        Ok((!path.is_empty()).then(|| path.to_owned()))
    }

    fn git(
        &self,
        place: &Place<'_>,
        args: &[&str],
        fine: &[i32],
    ) -> Result<String, LookError> {
        self.run(Command::git(args, DEADLINE).cwd(place.clone), fine)
    }

    fn run(&self, command: Command<'_>, fine: &[i32]) -> Result<String, LookError> {
        let mut env = self.env.clone().real().for_repo().past_closed_login();
        env.0
            .insert(OsString::from("GIT_OPTIONAL_LOCKS"), OsString::from("0"));
        let done = self.runner.run(&command.env(env))?;
        let done = match done.code {
            Some(code) if fine.contains(&code) => done,
            _ => done.checked()?,
        };
        let said = match done.stdout.is_empty() {
            true => done.stderr,
            false => done.stdout,
        };
        Ok(String::from_utf8_lossy(&said).into_owned())
    }

    fn search(&self, search: &Search) -> Result<String, LookError> {
        if search.text.trim().is_empty() {
            return Err(LookError::refused("give a text to search"));
        }
        let path = Self::inside(search.path.as_deref())?;
        let places = match &search.repository {
            Some(repository) => vec![self.place(repository)?],
            None => self
                .clones
                .iter()
                .map(|(name, clone)| Place { name, clone })
                .collect(),
        };
        let mut found = Vec::new();
        for place in places {
            let mut args = vec![
                "grep",
                "-n",
                "-I",
                "--no-color",
                if search.regex { "-E" } else { "-F" },
            ];
            if search.any_case {
                args.push("-i");
            }
            let main = self.main(&place)?.in_clone();
            args.extend(["-e", &search.text, &main, "--"]);
            args.extend(path.as_deref());
            let hits = self.git(&place, &args, &[0, 1])?;
            found.extend(hits.lines().map(|line| {
                let line = line
                    .strip_prefix(main.as_str())
                    .map_or(line, |rest| rest.trim_start_matches(':'));
                format!("{}:{}", place.name, search.around(line))
            }));
        }
        Ok(Lines(found.iter()).cut("lines", FOUND))
    }

    fn read(&self, read: &Read) -> Result<String, LookError> {
        let place = self.place(&read.repository)?;
        let path = Self::inside(Some(&read.path))?.unwrap_or_default();
        let object = format!("{}:{path}", self.main(&place)?.in_clone());
        let known = self.git(&place, &["cat-file", "-t", &object], &[0, 128])?;
        match known.trim() {
            "tree" => {
                let entries =
                    self.git(&place, &["ls-tree", "--name-only", &object], &[0])?;
                Ok(Lines(entries.lines()).cut("entries", ANSWER))
            }
            "blob" => {
                let text = self.git(&place, &["show", "--no-textconv", &object], &[0])?;
                let (start, total) =
                    (read.start.unwrap_or(1).max(1), text.lines().count());
                let numbered = text
                    .lines()
                    .enumerate()
                    .skip(start - 1)
                    .take(LINES)
                    .map(|(at, line)| format!("{}: {line}", at + 1));
                let shown = Lines(numbered).cut("lines", ANSWER);
                Ok(format!(
                    "{}:{path}, from line {start}, {total} lines in all\n{shown}",
                    place.name
                ))
            }
            _ => Ok(format!(
                "none: {} has no {path} on its default branch",
                place.name
            )),
        }
    }

    fn history(&self, history: &History) -> Result<String, LookError> {
        let place = self.place(&history.repository)?;
        let path = Self::inside(history.path.as_deref())?;
        let changed = history.changed.as_ref().map(|text| format!("-S{text}"));
        let message = history
            .message
            .as_ref()
            .map(|text| format!("--grep={text}"));
        let mut args = vec![
            "log",
            COMMITS,
            "--no-color",
            "--format=%h %cs %s",
            "-i",
            "-F",
        ];
        args.extend(changed.as_deref());
        args.extend(message.as_deref());
        let main = self.main(&place)?.in_clone();
        args.extend([&main, "--"]);
        args.extend(path.as_deref());
        Ok(Lines(self.git(&place, &args, &[0])?.lines()).cut("commits", ANSWER))
    }

    fn decisions(&self, asked: &Decisions) -> Result<String, LookError> {
        let ledger = Ledger::of(self.store)?;
        let newest = ledger.newest();
        let mut lines = Vec::new();
        if let Some(id) = &asked.id {
            let wanted: DecisionId = id.parse().map_err(|_| {
                LookError::refused(format!(
                    "{id} is no P-… id; a D-… stands in docs/decisions.md of {REPOSITORY}"
                ))
            })?;
            for decision in &newest {
                let older = ledger.replaced(decision.id);
                if decision.id == wanted {
                    lines.push(self.said(decision, "holds"));
                } else if older.iter().any(|one| one.id == wanted) {
                    lines.push(
                        self.said(decision, &format!("holds, in place of {wanted}")),
                    );
                } else if decision.settles.contains(id.as_str()) {
                    lines.push(self.said(decision, &format!("names {wanted}")));
                }
            }
        }
        if let Some(words) = &asked.words {
            let words: Vec<String> =
                words.split_whitespace().map(str::to_lowercase).collect();
            if words.is_empty() {
                return Err(LookError::refused("give an id or words"));
            }
            lines.extend(
                newest
                    .iter()
                    .filter(|decision| decision.kept_by(&self.closed).is_none())
                    .filter(|decision| {
                        let text = format!("{} {}", decision.words, decision.settles)
                            .to_lowercase();
                        words.iter().all(|word| text.contains(word.as_str()))
                    })
                    .take(DECISIONS)
                    .map(|decision| self.said(decision, "holds")),
            );
        }
        match asked.id.is_none() && asked.words.is_none() {
            true => Err(LookError::refused("give an id or words")),
            false => Ok(Lines(lines.iter()).cut("decisions", ANSWER)),
        }
    }

    /// A decision whole: the owner's words, and what they settle. One that stays with a task's members gives its id and
    /// `state` alone.
    fn said(&self, decision: &Decision, state: &str) -> String {
        if let Some(task) = decision.kept_by(&self.closed) {
            return format!(
                "{} ({state}; left out: it stays with the members of {task})",
                decision.id
            );
        }
        format!(
            "{} ({state}), said {}: \"{}\" Settles: {}",
            decision.id,
            decision.said,
            decision.words.one_line(),
            decision.settles.one_line()
        )
    }

    fn help(&self, help: &Help) -> Result<String, LookError> {
        let words: Vec<&str> = help.command.split_whitespace().collect();
        let plain = |word: &&str| {
            word.starts_with(|c: char| c.is_ascii_lowercase())
                && word.chars().all(|c| c.is_ascii_lowercase() || c == '-')
        };
        let Some((program, rest)) = words.split_first() else {
            return Err(LookError::refused("give a command, such as: co pr link"));
        };
        let Some(known) = PROGRAMS.iter().find(|known| known.name == *program) else {
            return Err(LookError::refused(format!("no help is read of {program}")));
        };
        if !rest.iter().all(plain) || rest.len() > known.words {
            return Err(LookError::refused(format!(
                "give a command's words alone, such as: co pr link; of {program} at most {}",
                known.words
            )));
        }
        let (before, after): (&[&str], &[&str]) = match known.asks {
            Asks::Help => (&["help"], &[]),
            Asks::Short => (&[], &["-h"]),
        };
        let program = match known.name {
            "co" => self.co.display().to_string(),
            name => name.to_owned(),
        };
        let words = before
            .iter()
            .chain(rest)
            .chain(after)
            .map(|word| (*word).to_owned());
        let argv: Vec<String> = iter::once(program).chain(words).collect();
        let text = self.run(Command::new(argv, DEADLINE), &[0, 129])?;
        Ok(Lines(text.lines()).cut("lines", ANSWER))
    }

    fn pull(&self, pull: &Pull) -> Result<String, LookError> {
        self.place(&pull.link.repo.to_string())?;
        let link = pull.link.to_string();
        let heads = self
            .github
            .heads(std::slice::from_ref(&pull.link))?
            .whole()?;
        let Some(head) = heads.values().next() else {
            return Ok(format!("none: GitHub has no {link}"));
        };
        if !head.opened_inside() {
            return Err(LookError::refused(
                "somebody from outside the repository opened it",
            ));
        }
        let state = head.state;
        let path = Self::inside(pull.path.as_deref())?;
        let files = self.github.pr_files(&pull.link)?;
        let mut text = format!("{link} is {state}\n");
        for file in &files {
            let name = &file.filename;
            match &path {
                Some(path) if name == path => {
                    let patch = file
                        .patch
                        .as_deref()
                        .unwrap_or("(GitHub gives no diff of it)");
                    writeln!(text, "{name}\n{patch}").ok();
                }
                Some(_) => {}
                None => {
                    writeln!(text, "changes {name}").ok();
                }
            }
        }
        Ok(Lines(text.lines()).cut("lines", ANSWER))
    }

    fn pulls(&self, pulls: &Pulls) -> Result<String, LookError> {
        let place = self.place(&pulls.repository)?;
        if pulls
            .words
            .split_whitespace()
            .any(|word| word.starts_with('-') || word.contains(':'))
        {
            return Err(LookError::refused("give plain words"));
        }
        let repository = format!("--repo={}", place.name);
        let flags: Vec<&str> = [repository.as_str()]
            .into_iter()
            .chain(pulls.words.split_whitespace())
            .collect();
        let hits = self.github.search(SearchKind::Prs, &[], &flags)?;
        let link = |hit: &SearchHit| hit.url.parse::<PullRequestRef>().ok();
        let heads = self
            .github
            .heads(&hits.iter().filter_map(link).collect::<Vec<_>>())?
            .whole()?;
        let (inside, outside): (Vec<_>, Vec<_>) = hits.iter().partition(|hit| {
            let head = link(hit).and_then(|link| heads.get(&link));
            head.is_some_and(Head::opened_inside)
        });
        let left_out = (!outside.is_empty())
            .then(|| format!("left out: {}, opened from outside", outside.len()));
        let listed = inside.into_iter().map(|hit| {
            let draft = if hit.is_draft { "draft, " } else { "" };
            format!(
                "{} ({draft}open since {}): {}",
                hit.url, hit.created_at, hit.title
            )
        });
        let lines = left_out.into_iter().chain(listed);
        Ok(Lines(lines).cut("open pull requests", ANSWER))
    }
}
