//! `co-intents`: runs the checks of a file over a folder of facts.

use std::{
    collections::BTreeMap,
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
    facts::{
        Unseen,
        Why,
    },
};

const USAGE: &str = "\
co-intents <folder of facts> <file of checks>

Prints for each check the places that it is about: it holds there, it does not, or it is not known, and why.
Behind them stands the code that the facts do not tell of, each with the reason.
It ends with 0 where all hold; with 1 where one does not hold, is not known or has no place, or where code that was not
read runs what it is about; and with 2 where the facts or the checks cannot be read, there is no check, one names
something that the code has not, or the time was over before one was finished.
";

/// How many places that were not seen for one reason are printed.
const SHOWN: usize = 3;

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

fn answer(facts: &OsString, file: &OsString) -> Result<ExitCode, Box<dyn Error>> {
    let text =
        fs::read_to_string(file).map_err(|why| format!("{}: {why}", file.display()))?;
    let checks = Check::read(&text)?;
    if checks.is_empty() {
        return Err(format!("{} holds no check", file.display()).into());
    }
    let facts = CrateFacts::read(Path::new(facts))?;
    let program = Program::new(&facts);
    let mut code = 0;
    let mut out = io::stdout().lock();
    for check in checks {
        match check.run(&program) {
            Ok(answer) => {
                let (_, not, open) = answer.counted();
                let more = answer.places.is_empty() || !answer.elsewhere.is_empty();
                if not + open > 0 || more {
                    code = code.max(1);
                }
                if !answer.finished {
                    code = 2;
                }
                writeln!(out, "{answer}")?;
            }
            Err(why) => {
                code = 2;
                writeln!(out, "REFUSED, {why}\n")?;
            }
        }
    }
    let mut unseen: BTreeMap<Why, Vec<Unseen>> = BTreeMap::new();
    for one in Unseen::of(&facts) {
        unseen.entry(one.why.clone()).or_default().push(one);
    }
    writeln!(out, "not seen:")?;
    for (why, places) in unseen {
        writeln!(out, "  {why}: {} places", places.len())?;
        for one in places.iter().take(SHOWN) {
            writeln!(out, "    {one}")?;
        }
        if let Some(more @ 1..) = places.len().checked_sub(SHOWN) {
            writeln!(out, "    and {more} more")?;
        }
    }
    Ok(ExitCode::from(code))
}
