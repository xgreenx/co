//! Tries the `co` built beside it as other versions would before they install it: `trial <file>…`, each file the
//! `src/cmd/update/trial/gh.sh` of a version. Exits 1 where one fails, with what it asked that the version does not
//! answer.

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
        return Err(io::Error::other("name the file of a version"));
    }
    let company = Renamed::serving(&built)?;
    // Short, for the address of the daemon's socket lies below it.
    let home = tempfile::Builder::new().prefix("co").tempdir_in("/tmp")?;
    let mut code = ExitCode::SUCCESS;
    for version in versions {
        let trial = Trial {
            home: Home::at(home.path()),
            github: fs::read_to_string(&version)?,
            before: company.at("bin/co-current"),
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
