//! Where the lock's places with a `**` are on the disk, as one walk finds them.

use std::{
    ffi::OsString,
    fs::{
        self,
        Metadata,
    },
    io,
    os::unix::fs::MetadataExt as _,
    path::{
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

use super::folders::{
    Course,
    Folders,
    Last,
    Walk,
};

/// The list, in the daemon's own folder.
const FILE: &str = "closed-places.json";
/// A list says nothing past this age.
const OLD: SignedDuration = SignedDuration::from_hours(2);
/// The folders that no walk goes into: what a build, a package manager or git keeps there is too much to read each
/// hour.
const PASSED: [&str; 3] = [".git", "node_modules", "target"];

/// A place at any depth.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Deep {
    /// The folder that its `**` stands in.
    start: PathBuf,
    /// The end of each of its paths, in small letters.
    rest: String,
}

impl Deep {
    /// What `place` closes at any depth in `home`; none for a place without a `**`, or with a `*` before it.
    fn of(place: &LockedPath, home: &Path) -> Option<Deep> {
        let path = place.spelled(home);
        let mut parts = path.iter();
        let start: PathBuf = parts.by_ref().take_while(|part| *part != "**").collect();
        let rest = parts.collect::<PathBuf>().to_string_lossy().to_lowercase();
        let known = !rest.is_empty() && !start.to_string_lossy().contains('*');
        known.then_some(Deep { start, rest })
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
            ends: Globs::try_from(vec![format!("**/{}", deep.rest)])
                .map_err(Refusal::of)?,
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

/// The lock's places at any depth, as one walk found them.
#[derive(Serialize, Deserialize)]
pub struct Places {
    /// When the walk began.
    began: Timestamp,
    /// What it looked for.
    sought: Vec<Deep>,
    /// Where it found each.
    found: Vec<PathBuf>,
    /// The hash of the walk's tree: one that somebody changed could keep a folder from the next walk.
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

    /// Whether the walk looked for `deep`.
    fn looked_for(&self, deep: &Deep) -> bool {
        self.sought.iter().any(|sought| {
            sought.rest == deep.rest && deep.start.starts_with(&sought.start)
        })
    }

    /// Where the walk found each of them.
    pub fn paths(&self) -> impl Iterator<Item = &Path> {
        self.found.iter().map(PathBuf::as_path)
    }

    /// The age of the list at `now`; none where `settings`, the file that names the places, changed since the walk began.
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
            let deep = Deep::of(place, home);
            let list = list.as_ref().zip(deep);
            list.is_some_and(|(list, deep)| list.looked_for(&deep))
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

impl Walk {
    /// Finds those of `places` that hold at any depth in `home`, by a walk that begins `now`. It asks each folder when it
    /// changed, and opens those alone that did since the last walk, which left its list and its tree in the daemon's
    /// folder `state`.
    pub fn of(
        places: &[LockedPath],
        home: &Path,
        state: &Path,
        now: Timestamp,
    ) -> Result<Walk, Refusal> {
        let mut deeps: Vec<Deep> = Vec::new();
        for deep in places.iter().filter_map(|place| Deep::of(place, home)) {
            if !deeps.contains(&deep) {
                deeps.push(deep);
            }
        }
        let sought = deeps
            .iter()
            .cloned()
            .map(Sought::of)
            .collect::<Result<Vec<_>, _>>()?;
        let starts = deeps.iter().map(|deep| &deep.start);
        let within = |start: &PathBuf| {
            let mut others = deeps.iter().map(|deep| &deep.start);
            others.any(|other| other != start && start.starts_with(other))
        };
        let mut starts: Vec<PathBuf> =
            starts.filter(|start| !within(start)).cloned().collect();
        starts.sort();
        starts.dedup();
        // A whole place is closed with all that is in it. The disk of a Mac takes both letters of a name for the same.
        let whole = places
            .iter()
            .map(|place| place.spelled(home).to_string_lossy().to_lowercase());
        let course = Course {
            sought: deeps.clone(),
            shut: whole.filter(|place| !place.contains('*')).collect(),
            passed: PASSED.map(str::to_owned).to_vec(),
        };
        let last = Last::read(state, &course);
        let shut = course.shut.clone();
        let is_open = |folder: &Path| {
            let folder = folder.to_string_lossy().to_lowercase();
            !shut.iter().any(|shut| Path::new(&folder).starts_with(shut))
        };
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
        let (mut found, mut opened) = (Vec::new(), 0);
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
                    // One that does not read shows its names to nobody else either, and the next walk opens it anew.
                    match Walk::names(&folder) {
                        Ok(Some(names)) => names,
                        Ok(None) | Err(_) => continue,
                    }
                }
            };
            let mut below = Vec::new();
            for (name, is_folder) in names {
                let path = folder.join(&name);
                let small = name.to_string_lossy().to_lowercase();
                if sought.iter().any(|sought| sought.closes(&path, &small)) {
                    found.push(path);
                } else if is_folder
                    && !PASSED.iter().any(|passed| name == *passed)
                    && is_open(&path)
                {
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
        }
        Ok(Walk {
            places: Places {
                began: now,
                sought: deeps,
                found,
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
