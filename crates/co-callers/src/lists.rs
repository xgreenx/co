//! The list of a crate's own functions and whom each calls, as the compiler sees them: the program stands before the
//! compiler (`RUSTC_WORKSPACE_WRAPPER`) and has it write down each function as it first lowers it.
//!
//! A list begins with `<form>\t<crate>\t<the compiler's commit>`. Then comes `F\t<function>\t<file>:<line>` for each
//! function, and `V\t<name>\t<file>:<line>` for each constant and static. Below it stand `T\t<type>\t<file>:<line>` for
//! each type that it holds, written or not, and `C\t<name>\t<file>:<line>` for each function, constant and static that it
//! names. A constant in a pattern is in no list: the compiler has put its value there.

use std::{
    borrow::Cow,
    collections::{
        BTreeMap,
        BTreeSet,
    },
    env,
    ffi::{
        OsStr,
        OsString,
    },
    fs,
    io::{
        self,
        Write as _,
    },
    path::{
        Path,
        PathBuf,
    },
    process::{
        self,
        ExitCode,
        ExitStatus,
    },
};

use co_core::Replace as _;

/// The number of the form above, raised with each change of it.
pub const FORM: u32 = 2;
/// The commit of the compiler whose way of writing functions the tests here have read.
pub const TRIED: &str = "20ddd01716a87c0fcf06ae4752d85a4abc15bcdf";
/// The folder that the lists go into.
pub const FOLDER: &str = "CO_CALLERS_LISTS";
/// The commit of the compiler, which each list names.
pub const COMPILER: &str = "CO_CALLERS_COMPILER";
/// The end of a list's name, after its crate's name and cargo's mark for it.
pub const ENDING: &str = ".calls";

/// The crates of the standard library, of whose own functions a list names [`STARTS`] alone.
pub(crate) const STANDARD: [&str; 3] = ["std", "core", "alloc"];
/// Starts a thread, at which a part of a program begins.
const STARTS: &str = "std::thread::spawn";
/// Has the compiler write each function as it first lowers it, with the place of each name and names in full.
const DUMP: [&str; 4] = [
    "-Zdump-mir=built",
    "-Zdump-mir-exclude-pass-number",
    "-Zmir-include-spans=on",
    "-Ztrim-diagnostic-paths=no",
];

/// Why a crate got no list.
#[derive(Debug, thiserror::Error)]
pub enum ListError {
    /// The incremental mode looks at changed functions alone, so the others would be in no list.
    #[error("the lists of calls need every function: set CARGO_INCREMENTAL=0")]
    Incremental,
    /// It was not told where to.
    #[error("{0} names nothing")]
    Unset(&'static str),
    /// There is no compiler to call.
    #[error("no compiler is named")]
    NoCompiler,
    /// A file or the compiler did not answer.
    #[error("{}: {source}", path.display())]
    Io {
        /// Which.
        path: PathBuf,
        /// Why.
        source: io::Error,
    },
}

/// Of a path, the error that names it.
fn at(path: &Path) -> impl FnOnce(io::Error) -> ListError + '_ {
    move |source| ListError::Io {
        path: path.to_owned(),
        source,
    }
}

/// One call of the compiler, as cargo hands it to its wrapper: the compiler, then its arguments.
#[derive(Debug)]
pub struct Compile {
    compiler: PathBuf,
    args: Vec<OsString>,
}

impl Compile {
    /// Of the words after the wrapper's own name.
    pub fn of(words: Vec<OsString>) -> Result<Compile, ListError> {
        let mut words = words.into_iter();
        let compiler = words.next().ok_or(ListError::NoCompiler)?.into();
        Ok(Compile {
            compiler,
            args: words.collect(),
        })
    }

    /// Compiles where cargo called this program in the compiler's place, and gives the compiler's own end; none where
    /// somebody else called it.
    pub fn asked() -> Option<ExitCode> {
        env::var_os(FOLDER)?;
        let ended =
            Compile::of(env::args_os().skip(1).collect()).and_then(|call| call.run());
        Some(match ended {
            Ok(status) if status.success() => ExitCode::SUCCESS,
            Ok(status) => ExitCode::from(
                status
                    .code()
                    .and_then(|code| u8::try_from(code).ok())
                    .unwrap_or(1),
            ),
            Err(error) => {
                // Standard error may be closed; cargo reads the exit code.
                writeln!(io::stderr(), "the list of calls: {error}").ok();
                ExitCode::FAILURE
            }
        })
    }

