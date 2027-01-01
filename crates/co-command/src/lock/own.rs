//! The lock of the members whose program is another vendor's: the members' lock, in which one member's own places open. The
//! profile is one text for all of them, and each start says whose places they are and which program is the member's.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fs,
    io,
    path::{
        Path,
        PathBuf,
    },
};

use co_core::{
    IfThere as _,
    MemberName,
    SANDBOX,
    StartLead,
};
use serde::{
    Deserialize,
    Serialize,
};
use thiserror::Error;

use super::{
    Lock,
    LockFolder,
    LockedMembers,
    LockedPath,
    LockedPathError,
    OnePath,
    OwnValue,
    SIGNS,
    SWITCH,
    Variable,
    writing::Followed,
};

/// The file of the profile.
pub(crate) const PROFILE: &str = "profile-own.sb";

/// The file that says who starts under it.
pub(crate) const LIST: &str = "own.json";

/// Both, in the order in which they go.
pub(crate) const FILES: [&str; 2] = [LIST, PROFILE];

/// The name in a path of the table that stands for the member's.
const OF_NAME: &str = "{name}";

/// `[lock.own]`: who starts under the lock with places of its own, and which these are.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Own {
    /// Whose program starts under it, each by its name.
    pub who: LockedMembers,
    /// What the member's program and its commands write, though `kept` closes it to all others.
    #[serde(default)]
    pub writes: Vec<OwnPath>,
    /// The homes of the member's program, with its settings: the program writes there, and its commands read.
    #[serde(default)]
    pub homes: Vec<OwnPath>,
    /// What the member's program reads and writes, and nobody else does: `places` closes it.
    #[serde(default)]
    pub sign_in: Vec<OwnPath>,
}

/// A path of the lock with the member's name in it.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(try_from = "String")]
pub struct OwnPath(LockedPath);

/// A text that is no path of a member's own.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum OwnPathError {
    /// It is no path of the lock.
    #[error(transparent)]
    Path(#[from] LockedPathError),
    /// It would be the same for each member.
    #[error("`{0}` holds `{OF_NAME}` nowhere as a whole name, or a brace beside it")]
    Shared(String),
}

impl TryFrom<String> for OwnPath {
    type Error = OwnPathError;

    fn try_from(text: String) -> Result<OwnPath, OwnPathError> {
        let OnePath(path) = text.parse()?;
        let (named, others): (Vec<&str>, Vec<&str>) =
            text.split('/').partition(|name| *name == OF_NAME);
        match named.is_empty() || others.iter().any(|name| name.contains(['{', '}'])) {
            true => Err(OwnPathError::Shared(text)),
            false => Ok(OwnPath(path)),
        }
    }
}

impl OwnPath {
    /// It for the member `name`.
    fn of(&self, name: &MemberName) -> LockedPath {
        LockedPath(self.0.0.replace(OF_NAME, name.as_str()))
    }

    /// A path of the profile, the member's name a parameter in it.
    fn path(path: &Path) -> String {
        let text = path.to_string_lossy();
        let parts: Vec<String> = text
            .split(OF_NAME)
            .map(|part| format!("\"{part}\""))
            .collect();
        format!("(string-append {})", parts.join(" (param \"NAME\") "))
    }

    /// An expression of the profile, the member's name a parameter in it.
    fn pattern(expression: &str) -> String {
        let parts: Vec<String> = expression
            .split(&regex::escape(OF_NAME))
            .map(|part| format!("#\"{part}\""))
            .collect();
        format!(
            "(regex (string-append {}))",
            parts.join(" (regex-quote (param \"NAME\")) ")
        )
    }

    /// The filter that holds it and all below it.
    fn filter(&self, home: &Path) -> String {
        let (fixed, names) = self.0.split(home);
        match names.is_empty() {
            true => format!("(subpath {})", OwnPath::path(&fixed)),
            false => {
                OwnPath::pattern(&(LockedPath::expression(&fixed, &names) + "(/|$)"))
            }
        }
    }

    /// The filters of the folders on the way to it up to its first name with a `*`, and its own where `itself` says so.
    fn folders(&self, home: &Path, itself: bool) -> Vec<String> {
        let (fixed, names) = self.0.split(home);
        fixed
            .ancestors()
            .skip(usize::from(names.is_empty() && !itself))
            .filter(|path| path.parent().is_some())
            .map(|path| format!("(literal {})", OwnPath::path(path)))
            .collect()
    }
}

