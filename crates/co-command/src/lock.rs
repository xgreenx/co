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
    /// The applications, by their bundle identifiers, that a locked command may steer with Apple Events; no other.
    #[serde(default)]
    pub steered: Vec<Bundle>,
}

/// An application's bundle identifier.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(try_from = "String")]
pub struct Bundle(String);

/// A text that is no bundle identifier.
#[derive(Debug, Error, PartialEq, Eq)]
#[error("`{0}` is no bundle identifier: letters, digits, `.` and `-` alone")]
pub struct NoBundle(String);

impl TryFrom<String> for Bundle {
    type Error = NoBundle;

    fn try_from(text: String) -> Result<Bundle, NoBundle> {
        let names = |c: char| c.is_ascii_alphanumeric() || ".-".contains(c);
        match !text.is_empty() && text.chars().all(names) {
            true => Ok(Bundle(text)),
            false => Err(NoBundle(text)),
        }
    }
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

/// An error that names the path it is about.
trait Of<T> {
    /// It, with `path` before its reason.
    fn of(self, path: &Path) -> io::Result<T>;
}

impl<T> Of<T> for io::Result<T> {
    fn of(self, path: &Path) -> io::Result<T> {
        self.map_err(|e| io::Error::new(e.kind(), format!("{}: {e}", path.display())))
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
            let stands = fs::symlink_metadata(&path).if_there().of(&path)?;
            return Ok(stands.map(|_| path).into_iter().collect());
        }
        // A `*` alone in its name matches every name of the folder.
        let text = path.to_string_lossy();
        let (folder, start) = text.rsplit_once('/').unwrap_or(("", &text));
        let Some(entries) = fs::read_dir(format!("{folder}/")).if_there().of(&path)? else {
            return Ok(Vec::new());
        };
        let mut found = Vec::new();
        for entry in entries {
            let entry = entry.of(&path)?;
            if entry.file_name().to_string_lossy().starts_with(start) {
                found.push(entry.path());
            }
        }
        Ok(found)
    }

    /// What stands there, each by the path that names it and by its real one, which alone macOS compares with. A link
    /// that leads nowhere is nothing.
    fn stands(&self, home: &Path) -> io::Result<Vec<(PathBuf, PathBuf)>> {
        let mut stands = Vec::new();
        for path in self.found(home)? {
            if let Some(real) = path.canonicalize().if_there().of(&path)? {
                stands.push((path, real));
            }
        }
        Ok(stands)
    }

