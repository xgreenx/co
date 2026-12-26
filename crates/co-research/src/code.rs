//! The code of a case as its agents get it: a copy without its history, in a folder whose name says nothing.

use std::{
    collections::BTreeMap,
    fs,
    os::unix::ffi::OsStrExt as _,
    path::{
        Path,
        PathBuf,
    },
};

use co_core::CopyFiles as _;
use co_review::outside::ChangedFile;
use sha2::{
    Digest as _,
    Sha256,
};
use tempfile::TempDir;

use crate::ResearchError;

/// What is left out of a copy: the history tells how the design went on.
const HISTORY: &str = ".git";

/// The folder of a round's copies, which goes with it.
pub(crate) struct Room {
    folder: TempDir,
    copies: usize,
}

/// The copy of one case's code.
pub(crate) struct Code(PathBuf);

/// A text file of a case's code, as a change that adds it whole.
pub(crate) struct Added {
    path: String,
    patch: String,
    text: String,
}

impl Room {
    pub(crate) fn open() -> Result<Room, ResearchError> {
        let folder =
            tempfile::tempdir().map_err(ResearchError::unread(&std::env::temp_dir()))?;
        Ok(Room { folder, copies: 0 })
    }

    /// Copies the code in the folder `from`.
    pub(crate) fn code(&mut self, from: &Path) -> Result<Code, ResearchError> {
        self.copies += 1;
        let code = Code(self.folder.path().join(self.copies.to_string()));
        from.copy_files(&code.0, &[HISTORY])?;
        Ok(code)
    }
}

impl Code {
    /// The folder of the copy.
    pub(crate) fn folder(&self) -> &Path {
        &self.0
    }

    fn entries(folder: &Path) -> Result<Vec<fs::DirEntry>, ResearchError> {
        let entries = fs::read_dir(folder).and_then(Iterator::collect::<Result<_, _>>);
        entries.map_err(ResearchError::unread(folder))
    }

    /// Each text among the files that a copy of the folder `from` gets, by its path there.
    pub(crate) fn texts(from: &Path) -> Result<Vec<Added>, ResearchError> {
        let files = Code::files(from)?.into_iter();
        Ok(files
            .filter_map(|(path, bytes)| {
                Some(Added::whole(
                    path.to_str()?.to_owned(),
                    String::from_utf8(bytes).ok()?,
                ))
            })
            .collect())
    }

    /// The hash of the files that a copy of the folder `from` gets, with their paths.
    pub(crate) fn hash_of(from: &Path) -> Result<String, ResearchError> {
        let mut hash = Sha256::new();
        for (path, bytes) in Code::files(from)? {
            for part in [path.as_os_str().as_bytes(), &bytes] {
                hash.update((part.len() as u64).to_le_bytes());
                hash.update(part);
            }
        }
        Ok(hex::encode(hash.finalize()))
    }

    /// The bytes of each file under `root` that a copy gets, by its path there, in the order of the paths.
    fn files(root: &Path) -> Result<BTreeMap<PathBuf, Vec<u8>>, ResearchError> {
        let mut files = BTreeMap::new();
        let mut folders = vec![root.to_owned()];
        while let Some(folder) = folders.pop() {
            for entry in Code::entries(&folder)? {
                let path = entry.path();
                let kind = entry.file_type().map_err(ResearchError::unread(&path))?;
                if entry.file_name() == HISTORY {
                    continue;
                }
                if kind.is_dir() {
                    folders.push(path);
                } else if kind.is_file() {
                    let bytes = fs::read(&path).map_err(ResearchError::unread(&path))?;
                    let below = path.strip_prefix(root).unwrap_or(&path).to_owned();
                    files.insert(below, bytes);
                }
            }
        }
        Ok(files)
    }
}

impl Added {
    fn whole(path: String, text: String) -> Added {
        let lines: String = text.lines().map(|line| format!("+{line}\n")).collect();
        Added {
            path,
            patch: format!("@@ -0,0 +1,{} @@\n{lines}", text.lines().count()),
            text,
        }
    }

    /// It, as the questions of today read a change.
    pub(crate) fn file(&self) -> ChangedFile<'_> {
        ChangedFile {
            path: &self.path,
            patch: &self.patch,
            text: &self.text,
        }
    }
}
