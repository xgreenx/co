//! `co-recorder run <program> <words>`: nextest's way to start a test program, and `co-recorder record <commit> <list>
//! <record>`: writes the record of all tests of nextest's list. `RAN` names the folder of what each test ran.

use co_callers::Test;
use co_core::{
    Refusal,
    Sha,
};
use co_recorder::{
    Folder,
    List,
};
use std::{
    env,
    ffi::OsString,
    fs,
    io::{
        self,
        Write as _,
    },
    os::unix::process::{
        CommandExt as _,
        ExitStatusExt as _,
    },
    process::{
        Command,
        ExitCode,
    },
};

/// The variable that names the folder.
const FOLDER: &str = "RAN";
/// The variables by which nextest names the test that a program is started for.
const TEST: [&str; 2] = ["NEXTEST_BINARY_ID", "NEXTEST_TEST_NAME"];

fn main() -> ExitCode {
    let words: Vec<OsString> = env::args_os().skip(1).collect();
    let done = match words.split_first() {
        Some((word, command)) if word == "run" => run(command),
        Some((word, rest)) if word == "record" => record(rest),
        _ => Err(Refusal::new(
            "co-recorder run <program> <words> | record <commit> <list> <record>",
        )),
    };
    done.unwrap_or_else(|refusal| {
        // Standard error may be closed; the exit code still says that it failed.
        writeln!(io::stderr(), "co-recorder: {refusal}").ok();
        ExitCode::FAILURE
    })
}

/// The folder of what each test ran.
fn folder() -> Result<Folder, Refusal> {
    let folder = env::var_os(FOLDER);
    let folder =
        folder.ok_or_else(|| Refusal::new(format!("{FOLDER} names no folder")))?;
    Ok(Folder(folder.into()))
}

fn run(command: &[OsString]) -> Result<ExitCode, Refusal> {
    let [Ok(program), Ok(name)] = TEST.map(env::var) else {
        // Asked for its list, a program runs no test.
        let (program, words) = command
            .split_first()
            .ok_or_else(|| Refusal::new("no program"))?;
        return Err(Refusal::of(Command::new(program).args(words).exec()));
    };
    let ended = folder()?.run(&Test { program, name }, command);
    let ended = ended.map_err(Refusal::of)?;
    let signal = || ended.signal().map_or(1, |signal| 128 + signal);
    let code = ended.code().unwrap_or_else(signal);
    Ok(u8::try_from(code).map_or(ExitCode::FAILURE, ExitCode::from))
}

fn record(words: &[OsString]) -> Result<ExitCode, Refusal> {
    let [commit, list, record] = words else {
        return Err(Refusal::new("co-recorder record <commit> <list> <record>"));
    };
    let commit: Sha = commit.to_string_lossy().parse().map_err(Refusal::of)?;
    let list = fs::read(list).map_err(Refusal::of)?;
    let list: List = serde_json::from_slice(&list).map_err(Refusal::of)?;
    let root = env::current_dir().map_err(Refusal::of)?;
    let made = folder()?.record(&list, commit, &root.to_string_lossy());
    let made = made.map_err(Refusal::of)?;
    let text = serde_json::to_vec(&made).map_err(Refusal::of)?;
    fs::write(record, text).map_err(Refusal::of)?;
    Ok(ExitCode::SUCCESS)
}
