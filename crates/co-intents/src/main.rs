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
    Program,
    facts::Unseen,
};

const USAGE: &str = "\
co-intents <folder of facts> <file of checks>

Prints for each check the places that it is about: it holds there, it does not, or it is not known, and why.
Behind them stands the code that the facts do not tell of, each with the reason.
It ends with 0 where all hold, with 1 where one does not hold, is not known or has no place, and with 2 where the
facts or the checks cannot be read or a check names something that the code has not.
";

fn main() -> ExitCode {
    let words: Vec<_> = env::args_os().skip(1).collect();
    let [facts, checks] = words.as_slice() else {
        // Standard error may be closed; the exit code still tells the end.
        io::stderr().write_all(USAGE.as_bytes()).ok();
        return ExitCode::from(2);
    };
    answer(facts, checks).unwrap_or_else(|why| {
        io::stderr().write_all(format!("{why}\n").as_bytes()).ok();
        ExitCode::from(2)
    })
}

fn answer(facts: &OsString, checks: &OsString) -> Result<ExitCode, Box<dyn Error>> {
    let text = fs::read_to_string(checks)
        .map_err(|why| format!("{}: {why}", checks.display()))?;
    let checks = Check::read(&text)?;
    let facts = CrateFacts::read(Path::new(facts))?;
    let program = Program::new(&facts);
    let mut code = 0;
    let mut out = io::stdout().lock();
    for check in checks {
        match check.run(&program) {
            Ok(answer) => {
                let (_, not, open) = answer.counted();
                if not + open > 0 || answer.places.is_empty() {
                    code = code.max(1);
                }
                writeln!(out, "{answer}")?;
            }
            Err(why) => {
                code = 2;
                writeln!(out, "REFUSED, {why}\n")?;
            }
        }
    }
    let unseen = Unseen::of(&facts);
    writeln!(out, "not seen: {} places", unseen.len())?;
    for one in unseen {
        writeln!(out, "  {one}")?;
    }
    Ok(ExitCode::from(code))
}