    /// Compiles, and leaves the list of the crate where it compiled. A call that builds no crate, by which cargo asks for
    /// the compiler's own settings, goes through as it is.
    pub fn run(&self) -> Result<ExitStatus, ListError> {
        let Some(name) = self.crate_name() else {
            return self.command().status().map_err(at(&self.compiler));
        };
        if self
            .options()
            .any(|option| option.starts_with("incremental"))
        {
            return Err(ListError::Incremental);
        }
        let set = |name| env::var_os(name).ok_or(ListError::Unset(name));
        let (folder, compiler) = (PathBuf::from(set(FOLDER)?), set(COMPILER)?);
        let mark = self
            .options()
            .find_map(|option| option.strip_prefix("extra-filename="));
        let list = folder.join(format!("{name}{}{ENDING}", mark.unwrap_or_default()));
        let dump = list.with_extension(format!("{}.mir", process::id()));
        fs::create_dir_all(&dump).map_err(at(&dump))?;
        let mut command = self.command();
        // The options above are the compiler's own, which it takes from a stable toolchain with this alone.
        command.env("RUSTC_BOOTSTRAP", "1").args(DUMP);
        command.arg(format!("-Zdump-mir-dir={}", dump.display()));
        let status = command.status().map_err(at(&self.compiler))?;
        if status.success() {
            let text = Dump(&dump).list(name, &compiler.to_string_lossy())?;
            list.replace_with(text.as_bytes()).map_err(at(&list))?;
        }
        fs::remove_dir_all(&dump).map_err(at(&dump))?;
        Ok(status)
    }

    fn command(&self) -> process::Command {
        let mut command = process::Command::new(&self.compiler);
        command.args(&self.args);
        command
    }

    /// The crate it builds; none where it asks the compiler something.
    fn crate_name(&self) -> Option<&str> {
        let mut words = self
            .args
            .iter()
            .map(OsString::as_os_str)
            .filter_map(OsStr::to_str);
        words.find(|word| *word == "--crate-name")?;
        words.next().filter(|name| *name != "___")
    }

    /// The options of code generation, written `-C <option>` or `-C<option>`.
    fn options(&self) -> impl Iterator<Item = &str> {
        let words = self.args.iter().filter_map(|word| word.to_str());
        let before = [""].into_iter().chain(words.clone());
        before.zip(words).filter_map(|(before, word)| match before {
            "-C" | "--codegen" => Some(word),
            _ => word
                .strip_prefix("-C")
                .or_else(|| word.strip_prefix("--codegen=")),
        })
    }
}

/// A folder in which the compiler wrote each function of a crate, a file each.
struct Dump<'d>(&'d Path);

impl Dump<'_> {
    /// The list of the crate `name`, in the order of its functions' names, so that equal code gives an equal list.
    fn list(&self, name: &str, compiler: &str) -> Result<String, ListError> {
        let mut functions = Vec::new();
        for entry in fs::read_dir(self.0).map_err(at(self.0))? {
            let path = entry.map_err(at(self.0))?.path();
            if path.extension().is_some_and(|ending| ending == "mir") {
                let text = fs::read_to_string(&path).map_err(at(&path))?;
                functions.extend(Lowered(&text).listed());
            }
        }
        functions.sort_unstable();
        Ok(format!(
            "{FORM}\t{name}\t{compiler}\n{}",
            functions.concat()
        ))
    }
}

/// A function, constant or static as the compiler writes it.
struct Lowered<'t>(&'t str);

