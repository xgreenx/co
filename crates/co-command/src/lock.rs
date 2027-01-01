//! The lock of macOS that a member's commands start under: what stands in a closed place is not read, listed, written
//! or renamed, however a command spells it. co writes its files into one folder; a script there starts each command.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    ffi::OsStr,
    fmt,
    fs::{
        self,
        OpenOptions,
    },
    io,
    iter,
    num::NonZeroU16,
    os::unix::fs::{
        MetadataExt as _,
        OpenOptionsExt as _,
        PermissionsExt as _,
    },
    path::{
        Component,
        Path,
        PathBuf,
    },
    str::FromStr,
    time::SystemTime,
};

use co_core::{
    Home,
    IfThere as _,
    OfPath as _,
    Replace as _,
    SANDBOX,
};
use co_store::hooks::ReplaceAs as _;
use regex::{
    Regex,
    RegexSet,
};
use serde::{
    Deserialize,
    Serialize,
};
use thiserror::Error;

use self::own::Own;

pub mod own;
pub mod packages;
pub mod rules;
pub mod writing;

/// `[lock]` of `shell.toml`: what the lock closes, and what starts without it.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Lock {
    /// Whether it holds at all.
    pub on: bool,
    /// Whose commands it holds.
    pub who: LockedMembers,
    /// What no locked command reads, lists, writes, links or renames. One at any depth may be made where none
    /// is, since packages bring files of any name.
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
    pub free_programs: Vec<OnePath>,
    /// The applications, by their bundle identifiers, that a locked command may steer with Apple Events; no other.
    #[serde(default)]
    pub steered: Vec<Bundle>,
    /// What somebody looked at and found to open nothing of a place, though it has a second name or leads out, or
    /// what a locked command may write: the laying and the check say nothing of it, nor of what lies below it.
    #[serde(default)]
    pub harmless: Vec<OnePath>,
    /// The variables that a command starts with under either lock, and one of a member whom the readers' `who` leaves out:
    /// each a path, so a program reads the file made for it in place of one whose keys the lock closes. A command can set
    /// another value.
    #[serde(default)]
    pub vars: BTreeMap<Variable, OnePath>,
    /// The variables that the commands of the whole lock alone start with; none of them stands in `vars` too.
    #[serde(default)]
    pub kept_vars: BTreeMap<Variable, OwnValue>,
    /// The lock of those that `who` leaves out: beside what its own `kept` names it closes reading alone, so they can still
    /// switch the lock off.
    /// Those whom its own `who` leaves out too stand under none. Where it has one, a session that is no member's stands
    /// under it.
    pub readers: Option<Readers>,
    /// The members whose program is another vendor's, and what opens to each alone; without it none starts under the lock.
    pub own: Option<Own>,
    /// The ports of this machine that no locked command calls, beside 22, which none calls ever.
    #[serde(default)]
    pub ports: Vec<NonZeroU16>,
}

/// `[lock.readers]`: what the members that `who` leaves out read in the places all the same, and start.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Readers {
    /// Whom of those it holds; the others start without any lock. A session that is no member's stands under it too, so
    /// that nobody is free whom the table does not leave out. Where it is not said, all of those are held, and a session
    /// that is no member's starts without any lock.
    pub who: Option<LockedMembers>,
    /// What in the places their commands still read: each lies in a place and holds no `*`.
    pub open: Vec<LockedPath>,
    /// What their commands read and never write, as `kept` of the lock does for its own. Never what `co lock off` writes: so it
    /// stops a mistake, and nobody who means to write there.
    #[serde(default)]
    pub kept: Vec<LockedPath>,
    /// The programs their commands do not start, beside none of `outside`.
    #[serde(default)]
    pub outside: Vec<LockedPath>,
    /// The programs that start without the lock for them, beside `free_programs`.
    #[serde(default)]
    pub free_programs: Vec<OnePath>,
}

/// The name of a variable of the environment.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(try_from = "String")]
pub struct Variable(String);

/// A text that names no variable.
#[derive(Debug, Error, PartialEq, Eq)]
#[error("`{0}` names no variable: capital letters, digits and `_` alone, a letter first")]
pub struct NoVariable(String);

impl fmt::Display for Variable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl TryFrom<String> for Variable {
    type Error = NoVariable;

    fn try_from(text: String) -> Result<Variable, NoVariable> {
        let names = |c: char| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_';
        match text.starts_with(|c: char| c.is_ascii_uppercase())
            && text.chars().all(names)
        {
            true => Ok(Variable(text)),
            false => Err(NoVariable(text)),
        }
    }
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
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum LockedMembers {
    /// Those with one of these names or roles.
    Only(BTreeSet<String>),
    /// Each of the staff but these.
    AllBut(BTreeSet<String>),
}

impl LockedMembers {
    /// Whether the commands of the member `name` are, whose role is `role`.
    pub fn holds(&self, name: &str, role: &str) -> bool {
        let named =
            |names: &BTreeSet<String>| names.contains(name) || names.contains(role);
        match self {
            LockedMembers::Only(names) => named(names),
            LockedMembers::AllBut(names) => !named(names),
        }
    }

    /// The names and roles the table lists.
    pub fn listed(&self) -> &BTreeSet<String> {
        let (LockedMembers::Only(names) | LockedMembers::AllBut(names)) = self;
        names
    }
}

/// The expression of folders at any depth, each with the `/` after it.
const DEEP: &str = "(.*/)?";

/// A path of the lock: from the root, or below the home after `~/`. A `*` stands for any part of one name, and a `**` for
/// folders at any depth, none too.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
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
    #[error(
        "`{0}` names no place of its own: no empty name, `.` or `..` in it, a `**` only as a whole name and none beside \
         another, a name without a `*` first, and at its end no name that is `*` or `**`"
    )]
    Loose(String),
    /// It holds the place of a member where none is filled in.
    #[error("`{0}` holds `{OF_MEMBER}`, which a path of `[lock.kept_vars]` alone takes")]
    OfMember(String),
    /// It holds a `**` in a list that names single places.
    #[error("`{0}` holds a `**`, which `places`, `kept` and `outside` alone take")]
    Deep(String),
}

impl FromStr for LockedPath {
    type Err = LockedPathError;

