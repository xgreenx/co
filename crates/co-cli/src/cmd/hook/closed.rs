//! The paths `.claude/settings.json` closes to every session, and the first of them a Bash line names.
//!
//! It judges a line as it is written. A path that no program may reach is closed in the system.

use std::{
    cell::{
        Cell,
        OnceCell,
        RefCell,
    },
    collections::{
        BTreeMap,
        BTreeSet,
        HashMap,
        HashSet,
        VecDeque,
    },
    fmt,
    fs,
    io,
    iter,
    mem,
    path::{
        Path,
        PathBuf,
    },
    rc::Rc,
    sync::LazyLock,
};

use co_command::lock::rules::ToolRules;
use co_core::{
    Globs,
    IfThere as _,
    Refusal,
    pattern,
};
use co_usage::shell::{
    Heredoc,
    Ran,
    Script,
    Then,
};
use jiff::Timestamp;
use regex::{
    NoExpand,
    Regex,
};
use thiserror::Error;

mod find;
mod folders;
mod kinds;
mod places;
mod reach;

use find::{
    Find,
    NAMES,
    PATHS,
    Pattern,
    RUNNERS,
};
pub use folders::Walk;
use kinds::kept_to;
pub use places::Places;
pub(crate) use places::Walked;
use reach::Reach;

use crate::cmd::hook::{
    heard::{
        Asked,
        SAYS,
        SHELLS,
        is_interpreter,
    },
    write::at,
};

/// The settings in a company's main checkout.
pub const SETTINGS: &str = ".claude/settings.json";
/// What a path can follow inside a word, as in `--file=PATH`, `@PATH` and `<PATH`.
const LEADS: [char; 7] = ['=', '@', ':', ',', '<', '>', '('];
/// The programs that change or remove each file they name.
const CHANGERS: [&str; 6] = ["mv", "rm", "rmdir", "touch", "truncate", "unlink"];
/// The programs that take the text of a message as an option.
const SPEAKERS: [&str; 3] = ["co", "gh", "git"];
/// The programs whose first bare argument is a pattern, each with its short options that take a value.
const SEARCHERS: [(&str, &str); 4] = [
    ("egrep", "ABCDdefm"),
    ("grep", "ABCDdefm"),
    ("rg", "ABCMTdefgjmrt"),
    ("ugrep", "ABCDdefgmt"),
];
/// Output sent into commands, as in `ls > >(cat)`: they read it as from a pipe.
static INTO_COMMANDS: LazyLock<Regex> = pattern!(r"(^|[^\d&>])1?>>?\s+>\(");
/// The short options of `git grep` that take the next word as their value; `-O` takes one in its own word alone.
const GIT_GREP_VALUED: &str = "ABCefm";
/// The long options of these searchers that take a value.
const VALUED: [&str; 12] = [
    "--after-context",
    "--before-context",
    "--context",
    "--exclude",
    "--exclude-dir",
    "--file",
    "--glob",
    "--include",
    "--max-count",
    "--regexp",
    "--replace",
    "--type",
];
/// What makes a word of the shell stand for the names of files.
const WILDCARDS: [char; 3] = ['*', '?', '['];
/// The programs that show the names of files and not what is in them.
const LISTERS: [&str; 9] = [
    "[", "basename", "dirname", "du", "echo", "ls", "printf", "readlink", "test",
];
/// The programs that delete what they name.
const REMOVERS: [&str; 3] = ["rm", "rmdir", "unlink"];
/// What a line that deletes holds.
static REMOVES: LazyLock<Regex> = pattern!(r"\b(?:rm|rmdir|unlink)\b|-delete\b");
/// The programs that take the names of files from what is written to them.
const TAKERS: [&str; 3] = ["parallel", "read", "xargs"];
/// The programs that start the command among their arguments, each with its short options that take a value.
const STARTERS: [(&str, &str); 18] = [
    ("arch", ""),
    ("caffeinate", "tw"),
    ("command", ""),
    ("env", "CPSu"),
    ("flock", "Ew"),
    ("gtimeout", "ks"),
    ("nice", "n"),
    ("noglob", ""),
    ("nohup", ""),
    ("parallel", "Sajn"),
    ("script", "Tt"),
    ("setsid", ""),
    ("stdbuf", "eio"),
    ("sudo", "CDRTUghprtu"),
    ("time", "fo"),
    ("timeout", "ks"),
    ("watch", "n"),
    ("xargs", "EIJLPRSadns"),
];
/// Their long options that take a value; a number after any other is no program either.
const HANDED: [&str; 10] = [
    "--arg-file",
    "--chdir",
    "--conflict-exit-code",
    "--delimiter",
    "--group",
    "--signal",
    "--timeout",
    "--unset",
    "--user",
    "--wait",
];
/// Those that name a file of their own before the command.
const FILE_FIRST: [&str; 2] = ["flock", "script"];
/// Those that set variables for the command.
const SETTERS: [&str; 2] = ["env", "sudo"];
/// Those whose print a command around them can take for the names of files.
const NAMERS: [&str; 5] = ["echo", "find", "ls", "printf", "readlink"];
/// The options that keep a search to files of some names.
const KEEPERS: [&str; 3] = ["--glob", "--include", "-g"];
/// Stands for a `/` in a path that a `*` goes across.
const ACROSS: &str = "\u{1}";
/// The options that name the folder a program works in.
const FOLDERS: [&str; 3] = ["--cd", "--directory", "-C"];
/// What `git log` and its like search the changes for.
const SEARCHES: [&str; 3] = ["-G", "-S", "--grep"];
/// The programs that print what they are given.
const PRINTERS: [&str; 2] = ["echo", "printf"];
/// How deep the commands inside a line are read, each inside another. Below that every word counts, whatever it stands
/// in: each level can take twice the time of the one above it.
const DEEPEST: usize = 6;
/// The most words that one word's lists are read as.
const MOST: usize = 256;
/// And the most text they are together, in bytes. A list in a longer word is data, such as JSON.
const LISTED: usize = 32 << 10;
/// The longest path that is judged, in bytes: a Mac opens no longer one. Of a longer word this much counts.
const LONGEST: usize = 1024;
/// A path in quotes, in code.
static QUOTED: LazyLock<Regex> = pattern!(r#"["']([^"'\s]*/[^"'\s]*)["']"#);
/// How a program asks for the home folder.
static HOMES: LazyLock<Regex> =
    pattern!(r#"\bhome\(\)|homedir\(\)|expanduser|\bDir\.home\b|\.HOME\b|\bHOME["']\]"#);
/// The folder a command runs in, as a line writes it.
static CURRENT: LazyLock<Regex> = pattern!(r"\$PWD\b|\$\{PWD\}");
/// The same, asked of a program.
static ASKED: LazyLock<Regex> =
    pattern!(r"\$\(\s*pwd(?:\s+-[LP])?\s*\)|`\s*pwd(?:\s+-[LP])?\s*`");
/// A text in quotes, in code.
static TEXT: LazyLock<Regex> = pattern!(r#"["']([^"'\s]+)["']"#);
/// What stands between two parts of a path, in code.
static JOINT: LazyLock<Regex> = pattern!(r#"["']\s*[/,+]\s*["']"#);

/// One rule that closes paths.
#[derive(Clone)]
struct Rule {
    /// As the settings spell it.
    spelled: String,
    /// Whether the paths are closed to a read too, not to a change alone.
    reads: bool,
    /// In small letters: the disk of a Mac takes both for the same name.
    paths: Globs,
    /// The path in the settings' own letters, up to `/**`.
    path: PathBuf,
    /// The parts of `path`, in small letters.
    parts: Vec<Part>,
    /// What each of the paths starts with, up to the first wildcard: most words fail here, before the slow match.
    stem: String,
    /// Whether `stem` is the closed file or folder itself, with no wildcard in it.
    whole: bool,
    /// Whether it closes a folder with all that is in it.
    folder: bool,
    /// Whether `path` stands for others, which the disk was not asked for.
    assumed: bool,
}

/// One part of a rule's path.
#[derive(Clone)]
enum Part {
    /// A `**`: folders at any depth.
    Deep,
    /// A name with no wildcard.
    Name(String),
    /// A name with one.
    Wild(Globs),
}

impl Part {
    fn of(part: &str) -> Result<Part, <Globs as TryFrom<Vec<String>>>::Error> {
        let part = part.to_lowercase();
        Ok(match (is_deep(&part), part.contains(WILDCARDS)) {
            (true, _) => Part::Deep,
            (false, true) => Part::Wild(Globs::try_from(vec![part])?),
            (false, false) => Part::Name(part),
        })
    }

    /// Whether it stands for the one name `name`.
    fn holds(&self, name: &str) -> bool {
        match self {
            Part::Deep => false,
            Part::Name(own) => own == name,
            Part::Wild(own) => own.holds(name),
        }
    }
}

/// A search in a line: its program, and for `find` the options before its folders, and those.
static SEARCH: LazyLock<Regex> = pattern!(
    r"\b(?:(grep|egrep|fgrep|rg)\b|(find)\b(?:\s+-[HLPEXdfsx]+\b)*(?:\s+[^\s(!;|&)\\-][^\s;|&)]*)*)"
);
/// A `cd` that a line starts with, into a folder it spells whole.
static STARTED: LazyLock<Regex> =
    pattern!(r"^\s*cd\s+(?:/|~/)[A-Za-z0-9._/-]*[ \t]*(?:&&|;|\n)");
/// A line that sets the variable `HOME`, or names it otherwise than to read it.
static MOVES_HOME: LazyLock<Regex> = pattern!(r"(?:^|[^${\w])HOME\b");
/// What may change the folder of the shell, or what a word of it does.
const MOVERS: [&str; 19] = [
    "-",
    ".",
    "alias",
    "autoload",
    "builtin",
    "cd",
    "chdir",
    "emulate",
    "enable",
    "eval",
    "function",
    "nocorrect",
    "noglob",
    "popd",
    "pushd",
    "setopt",
    "shopt",
    "source",
    "trap",
];
/// What ends a word of a line.
const ENDS: &str = " \t\n;|&()<>";
/// The programs that match a wildcard by rules of their own, where the shell hands it on as it stands.
const MATCHERS: [&str; 12] = [
    "bsdtar", "co", "find", "gh", "git", "gtar", "rg", "rsync", "scp", "tar", "unzip",
    "zip",
];
/// The longest line a refusal writes anew.
const SHOWN: usize = 1_000;

/// The closed paths.
pub struct Closed {
    rules: Vec<Rule>,
    /// The daemon's folder, which has the list of [`Places`], and the time that the list is young at.
    state: Option<(PathBuf, Timestamp)>,
}

/// Why a line is refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refused {
    /// It names a closed path.
    Names(Box<Named>),
    /// It sets a name to more values than the line is read with.
    Crowded,
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Refused::Names(named) => named.fmt(f),
            Refused::Crowded => f.write_str(
                "This command gives its variables too many values to tell which paths it names. Give each value a name \
                 of its own, or put the command into a script file.",
            ),
        }
    }
}

/// What a line names of them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Named {
    /// The path.
    pub path: String,
    /// The rule that closes it, as the settings spell it.
    pub rule: String,
    /// The same line with what is closed left out of its search, where that alone makes it run.
    pub mended: Option<String>,
    /// What leaves it out of each search, where the line has several.
    pub left_out: Option<String>,
}

impl fmt::Display for Named {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "This command names {}, which `{}` in {SETTINGS} closes to every session. ",
            self.path, self.rule
        )?;
        match (&self.mended, &self.left_out) {
            (Some(line), _) => write!(f, "This line leaves it out and runs:\n{line}\n")?,
            (None, Some(options)) => write!(
                f,
                "Run it without that path, and leave it out of each search of the line: {options}. "
            )?,
            (None, None) => f.write_str(
                "Run it without that path. In a search, name the folders beside it, or leave out all that is in it: \
                 `--exclude-dir=NAME` in `grep`, `-not -path '*/NAME/*'` in `find`. ",
            )?,
        }
        f.write_str("What you need from there, ask your lead.")
    }
}

impl Closed {
    /// Those the settings of the company's checkout `main` close; none without the file.
    pub fn of(main: &Path, home: &Path) -> Result<Closed, Refusal> {
        let file = main.join(SETTINGS);
        let unread = |why: String| Refusal::new(format!("{}: {why}", file.display()));
        let settings: ToolRules = match fs::read_to_string(&file)
            .if_there()
            .map_err(|e| unread(e.to_string()))?
        {
            None => ToolRules::default(),
            Some(text) => {
                serde_json::from_str(&text).map_err(|e| unread(e.to_string()))?
            }
        };
        let rules = settings.permissions.deny.into_iter();
        let rules = rules.filter_map(|spelled| Rule::of(spelled, main, home).transpose());
        Ok(Closed {
            rules: rules
                .collect::<Result<_, RuleError>>()
                .map_err(|e| unread(e.to_string()))?,
            state: None,
        })
    }

