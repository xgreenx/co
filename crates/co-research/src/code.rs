//! The code of a case as its agents get it: a copy without its history, in a folder whose name says nothing.

use std::{
    fs,
    path::{
        Path,
        PathBuf,
    },
};

use co_review::outside::ChangedFile;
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
        let mut folders = vec![(from.to_owned(), code.0.clone())];
        while let Some((from, to)) = folders.pop() {
            fs::create_dir(&to).map_err(ResearchError::unread(&to))?;
            for entry in Code::entries(&from)? {
                let to = to.join(entry.file_name());
                let from = entry.path();
                let kind = entry.file_type().map_err(ResearchError::unread(&from))?;
                // A link may lead out of the code.
                if kind.is_dir() && entry.file_name() != HISTORY {
                    folders.push((from, to));
                } else if kind.is_file() && entry.file_name() != HISTORY {
                    fs::copy(&from, &to).map_err(ResearchError::unread(&from))?;
                }
            }
        }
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

    /// Each file of it that is a text, by its path.
    pub(crate) fn texts(&self) -> Result<Vec<Added>, ResearchError> {
        let mut texts = Vec::new();
        let mut folders = vec![self.0.clone()];
        while let Some(folder) = folders.pop() {
            for entry in Code::entries(&folder)? {
                let path = entry.path();
                if path.is_dir() {
                    folders.push(path);
                    continue;
                }
                let bytes = fs::read(&path).map_err(ResearchError::unread(&path))?;
                let below = path.strip_prefix(&self.0).unwrap_or(&path);
                if let (Ok(text), Some(below)) =
                    (String::from_utf8(bytes), below.to_str())
                {
                    texts.push(Added::whole(below.to_owned(), text));
                }
            }
        }
        texts.sort_by(|one, other| one.path.cmp(&other.path));
        Ok(texts)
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
