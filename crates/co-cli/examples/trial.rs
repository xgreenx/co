//! Tries the `co` built beside it as other versions would before they install it, and exits 1 where one fails:
//!
//! - `trial <file>…`: by this build's trial, each file the `src/cmd/update/trial/gh.sh` of a version, with what it asked
//!   that the version does not answer;
//! - `trial --serving <program>`: by the trial of `program`, the version that serves, with its own steps and answers, and
//!   the words of the step that failed.

use std::{
    env,
    fs,
    io::{
        self,
        Write as _,
    },
    path::{
        Path,
        PathBuf,
    },
    process::ExitCode,
};

use co_cli::cmd::update::trial::{
    Trial,
    Tries as _,
};
use co_core::Home;
use co_fixtures::renamed::Renamed;

fn main() -> io::Result<ExitCode> {
    // `examples/trial` lies in the folder that holds `co`.
    let own = env::current_exe()?;
    let built = own
        .parent()
        .and_then(Path::parent)
        .unwrap_or(&own)
        .join("co");
    let versions: Vec<PathBuf> = env::args_os().skip(1).map(PathBuf::from).collect();
    if versions.is_empty() {
        return Err(io::Error::other(
            "name the file of a version, or `--serving` and its program",
        ));
    }
    let company = Renamed::serving(&built)?;
    // Short, for the address of the daemon's socket lies below it.
    let home = tempfile::Builder::new().prefix("co").tempdir_in("/tmp")?;
    if versions[0] == Path::new("--serving") {
        let [_, serving] = versions.as_slice() else {
            return Err(io::Error::other("`--serving` takes one program"));
        };
        company.serves(serving)?;
        let tried = company.tried_by_serving(&[], home.path())?;
        io::stdout().write_all(&tried.stdout)?;
        io::stderr().write_all(&tried.stderr)?;
        return Ok(match tried.status.success() {
            true => ExitCode::SUCCESS,
            false => ExitCode::FAILURE,
        });
    }
    let mut code = ExitCode::SUCCESS;
    for version in versions {
        let trial = Trial {
            home: Home::at(home.path()),
            github: Some(fs::read_to_string(&version)?),
            before: company.at("bin/co-current"),
            store: None,
        };
        let ended = match trial.run(&company.at("bin/co")) {
            Ok(passed) => format!("passed and {passed}"),
            Err(why) => {
                code = ExitCode::FAILURE;
                why.to_string()
            }
        };
        writeln!(io::stdout(), "{}: {ended}", version.display())?;
    }
    Ok(code)
}