    /// The same with the list of places that the daemon keeps in its folder `state`, as it serves at `now`; none where that
    /// folder is not known.
    pub fn listed_in(self, state: Option<PathBuf>, now: Timestamp) -> Closed {
        Closed {
            state: state.map(|state| (state, now)),
            ..self
        }
    }

    /// The daemon's folder; none where it is not known.
    fn state(&self) -> Option<&Path> {
        self.state.as_ref().map(|(state, _)| state.as_path())
    }

    /// Why `line`, run in `folder`, is refused: the first closed path that it reads or changes.
    pub fn refused(&self, line: &str, folder: &Path, home: &Path) -> Option<Refused> {
        let disk = Disk::beside(self);
        let first = |line: &str| self.with_each_value(line, folder, home, &disk);
        let mut named = match first(line)? {
            Refused::Names(named) => named,
            Refused::Crowded => return Some(Refused::Crowded),
        };
        named.mended = self.mended(line, &named, first);
        named.left_out = self.left_out(line, &named);
        Some(Refused::Names(named))
    }

    /// The same without its way out: `line` is read as it stands, then with each value of a name it sets twice, then
    /// with the words of its loops, as it stands and once its variables are in place.
    fn with_each_value(
        &self,
        line: &str,
        folder: &Path,
        home: &Path,
        disk: &Disk,
    ) -> Option<Refused> {
        let names = |line: &str| self.first(line, folder, home, disk);
        names(line)
            .or_else(
                || match Ran::with_each_value(line, REMOVES.is_match(line)) {
                    Some(lines) => lines.iter().find_map(|line| names(line)),
                    None => Some(Refused::Crowded),
                },
            )
            .or_else(|| names(&Ran::with_loops(line)?))
            .or_else(|| {
                names(&Ran::with_loops(&Ran::with_variables(
                    line,
                    &home.to_string_lossy(),
                ))?)
            })
    }

    /// `line` with each closed path left out that its one search reaches, `named` and then each that `first` still
    /// finds; none where it stays refused.
    fn mended(
        &self,
        line: &str,
        named: &Named,
        first: impl Fn(&str) -> Option<Refused>,
    ) -> Option<String> {
        let mut left = vec![named.rule.clone()];
        let mut line = self.without(line, named)?;
        while let Some(refused) = first(&line) {
            let Refused::Names(named) = refused else {
                return None;
            };
            if left.contains(&named.rule) {
                return None;
            }
            line = self.without(&line, &named)?;
            left.push(named.rule);
        }
        Some(line)
    }

    /// `line` with the path `named` left out of its search, in the form that its program matches; none for a line with
    /// another number of searches than one.
    fn without(&self, line: &str, named: &Named) -> Option<String> {
        let rule = self.rules.iter().find(|rule| rule.spelled == named.rule)?;
        if line.len() > SHOWN {
            return None;
        }
        let mut searches = SEARCH.captures_iter(line);
        let search = searches.next().filter(|_| searches.next().is_none())?;
        let (program, all) = (search.get(1).or_else(|| search.get(2))?, search.get(0)?);
        let at = match program.as_str() {
            "find" if line.contains(" -o ") || line.contains(" -or ") => return None,
            "find" => all.end(),
            _ => program.end(),
        };
        Some(format!(
            "{} {}{}",
            &line[..at],
            rule.left_out(program.as_str())?,
            &line[at..]
        ))
    }

    /// What leaves `named` out of each search of `line`, by its program; none for a line with fewer than two.
    fn left_out(&self, line: &str, named: &Named) -> Option<String> {
        let rule = self.rules.iter().find(|rule| rule.spelled == named.rule)?;
        let programs: Vec<&str> = SEARCH
            .captures_iter(line)
            .filter_map(|search| search.get(1).or_else(|| search.get(2)))
            .map(|program| program.as_str())
            .collect();
        let options: BTreeMap<&str, String> = programs
            .iter()
            .filter_map(|program| Some((*program, rule.left_out(program)?)))
            .collect();
        let options = options
            .iter()
            .map(|(program, option)| format!("`{option}` in `{program}`"));
        let options = options.collect::<Vec<_>>().join(", ");
        (programs.len() > 1 && !options.is_empty()).then_some(options)
    }

    /// The first closed path of `line`, as [`Closed::named`] has it.
    fn first(
        &self,
        line: &str,
        folder: &Path,
        home: &Path,
        disk: &Disk,
    ) -> Option<Refused> {
        let mut look = Look {
            closed: self,
            disk,
            asks: None,
            moves: 0,
            settled: true,
            surely: true,
            again: AGAIN,
            matches: false,
            home,
            folder: folder.to_owned(),
            pushed: Vec::new(),
            depth: 0,
            piped: false,
            counted: false,
            hands_on: false,
            deletes: false,
            takers: Vec::new(),
            within: false,
            lists: false,
            tells_all: true,
        };
        match look.line(line) {
            Some(named) => Some(Refused::Names(Box::new(named))),
            None => (look.again == 0).then_some(Refused::Crowded),
        }
    }
}

/// A rule whose path does not read.
#[derive(Debug, Error)]
#[error("{spelled}: {why}")]
struct RuleError {
    /// The rule, as the settings spell it.
    spelled: String,
    /// What its path lacks.
    why: <Globs as TryFrom<Vec<String>>>::Error,
}

impl Rule {
    /// The rule `spelled`; none for one that closes no path.
    fn of(spelled: String, main: &Path, home: &Path) -> Result<Option<Rule>, RuleError> {
        let Some((tool, path)) = spelled
            .strip_suffix(')')
            .and_then(|rule| rule.split_once('('))
        else {
            return Ok(None);
        };
        let reads = match tool {
            "Read" => true,
            "Edit" | "Write" => false,
            _ => return Ok(None),
        };
        let path = match (path.strip_prefix("//"), path.strip_prefix("~/")) {
            (Some(path), _) => Path::new("/").join(path),
            (_, Some(path)) => home.join(path),
            _ => main.join(path.trim_start_matches('/')),
        };
        let spelled_path = path.to_string_lossy();
        let own = PathBuf::from(spelled_path.trim_end_matches("/**"));
        let path = spelled_path.to_lowercase();
        let stem = path.split(['*', '?', '[', '{']).next().unwrap_or_default();
        let stem = stem.trim_end_matches('/').to_owned();
        let whole = stem == path.trim_end_matches("/**");
        // A folder closed whole is closed under its own name too.
        let folder = path.strip_suffix("/**").map(str::to_owned);
        let is_folder = folder.is_some();
        let paths = folder.into_iter().chain([path]).collect::<Vec<_>>();
        let unread = |why| RuleError {
            spelled: spelled.clone(),
            why,
        };
        let paths = Globs::try_from(paths).map_err(unread)?;
        let own_path = own.to_string_lossy();
        let parts = own_path
            .split('/')
            .filter(|part| !part.is_empty())
            .map(Part::of);
        let parts = parts.collect::<Result<_, _>>().map_err(unread)?;
        Ok(Some(Rule {
            spelled,
            reads,
            paths,
            path: own,
            parts,
            stem,
            whole,
            folder: is_folder,
            assumed: false,
        }))
    }

    /// The name of the closed file or folder in the settings' own letters, where a shell reads it as it stands.
    fn name(&self) -> Option<&str> {
        let path = self.spelled.strip_suffix(')')?.trim_end_matches("/**");
        let name = path.rsplit(['/', '(']).next()?;
        let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-');
        (!name.starts_with('-') && !name.is_empty() && name.chars().all(plain))
            .then_some(name)
    }

    /// The option by which a search of `program` leaves out what it closes; none for one that no option can name.
    fn left_out(&self, program: &str) -> Option<String> {
        let name = self.name()?;
        Some(match (program, self.folder) {
            ("find", true) => format!("-not -path '*/{name}/*'"),
            ("find", false) => format!("-not -path '*/{name}'"),
            ("rg", _) => format!("-g '!{name}'"),
            (_, true) => format!("--exclude-dir={name}"),
            (_, false) => format!("--exclude={name}"),
        })
    }

    fn named(&self) -> Named {
        Named {
            path: self.stem.clone(),
            rule: self.spelled.clone(),
            mended: None,
            left_out: None,
        }
    }

    /// The ends of the closed path below `folder` that a search through it reaches, in the settings' own letters. A star
    /// of the rule's own stands in an end as the settings have it.
    fn ends(&self, folder: &str, disk: &Disk) -> Vec<String> {
        if self.whole {
            let small = folder.to_lowercase();
            let below = self.below(&small).filter(|below| !below.is_empty());
            return below
                .map(|below| self.spelled_out(below))
                .into_iter()
                .collect();
        }
        let Some(folders) = disk.filled(folder) else {
            let may_lie_below = self.meets(&format!("{}/**", folder.to_lowercase()));
            let name = self.path.file_name().filter(|_| may_lie_below);
            return name
                .map(|name| name.to_string_lossy().into_owned())
                .into_iter()
                .collect();
        };
        folders
            .iter()
            .filter(|folder| !disk.files.borrow().contains(*folder))
            .filter_map(|folder| self.starred_end(folder, disk))
            .collect()
    }

    /// How many parts of the rule `folder`, which has no wildcard, has met, in each way it can, and whether the disk
    /// says what stands below: behind a name that a star was filled in with, unless folders at any depth follow.
    fn met(&self, folder: &Path) -> BTreeSet<(usize, bool)> {
        let small = folder.to_string_lossy().to_lowercase();
        let mut met = BTreeSet::from([(0, false)]);
        for part in small.split('/').filter(|part| !part.is_empty()) {
            let mut next = BTreeSet::new();
            for (mut at, asks) in met {
                while matches!(self.parts.get(at), Some(Part::Deep)) {
                    next.insert((at, true));
                    at += 1;
                }
                let Some(own) = self.parts.get(at).filter(|own| own.holds(part)) else {
                    continue;
                };
                let mut rest = self.parts.iter().skip(at);
                let filled = matches!(own, Part::Wild(_))
                    && !rest.any(|own| matches!(own, Part::Deep));
                next.insert((at + 1, asks || filled));
            }
            met = next;
        }
        met
    }

    /// The end below `folder`, which has no wildcard, of a rule with a star in its middle. Behind a name that a star was
    /// filled in with it counts only where something stands there, or where the disk has too many names to say.
    fn starred_end(&self, folder: &Path, disk: &Disk) -> Option<String> {
        let own = self.path.to_string_lossy();
        let own = own
            .split('/')
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>();
        self.met(folder).into_iter().find_map(|(at, asks)| {
            let rest = own.get(at..).filter(|rest| !rest.is_empty())?.join("/");
            let stands = !asks
                || disk
                    .closed(&folder.join(&rest))
                    .is_none_or(|found| !found.is_empty());
            stands.then_some(rest)
        })
    }

    /// Whether `name` may stand right in a folder that this rule closes.
    fn holds(&self, name: &str, disk: &Disk) -> bool {
        self.assumed
            || disk
                .closed(&self.path.join(name))
                .is_none_or(|found| !found.is_empty())
    }

    /// This rule for `path` alone, with no star left.
    fn at(&self, path: PathBuf) -> Rule {
        Rule {
            stem: path.to_string_lossy().to_lowercase(),
            path,
            whole: true,
            ..self.clone()
        }
    }

    /// This rule for each path that it closes on the disk below `folder`. None where the disk has too many names to say.
    fn places(&self, folder: &str, disk: &Disk) -> Option<Vec<Rule>> {
        let mut places = Vec::new();
        for folder in disk.filled(folder)?.iter() {
            for rest in self.rests(folder) {
                let found = disk.closed(&folder.join(rest))?;
                places.extend(found.iter().map(|path| self.at(path.clone())));
            }
        }
        Some(places)
    }

    /// What of this rule's path is left below `folder`, in each way that `folder` meets its start.
    fn rests(&self, folder: &Path) -> Vec<String> {
        let own = self.path.to_string_lossy();
        let own = own
            .split('/')
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>();
        let met = self.met(folder).into_iter();
        let rests =
            met.filter_map(|(at, _)| own.get(at..).filter(|rest| !rest.is_empty()));
        rests.map(|rest| rest.join("/")).collect()
    }

    /// Each folder that `folder` stands for, with this rule for a path right in it, which stands for those that it may
    /// close anywhere below.
    fn anywhere(&self, folder: &str, disk: &Disk) -> Vec<(PathBuf, Rule)> {
        // A star stands for some name.
        let named = |part: &str| match part.replace(WILDCARDS, "") {
            name if name.is_empty() => "any".to_owned(),
            name => name,
        };
        let folders = disk.filled(folder).unwrap_or_else(|| {
            let fixed = folder.split(WILDCARDS).next().unwrap_or_default();
            Rc::from([PathBuf::from(
                &fixed[..=fixed.rfind('/').unwrap_or_default()],
            )])
        });
        let below = folders.iter().flat_map(|folder| {
            let rests = self.rests(folder).into_iter();
            let rests = rests.map(|rest| {
                rest.split('/')
                    .filter(|part| !is_deep(part))
                    .map(named)
                    .collect::<PathBuf>()
            });
            let rests = rests.filter(|rest| !rest.as_os_str().is_empty());
            rests.map(|rest| {
                let assumed = Rule {
                    assumed: true,
                    ..self.at(folder.join(rest))
                };
                (folder.clone(), assumed)
            })
        });
        below.collect()
    }

