//! `co-callers <scip> <commit> <index>`: makes the index of a commit of the clone it stands in, out of what an indexer
//! such as rust-analyzer wrote of it.
//!
//! `co-callers compile <folder> <commit> <index>`: makes it out of what the reader of each language finds. Our clippy, which
//! stands beside this program, reads Rust. The folder keeps the build for the next commit. `--fenced` before the folder does
//! it in a sandbox of macOS, `--others` too, with code of other people.
//! As cargo's `RUSTC_WORKSPACE_WRAPPER` it hands over to the clippy.

use co_callers::{
    Bounds,
    Build,
    Compiler,
    Index,
    Opened,
    Readers,
    ScriptPrograms,
    Whose,
};
use co_core::{
    Home,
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
    if let Some(error) = co_callers::hand_over() {
        // Standard error may be closed; cargo reads the exit code.
        writeln!(io::stderr(), "the clippy did not start: {error}").ok();
        return ExitCode::FAILURE;
    }
    let made = match env::args().skip(1).collect::<Vec<_>>().as_slice() {
        [scip, commit, index] => make(scip, commit, index),
        [word, folder, commit, index] if word == "compile" => {
            Whose::Ours.write_compiled(folder, commit, index)
        }
        [word, fenced, folder, commit, index]
            if word == "compile" && fenced == "--fenced" =>
        {
            Whose::Fenced(Bounds::default()).write_compiled(folder, commit, index)
        }
        [word, others, folder, commit, index]
            if word == "compile" && others == "--others" =>
        {
            Whose::Others(Bounds::default()).write_compiled(folder, commit, index)
        }
        _ => Err(Refusal::new(
            "co-callers <scip> <commit> <index>, or co-callers compile [--fenced|--others] <folder> <commit> <index>",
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

/// Writes the index of `commit`, whose SCIP file is `scip`, to `index`.
fn make(scip: &str, commit: &str, index: &str) -> Result<(), Refusal> {
    let bytes =
        fs::read(scip).map_err(|error| Refusal::new(format!("{scip}: {error}")))?;
    let commit = commit
        .parse()
        .map_err(|error| Refusal::new(format!("{commit}: {error}")))?;
    Index::of(Path::new("."), commit, &bytes, &System::default())?.write_to(index)
}

/// Code that is compiled for its index.
trait WritesCompiled {
    /// Writes the index of `commit`, compiled in `folder`, to the file `index`.
    fn write_compiled(
        self,
        folder: &str,
        commit: &str,
        index: &str,
    ) -> Result<(), Refusal>;
}

impl WritesCompiled for Whose {
    fn write_compiled(
        self,
        folder: &str,
        commit: &str,
        index: &str,
    ) -> Result<(), Refusal> {
        let refused = |error| Refusal::new(format!("{folder}: {error}"));
        fs::create_dir_all(folder).map_err(refused)?;
        let commit: Sha = commit
            .parse()
            .map_err(|error| Refusal::new(format!("{commit}: {error}")))?;
        let program = env::current_exe().map_err(refused)?;
        let compiler = Compiler::SERVES;
        let home = Home::of_env().map_err(refused)?;
        let build = Build {
            clone: Path::new("."),
            folder: &Path::new(folder).canonicalize().map_err(refused)?,
            program: &program,
            clippy: &compiler.clippy_beside(&program),
            compiler,
            typescript: &ScriptPrograms::place(home.path()),
            whose: self,
            submodules: &[],
            opened: Opened::default(),
        };
        Readers::of(build, home.path())
            .index(&commit, &System::default())?
            .write_to(index)
    }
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