    fn from_str(text: &str) -> Result<LockedPath, LockedPathError> {
        let Some(names) = text.strip_prefix("~/").or_else(|| text.strip_prefix('/'))
        else {
            return Err(LockedPathError::Relative(text.to_owned()));
        };
        if text.chars().any(|c| c.is_control() || "\"\\'".contains(c)) {
            return Err(LockedPathError::Misread(text.to_owned()));
        }
        if text.contains(OF_MEMBER) {
            return Err(LockedPathError::OfMember(text.to_owned()));
        }
        let names: Vec<&str> = names.split('/').collect();
        let odd = |name: &&str| {
            ["", ".", ".."].contains(name) || name.contains("**") && *name != "**"
        };
        let all = |name: &&str| ["*", "**"].contains(name);
        if names.iter().any(odd)
            || names.windows(2).any(|two| two == ["**", "**"])
            || names[0].contains('*') && names.len() > 1
            || names.last().is_some_and(all)
        {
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

/// A path of the lock without a `**`. A program that starts free is named so, and what is harmless, and a variable's value.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(try_from = "LockedPath")]
pub struct OnePath(LockedPath);

impl TryFrom<LockedPath> for OnePath {
    type Error = LockedPathError;

    fn try_from(path: LockedPath) -> Result<OnePath, LockedPathError> {
        match path.is_deep() {
            true => Err(LockedPathError::Deep(path.0)),
            false => Ok(OnePath(path)),
        }
    }
}

impl FromStr for OnePath {
    type Err = LockedPathError;

    fn from_str(text: &str) -> Result<OnePath, LockedPathError> {
        text.parse::<LockedPath>()?.try_into()
    }
}

/// The name in a path of `kept_vars` that stands for the member whose command starts.
const OF_MEMBER: &str = "{member}";

/// A value of `kept_vars`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(try_from = "String", into = "String")]
pub enum OwnValue {
    /// A path, the same for each member.
    Path(OnePath),
    /// A path with a name of its own for each member: the id of the member's session in the app, which stays when a
    /// conversation starts anew. A session outside the app has the conversation's, so each one another.
    OfMember {
        /// The folder that the member's name stands in.
        above: OnePath,
        /// What follows the name: nothing, or a `/` and more names.
        below: String,
    },
    /// A word.
    Word(String),
}

/// A text that is no value of `kept_vars`.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum NoValue {
    /// It begins as a path and is none.
    #[error(transparent)]
    Path(#[from] LockedPathError),
    /// It has a brace beside the one place of the member.
    #[error(
        "`{0}` holds a brace beside `{OF_MEMBER}`, which stands once, as a whole name below a folder"
    )]
    Brace(String),
    /// It is neither a path nor a word.
    #[error(
        "`{0}` is neither a path nor a plain word: letters, digits, `.`, `_` and `-`, a letter or a digit first"
    )]
    Word(String),
}

impl TryFrom<String> for OwnValue {
    type Error = NoValue;

    fn try_from(text: String) -> Result<OwnValue, NoValue> {
        if !text.starts_with(['~', '/']) {
            let plain = |c: char| c.is_ascii_alphanumeric() || "._-".contains(c);
            return match text.starts_with(|c: char| c.is_ascii_alphanumeric())
                && text.chars().all(plain)
            {
                true => Ok(OwnValue::Word(text)),
                false => Err(NoValue::Word(text)),
            };
        }
        let (above, below) = match text.split_once(&format!("/{OF_MEMBER}")) {
            Some((above, below)) => (above, Some(below)),
            None => (text.as_str(), None),
        };
        let rest = below.unwrap_or_default();
        if above.contains(['{', '}'])
            || rest.contains(['{', '}'])
            || !(rest.is_empty() || rest.starts_with('/'))
        {
            return Err(NoValue::Brace(text));
        }
        let path = above.parse()?;
        let Some(below) = below else {
            return Ok(OwnValue::Path(path));
        };
        format!("{above}{below}").parse::<OnePath>()?;
        Ok(OwnValue::OfMember {
            above: path,
            below: below.to_owned(),
        })
    }
}

impl From<OwnValue> for String {
    fn from(value: OwnValue) -> String {
        match value {
            OwnValue::Path(OnePath(path)) => path.0,
            OwnValue::OfMember {
                above: OnePath(above),
                below,
            } => format!("{}/{OF_MEMBER}{below}", above.0),
            OwnValue::Word(word) => word,
        }
    }
}

impl OwnValue {
    /// It in `home` for the member with the session `id`.
    fn spelled(&self, home: &Path, id: &str) -> String {
        match self {
            OwnValue::Path(OnePath(path)) => path.spelled(home).display().to_string(),
            OwnValue::OfMember {
                above: OnePath(above),
                below,
            } => format!("{}/{id}{below}", above.spelled(home).display()),
            OwnValue::Word(word) => word.clone(),
        }
    }

    /// It as `run.sh` spells it, for `home`: neither a path nor a word can hold a quote, and the shell takes the id it put
    /// into `$id` as text.
    fn quoted(&self, home: &Path) -> String {
        match self {
            OwnValue::Path(OnePath(path)) => {
                format!("'{}'", path.spelled(home).display())
            }
            OwnValue::OfMember {
                above: OnePath(above),
                below,
            } => format!("'{}/'\"$id\"'{below}'", above.spelled(home).display()),
            OwnValue::Word(word) => format!("'{word}'"),
        }
    }
}

impl LockedPath {
    /// The path on this machine up to its first name with a `*`, and the names from there on.
    fn split(&self, home: &Path) -> (PathBuf, Vec<&str>) {
        let (root, names) = match self.0.strip_prefix("~/") {
            Some(below) => (home.to_owned(), below),
            None => (PathBuf::from("/"), self.0.trim_start_matches('/')),
        };
        let mut names = names.split('/').peekable();
        let mut fixed = root;
        while let Some(name) = names.next_if(|name| !name.contains('*')) {
            fixed.push(name);
        }
        (fixed, names.collect())
    }

    /// The expression that a path matches which `names` below `fixed` stand for, up to its end.
    fn expression(fixed: &Path, names: &[&str]) -> String {
        let fixed = fixed.to_string_lossy();
        format!(
            "^{}{}",
            regex::escape(fixed.trim_end_matches('/')),
            LockedPath::names(names)
        )
    }

