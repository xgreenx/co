//! What a Python program, handed over as text, does with a pattern in its quotes.

use std::sync::LazyLock;

use co_core::pattern;
use co_usage::shell::{Ran, Then};
use regex::{Match, Regex};

/// The modules that neither go through folders nor start a program, but for what [`REACHES`] and [`SYSTEM`] name.
const MODULES: [&str; 26] = [
    "base64",
    "collections",
    "csv",
    "dataclasses",
    "datetime",
    "difflib",
    "functools",
    "hashlib",
    "html",
    "io",
    "itertools",
    "json",
    "math",
    "os",
    "os.path",
    "pathlib",
    "random",
    "re",
    "statistics",
    "string",
    "sys",
    "textwrap",
    "time",
    "tomllib",
    "typing",
    "unicodedata",
];
/// What `os` holds beside those that list, start or change something.
const SYSTEM: [&str; 6] = ["environ", "getcwd", "getenv", "path", "sep", "stat"];
/// What lists or matches files, runs a program or a text, reaches a module by its name's text, or writes a file.
static REACHES: LazyLock<Regex> = pattern!(
    r#"(?ix) glob | fnmatch | full_match | listdir | scandir | walk | iterdir
    | spawn | system | popen | exec | eval | subprocess | shell | \brun\s*\( | (?:^|[^.\w])compile\s*\( | breakpoint
    | getattr | globals | locals | \bvars\b | builtins | modules | importlib | pickle | marshal | ctypes | \bpty\b | runpy
    | __ | \bsys\s*\.\s*path\b
    | write | \bdump\s*\( | \bfile\s*= | rename | link_to | symlink | truncate | \btouch\b
    | [=,(\[:]\s*open\s*(?:[;,)\]\n]|$)"#
);
/// A file opened by the function.
static OPENS: LazyLock<Regex> = pattern!(r"\bopen\s*\(");
/// What stands behind [`OPENS`] where the file is surely opened to be read.
static TO_READ: LazyLock<Regex> = pattern!(
    r#"(?x)^ (?: [^(),"'\\\#] | "[^"\\]*" | '[^'\\]*' | \( (?: [^()"'\\\#] | "[^"\\]*" | '[^'\\]*' | \([^()"'\\\#]*\) )* \) )*
    (?: ,\s* (?: ["']r[bt]?["'] | (?:encoding|errors|newline)\s*=\s*["'][\w-]*["'] ) \s* )* \)"#
);
/// The same behind a path's own `open`, whose first argument is the mode.
static OWN_TO_READ: LazyLock<Regex> = pattern!(r#"^\s*(?:["']r[bt]?["']\s*)?\)"#);
/// An import, with all that stands behind its word.
static IMPORTS: LazyLock<Regex> = pattern!(r"(?:\bfrom\s+([\w.]+)\s+)?\bimport\b([^\n;]*)");
/// Something of `os`.
static OF_SYSTEM: LazyLock<Regex> = pattern!(r"\bos\s*\.\s*(\w+)");
/// The match of a path with a pattern, or of a text.
static MATCHES: LazyLock<Regex> = pattern!(r"\.\s*match\s*\(");
/// Where a call that compares or cuts a text takes its first argument, up to the quote.
static COMPARES: LazyLock<Regex> = pattern!(r#"\.(?:startswith|endswith|[lr]?strip|r?split|r?index|count)\(\s*["']$"#);
/// What stands behind the quote of an argument that is one text.
static ARGUMENT: LazyLock<Regex> = pattern!(r#"^["']\s*[,)]"#);
/// Where a line sends on what a group of its commands prints, puts it into another command, or gives a name of a
/// program another meaning.
static SENT_ON: LazyLock<Regex> = pattern!(
    r"(?x) ` | \$\( | [<>]\( | \(\s*\)\s*(?:[({\[]|if|for|while|case) | (?:[)}]|\b(?:done|fi|esac)\b)\s*(?:\||&?\d?>)
    | \b(?:alias|coproc|eval|exec|function|source)\b | \bPATH="
);

/// Whether each command of `commands`, a line without the bodies of its heredocs, keeps what it prints to itself, but for
/// what [`Ran`] tells of the one command.
pub(crate) fn stands_apart(commands: &str) -> bool {
    !SENT_ON.is_match(commands)
}

/// The text of a program.
#[derive(Clone, Copy)]
pub(crate) enum Program {
    /// What it does with a pattern is not known.
    Any,
    /// A Python program that can list, match, run or write files, or hands on what it prints.
    Python,
    /// A Python program that can do none of that: a pattern in its quotes is a text.
    Reader,
}

impl Program {
    /// The program `code` that `ran` starts, in a line whose commands stand `apart`, as [`stands_apart`] tells.
    pub(crate) fn of(ran: &Ran, code: &str, apart: bool) -> Program {
        let kept = ran.then != Then::Pipe && ran.into.iter().all(|file| file == "/dev/null");
        match ran.program == "python3" {
            true if apart && kept && Program::only_reads(code) => Program::Reader,
            true => Program::Python,
            false => Program::Any,
        }
    }

    fn only_reads(code: &str) -> bool {
        let known = |module: &str| MODULES.contains(&module.trim());
        let imports = IMPORTS.captures_iter(code).all(|import| match import.get(1) {
            Some(module) => module.as_str() != "os" && known(module.as_str()),
            None => import[2].split(',').all(known),
        });
        let system = OF_SYSTEM.captures_iter(code).all(|of| SYSTEM.contains(&&of[1]));
        let matches = code.contains("Path") && MATCHES.is_match(code);
        let reads = OPENS.find_iter(code).all(|open| {
            let own = code[..open.start()].trim_end().ends_with('.');
            let to_read = if own { &OWN_TO_READ } else { &TO_READ };
            to_read.is_match(&code[open.end()..])
        });
        imports && system && reads && !matches && !REACHES.is_match(code)
    }

    /// Whether `text`, which stands in quotes in `code`, is no pattern that the program fills in.
    pub(crate) fn only_says(self, code: &str, text: Match<'_>) -> bool {
        match self {
            Program::Any => false,
            Program::Reader => true,
            Program::Python => {
                COMPARES.is_match(&code[..text.start()])
                    && ARGUMENT.is_match(&code[text.end()..])
                    && code.matches(text.as_str()).count() == 1
            }
        }
    }
}