    /// Whether the shell fills `path`, in small letters, in with a path that a rule with a star in its middle closes.
    fn fills(&self, path: &str, spelled: &str, disk: &Disk) -> bool {
        let fixed = path.split(WILDCARDS).next().unwrap_or_default();
        let near = fixed.starts_with(&self.stem) || self.stem.starts_with(fixed);
        let closed =
            |path: &PathBuf| self.paths.holds(&path.to_string_lossy().to_lowercase());
        !self.whole
            && near
            && match path.split('/').any(is_deep) {
                true => self.meets(path),
                false => match disk.filled(spelled) {
                    Some(paths) => paths.iter().any(closed),
                    None => self.meets(path),
                },
            }
    }

    /// Whether one path can fit both `path`, whose `**` stands for folders at any depth, and this rule.
    fn meets(&self, path: &str) -> bool {
        let own = self.path.to_string_lossy().to_lowercase();
        let own = own
            .split('/')
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>();
        // Which ends of the rule the rest of the path meets, from its last part to its first.
        let mut met = (0..=own.len())
            .map(|at| own.iter().skip(at).all(|own| is_deep(own)))
            .collect::<Vec<_>>();
        for part in path.rsplit('/').filter(|part| !part.is_empty()) {
            let holds = |at: usize| met.get(at).copied().unwrap_or_default();
            // The rule is at its end: only a folder has more below.
            let mut now = vec![holds(own.len()) && (self.folder || is_deep(part))];
            for (at, own) in own.iter().enumerate().rev() {
                let next = now.last().copied().unwrap_or_default();
                now.push(match (is_deep(part), is_deep(own)) {
                    (true, own_deep) => {
                        holds(at) || next && (own_deep || !is_hidden(own))
                    }
                    (false, true) => next || holds(at),
                    (false, false) => holds(at + 1) && may_be_one(part, own),
                });
            }
            now.reverse();
            met = now;
        }
        met.first().copied().unwrap_or_default()
    }

    /// `below`, the end of the closed path, in the settings' own letters.
    fn spelled_out(&self, below: &str) -> String {
        let own = self.path.to_string_lossy();
        let starts = own.rmatch_indices('/').map(|(at, _)| at + 1);
        let start = starts.take(below.split('/').count()).last();
        own[start.unwrap_or_default()..].to_owned()
    }

    /// What is left of the closed path below `path`, whose wildcards stand for each name they can: nothing where `path`
    /// is the closed one or lies in it. None where it leads elsewhere.
    fn below(&self, path: &str) -> Option<&str> {
        let mut rest = self.stem.trim_start_matches('/');
        for part in path.split('/').filter(|part| !part.is_empty()) {
            if rest.is_empty() {
                // Nothing lies in a file.
                return self.folder.then_some(rest);
            }
            if part == "**" {
                return (!is_hidden(rest)).then_some("");
            }
            let (name, after) = rest.split_once('/').unwrap_or((rest, ""));
            if !stands_for(part, name) {
                return None;
            }
            rest = after;
        }
        Some(rest)
    }
}

/// A star for each folder and all below it: the end of a pattern in most lines. A shell fills it in with the entries at
/// the root, as it does `/*`.
const EVERY_FOLDER: &str = "/**";

/// Whether a part of `path` is hidden.
fn is_hidden(path: &str) -> bool {
    path.split('/').any(|part| part.starts_with('.'))
}

/// Whether `part` of a path is `name`, or has a wildcard that the shell can fill in to it: none stands for the dot of a
/// hidden name.
fn stands_for(part: &str, name: &str) -> bool {
    let fills = || !name.starts_with('.') || part.starts_with('.');
    part == name || part.contains(WILDCARDS) && fills() && fits(part, name)
}

/// Whether `name` is the one that `pattern` is, or that a program can take it for.
fn fits(pattern: &str, name: &str) -> bool {
    pattern == name
        || Globs::try_from(vec![pattern.to_owned()]).is_ok_and(|globs| globs.holds(name))
}

/// Whether `part` of a path stands for folders at any depth.
fn is_deep(part: &str) -> bool {
    part.len() > 1 && part.bytes().all(|byte| byte == b'*')
}

/// Whether one name may fit both `part` of a line and `own` of a rule.
fn may_be_one(part: &str, own: &str) -> bool {
    if !own.contains(WILDCARDS) {
        return stands_for(part, own);
    }
    if !part.contains(WILDCARDS) {
        return Globs::try_from(vec![own.to_owned()]).is_ok_and(|own| own.holds(part));
    }
    // Two patterns differ for sure where what stands before their first wildcards does, or behind their last ones.
    let ends = |pattern: &'_ str| {
        let start = pattern
            .split(WILDCARDS)
            .next()
            .unwrap_or_default()
            .to_owned();
        let end = pattern
            .rsplit(['*', '?', ']'])
            .next()
            .unwrap_or_default()
            .to_owned();
        (start, end)
    };
    let ((start, end), (own_start, own_end)) = (ends(part), ends(own));
    let hides = own.starts_with('.') && !part.starts_with('.');
    !hides
        && (start.starts_with(&own_start) || own_start.starts_with(&start))
        && (end.ends_with(&own_end) || own_end.ends_with(&end))
}

/// The most names that are read for one wildcard, so that a line is judged in time.
const MOST_NAMES: usize = 20_000;
/// How often the disk is asked for one line at most. What it was not asked for counts as there.
const MOST_ASKED: usize = 4_000;

/// The most names that are read for one line to find what lies at any depth.
const MOST_WALKED: usize = 40_000;
/// The part of the names still left for the line that is read for one folder where the daemon's list says what lies
/// there: the look then finds what was made since, near the folder.
const BESIDE: usize = 8;
/// The names that have to be left after such a look: a line with fewer has looked at too many folders to say.
const LEAST_LEFT: usize = 4_000;

/// Whose wildcards a path has.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Stars {
    /// A shell's: a star leaves out the names with a dot in front, and a `**` stands for one folder, as in a shell that
    /// gives it no meaning of its own.
    Shell,
    /// A rule's: a star stands for any name, and a `**` for folders at any depth.
    Rule,
}

/// Paths that were read once for a line.
type Paths = Rc<[PathBuf]>;

/// What stands on the disk, each path asked for once.
#[derive(Default)]
struct Disk {
    lacks: RefCell<HashMap<PathBuf, bool>>,
    filled: RefCell<HashMap<(String, Stars), Option<Paths>>>,
    /// What lies below a folder, the nearest first, by whether the list has it too, and whether it is all.
    below: RefCell<HashMap<(PathBuf, bool), (Paths, bool)>>,
    /// How many names were read for `below`, of all its folders.
    walked: Cell<usize>,
    /// The files that were seen: nothing lies below them.
    files: RefCell<HashSet<PathBuf>>,
    /// How often it was asked.
    asked: Cell<usize>,
    /// The folders closed with all that is in them, in small letters: no name in them is read.
    shut: Vec<String>,
    /// The daemon's folder, which has the list of [`Places`].
    state: Option<(PathBuf, Timestamp)>,
    /// The list, once it was asked for.
    places: OnceCell<Option<Places>>,
}

impl Disk {
    fn beside(closed: &Closed) -> Disk {
        let shut = closed
            .rules
            .iter()
            .filter(|rule| rule.reads && rule.whole && rule.folder);
        Disk {
            shut: shut.map(|rule| rule.stem.clone()).collect(),
            state: closed.state.clone(),
            ..Disk::default()
        }
    }

    /// Whether the names in `folder` may be read: no rule closes it with all that is in it.
    fn is_open(&self, folder: &Path) -> bool {
        let folder = folder.to_string_lossy().to_lowercase();
        !self
            .shut
            .iter()
            .any(|shut| Path::new(&folder).starts_with(shut))
    }

    /// The daemon's list; none where it has none that is young enough.
    fn places(&self) -> Option<&Places> {
        let read = || {
            let (state, now) = self.state.as_ref()?;
            Places::read(state, *now)
        };
        self.places.get_or_init(read).as_ref()
    }

    /// Whether it may be asked once more for this line.
    fn answers(&self) -> bool {
        self.asked.set(self.asked.get() + 1);
        self.asked.get() <= MOST_ASKED
    }

    /// Whether nothing stands at `path`; one that cannot be asked for counts as there.
    fn lacks(&self, path: PathBuf) -> bool {
        let mut asked = self.lacks.borrow_mut();
        *asked.entry(path).or_insert_with_key(|path| {
            self.answers()
                && match fs::symlink_metadata(path) {
                    Ok(stands) => {
                        if stands.is_file() {
                            self.files.borrow_mut().insert(path.clone());
                        }
                        false
                    }
                    Err(e) => matches!(
                        e.kind(),
                        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
                    ),
                }
        })
    }

    /// What stands in `folders`, but for hidden names. None where one does not read, or where that takes more than one
    /// line may ask for.
    fn names(&self, folders: &[PathBuf]) -> Option<Vec<PathBuf>> {
        let (mut read, mut names) = (0, Vec::new());
        for folder in folders {
            let entries = match fs::read_dir(folder) {
                Ok(entries) if self.answers() => entries,
                Err(e) if e.kind() == io::ErrorKind::NotADirectory => continue,
                _ => return None,
            };
            for entry in entries {
                read += 1;
                let entry = entry.ok().filter(|_| read <= MOST_NAMES)?;
                if !entry.file_name().as_encoded_bytes().starts_with(b".") {
                    names.push(entry.path());
                }
            }
        }
        Some(names)
    }

    /// The paths that a shell fills `path` in with, and `path` itself where it has no wildcard. None where that takes
    /// more than one line may ask for.
    fn filled(&self, path: &str) -> Option<Paths> {
        match path.contains(WILDCARDS) {
            true => self.fill(path, Stars::Shell),
            false => Some(Rc::from([PathBuf::from(path)])),
        }
    }

    /// The paths that stand where a rule closes `path`. None where that takes more than one line may ask for.
    fn closed(&self, path: &Path) -> Option<Paths> {
        self.fill(&path.to_string_lossy(), Stars::Rule)
    }

    fn fill(&self, path: &str, stars: Stars) -> Option<Paths> {
        let asked = (path.to_owned(), stars);
        if let Some(paths) = self.filled.borrow().get(&asked) {
            return paths.clone();
        }
        let paths = self.read(path, stars).map(Rc::from);
        self.filled.borrow_mut().insert(asked, paths.clone());
        paths
    }

    fn read(&self, path: &str, stars: Stars) -> Option<Vec<PathBuf>> {
        let mut paths = vec![PathBuf::from("/")];
        let mut parts = path.split('/').filter(|part| !part.is_empty()).peekable();
        while let Some(part) = parts.next() {
            if !part.contains(WILDCARDS) {
                paths.iter_mut().for_each(|path| path.push(part));
                continue;
            }
            if stars == Stars::Rule && is_deep(part) {
                let rest = parts.collect::<Vec<_>>().join("/");
                return self.deep(&paths, &rest);
            }
            let Ok(globs) = Globs::try_from(vec![part.to_owned()]) else {
                return Some(Vec::new());
            };
            let dots = stars == Stars::Rule || part.starts_with('.');
            let fits = |name: &str| (!name.starts_with('.') || dots) && globs.holds(name);
            let (mut read, mut found) = (0, Vec::new());
            for folder in paths.iter().filter(|folder| self.is_open(folder)) {
                if !self.answers() {
                    return None;
                }
                // A folder that does not read gives the shell no names either.
                for file in fs::read_dir(folder).into_iter().flatten().flatten() {
                    read += 1;
                    if read > MOST_NAMES {
                        return None;
                    }
                    if !file.file_name().to_str().is_some_and(fits) {
                        continue;
                    }
                    let is_file = file.file_type().is_ok_and(|kind| kind.is_file());
                    match parts.peek() {
                        Some(_) if is_file => continue,
                        None if is_file => {
                            _ = self.files.borrow_mut().insert(file.path())
                        }
                        _ => {}
                    }
                    found.push(file.path());
                }
            }
            paths = found;
        }
        // The names after the last wildcard may stand nowhere: a shell fills in what is there alone.
        if !path
            .rsplit('/')
            .find(|part| !part.is_empty())
            .is_some_and(|last| last.contains(WILDCARDS))
        {
            paths.retain(|path| !self.lacks(path.clone()));
        }
        Some(paths)
    }

    /// The paths at any depth below `folders` that end in `rest`. None where neither a look at the disk nor the
    /// daemon's list says all of them.
    fn deep(&self, folders: &[PathBuf], rest: &str) -> Option<Vec<PathBuf>> {
        let Ok(ends) = places::ending(&rest.to_lowercase()) else {
            return Some(Vec::new());
        };
        let mut found = Vec::new();
        for folder in folders {
            let listed = self.places().and_then(|places| places.below(folder, rest));
            let (below, all) = self.below(folder, listed.is_some());
            let fits = |path: &&PathBuf| {
                let path = path.strip_prefix(folder).unwrap_or(path);
                ends.holds(&path.to_string_lossy().to_lowercase())
            };
            found.extend(below.iter().filter(fits).cloned());
            if !all {
                let mut listed = listed.filter(|_| self.left() >= LEAST_LEFT)?;
                listed.retain(|place| !self.lacks(place.clone()));
                found.extend(listed);
            }
        }
        Some(found)
    }

