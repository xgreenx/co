//! `co-callers <scip> <commit> <index>`: makes the index of a commit of the clone it stands in, out of what an indexer
//! such as rust-analyzer wrote of it.
//!
//! `co-callers compile <folder> <commit> <index>`: makes it out of the calls that the compiler lists. The folder keeps the
//! build for the next commit. As cargo's `RUSTC_WORKSPACE_WRAPPER` it compiles a crate and lists its calls.
//!
//! `co-callers solidity <folder> <commit> <index>`: makes it out of the contracts in the folder, which has the files of the
//! commit with its submodules.

use co_callers::{
    Build,
    Contracts,
    Files,
    Index,
    lists::{
        Compile,
        FOLDER,
    },
};
use co_core::{
    Refusal,
    Sha,
    System,
};
use std::{
    env,
    fs,
    io::{
        self,
        Write as _,
    },
    path::Path,
    process::ExitCode,
};

fn main() -> ExitCode {
    if env::var_os(FOLDER).is_some() {
        return compile();
    }
    let made = match env::args().skip(1).collect::<Vec<_>>().as_slice() {
        [scip, commit, index] => make(scip, commit, index),
        [word, folder, commit, index] if word == "compile" => {
            compiled(folder, commit, index)
        }
        [word, folder, commit, index] if word == "solidity" => {
            contracts(folder, commit, index)
        }
        _ => Err(Refusal::new(
            "co-callers <scip> <commit> <index>, or co-callers compile or solidity <folder> <commit> <index>",
        )),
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

/// Compiles the crate that cargo names, and ends as the compiler does.
fn compile() -> ExitCode {
    let ended = Compile::of(env::args_os().skip(1).collect()).and_then(|call| call.run());
    match ended {
        Ok(status) if status.success() => ExitCode::SUCCESS,
        Ok(status) => ExitCode::from(
            status
                .code()
                .and_then(|code| u8::try_from(code).ok())
                .unwrap_or(1),
        ),
        Err(error) => {
            writeln!(io::stderr(), "co-callers: {error}").ok();
            ExitCode::FAILURE
        }
    }
}

/// Writes the index of `commit`, whose SCIP file is `scip`, to `index`.
fn make(scip: &str, commit: &str, index: &str) -> Result<(), Refusal> {
    let bytes =
        fs::read(scip).map_err(|error| Refusal::new(format!("{scip}: {error}")))?;
    let commit = commit
        .parse()
        .map_err(|error| Refusal::new(format!("{commit}: {error}")))?;
    Index::of(Path::new("."), commit, &bytes, &System::default())?.write_to(index)
}

/// Writes the index of `commit`, compiled in `folder`, to `index`.
fn compiled(folder: &str, commit: &str, index: &str) -> Result<(), Refusal> {
    let refused = |error| Refusal::new(format!("{folder}: {error}"));
    fs::create_dir_all(folder).map_err(refused)?;
    let commit: Sha = commit
        .parse()
        .map_err(|error| Refusal::new(format!("{commit}: {error}")))?;
    let build = Build {
        clone: Path::new("."),
        folder: &Path::new(folder).canonicalize().map_err(refused)?,
        program: &env::current_exe().map_err(refused)?,
    };
    let runner = System::default();
    let compiled = build.run(&commit, &runner)?;
    Index::of_compiled(build.clone, commit, &compiled, &runner)?.write_to(index)
}

/// Writes the index of `commit`, whose contracts stand in `folder`, to `index`.
fn contracts(folder: &str, commit: &str, index: &str) -> Result<(), Refusal> {
    let commit: Sha = commit
        .parse()
        .map_err(|error| Refusal::new(format!("{commit}: {error}")))?;
    let home = env::home_dir()
        .ok_or_else(|| Refusal::new("no home folder, which has the compilers"))?;
    let reader = Contracts {
        home: &home,
        sums: &[],
    };
    let files = Files {
        clone: Path::new(folder),
        commit: &commit,
        runner: &System::default(),
    };
    reader.read(&files).map_err(Refusal::of)?.write_to(index)
}

/// An index that goes into a file.
trait WritesTo {
    /// Writes it to the file `index`.
    fn write_to(&self, index: &str) -> Result<(), Refusal>;
}

impl WritesTo for Index {
    fn write_to(&self, index: &str) -> Result<(), Refusal> {
        let text = self
            .written()
            .map_err(|error| Refusal::new(format!("{index}: {error}")))?;
        fs::write(index, text).map_err(|error| Refusal::new(format!("{index}: {error}")))
    }
}
