//! The walk that finds the lock's places at any depth, and the daemon that keeps its list.

use std::{
    error::Error,
    fs::{
        self,
        File,
    },
    os::unix::fs::MetadataExt as _,
    path::{
        Path,
        PathBuf,
    },
};

use co_cli::cmd::daemon::closedplaces::{
    ClosedPlaces,
    Places,
    Walk,
};
use co_command::lock::LockedPath;
use co_core::Home;
use co_watch::duty::Duty as _;
use jiff::{
    SignedDuration,
    Timestamp,
};
#[cfg(target_os = "macos")]
use rustix::fs::{
    CWD,
    CloneFlags,
    fclonefileat,
};
use tempfile::TempDir;

type Outcome = Result<(), Box<dyn Error>>;

/// A home with work in it, a build folder whose lock closes places, and the daemon's folder.
struct Desk {
    home: TempDir,
    build: TempDir,
    state: TempDir,
}

impl Desk {
    /// The desk whose lock closes `place`.
    fn open(place: &str) -> Result<Desk, Box<dyn Error>> {
        let desk = Desk {
            home: tempfile::tempdir()?,
            build: tempfile::tempdir()?,
            state: tempfile::tempdir()?,
        };
        fs::create_dir(desk.work())?;
        fs::write(
            desk.build.path().join("shell.toml"),
            format!("[lock]\non = true\nwho = {{ only = [] }}\nplaces = [\"{place}\"]\n"),
        )?;
        Ok(desk)
    }

    fn work(&self) -> PathBuf {
        self.home.path().join("work")
    }

    /// The daemon's duty, with no walk begun.
    fn duty(&self) -> ClosedPlaces {
        ClosedPlaces {
            build: self.build.path().to_owned(),
            home: Home::at(self.home.path()),
            state: self.state.path().to_owned(),
            walk: None,
        }
    }

    /// Walks for `place` from `began` on, keeps the list, and says where it lies and how many folders were opened.
    fn walked(
        &self,
        place: &str,
        began: Timestamp,
    ) -> Result<(Vec<PathBuf>, usize), Box<dyn Error>> {
        let places: [LockedPath; 1] = [place.parse()?];
        let mut walk = Walk::of(&places, self.home.path(), self.state.path(), began)?;
        walk.save(self.state.path())?;
        Ok((self.listed(began)?, walk.counts().1))
    }

    /// What the daemon's list holds at `now`.
    fn listed(&self, now: Timestamp) -> Result<Vec<PathBuf>, Box<dyn Error>> {
        let list = Places::read(self.state.path(), now).ok_or("no list")?;
        let mut paths: Vec<PathBuf> = list.paths().map(Path::to_owned).collect();
        paths.sort();
        Ok(paths)
    }
}

/// The moment `seconds` from now: a walk keeps no folder that was made just before it.
fn calm(seconds: i64) -> Timestamp {
    Timestamp::now() + SignedDuration::from_secs(seconds)
}

const BOX: &str = "~/work/**/.box";

/// Breaks: go into a folder that another place closes whole, or into what a build keeps; or find a place outside the
/// folder that its `**` stands in.
#[test]
fn a_walk_finds_each_place_in_any_case_and_stays_out_of_closed_folders() -> Outcome {
    let desk = Desk::open(BOX)?;
    let work = desk.work();
    for folder in [
        "work/.box/in/.box",
        "work/a/.BOX",
        "work/a/b/.box",
        "work/shut/.box",
        "work/a/target/.box",
        "work/a/box",
        "else/.box",
    ] {
        fs::create_dir_all(desk.home.path().join(folder))?;
    }
    let places: [LockedPath; 2] = [BOX.parse()?, "~/work/shut".parse()?];
    let now = Timestamp::now();
    let mut walk = Walk::of(&places, desk.home.path(), desk.state.path(), now)?;
    walk.save(desk.state.path())?;
    let found = ["a/.BOX", "a/b/.box"].map(|place| work.join(place));
    let mut all = vec![work.join(".box")];
    all.extend(found);
    assert_eq!(desk.listed(now)?, all);
    Ok(())
}

/// Break: write the list as any other file, and the others of the computer read it.
#[test]
fn the_daemon_lists_the_closed_places_for_its_owner_alone() -> Outcome {
    let desk = Desk::open(BOX)?;
    let place = desk.work().join("b/1/.box");
    fs::create_dir_all(&place)?;
    let mut duty = desk.duty();
    assert_eq!(duty.pass(&mut (), Timestamp::now())?, []);
    let walk = duty.walk.take().ok_or("no walk")?;
    walk.join().map_err(|_| "it panicked")??;
    assert_eq!(desk.listed(Timestamp::now())?, [place]);
    let files = fs::read_dir(desk.state.path())?.collect::<Result<Vec<_>, _>>()?;
    let modes: Vec<_> = files
        .iter()
        .map(|file| file.metadata().map(|file| file.mode() & 0o777))
        .collect::<Result<_, _>>()?;
    assert_eq!(modes, [0o600; 2]);
    Ok(())
}