    /// How many names may still be read for this line.
    fn left(&self) -> usize {
        MOST_WALKED.saturating_sub(self.walked.get())
    }

    /// What lies below `folder`, the nearest first, and whether it is all that is there: no more than [`MOST_WALKED`]
    /// names are read for one line, and one part in [`BESIDE`] of what is left of them for a `listed` folder. What a link
    /// leads to is no part of it.
    fn below(&self, folder: &Path, listed: bool) -> (Paths, bool) {
        let asked = (folder.to_owned(), listed);
        if let Some((below, all)) = self.below.borrow().get(&asked) {
            return (Rc::clone(below), *all);
        }
        let left = self.left();
        let (below, all) = self.walk(folder, if listed { left / BESIDE } else { left });
        let below = Paths::from(below);
        self.below
            .borrow_mut()
            .insert(asked, (Rc::clone(&below), all));
        (below, all)
    }

    fn walk(&self, folder: &Path, most: usize) -> (Vec<PathBuf>, bool) {
        let (mut below, mut left) = (Vec::new(), VecDeque::from([folder.to_owned()]));
        let before = self.walked.get();
        while let Some(folder) = left.pop_front() {
            // What doesn't read shows a search nothing either.
            for file in fs::read_dir(folder).into_iter().flatten().flatten() {
                self.walked.set(self.walked.get() + 1);
                if self.walked.get() - before > most {
                    return (below, false);
                }
                if file.file_type().is_ok_and(|kind| kind.is_dir())
                    && self.is_open(&file.path())
                {
                    left.push_back(file.path());
                }
                below.push(file.path());
            }
        }
        (below, true)
    }
}

/// A line whose words stand as the shell reads them.
struct Asks {
    /// As it is written.
    line: String,
    /// With its variables in place, but for those that hold what a command prints.
    filled: String,
    /// Whether it begins with a `cd` that nothing runs in front of, a heredoc's text included.
    starts: bool,
}

impl Asks {
    /// Whether each `end` of a word, from its wildcard on, is written out in the line and not made from a variable, a
    /// quoted text or a list, and what stands before it is known.
    fn spells(&self, end: &str) -> bool {
        let words = || {
            self.line.match_indices(end).map(|(at, _)| {
                let from = self.line[..at]
                    .rfind(|c| ENDS.contains(c))
                    .map_or(0, |before| before + 1);
                let to = self.line[at..]
                    .find(|c| ENDS.contains(c))
                    .map_or(self.line.len(), |after| at + after);
                &self.line[from..to]
            })
        };
        let known = |word: &str| {
            let word = word.replace("${HOME}", "").replace("$HOME", "");
            !word.contains(['$', '`', '"', '\'', '\\', '{'])
        };
        words().next().is_some()
            && words().all(known)
            && words().count() == self.filled.matches(end).count()
    }
}

/// How often the commands inside a line are judged in one folder more, for a line that goes to several. One that needs
/// more is refused as too crowded.
const AGAIN: usize = 1_000;
/// Where a function begins, whose commands run where it is called.
static DEFINES: LazyLock<Regex> =
    pattern!(r"(?:\bfunction\s+([\w.-]+)(?:\s*\(\s*\))?|([\w.-]+)\s*\(\s*\))\s*([{(])");

/// The folders that a line may stand in as a command inside it runs, each once: the one it ends in, the one it starts in
/// unless it has surely left that, and the others.
#[derive(Default)]
struct Stood {
    folders: Vec<PathBuf>,
    /// How many of them stand for a command that the look has read in its place too.
    ends: usize,
}

impl Stood {
    fn add(&mut self, folder: &Path) {
        if !self.folders.iter().any(|stood| stood == folder) {
            self.folders.push(folder.to_owned());
        }
    }
}

/// A look through one line.
struct Look<'c> {
    closed: &'c Closed,
    disk: &'c Disk,
    /// The line, where the disk may tell what its wildcards stand for.
    asks: Option<Asks>,
    /// How many commands so far may have changed the folder.
    moves: usize,
    /// Whether its next command surely runs in `folder`, as each one but the `cd` that its line begins with did.
    settled: bool,
    /// Whether the line begins with a `cd`, and all that moves it after that is a `cd` to a whole path that is there: its
    /// commands run in the folders that the look followed it to, and in no other.
    surely: bool,
    /// How often a command may still be judged in one folder more.
    again: usize,
    /// Whether the command it reads matches wildcards itself.
    matches: bool,
    home: &'c Path,
    /// Where its next command runs.
    folder: PathBuf,
    /// The folders that a `popd` goes back to, the last first.
    pushed: Vec<PathBuf>,
    /// How many lines the one it reads stands in, itself among them.
    depth: usize,
    /// Whether a command writes to the one it reads.
    piped: bool,
    /// Whether what the command it reads prints is only counted.
    counted: bool,
    /// Whether a command of the line takes names of files from another.
    hands_on: bool,
    /// Whether one that gets those names deletes them.
    deletes: bool,
    /// The commands that get those names and go through the folders among them.
    takers: Vec<Ran>,
    /// Whether what the line prints goes into a command around it, as in `cat $(ls)`.
    within: bool,
    /// Whether the command it reads shows names alone: what a wildcard of it can stand for stays unread.
    lists: bool,
    /// Whether the kinds of files that a search keeps to are known.
    tells_all: bool,
}

