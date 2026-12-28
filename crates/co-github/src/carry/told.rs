//! The comparisons that git made in a copy, kept in the copy's own folder: a daemon that starts reads them there. They go
//! with the copy, and they are trusted as its objects are: whoever can write the one can write the other.

use std::{
    fs::{
        self,
        File,
    },
    io,
    path::{
        Path,
        PathBuf,
    },
    sync::OnceLock,
    time::SystemTime,
};

use co_core::{
    IfThere as _,
    Replace as _,
    Repo,
    Sha,
};
use co_sys::OwnFolder as _;
use serde::{
    Deserialize,
    Serialize,
};
use sha2::{
    Digest as _,
    Sha256,
};

use crate::github::{
    process::{
        Run as _,
        Tool,
    },
    pull_request::Compare,
};

/// The folder of a copy that holds them.
const FOLDER: &str = "told";
/// How many bytes those of one copy hold at most: whoever writes a change says how long its patches are. After a reformat
/// of a whole repository each open request has a pair or two of 11 MiB, and a pair that has no room is asked of git at
/// each look.
const MOST: u64 = 256 << 20;
/// The code that has git compare, reads what it prints and gives the answer its shape.
const MAKERS: [&str; 5] = [
    include_str!("../github/mirror.rs"),
    include_str!("../../../co-core/src/ancestry.rs"),
    include_str!("../github/process.rs"),
    include_str!("../github/copied.rs"),
    include_str!("../github/pull_request.rs"),
];

/// Where the comparisons of each copy are kept.
#[derive(Debug)]
pub(crate) struct ToldFiles {
    /// The git that makes them; none for the one on the search path.
    git: Option<PathBuf>,
    /// The name of their folder, a digest of what makes them: that of another git or of other code is not read.
    made_by: OnceLock<Option<String>>,
    most: u64,
}

/// One of them, with what it answers.
#[derive(Deserialize)]
struct Told {
    repo: Repo,
    base: Sha,
    head: Sha,
    compare: Compare,
}

/// The same, to be written.
#[derive(Serialize)]
struct Telling<'t> {
    repo: &'t Repo,
    base: &'t Sha,
    head: &'t Sha,
    compare: &'t Compare,
}

impl ToldFiles {
    /// Those that the git at hand makes.
    pub(crate) fn new() -> ToldFiles {
        ToldFiles {
            git: None,
            made_by: OnceLock::new(),
            most: MOST,
        }
    }

    /// The same, of at most `most` bytes for each copy.
    #[cfg(feature = "test-helpers")]
    pub(crate) fn holding(self, most: u64) -> ToldFiles {
        ToldFiles { most, ..self }
    }

    /// The same, made by `git`.
    #[cfg(feature = "test-helpers")]
    pub(crate) fn made_with(self, git: &Path) -> ToldFiles {
        ToldFiles {
            git: Some(git.to_owned()),
            ..self
        }
    }

    /// The comparison of `pair` in `repo` that the copy in `git_dir` keeps; none where it keeps none that reads.
    pub(crate) fn read(
        &self,
        git_dir: &Path,
        repo: &Repo,
        pair: (&Sha, &Sha),
    ) -> Option<Compare> {
        let path = self.path(git_dir, pair)?;
        let text = fs::read(&path).ok()?;
        let told: Told = serde_json::from_slice(&text)
            .inspect_err(|error| tracing::warn!(%error, path = %path.display(), "co_github::carry::told::ToldFiles::read: git is asked again for a comparison that does not read"))
            .ok()?;
        // Those asked for longest ago go first.
        let asked = File::options().write(true).open(&path);
        if let Err(error) = asked.and_then(|file| file.set_modified(SystemTime::now())) {
            tracing::warn!(%error, path = %path.display(), "co_github::carry::told::ToldFiles::read: a comparison keeps its old time");
        }
        let same = told.repo == *repo && (&told.base, &told.head) == pair;
        same.then_some(told.compare)
    }

    /// Keeps `compare` as what the copy in `git_dir` tells of `pair` in `repo`. A copy that can't keep it is asked again
    /// after the next start.
    pub(crate) fn keep(
        &self,
        git_dir: &Path,
        repo: &Repo,
        pair: (&Sha, &Sha),
        compare: &Compare,
    ) {
        let Some(path) = self.path(git_dir, pair) else {
            return;
        };
        let (base, head) = pair;
        let telling = Telling {
            repo,
            base,
            head,
            compare,
        };
        let kept = serde_json::to_vec(&telling)
            .map_err(io::Error::from)
            .and_then(|text| self.write(&path, &text));
        if let Err(error) = kept {
            tracing::warn!(%error, path = %path.display(), "co_github::carry::told::ToldFiles::keep: a comparison is not kept");
        }
    }

    fn write(&self, path: &Path, text: &[u8]) -> io::Result<()> {
        let Some(folder) = path.parent() else {
            return Ok(());
        };
        let first = !folder.exists();
        folder.make_own()?;
        path.replace_with(text)?;
        if first && let Some(all) = folder.parent() {
            // Something else made the others. `all` stays: a comparison made meanwhile stands in it.
            for other in fs::read_dir(all)? {
                let other = other?.path();
                if other != folder {
                    fs::remove_dir_all(&other).if_there()?;
                }
            }
        }
        self.trim(folder)
    }

    /// Lets go of those in `folder` that were asked for longest ago, until the rest hold no more than they may.
    fn trim(&self, folder: &Path) -> io::Result<()> {
        let mut files = Vec::new();
        for entry in fs::read_dir(folder)? {
            let path = entry?.path();
            let Some(about) = fs::metadata(&path).if_there()? else {
                continue;
            };
            files.push((about.modified()?, about.len(), path));
        }
        let mut held: u64 = files.iter().map(|(_, bytes, _)| bytes).sum();
        files.sort_unstable();
        for (_, bytes, path) in files {
            if held <= self.most {
                break;
            }
            fs::remove_file(&path).if_there()?;
            held -= bytes;
        }
        Ok(())
    }

    /// The file for `pair` of the copy in `git_dir`; none where git does not tell its version.
    fn path(&self, git_dir: &Path, (base, head): (&Sha, &Sha)) -> Option<PathBuf> {
        let made_by = self.made_by.get_or_init(|| {
            let git = self.git.as_ref().map_or_else(Tool::own_git, Tool::new);
            let version = git.command(&["--version"]).answer(&git.process);
            let version = version
                .inspect_err(|error| tracing::warn!(%error, "co_github::carry::told::ToldFiles::path: no comparison is kept on disk"))
                .ok()?;
            let mut hash = Sha256::new();
            for part in MAKERS.into_iter().chain([version.as_str()]) {
                hash.update(part.len().to_le_bytes());
                hash.update(part);
            }
            Some(hex::encode(hash.finalize()))
        });
        let folder = git_dir.join(FOLDER).join(made_by.as_ref()?);
        Some(folder.join(format!("{base}-{head}.json")))
    }
}