    /// The real path of each thing in `stands` that a symbolic link leads to.
    fn real(stands: &[(PathBuf, PathBuf)]) -> io::Result<Vec<LockedPath>> {
        stands
            .iter()
            .filter(|(path, real)| path != real)
            .map(|(_, real)| {
                let read = real.to_string_lossy().parse();
                read.map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
            })
            .collect()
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

/// What the laying says of a place.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum Remark {
    /// Nothing stands there: under the lock a program would be refused where it expects to find nothing.
    #[error("{0} is not there")]
    Missing(LockedPath),
    /// It stands behind a symbolic link, and is held by both paths.
    #[error("{place} stands behind a link and is held at {} too", real.display())]
    Linked {
        /// The place.
        place: LockedPath,
        /// Its real path.
        real: PathBuf,
    },
    /// A file in it has a second name, by which it reads under the lock too: the place is held, and that file is not.
    #[error("{place}: {} has a second name, by which it can still be read", file.display())]
    SecondName {
        /// The place.
        place: LockedPath,
        /// The first such file.
        file: PathBuf,
    },
    /// A symbolic link in it leads out: the place is held, and what the link leads to is not.
    #[error("{place}: {} leads out of it, to what the lock does not hold", link.display())]
    LeadsOut {
        /// The place.
        place: LockedPath,
        /// The link.
        link: PathBuf,
    },
}

impl Remark {
    /// Whether something the table closes can be read, so that a person has to decide.
    pub fn open(&self) -> bool {
        matches!(self, Remark::SecondName { .. } | Remark::LeadsOut { .. })
    }
}

/// What a look through a place found.
#[derive(Default)]
struct Looked {
    /// The first file with more than one name.
    second: Option<PathBuf>,
    /// Each symbolic link that leads out of the place.
    out: Vec<PathBuf>,
}

impl Looked {
    /// A look at everything at or below the real paths `roots`; a link to something in `held` does not lead out.
    fn through(roots: &[PathBuf], held: &[PathBuf]) -> io::Result<Looked> {
        let mut looked = Looked::default();
        let mut left = roots.to_vec();
        while let Some(path) = left.pop() {
            // A program at work may take a file away between the listing and the look at it.
            let Some(meta) = fs::symlink_metadata(&path).if_there().of(&path)? else {
                continue;
            };
            if meta.is_dir() {
                for entry in fs::read_dir(&path).if_there().of(&path)?.into_iter().flatten() {
                    left.push(entry.of(&path)?.path());
                }
            } else if meta.is_symlink() {
                // One that leads nowhere reads nothing.
                let leads = path.canonicalize().if_there().of(&path)?;
                if leads.is_some_and(|to| !held.iter().any(|root| to.starts_with(root))) {
                    looked.out.push(path);
                }
            } else if meta.nlink() > 1 && looked.second.is_none() {
                looked.second = Some(path);
            }
        }
        looked.out.sort();
        Ok(looked)
    }
}

impl Lock {
    /// The lock with the places it can hold in `home`, each of its paths by its real one too, and what there is to say of
    /// them. It looks at names, links and counts alone and opens no file.
    pub fn standing(mut self, home: &Path) -> io::Result<(Lock, Vec<Remark>)> {
        let mut said = Vec::new();
        let mut there = Vec::new();
        for place in self.places {
            let stands = place.stands(home)?;
            match stands.is_empty() {
                true => said.push(Remark::Missing(place)),
                false => there.push((place, stands)),
            }
        }
        let held: Vec<PathBuf> = there
            .iter()
            .flat_map(|(_, stands)| stands.iter().map(|(_, real)| real.clone()))
            .collect();
        let mut places = Vec::new();
        for (place, stands) in there {
            let roots: Vec<PathBuf> = stands.iter().map(|(_, real)| real.clone()).collect();
            let looked = Looked::through(&roots, &held)?;
            said.extend(looked.second.map(|file| Remark::SecondName {
                place: place.clone(),
                file,
            }));
            let linked = stands.iter().filter(|(path, real)| path != real);
            said.extend(linked.map(|(_, real)| Remark::Linked {
                place: place.clone(),
                real: real.clone(),
            }));
            said.extend(looked.out.into_iter().map(|link| Remark::LeadsOut {
                place: place.clone(),
                link,
            }));
            places.extend(LockedPath::real(&stands)?);
            places.push(place);
        }
        self.places = places;
        for paths in [&mut self.kept, &mut self.outside, &mut self.free_programs] {
            let mut real = Vec::new();
            for path in paths.iter() {
                real.extend(LockedPath::real(&path.stands(home)?)?);
            }
            paths.extend(real);
        }
        Ok((self, said))
    }
}

/// Why a lock that the table wants holds nobody.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
pub enum Idle {
    /// Somebody switched it off, or an earlier table did.
    #[error("the lock is switched off, though its table says it is on: `co lock on` puts it back")]
    Off,
    /// The daemon has written no list of sessions.
    #[error("no list of locked sessions stands yet, so the lock holds nobody: co's daemon writes it within a minute")]
    Unlisted,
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
        let folder = Home::at(&home).state().join("lock");
        Ok(LockFolder {
            folder: folder.canonicalize().if_there()?.unwrap_or(folder),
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

    /// Why `lock` holds nobody though its table says it is on; none where it holds, or is meant to be off.
    pub fn idle(&self, lock: &Lock) -> io::Result<Option<Idle>> {
        let stands = |name: &str| self.folder.join(name).try_exists();
        Ok(match lock.on {
            true if stands("off")? => Some(Idle::Off),
            true if !stands("sessions")? => Some(Idle::Unlisted),
            _ => None,
        })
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
            .filter(|path| path.parent().is_some())
            .collect();
        let above: String = above
            .iter()
            .map(|path| format!(" (literal \"{}\")", path.display()))
            .collect();
        let steered: String = lock
            .steered
            .iter()
            .map(|Bundle(id)| format!(" (appleevent-destination \"{id}\")"))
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
            "(deny job-creation)\n(deny appleevent-send)\n".to_owned(),
            rule("allow appleevent-send", &steered),
            rule("allow process-exec* (with no-sandbox)", &each(&lock.free_programs)),
        ]
        .concat()
    }
}
