//! What kinds of files a closed folder holds, by the endings of their names, and which kinds alone a search reads.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::fs;
use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::LazyLock;

use co_core::pattern;
use co_usage::shell::Ran;
use jiff::Timestamp;
use regex::{Captures, Regex};
use serde::{Deserialize, Serialize};

use super::braced;

/// More names than this in one variable are left to the shell.
const MOST_LISTED: usize = 64;
/// Text in single quotes, whose double quotes open nothing.
static SINGLE: LazyLock<Regex> = pattern!(r"'[^']*'");
/// Quoted text in which the shell runs nothing and sets nothing.
static QUOTED: LazyLock<Regex> = pattern!(r#"(?s)'[^']*'|"(?:[^"\\`$]|\\.|\$\\.|\$\{\w+\}|\$[^(\{\["\\`$])*\$?""#);
/// What may run, set or hide something in a line without its [`QUOTED`] text.
static NOT_PLAIN: LazyLock<Regex> = pattern!(
    r#"(?x) ['"\\`(!] | << | (?:^|\s)\# | \$(?:\W|$) | [\w./-]\$\w
    | (?:^|[\s;&|{])(?:(?:\w{3,}|\w*\[[^=\s]*)\+?|\w+\+)="#
);
/// What runs a command again after those behind it.
static REPEATS: LazyLock<Regex> = pattern!(r"\b(?:for|until|while)\b");
/// The start of a command whose output stands in the line.
static INNER: LazyLock<Regex> = pattern!(r"\$\(([^(]|$)");
/// A searcher that a command's output may give an option.
static GIVEN: LazyLock<Regex> = pattern!(r"\be?grep\b(?:[^;|&\n()]|>&|&>)*--include(?:[^;|&\n()]|>&|&>)*\$\(");
/// A variable that takes the names `ls -d` prints of full paths.
static LISTED: LazyLock<Regex> = pattern!(
    r"(?x) \b(?<name>\w+)=\$\(ls\ -d(?<paths>(?:\ (?:~|\$HOME)?/[\w./*+@-]+)+)
    (?:\ 2>/dev/null)?(?:\ ?\|\ ?head\ -(?:n\ ?)?\d+)?\)"
);
/// Folders that the line's start puts before the others that programs are looked for in.
static FOLDERS_FIRST: LazyLock<Regex> = pattern!(
    r#"^\s*export PATH=(?:"(?<quoted>(?:(?:\$HOME)?/[\w./+-]+:)+)\$PATH"|(?<bare>(?:(?:\$HOME)?/[\w./+-]+:)+)\$PATH)\s*(?:;|&&)"#
);
/// The operator of a heredoc whose text the shell leaves as it is.
static AS_WRITTEN: LazyLock<Regex> = pattern!(r#"<<-?\s*(?:'\w+'|"\w+")"#);
/// The words of bash and zsh that may change the shell they stand in. Any other program runs beside it.
const OWN: &str = "\
    ! - . [[ alias autoload bg bind bindkey break builtin bye case chdir command comparguments compadd compcall \
    compctl compdescribe compfiles compgen compgroups complete compopt compquote compset comptags comptry \
    compvalues continue coproc declare dirs disable disown echotc echoti emulate enable eval exec exit export fc \
    fg float foreach function functions getln getopts hash help history integer let limit local log logout \
    mapfile nocorrect noglob popd print private pushd pushln r read readarray readonly rehash repeat return \
    sched select set setopt shift shopt source suspend time trap ttyctl typeset ulimit unalias unfunction unhash \
    unlimit unset unsetopt vared zcompile zformat zle zmodload zparseopts zregexparse zstyle";

/// `line` with the names in place that `ls -d` prints into a variable, as `names` finds those of a full path on the disk.
/// All of them stand there, also where the line takes the first ones alone. Left as it is: a variable that the line sets
/// or names another way too, one of several names that stands in quotes, and any name with a sign that the shell reads,
/// such as the blank before what would be an option.
pub(crate) fn with_listed(line: &str, home: &str, names: impl Fn(&str) -> Option<Rc<[PathBuf]>>) -> String {
    let put = |found: &Captures<'_>| {
        let (all, name) = (&found[0], &found["name"]);
        let printed = || {
            let mut printed = Vec::new();
            for path in found["paths"].split_whitespace() {
                let path = path.replacen('~', home, 1).replacen("$HOME", home, 1);
                for name in names(&path)?.iter() {
                    printed.push(name.to_str().filter(|name| name.chars().all(plain_in_path))?.to_owned());
                }
            }
            (printed.len() <= MOST_LISTED).then_some(printed)
        };
        let uses = [format!("${name}"), format!("${{{name}}}")].map(|used| line.matches(&used).count());
        let named = line.split(|c: char| !c.is_ascii_alphanumeric() && c != '_');
        let once = named.filter(|word| *word == name).count() == 1 + uses.iter().sum::<usize>();
        let quoted = [Cow::Borrowed(line), SINGLE.replace_all(line, "")].iter().any(|line| {
            let uses = line.match_indices('$').filter(|(at, _)| {
                let used = line[at + 1..].trim_start_matches('{');
                used.starts_with(name)
            });
            uses.map(|(at, _)| line[..at].matches('"').count())
                .any(|before| before % 2 == 1)
        });
        match printed().filter(|printed| once && (printed.len() < 2 || !quoted)) {
            Some(printed) => format!("{name}='{}'", printed.join(" ")),
            None => all.to_owned(),
        }
    };
    LISTED.replace_all(line, put).into_owned()
}

/// Whether `c` stands in a path that no shell reads in another way.
fn plain_in_path(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '/' | '.' | '_' | '-' | '+' | '@' | ',' | ':' | '=')
}

/// `line` without a start that has programs looked for in more folders first, where none of these holds a searcher or
/// what lists names for one.
pub(crate) fn without_folders_first<'l>(line: &'l str, home: &str) -> &'l str {
    let Some(first) = FOLDERS_FIRST.captures(line) else {
        return line;
    };
    let folders = first.name("quoted").or_else(|| first.name("bare"));
    let mut folders = folders.iter().flat_map(|folders| folders.as_str().split(':'));
    let own = |folder: &str| {
        let folder = PathBuf::from(folder.replacen("$HOME", home, 1));
        ["egrep", "grep", "head", "ls"]
            .iter()
            .any(|program| fs::symlink_metadata(folder.join(program)).is_ok())
    };
    match folders.any(|folder| !folder.is_empty() && own(folder)) {
        true => line,
        false => &line[first[0].len()..],
    }
}

