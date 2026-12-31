//! `co-trial`: tries a change as the versions that may serve would try it before they install it.

use std::{
    env,
    io::{
        self,
        Write as _,
    },
    path::Path,
    process::ExitCode,
};

use co_trial::{
    GitHub,
    Project,
    Refused,
    Tried,
};

const USAGE: &str = "\
Tries a change as the versions that may serve would try it before they install it, in any project with releases on GitHub.
Run in the project's folder, whose `trial.toml` says how; without one nothing is tried.

  co-trial versions <folder>  fetches into <folder> the file that each version brings, and writes the tag of the version
                              that went live last to <folder>.live; GITHUB_REPOSITORY names the repository
  co-trial try <folder>       runs the project's command on those files, and exits 1 where it fails

`trial.toml` has `brings`, the file's path in the project; `command`, the words that try the change, which the files
follow, the newest version's first; and, if you like, `refused`: what to do where one refuses it.
";

fn main() -> ExitCode {
    let words: Vec<_> = env::args_os().skip(1).collect();
    let (said, code) = match words.as_slice() {
        [verb, folder] if verb == "versions" => told(versions(folder.as_ref())),
        [verb, folder] if verb == "try" => told(tries(folder.as_ref())),
        _ => {
            // Standard error may be closed; the exit code still tells the end.
            io::stderr().write_all(USAGE.as_bytes()).ok();
            return ExitCode::from(2);
        }
    };
    match io::stdout().write_all(said.as_bytes()) {
        Ok(()) => code,
        Err(_) => ExitCode::FAILURE,
    }
}

/// `text` as GitHub reads it in an annotation, which is one line.
fn in_a_line(text: &str) -> String {
    text.trim_end()
        .replace('%', "%25")
        .replace('\r', "%0D")
        .replace('\n', "%0A")
}

/// The lines for the job, and its end.
fn told(ended: Result<(String, ExitCode), Refused>) -> (String, ExitCode) {
    ended.unwrap_or_else(|why| {
        let why = in_a_line(&why.to_string());
        (format!("::error::{why}\n"), ExitCode::FAILURE)
    })
}

fn untried() -> (String, ExitCode) {
    let line = "No trial.toml stands here: nothing is tried.\n";
    (line.to_owned(), ExitCode::SUCCESS)
}

fn versions(folder: &Path) -> Result<(String, ExitCode), Refused> {
    let Some(project) = Project::at(Path::new("."))? else {
        return Ok(untried());
    };
    let Ok(repository) = env::var("GITHUB_REPOSITORY") else {
        let line = "::error::GITHUB_REPOSITORY names no repository\n";
        return Ok((line.to_owned(), ExitCode::FAILURE));
    };
    let without = project.versions(&GitHub::of(repository), folder, &mut io::stderr())?;
    let brings = project.brings();
    let lines = without.iter().map(|tag| {
        format!("::warning::{tag} may serve and has no {brings}: this change is not tried as it would try it.\n")
    });
    Ok((lines.collect(), ExitCode::SUCCESS))
}

fn tries(folder: &Path) -> Result<(String, ExitCode), Refused> {
    let Some(project) = Project::at(Path::new("."))? else {
        return Ok(untried());
    };
    Ok(match project.tries(folder)? {
        Tried::Taken => (String::new(), ExitCode::SUCCESS),
        Tried::Nothing => {
            let line = "No version that may serve brings a file to try this change by.\n";
            (line.to_owned(), ExitCode::SUCCESS)
        }
        Tried::Refused(then) => {
            let why =
                format!("A version that may serve would refuse this change. {then}");
            (format!("::error::{}\n", in_a_line(&why)), ExitCode::FAILURE)
        }
    })
}
