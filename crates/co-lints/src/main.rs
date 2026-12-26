//! `co-lints`: names each free function of the repository it stands in that takes an object first and that the
//! repository's list doesn't name, and each file that does not read; it fails where there is one, in a job of GitHub with
//! an error at its line. `co-lints list` takes the functions that are gone out of the list, or writes the first one
//! where the file is missing.

use co_core::{
    Command,
    CommandRunner as _,
    IfThere as _,
    Refusal,
    System,
};
use co_lints::Standing;
use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    env,
    fs,
    io::{
        self,
        Write as _,
    },
    path::Path,
    process::ExitCode,
    time::Duration,
};

/// The repository's list, in its root.
const LIST: &str = Standing::FILE;
/// How long git may take to name the files.
const GIT: Duration = Duration::from_secs(60);

/// What the program is asked for.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Asked {
    Refuse,
    List,
}

/// The files that git names for `asked`.
fn named(asked: &[&str]) -> Result<BTreeSet<String>, Refusal> {
    let said = System::default()
        .run(&Command::git(asked, GIT))?
        .checked()?
        .stdout;
    let named = String::from_utf8_lossy(&said);
    Ok(named.split_terminator('\0').map(str::to_owned).collect())
}

impl Asked {
    /// Does it, and says whether the repository passes.
    fn run(self) -> Result<bool, Refusal> {
        let said = |file: &str, error: &dyn std::fmt::Display| {
            Refusal::new(format!("{file}: {error}"))
        };
        let list: Option<Standing> = match Path::new(LIST).try_exists() {
            Ok(false) => None,
            _ => {
                let text =
                    fs::read_to_string(LIST).map_err(|error| said(LIST, &error))?;
                Some(toml::from_str(&text).map_err(|error| said(LIST, &error))?)
            }
        };
        let files = named(&["ls-files", "-z", "--", "*.rs"])?;
        let mut texts = BTreeMap::new();
        for file in &files {
            // One that git knows and that is deleted here holds nothing.
            let bytes = fs::read(file)
                .if_there()
                .map_err(|error| said(file, &error))?;
            if let Some(bytes) = bytes {
                texts.insert(file.as_str(), String::from_utf8_lossy(&bytes).into_owned());
            }
        }
        let files = texts.iter().map(|(file, text)| (*file, text.as_str()));
        if self == Asked::List {
            let anew = match list {
                Some(list) => list.without_gone(files)?,
                None => Standing::first(files)?,
            };
            let text =
                toml::to_string_pretty(&anew).map_err(|error| said(LIST, &error))?;
            fs::write(LIST, text).map_err(|error| said(LIST, &error))?;
            return Ok(true);
        }
        let judged = list.unwrap_or_default().judge(files);
        let printed = match env::var_os("GITHUB_ACTIONS") {
            Some(_) => write!(io::stdout(), "{}", judged.on_github()),
            None => write!(io::stdout(), "{judged}"),
        };
        printed.map_err(|error| said("standard output", &error))?;
        Ok(judged.passes())
    }
}

fn main() -> ExitCode {
    let asked = match env::args().skip(1).collect::<Vec<_>>().as_slice() {
        [] => Ok(Asked::Refuse),
        [one] if one == "list" => Ok(Asked::List),
        _ => Err(Refusal::new("co-lints [list]")),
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