/// Whether each option of the searchers in `line` that keep to kinds of files stands among their arguments: neither what
/// runs before them nor the hook's own variables give them one. `filled` is the line with its variables in place,
/// but for those that hold what a command prints.
pub(crate) fn tells_all(line: &str, filled: &str) -> bool {
    let line = Ran::without_heredocs(line);
    let line = AS_WRITTEN.replace_all(&line, "");
    let text = QUOTED.replace_all(&line, "Q");
    let Some(end) = text.rfind("--include") else {
        return false;
    };
    if GIVEN.find_iter(&text).any(|found| !found.as_str().contains(" -- ")) {
        return false;
    }
    // A loop may give a variable another value each time.
    let repeats = REPEATS.is_match(&text[..end]);
    let ran = Ran::all(if repeats { &line } else { filled });
    let kept = |ran: &Ran| kept_to(ran).is_some();
    let Some(last) = ran.iter().rposition(kept) else {
        return false;
    };
    let options = ran.iter().filter(|ran| kept(ran)).flat_map(|ran| &ran.args);
    let options = options.filter(|arg| arg.starts_with("--include")).count();
    // What stands behind the last search changes nothing for it, where each option is written out.
    let apart = !repeats && text.matches("--include").count() == options;
    let text = if apart { &text[..end] } else { &text };
    let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '+' | '[' | '/' | '~');
    let harmless = |ran: &Ran| match ran.program.as_str() {
        // A short name is none that a shell or a searcher reads.
        "for" => ran.args.first().is_some_and(|name| name.len() < 3),
        "printf" => !ran.args.iter().any(|arg| arg.starts_with("-v")),
        program => ran.set.is_empty() && program.chars().all(plain) && !OWN.split(' ').any(|own| own == program),
    };
    ran[..=last].iter().all(harmless)
        && !NOT_PLAIN.is_match(&INNER.replace_all(text, "\n$1"))
        && env::var_os("GREP_OPTIONS").is_none()
}

/// The searchers whose options [`kept_to`] reads.
const READ: [&str; 2] = ["egrep", "grep"];
/// Their short options that take no value and change nothing about which files are read.
const PLAIN: &str = "EFGHILPachilnoqrsvwx";
/// Their short options that take a number.
const COUNTS: &str = "ABCm";
/// The same among the long ones.
const PLAIN_LONG: [&str; 12] = [
    "--color",
    "--count",
    "--extended-regexp",
    "--files-with-matches",
    "--fixed-strings",
    "--ignore-case",
    "--line-number",
    "--no-filename",
    "--no-messages",
    "--only-matching",
    "--recursive",
    "--word-regexp",
];

/// The most folders of one closed place whose files are told: a search looks at each of them again.
const MOST: usize = 200;

