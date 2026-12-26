//! Where the rules with a `**` close a path now, listed ahead: one line has no time to look at every depth.

use std::{
    ffi::OsString,
    fs::{
        self,
        File,
        Metadata,
    },
    io,
    os::unix::fs::MetadataExt as _,
    path::{
        Component,
        Path,
        PathBuf,
    },
    time::Duration,
};

use co_command::lock::{
    Lock,
    LockedPath,
};
use co_core::{
    Globs,
    IfThere as _,
    Refusal,
    Replace as _,
};
use jiff::{
    SignedDuration,
    Timestamp,
};
use serde::{
    Deserialize,
    Serialize,
};

use super::{
    Closed,
    Disk,
    Rule,
    WILDCARDS,
    folders::{
        Course,
        Folders,
        Last,
        Walk,
    },
    is_deep,
    kinds::Kinds,
};

/// The list, in the daemon's own folder.
const FILE: &str = "closed-places.json";
/// A list says nothing past this age.
const OLD: SignedDuration = SignedDuration::from_hours(2);
/// The folders that no walk goes into: what a build, a package manager or git keeps there is too much to read each
/// hour. The list says nothing about a search inside one.
const PASSED: [&str; 3] = [".git", "node_modules", "target"];

/// Whether the numbers of files only grow. Linux gives them out again, and there nobody sets when a folder was made.
const NUMBERS: bool = cfg!(target_os = "macos");

/// What a rule closes at any depth.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Deep {
    /// The folder that its `**` stands in.
    start: PathBuf,
    /// The end of each closed path, in small letters.
    rest: String,
    /// Whether all that lies in such a path is closed too.
    folder: bool,
}

impl Deep {
    /// What `rule` closes at any depth; none for one that has no `**`, or a wildcard before it.
    fn of(rule: &Rule) -> Option<Deep> {
        Deep::at(&rule.path, rule.folder)
    }

    /// The same for a `path` as a rule spells it, and for all in it where it is a `folder`.
    fn at(path: &Path, folder: bool) -> Option<Deep> {
        let path = path.to_string_lossy();
        let mut parts = path.split('/').filter(|part| !part.is_empty());
        let start: PathBuf = parts.by_ref().take_while(|part| !is_deep(part)).collect();
        let rest = parts.collect::<Vec<_>>().join("/").to_lowercase();
        let known = !rest.is_empty() && !start.to_string_lossy().contains(WILDCARDS);
        known.then(|| Deep {
            start: Path::new("/").join(start),
            rest,
            folder,
        })
    }
}

/// A [`Deep`] with its patterns read.
struct Sought {
    deep: Deep,
    /// The last part of its end: most names fail here, before the slower match.
    last: Globs,
    ends: Globs,
}

impl Sought {
    fn of(deep: Deep) -> Result<Sought, Refusal> {
        let last = deep.rest.rsplit('/').next().unwrap_or_default().to_owned();
        Ok(Sought {
            last: Globs::try_from(vec![last]).map_err(Refusal::of)?,
            ends: ending(&deep.rest).map_err(Refusal::of)?,
            deep,
        })
    }

    fn closes(&self, path: &Path, name: &str) -> bool {
        self.last.holds(name)
            && path.strip_prefix(&self.deep.start).is_ok_and(|below| {
                self.ends.holds(&below.to_string_lossy().to_lowercase())
            })
    }
}

/// The paths at any depth that end in `rest`.
pub(crate) fn ending(
    rest: &str,
) -> Result<Globs, <Globs as TryFrom<Vec<String>>>::Error> {
    Globs::try_from(vec![format!("**/{rest}")])
}

/// A closed path.
#[derive(Serialize, Deserialize)]
struct Place {
    path: PathBuf,
    /// What a folder closed with all that is in it holds, where that can be said.
    kinds: Option<Kinds>,
}

/// A file that was made as a walk began. macOS gives each new file and folder a higher number than all before it, and no
/// copy that keeps the times of what it copies keeps the number.
#[derive(Serialize, Deserialize)]
struct Mark {
    device: u64,
    number: u64,
}

