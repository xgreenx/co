//! The folder an installed `co` finds beside it: who does each act on GitHub, the company's programs that do some, and
//! the App's settings, all of one commit.

use std::{
    collections::BTreeMap,
    fs::{
        self,
        DirBuilder,
        OpenOptions,
        Permissions,
    },
    io::{
        self,
        Write as _,
    },
    os::unix::fs::{
        DirBuilderExt as _,
        OpenOptionsExt as _,
        PermissionsExt as _,
    },
    path::{
        Component,
        Path,
    },
};

use co_core::IfThere as _;
use co_github::{
    GitObjectError,
    GitObjects,
};
use rustix::fs::{
    CWD,
    RenameFlags,
    renameat_with,
};
use thiserror::Error;

/// The tables and the programs, in the main checkout.
pub(crate) const ACTS: &str = "build/acts";
/// The App's settings there, which the tables are read with.
pub(crate) const APP: &str = "build/app.toml";
/// git's one answer for the content of many files.
pub(crate) const CONTENT: [&str; 2] = ["cat-file", "--batch"];
/// The folder's permissions, and those of a program in it.
const RUN: u32 = 0o700;
/// The permissions of every other file in it.
const READ: u32 = 0o600;

/// Something in a commit that can't stand beside a program.
#[derive(Debug, Error)]
pub(crate) enum NoFile {
    /// It is a link, a folder or another repository.
    #[error("{0} is no plain file")]
    NotPlain(String),
    /// Its path leads elsewhere than below its folder.
    #[error("{0:?} is no path below its folder")]
    Outside(String),
    /// git named it in no way this program knows.
    #[error("git ls-tree said {0:?}")]
    Unknown(String),
    /// git has no content for it.
    #[error("git holds no content of {0}")]
    Missing(String),
    /// What git gave as its content does not read.
    #[error("git cat-file gave no content of {name}: {why}")]
    Unread {
        /// Its name.
        name: String,
        /// Why.
        why: GitObjectError,
    },
}

/// A file as a commit holds it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Held {
    /// The git id of its content.
    pub(crate) id: String,
    /// Whether it is a program.
    runs: bool,
}

/// What a commit holds of a folder, by each file's name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Listed(pub(crate) BTreeMap<String, Held>);

impl Listed {
    /// Those `git ls-tree -z <commit> -- build/acts/ build/app.toml` printed.
    pub(crate) fn of(printed: &[u8]) -> Result<Listed, NoFile> {
        Listed::named(printed, |path| path.rsplit('/').next())
    }

    /// Those `git ls-tree -r -z <commit> -- <folder>` printed, each by its path below `folder`.
    pub(crate) fn below(printed: &[u8], folder: &str) -> Result<Listed, NoFile> {
        Listed::named(printed, |path| {
            let mut parts = Path::new(path).components();
            let plain = parts.all(|part| matches!(part, Component::Normal(_)));
            path.strip_prefix(folder).filter(|_| plain)
        })
    }

    /// What [`CONTENT`] reads for these files: the id of each, a line each.
    pub(crate) fn ids(&self) -> String {
        self.0
            .values()
            .map(|held| format!("{}\n", held.id))
            .collect()
    }

    /// These files with their content, as [`CONTENT`] `printed` it for [`Listed::ids`].
    pub(crate) fn holding(self, printed: &[u8]) -> Result<Folder, NoFile> {
        let mut objects = GitObjects::of(printed);
        let files = self.0.into_iter().map(|(name, held)| match objects.read() {
            Ok(Some(object)) if object.kind == "blob" => Ok((name, (held, object.data))),
            Ok(_) => Err(NoFile::Missing(name)),
            Err(why) => Err(NoFile::Unread { name, why }),
        });
        Ok(Folder(files.collect::<Result<_, _>>()?))
    }

    /// The files that git printed, each by what `name` takes of its path.
    fn named(
        printed: &[u8],
        name: impl Fn(&str) -> Option<&str>,
    ) -> Result<Listed, NoFile> {
        let printed = String::from_utf8_lossy(printed);
        let files = printed.split_terminator('\0').map(|line| {
            let unknown = || NoFile::Unknown(line.to_owned());
            let (what, path) = line.split_once('\t').ok_or_else(unknown)?;
            let runs = match what.split_once(' ').ok_or_else(unknown)?.0 {
                "100644" => false,
                "100755" => true,
                _ => return Err(NoFile::NotPlain(path.to_owned())),
            };
            let id = what.rsplit(' ').next().ok_or_else(unknown)?.to_owned();
            let name = name(path)
                .ok_or_else(|| NoFile::Outside(path.to_owned()))?
                .to_owned();
            Ok((name, Held { id, runs }))
        });
        Ok(Listed(files.collect::<Result<_, _>>()?))
    }
}

/// The folder's files with their content.
pub(crate) struct Folder(pub(crate) BTreeMap<String, (Held, Vec<u8>)>);

impl Folder {
    /// Whether `folder` holds these files and nothing else; for none, whether it isn't there.
    pub(crate) fn stands(&self, folder: &Path) -> io::Result<bool> {
        let Some(entries) = fs::read_dir(folder).if_there()? else {
            return Ok(self.0.is_empty());
        };
        let mut found = 0;
        for entry in entries {
            let entry = entry?;
            let name = entry.file_name();
            let Some((held, content)) = name.to_str().and_then(|name| self.0.get(name))
            else {
                return Ok(false);
            };
            let meta = entry.metadata()?;
            if !meta.is_file()
                || meta.permissions().mode() & 0o777 != held.mode()
                || fs::read(entry.path())? != *content
            {
                return Ok(false);
            }
            found += 1;
        }
        Ok(found == self.0.len() && found > 0)
    }

    /// Writes them into the new folder `staged`; what an ended update left there goes first.
    pub(crate) fn stage(&self, staged: &Path) -> io::Result<()> {
        fs::remove_dir_all(staged).if_there()?;
        DirBuilder::new().mode(RUN).create(staged)?;
        for (name, (held, content)) in &self.0 {
            let path = staged.join(name);
            if let Some(parent) = path.parent() {
                DirBuilder::new().mode(RUN).recursive(true).create(parent)?;
            }
            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(held.mode())
                .open(&path)?;
            file.write_all(content)?;
            // The mask of whoever runs the update may have taken a permission.
            fs::set_permissions(&path, Permissions::from_mode(held.mode()))?;
        }
        Ok(())
    }

    /// Puts the `staged` folder at `folder` in one step, so that a reader meets the files of one commit; without a file
    /// neither stays.
    pub(crate) fn put(&self, staged: &Path, folder: &Path) -> io::Result<()> {
        let stands = fs::symlink_metadata(folder).if_there()?.is_some();
        match (self.0.is_empty(), stands) {
            (true, false) => return Ok(()),
            (true, true) => {
                fs::remove_dir_all(staged).if_there()?;
                fs::rename(folder, staged)?;
            }
            (false, false) => return fs::rename(staged, folder),
            (false, true) => {
                renameat_with(CWD, staged, CWD, folder, RenameFlags::EXCHANGE)?
            }
        }
        fs::remove_dir_all(staged)
    }
}

impl Held {
    fn mode(&self) -> u32 {
        match self.runs {
            true => RUN,
            false => READ,
        }
    }
}
