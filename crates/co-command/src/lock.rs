//! The lock of macOS that a member's commands start under: what stands in a closed place is not read, listed, written
//! or renamed, however a command spells it. co writes its files into one folder; a script there starts each command.

use std::collections::BTreeSet;
use std::fmt;
use std::fs;
use std::io;
use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};
use std::str::FromStr;

use co_core::{Home, IfThere as _, Replace as _};
use co_store::hooks::ReplaceAs as _;
use serde::Deserialize;
use thiserror::Error;

/// `[lock]` of `shell.toml`: what the lock closes, and what starts without it.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Lock {
    /// Whether it holds at all.
    pub on: bool,
    /// Whose commands it holds.
    pub who: LockedMembers,
    /// What no locked command reads, lists, writes, links or renames.
    pub places: Vec<LockedPath>,
    /// What a locked command reads and never writes: what decides on the lock, and what runs outside it.
    #[serde(default)]
    pub kept: Vec<LockedPath>,
    /// The programs a locked command does not start: each would hand a line to a process outside the lock.
    #[serde(default)]
    pub outside: Vec<LockedPath>,
    /// The programs, and folders of programs, that start without the lock: macOS starts none with raised rights under
    /// it, and none with a lock of its own.
    #[serde(default)]
    pub free_programs: Vec<LockedPath>,
}

/// The members whose commands are locked.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LockedMembers {
    /// Those of these names.
    Only(BTreeSet<String>),
    /// Each of the staff but these.
    AllBut(BTreeSet<String>),
}

impl LockedMembers {
    /// Whether the commands of the member `name` are.
    pub fn holds(&self, name: &str) -> bool {
        match self {
            LockedMembers::Only(names) => names.contains(name),
            LockedMembers::AllBut(names) => !names.contains(name),
        }
    }
}

/// A path of the lock: from the root, or below the home after `~/`. A `*` at its end stands for the rest of that name.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(try_from = "String")]
pub struct LockedPath(String);

/// A path the lock can't hold.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum LockedPathError {
    /// It starts nowhere.
    #[error("`{0}` starts neither with `/` nor with `~/`")]
    Relative(String),
    /// macOS would read it as something else than a path.
    #[error("`{0}` holds a character that the lock's text would misread")]
    Misread(String),
    /// It leads elsewhere than it says, or closes all there is.
    #[error("`{0}` names no place of its own: no empty name, `.` or `..` in it, and a `*` at its end alone")]
    Loose(String),
}

impl FromStr for LockedPath {
    type Err = LockedPathError;

    fn from_str(text: &str) -> Result<LockedPath, LockedPathError> {
        let Some(names) = text.strip_prefix("~/").or_else(|| text.strip_prefix('/')) else {
            return Err(LockedPathError::Relative(text.to_owned()));
        };
        if text.chars().any(|c| c.is_control() || "\"\\'".contains(c)) {
            return Err(LockedPathError::Misread(text.to_owned()));
        }
        let whole = names.strip_suffix('*').unwrap_or(names);
        if whole.contains('*') || whole.split('/').any(|name| ["", ".", ".."].contains(&name)) {
            return Err(LockedPathError::Loose(text.to_owned()));
        }
        Ok(LockedPath(text.to_owned()))
    }
}

impl fmt::Display for LockedPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl TryFrom<String> for LockedPath {
    type Error = LockedPathError;

    fn try_from(text: String) -> Result<LockedPath, LockedPathError> {
        text.parse()
    }
}

impl LockedPath {
    /// The path on this machine without a `*`, and whether one ends it.
    fn on(&self, home: &Path) -> (PathBuf, bool) {
        let (text, open) = match self.0.strip_suffix('*') {
            Some(start) => (start, true),
            None => (self.0.as_str(), false),
        };
        let path = match text.strip_prefix("~/") {
            Some(below) => home.join(below),
            None => PathBuf::from(text),
        };
        (path, open)
    }