impl Look<'_> {
    fn line(&mut self, line: &str) -> Option<Named> {
        let home = self.home.to_string_lossy();
        // Its brackets would end the word.
        let line = &*ASKED.replace_all(line, NoExpand("$PWD"));
        let filled = Ran::with_variables(line, &home);
        let filled = filled
            .replace("$(echo ~)", &home)
            .replace(&format!("$(echo {home})"), &home);
        if self.depth == DEEPEST {
            return self.words(&filled);
        }
        // What a command prints into a variable is no path that the line writes a second time, and nobody knows it here.
        let written = || Ran::with_known_variables(line, &home);
        if self.depth == 0 && Ran::reads_whole(line) && !MOVES_HOME.is_match(line) {
            self.asks = Some(Asks {
                line: Ran::without_heredocs(line),
                filled: written(),
                starts: STARTED.is_match(line),
            });
        }
        self.depth += 1;
        let around = self.tells_all;
        self.tells_all =
            around && line.contains("--include") && kinds::tells_all(line, &written());
        let named = self.commands(line, &filled);
        self.tells_all = around;
        self.depth -= 1;
        named
    }

    /// The closed path in the commands of `line`, which is `filled` with its variables in place.
    fn commands(&mut self, line: &str, filled: &str) -> Option<Named> {
        let started = self.folder.clone();
        let mut before = Then::Other;
        let read = |line: &str| Ran::all(&INTO_COMMANDS.replace_all(line, "$1| ("));
        let all = read(filled);
        let reach = all
            .iter()
            .any(|ran| {
                deletes(ran)
                    || reach::hides_names(ran)
                    || started_on_names(ran).iter().any(deletes)
            })
            .then(|| Reach::of(line, filled, &all, read));
        let around = (self.hands_on, self.takers.clone(), self.deletes);
        self.hands_on = all.iter().any(opens_named);
        let reads = all.iter().any(|ran| ran.program == "read");
        let mut takers = all
            .iter()
            .flat_map(started_on_names)
            .filter(goes_through)
            .collect::<Vec<_>>();
        takers.extend(around.1.iter().cloned());
        let itself = |ran: &Ran| started_by(ran).unwrap_or_else(|| ran.clone());
        let mut outer = all
            .iter()
            .map(itself)
            .filter(goes_through)
            .collect::<Vec<_>>();
        outer.extend(takers.iter().cloned());
        self.takers = match reads {
            true => outer.clone(),
            false => takers,
        };
        let counted = |(ran, next): (&Ran, &Ran)| ran.then == Then::Pipe && tallies(next);
        let counted = all
            .iter()
            .zip(all.iter().skip(1))
            .map(counted)
            .collect::<Vec<_>>();
        let handed_on = self.takers.clone();
        let called = DEFINES
            .is_match(filled)
            .then(|| read(&DEFINES.replace_all(filled, "$1$2() $3")));
        let mut went = Vec::new();
        let named = all.into_iter().enumerate().find_map(|(at, ran)| {
            self.piped = mem::replace(&mut before, ran.then) == Then::Pipe;
            self.counted = counted.get(at).copied().unwrap_or_default();
            self.deletes =
                around.2 || reach.as_ref().is_some_and(|reach| reach.handed(at));
            // One that deletes gets the names of its own statement alone.
            let gets = |taker: &&Ran| self.deletes || !deletes(taker);
            self.takers = handed_on.iter().filter(gets).cloned().collect();
            let named = self.command(ran);
            if went.last() != Some(&self.folder) {
                went.push(self.folder.clone());
            }
            named
        });
        let mut stood = Stood::default();
        stood.add(&self.folder);
        // What moves inside the line's own words moves it no more.
        let left = match self.depth {
            1 => self.surely,
            _ => self.settled,
        };
        if !left {
            stood.add(&started);
        }
        stood.ends = stood.folders.len();
        went.iter().for_each(|folder| stood.add(folder));
        let named = named.or_else(|| self.called(&called?, &stood));
        self.takers = outer;
        let named = named.or_else(|| {
            Text::Line.inner(filled).into_iter().find_map(|inner| {
                self.deletes = around.2
                    || reach.as_ref().is_some_and(|reach| reach.inner(inner.line));
                self.inner(&[inner], &stood)
            })
        });
        (self.hands_on, self.takers, self.deletes) = around;
        let script = Script::from(line);
        let named = named.or_else(|| {
            // Its text stands in no word of the line.
            let asks = self.asks.take();
            let named = script
                .heredocs
                .iter()
                .find_map(|heredoc| self.heredoc(heredoc, &stood));
            self.asks = asks;
            named
        });
        if named.is_none() && script.unended {
            // What stands after the operator may be commands as well as text.
            let whole = Ran::with_variables(
                &line.replace("<<", " "),
                &self.home.to_string_lossy(),
            );
            return self.words(&whole);
        }
        if named.is_some() || Ran::reads_whole(line) {
            return named;
        }
        self.words(filled)
    }

    /// The closed path among all words of `line`, whatever command each stands in: for a line whose quote stays open, or
    /// one too deep inside others.
    fn words(&self, line: &str) -> Option<Named> {
        let ends = |c: char| c.is_whitespace() || "\"'`;|&()".contains(c);
        line.split(ends).find_map(|word| self.word(word, false))
    }

    /// The closed path in the commands `all` of a line that defines a function, in each folder it `stood` in.
    fn called(&mut self, all: &[Ran], stood: &Stood) -> Option<Named> {
        let (ended, moves) =
            (self.folder.clone(), (self.moves, self.settled, self.surely));
        let named = stood.folders.iter().enumerate().find_map(|(at, folder)| {
            let mut before = Then::Other;
            all.iter().find_map(|ran| {
                self.piped = mem::replace(&mut before, ran.then) == Then::Pipe;
                self.once_more(at)?;
                self.folder.clone_from(folder);
                self.command(ran.clone())
            })
        });
        self.folder = ended;
        (self.moves, self.settled, self.surely) = moves;
        named
    }

    /// Counts a command that is judged in the folder `at` of those a line stood in; none where the line may ask no more.
    fn once_more(&mut self, at: usize) -> Option<()> {
        self.again = self.again.checked_sub(usize::from(at > 0))?;
        Some(())
    }

    /// The closed path in the commands `lines`, which a line runs inside its words, in each folder it `stood` in.
    fn inner(&mut self, lines: &[Inner<'_>], stood: &Stood) -> Option<Named> {
        let ended = self.folder.clone();
        let within = self.within;
        let named = lines.iter().find_map(|inner| {
            self.within = within || !inner.as_file || self.hands_on;
            let folders = match inner.hidden {
                true => &stood.folders[..],
                false => &stood.folders[..stood.ends],
            };
            folders.iter().enumerate().find_map(|(at, folder)| {
                if inner.hidden {
                    self.once_more(at)?;
                }
                self.folder.clone_from(folder);
                self.line(inner.line)
            })
        });
        self.folder = ended;
        self.within = within;
        named
    }

    /// The closed path in what a heredoc, of a line that `stood` in these folders, hands a shell or an interpreter.
    fn heredoc(&mut self, heredoc: &Heredoc, stood: &Stood) -> Option<Named> {
        if heredoc.runs_inner() {
            let named = self.inner(&Text::Heredoc.inner(&heredoc.body), stood);
            if named.is_some() {
                return named;
            }
        }
        let readers = heredoc.readers();
        if readers.iter().any(Ran::interprets) {
            return self.code(&heredoc.body);
        }
        let run = readers
            .iter()
            .any(|ran| SHELLS.contains(&ran.program.as_str()));
        run.then(|| self.line(&heredoc.body)).flatten()
    }

    /// The closed path in a command, or in one that it starts.
    fn command(&mut self, mut ran: Ran) -> Option<Named> {
        let folder = self.folder.to_string_lossy();
        for word in ran
            .args
            .iter_mut()
            .chain(&mut ran.from)
            .chain(&mut ran.into)
        {
            if word.contains("PWD") {
                *word = CURRENT.replace_all(word, NoExpand(&folder)).into_owned();
            }
        }
        let mut started = handed_on(&ran);
        let takes = TAKERS.contains(&ran.program.as_str());
        let by = started_by(&ran);
        let quoted = by.as_ref().filter(|_| !takes).and_then(in_quotes);
        started.extend(
            by.filter(|by| !takes || by.script().is_none())
                .map(|mut by| {
                    // The names it gets stand behind its own, so a search without a folder reads those alone.
                    if takes && SEARCHERS.iter().any(|(name, _)| *name == by.program) {
                        by.args.push("/dev/null".to_owned());
                    }
                    by
                }),
        );
        let named = self.alone(ran);
        let named = named.or_else(|| started.into_iter().find_map(|ran| self.alone(ran)));
        named.or_else(|| {
            let folder = self.folder.clone();
            let named = self.line(&quoted?);
            self.folder = folder;
            named
        })
    }

    /// The closed path in a command as it stands.
    fn alone(&mut self, ran: Ran) -> Option<Named> {
        let program = ran.program.as_str();
        self.lists = LISTERS.contains(&program) && !self.goes_on(&ran);
        self.matches = MATCHERS.contains(&program);
        let named = ran
            .args
            .iter()
            .map(String::as_str)
            .filter(|arg| !arg.starts_with('-'));
        let named = named.filter(|_| CHANGERS.contains(&ran.program.as_str()));
        let empties = program == "find" && deletes(&ran);
        let words = ran
            .args
            .iter()
            .map(String::as_str)
            .filter(|_| empties)
            .collect::<Vec<_>>();
        let emptied = Find::of(&words).folders.iter().copied();
        let handed = self.deletes && self.goes_on(&ran);
        let handed = handed.then(|| self.named_args(&ran)).into_iter().flatten();
        let mut changed = ran
            .written()
            .into_iter()
            .chain(ran.edited())
            .chain(named)
            .chain(emptied)
            .chain(handed);
        if let Some(named) = changed.find_map(|word| self.word(word, true)) {
            return Some(named);
        }
        let program = Some(&ran.spelled).filter(|spelled| spelled.contains('/'));
        // One with a blank in it is a text.
        let set = ran
            .set
            .iter()
            .filter(|set| !set.contains(char::is_whitespace));
        let mut beside = set.chain(&ran.from).chain(program);
        if let Some(named) = beside.find_map(|word| self.word(word, false)) {
            return Some(named);
        }
        if let Some(script) = ran.script() {
            let folder = self.folder.clone();
            let named = self.line(&ran.args[script]);
            self.folder = folder;
            if named.is_some() {
                return named;
            }
        }
        let named = self
            .args(&ran)
            .or_else(|| self.elsewhere(&ran))
            .or_else(|| self.above(&ran))
            .or_else(|| self.shown(&ran));
        if named.is_some() {
            return named;
        }
        // A shell may go into a folder whose name stands alone.
        let goes = || {
            ran.args.is_empty()
                && at(self.home, &self.folder, start(&ran.spelled)).is_dir()
        };
        // Nor does a line tell what a program is whose name it reads from a variable.
        let unnamed = ran.spelled.contains('$');
        let mut surely = false;
        if MOVERS.contains(&ran.program.as_str())
            || unnamed
            || (!ran.spelled.is_empty() && goes())
        {
            self.moves += 1;
            self.settled = false;
            surely = mem::take(&mut self.surely);
        }
        if ran.program == "popd" {
            self.folder = self
                .pushed
                .pop()
                .unwrap_or_else(|| mem::take(&mut self.folder));
        }
        if matches!(ran.program.as_str(), "cd" | "pushd")
            && !ran.args.iter().any(|arg| arg == "-")
        {
            let to = ran.args.iter().find(|arg| !arg.starts_with('-'));
            let folder = at(self.home, &self.folder, start(to.map_or("~", |to| to)));
            if folder.as_os_str().len() <= LONGEST {
                let left = mem::replace(&mut self.folder, folder);
                if ran.program == "pushd" {
                    self.pushed.push(left);
                }
                let started = self.asks.as_ref().is_some_and(|asks| asks.starts);
                self.settled = started
                    && self.moves == 1
                    && !to.is_some_and(|to| to.contains(".."))
                    && self.stands_there();
                self.surely = match self.moves {
                    1 => self.settled,
                    _ => surely && self.leads_to(&ran),
                };
            }
        }
        // Its program stands behind an option, as in `-e CODE`, or in the same word, as in `--eval=CODE`.
        if !ran.interprets() {
            return None;
        }
        ran.args.iter().find_map(|arg| self.code(arg))
    }

    /// Whether `ran` is a `cd` that ends in the folder the line has gone to, wherever it starts.
    fn leads_to(&self, ran: &Ran) -> bool {
        let [to] = &ran.args[..] else { return false };
        let whole = to.starts_with('/') || to == "~" || to.starts_with("~/");
        ran.program == "cd"
            && whole
            && start(to) == to
            && !to.contains("..")
            && self.stands_there()
    }

    /// Whether the folder the line has gone to is one, with no link on the way there.
    fn stands_there(&self) -> bool {
        let mut way = self
            .folder
            .ancestors()
            .take_while(|folder| *folder != self.home);
        self.folder.is_dir() && !way.any(Path::is_symlink)
    }

    /// The closed path among the arguments of `ran`.
    fn args(&mut self, ran: &Ran) -> Option<Named> {
        let mut args = self.named_args(ran).into_iter();
        args.find_map(|word| match word.contains(char::is_whitespace) {
            true if ran.program == "eval" => self.line(word),
            // A text, or a path with a blank in it, which only its start tells apart.
            true => self.path(word, false),
            false => self.word(word, false),
        })
    }

    /// The closed path among the arguments of `ran` in the folder that an option of it names, as `tar -C ~ notes` does.
    fn elsewhere(&mut self, ran: &Ran) -> Option<Named> {
        let mut named = ran.args.iter().zip(ran.args.iter().skip(1));
        let beside = named.find(|(option, _)| FOLDERS.contains(&option.as_str()));
        let joined = || {
            let mut options = ran.args.iter().filter_map(|arg| arg.split_once('='));
            options.find(|(option, _)| FOLDERS.contains(option))
        };
        let folder = beside
            .map(|(_, folder)| folder.as_str())
            .or_else(|| Some(joined()?.1))?;
        let folder = at(self.home, &self.folder, start(folder));
        let started = mem::replace(&mut self.folder, folder);
        let named = self.args(ran).or_else(|| self.above(ran));
        self.folder = started;
        named
    }

    /// The closed path below a folder whose files `ran` searches or takes along.
    fn above(&self, ran: &Ran) -> Option<Named> {
        self.above_of(ran, &self.closed.rules)
    }

    /// [`above`](Self::above) for `rules` alone.
    fn above_of(&self, ran: &Ran, rules: &[Rule]) -> Option<Named> {
        let beside = Beside {
            piped: self.piped,
            goes_on: self.goes_on(ran),
            deletes: self.deletes,
        };
        let mut search = Search::of(ran, beside)?;
        let run_in = self.folder.to_string_lossy();
        let folders = mem::take(&mut search.folders);
        folders.into_iter().flat_map(braced).find_map(|spelled| {
            let path = if spelled == EVERY_FOLDER {
                "/"
            } else {
                start(&spelled)
            };
            let folder = at(self.home, &self.folder, path);
            let folder = folder.to_string_lossy();
            let mut rules = rules.iter().filter(|rule| rule.reads || search.deletes);
            let rule = rules.find(|rule| {
                let ends = rule.ends(&folder, self.disk);
                if ends.is_empty() {
                    return false;
                }
                let name = rule.path.file_name().unwrap_or_default();
                let name = name.to_string_lossy().to_lowercase();
                let names = &search.names;
                let kept = match rule.folder {
                    true => {
                        let stands = |name: &String| match name.contains(WILDCARDS) {
                            true => search.deletes,
                            false => rule.holds(name, self.disk),
                        };
                        !search.by_name || names.iter().any(stands)
                    }
                    false => {
                        names.is_empty()
                            || names.iter().map(|kept| kept.to_lowercase()).any(|kept| {
                                // Either may have a wildcard, and a search's own star stands for a dot in front too.
                                fits(&kept, &name) || !rule.whole && fits(&name, &kept)
                            })
                    }
                };
                let no_such_file = || {
                    let endings = search
                        .endings
                        .as_ref()
                        .filter(|_| rule.folder && self.tells_all);
                    let places = endings.zip(self.disk.places());
                    places.is_some_and(|(endings, listed)| {
                        let places = rule.places(&folder, self.disk).unwrap_or_default();
                        !places.is_empty()
                            && places
                                .iter()
                                .all(|place| listed.lack(&place.path, endings))
                    })
                };
                // What a closed folder holds lies one deeper than itself, and a `**` may stand for no folder.
                let too_deep = |end: &str| {
                    let parts = end.split('/').filter(|part| *part != "**").count()
                        + usize::from(rule.folder);
                    search.deletes_to.is_some_and(|deepest| parts > deepest)
                };
                kept && !no_such_file()
                    && ends.iter().filter(|end| !too_deep(end)).any(|end| {
                        let (written, searched) =
                            search.written(&spelled, &folder, &run_in, end);
                        let first = search
                            .left
                            .iter()
                            .find(|left| left.holds(&written, searched, rule.folder));
                        first.is_none_or(|first| first.taken)
                            && (search.hidden || !is_hidden(end))
                            && !(rule.whole && self.leads_nowhere(rule, &spelled))
                    })
            })?;
            Some(rule.named())
        })
    }

    /// The closed path in a folder that `ran`, a `find`, shows to a command that goes through folders.
    fn shown(&self, ran: &Ran) -> Option<Named> {
        if ran.program != "find" {
            return None;
        }
        let own = started_on_found(ran);
        let piped = self.takers.iter().filter(|_| self.goes_on(ran));
        let takers = piped.chain(own.iter().filter(|ran| goes_through(ran)));
        let takers = takers.cloned().collect::<Vec<_>>();
        if takers.is_empty() {
            return None;
        }
        let args = ran.args.iter().map(String::as_str).collect::<Vec<_>>();
        let find = Find::of(&args);
        let folders = if find.folders.is_empty() {
            &["."]
        } else {
            find.folders
        };
        folders
            .iter()
            .copied()
            .flat_map(braced)
            .find_map(|spelled| {
                let folder = at(self.home, &self.folder, start(&spelled));
                let folder = folder.to_string_lossy();
                let small = folder.to_lowercase();
                let printed = if spelled.starts_with('~') {
                    &*folder
                } else {
                    &spelled
                };
                // At worst it lies at any depth, and is handed on with each folder above it.
                let at_worst = |rule: &Rule| {
                    rule.anywhere(&folder, self.disk).into_iter().find_map(
                        |(above, rule)| {
                            let own = [rule];
                            let above = above.to_string_lossy();
                            let mut takers =
                                takers.iter().map(|taker| on_folder(taker, &above));
                            let handed = find.shows_folders()
                                && takers
                                    .any(|taker| self.above_of(&taker, &own).is_some());
                            let [rule] = own;
                            let itself = rule.folder
                                && find.shows_folder(&rule.path.to_string_lossy());
                            (handed || itself).then(|| rule.named())
                        },
                    )
                };
                let listed = |rule: &Rule| {
                    let below = rule.below(&small).filter(|below| !below.is_empty())?;
                    let own = rule.spelled_out(below);
                    let mut parts = own.split('/').collect::<Vec<_>>();
                    if !rule.folder {
                        parts.pop();
                    }
                    let mut shown = printed.trim_end_matches('/').to_owned();
                    let mut parts = parts.into_iter();
                    loop {
                        if find.shows_folder(&shown) {
                            if parts.len() == 0 && rule.folder {
                                return Some(rule.named());
                            }
                            if let Some(named) = takers
                                .iter()
                                .find_map(|taker| self.above(&on_folder(taker, &shown)))
                            {
                                return Some(named);
                            }
                        }
                        if !find.enters_folder(&shown) {
                            return None;
                        }
                        shown = format!("{shown}/{}", parts.next()?);
                    }
                };
                let mut rules =
                    self.closed.rules.iter().filter(|rule| {
                        rule.reads || self.deletes || own.iter().any(deletes)
                    });
                rules.find_map(|rule| {
                    if rule.whole {
                        return listed(rule);
                    }
                    // The disk is asked only for a line that this would refuse.
                    let worst = at_worst(rule)?;
                    match rule.places(&folder, self.disk) {
                        Some(places) => places.iter().find_map(listed),
                        None => Some(worst),
                    }
                })
            })
    }

    /// Whether another command takes what `ran` prints for the names of files.
    fn goes_on(&self, ran: &Ran) -> bool {
        let names = NAMERS.contains(&ran.program.as_str()) || measures_each(ran);
        let taken = self.hands_on && ran.then == Then::Pipe || self.within && names;
        taken && !self.counted
    }

    /// The arguments of `ran` that can be a file it reads: not the text of a message, not a pattern, and not what a
    /// printer shows, which another command could take for a file's name where it goes on into one.
    fn named_args<'r>(&self, ran: &'r Ran) -> Vec<&'r str> {
        let args = ran.args.iter().map(String::as_str);
        let program = ran.program.as_str();
        if PRINTERS.contains(&program) && ran.then != Then::Pipe && self.depth == 1 {
            // A wildcard prints the names of files.
            return args.filter(|arg| arg.contains(WILDCARDS)).collect();
        }
        if let Some((_, valued)) = SEARCHERS.iter().find(|(name, _)| *name == program) {
            return searched(args, valued);
        }
        if program == "co" && ran.verb() == Some("recall") {
            // Its words are a question.
            return Vec::new();
        }
        if program == "find" {
            let runs = ran.args.iter().any(|arg| RUNNERS.contains(&arg.as_str()));
            let words: Vec<&str> = args.collect();
            return kept_in(&words, runs);
        }
        let speaks = SPEAKERS.contains(&program);
        let digs =
            program == "git" && matches!(ran.verb(), Some("diff" | "log" | "show"));
        let packs = matches!(program, "bsdtar" | "gtar" | "rsync" | "tar" | "zip");
        let text = |option: &str| {
            let left_out = option == "--exclude" || program == "zip" && option == "-x";
            speaks && SAYS.contains(&option)
                || digs && SEARCHES.contains(&option)
                || packs && left_out
        };
        let mut before = "";
        args.filter(|arg| {
            let said = text(before);
            // `zip -x` takes each name up to the next option.
            if !(said && program == "zip" && !arg.starts_with('-')) {
                before = arg;
            }
            let joined = digs && arg.starts_with("--grep=")
                || packs && arg.starts_with("--exclude=");
            !said && !joined
        })
        .collect()
    }

    /// The closed path in the text of a program.
    fn code(&self, code: &str) -> Option<Named> {
        let mut paths = QUOTED.captures_iter(code).filter_map(|path| path.get(1));
        let named = paths.find_map(|path| {
            // The match starts behind the quote.
            let below_another =
                path.as_str().contains(WILDCARDS) && goes_on(&code[..path.start() - 1]);
            (!below_another)
                .then(|| self.path(path.as_str(), false))
                .flatten()
        });
        named.or_else(|| {
            // What follows a path in a call may be a part of it or, as in `open(path, "r")`, none.
            let joined = HOMES.is_match(code).then(|| JOINT.replace_all(code, "/"))?;
            let texts = |code| {
                TEXT.captures_iter(code)
                    .map(|text| text.extract::<1>().1[0])
            };
            let mut texts = texts(code).chain(texts(&*joined));
            texts.find_map(|text| {
                self.path(&format!("~/{}", text.trim_start_matches('/')), false)
            })
        })
    }

    /// Whether the first wildcard of `path` can stand for a part of what `rule` closes, and the disk holds nothing there:
    /// so the shell fills in other names alone. It is no where anything about the path is not plain. Behind the first one
    /// only a star of its own is looked at, never a part of a name: no line tells how a closed name begins.
    fn leads_nowhere(&self, rule: &Rule, path: &str) -> bool {
        let Some(asks) = self.asks.as_ref().filter(|_| !self.matches) else {
            return false;
        };
        let settled = self.depth == 1 && self.settled && !path.starts_with('~');
        let known = path.starts_with('/') || path.starts_with("~/") || settled;
        let Some(wild) = path.find(WILDCARDS) else {
            return false;
        };
        let end = path[..wild]
            .rfind('/')
            .map_or(path, |before| &path[before + 1..]);
        let Some((part, rest)) = end.split_once('/') else {
            return false;
        };
        let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-');
        let once = !part.contains("**")
            && part.chars().all(|c| plain(c) || matches!(c, '*' | '?'));
        let leads = rest
            .split('/')
            .any(|part| !part.is_empty() && part.chars().all(plain) && part != ".");
        let bare = !rest.contains("**") && !path.split('/').any(|part| part == "..");
        if !(known && once && leads && bare && asks.spells(end)) {
            return false;
        }
        let before = at(self.home, &self.folder, &path[..path.len() - end.len()]);
        let mut own = rule.path.components().skip(before.components().count());
        let Some(name) = own.next() else {
            return false;
        };
        let mut found = vec![before.join(name)];
        for part in rest.split('/').filter(|part| !matches!(*part, "" | ".")) {
            let name = own.next();
            if part.chars().all(plain) {
                found.iter_mut().for_each(|path| path.push(part));
                found.retain(|path| !self.disk.lacks(path.clone()));
            } else if part != "*" {
                return false;
            } else if let Some(name) = name {
                found.iter_mut().for_each(|path| path.push(name));
            } else if let Some(below) = self.disk.names(&found) {
                found = below;
            } else {
                return false;
            }
            if found.is_empty() {
                return true;
            }
        }
        false
    }

    /// The closed path that `word` is, or that stands in it after a sign such as `=`.
    fn word(&self, word: &str, changes: bool) -> Option<Named> {
        let own = |path: &str| {
            self.path_unless(path, changes, |rule| self.leads_nowhere(rule, path))
        };
        braced(word).iter().find_map(|word| {
            let after = word.char_indices().filter(|(_, c)| LEADS.contains(c));
            let mut starts = [0]
                .into_iter()
                .chain(after.map(|(at, c)| at + c.len_utf8()));
            starts.find_map(|start| own(&word[start..]))
        })
    }

    fn path(&self, path: &str, changes: bool) -> Option<Named> {
        self.path_unless(path, changes, |_| false)
    }

    /// The closed path that `path` is, but for a rule that its wildcard only seems to meet, as `spared` tells.
    fn path_unless(
        &self,
        path: &str,
        changes: bool,
        spared: impl Fn(&Rule) -> bool,
    ) -> Option<Named> {
        if path.is_empty() {
            return None;
        }
        let path = start(path);
        if path == EVERY_FOLDER {
            return None;
        }
        let spelled = at(self.home, &self.folder, path);
        let spelled = spelled.to_string_lossy();
        let whole = spelled.to_lowercase();
        let mut rules = self
            .closed
            .rules
            .iter()
            .filter(|rule| rule.reads || changes);
        let wild = whole.contains(WILDCARDS);
        // A `.*` in quotes is a pattern of some program, which no shell fills in.
        let asked = path.contains(char::is_alphanumeric)
            || self.asks.as_ref().is_some_and(|asks| asks.spells(path));
        let rule = rules.find(|rule| {
            let closed = whole.starts_with(&rule.stem) && rule.paths.holds(&whole);
            let filled = || match rule.whole {
                true => rule.below(&whole) == Some("") && !spared(rule),
                false => asked && rule.fills(&whole, &spelled, self.disk),
            };
            closed || wild && !self.lists && filled()
        })?;
        Some(Named {
            path: path.to_owned(),
            rule: rule.spelled.clone(),
            mended: None,
            left_out: None,
        })
    }
}