    /// The expression that `names`, each below the one before it, stand for.
    fn names(names: &[&str]) -> String {
        let mut text = String::new();
        for name in names {
            if !text.ends_with(DEEP) {
                text.push('/');
            }
            match *name {
                "**" => text.push_str(DEEP),
                name => {
                    let parts: Vec<String> = name.split('*').map(regex::escape).collect();
                    text.push_str(&parts.join("[^/]*"));
                }
            }
        }
        text
    }

    /// Whether it names something at any depth.
    pub fn is_deep(&self) -> bool {
        self.0.contains("/**/")
    }

    /// The names after its last `**` where they hold wherever they stand, since a folder above them may be moved from
    /// where the `**` begins. Not with a `*` in one: `*.pem` is also what each program trusts other machines by. Such a one
    /// holds below its start alone, so no folder there is moved or removed, an empty one or a build's neither.
    fn anywhere(&self) -> Option<Vec<&str>> {
        let (_, names) = self.0.rsplit_once("/**/")?;
        (!names.contains('*')).then(|| names.split('/').collect())
    }

    /// The expression of all that no locked command removes for its sake. Below the start of one at any depth with a `*`
    /// no folder is removed.
    fn unremovable(&self, home: &Path) -> String {
        let (fixed, names) = self.split(home);
        let path = match self.anywhere() {
            Some(names) => LockedPath::names(&names),
            None if self.is_deep() => LockedPath::expression(&fixed, &[]),
            None => LockedPath::expression(&fixed, &names),
        };
        format!("(?i){path}(/|$)")
    }

    /// Whether it is `path`, or a folder that `path` lies below.
    fn holds(&self, path: &Path, home: &Path) -> bool {
        self.reach(home)
            .is_some_and(|reach| reach.is_match(&path.to_string_lossy()))
    }

    /// Whether a profile that closes it closes `path` too, as [`LockedPath::filter`] writes it.
    fn closes(&self, path: &Path, home: &Path) -> bool {
        let Some(names) = self.anywhere() else {
            return self.holds(path, home);
        };
        Regex::new(&format!("(?i){}(/|$)", LockedPath::names(&names)))
            .is_ok_and(|names| names.is_match(&path.to_string_lossy()))
    }

    /// What it and each path below it matches: in any case, as macOS closes it.
    fn reach(&self, home: &Path) -> Option<Regex> {
        let (fixed, names) = self.split(home);
        Regex::new(&format!(
            "(?i){}(/|$)",
            LockedPath::expression(&fixed, &names)
        ))
        .ok()
    }

    /// What stands there: the path itself, or each that its names with a `*` stand for. Nothing for a name at any depth,
    /// which takes a walk of a minute to find.
    fn found(&self, home: &Path) -> io::Result<Vec<PathBuf>> {
        if self.is_deep() {
            return Ok(Vec::new());
        }
        let (fixed, names) = self.split(home);
        let stands = fs::symlink_metadata(&fixed).if_there().of(&fixed)?;
        let mut found: Vec<PathBuf> = stands.map(|_| fixed.clone()).into_iter().collect();
        for count in 1..=names.len() {
            let whole =
                format!("(?i){}$", LockedPath::expression(&fixed, &names[..count]));
            let whole = Regex::new(&whole).map_err(io::Error::other)?;
            let mut next = Vec::new();
            for folder in found.iter().filter(|path| path.is_dir()) {
                for entry in fs::read_dir(folder)
                    .if_there()
                    .of(folder)?
                    .into_iter()
                    .flatten()
                {
                    let entry = entry.of(folder)?.path();
                    if whole.is_match(&entry.to_string_lossy()) {
                        next.push(entry);
                    }
                }
            }
            found = next;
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

    /// Its real paths where they are others than it: that of each thing in `stands`, and its own, for what is made there
    /// later. That one follows the links in as much of its fixed start as is there.
    fn real(
        &self,
        home: &Path,
        stands: &[(PathBuf, PathBuf)],
    ) -> io::Result<BTreeSet<LockedPath>> {
        let mut real = BTreeSet::new();
        for (path, leads) in stands {
            if path != leads {
                real.insert(LockedPath::at(leads)?);
            }
        }
        let (fixed, names) = self.split(home);
        for there in fixed.ancestors() {
            let Some(leads) = there.canonicalize().if_there().of(there)? else {
                continue;
            };
            if leads != there {
                let rest = fixed.strip_prefix(there).map_err(io::Error::other)?;
                let names = rest.iter().chain(names.iter().map(OsStr::new));
                let path: PathBuf = iter::once(leads.as_os_str()).chain(names).collect();
                real.insert(LockedPath::at(&path)?);
            }
            break;
        }
        Ok(real)
    }

    /// Its real paths, of all that stands there now.
    fn reals(&self, home: &Path) -> io::Result<BTreeSet<LockedPath>> {
        self.real(home, &self.stands(home)?)
    }

    /// The one that `path` spells.
    fn at(path: &Path) -> io::Result<LockedPath> {
        let read = path.to_string_lossy().parse();
        read.map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
    }

    /// It in `home`, each `*` as it is spelled.
    pub fn spelled(&self, home: &Path) -> PathBuf {
        match self.0.strip_prefix("~/") {
            Some(below) => home.join(below),
            None => PathBuf::from(&self.0),
        }
    }

    /// The filter of a sandbox profile that holds it and all below it.
    fn filter(&self, home: &Path) -> String {
        if let Some(names) = self.anywhere() {
            return format!("(regex #\"{}(/|$)\")", LockedPath::names(&names));
        }
        let (fixed, names) = self.split(home);
        match names.is_empty() {
            true => format!("(subpath \"{}\")", fixed.display()),
            false => format!(
                "(regex #\"{}(/|$)\")",
                LockedPath::expression(&fixed, &names)
            ),
        }
    }

    /// The filters of the folders above it, so that none is renamed and it stays that path. Of names that hold wherever
    /// they stand, those among them.
    fn above(&self, home: &Path) -> BTreeSet<String> {
        // A file beside them has no place below it, and programs replace one by a rename.
        let folders = |folder: String| {
            format!("(require-all (regex #\"{folder}$\") (vnode-type DIRECTORY))")
        };
        if let Some(names) = self.anywhere() {
            return (1..names.len())
                .map(|count| folders(LockedPath::names(&names[..count])))
                .collect();
        }
        let (fixed, names) = self.split(home);
        let own = usize::from(names.is_empty());
        let fixed_ones = fixed
            .ancestors()
            .skip(own)
            .filter(|path| path.parent().is_some());
        let mut above: BTreeSet<String> = fixed_ones
            .map(|path| format!("(literal \"{}\")", path.display()))
            .collect();
        above.extend((1..names.len()).map(|count| {
            folders(match names[count - 1] {
                "**" => LockedPath::expression(&fixed, &names[..count - 1]) + "/.*",
                _ => LockedPath::expression(&fixed, &names[..count]),
            })
        }));
        above
    }
}

/// Why no lock is laid by a table that reads.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum TableFault {
    /// An open path of the readers that the profile could not open.
    #[error(
        "`{0}` of `[lock.readers] open` holds a `*`, lies in no place or in one with a `*`"
    )]
    Open(LockedPath),
    /// A path kept from the readers that would keep the switch from them too.
    #[error(
        "`{0}` of `[lock.readers] kept` holds the lock's own switch, so nobody under a lock could switch it off"
    )]
    Kept(LockedPath),
    /// A port named twice.
    #[error("port {0} stands twice in `[lock] ports`")]
    Port(NonZeroU16),
    /// A variable with two values.
    #[error("`{0}` stands in `[lock.vars]` and in `[lock.kept_vars]`")]
    Variable(Variable),
}