    /// What stands there: the path itself, or each beside it whose name starts as it does.
    fn found(&self, home: &Path) -> io::Result<Vec<PathBuf>> {
        let (path, open) = self.on(home);
        if !open {
            return Ok(fs::symlink_metadata(&path)
                .if_there()?
                .map(|_| path)
                .into_iter()
                .collect());
        }
        // A `*` alone in its name matches every name of the folder.
        let text = path.to_string_lossy();
        let (folder, start) = text.rsplit_once('/').unwrap_or(("", &text));
        let Some(entries) = fs::read_dir(format!("{folder}/")).if_there()? else {
            return Ok(Vec::new());
        };
        let mut found = Vec::new();
        for entry in entries {
            let entry = entry?;
            if entry.file_name().to_string_lossy().starts_with(start) {
                found.push(entry.path());
            }
        }
        Ok(found)
    }

    /// The first file at or below `path`, one of the paths it stands for, that has more than one name; a symbolic link is not followed.
    fn second_name(path: &Path) -> io::Result<Option<PathBuf>> {
        let mut left = vec![path.to_path_buf()];
        while let Some(path) = left.pop() {
            let meta = fs::symlink_metadata(&path)?;
            if meta.is_dir() {
                for entry in fs::read_dir(&path)? {
                    left.push(entry?.path());
                }
            } else if meta.nlink() > 1 {
                return Ok(Some(path));
            }
        }
        Ok(None)
    }

    /// The filter of a sandbox profile that holds it and all below it.
    fn filter(&self, home: &Path) -> String {
        let (path, open) = self.on(home);
        match open {
            true => format!("(regex #\"^{}\")", regex::escape(&path.to_string_lossy())),
            false => format!("(subpath \"{}\")", path.display()),
        }
    }
}

/// A place the lock leaves open.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum LeftOpen {
    /// Nothing stands there: under the lock a program would be refused where it expects to find nothing.
    #[error("{0} is not there")]
    Missing(LockedPath),
    /// A file in it has a second name, by which it reads under the lock too.
    #[error("{place}: {} has a second name, so the lock would not hold it", file.display())]
    SecondName {
        /// The place.
        place: LockedPath,
        /// The first such file.
        file: PathBuf,
    },
}

impl Lock {
    /// The lock with the places it can hold in `home`, and each it leaves open. It looks at names and counts alone and
    /// opens no file.
    pub fn standing(mut self, home: &Path) -> io::Result<(Lock, Vec<LeftOpen>)> {
        let mut open = Vec::new();
        let mut places = Vec::new();
        for place in self.places {
            let found = place.found(home)?;
            let mut second = None;
            for path in &found {
                second = second.or(LockedPath::second_name(path)?);
            }
            match (found.is_empty(), second) {
                (true, _) => open.push(LeftOpen::Missing(place)),
                (false, Some(file)) => open.push(LeftOpen::SecondName { place, file }),
                (false, None) => places.push(place),
            }
        }
        self.places = places;
        Ok((self, open))
    }
}

/// The folder of the lock's files on this machine.
#[derive(Clone, Debug)]
pub struct LockFolder {
    /// The home, without a symbolic link in it: macOS compares with the path a file really has.
    home: PathBuf,
    /// The folder.
    folder: PathBuf,
}

impl LockFolder {
    /// The folder in what co keeps in `home`, which must stand.
    pub fn of(home: &Home) -> io::Result<LockFolder> {
        let home = home.path().canonicalize()?;
        Ok(LockFolder {
            folder: Home::at(&home).state().join("lock"),
            home,
        })
    }

    /// The home that the lock's paths stand in.
    pub fn home(&self) -> &Path {
        &self.home
    }

    /// The script that starts a line, which Claude Code's `CLAUDE_CODE_SHELL_PREFIX` names.
    pub fn script(&self) -> PathBuf {
        self.folder.join("run")
    }