impl Mark {
    /// One made now in the daemon's folder `state`, which it leaves as it was.
    fn make(state: &Path) -> io::Result<Mark> {
        let file = state.join("closed-places.mark");
        fs::remove_file(&file).if_there()?;
        let made = File::create_new(&file)?.metadata()?;
        fs::remove_file(&file)?;
        Ok(Mark {
            device: made.dev(),
            number: made.ino(),
        })
    }

    /// Whether what `stands` tells of is surely older.
    fn follows(&self, stands: &Metadata) -> bool {
        stands.dev() == self.device && stands.ino() < self.number
    }
}

/// The places that the rules with a `**` close, as one walk found them.
#[derive(Serialize, Deserialize)]
pub struct Places {
    /// When the walk began.
    began: Timestamp,
    /// None where the daemon's folder was not known, or away from macOS, where the time a folder was made says it alone.
    mark: Option<Mark>,
    /// The rules it was made for.
    rules: Vec<Deep>,
    /// The folders that failed to read.
    unread: Vec<PathBuf>,
    places: Vec<Place>,
    /// The hash of the walk's tree, which lies in a file that no rule closes: one that somebody changed could keep a
    /// folder from the next walk.
    #[serde(default)]
    pub(crate) tree: String,
}

impl Places {
    /// The list in the daemon's folder `state`; none where there is none, it doesn't read or it is too old at `now`.
    pub fn read(state: &Path, now: Timestamp) -> Option<Places> {
        let places = Places::left(state)?;
        let age = now.duration_since(places.began);
        (!age.is_negative() && age <= OLD).then_some(places)
    }

    /// The list in the daemon's folder `state`, however old; none where there is none or it doesn't read.
    pub(crate) fn left(state: &Path) -> Option<Places> {
        serde_json::from_slice(&fs::read(state.join(FILE)).ok()?).ok()
    }

    /// Whether the walk looked for `path`, which has a `**`.
    fn sought(&self, path: &Path) -> bool {
        Deep::at(path, false).is_some_and(|deep| {
            let mut rules = self.rules.iter();
            rules
                .any(|rule| rule.rest == deep.rest && deep.start.starts_with(&rule.start))
        })
    }

    /// Where each of them is.
    pub(crate) fn paths(&self) -> impl Iterator<Item = &Path> {
        self.places.iter().map(|place| place.path.as_path())
    }

    /// The age of the list at `now`; none where `settings`, the file that its rules stand in, changed since the walk
    /// began.
    pub fn age(&self, settings: &Metadata, now: Timestamp) -> Option<Duration> {
        let age = Duration::try_from(now.duration_since(self.began)).ok()?;
        (Places::changed(settings)? < self.began).then_some(age)
    }

    /// When what `stands` tells of last changed, its rights and its place included.
    fn changed(stands: &Metadata) -> Option<Timestamp> {
        Timestamp::new(stands.ctime(), i32::try_from(stands.ctime_nsec()).ok()?).ok()
    }

    /// Puts the list in the daemon's folder `state`, for its owner alone.
    pub fn save(&self, state: &Path) -> Result<(), Refusal> {
        let file = state.join(FILE);
        let unsaved = |why: String| Refusal::new(format!("{}: {why}", file.display()));
        let bytes = serde_json::to_vec(self).map_err(|e| unsaved(e.to_string()))?;
        file.replace_with(&bytes)
            .map_err(|e| unsaved(e.to_string()))
    }

