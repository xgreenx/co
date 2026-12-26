//! `co-lints`: names each free function of the repository it stands in that takes an object first and that the
//! repository's list doesn't name; it fails where there is one. `co-lints tell` names them and passes. `co-lints list`
//! writes the list anew.

use co_core::{Command, CommandRunner as _, Refusal, System};
use co_lints::Standing;
use std::collections::BTreeMap;
use std::io::{self, Write as _};
use std::path::Path;
use std::process::ExitCode;
use std::time::Duration;
use std::{env, fs};

/// The repository's list, in its root.
const LIST: &str = "free-functions.toml";
/// How long git may take to name the files.
const GIT: Duration = Duration::from_secs(60);

/// What the program is asked for.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Asked {
    Refuse,
    Tell,
    List,
}

impl Asked {
    /// Does it, and says whether the repository passes.
    fn run(self) -> Result<bool, Refusal> {
        let said = |file: &str, error: &dyn std::fmt::Display| Refusal::new(format!("{file}: {error}"));
        let list: Standing = match Path::new(LIST).try_exists() {
            Ok(false) => Standing::default(),
            _ => {
                let text = fs::read_to_string(LIST).map_err(|error| said(LIST, &error))?;
                toml::from_str(&text).map_err(|error| said(LIST, &error))?
            }
        };
        let command = Command::git(["ls-files", "-z", "--", "*.rs"], GIT);
        let named = System::default().run(&command)?.checked()?.stdout;
        let named = String::from_utf8_lossy(&named);
        let mut texts = BTreeMap::new();
        for file in named.split_terminator('\0') {
            texts.insert(file, fs::read_to_string(file).map_err(|error| said(file, &error))?);
        }
        let files = texts.iter().map(|(file, text)| (*file, text.as_str()));
        let refused = |error| Refusal::new(format!("{error}"));
        if self == Asked::List {
            let anew = list.taken_anew(files).map_err(refused)?;
            let text = toml::to_string_pretty(&anew).map_err(|error| said(LIST, &error))?;
            fs::write(LIST, text).map_err(|error| said(LIST, &error))?;
            return Ok(true);
        }
        let judged = list.judge(files).map_err(refused)?;
        write!(io::stdout(), "{judged}").map_err(|error| said("standard output", &error))?;
        Ok(self == Asked::Tell || judged.new.is_empty() && judged.gone.is_empty())
    }
}

fn main() -> ExitCode {
    let asked = match env::args().skip(1).collect::<Vec<_>>().as_slice() {
        [] => Ok(Asked::Refuse),
        [one] if one == "tell" => Ok(Asked::Tell),
        [one] if one == "list" => Ok(Asked::List),
        _ => Err(Refusal::new("co-lints [tell | list]")),
    };
    match asked.and_then(Asked::run) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(refusal) => {
            // Standard error may be closed; the exit code still says that nothing was judged.
            writeln!(io::stderr(), "co-lints: {refusal}").ok();
            ExitCode::FAILURE
        }
    }
}