/// The first [`LONGEST`] bytes of `path`, or a little less where a character stands across the end.
fn start(path: &str) -> &str {
    &path[..path.floor_char_boundary(LONGEST)]
}

/// A search through all files of its folders, or a copy of them.
struct Search<'r> {
    program: &'r str,
    folders: Vec<&'r str>,
    /// Whether it goes into hidden folders too.
    hidden: bool,
    /// The names of the files it keeps to: every file where it says none.
    names: Vec<String>,
    /// The endings that each file it reads has, where its options say so and nothing else.
    endings: Option<Vec<String>>,
    /// Whether it prints files of these names alone: a closed folder counts then where one of them stands right in it.
    by_name: bool,
    /// What it leaves out, and what it takes all the same: the first that matches decides.
    left: Vec<LeftOut>,
    /// Whether what it finds is deleted, so that a path closed to changes alone counts too.
    deletes: bool,
    /// How many folders deep it deletes, where that is known.
    deletes_to: Option<usize>,
}

/// A pattern of what a search leaves out.
struct LeftOut {
    pattern: Globs,
    /// Whether capitals are the same to it; it is in small letters then.
    any_case: bool,
    /// Whether a `*` of it stands for a `/` too.
    crosses: bool,
    held: Held,
    what: What,
    /// Whether the search takes what matches, and leaves it out only by a later pattern.
    taken: bool,
}

/// Which part of a path a pattern is held against.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Held {
    /// Its last name.
    Name,
    /// The path as the program writes it.
    Start,
    /// What is left of it from the start or from any `/`.
    Any,
}

/// What a pattern leaves out where it matches.
#[derive(Clone, Copy, PartialEq, Eq)]
enum What {
    /// That file alone.
    Files,
    /// That folder with all that is in it.
    Folders,
    /// Either.
    Both,
}

impl LeftOut {
    /// What `pattern` leaves out of a search of `program`; none where it can match nothing.
    fn of(
        program: &str,
        pattern: &str,
        held: Held,
        what: What,
    ) -> impl Iterator<Item = LeftOut> {
        let crosses = !matches!(program, "rg" | "rsync");
        braced(pattern).into_iter().filter_map(move |pattern| {
            let pattern = if crosses {
                pattern.replace('/', ACROSS)
            } else {
                pattern
            };
            Some(LeftOut {
                pattern: Globs::try_from(vec![pattern]).ok()?,
                any_case: false,
                crosses,
                held,
                what,
                taken: false,
            })
        })
    }

    /// What the option of `program` that leaves out `pattern` does, as the program reads it.
    fn option(program: &str, pattern: &str, what: What) -> impl Iterator<Item = LeftOut> {
        let (pattern, held, what) = match program {
            // It holds the pattern against whole paths, which it writes without a `/` before them.
            "zip" => (
                pattern.trim_start_matches("./").trim_start_matches('/'),
                Held::Start,
                What::Files,
            ),
            "rg" | "rsync" => {
                let inner = pattern.trim_end_matches("/***");
                // One that ends in a `/` is of folders alone.
                let what = if inner.ends_with('/') {
                    What::Folders
                } else {
                    what
                };
                let inner = inner.trim_end_matches('/');
                match inner.strip_prefix('/') {
                    Some(inner) => (inner, Held::Start, what),
                    None if !inner.contains('/') => (inner, Held::Name, what),
                    None if program == "rg" => (inner, Held::Start, what),
                    None => (inner, Held::Any, what),
                }
            }
            "tar" | "bsdtar" | "gtar" => {
                (pattern.trim_start_matches("./"), Held::Any, what)
            }
            // `grep` knows names alone.
            _ => (pattern, Held::Name, what),
        };
        LeftOut::of(program, pattern, held, what)
    }

    /// Whether the closed path `written`, itself a folder or a file, stays out of the search with all that is in it. It
    /// stands as the program writes it, and the searched folder ends at `searched`.
    fn holds(&self, written: &str, searched: usize, folder: bool) -> bool {
        let above = written
            .match_indices('/')
            .map(|(at, _)| at)
            .filter(|at| *at > searched);
        let mut folders = above.chain(folder.then_some(written.len()));
        if self.what != What::Files && folders.any(|end| self.matches(&written[..end])) {
            return true;
        }
        self.what != What::Folders
            && match folder {
                // Any name in it, and any name below that, where leaving out a folder leaves its files.
                true => ["\u{2}", "\u{2}/\u{2}"]
                    .iter()
                    .take(if self.what == What::Files { 2 } else { 1 })
                    .all(|file| self.matches(&format!("{written}/{file}"))),
                false => self.matches(written),
            }
    }

    fn matches(&self, path: &str) -> bool {
        let small = self.any_case.then(|| path.to_lowercase());
        let path = small.as_deref().unwrap_or(path);
        let matches = |path: &str| match self.crosses {
            true => self.pattern.holds(&path.replace('/', ACROSS)),
            false => self.pattern.holds(path),
        };
        match self.held {
            Held::Name => matches(path.rsplit('/').next().unwrap_or_default()),
            Held::Start => matches(path),
            Held::Any => {
                matches(path)
                    || path
                        .match_indices('/')
                        .any(|(at, _)| matches(&path[at + 1..]))
            }
        }
    }
}

/// The commands beside one in its pipe.
#[derive(Clone, Copy, Default)]
struct Beside {
    /// Whether a command before it writes to it.
    piped: bool,
    /// Whether another takes what it writes for the names of files.
    goes_on: bool,
    /// Whether that other one deletes them.
    deletes: bool,
}