    /// The places at any depth below `folder` that end in `rest`. None where the list doesn't say: it was made for
    /// other rules, `folder` was made since, is reached through a link or lies in one that no walk goes into, or a
    /// folder on the way or below failed to read.
    pub fn below(&self, folder: &Path, rest: &str) -> Option<Vec<PathBuf>> {
        let small = rest.to_lowercase();
        let (rule, within) = self.rules.iter().find_map(|rule| {
            let within = small.strip_prefix(&rule.rest)?;
            let known = within.is_empty() || within.starts_with('/');
            let within = rest.get(rest.len().checked_sub(within.len())?..)?;
            (known && folder.starts_with(&rule.start) && !within.contains(WILDCARDS))
                .then_some((rule, within))
        })?;
        let mut at = rule.start.clone();
        for part in folder.strip_prefix(&rule.start).ok()?.components() {
            if matches!(part, Component::Normal(name) if PASSED.iter().any(|passed| name == *passed))
            {
                return None;
            }
            at.push(part);
            let stands = fs::symlink_metadata(&at).ok()?;
            let made = Timestamp::try_from(stands.created().ok()?).ok()?;
            let older = made < self.began
                && self
                    .mark
                    .as_ref()
                    .map_or(!NUMBERS, |mark| mark.follows(&stands));
            // A new name in it changes both; the folder's own new place, which keeps the rest, changes one.
            let changed = Places::changed(&stands)?;
            let named = (stands.ctime(), stands.ctime_nsec())
                == (stands.mtime(), stands.mtime_nsec());
            let moved = changed >= self.began && !named;
            if stands.is_symlink() || !older || moved {
                return None;
            }
        }
        if self
            .unread
            .iter()
            .any(|unread| unread.starts_with(folder) || folder.starts_with(unread))
        {
            return None;
        }
        let ends = ending(&rule.rest).ok()?;
        let places = self.places.iter().map(|place| &place.path).filter(|place| {
            place
                .strip_prefix(folder)
                .is_ok_and(|below| ends.holds(&below.to_string_lossy().to_lowercase()))
        });
        let within = within.trim_start_matches('/');
        Some(match within.is_empty() {
            true => places.cloned().collect(),
            false => places.map(|place| place.join(within)).collect(),
        })
    }

    /// Whether the closed folder `path` surely holds no file with one of `endings`.
    pub(crate) fn lack(&self, path: &Path, endings: &[String]) -> bool {
        let place = self.places.iter().find(|place| place.path == path);
        let kinds = place.and_then(|place| place.kinds.as_ref());
        kinds.is_some_and(|kinds| kinds.lack(path, endings))
    }
}

/// What the last walk says of a lock's places at any depth.
#[derive(Default)]
pub(crate) struct Walked {
    /// When it began; none where no list is there, or one too old.
    pub(crate) began: Option<Timestamp>,
    /// Where it found each.
    pub(crate) paths: Vec<PathBuf>,
    /// How many of the lock's places it did not look for.
    pub(crate) unsought: usize,
}

impl Walked {
    /// For `lock` in `home` at `now`, by the list in the daemon's folder `state`.
    pub(crate) fn of(
        lock: &Lock,
        home: &Path,
        state: Option<&Path>,
        now: Timestamp,
    ) -> Walked {
        let list = state.and_then(|state| Places::read(state, now));
        let deep = lock.places.iter().filter(|place| place.is_deep());
        let sought = |place: &&LockedPath| {
            let list = list.as_ref();
            list.is_some_and(|list| list.sought(&place.spelled(home)))
        };
        Walked {
            unsought: deep.filter(|place| !sought(place)).count(),
            began: list.as_ref().map(|list| list.began),
            paths: list
                .iter()
                .flat_map(Places::paths)
                .map(Path::to_owned)
                .collect(),
        }
    }
}

/// The names in a folder that decide how a walk goes on, each with whether it is a folder.
pub(crate) type Names = Vec<(OsString, bool)>;