/// Why no lock is laid by `[lock.own]`.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum OwnFault {
    /// A path that is written by every member already.
    #[error("`{0}` of `[lock.own]` lies in no path of `[lock] kept`")]
    Unkept(LockedPath),
    /// A path that every member reads already.
    #[error("`{0}` of `[lock.own] sign_in` lies in no path of `[lock] places`")]
    Unclosed(LockedPath),
    /// A member whose program could not write where it starts.
    #[error(
        "{name} works in {}, which no path of `[lock.own] writes` holds",
        work.display()
    )]
    Work {
        /// The member.
        name: MemberName,
        /// Its work folder.
        work: PathBuf,
    },
    /// A program that a command could put its own in the place of, and so read the sign-in.
    #[error(
        "the program {} has to lie in a path of `[lock] kept`, and in none of `[lock.own] writes`",
        .0.display()
    )]
    Program(PathBuf),
    /// A name of `who` that no member in another vendor's program has.
    #[error("`{0}` of `[lock.own] who` has no row in build/harness.toml")]
    Nobody(String),
}

impl Own {
    /// Why no lock is laid by it beside `lock` in `home`, for the work folders of `members` and the `programs` that they start,
    /// whomever `who` names of them.
    fn fault(
        &self,
        lock: &Lock,
        home: &Path,
        members: &BTreeMap<MemberName, PathBuf>,
        programs: &[PathBuf],
    ) -> Option<OwnFault> {
        for program in programs {
            // Whoever replaces a link on the way, or makes what it names, names what starts.
            let Followed { links, end } = Followed::of(program);
            for path in links.into_iter().chain([end]) {
                let written = members.keys().any(|name| {
                    let mut writes = self.writes.iter().map(|path| path.of(name));
                    writes.any(|written| written.holds(&path, home))
                });
                if written || !lock.keeps(&path, home) {
                    return Some(OwnFault::Program(path));
                }
            }
        }
        for (name, work) in members {
            let kept = self.writes.iter().chain(&self.homes);
            for path in kept.map(|path| path.of(name)) {
                if !lock.keeps(&path.spelled(home), home) {
                    return Some(OwnFault::Unkept(path));
                }
            }
            for path in self.sign_in.iter().map(|path| path.of(name)) {
                let spelled = path.spelled(home);
                if !lock.places.iter().any(|place| place.closes(&spelled, home)) {
                    return Some(OwnFault::Unclosed(path));
                }
            }
            let mut writes = self.writes.iter().map(|path| path.of(name));
            if !writes.any(|path| path.holds(work, home)) {
                return Some(OwnFault::Work {
                    name: name.clone(),
                    work: work.clone(),
                });
            }
        }
        let known =
            |named: &&String| members.keys().any(|name| name.as_str() == named.as_str());
        let nobody = self.who.listed().iter().find(|named| !known(named))?;
        Some(OwnFault::Nobody(nobody.clone()))
    }
}

/// What a start goes by, as it was laid: no change of the table, and no fault of it, moves a start before the next laying. A
/// key that a later version adds is passed over.
#[derive(Serialize, Deserialize)]
struct OwnList {
    /// Whose program starts under the profile.
    who: LockedMembers,
    /// `[lock.vars]`.
    vars: BTreeMap<Variable, OnePath>,
    /// `[lock.kept_vars]`, the member's place open in each.
    kept_vars: BTreeMap<Variable, OwnValue>,
}

impl Lock {
    /// The text of the list that each start goes by; none without `[lock.own]`.
    pub(crate) fn own_list(&self) -> io::Result<Option<String>> {
        let list = self.own.as_ref().map(|own| OwnList {
            who: own.who.clone(),
            vars: self.vars.clone(),
            kept_vars: self.kept_vars.clone(),
        });
        Ok(list
            .map(|list| serde_json::to_string_pretty(&list))
            .transpose()?)
    }

    /// Why its `[lock.own]` opens nothing in `home` for the members of other vendors' programs, each with its work folder, and
    /// for the `programs`; none where it is sound, or not there.
    pub fn own_fault(
        &self,
        home: &Path,
        members: &BTreeMap<MemberName, PathBuf>,
        programs: &[PathBuf],
    ) -> Option<OwnFault> {
        self.own.as_ref()?.fault(self, home, members, programs)
    }
}

/// Whose program starts: its name, and the id that stands for it in `[lock.kept_vars]`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Started {
    /// The member.
    pub name: MemberName,
    /// The id of its session.
    pub session: String,
}

/// Why a program that the table locks does not start.
#[derive(Debug, Error)]
pub enum Unlocked {
    /// A part of the lock is not there.
    #[error(
        "{} is missing, so its program does not start: `co settings lay --lock` lays the lock",
        .0.display()
    )]
    Missing(PathBuf),
    /// This process runs under a lock, and macOS starts no second one in it.
    #[error(
        "it runs under a lock itself, and macOS starts no program under a second one"
    )]
    Within,
    /// A part of the lock, or the program, did not read.
    #[error("{}: {source}", path.display())]
    Unread {
        /// Its path.
        path: PathBuf,
        /// Why.
        source: io::Error,
    },
}

