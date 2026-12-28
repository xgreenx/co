//! The build folder that the other machine keeps for a branch from one run to the next.

use std::{
    fs::{
        self,
        File,
    },
    io::{
        self,
        Read as _,
        Write as _,
    },
    path::Path,
};

use co_core::{
    IfThere as _,
    Sha,
};
use serde::Serialize;
use sha2::{
    Digest as _,
    Sha256,
};

use super::{
    Git,
    Leaves,
};
use crate::{
    entry::What,
    lanes::NamedTests,
};

/// The branch of which nothing is kept: what counts before a merge is built from nothing but the machine's image.
const MAIN: &str = "main";
/// The file of a clone's git folder that holds its word: whoever can't read it names no folder of the clone.
const WORD: &str = "co-build-folder";
const RANDOM: &str = "/dev/urandom";

/// Which folder a job builds in. Two jobs share one where the first three words are the same.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Folder {
    /// The branch the clone stood on.
    pub branch: String,
    /// What is built.
    pub kind: Built,
    /// A hash of who asked, in which clone, and of a word that this clone alone holds.
    pub who: String,
    /// The branch's last commit.
    pub head: Sha,
}

/// What a run builds: cargo compiles each kind by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Built {
    /// Test programs.
    Tests,
    /// What the lints read.
    Lints,
}

impl Folder {
    /// That of `what`: none for a run of every test, of `main` or of no branch, of code that this machine may not run, and
    /// for a repository that `leaves` gives none.
    pub(crate) fn of(what: &What, leaves: &Leaves, git: &Git<'_>) -> Option<Folder> {
        let kept = what
            .repo
            .as_ref()
            .is_some_and(|repo| leaves.folders.contains(repo));
        if !kept || what.server.is_some() || what.in_turn.is_some() {
            return None;
        }
        let branch = what.branch.clone().filter(|branch| branch != MAIN)?;
        let named = |tests: NamedTests| !tests.suites.is_empty();
        let kind = match what.command.get(1).map(String::as_str) {
            Some("clippy") => Built::Lints,
            _ if NamedTests::of(&what.command).is_some_and(named) => Built::Tests,
            _ => return None,
        };
        let place = ["rev-parse", "--path-format=absolute", "--git-path", WORD];
        let place = git.read(&place).ok()?;
        let word = Folder::word(Path::new(place.trim_end()))
            .inspect_err(|error| tracing::warn!(%error, "co run: the clone has no word for its build folder"))
            .ok()?;
        let whose = format!("{}\n{}\n{word}", what.owner, what.clone.display());
        Some(Folder {
            branch,
            kind,
            who: hex::encode(Sha256::digest(whose)),
            head: what.commit.clone()?,
        })
    }

    /// The word in the file `at`, made at the first call.
    fn word(at: &Path) -> io::Result<String> {
        if let Some(word) = fs::read_to_string(at).if_there()? {
            return Ok(word);
        }
        let mut random = [0; 32];
        File::open(RANDOM)?.read_exact(&mut random)?;
        let folder = at
            .parent()
            .ok_or_else(|| io::Error::other("it lies in no folder"))?;
        let mut whole = tempfile::NamedTempFile::new_in(folder)?;
        whole.write_all(hex::encode(random).as_bytes())?;
        // Of two runs at once the first one's stays.
        match whole.persist_noclobber(at) {
            Err(error) if error.error.kind() != io::ErrorKind::AlreadyExists => {
                Err(error.error)
            }
            _ => fs::read_to_string(at),
        }
    }
}
