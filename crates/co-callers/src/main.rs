//! `co-callers <scip> <commit> <index>`: makes the index of a commit of the clone it stands in, out of what an indexer
//! such as rust-analyzer wrote of it.

use co_callers::Index;
use co_core::{Refusal, System};
use std::env;
use std::fs;
use std::io::{self, Write as _};
use std::path::Path;
use std::process::ExitCode;

fn main() -> ExitCode {
    let made = match env::args().skip(1).collect::<Vec<_>>().as_slice() {
        [scip, commit, index] => make(scip, commit, index),
        _ => Err(Refusal::new("co-callers <scip> <commit> <index>")),
    };
    match made {
        Ok(()) => ExitCode::SUCCESS,
        Err(refusal) => {
            // Standard error may be closed; the exit code still says that there is no index.
            writeln!(io::stderr(), "co-callers: {refusal}").ok();
            ExitCode::FAILURE
        }
    }
}

/// Writes the index of `commit`, whose SCIP file is `scip`, to `index`.
fn make(scip: &str, commit: &str, index: &str) -> Result<(), Refusal> {
    let bytes = fs::read(scip).map_err(|error| Refusal::new(format!("{scip}: {error}")))?;
    let commit = commit
        .parse()
        .map_err(|error| Refusal::new(format!("{commit}: {error}")))?;
    let made = Index::of(Path::new("."), commit, &bytes, &System::default())?;
    let text = made
        .written()
        .map_err(|error| Refusal::new(format!("{index}: {error}")))?;
    fs::write(index, text).map_err(|error| Refusal::new(format!("{index}: {error}")))
}