/// What the laying says of a place.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum Remark {
    /// Nothing stands there. It is held all the same, so nothing is made there under the lock.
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
}

/// A path of the table that stood when the lock was laid and is gone.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[error(
    "{0} stood there and is gone: write its new place into the table, or take its line out"
)]
pub struct Gone(pub LockedPath);

/// Something that the table closes and that can be read under the lock all the same, so that a person has to decide.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum Gap {
    /// A file in it has a second name, by which it reads under the lock too: the place is held, and that file is not.
    #[error("{place}: {} has a second name, by which it can still be read", file.display())]
    SecondName {
        /// The place.
        place: LockedPath,
        /// The file.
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

/// Hands `each` everything at or below the real paths `roots` but the folders, links as links.
fn each_below(
    roots: &[PathBuf],
    mut each: impl FnMut(PathBuf, fs::Metadata) -> io::Result<()>,
) -> io::Result<()> {
    let mut left = roots.to_vec();
    while let Some(path) = left.pop() {
        // A program at work may take a file away between the listing and the look at it.
        let Some(meta) = fs::symlink_metadata(&path).if_there().of(&path)? else {
            continue;
        };
        if !meta.is_dir() {
            each(path, meta)?;
            continue;
        }
        for entry in fs::read_dir(&path)
            .if_there()
            .of(&path)?
            .into_iter()
            .flatten()
        {
            left.push(entry.of(&path)?.path());
        }
    }
    Ok(())
}

/// What a look through a place found.
#[derive(Default)]
struct Looked {
    /// Each file with more than one name.
    second: Vec<PathBuf>,
    /// Each symbolic link that leads out of the place.
    out: Vec<PathBuf>,
}

impl Looked {
    /// A look at everything at or below the real paths `roots`; a link to something in `held` does not lead out.
    fn through(roots: &[PathBuf], held: &[&Path]) -> io::Result<Looked> {
        let mut looked = Looked::default();
        each_below(roots, |path, meta| {
            if meta.is_symlink() {
                // One that leads nowhere reads nothing.
                let leads = path.canonicalize().if_there().of(&path)?;
                if leads.is_some_and(|to| !held.iter().any(|root| to.starts_with(root))) {
                    looked.out.push(path);
                }
            } else if meta.nlink() > 1 {
                looked.second.push(path);
            }
            Ok(())
        })?;
        looked.second.sort();
        looked.out.sort();
        Ok(looked)
    }
}

/// What no locked command removes: each closed or kept path and all below it.
pub struct Unremovable(RegexSet);

impl Unremovable {
    /// Whether `path` is one of them.
    pub fn holds(&self, path: &Path) -> bool {
        self.0.is_match(&path.to_string_lossy())
    }
}

/// A link in a folder whose path holds none.
trait Leads {
    /// The path that its text `to` names. None where a `..` follows a name: what that climbs from is the end of the name,
    /// which may be a link itself.
    fn leads(&self, to: &Path) -> Option<PathBuf>;
}

impl Leads for Path {
    fn leads(&self, to: &Path) -> Option<PathBuf> {
        let climbs = |part: &Component<'_>| *part == Component::ParentDir;
        let up = to.components().take_while(climbs).count();
        let below: PathBuf = to.components().skip(up).collect();
        let from = self.parent()?.ancestors().nth(up)?;
        let plain = !below.components().any(|part| climbs(&part));
        plain.then(|| from.join(below))
    }
}

impl Lock {
    /// Whether no locked command writes to `path`, in `home`, or below it.
    pub fn keeps(&self, path: &Path, home: &Path) -> bool {
        self.kept.iter().any(|kept| kept.holds(path, home))
    }

    /// Whether no locked command can change what stands in `folder`, a folder in the real path `home`: neither the folder nor
    /// the end of a link in it leads through another link, both are kept, and no file there has a second name.
    pub fn keeps_whole(&self, folder: &Path, home: &Path) -> io::Result<bool> {
        let straight = |path: &Path| -> io::Result<bool> {
            let real = path.canonicalize().if_there().of(path)?;
            Ok(real.is_some_and(|real| real == path) && self.keeps(path, home))
        };
        if !straight(folder)? {
            return Ok(false);
        }
        let mut whole = true;
        each_below(&[folder.to_owned()], |path, meta| {
            let end = match meta.is_symlink() {
                true => {
                    let to = fs::read_link(&path).of(&path)?;
                    let Some(end) = path.leads(&to) else {
                        whole = false;
                        return Ok(());
                    };
                    if !straight(&end)? {
                        whole = false;
                        return Ok(());
                    }
                    end.metadata().of(&end)?
                }
                false => meta,
            };
            whole &= end.is_dir() || end.nlink() == 1;
            Ok(())
        })?;
        Ok(whole)
    }

    /// What no locked command removes in `home`, read once for many paths.
    pub fn unremovable(&self, home: &Path) -> Result<Unremovable, regex::Error> {
        let paths = self.places.iter().chain(&self.kept);
        RegexSet::new(paths.map(|path| path.unremovable(home))).map(Unremovable)
    }

    /// The closed place that `folder`, by its path without links, lies in or holds; none where it is clear of all. It goes
    /// through the names in the folder and follows no link: where one leads is closed by its own path.
    pub fn closes(&self, folder: &Path, home: &Path) -> io::Result<Option<&LockedPath>> {
        let lower = |path: &Path| PathBuf::from(path.to_string_lossy().to_lowercase());
        let whole = lower(folder);
        let holds = |place: &&LockedPath| {
            // What is not there yet may come.
            place.holds(folder, home) || lower(&place.split(home).0).starts_with(&whole)
        };
        if let Some(place) = self.places.iter().find(holds) {
            return Ok(Some(place));
        }
        let mut folders = vec![folder.to_owned()];
        while let Some(folder) = folders.pop() {
            for entry in fs::read_dir(&folder).of(&folder)? {
                let entry = entry.of(&folder)?;
                let path = entry.path();
                if let Some(place) = self.places.iter().find(|one| one.holds(&path, home))
                {
                    return Ok(Some(place));
                }
                if entry.file_type().of(&path)?.is_dir() {
                    folders.push(path);
                }
            }
        }
        Ok(None)
    }

    /// Its closed and kept paths that name one thing each. Behind a `*` things come and go.
    fn fixed(&self) -> impl Iterator<Item = &LockedPath> {
        let paths = self.places.iter().chain(&self.kept);
        paths.filter(|path| !path.0.contains('*'))
    }

    /// The rules that close port 22 of this machine and the ports it names to a locked command. `localhost` is each
    /// address of it but for an IPv4 one written as IPv6, which only `*` matches: so they are closed over IPv6 to other
    /// machines too.
    fn closed_ports(&self) -> String {
        [22].into_iter()
            .chain(self.ports.iter().map(|port| port.get()))
            .map(|port| {
                format!(
                    "(deny network-outbound (remote ip \"localhost:{port}\"))\n(deny network-outbound (remote tcp6 \"*:{port}\"))\n"
                )
            })
            .collect()
    }

    /// Why no lock is laid by this table in `home`; none where it is sound. What the table shows by itself comes before
    /// what the links in `home` make of it, which may not read.
    pub fn fault(&self, home: &Path) -> io::Result<Option<TableFault>> {
        let open = self.readers.iter().flat_map(|readers| &readers.open);
        for path in open {
            let held = self
                .places
                .iter()
                .any(|place| place.holds(&path.spelled(home), home));
            // A place with a `*` closes again behind the open paths, so it would close this one too.
            let starred = self.places.iter().any(|place| {
                place.0.contains('*') && place.holds(&path.spelled(home), home)
            });
            if path.0.contains('*') || !held || starred {
                return Ok(Some(TableFault::Open(path.clone())));
            }
        }
        if let Some(twice) = self
            .ports
            .iter()
            .enumerate()
            .find_map(|(at, port)| self.ports[..at].contains(port).then_some(port))
        {
            return Ok(Some(TableFault::Port(*twice)));
        }
        if let Some(twice) = self
            .kept_vars
            .keys()
            .find(|name| self.vars.contains_key(name))
        {
            return Ok(Some(TableFault::Variable(twice.clone())));
        }
        let switch = LockedPath::at(&LockFolder::below(&Home::at(home)).join(SWITCH))?;
        let kept = || self.readers.iter().flat_map(|readers| &readers.kept);
        let spelled = switch.spelled(home);
        if let Some(path) = kept().find(|path| path.closes(&spelled, home)) {
            return Ok(Some(TableFault::Kept(path.clone())));
        }
        // By its real path too: the profile closes the real one of each `kept`.
        let mut switches = switch.reals(home)?;
        switches.insert(switch);
        for path in kept() {
            let real = path.reals(home)?;
            let holds = |one: &LockedPath| {
                switches
                    .iter()
                    .any(|switch| one.closes(&switch.spelled(home), home))
            };
            if holds(path) || real.iter().any(holds) {
                return Ok(Some(TableFault::Kept(path.clone())));
            }
        }
        Ok(None)
    }

    /// The lock with the places it can hold in `home`, each of its paths by its real one too, and what there is to say of
    /// them. It looks at the places alone, at nothing in them: [`Lock::gaps`] does.
    pub fn standing(mut self, home: &Path) -> io::Result<(Lock, Vec<Remark>)> {
        if let Some(fault) = self.fault(home)? {
            return Err(io::Error::new(io::ErrorKind::InvalidData, fault));
        }
        let mut said = Vec::new();
        let mut places = Vec::new();
        for place in self.places {
            let stands = place.stands(home)?;
            if stands.is_empty() && !place.is_deep() {
                said.push(Remark::Missing(place.clone()));
            }
            let linked = stands.iter().filter(|(path, real)| path != real);
            said.extend(linked.map(|(_, real)| Remark::Linked {
                place: place.clone(),
                real: real.clone(),
            }));
            places.extend(place.real(home, &stands)?);
            places.push(place);
        }
        self.places = places;
        let readers = self.readers.iter_mut().flat_map(|readers| {
            [&mut readers.open, &mut readers.kept, &mut readers.outside]
        });
        for paths in [&mut self.kept, &mut self.outside]
            .into_iter()
            .chain(readers)
        {
            let mut real = Vec::new();
            for path in paths.iter() {
                real.extend(path.reals(home)?);
            }
            paths.extend(real);
        }
        let readers = self
            .readers
            .iter_mut()
            .map(|readers| &mut readers.free_programs);
        for programs in [&mut self.free_programs].into_iter().chain(readers) {
            let mut free = Vec::new();
            for OnePath(path) in programs.iter() {
                for real in path.reals(home)? {
                    let one = OnePath::try_from(real);
                    free.push(
                        one.map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?,
                    );
                }
            }
            programs.extend(free);
        }
        Ok((self, said))
    }

    /// What of the table's places in `home` reads under the lock too, but for what the table calls harmless. It goes
    /// through all there is in each, which takes seconds where they hold many files: it looks at names, links and counts
    /// alone and opens no file. What stands at any depth it takes from `walked`, the paths that a walk found.
    pub fn gaps(&self, home: &Path, walked: &[PathBuf]) -> io::Result<Vec<Gap>> {
        let mut there = Vec::new();
        for place in &self.places {
            // Each by the path it was found at: a link there leads out of the place itself.
            let deep = walked
                .iter()
                .filter(|path| place.is_deep() && place.holds(path, home));
            let stands = place.stands(home)?.into_iter().map(|(_, real)| real);
            there.push((place, stands.chain(deep.cloned()).collect::<Vec<PathBuf>>()));
        }
        let held: Vec<&Path> = there
            .iter()
            .flat_map(|(_, roots)| roots)
            .map(PathBuf::as_path)
            .collect();
        let harmless = |path: &PathBuf| {
            self.harmless
                .iter()
                .any(|OnePath(one)| one.holds(path, home))
        };
        let mut gaps = Vec::new();
        for (place, roots) in &there {
            let looked = Looked::through(roots, &held)?;
            let second = looked.second.into_iter().filter(|file| !harmless(file));
            gaps.extend(second.map(|file| Gap::SecondName {
                place: (*place).clone(),
                file,
            }));
            let out = looked.out.into_iter().filter(|link| !harmless(link));
            gaps.extend(out.map(|link| Gap::LeadsOut {
                place: (*place).clone(),
                link,
            }));
        }
        Ok(gaps)
    }
}

/// Why a lock that the table wants does not hold each member as the table says.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
pub enum Idle {
    /// Somebody switched it off, or an earlier table did.
    #[error(
        "the lock is switched off, though its table says it is on: `co lock on` puts it back"
    )]
    Off,
    /// The daemon has written no list of sessions, or none of the readers where the table has them.
    #[error(
        "a list of sessions is missing, so a member may not be under the lock meant for it: co's daemon writes it within a minute"
    )]
    Unlisted,
}

