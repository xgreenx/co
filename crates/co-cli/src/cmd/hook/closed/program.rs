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
    | write | \bdump\s*\( | \bfile\s*= | \bstd(?:out|err)\s*=[^=] | fileio | setattr | delattr
    | rename | link | chmod | mkdir | rmdir | truncate | \btouch\b
    | \.\s*(?:copy|move)(?:_into)?\b\s*(?:$|[^\s(]|\(\s*[^\s)])"#
);
/// The function that opens a file, or a path's own; a folder of this name is none.
static OPENS: LazyLock<Regex> = pattern!(r"(?:^|[^/\w])open\b");
/// What stands behind [`OPENS`] where the file is surely opened to be read.
static TO_READ: LazyLock<Regex> = pattern!(
    r#"(?x)^\s*\( (?: [^(),"'\\\#*] | "[^"\\]*" | '[^'\\]*' | \( (?: [^()"'\\\#] | "[^"\\]*" | '[^'\\]*' | \([^()"'\\\#]*\) )* \) )*
    (?: ,\s* (?: ["']r[bt]?["'] | (?:encoding|errors|newline)\s*=\s*["'][\w-]*["'] ) \s* )* \)"#
);
/// The same behind a path's own `open`, whose first argument is the mode.
static OWN_TO_READ: LazyLock<Regex> = pattern!(r#"^\s*\(\s*(?:["']r[bt]?["']\s*)?\)"#);
/// The options that change nothing about which text is the program; `-` says that it comes on the input.
const PLAIN: [&str; 7] = ["-", "-B", "-E", "-I", "-S", "-s", "-u"];
/// The words of a redirect that keeps no output, without the number in front.
const SENT: [&str; 5] = ["", "/dev/null", ">", ">/dev/null", ">&1"];
/// What a program fills into a pattern in place of its wildcards: a text that is nothing but one.
static WILDCARD_ALONE: LazyLock<Regex> = pattern!(r#"["'][\\\[\]]*[*?][*?\\\[\]]*["']"#);
/// A call that replaces or cuts out a part of a text.
static CUTS: LazyLock<Regex> = pattern!(r"\b(?:removeprefix|removesuffix|subn?|r?split|r?partition|translate)\s*\(");
/// What stands behind [`CUTS`] where the part is surely no wildcard.
static PLAIN_PART: LazyLock<Regex> = pattern!(r#"^\s*(?:\)|[rb]?(?:"[^"*?\\]*"|'[^'*?\\]*'|["']\\[nt]["'])\s*[,)])"#);
/// A call that replaces a part of a text, or moves a path.
static REPLACES: LazyLock<Regex> = pattern!(r"\breplace\s*\(");
/// What stands behind [`REPLACES`] for a text, which takes two arguments, where the part is surely no wildcard.
static PLAIN_PAIR: LazyLock<Regex> = pattern!(r#"^\s*(?:"[^"*?\\]*"|'[^'*?\\]*'|["']\\[nt]["'])\s*,\s*[^\s)]"#);
/// An import, with all that stands behind its word.
static IMPORTS: LazyLock<Regex> = pattern!(r"(?:\bfrom\s+([\w.]+)\s+)?\bimport\b([^\n;]*)");
/// The module `os`, by itself or as another module holds it, up to the name of what is taken from it.
static OF_SYSTEM: LazyLock<Regex> = pattern!(r#"(?:^|[^/\w"'])_?os\b(?:\s*\.\s*(\w+))?"#);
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
    | \b(?:alias|coproc|eval|exec|function|source)\b | =\( | >&\s*[^\d\s-] | \bhash\b | \b(?:PATH|PYTHON\w*)=
    | (?:^|[;&|({\n]|\b(?:then|do|else)\b)\s*\.\s"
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
    /// A Python program that can do none of that, nor fill a wildcard in: a pattern in its quotes is a text.
    Reader,
}

impl Program {
    /// The program `code` that `ran` starts, in a line whose commands stand `apart`, as [`stands_apart`] tells.
    pub(crate) fn of(ran: &Ran, code: &str, apart: bool) -> Program {
        // A script, a module or another text of its own reads `code` as data, and may fill in what stands in it.
        let (options, behind) = match ran.args.iter().position(|arg| arg == "-c") {
            Some(at) if ran.args.get(at + 1).is_some_and(|text| text == code) => (&ran.args[..at], &ran.args[at + 2..]),
            _ => (ran.args.as_slice(), &[][..]),
        };
        // A redirect stands among the arguments.
        let sent = |arg: &String| SENT.contains(&arg.trim_start_matches(|c: char| c.is_ascii_digit()));
        let alone = options.iter().all(|option| PLAIN.contains(&option.as_str())) && behind.iter().all(sent);
        let kept = ran.then != Then::Pipe && ran.into.iter().all(|file| file == "/dev/null");
        match ran.program == "python3" {
            true if alone && apart && kept && Program::only_reads(code) => Program::Reader,
            true => Program::Python,
            false => Program::Any,
        }
    }

    fn only_reads(code: &str) -> bool {
        let known = |module: &str| MODULES.contains(&module.trim());
        // A module's own names may hold another module.
        let public = |names: &str| {
            !names
                .split(|c: char| !c.is_alphanumeric() && c != '_')
                .any(|name| name.starts_with('_'))
        };
        let imports = IMPORTS.captures_iter(code).all(|import| match import.get(1) {
            Some(module) => module.as_str() != "os" && known(module.as_str()) && public(&import[2]),
            None => import[2].split(',').all(known),
        });
        let beside = IMPORTS.replace_all(code, "");
        let system = OF_SYSTEM
            .captures_iter(&beside)
            .all(|of| of.get(1).is_some_and(|name| SYSTEM.contains(&name.as_str())));
        let matches = code.contains("Path") && MATCHES.is_match(code);
        let reads = OPENS.find_iter(code).all(|open| {
            // A path's own may stand behind a space or on the next line.
            let before = code[..open.end()].trim_end_matches("open");
            let own = before
                .trim_end_matches(|c: char| c.is_whitespace() || c == '\\')
                .ends_with('.');
            let to_read = if own { &OWN_TO_READ } else { &TO_READ };
            to_read.is_match(&code[open.end()..])
        });
        let pairs = REPLACES
            .find_iter(code)
            .all(|call| PLAIN_PAIR.is_match(&code[call.end()..]));
        let prepared = code.contains("compile") && CUTS.is_match(code);
        let parts = pairs && !prepared && CUTS.find_iter(code).all(|cut| PLAIN_PART.is_match(&code[cut.end()..]));
        let fills = !parts || WILDCARD_ALONE.is_match(code);
        // Python reads other forms of a letter, such as wide ones, as the letter.
        code.is_ascii() && imports && system && !fills && reads && !matches && !REACHES.is_match(code)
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