impl LockFolder {
    /// What a start of `program` begins with for the member `started`, as the lock was laid last.
    pub fn own(&self, started: &Started, program: &Path) -> Result<StartLead, Unlocked> {
        let name = started.name.as_str();
        let unread = |path: &Path| {
            let path = path.to_owned();
            move |source| Unlocked::Unread { path, source }
        };
        let list = self.folder.join(LIST);
        let Some(text) = fs::read(&list).if_there().map_err(unread(&list))? else {
            return Ok(StartLead::default());
        };
        let laid: OwnList = serde_json::from_slice(&text)
            .map_err(io::Error::from)
            .map_err(unread(&list))?;
        // `who` names members, and no role.
        if !laid.who.holds(name, name) {
            return Ok(StartLead::default());
        }
        let off = self.folder.join(SWITCH);
        if off.try_exists().map_err(unread(&off))? {
            return Ok(StartLead::default());
        }
        let profile = self.folder.join(PROFILE);
        let signs = SIGNS.map(|sign| self.folder.join(sign));
        for part in [Path::new(SANDBOX), &profile, &signs[0], &signs[1]] {
            if !part.try_exists().map_err(unread(part))? {
                return Err(Unlocked::Missing(part.to_owned()));
            }
        }
        if self.holds_this().map_err(unread(&self.folder))? {
            return Err(Unlocked::Within);
        }
        // macOS knows a process by the real path of its program.
        let program = program.canonicalize().map_err(unread(program))?;
        let words = [
            SANDBOX.to_owned(),
            "-D".to_owned(),
            format!("NAME={name}"),
            "-D".to_owned(),
            format!("PROGRAM={}", program.display()),
            "-f".to_owned(),
            profile.display().to_string(),
        ];
        let shared = laid.vars.iter().map(|(Variable(name), OnePath(path))| {
            (name.clone(), path.spelled(&self.home).display().to_string())
        });
        let own = laid.kept_vars.iter().map(|(Variable(name), value)| {
            (name.clone(), value.spelled(&self.home, &started.session))
        });
        Ok(StartLead {
            words: words.into(),
            vars: shared.chain(own).collect(),
        })
    }

    /// The files that a table with `[lock.own]` laid, and `lock` has none: the list goes first, so that no start looks for a
    /// profile that is gone.
    pub(crate) fn left(&self, lock: &Lock) -> Vec<PathBuf> {
        match lock.own {
            Some(_) => Vec::new(),
            None => FILES.map(|name| self.folder.join(name)).into(),
        }
    }

    /// The text of the profile for `lock`; none without `[lock.own]`. It is the members' own, then the rules that open and
    /// close again. Of two rules macOS goes by the one that names the narrower operation, then by the later one, so each
    /// names every operation that one before it does.
    pub(crate) fn own_profile(&self, lock: &Lock) -> Option<String> {
        let own = lock.own.as_ref()?;
        let home = &self.home;
        let filters = |paths: &[OwnPath]| -> String {
            let filters = paths.iter().map(|path| format!(" {}", path.filter(home)));
            filters.collect()
        };
        let (homes, sign_in) = (filters(&own.homes), filters(&own.sign_in));
        let rule = |verb: &str, filters: &str| match filters {
            "" => String::new(),
            _ => format!("({verb}{filters})\n"),
        };
        let program = "(process-path (param \"PROGRAM\"))";
        let for_program = |verb: &str, filters: &str| match filters {
            "" => String::new(),
            _ => format!("({verb} (require-all (require-any{filters}) {program}))\n"),
        };
        let places = self.filters(&lock.places);
        let named = self.filters(lock.places.iter().filter(|place| !place.is_deep()));
        // Below the start of a place at any depth with a `*` the members' profile holds each folder. Here it closes the files
        // alone, so that programs make and remove folders as in any home.
        let fixed = lock
            .places
            .iter()
            .filter(|place| !place.is_deep() || place.anywhere().is_some());
        let mut stay: BTreeSet<String> =
            fixed.flat_map(|place| place.above(home)).collect();
        let folders = own.writes.iter().chain(&own.homes);
        stay.extend(folders.flat_map(|path| path.folders(home, true)));
        stay.extend(
            own.sign_in
                .iter()
                .flat_map(|path| path.folders(home, false)),
        );
        let stay: String = stay.iter().map(|filter| format!(" {filter}")).collect();
        let changes = "file-write* file-write-unlink";
        let started = "(literal (param \"PROGRAM\"))";
        let text = [
            self.profile(lock),
            rule(&format!("allow {changes}"), &filters(&own.writes)),
            rule(&format!("deny {changes}"), &homes),
            for_program(&format!("allow {changes}"), &homes),
            rule("deny file-write-unlink", &places),
            rule("deny file-write*", &named),
            for_program(
                "allow file* file-read-metadata file-write* file-write-data file-write-unlink",
                &sign_in,
            ),
            rule("deny file-write-unlink", &stay),
            format!("(deny process-exec* {started})\n"),
            format!(
                "(allow process-exec* (require-all {started} (process-path \"{SANDBOX}\")))\n"
            ),
        ];
        Some(text.concat())
    }
}
