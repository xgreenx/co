//! The compiler that reads every Rust project.

use std::{
    env,
    io,
    os::unix::process::CommandExt as _,
    path::{
        Path,
        PathBuf,
    },
    process,
};

/// A version of the compiler for which there is a clippy of ours, in `clippy/<version>`. The clippy links the compiler
/// itself, so it reads code with this version alone, whatever version the project names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Compiler {
    /// Rust 1.100.1.
    V1_100_1,
}

impl Compiler {
    /// The one that reads the projects.
    pub const SERVES: Compiler = Compiler::V1_100_1;

    /// Its number, by which rustup and the folder of its clippy name it.
    pub const fn version(self) -> &'static str {
        match self {
            Compiler::V1_100_1 => "1.100.1",
        }
    }

    /// Its clippy: the one that `CO_CLIPPY` names, else the one beside `program`.
    pub fn clippy_beside(self, program: &Path) -> PathBuf {
        let beside = || program.with_file_name(format!("co-clippy-{}", self.version()));
        env::var_os(CLIPPY).map_or_else(beside, PathBuf::from)
    }
}

/// The variable that names the clippy, by which cargo's wrapper knows whom it hands over to.
pub(crate) const CLIPPY: &str = "CO_CLIPPY";

/// Hands over to the clippy where cargo called this program in the compiler's place; none where somebody else called it.
/// The clippy links libraries of the compiler, and the system tells nobody where they are whom a program of its own
/// starts, such as its sandbox: so the last program before the clippy tells it.
pub fn hand_over() -> Option<io::Error> {
    let clippy = env::var_os(CLIPPY)?;
    let words: Vec<_> = env::args_os().skip(1).collect();
    // Cargo names the compiler first: `<toolchain>/bin/rustc`.
    let rustc = Path::new(words.first()?);
    if !rustc.ends_with("bin/rustc") {
        return None;
    }
    let root = rustc.parent().and_then(Path::parent).map(Path::to_owned);
    let search = match cfg!(target_os = "macos") {
        true => "DYLD_LIBRARY_PATH",
        false => "LD_LIBRARY_PATH",
    };
    let mut command = process::Command::new(clippy);
    command.args(words);
    if let Some(root) = root {
        command.env(search, root.join("lib")).env("SYSROOT", root);
    }
    Some(command.exec())
}
