//! `co-intents`: runs the checks of a file over a folder of facts.

use std::{
    env,
    error::Error,
    ffi::OsString,
    fs,
    io::{
        self,
        Write as _,
    },
    path::Path,
    process::ExitCode,
};

use co_intents::{
    Check,
    CrateFacts,
    Groups,
    Outcome,
    Program,
    Shown,
};

const USAGE: &str = "\
co-intents [--yes] [--open] [--not-read] [--groups <list>] <folder of facts> <file of checks>

Prints for each check the places that it is about and where it does not hold, or is not known, and why.
  --yes       also those at which it holds; a check without `must` lists all its places
  --open      all that are not known, or hang on one call, in the place of the first ones
  --not-read  behind the answers all code that the facts do not tell of
  --groups    the file with the groups whose names the checks may use
`no unless` and `yes unless` say what the code that is named comes to, and the first call on the way that names no function
and may do the step all the same: whoever looks at that call knows. Neither counts as a no or a yes.
It ends with 0 where all hold, or a check without `must` has a place; with 1 where one does not hold; with 2 where the facts or the checks cannot be read, there
is no check, one names something that the code has not, or the time was over before one was finished; and with 3 where
none fails and something is not known, a check has no place, or code that serves and holds a name of it was not read. A
word that several functions are called is only told there: it changes no end.
";

/// What is asked for beside the folder and the file.
#[derive(Default)]
struct Options {
    shown: Shown,
    not_read: bool,
    /// The file with the groups.
    groups: Option<OsString>,
}

fn main() -> ExitCode {
    let mut options = Options::default();
    let mut files = Vec::new();
    let mut words = env::args_os().skip(1);
    while let Some(word) = words.next() {
        match word.to_str() {
            Some("--yes") => options.shown.yes = true,
            Some("--open") => options.shown.open = true,
            Some("--not-read") => options.not_read = true,
            Some("--groups") => match words.next() {
                Some(list) => options.groups = Some(list),
                None => return usage(),
            },
            _ => files.push(word),
        }
    }
    let [facts, checks] = files.as_slice() else {
        return usage();
    };
    answer(facts, checks, &options).unwrap_or_else(|why| {
        io::stderr().write_all(format!("{why}\n").as_bytes()).ok();
        ExitCode::from(2)
    })
}

fn usage() -> ExitCode {
    // Standard error may be closed; the exit code still tells the end.
    io::stderr().write_all(USAGE.as_bytes()).ok();
    ExitCode::from(2)
}

fn read(file: &OsString) -> Result<String, String> {
    fs::read_to_string(file).map_err(|why| format!("{}: {why}", file.display()))
}

fn answer(
    facts: &OsString,
    file: &OsString,
    options: &Options,
) -> Result<ExitCode, Box<dyn Error>> {
    let groups = match &options.groups {
        Some(list) => Groups::read(&read(list)?)
            .map_err(|misread| format!("{}: {misread}", list.display()))?,
        None => Groups::default(),
    };
    let checks = Check::read_with(&read(file)?, &groups)?;
    if checks.is_empty() {
        return Err(format!("{} holds no check", file.display()).into());
    }
    let facts = CrateFacts::read(Path::new(facts))?;
    let program = Program::new(&facts);
    let mut codes = Vec::new();
    let mut out = io::stdout().lock();
    for check in checks {
        match check.run(&program) {
            Ok(answer) => {
                codes.push(answer.outcome().code());
                writeln!(out, "{}", answer.told(options.shown))?;
            }
            Err(why) => {
                codes.push(Outcome::NOT_ASKED);
                writeln!(out, "does not run, {why}\n")?;
            }
        }
    }
    if options.not_read {
        for one in program.unread() {
            writeln!(out, "not read: {one}, {}", one.why)?;
        }
    }
    Ok(ExitCode::from(Outcome::code_of_all(&codes)))
}