impl<'r> Search<'r> {
    /// What `ran` searches or takes along, `beside` what its pipe has; none where it goes through no folder.
    fn of(ran: &'r Ran, beside: Beside) -> Option<Search<'r>> {
        let Beside { piped, goes_on, .. } = beside;
        let args = || ran.args.iter().map(String::as_str);
        let has = |options: &[&str]| args().any(|arg| options.contains(&arg));
        // Whether one of `letters` stands among short options written together.
        let short = |letters: &[char]| {
            let mut together = args().filter_map(|arg| arg.strip_prefix('-'));
            together.any(|arg| {
                let mut options = arg
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || *c == '.');
                options.any(|option| letters.contains(&option))
            })
        };
        let named = |valued| -> Vec<&'r str> {
            let args = searched(args(), valued).into_iter();
            args.filter(|arg| !arg.starts_with('-')).collect()
        };
        let program = ran.program.as_str();
        let words = args().collect::<Vec<_>>();
        let find = Find::of(if program == "find" { &words } else { &[] });
        let (mut folders, hidden) =
            match (program, SEARCHERS.iter().find(|(name, _)| *name == program)) {
                ("rg", Some((_, valued))) => {
                    let folders = named(valued);
                    if folders.is_empty() && piped {
                        return None;
                    }
                    (
                        folders,
                        has(&["--hidden", "--unrestricted"]) || short(&['.', 'u']),
                    )
                }
                (_, Some((_, valued))) => {
                    let through = has(&["--recursive", "--dereference-recursive"])
                        || short(&['r', 'R']);
                    if !through {
                        return None;
                    }
                    (named(valued), true)
                }
                ("find", None) => {
                    // What it prints is taken for files only where files are among it, or links, which may lead to one.
                    let runs = has(&RUNNERS);
                    let lists = runs && !goes_on && lists_names(&words);
                    if !has(&["-delete"])
                        && (lists || !runs && !(goes_on && find.shows_files()))
                    {
                        return None;
                    }
                    (find.folders.to_vec(), true)
                }
                ("du", None) if goes_on && measures_each(ran) => {
                    (args().filter(|arg| !arg.starts_with('-')).collect(), true)
                }
                // It searches folders as `grep -r` does, in no repository.
                ("git", None) if ran.verb() == Some("grep") && has(&["--no-index"]) => {
                    let after = args().skip_while(|arg| *arg != "grep").skip(1);
                    let named = searched(after, GIT_GREP_VALUED).into_iter();
                    (named.filter(|arg| !arg.starts_with('-')).collect(), true)
                }
                _ => (Search::taken(ran, &has, &short)?, true),
            };
        if folders.is_empty() {
            folders.push(".");
        }
        let (names, left) = match program {
            "find" => Search::found(&find),
            _ => Search::chosen(ran),
        };
        // A path may name a file at any depth below a closed folder, and the disk is asked for one right in it. One made
        // of wildcards alone keeps to nothing.
        let named = find.keeps_to_names()
            && names
                .iter()
                .all(|name| !name.trim_matches(['*', '?', '.']).is_empty());
        Some(Search {
            by_name: program == "find" && named && !has(&RUNNERS),
            program,
            folders,
            hidden,
            names,
            endings: kept_to(ran),
            left,
            deletes: deletes(ran) || beside.goes_on && beside.deletes,
            deletes_to: find.deletes_to.filter(|_| !goes_on),
        })
    }

    /// The closed path `below` its folder, as it writes the path to hold a pattern against, and where the folder ends in
    /// it. The line calls the folder `spelled`; it is `folder`, and the search runs in `run_in`.
    fn written(
        &self,
        spelled: &str,
        folder: &str,
        run_in: &str,
        below: &str,
    ) -> (String, usize) {
        let whole;
        let spelled = match spelled.starts_with('~') {
            true => {
                // How it ends says what a program takes along.
                let end = ["/.", "/"]
                    .into_iter()
                    .find(|end| spelled.ends_with(end))
                    .unwrap_or_default();
                whole = format!("{folder}{end}");
                &whole
            }
            false => spelled,
        };
        let searched = match self.program {
            "zip" => spelled.trim_start_matches("./").trim_start_matches('/'),
            "tar" | "bsdtar" | "gtar" => spelled.trim_start_matches("./"),
            // From the folder it runs in.
            "rg" => {
                let inner = Path::new(folder).strip_prefix(run_in).ok();
                inner.and_then(Path::to_str).unwrap_or(folder)
            }
            // From the folder it copies, under its name or, behind a `/`, without it.
            "rsync" => spelled.rsplit('/').next().unwrap_or_default(),
            _ => spelled,
        };
        let searched = match (self.program, searched) {
            ("zip" | "rsync" | "tar" | "bsdtar" | "gtar", ".") => "",
            // The root.
            (_, "/") => return (format!("/{below}"), 0),
            _ => searched.trim_end_matches('/'),
        };
        match searched {
            "" => (below.to_owned(), 0),
            _ => (format!("{searched}/{below}"), searched.len()),
        }
    }

    /// The names that options of `ran` keep it to, and what they leave out.
    fn chosen(ran: &Ran) -> (Vec<String>, Vec<LeftOut>) {
        let (mut names, mut left) = (Vec::new(), Vec::new());
        let program = ran.program.as_str();
        // `grep` leaves folders out with an option of their own.
        let excluded = match SEARCHERS.iter().any(|(name, _)| *name == program) {
            true => What::Files,
            false => What::Both,
        };
        let mut before = "";
        for arg in ran.args.iter().map(String::as_str) {
            let (option, name) = match arg.split_once('=') {
                Some(joined) if arg.starts_with("--") => joined,
                _ => (before, arg),
            };
            // `zip -x` takes each name up to the next option.
            if !(before == "-x" && !arg.starts_with('-')) {
                before = arg;
            }
            // `rsync` holds a pattern with `**` by rules of its own, which differ from one `rsync` to another.
            let unread =
                program == "rsync" && name.trim_end_matches("/***").contains("**");
            match (option, name.strip_prefix('!')) {
                ("--exclude", _) if unread => {}
                ("--exclude", _) => left.extend(LeftOut::option(program, name, excluded)),
                ("--exclude-dir", _) => {
                    left.extend(LeftOut::option(program, name, What::Folders))
                }
                ("-x", _) if program == "zip" => {
                    left.extend(LeftOut::option(program, name, What::Files))
                }
                // `rsync` takes all that no option leaves out.
                ("--include", _) if program == "rsync" => {
                    let taken = LeftOut::option(
                        program,
                        if unread { "*" } else { name },
                        What::Both,
                    );
                    left.extend(taken.map(|taken| LeftOut {
                        taken: true,
                        ..taken
                    }));
                }
                (option, Some(name)) if KEEPERS.contains(&option) => {
                    left.extend(LeftOut::option(program, name, What::Both));
                }
                (option, None) if KEEPERS.contains(&option) => {
                    names.extend(Search::last(name))
                }
                _ => {}
            }
        }
        (names, left)
    }

    /// The names that the tests of `find` keep it to, and what they leave out.
    fn found(find: &Find<'_, '_>) -> (Vec<String>, Vec<LeftOut>) {
        let mut left = Vec::new();
        for pattern in find.patterns.iter().copied() {
            let what = match (find.passes_folders(pattern), find.passes_files(pattern)) {
                (true, true) => What::Both,
                (true, false) => What::Folders,
                (false, true) => What::Files,
                (false, false) => continue,
            };
            let Pattern { test, pattern } = pattern;
            let any_case = test.starts_with("-i");
            let small = any_case.then(|| pattern.to_lowercase());
            let held = if NAMES.contains(&test) {
                Held::Name
            } else {
                Held::Start
            };
            let of = LeftOut::of("find", small.as_deref().unwrap_or(pattern), held, what);
            left.extend(of.map(|of| LeftOut { any_case, ..of }));
        }
        // A path keeps to its last name where nothing before the end of that can stand for a `/`.
        let names = find.keeps_to(|Pattern { test, pattern }| {
            let last = pattern.rsplit('/').next().unwrap_or_default();
            NAMES.contains(test)
                || !last.trim_start_matches('*').contains(['*', '?', '['])
                    && !last.ends_with('*')
        });
        let names = names
            .into_iter()
            .flat_map(|kept| Search::last(kept.pattern));
        (names.collect(), left)
    }

    /// The names that `pattern` keeps a search to: one with a folder in it is judged by its last part.
    fn last(pattern: &str) -> impl Iterator<Item = String> {
        let last = |name: String| name.rsplit('/').next().unwrap_or_default().to_owned();
        braced(pattern).into_iter().map(last)
    }

    /// The files and folders that `ran` copies, moves, links, packs, compares or removes, each with all that is in it; none
    /// where it does none of these. `has` and `short` say which options it has.
    fn taken(
        ran: &'r Ran,
        has: &dyn Fn(&[&str]) -> bool,
        short: &dyn Fn(&[char]) -> bool,
    ) -> Option<Vec<&'r str>> {
        let mut before = "";
        let bare = ran.args.iter().map(String::as_str).filter(|arg| {
            let valued = FOLDERS.contains(&mem::replace(&mut before, arg));
            !valued && !arg.starts_with('-')
        });
        let mut bare = bare.collect::<Vec<_>>();
        match ran.program.as_str() {
            "cp" | "rsync" | "scp"
                if !has(&["--archive", "--recursive"]) && !short(&['a', 'r', 'R']) =>
            {
                return None
            }
            "cp" | "ditto" | "ln" | "mv" | "rsync" | "scp" => {
                // The last one is where they go; `ln` alone may name none.
                if bare.len() > 1 {
                    bare.pop();
                }
            }
            "tar" | "bsdtar" | "gtar" => {
                // Its first letters may stand without a dash, as in `tar czf`.
                let letters = ran.args.first().filter(|first| !first.starts_with('-'));
                let packs = letters.is_some_and(|letters| letters.contains('c'));
                if !packs && !has(&["--create"]) && !short(&['c']) {
                    return None;
                }
            }
            "zip" if short(&['r']) => {}
            "diff" | "rm" if has(&["--recursive"]) || short(&['r', 'R']) => {}
            _ => return None,
        }
        (!bare.is_empty()).then_some(bare)
    }
}

/// Whether `ran` takes names of files from what is written to it, to open them: not where it hands them to a program
/// that shows names alone, as `xargs -n 1 basename` does.
fn opens_named(ran: &Ran) -> bool {
    let lists = |started: Ran| LISTERS.contains(&started.program.as_str());
    TAKERS.contains(&ran.program.as_str())
        && (ran.program == "read" || !started_by(ran).is_some_and(lists))
}

/// Whether each program that a `find` with the arguments `words` starts shows names alone, as `-exec du -sh` does.
fn lists_names(words: &[&str]) -> bool {
    let started = |at: usize| {
        words
            .get(at + 1)
            .is_some_and(|program| LISTERS.contains(program))
    };
    let mut runners = words
        .iter()
        .enumerate()
        .filter(|(_, word)| RUNNERS.contains(word));
    runners.all(|(at, _)| started(at))
}

/// Whether `ran` deletes files: itself, or by a program that it starts, as a `find` does on what it finds.
fn deletes(ran: &Ran) -> bool {
    let alone = |ran: &Ran| {
        let started = started_by(ran);
        [Some(ran), started.as_ref()]
            .into_iter()
            .flatten()
            .any(|ran| REMOVERS.contains(&ran.program.as_str()))
    };
    // A script may name its program by what it is given.
    let in_script = |ran: &Ran| {
        let script = ran.script().map(|script| Ran::all(&ran.args[script]));
        script.is_some_and(|script| {
            script
                .iter()
                .any(|ran| alone(ran) || ran.program.starts_with('$'))
        })
    };
    let removes = |ran: &Ran| {
        alone(ran) || in_script(ran) || started_by(ran).as_ref().is_some_and(in_script)
    };
    let found = || {
        let runs =
            (1..ran.args.len()).filter(|at| RUNNERS.contains(&ran.args[at - 1].as_str()));
        ran.args.iter().any(|arg| arg == "-delete")
            || runs.map(|at| started_at(ran, at)).any(|ran| removes(&ran))
    };
    removes(ran) || ran.program == "find" && found()
}

/// Whether `ran` prints the name of each file it measures, as `du -a` does.
fn measures_each(ran: &Ran) -> bool {
    let each = |arg: &String| {
        arg == "--all"
            || arg.starts_with('-') && !arg.starts_with("--") && arg.contains('a')
    };
    ran.program == "du" && ran.args.iter().any(each)
}

/// Whether what is written to `ran` ends there: a `wc` alone behind the pipe, which opens no file.
fn tallies(ran: &Ran) -> bool {
    let short = |arg: &String| {
        let letters = arg.strip_prefix('-');
        letters.is_some_and(|letters| letters.chars().all(|c| c.is_ascii_alphabetic()))
    };
    ran.program == "wc"
        && ran.leads
        && ran.from.is_empty()
        && ran.into.is_empty()
        && ran.args.iter().all(short)
}

/// The line that `started` is, where it stands in quotes as one word, as in `watch 'grep x notes'`.
fn in_quotes(started: &Ran) -> Option<String> {
    let words = iter::once(&started.spelled).chain(&started.args);
    let line = || words.map(String::as_str).collect::<Vec<_>>().join(" ");
    started.spelled.contains(char::is_whitespace).then(line)
}

