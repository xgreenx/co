//! `co-callers <scip> <commit> <index>`: makes the index of a commit of the clone it stands in, out of what an indexer
//! such as rust-analyzer wrote of it.
//!
//! `co-callers scripts <commit> <settings>`: writes the settings by which scip-typescript reads every script of a commit, in
//! place of those that the repository's `tsconfig.json` names. The file belongs at the top of the clone, which is where
//! `scip-typescript index <settings>` is then started.
//!
//! `co-callers compile <folder> <commit> <index>`: makes it out of the calls that the compiler lists. The folder keeps the
//! build for the next commit. As cargo's `RUSTC_WORKSPACE_WRAPPER` it compiles a crate and lists its calls.

use co_callers::{
    Build,
    Files,
    Index,
    Project,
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
        [word, commit, settings] if word == "scripts" => scripts(commit, settings),
        [scip, commit, index] => make(scip, commit, index),
        [word, folder, commit, index] if word == "compile" => {
            compiled(folder, commit, index)
        }
        _ => Err(Refusal::new(
            "co-callers <scip> <commit> <index>, co-callers scripts <commit> <settings>, or co-callers compile <folder> <commit> \
             <index>",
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

/// Writes the settings to `settings` by which an indexer reads every script of `commit`.
fn scripts(commit: &str, settings: &str) -> Result<(), Refusal> {
    let commit: Sha = commit
        .parse()
        .map_err(|error| Refusal::new(format!("{commit}: {error}")))?;
    let files = Files {
        clone: Path::new("."),
        commit: &commit,
        runner: &System::default(),
    };
    let project = Project::of(&files).map_err(|error| Refusal::new(error.to_string()))?;
    let refused = |error: io::Error| Refusal::new(format!("{settings}: {error}"));
    let text = serde_json::to_vec(&project).map_err(|error| refused(error.into()))?;
    fs::write(settings, text).map_err(refused)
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