impl Closed {
    /// Where these rules close a path at any depth, by a walk that begins `now`. It asks each folder when it changed,
    /// and opens those alone that did since the last walk, which left its list and its tree in the daemon's folder.
    pub fn places(&self, now: Timestamp) -> Result<Walk, Refusal> {
        let state = self.state().filter(|_| NUMBERS);
        let mark = state.map(Mark::make).transpose().map_err(Refusal::of)?;
        let mut rules: Vec<Deep> = Vec::new();
        for deep in self.rules.iter().filter_map(Deep::of) {
            if !rules.contains(&deep) {
                rules.push(deep);
            }
        }
        let sought = rules
            .iter()
            .cloned()
            .map(Sought::of)
            .collect::<Result<Vec<_>, _>>()?;
        let disk = Disk::beside(self);
        let starts = rules.iter().map(|rule| &rule.start);
        let within = |start: &PathBuf| {
            let mut others = rules.iter().map(|rule| &rule.start);
            others.any(|other| other != start && start.starts_with(other))
        };
        let mut starts: Vec<PathBuf> =
            starts.filter(|start| !within(start)).cloned().collect();
        starts.sort();
        starts.dedup();
        let course = Course {
            rules: rules.clone(),
            shut: disk.shut.clone(),
            passed: PASSED.map(str::to_owned).to_vec(),
        };
        let last = self.state().and_then(|state| Last::read(state, &course));
        let mut folders = Folders::begun(now, course, &starts);
        let before = last.as_ref().map(Last::starts).unwrap_or_default();
        // Each folder left to go into, with its place in this tree and in the last one.
        let mut left: Vec<(PathBuf, u32, Option<u32>)> = (1..)
            .zip(starts)
            .map(|(at, start)| {
                let then = before.get(&*start.to_string_lossy()).copied();
                (start, at, then)
            })
            .collect();
        let (mut unread, mut places, mut opened) = (Vec::new(), Vec::new(), 0);
        while let Some((folder, at, then)) = left.pop() {
            // Read before the names: one that comes meanwhile gives the folder another time.
            let stands = fs::metadata(&folder).ok();
            let known = last
                .as_ref()
                .zip(then)
                .zip(stands.as_ref())
                .map(|((last, then), stands)| last.known(&folder, then, stands));
            let (kept, before) = known
                .map(|known| (known.names, known.below))
                .unwrap_or_default();
            let (names, whole) = match kept {
                Some(names) => (names, true),
                None => {
                    opened += 1;
                    match Closed::names(&folder) {
                        Ok(Some(names)) => names,
                        // A search reads nothing there either.
                        Ok(None) => continue,
                        Err(e) if e.kind() == io::ErrorKind::PermissionDenied => continue,
                        Err(_) => {
                            unread.push(folder);
                            continue;
                        }
                    }
                }
            };
            let mut below = Vec::new();
            for (name, is_folder) in names {
                let path = folder.join(&name);
                let small = name.to_string_lossy().to_lowercase();
                let mut closing = sought
                    .iter()
                    .filter(|sought| sought.closes(&path, &small))
                    .peekable();
                let closed = closing.peek().is_some();
                let shut = closing.any(|sought| sought.deep.folder);
                let goes_in = is_folder
                    && !shut
                    && !PASSED.iter().any(|passed| name == *passed)
                    && disk.is_open(&path);
                if closed {
                    let kinds = if shut { Kinds::of(&path) } else { None };
                    places.push(Place {
                        path: path.clone(),
                        kinds,
                    });
                }
                if goes_in {
                    below.push((path, name));
                }
            }
            // A name that is no text has none in the tree: its folder is opened each time.
            let texts: Option<Vec<String>> = below
                .iter()
                .map(|(_, name)| name.to_str().map(str::to_owned))
                .collect();
            let stands = stands.as_ref().filter(|_| whole && texts.is_some());
            let lossy = || {
                below
                    .iter()
                    .map(|(_, name)| name.to_string_lossy().into_owned())
                    .collect()
            };
            let lie = folders.put(at, stands, texts.unwrap_or_else(lossy));
            left.extend(lie.zip(below).map(|(at, (path, name))| {
                let then = name.to_str().and_then(|name| before.get(name)).copied();
                (path, at, then)
            }));
            if !whole {
                unread.push(folder);
            }
        }
        Ok(Walk {
            places: Places {
                began: now,
                mark,
                rules,
                unread,
                places,
                tree: String::new(),
            },
            folders,
            opened,
        })
    }

    /// The names in `folder`, and whether they are all; none where there is no such folder.
    fn names(folder: &Path) -> io::Result<Option<(Names, bool)>> {
        let Some(files) = fs::read_dir(folder).if_there()? else {
            return Ok(None);
        };
        let (mut names, mut whole) = (Vec::new(), true);
        for file in files {
            let Ok(file) = file else {
                whole = false;
                break;
            };
            match file.file_type().if_there() {
                Ok(Some(kind)) => names.push((file.file_name(), kind.is_dir())),
                // It went meanwhile.
                Ok(None) => {}
                Err(_) => {
                    whole = false;
                    names.push((file.file_name(), false));
                }
            }
        }
        Ok(Some((names, whole)))
    }
}
