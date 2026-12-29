//! The folders where the programs of this machine's user lie: rustup's, Foundry's, and those that the settings name beside
//! them.

use std::path::{
    Path,
    PathBuf,
};

use serde::Deserialize;

/// The start of a path below the home.
const HOME: &str = "~/";

/// The folders below the home where programs are looked for, the first one first: `program_folders` of `build/shell.toml`,
/// and rustup's and Foundry's without that line.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(try_from = "Vec<String>")]
pub struct ProgramFolders(Vec<String>);

/// A text that names no such folder.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
#[error(
    "`program_folders`: `{0}` is no folder below the home: `~/` first, then names of letters, digits and `. _ @ + -`, none \
     of them `.` or `..`"
)]
pub struct NoFolder(String);

impl Default for ProgramFolders {
    fn default() -> ProgramFolders {
        ProgramFolders([".cargo/bin", ".foundry/bin"].map(str::to_owned).into())
    }
}

impl TryFrom<Vec<String>> for ProgramFolders {
    type Error = NoFolder;

    fn try_from(texts: Vec<String>) -> Result<ProgramFolders, NoFolder> {
        let letter = |c: char| c.is_ascii_alphanumeric() || "._@+-".contains(c);
        let named =
            |name: &str| !["", ".", ".."].contains(&name) && name.chars().all(letter);
        let below = |text: String| match text.strip_prefix(HOME) {
            Some(below) if below.split('/').all(named) => Ok(below.to_owned()),
            _ => Err(NoFolder(text)),
        };
        texts
            .into_iter()
            .map(below)
            .collect::<Result<_, _>>()
            .map(ProgramFolders)
    }
}

impl ProgramFolders {
    /// Each by its path below the home.
    pub fn below_home(&self) -> impl Iterator<Item = &str> {
        self.0.iter().map(String::as_str)
    }

    /// Each in `home`.
    pub fn within(&self, home: &Path) -> impl Iterator<Item = PathBuf> {
        self.0.iter().map(|below| home.join(below))
    }

    /// Those in `home` that hold `program`.
    pub fn holding(&self, program: &str, home: &Path) -> impl Iterator<Item = PathBuf> {
        self.within(home)
            .filter(move |folder| folder.join(program).exists())
    }
}
