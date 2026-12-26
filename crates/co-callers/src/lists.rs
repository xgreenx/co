//! The list of a crate's own functions and whom each calls, as the compiler sees them: the program stands before the
//! compiler (`RUSTC_WORKSPACE_WRAPPER`) and has it write down each function as it first lowers it.
//!
//! A list begins with `<form>\t<crate>\t<the compiler's commit>`. Then comes `F\t<function>\t<file>:<line>` for each
//! function, and below it `C\t<function>\t<file>:<line>` for each one that it names.

use std::env;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{self, ExitStatus};

/// The number of the form above, raised with each change of it.
pub const FORM: u32 = 1;
/// The folder that the lists go into.
pub const FOLDER: &str = "CO_CALLERS_LISTS";
/// The commit of the compiler, which each list names.
pub const COMPILER: &str = "CO_CALLERS_COMPILER";
/// The end of a list's name, after its crate's name and cargo's mark for it.
pub const ENDING: &str = ".calls";

/// The crates of the standard library, whose own functions no list names.
const STANDARD: [&str; 3] = ["std::", "core::", "alloc::"];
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

    /// Compiles, and leaves the list of the crate where it compiled. A call that builds no crate, by which cargo asks for
    /// the compiler's own settings, goes through as it is.
    pub fn run(&self) -> Result<ExitStatus, ListError> {
        let Some(name) = self.crate_name() else {
            return self.command().status().map_err(at(&self.compiler));
        };
        if self.options().any(|option| option.starts_with("incremental")) {
            return Err(ListError::Incremental);
        }
        let set = |name| env::var_os(name).ok_or(ListError::Unset(name));
        let (folder, compiler) = (PathBuf::from(set(FOLDER)?), set(COMPILER)?);
        let mark = self.options().find_map(|option| option.strip_prefix("extra-filename="));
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
            // Whoever finds a list finds it whole.
            let part = list.with_extension(format!("{}.part", process::id()));
            fs::write(&part, text).map_err(at(&part))?;
            fs::rename(&part, &list).map_err(at(&list))?;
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
        let mut words = self.args.iter().map(OsString::as_os_str).filter_map(OsStr::to_str);
        words.find(|word| *word == "--crate-name")?;
        words.next().filter(|name| *name != "___")
    }

    /// The options of code generation, written `-C <option>` or `-C<option>`.
    fn options(&self) -> impl Iterator<Item = &str> {
        let words = self.args.iter().filter_map(|word| word.to_str());
        let before = [""].into_iter().chain(words.clone());
        before.zip(words).filter_map(|(before, word)| match before {
            "-C" | "--codegen" => Some(word),
            _ => word.strip_prefix("-C").or_else(|| word.strip_prefix("--codegen=")),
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
        Ok(format!("{FORM}\t{name}\t{compiler}\n{}", functions.concat()))
    }
}

/// A function as the compiler writes it.
struct Lowered<'t>(&'t str);

impl Lowered<'_> {
    /// Its lines of the list; none for a file that holds no function.
    fn listed(&self) -> Option<String> {
        let name = self.0.lines().find_map(Lowered::named)?;
        let lines = || self.0.lines();
        let place = lines().find_map(|line| Some(line.split_once("// return place in scope 0 at ")?.1))?;
        let mut listed = format!("F\t{name}\t{}\n", Lowered::line_of(place));
        let mut span = "";
        for line in lines() {
            if let Some((_, place)) = line.split_once("// + span: ") {
                span = place;
            } else if let Some(called) = Lowered::called(line) {
                listed.push_str(&format!("C\t{called}\t{}\n", Lowered::line_of(span)));
            }
        }
        Some(listed)
    }

    /// The name of the function, constant or static whose first line `line` is.
    fn named(line: &str) -> Option<&str> {
        let kinds = ["fn ", "const fn ", "const ", "static mut ", "static "];
        let rest = kinds.iter().find_map(|kind| line.strip_prefix(kind))?;
        let mut depth = 0_u32;
        for (place, letter) in rest.char_indices() {
            match letter {
                '<' | '{' => depth += 1,
                '>' | '}' => depth = depth.saturating_sub(1),
                '(' if depth == 0 => return rest.get(..place),
                ':' if depth == 0 && rest.get(place..).is_some_and(|rest| rest.starts_with(": ")) => {
                    return rest.get(..place);
                }
                _ => {}
            }
        }
        None
    }

    /// The function that `line` tells of, where it is a constant of a function's type; none for one of the standard
    /// library. A trait's function stays, whatever type it is called on: the trait can be the repository's own.
    fn called(line: &str) -> Option<&str> {
        let (_, constant) = line.split_once("// + const_: Const { ty: ")?;
        let (of, value) = constant.trim_end().rsplit_once(", val: Value(")?;
        let value = value.strip_suffix(") }")?;
        (of.contains("fn(") && !STANDARD.iter().any(|name| value.starts_with(name))).then_some(value)
    }

    /// `<file>:<line>` of a place `<file>:<line>:<column>: <line>:<column>`.
    fn line_of(place: &str) -> &str {
        let from = place.rsplit_once(": ").map_or(place, |(from, _)| from);
        from.rsplit_once(':').map_or(from, |(line, _)| line)
    }
}
