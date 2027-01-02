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
    Outcome,
    Program,
    Shown,
};

const USAGE: &str = "\
co-intents [--yes] [--open] [--not-read] <folder of facts> <file of checks>

Prints for each check the places that it is about and where it does not hold, or is not known, and why.
  --yes       also those at which it holds
  --open      all that are not known, or hang on one call, in the place of the first ones
  --not-read  behind the answers all code that the facts do not tell of
`no unless` and `yes unless` say what the code that is named comes to, and the first call on the way that names no function
and may do the step all the same: whoever looks at that call knows. Neither counts as a no or a yes.
It ends with 0 where all hold; with 1 where one does not hold; with 2 where the facts or the checks cannot be read, there
is no check, one names something that the code has not, or the time was over before one was finished; and with 3 where
none fails and something is not known, a check has no place, or code that serves and holds a name of it was not read. A
word that several functions are called is only told there: it changes no end.
";

/// What is asked for beside the folder and the file.
#[derive(Default)]
struct Options {
    shown: Shown,
    not_read: bool,
}

fn main() -> ExitCode {
    let mut options = Options::default();
    let mut files = Vec::new();
    for word in env::args_os().skip(1) {
        match word.to_str() {
            Some("--yes") => options.shown.yes = true,
            Some("--open") => options.shown.open = true,
            Some("--not-read") => options.not_read = true,
            _ => files.push(word),
        }
    }
    let [facts, checks] = files.as_slice() else {
        // Standard error may be closed; the exit code still tells the end.
        io::stderr().write_all(USAGE.as_bytes()).ok();
        return ExitCode::from(2);
    };
    answer(facts, checks, &options).unwrap_or_else(|why| {
        io::stderr().write_all(format!("{why}\n").as_bytes()).ok();
        ExitCode::from(2)
    })
}

fn answer(
    facts: &OsString,
    file: &OsString,
    options: &Options,
) -> Result<ExitCode, Box<dyn Error>> {
    let text =
        fs::read_to_string(file).map_err(|why| format!("{}: {why}", file.display()))?;
    let checks = Check::read(&text)?;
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
                codes.push(match answer.outcome() {
                    Outcome::Yes => 0,
                    Outcome::No => 1,
                    Outcome::Unfinished => 2,
                    Outcome::Open => 3,
                });
                writeln!(out, "{}", answer.told(options.shown))?;
            }
            Err(why) => {
                codes.push(2);
                writeln!(out, "does not run, {why}\n")?;
            }
        }
    }
    if options.not_read {
        for one in program.unread() {
            writeln!(out, "not read: {one}, {}", one.why)?;
        }
    }
    // What could not be asked weighs most, then a no.
    let code = [2, 1, 3].into_iter().find(|code| codes.contains(code));
    Ok(ExitCode::from(code.unwrap_or(0)))
}