impl<'t> Lowered<'t> {
    /// Its lines of the list; none for a file that holds no code.
    fn listed(&self) -> Option<String> {
        let heads = |line: &&str| {
            !line.is_empty() && !line.starts_with("//") && !line.starts_with('|')
        };
        let head = self.0.lines().find(heads)?;
        let name = Lowered::named(head)?;
        let place = self.0.lines().find_map(|line| {
            let (_, note) = line.rsplit_once("// return place in scope ")?;
            // What the compiler adds, such as the `main` of a test program, stands nowhere in the code.
            Some(line_of(note.split_once(" at ")?.1)).filter(|at| At::read(at).is_some())
        })?;
        // What it holds is told once each: a type for the whole function, a call for each line.
        let mut types = BTreeMap::new();
        let mut calls = BTreeSet::new();
        // `alloc1 (static: names::WORD, size: 16, align: 8) {` below the code that reads it, or `alloc1 (static: names::WORD)`
        // below another static.
        let statics: BTreeMap<&str, &str> = self
            .0
            .lines()
            .filter_map(|line| {
                let (memory, held) = line.split_once(" (static: ")?;
                let sized = held.split_once(", size: ").map(|(held, _)| held);
                Some((memory, sized.or_else(|| held.strip_suffix(')'))?))
            })
            .collect();
        let takes = head.split_once(name).map_or("", |(_, takes)| takes);
        types.extend(Type::all(takes).map(|name| (name, place)));
        // Code that a derive or a macro adds can have no place of its own.
        let placed = |at: &'t str| {
            Some(line_of(at))
                .filter(|at| At::read(at).is_some())
                .unwrap_or(place)
        };
        let mut span = place;
        for line in self.0.lines() {
            let line = line.trim();
            if let Some(told) = line.strip_prefix("// + ") {
                if let Some(at) = told.strip_prefix("span: ") {
                    span = placed(at);
                } else if let Some(called) = told
                    .strip_prefix("const_: ")
                    .and_then(|note| Lowered::called(note, &statics))
                {
                    calls.insert((called, span));
                }
                continue;
            }
            let Some((code, at)) = line.rsplit_once("// ").and_then(|(code, note)| {
                Some((code, placed(note.split_once(" at ")?.1)))
            }) else {
                continue;
            };
            if let Some((_, of)) = code
                .strip_prefix("let ")
                .and_then(|local| local.split_once(": "))
            {
                for name in Type::all(of) {
                    types.entry(name).or_insert(at);
                }
            } else {
                calls.extend(Constants(code).map(|name| (Cow::from(name), at)));
            }
        }
        let kind = if head.starts_with("fn ") || head.starts_with("const fn ") {
            "F"
        } else {
            "V"
        };
        let types = types.iter().map(|(name, at)| format!("T\t{name}\t{at}\n"));
        let calls = calls.iter().map(|(name, at)| format!("C\t{name}\t{at}\n"));
        Some(format!(
            "{kind}\t{name}\t{place}\n{}",
            types.chain(calls).collect::<String>()
        ))
    }

    /// The name of the code whose first line `head` is.
    fn named(head: &str) -> Option<&str> {
        let kinds = ["fn ", "const fn ", "const ", "static mut ", "static "];
        let rest = kinds
            .iter()
            .find_map(|kind| head.strip_prefix(kind))
            .unwrap_or(head);
        let end = outside(rest).find(|(at, letter)| {
            *letter == '('
                || *letter == ':'
                    && rest.get(*at..).is_some_and(|rest| rest.starts_with(": "))
        });
        rest.get(..end?.0)
    }

    /// The function or static that a constant's note tells of; none for one of the standard library but [`STARTS`]. A
    /// trait's function stays, whatever type it is called on: the trait can be the repository's own.
    fn called(note: &'t str, statics: &BTreeMap<&str, &'t str>) -> Option<Cow<'t, str>> {
        let (of, value) = note
            .strip_prefix("Const { ty: ")?
            .rsplit_once(", val: Value(")?;
        let value = value.strip_suffix(") }")?;
        if let Some((memory, _)) = value
            .strip_prefix('{')
            .and_then(|value| value.split_once(": "))
        {
            let name = statics.get(memory)?;
            return (!is_standard(name)).then_some((*name).into());
        }
        if let Some((_, held)) = value.split_once("<static(DefId(") {
            // `<crate's number>:<number> ~ <crate>[<hash>]::<path>`: the number 0 is the crate itself.
            let (number, name) = held.strip_suffix("))>")?.split_once(" ~ ")?;
            let (library, path) = name.split_once("]::")?;
            let library = library.split_once('[')?.0;
            let own = number.starts_with("0:");
            let name = if own {
                path.into()
            } else {
                Cow::from(format!("{library}::{path}"))
            };
            return (!is_standard(&name)).then_some(name);
        }
        let starts = value.split("::<").next() == Some(STARTS);
        (of.contains("fn(") && (starts || !is_standard(value))).then_some(value.into())
    }
}

/// A place in the code.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct At<'l> {
    /// The file, by its path in the repository, or from the root of the system for one of a dependency.
    pub(crate) file: &'l str,
    /// The line, from 1.
    pub(crate) line: u32,
}

impl<'l> At<'l> {
    /// The place `<file>:<line>`.
    pub(crate) fn read(place: &'l str) -> Option<At<'l>> {
        let (file, line) = place.rsplit_once(':')?;
        Some(At {
            file,
            line: line.parse().ok()?,
        })
    }
}

/// A function, constant or static in a list.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Body<'l> {
    /// Its name.
    pub(crate) name: &'l str,
    /// Whether it is a function.
    pub(crate) is_function: bool,
    /// Where what it gives back stands.
    pub(crate) at: At<'l>,
    /// The types that it holds.
    pub(crate) types: Vec<(&'l str, At<'l>)>,
    /// What it calls or reads.
    pub(crate) calls: Vec<(&'l str, At<'l>)>,
}

/// The list of one compiled crate.
#[derive(Debug)]
pub(crate) struct List<'l> {
    /// The commit of the compiler that wrote it.
    pub(crate) compiler: &'l str,
    /// What the crate holds.
    pub(crate) bodies: Vec<Body<'l>>,
}