/// A closed folder that is new, was moved or got its name lies in a folder that changed; those above it did not. Breaks:
/// go by the folder above, or by the time a program can set; or leave the folders below one that did not change unasked.
#[test]
fn a_walk_finds_what_came_below_a_folder_that_did_not_change() -> Outcome {
    let desk = Desk::open(BOX)?;
    let work = desk.work();
    let depth = |name: &str| work.join(name).join("1/2/3");
    let elsewhere = desk.home.path().join("elsewhere");
    for folder in [
        depth("new"),
        depth("moved"),
        depth("named").join("box"),
        elsewhere.join("in/.box"),
    ] {
        fs::create_dir_all(folder)?;
    }
    // The folders were made just now: a walk that begins as they change keeps none of them.
    desk.walked(BOX, calm(10))?;
    let found = |now: Timestamp| desk.walked(BOX, now);
    assert_eq!(found(calm(20))?, (vec![], 0));

    let times = fs::metadata(depth("new"))?.modified()?;
    fs::create_dir(depth("new").join(".box"))?;
    File::open(depth("new"))?.set_modified(times)?;
    fs::rename(elsewhere.join("in"), depth("moved").join("in"))?;
    fs::rename(depth("named").join("box"), depth("named").join(".box"))?;
    let all = vec![
        depth("moved").join("in/.box"),
        depth("named").join(".box"),
        depth("new").join(".box"),
    ];
    // The three that changed, and the one that was moved in.
    assert_eq!(found(calm(30))?, (all.clone(), 4));
    assert_eq!(found(calm(40))?, (all.clone(), 0));

    fs::remove_dir(depth("new").join(".box"))?;
    assert_eq!(found(calm(50))?, (all.get(..2).ok_or("fewer")?.to_vec(), 1));
    Ok(())
}

/// A folder cloned in whole leaves the time of the one it comes into as it was. Break: go by the time alone.
#[cfg(target_os = "macos")]
#[test]
fn a_walk_finds_what_lies_in_a_folder_that_was_cloned_in() -> Outcome {
    let desk = Desk::open(BOX)?;
    let (work, from) = (desk.work(), desk.home.path().join("from"));
    fs::create_dir_all(work.join("a"))?;
    fs::create_dir_all(from.join(".box"))?;
    desk.walked(BOX, calm(10))?;
    let changed = |folder: PathBuf| {
        fs::metadata(folder).map(|stands| (stands.ctime(), stands.ctime_nsec()))
    };
    let before = changed(work.join("a"))?;
    fclonefileat(
        File::open(from)?,
        CWD,
        work.join("a/in"),
        CloneFlags::empty(),
    )?;
    assert_eq!(changed(work.join("a"))?, before);

    assert_eq!(desk.walked(BOX, calm(20))?.0, [work.join("a/in/.box")]);
    Ok(())
}

/// Breaks: keep a folder that changed as the walk began; or go by a tree that a walk for other places made, or by any other than the
/// one that the list names: one that somebody changed hides a folder.
#[test]
fn a_walk_opens_every_folder_where_the_last_one_says_nothing_sure() -> Outcome {
    let desk = Desk::open(BOX)?;
    fs::create_dir_all(desk.work().join("a/.pail"))?;
    let pail = "~/work/**/.pail";
    let opened = |place: &str, seconds| -> Result<usize, Box<dyn Error>> {
        Ok(desk.walked(place, calm(seconds))?.1)
    };
    assert_eq!(opened(BOX, 0)?, 3);
    assert_eq!(opened(BOX, 10)?, 3);
    assert_eq!(opened(BOX, 20)?, 0);

    assert_eq!(opened(pail, 30)?, 2);
    assert_eq!(opened(pail, 40)?, 0);

    let tree = desk.state.path().join("walked-folders.json");
    let hides = fs::read_to_string(&tree)?.replace(r#"["a","#, r#"["b","#);
    fs::write(&tree, hides)?;
    assert_eq!(opened(pail, 50)?, 2);
    Ok(())
}

/// Breaks: walk whenever a daemon starts; keep a list past its hour, or one older than the lock's table; or wait a whole hour
/// from the start for the next walk.
#[test]
fn a_daemon_walks_only_once_the_last_ones_list_is_due() -> Outcome {
    let desk = Desk::open(BOX)?;
    let minutes = |minutes| Timestamp::now() + SignedDuration::from_mins(minutes);
    let started = |began| -> Result<ClosedPlaces, Box<dyn Error>> {
        desk.walked(BOX, began)?;
        Ok(desk.duty())
    };
    let walks =
        |mut duty: ClosedPlaces, now: Timestamp| -> Result<bool, Box<dyn Error>> {
            assert_eq!(duty.pass(&mut (), now)?, []);
            let Some(walk) = duty.walk.take() else {
                return Ok(false);
            };
            walk.join().map_err(|_| "it panicked")??;
            Ok(true)
        };
    let left = started(minutes(0))?
        .every(minutes(50))
        .as_secs()
        .div_ceil(60);
    assert_eq!(left, 10);
    assert!(!walks(started(minutes(0))?, minutes(50))?);
    assert!(walks(started(minutes(0))?, minutes(61))?);
    // The table was written just now.
    assert!(walks(started(minutes(-1))?, minutes(0))?);
    Ok(())
}