    /// Each file co lays there for `lock`: its name, its text and its mode.
    fn files(&self, lock: &Lock) -> [(&'static str, String, u32); 3] {
        let script = include_str!("lock/run.sh").replace("@FOLDER@", &self.folder.to_string_lossy());
        [
            ("profile.sb", self.profile(lock), 0o600),
            ("sign", "read outside the lock alone\n".to_owned(), 0o600),
            ("run", script, 0o700),
        ]
    }

    /// Lays the profile of `lock`, the sign and the script, which comes last: it asks for the other two. A lock whose
    /// table says it is off is switched off; one that somebody switched off stays so.
    pub fn lay(&self, lock: &Lock) -> io::Result<()> {
        fs::create_dir_all(&self.folder)?;
        if !lock.on {
            self.switch(false)?;
        }
        for (name, text, mode) in self.files(lock) {
            self.folder.join(name).replace_as(text.as_bytes(), mode)?;
        }
        Ok(())
    }

    /// Each file that stands otherwise than co lays it for `lock`.
    pub fn unlike(&self, lock: &Lock) -> io::Result<Vec<PathBuf>> {
        let mut unlike = Vec::new();
        for (name, text, mode) in self.files(lock) {
            let path = self.folder.join(name);
            let stands = match fs::read(&path).if_there()? {
                Some(bytes) => bytes == text.as_bytes() && fs::metadata(&path)?.permissions().mode() & 0o777 == mode,
                None => false,
            };
            if !stands {
                unlike.push(path);
            }
        }
        Ok(unlike)
    }

    /// Writes down the sessions whose commands are locked, by their ids.
    pub fn sessions<'s>(&self, ids: impl IntoIterator<Item = &'s str>) -> io::Result<()> {
        let lines: String = ids.into_iter().map(|id| format!("{id}\n")).collect();
        let path = self.folder.join("sessions");
        if fs::read(&path)
            .if_there()?
            .is_some_and(|stands| stands == lines.as_bytes())
        {
            return Ok(());
        }
        fs::create_dir_all(&self.folder)?;
        path.replace_with(lines.as_bytes())
    }

    /// Takes the lock off for every command from now on, or puts it back.
    pub fn switch(&self, on: bool) -> io::Result<()> {
        let off = self.folder.join("off");
        match on {
            false => off.replace_with(b""),
            true => match fs::remove_file(off) {
                Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
                done => done,
            },
        }
    }

    /// The text of the profile for `lock`.
    fn profile(&self, lock: &Lock) -> String {
        let each = |paths: &[LockedPath]| -> String {
            paths
                .iter()
                .map(|path| format!(" {}", path.filter(&self.home)))
                .collect()
        };
        let own = self.folder.display();
        // No folder above a closed or kept place is renamed or removed, so each path stays its path.
        let above: BTreeSet<PathBuf> = lock
            .places
            .iter()
            .chain(&lock.kept)
            .map(|path| path.on(&self.home).0)
            .chain([self.folder.clone()])
            .flat_map(|path| path.ancestors().skip(1).map(Path::to_path_buf).collect::<Vec<_>>())
            .filter(|path| path.starts_with(&self.home) && *path != self.home)
            .collect();
        let above: String = above
            .iter()
            .map(|path| format!(" (literal \"{}\")", path.display()))
            .collect();
        let rule = |verb: &str, filters: &str| match filters {
            "" => String::new(),
            _ => format!("({verb}{filters})\n"),
        };
        [
            "(version 1)\n(allow default)\n".to_owned(),
            rule("deny file*", &each(&lock.places)),
            rule("deny file-write*", &format!(" (subpath \"{own}\"){}", each(&lock.kept))),
            rule("deny file-write-unlink", &above),
            format!("(deny file-read-data (literal \"{own}/sign\"))\n"),
            rule("deny process-exec*", &each(&lock.outside)),
            "(deny job-creation)\n".to_owned(),
            rule("allow process-exec* (with no-sandbox)", &each(&lock.free_programs)),
        ]
        .concat()
    }
}