impl<'l> List<'l> {
    /// The list that `text` holds; none where it is of another form.
    pub(crate) fn read(text: &'l str) -> Option<List<'l>> {
        let mut lines = text.lines();
        let mut head = lines.next()?.split('\t');
        let form = head.next()?.parse::<u32>().ok()?;
        let compiler = head.nth(1).filter(|_| form == FORM)?;
        let mut bodies: Vec<Body<'l>> = Vec::new();
        for line in lines {
            let mut fields = line.split('\t');
            let (kind, name, at) =
                (fields.next()?, fields.next()?, At::read(fields.next()?)?);
            match (kind, bodies.last_mut()) {
                ("F" | "V", _) => bodies.push(Body {
                    name,
                    is_function: kind == "F",
                    at,
                    types: Vec::new(),
                    calls: Vec::new(),
                }),
                ("T", Some(body)) => body.types.push((name, at)),
                ("C", Some(body)) => body.calls.push((name, at)),
                _ => return None,
            }
        }
        Some(List { compiler, bodies })
    }
}

/// Whether the standard library holds `name`.
fn is_standard(name: &str) -> bool {
    name.split_once("::")
        .is_some_and(|(library, _)| STANDARD.contains(&library))
}

/// `<file>:<line>` of a place `<file>:<line>:<column>: <line>:<column>`.
pub(crate) fn line_of(place: &str) -> &str {
    let from = place.rsplit_once(": ").map_or(place, |(from, _)| from);
    from.rsplit_once(':').map_or(from, |(line, _)| line)
}

/// The letters of `text` that stand in no brackets `<>` or `{}`, each with its place.
fn outside(text: &str) -> impl Iterator<Item = (usize, char)> {
    let mut depth = 0_u32;
    text.char_indices().filter(move |(_, letter)| {
        match letter {
            '<' | '{' => depth += 1,
            '>' | '}' => depth = depth.saturating_sub(1),
            _ => {}
        }
        depth == 0
    })
}

/// The types that a type is made of.
struct Type;

impl Type {
    /// What stands in a type and is none that a crate defines.
    const WORDS: [&str; 26] = [
        "as", "bool", "char", "const", "dyn", "f32", "f64", "fn", "for", "i8", "i16",
        "i32", "i64", "i128", "impl", "isize", "mut", "str", "u8", "u16", "u32", "u64",
        "u128", "unsafe", "usize", "extern",
    ];

    /// Each path in `text`, but those of the standard library. What stands in `{}` is a closure or a function's name.
    fn all(text: &str) -> impl Iterator<Item = &str> {
        let mut depth = 0_u32;
        let words = text.split(move |letter: char| {
            match letter {
                '{' => depth += 1,
                '}' => depth = depth.saturating_sub(1),
                _ => {}
            }
            depth > 0 || !(letter.is_alphanumeric() || matches!(letter, '_' | ':' | '\''))
        });
        words.map(|word| word.trim_end_matches(':')).filter(|word| {
            word.starts_with(|first: char| first.is_alphabetic())
                && !Type::WORDS.contains(word)
                && !is_standard(word)
        })
    }
}

/// The constants with a name that a line of code reads, but those of the standard library. A static has a note of its own.
struct Constants<'t>(&'t str);

impl<'t> Iterator for Constants<'t> {
    type Item = &'t str;

    fn next(&mut self) -> Option<&'t str> {
        loop {
            let (before, rest) = self.0.split_once("const ")?;
            let quote = before.find('"').map(|at| before.split_at(at).1);
            if let Some(quoted) = quote.and_then(|quoted| quoted.strip_prefix('"')) {
                // A text can hold the word too: go on behind its end.
                let from = self.0.len() - rest.len() - "const ".len() - quoted.len();
                self.0 = after_text(self.0.get(from..)?);
                continue;
            }
            self.0 = rest;
            let end = outside(rest)
                .find(|(_, letter)| matches!(letter, ',' | ')' | ';' | ' ' | ']'));
            let name = end.map_or(rest, |(at, _)| rest.get(..at).unwrap_or(rest));
            let begins = name.starts_with(|first: char| {
                first.is_alphabetic() || matches!(first, '_' | '<')
            });
            if begins
                && !name.contains('"')
                && !matches!(name, "true" | "false")
                && !name.starts_with("<static(")
                && !is_standard(name)
            {
                return Some(name);
            }
        }
    }
}

/// What follows the end of a quoted text, which `text` begins inside of.
fn after_text(text: &str) -> &str {
    let mut escaped = false;
    let end = text.char_indices().find(|(_, letter)| {
        let ends = *letter == '"' && !escaped;
        escaped = *letter == '\\' && !escaped;
        ends
    });
    end.and_then(|(at, _)| text.get(at + 1..))
        .unwrap_or_default()
}