/// The endings of all files in a folder and below it.
#[derive(Serialize, Deserialize)]
pub(crate) struct Kinds {
    /// The folder and each one below it, by its way from there, with when a name in it changed last.
    folders: BTreeMap<PathBuf, Timestamp>,
    /// In small letters; empty for a name without a dot.
    endings: BTreeSet<String>,
}

impl Kinds {
    /// Those of `folder`; none where a link stands in it, where one of its folders doesn't read, or past [`MOST`].
    pub(crate) fn of(folder: &Path) -> Option<Kinds> {
        let (mut folders, mut endings) = (BTreeMap::new(), BTreeSet::new());
        let mut left = vec![PathBuf::new()];
        while let Some(within) = left.pop() {
            // Asked for first: what comes while the names are read makes it another folder.
            let changed = changed(&folder.join(&within))?;
            for file in fs::read_dir(folder.join(&within)).ok()? {
                let file = file.ok()?;
                let kind = file.file_type().ok()?;
                if kind.is_dir() {
                    left.push(within.join(file.file_name()));
                } else if !kind.is_file() {
                    return None;
                } else {
                    let name = file.file_name().to_str()?.to_lowercase();
                    endings.insert(name.rsplit_once('.').map_or("", |(_, ending)| ending).to_owned());
                }
            }
            folders.insert(within, changed);
            if folders.len() + left.len() > MOST {
                return None;
            }
        }
        Some(Kinds { folders, endings })
    }

    /// Whether `folder`, whose kinds these are, surely holds no file with one of `endings`.
    pub(crate) fn lack(&self, folder: &Path, endings: &[String]) -> bool {
        let mut folders = self.folders.iter();
        !endings.iter().any(|ending| self.endings.contains(ending))
            && folders.all(|(within, then)| changed(&folder.join(within)) == Some(*then))
    }
}

/// When a name in `folder` changed last, which nobody can set back; none where no folder stands there.
fn changed(folder: &Path) -> Option<Timestamp> {
    let stands = fs::symlink_metadata(folder).ok().filter(fs::Metadata::is_dir)?;
    Timestamp::new(stands.ctime(), i32::try_from(stands.ctime_nsec()).ok()?).ok()
}

/// The endings, in small letters, that each file has which `ran` reads: those of its `--include`s, where each is
/// written with its ending and no other option may add a file. None for any other search.
pub(crate) fn kept_to(ran: &Ran) -> Option<Vec<String>> {
    if !READ.contains(&ran.program.as_str()) || !ran.set.is_empty() {
        return None;
    }
    let mut endings = Vec::new();
    let mut args = ran.args.iter().map(String::as_str);
    while let Some(arg) = args.next() {
        if arg == "--" {
            break;
        }
        // A variable or a list in braces may hold an option.
        if arg.starts_with(['$', '`', '{']) {
            return None;
        }
        if arg.starts_with("--") {
            let (option, value) = arg
                .split_once('=')
                .map_or((arg, None), |(name, value)| (name, Some(value)));
            match option {
                "--include" => {
                    for pattern in braced(value.or_else(|| args.next())?) {
                        endings.push(ending(&pattern)?);
                    }
                }
                "--exclude-dir" | "--regexp" => _ = value.or_else(|| args.next())?,
                _ if PLAIN_LONG.contains(&option) => {}
                _ => return None,
            }
            continue;
        }
        let Some(letters) = arg.strip_prefix('-') else {
            continue;
        };
        let options = letters.trim_start_matches(|c: char| PLAIN.contains(c) || c.is_ascii_digit());
        let mut valued = options.chars();
        let Some(letter) = valued.next() else {
            continue;
        };
        let value = match valued.as_str() {
            "" => args.next()?,
            value => value,
        };
        let is_count = COUNTS.contains(letter) && value.bytes().all(|byte| byte.is_ascii_digit());
        if letter != 'e' && !is_count {
            return None;
        }
    }
    (!endings.is_empty()).then_some(endings)
}

/// The ending that `pattern` keeps to, empty for a name without a dot; none where its wildcards leave that open.
fn ending(pattern: &str) -> Option<String> {
    let plain = |text: &str, signs: &[char]| text.chars().all(|c| c.is_ascii_alphanumeric() || signs.contains(&c));
    let ending = match pattern.rsplit_once('.') {
        Some((name, ending)) if plain(name, &['.', '_', '-', '*', '?']) && !ending.is_empty() => ending,
        None if !pattern.is_empty() => "",
        _ => return None,
    };
    let whole = !ending.is_empty() || plain(pattern, &['_', '-']);
    (whole && plain(ending, &[])).then(|| ending.to_lowercase())
}