/// How the lock's switch stands, and when its profile was laid: it changes with each `co lock on` that puts the lock back
/// and with each laying.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Turned {
    off: bool,
    laid: Option<SystemTime>,
}

/// The file of the paths that stood when the lock was laid, a line each.
const STOOD: &str = "stood";

/// The file that switches the lock off while it stands.
const SWITCH: &str = "off";

/// The file of the whole lock's profile.
const PROFILE: &str = "profile.sb";

/// The signs, each a file that the profiles below it close: a line runs under that lock already where it does not read.
/// The whole lock closes both, the reading one its own alone, so a member's line in a reader's is locked whole.
const SIGNS: [&str; 2] = ["sign", "sign-read"];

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
        let folder = LockFolder::below(&Home::at(&home));
        Ok(LockFolder {
            folder: folder.canonicalize().if_there()?.unwrap_or(folder),
            home,
        })
    }

    /// Its path in `home`.
    fn below(home: &Home) -> PathBuf {
        home.state().join("lock")
    }

    /// The home that the lock's paths stand in.
    pub fn home(&self) -> &Path {
        &self.home
    }

    /// The script that starts a line, which Claude Code's `CLAUDE_CODE_SHELL_PREFIX` names.
    pub fn script(&self) -> PathBuf {
        self.folder.join("run")
    }

    /// The words that start `argv` under the whole lock, whoever asks: `argv` itself where this process runs under either lock
    /// already, as a sign then does not read. macOS starts no second one, and `argv` reads there what the process itself may.
    /// A lock whose files are not laid is an error.
    pub fn holding(&self, argv: Vec<String>) -> io::Result<Vec<String>> {
        if self.holds_this()? {
            return Ok(argv);
        }
        let profile = self.folder.join(PROFILE).display().to_string();
        let lead = [SANDBOX.to_owned(), "-f".to_owned(), profile];
        Ok(lead.into_iter().chain(argv).collect())
    }

    /// Each file co lays there for `lock`, in its order: its name, its text and its mode. Who starts under the profile of
    /// [`Own`] comes last, once that stands.
    fn files(&self, lock: &Lock) -> io::Result<Vec<(&'static str, String, u32)>> {
        // Neither a name nor a path can hold a quote.
        let vars = lock.vars.iter().map(|(Variable(name), OnePath(path))| {
            let path = path.spelled(&self.home);
            format!("export {name}='{}'\n", path.display())
        });
        let own = lock.kept_vars.iter().map(|(Variable(name), value)| {
            format!("  export {name}={}\n", value.quoted(&self.home))
        });
        let names = lock.readers.as_ref().is_some_and(|one| one.who.is_some());
        let script = include_str!("lock/run.sh")
            .replace("@READS@", if names { ":" } else { "listed readers" })
            .replace("@FOLDER@", &self.folder.to_string_lossy())
            .replace("@OWN_VARS@\n", &own.collect::<String>())
            .replace("@VARS@\n", &vars.collect::<String>());
        let own = self.own_profile(lock);
        let own = own.map(|profile| (own::PROFILE, profile, 0o600));
        let list = lock.own_list()?.map(|list| (own::LIST, list, 0o600));
        let files = [
            (PROFILE, self.profile(lock), 0o600),
            ("profile-read.sb", self.reading(lock), 0o600),
            (SIGNS[0], "read outside the lock alone\n".to_owned(), 0o600),
            (SIGNS[1], "read outside the lock alone\n".to_owned(), 0o600),
        ];
        let script = ("run", script, 0o700);
        let files = files.into_iter().chain(own).chain([script]);
        Ok(files.chain(list).collect())
    }

    /// Whether this process runs under either lock: then a sign does not read. One that is not laid is an error.
    pub fn holds_this(&self) -> io::Result<bool> {
        for sign in SIGNS {
            match fs::read(self.folder.join(sign)) {
                Ok(_) => {}
                Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {
                    return Ok(true);
                }
                Err(error) => return Err(error),
            }
        }
        Ok(false)
    }

    /// Lays the files of `lock` in their order: the script behind the profiles and the signs, which it asks for, and the list of
    /// [`Own`] last. A lock whose table says it is off is switched off; one that somebody switched off stays so. A file that holds its text already
    /// keeps its time, which [`LockFolder::changed_at`] tells.
    pub fn lay(&self, lock: &Lock) -> io::Result<()> {
        fs::create_dir_all(&self.folder)?;
        if !lock.on {
            self.switch(false)?;
        }
        let stood = self.stood()?;
        let mut stands = String::new();
        for path in lock.fixed() {
            // One that is gone stays on the list until it is back or its line leaves the table.
            if stood.contains(path) || !path.stands(&self.home)?.is_empty() {
                stands += &format!("{path}\n");
            }
        }
        self.folder.join(STOOD).replace_with(stands.as_bytes())?;
        for file in self.left(lock) {
            fs::remove_file(file).if_there()?;
        }
        for (name, text, mode) in self.files(lock)? {
            let file = self.folder.join(name);
            let stands = fs::metadata(&file).if_there()?;
            let kept = stands.is_some_and(|stands| stands.mode() & 0o7777 == mode)
                && fs::read_to_string(&file).is_ok_and(|stands| stands == text);
            if !kept {
                file.replace_as(text.as_bytes(), mode)?;
            }
        }
        Ok(())
    }

    /// When a file that co lays for `lock` changed last: what began before runs under another lock, or none. The files of
    /// [`Own`] are left out: no session runs under them, and each start of a program asks for them anew.
    pub fn changed_at(&self, lock: &Lock) -> io::Result<SystemTime> {
        let mut last = SystemTime::UNIX_EPOCH;
        let files = self.files(lock)?.into_iter().map(|(name, ..)| name);
        for name in files.filter(|name| !own::FILES.contains(name)) {
            last = last.max(fs::metadata(self.folder.join(name))?.modified()?);
        }
        Ok(last)
    }

    /// The paths that stood when a lock was laid.
    fn stood(&self) -> io::Result<BTreeSet<LockedPath>> {
        let lines = fs::read_to_string(self.folder.join(STOOD))
            .if_there()?
            .unwrap_or_default();
        let read = lines.lines().map(str::parse).collect::<Result<_, _>>();
        read.map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
    }

    /// The paths of `lock` that stood when it was laid and are gone.
    pub fn gone(&self, lock: &Lock) -> io::Result<Vec<Gone>> {
        let stood = self.stood()?;
        let mut gone = Vec::new();
        for path in lock.fixed().filter(|path| stood.contains(path)) {
            if path.stands(&self.home)?.is_empty() {
                gone.push(Gone(path.clone()));
            }
        }
        Ok(gone)
    }

    /// Why `lock` may not hold each member as its table says; none where it does, or is meant to be off.
    pub fn idle(&self, lock: &Lock) -> io::Result<Option<Idle>> {
        let stands = |name: &str| self.folder.join(name).try_exists();
        Ok(match lock.on {
            true if stands(SWITCH)? => Some(Idle::Off),
            true if !stands("sessions")? => Some(Idle::Unlisted),
            true if lock.readers.is_some() && !stands("readers")? => Some(Idle::Unlisted),
            _ => None,
        })
    }

    /// Each file that stands otherwise than co lays it for `lock`, or that an earlier table left.
    pub fn unlike(&self, lock: &Lock) -> io::Result<Vec<PathBuf>> {
        let mut unlike = Vec::new();
        for file in self.left(lock) {
            if file.try_exists()? {
                unlike.push(file);
            }
        }
        for (name, text, mode) in self.files(lock)? {
            let path = self.folder.join(name);
            let Some(meta) = fs::metadata(&path).if_there()? else {
                unlike.push(path);
                continue;
            };
            // A sign does not read under a lock, so its length stands for its text.
            let text_stands = match SIGNS.contains(&name) {
                true => meta.len() == text.len() as u64,
                false => fs::read(&path)? == text.as_bytes(),
            };
            let stands = text_stands && meta.permissions().mode() & 0o777 == mode;
            if !stands {
                unlike.push(path);
            }
        }
        Ok(unlike)
    }

    /// Writes down the sessions whose commands are locked, by their ids.
    pub fn sessions<'s>(&self, ids: impl IntoIterator<Item = &'s str>) -> io::Result<()> {
        self.list("sessions", ids)
    }

    /// Writes down the sessions whose commands start under the lock that closes reading alone, by their ids.
    pub fn readers<'s>(&self, ids: impl IntoIterator<Item = &'s str>) -> io::Result<()> {
        self.list("readers", ids)
    }

    /// Writes down the sessions whose commands start under no lock, by their ids.
    pub fn free<'s>(&self, ids: impl IntoIterator<Item = &'s str>) -> io::Result<()> {
        self.list("free", ids)
    }

    /// Writes the list `name` of session ids, where it stands otherwise.
    fn list<'s>(
        &self,
        name: &str,
        ids: impl IntoIterator<Item = &'s str>,
    ) -> io::Result<()> {
        let lines: String = ids.into_iter().map(|id| format!("{id}\n")).collect();
        let path = self.folder.join(name);
        if fs::read(&path)
            .if_there()?
            .is_some_and(|stands| stands == lines.as_bytes())
        {
            return Ok(());
        }
        fs::create_dir_all(&self.folder)?;
        path.replace_with(lines.as_bytes())
    }

    /// What was last done to the lock here.
    pub fn turned(&self) -> io::Result<Turned> {
        let laid = fs::metadata(self.folder.join("profile.sb")).if_there()?;
        Ok(Turned {
            off: self.folder.join(SWITCH).try_exists()?,
            laid: laid.map(|profile| profile.modified()).transpose()?,
        })
    }

    /// Where the lock's files stand.
    pub fn path(&self) -> &Path {
        &self.folder
    }

    /// Takes the lock off for every command from now on, or puts it back.
    pub fn switch(&self, on: bool) -> io::Result<()> {
        let off = self.folder.join(SWITCH);
        match on {
            // With no spare file beside it, whose name a reader's `kept` may close.
            false => match OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&off)
            {
                Err(e)
                    if e.kind() == io::ErrorKind::AlreadyExists
                        && off.try_exists()? =>
                {
                    Ok(())
                }
                made => made.map(drop),
            },
            true => match fs::remove_file(off) {
                Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
                done => done,
            },
        }
    }

    /// The filters of a profile that hold `paths` and all below them, each after a space.
    fn filters<'p>(&self, paths: impl IntoIterator<Item = &'p LockedPath>) -> String {
        paths
            .into_iter()
            .map(|path| format!(" {}", path.filter(&self.home)))
            .collect()
    }

    /// The text of the readers' profile: no file in a place is read but those `[lock.readers]` opens, and nothing that its
    /// `kept` names is written.
    /// Folders stay listed, so a look through the places still goes. Nothing in a place, nor a folder above one, is
    /// renamed, removed, given a second name or copied whole, so no file leaves a place to be read elsewhere; what is not
    /// kept is written, the lock's own switch too. A place with a `*`, or one inside an open path, closes again behind the open
    /// ones, with the folders above it.
    fn reading(&self, lock: &Lock) -> String {
        let none = Readers {
            who: None,
            open: Vec::new(),
            kept: Vec::new(),
            outside: Vec::new(),
            free_programs: Vec::new(),
        };
        let readers = lock.readers.as_ref().unwrap_or(&none);
        let places = self.filters(&lock.places);
        let free = [
            self.filters(lock.free_programs.iter().map(|OnePath(path)| path)),
            self.filters(readers.free_programs.iter().map(|OnePath(path)| path)),
        ]
        .concat();
        let rule = |verb: &str, filters: &str| match filters {
            "" => String::new(),
            _ => format!("({verb}{filters})\n"),
        };
        let files = |filters: String| match filters.as_str() {
            "" => String::new(),
            _ => {
                format!(" (require-all (vnode-type REGULAR-FILE) (require-any{filters}))")
            }
        };
        let home = &self.home;
        let inside = |place: &LockedPath| {
            let opens = |open: &LockedPath| {
                open != place && open.holds(&place.spelled(home), home)
            };
            place.0.contains('*') || readers.open.iter().any(opens)
        };
        let shut: Vec<&LockedPath> =
            lock.places.iter().filter(|place| inside(place)).collect();
        let again = self.filters(shut.iter().copied());
        let above = |paths: &[&LockedPath]| -> String {
            let above: BTreeSet<String> =
                paths.iter().flat_map(|path| path.above(home)).collect();
            above.iter().map(|filter| format!(" {filter}")).collect()
        };
        let again_above = above(&shut);
        let places_above = above(&lock.places.iter().collect::<Vec<_>>());
        let open = self.filters(&readers.open);
        let kept = self.filters(&readers.kept);
        let kept_above = above(&readers.kept.iter().collect::<Vec<_>>());
        [
            "(version 1)\n(allow default)\n".to_owned(),
            rule("deny file-read-data", &files(places.clone())),
            rule(
                "deny file-write-unlink file-link",
                &format!("{places}{places_above}"),
            ),
            rule("deny network-outbound", &places),
            rule(
                "allow file-read-data file-write-unlink file-link network-outbound",
                &open,
            ),
            rule("deny file-read-data", &files(again.clone())),
            rule(
                "deny file-write-unlink file-link",
                &format!("{again}{again_above}"),
            ),
            rule("deny network-outbound", &again),
            // An open path in a kept one is named above by the narrower operations, which go before `file-write*`.
            rule("deny file-write* file-write-unlink file-link", &kept),
            rule("deny file-write-unlink", &kept_above),
            rule("deny file-clone", &format!("{places}{places_above}")),
            "(deny file-mount)\n".to_owned(),
            lock.closed_ports(),
            format!(
                "(deny file-read-data (literal \"{}/{}\"))\n",
                self.folder.display(),
                SIGNS[1]
            ),
            rule("deny process-exec*", &self.filters(&readers.outside)),
            rule("allow process-exec* (with no-sandbox)", &free),
        ]
        .concat()
    }

    /// The text of the profile for `lock`.
    fn profile(&self, lock: &Lock) -> String {
        let deep = self.filters(lock.places.iter().filter(|place| place.is_deep()));
        let places = self.filters(lock.places.iter().filter(|place| !place.is_deep()));
        let own = self.folder.display();
        // No folder above a closed or kept place is renamed, removed or copied whole, so each path stays its path.
        let mut above: BTreeSet<String> = lock
            .places
            .iter()
            .chain(&lock.kept)
            .flat_map(|path| path.above(&self.home))
            .collect();
        let own_ones = self
            .folder
            .ancestors()
            .skip(1)
            .filter(|path| path.parent().is_some());
        above.extend(own_ones.map(|path| format!("(literal \"{}\")", path.display())));
        let above: String = above.iter().map(|filter| format!(" {filter}")).collect();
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
            // macOS goes by the rules of the narrowest operation first, and by the last of them that fits. So a place of
            // its own refuses by name what is allowed at any depth, and closes such a file in it whole. One at any depth is
            // made where none stands, and never overwritten. To macOS a rename is a removal, and a renamed file reads:
            // neither goes.
            rule("deny file*", &deep),
            rule("allow file-write* file-read-metadata", &deep),
            rule("deny file-write-data file-write-unlink", &deep),
            rule("deny file* file-write* file-read-metadata", &places),
            rule(
                "deny file-write*",
                &format!(" (subpath \"{own}\"){}", self.filters(&lock.kept)),
            ),
            rule("deny file-write-unlink", &above),
            rule("deny file-clone", &format!("{deep}{places}{above}")),
            rule("deny network-outbound", &format!("{deep}{places}")),
            format!(
                "(deny file-read-data (literal \"{own}/{}\") (literal \"{own}/{}\"))\n",
                SIGNS[0], SIGNS[1]
            ),
            rule("deny process-exec*", &self.filters(&lock.outside)),
            // A shell that this machine's own sign-in starts stands outside the lock, and so may another server of it.
            lock.closed_ports(),
            "(deny file-mount)\n(deny job-creation)\n(deny appleevent-send)\n".to_owned(),
            rule("allow appleevent-send", &steered),
            rule(
                "allow process-exec* (with no-sandbox)",
                &self.filters(lock.free_programs.iter().map(|OnePath(path)| path)),
            ),
        ]
        .concat()
    }
}
