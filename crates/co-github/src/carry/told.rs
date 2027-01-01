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
    de::DeserializeOwned,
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
    pull_request::{
        Compare,
        FileDiff,
    },
};

/// The folder of a copy that holds them.
const FOLDER: &str = "told";
/// How many bytes those of one copy hold at most: whoever writes a change says how long its patches are. After a reformat
/// of a whole repository each open request has a pair or two of 11 MiB, and a pair that has no room is asked of git at
/// each look.
const MOST: u64 = 256 << 20;
/// The least that a file takes on a disk.
const BLOCK: u64 = 4096;
/// The code that has git compare, reads what it prints and gives the answer its shape. A change of one of them has each
/// comparison made anew, so none holds what does something else too.
const MAKERS: [&str; 4] = [
    include_str!("../github/mirror/compared.rs"),
    include_str!("../../../co-core/src/ancestry.rs"),
    include_str!("../github/process.rs"),
    include_str!("../github/copied.rs"),
];

/// Where the comparisons of each copy are kept.
#[derive(Debug)]
pub(crate) struct ToldFiles {
    /// The git that makes them; none for the one on the search path.
    git: Option<PathBuf>,
    /// The name of their folder, a digest of what makes them and of the shape they are written in: that of another git, of
    /// other code or of another shape is not read.
    made_by: OnceLock<Option<String>>,
    /// Tells the shape they are written in.
    shape: fn() -> serde_json::Result<String>,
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

/// Where a head left a base that went on since.
#[derive(Deserialize, Serialize)]
struct Left {
    repo: Repo,
    base: Sha,
    head: Sha,
    start: Sha,
}

impl ToldFiles {
    /// Those that the git at hand makes.
    pub(crate) fn new() -> ToldFiles {
        ToldFiles {
            git: None,
            made_by: OnceLock::new(),
            shape: ToldFiles::shape,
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

    /// The same, written in the shape that `shape` tells.
    #[cfg(feature = "test-helpers")]
    pub(crate) fn shaped(self, shape: fn() -> serde_json::Result<String>) -> ToldFiles {
        ToldFiles { shape, ..self }
    }

    /// The comparison of `pair` in `repo` that the copy in `git_dir` keeps; none where it keeps none that reads.
    pub(crate) fn read(
        &self,
        git_dir: &Path,
        repo: &Repo,
        pair: (&Sha, &Sha),
    ) -> Option<Compare> {
        let told: Told = ToldFiles::parsed(&self.path(git_dir, pair)?)?;
        let same = told.repo == *repo && (&told.base, &told.head) == pair;
        same.then_some(told.compare)
    }

    /// Where the head of `pair` left its base in `repo`, as the copy in `git_dir` keeps it; none where it keeps nothing
    /// that reads.
    pub(crate) fn start(
        &self,
        git_dir: &Path,
        repo: &Repo,
        pair: (&Sha, &Sha),
    ) -> Option<Sha> {
        let left: Left = ToldFiles::parsed(&self.start_path(git_dir, pair)?)?;
        let same = left.repo == *repo && (&left.base, &left.head) == pair;
        same.then_some(left.start)
    }

    /// What the file at `path` holds; none where there is none that reads. Those asked for longest ago go first, so it
    /// counts as asked for now.
    fn parsed<T: DeserializeOwned>(path: &Path) -> Option<T> {
        let text = fs::read(path).ok()?;
        let told = serde_json::from_slice(&text)
            .inspect_err(|error| tracing::warn!(%error, path = %path.display(), "co_github::carry::told::ToldFiles::parsed: git is asked again for what does not read"))
            .ok()?;
        let asked = File::options().write(true).open(path);
        if let Err(error) = asked.and_then(|file| file.set_modified(SystemTime::now())) {
            tracing::warn!(%error, path = %path.display(), "co_github::carry::told::ToldFiles::parsed: a file keeps its old time");
        }
        Some(told)
    }

    /// Keeps `compare` as what the copy in `git_dir` tells of `pair` in `repo`. A copy that can't keep it is asked again
    /// after the next start. What fills the folder is trimmed here: a start takes one block, and each new head keeps a
    /// comparison.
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
        ToldFiles::put(&path, &telling);
        if let Some(folder) = path.parent()
            && let Err(error) = self.trim(folder)
        {
            tracing::warn!(%error, folder = %folder.display(), "co_github::carry::told::ToldFiles::keep: the folder of the comparisons is not trimmed");
        }
    }

    /// Keeps that the head of `pair` left its base in `repo` at `start`, unless the copy in `git_dir` does already.
    pub(crate) fn keep_start(
        &self,
        git_dir: &Path,
        repo: &Repo,
        pair: (&Sha, &Sha),
        start: &Sha,
    ) {
        if self.start(git_dir, repo, pair).as_ref() == Some(start) {
            return;
        }
        let Some(path) = self.start_path(git_dir, pair) else {
            return;
        };
        let (base, head) = pair;
        let left = Left {
            repo: repo.clone(),
            base: base.clone(),
            head: head.clone(),
            start: start.clone(),
        };
        ToldFiles::put(&path, &left);
    }

    /// Writes `told` to `path`, or logs why it is not kept.
    fn put(path: &Path, told: &impl Serialize) {
        let kept = serde_json::to_vec(told)
            .map_err(io::Error::from)
            .and_then(|text| ToldFiles::write(path, &text));
        if let Err(error) = kept {
            tracing::warn!(%error, path = %path.display(), "co_github::carry::told::ToldFiles::put: what git told is not kept");
        }
    }

    fn write(path: &Path, text: &[u8]) -> io::Result<()> {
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
        Ok(())
    }

    /// Lets go of those in `folder` that were asked for longest ago, until the rest hold no more than they may.
    fn trim(&self, folder: &Path) -> io::Result<()> {
        let mut files = Vec::new();
        for entry in fs::read_dir(folder)? {
            let path = entry?.path();
            let Some(about) = fs::metadata(&path).if_there()? else {
                continue;
            };
            let room = about.len().next_multiple_of(BLOCK);
            files.push((about.modified()?, room, path));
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

    /// The file for the comparison of `pair` of the copy in `git_dir`; none where git does not tell its version.
    fn path(&self, git_dir: &Path, (base, head): (&Sha, &Sha)) -> Option<PathBuf> {
        Some(self.folder(git_dir)?.join(format!("{base}-{head}.json")))
    }

    /// The file that tells where the head of `pair` left its base.
    fn start_path(&self, git_dir: &Path, (base, head): (&Sha, &Sha)) -> Option<PathBuf> {
        let folder = self.folder(git_dir)?;
        Some(folder.join(format!("{base}-{head}.start.json")))
    }

    /// The folder of all that is kept in the copy in `git_dir`.
    fn folder(&self, git_dir: &Path) -> Option<PathBuf> {
        let made_by = self.made_by.get_or_init(|| {
            let git = self.git.as_ref().map_or_else(Tool::own_git, Tool::new);
            let version = git.command(&["--version"]).answer(&git.process);
            let version = version
                .inspect_err(|error| tracing::warn!(%error, "co_github::carry::told::ToldFiles::folder: no comparison is kept on disk"))
                .ok()?;
            let mut hash = Sha256::new();
            let shape = (self.shape)()
                .inspect_err(|error| tracing::warn!(%error, "co_github::carry::told::ToldFiles::folder: no comparison is kept on disk"))
                .ok()?;
            for part in MAKERS.into_iter().chain([version.as_str(), &shape]) {
                hash.update(part.len().to_le_bytes());
                hash.update(part);
            }
            Some(hex::encode(hash.finalize()))
        });
        Some(git_dir.join(FOLDER).join(made_by.as_ref()?))
    }

    /// The names under which a comparison is written: one that is added, renamed or gone gives another text.
    fn shape() -> serde_json::Result<String> {
        let file = FileDiff {
            filename: String::new(),
            status: String::new(),
            previous_filename: None,
            blob: None,
            patch: None,
            changes: 0,
        };
        let compare = Compare {
            files: vec![file],
            merge_base: String::new(),
        };
        serde_json::to_string(&compare)
    }
}