/// Whether `text` counts something or says how long, as `5`, `0.5` and `10m`.
fn counts(text: &str) -> bool {
    let number = text.strip_suffix(['s', 'm', 'h', 'd']).unwrap_or(text);
    !number.is_empty() && number.chars().all(|c| c.is_ascii_digit() || c == '.')
}

/// The command that `ran` starts, past each program between them, as `grep` of `sudo timeout 5 grep`; none where it is
/// none of [`STARTERS`] or names no command. An option in the program's place is one of a word read past, as in
/// `time -p grep`.
fn started_by(ran: &Ran) -> Option<Ran> {
    let mut program = ran.program.as_str();
    let mut at = None;
    let mut before = "";
    let mut file = FILE_FIRST.contains(&program);
    for (place, arg) in ran.args.iter().enumerate() {
        let starter = STARTERS.iter().find(|(name, _)| *name == program);
        let valued = starter.map(|(_, valued)| *valued);
        let Some(valued) = valued.or(program.starts_with('-').then_some("")) else {
            break;
        };
        let option = mem::replace(&mut before, arg);
        let short = option.len() == 2
            && option.starts_with('-')
            && option.ends_with(|c| valued.contains(c));
        if short
            || HANDED.contains(&option)
            || arg.starts_with('-')
            || mem::take(&mut file)
        {
            continue;
        }
        // Any other with a blank in it is a line in quotes.
        let sets = arg.contains('=')
            && (SETTERS.contains(&program) || !arg.contains(char::is_whitespace));
        if sets || counts(arg) {
            continue;
        }
        at = Some(place);
        program = arg.rsplit('/').next().unwrap_or_default();
        file = FILE_FIRST.contains(&program);
    }
    at.map(|at| Ran {
        then: ran.then,
        ..started_at(ran, at)
    })
}

/// The commands that `ran`, an `xargs` or a `parallel`, starts on the names written to it.
fn started_on_names(ran: &Ran) -> Vec<Ran> {
    let Some(started) =
        started_by(ran).filter(|_| matches!(ran.program.as_str(), "parallel" | "xargs"))
    else {
        return Vec::new();
    };
    match started.script() {
        Some(script) => Ran::all(&started.args[script]),
        None => in_quotes(&started).map_or_else(|| vec![started], |line| Ran::all(&line)),
    }
}

/// The commands that `ran`, a `find`, starts itself on what it finds, as an `xargs` starts one on the names it gets.
fn started_on_found(ran: &Ran) -> Vec<Ran> {
    let runs = |at: &usize| RUNNERS.contains(&ran.args[*at].as_str());
    let started = (0..ran.args.len()).filter(runs).flat_map(|at| {
        let words = ran.args[at + 1..].iter();
        let words = words.take_while(|word| !matches!(word.as_str(), ";" | "+"));
        started_on_names(&Ran {
            program: "xargs".to_owned(),
            args: words.filter(|word| *word != "{}").cloned().collect(),
            ..ran.clone()
        })
    });
    started.collect()
}

/// Whether `ran` goes through the folders among its arguments. The names it gets may be all of them, as those of
/// `xargs rm -r`.
fn goes_through(ran: &Ran) -> bool {
    Search::of(&on_folder(ran, "."), Beside::default()).is_some()
}

/// `ran` with the folder `path` among its arguments: twice, since the last one of a copy is where it goes.
fn on_folder(ran: &Ran, path: &str) -> Ran {
    let mut on = ran.clone();
    on.args.extend([path.to_owned(), path.to_owned()]);
    on
}

/// Whether the text after `code` goes on a path that `code` holds in a variable, as the one after `root + ` does.
fn goes_on(code: &str) -> bool {
    let before = code.trim_end().strip_suffix('+').map(str::trim_end);
    before.is_some_and(|before| !before.ends_with(['"', '\'']))
}

/// The arguments of `find` without the paths it leaves out, as the one after `-not -path`: where it `runs` a program,
/// without any path it tests, since `Search` holds those against what it finds. Nor does a pattern name a path where the
/// `find` neither shows nor enters a folder that passes it, as the one of `-name target -prune`, and shows files alone.
fn kept_in<'r>(args: &[&'r str], runs: bool) -> Vec<&'r str> {
    let find = Find::of(args);
    let files = !runs && !find.shows_folders();
    let pruned = |test: &str, pattern: &str| {
        let mut tests = find.patterns.iter().copied();
        tests.any(|own| {
            own.test == test && own.pattern == pattern && find.passes_folders(own)
        })
    };
    let mut before = ("", "");
    let args = args.iter().copied();
    args.filter(|arg| {
        let (not, option) = before;
        before = (option, arg);
        !((runs || matches!(not, "-not" | "!")) && PATHS.contains(&option)
            || files && pruned(option, arg))
    })
    .collect()
}

/// The arguments of a searcher that name a file: all but its pattern. `valued` are its short options that take a value.
fn searched<'r>(
    mut args: impl Iterator<Item = &'r str> + Clone,
    valued: &str,
) -> Vec<&'r str> {
    let mut files = Vec::new();
    // `rg --files` lists files and takes no pattern.
    let mut pattern = args.clone().any(|arg| arg == "--files");
    while let Some(arg) = args.next() {
        // The option that takes a value, by its letter, and the value where it stands in the same word.
        let option = if arg.starts_with("--") {
            let (name, value) = arg
                .split_once('=')
                .map_or((arg, ""), |(name, value)| (name, value));
            let letter = match name {
                "--regexp" => 'e',
                "--file" => 'f',
                _ => '-',
            };
            VALUED.contains(&name).then_some((letter, value))
        } else {
            let at = arg
                .strip_prefix('-')
                .and_then(|letters| letters.find(|c| valued.contains(c)));
            at.and_then(|at| {
                arg[at + 1..]
                    .chars()
                    .next()
                    .map(|letter| (letter, &arg[at + 2..]))
            })
        };
        let Some((letter, value)) = option else {
            if arg.starts_with('-') || mem::replace(&mut pattern, true) {
                files.push(arg);
            }
            continue;
        };
        let value = if value.is_empty() {
            args.next().unwrap_or_default()
        } else {
            value
        };
        pattern |= matches!(letter, 'e' | 'f');
        // Any other value is a number or a pattern.
        if letter == 'f' {
            files.push(value);
        }
    }
    files
}

/// The shells and interpreters that `ran` starts, as `timeout 5 bash -c …` does: [`DEEPEST`] at most.
fn handed_on(ran: &Ran) -> Vec<Ran> {
    let program = |at: usize| ran.args[at].rsplit('/').next().unwrap_or_default();
    let runs =
        |at: &usize| is_interpreter(program(*at)) || SHELLS.contains(&program(*at));
    (0..ran.args.len())
        .filter(runs)
        .take(DEEPEST)
        .map(|at| started_at(ran, at))
        .collect()
}

/// The command that `ran` starts, whose program is its argument `at`.
fn started_at(ran: &Ran, at: usize) -> Ran {
    Ran {
        set: Vec::new(),
        program: ran.args[at]
            .rsplit('/')
            .next()
            .unwrap_or_default()
            .to_owned(),
        spelled: ran.args[at].clone(),
        args: ran.args[at + 1..].to_vec(),
        into: Vec::new(),
        from: Vec::new(),
        then: Then::Other,
        leads: false,
    }
}

/// The words that the lists of `word` make, as `a/b` and `a/c` of `a/{b,c}`: [`MOST`] at most, and no more than
/// [`LISTED`] together.
fn braced(word: &str) -> Vec<String> {
    let most = MOST.min(LISTED / word.len().max(1));
    if most < 2 {
        return vec![word.to_owned()];
    }
    let mut open = vec![word.to_owned()];
    let mut whole = Vec::new();
    while let Some(word) = open.pop() {
        match List::of(&word) {
            Some(List {
                before,
                items,
                after,
            }) if open.len() + whole.len() + items.len() <= most => {
                open.extend(items.iter().map(|item| format!("{before}{item}{after}")));
            }
            _ => whole.push(word),
        }
    }
    whole
}

/// The first `{…,…}` of a word.
struct List<'w> {
    before: &'w str,
    items: Vec<&'w str>,
    after: &'w str,
}

impl List<'_> {
    fn of(word: &str) -> Option<List<'_>> {
        word.match_indices('{').find_map(|(open, _)| {
            let mut depth = 0;
            let mut items = Vec::new();
            let mut start = open + 1;
            for (at, c) in word[open..].char_indices().map(|(at, c)| (open + at, c)) {
                match c {
                    '{' => depth += 1,
                    ',' if depth == 1 => {
                        items.push(&word[start..at]);
                        start = at + 1;
                    }
                    '}' if depth == 1 => {
                        items.push(&word[start..at]);
                        let (before, after) = (&word[..open], &word[at + 1..]);
                        return (items.len() > 1).then_some(List {
                            before,
                            items,
                            after,
                        });
                    }
                    '}' => depth -= 1,
                    _ => {}
                }
            }
            None
        })
    }
}

/// A line that a text runs inside its words.
pub(crate) struct Inner<'t> {
    pub(crate) line: &'t str,
    /// Whether what it prints is read as a file, as in `sort <(ls)` and zsh's `sort =(ls)`: names only for a command that takes names.
    as_file: bool,
    /// Whether it stands in quotes, backticks or a heredoc, where the look reads no command in its place.
    hidden: bool,
}

/// A text whose `$(…)`, `<(…)`, `=(…)` and backticks the shell runs.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Text {
    /// A command line: in single quotes nothing runs.
    Line,
    /// A heredoc's text, where quotes are characters.
    Heredoc,
}

/// What a character of a text stands in.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Within {
    Single,
    Double,
    /// `(…)`.
    Group,
    /// `$(…)`, and where its commands start.
    Dollar(usize),
    /// Backticks, and where their commands start.
    Ticks(usize),
    /// `<(…)` or `=(…)`, and where its commands start.
    File(usize),
}

impl Text {
    /// The commands `text` runs inside its words, each with those inside it. One that stays open runs to the end.
    pub(crate) fn inner(self, text: &str) -> Vec<Inner<'_>> {
        let mut found = Vec::new();
        let mut within: Vec<Within> = Vec::new();
        let runs = |w: &Within| {
            matches!(w, Within::Dollar(_) | Within::Ticks(_) | Within::File(_))
        };
        let outermost = |within: &[Within]| !within.iter().any(runs);
        let hidden = |within: &[Within]| {
            let quoted = |w: &Within| matches!(w, Within::Double | Within::Ticks(_));
            self == Text::Heredoc || within.iter().any(quoted)
        };
        let mut chars = text.char_indices().peekable();
        while let Some((at, c)) = chars.next() {
            let last = within.last().copied();
            let quotes = self == Text::Line || !outermost(&within);
            match (last, c) {
                (Some(Within::Single), '\'') => {
                    within.pop();
                }
                (Some(Within::Single), _) => {}
                (_, '\\') => {
                    chars.next();
                }
                (Some(Within::Double), '"') => {
                    within.pop();
                }
                (_, '"') if quotes => within.push(Within::Double),
                (last, '\'') if quotes && last != Some(Within::Double) => {
                    within.push(Within::Single)
                }
                (_, '$') if chars.next_if(|(_, next)| *next == '(').is_some() => {
                    within.push(Within::Dollar(at + 2))
                }
                (last, '<' | '=')
                    if quotes
                        && last != Some(Within::Double)
                        // `a=(…)` sets a list.
                        && (c == '<' || text[..at].chars().next_back().is_none_or(char::is_whitespace))
                        && chars.next_if(|(_, next)| *next == '(').is_some() =>
                {
                    within.push(Within::File(at + 2));
                }
                (Some(Within::Ticks(start)), '`') => {
                    within.pop();
                    if outermost(&within) {
                        found.push(Inner {
                            line: &text[start..at],
                            as_file: false,
                            hidden: true,
                        });
                    }
                }
                (_, '`') => within.push(Within::Ticks(at + 1)),
                (Some(Within::Dollar(start)), ')') => {
                    within.pop();
                    if outermost(&within) {
                        found.push(Inner {
                            line: &text[start..at],
                            as_file: false,
                            hidden: hidden(&within),
                        });
                    }
                }
                (Some(Within::File(start)), ')') => {
                    within.pop();
                    if outermost(&within) {
                        found.push(Inner {
                            line: &text[start..at],
                            as_file: true,
                            hidden: hidden(&within),
                        });
                    }
                }
                (Some(Within::Dollar(_) | Within::File(_) | Within::Group), '(') => {
                    within.push(Within::Group)
                }
                (Some(Within::Group), ')') => {
                    within.pop();
                }
                _ => {}
            }
        }
        // Nor does the look read one that stays open in its place.
        let open = within.into_iter().find_map(|w| {
            let (start, as_file) = match w {
                Within::Dollar(start) | Within::Ticks(start) => (start, false),
                Within::File(start) => (start, true),
                _ => return None,
            };
            Some(Inner {
                line: &text[start..],
                as_file,
                hidden: true,
            })
        });
        found.extend(open);
        found
    }
}
