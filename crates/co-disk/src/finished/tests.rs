//! The folders that tests made for their own files, which a killed test leaves.

use std::{
    fs,
    io,
    path::{
        Path,
        PathBuf,
    },
};

use co_core::{
    IfThere as _,
    TestFolder,
};

use super::{
    Finished,
    Judged,
    Notes,
    Of,
};
use crate::{
    log::RunLog,
    look::{
        Disk,
        Stay,
    },
};

impl Finished<'_> {
    /// Ends each folder of a test whose process is gone and that no other uses.
    pub(crate) fn end_tests(&self, notes: &mut Notes, log: Option<&RunLog>) {
        let Some(beside) = &self.rules.tests else {
            return;
        };
        let beside = self.disk.home.join(beside);
        let left = match Finished::of_tests(&beside) {
            Ok(left) if left.is_empty() => return,
            Ok(left) => left,
            Err(error) => {
                return notes.round.stays.push(Stay {
                    name: self.disk.name(&beside),
                    why: format!("it does not read: {error}"),
                });
            }
        };
        // Asked after the marks are read: a maker that is not among them now has ended.
        let users = (self.users)();
        for (path, maker) in left {
            let judged = match &users {
                Ok(users) if users.runs(maker) => Judged::Lives,
                _ => Disk::used(&path, &users).map_or_else(
                    || Judged::Ends("its test ended".to_owned()),
                    Judged::Stays,
                ),
            };
            let of = Of {
                owner: String::new(),
                name: self.disk.name(&path),
                path: &path,
                checkout: None,
                stood: None,
            };
            self.settle(notes, of, Ok(judged), log);
        }
    }

    /// The folders of tests directly in `beside`, each with the process that made it. One that does not read is another user's.
    fn of_tests(beside: &Path) -> io::Result<Vec<(PathBuf, u32)>> {
        let Some(beside) = fs::canonicalize(beside).if_there()? else {
            return Ok(Vec::new());
        };
        let mut left = Vec::new();
        for entry in fs::read_dir(beside)? {
            let entry = entry?;
            if entry.file_type()?.is_dir()
                && let Ok(Some(maker)) = TestFolder::maker(&entry.path())
            {
                left.push((entry.path(), maker));
            }
        }
        left.sort();
        Ok(left)
    }
}
