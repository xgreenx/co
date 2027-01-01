//! The disk space duty: at which marks it tells, what it names, and the disk it reads.

use std::{
    env,
    fs::{
        self,
        File,
    },
    io,
    os::unix::fs::symlink,
    process::Command,
    time::{
        Duration,
        SystemTime,
    },
};

use co_core::{
    Build,
    MANAGER,
    TEAM_LEAD,
};
use co_messages::messages::record::Wake;
use co_watch::{
    diskspace::{
        Disk,
        DiskOf,
        DiskSpace,
        DiskSpaceTold,
        Mark,
        Room,
    },
    duty::{
        Duty,
        Tell,
    },
};
use jiff::Timestamp;
use rustix::process::{
    Resource,
    Rlimit,
    getrlimit,
    setrlimit,
};
use tempfile::TempDir;

const GB: u64 = 1_000_000_000;
const DAY: Duration = Duration::from_secs(24 * 3600);

/// The room these tests ask for: marks at 54, 48, 40 and 20 GB.
fn room() -> Room {
    toml::from_str("update_gb = 43\nmarks_gb = [54, 48, 40, 20]").expect("a room")
}

/// A disk with so many bytes free.
struct Free(u64);

impl Disk for Free {
    fn free(&self) -> io::Result<u64> {
        Ok(self.0)
    }
}

/// The members' work folders.
struct Work(TempDir);

impl Work {
    fn new() -> Self {
        Self(TempDir::new().expect("a folder"))
    }

    /// A pass with `free` bytes left on the disk.
    fn pass(&self, told: &mut DiskSpaceTold, free: u64) -> Vec<Tell> {
        let work = self.0.path().to_path_buf();
        let mut duty = DiskSpace {
            disk: Free(free),
            work,
            room: room(),
        };
        duty.pass(told, Timestamp::now()).expect("a pass")
    }

    /// Writes `kib` KiB at `path`, last written `age` ago.
    fn file(&self, path: &str, kib: usize, age: Duration) {
        let path = self.0.path().join(path);
        fs::create_dir_all(path.parent().expect("a folder")).expect("the folder");
        fs::write(&path, vec![7; kib << 10]).expect("the file");
        let file = File::options()
            .append(true)
            .open(&path)
            .expect("the file opens");
        file.set_modified(SystemTime::now() - age)
            .expect("its time");
    }
}

/// The folders `tells` name, in their order; both messages say the same.
fn named(tells: &[Tell]) -> Vec<&str> {
    let [first, second] = tells else {
        panic!("two messages: {tells:?}")
    };
    assert_eq!(first.text, second.text);
    let folders = first
        .text
        .lines()
        .filter_map(|line| line.strip_prefix("- `"));
    folders
        .filter_map(|line| Some(line.split_once('`')?.0))
        .collect()
}

/// Break: tell at `free <=` a mark, and 54 GB free is told; keep `told.mark` at 59 GB, and it is not kept; or forget
/// it at 54 GB, and a disk that hovers there is told twice; leave out 40 or 20 GB, and that fall is told to nobody.
#[test]
fn each_mark_is_told_once_until_the_disk_is_roomy_again() {
    let work = Work::new();
    let mut told = DiskSpaceTold::default();
    let mut tells = |free: u64| work.pass(&mut told, free).len();
    assert_eq!(tells(54 * GB), 0);
    assert_eq!(tells(54 * GB - 1), 2);
    assert_eq!(tells(49 * GB), 0);
    assert_eq!(tells(59 * GB), 0);
    assert_eq!(tells(53 * GB), 0);
    assert_eq!(tells(48 * GB - 1), 2);
    assert_eq!(tells(51 * GB), 0);
    assert_eq!(tells(40 * GB), 0);
    assert_eq!(tells(40 * GB - 1), 2);
    assert_eq!(tells(20 * GB), 0);
    assert_eq!(tells(20 * GB - 1), 2);
    assert_eq!(tells(GB), 0);
    assert_eq!(tells(59 * GB + 1), 0);
    assert_eq!(tells(53 * GB), 2);
}

/// Break: look for the marks from the first to the last, and a disk that falls past both is told of 54 GB, then again.
#[test]
fn a_fall_past_both_marks_is_told_once_to_the_manager_and_a_lead() {
    let work = Work::new();
    let mut told = DiskSpaceTold::default();
    let tells = work.pass(&mut told, 43 * GB + GB / 2);
    let addresses: Vec<_> = tells.iter().map(|tell| tell.address.as_str()).collect();
    assert_eq!(addresses, [MANAGER, TEAM_LEAD]);
    assert!(
        tells
            .iter()
            .all(|tell| tell.notice && tell.wake == Wake::Now)
    );
    let text = format!(
        "**The disk has 43.5 GB free, under 48.0 GB.** No folder of `{}` took any in the last day, as far as this can tell: it \
         looks at the files in folders that changed since then, so one written further in an unchanged folder is not counted, \
         nor is what clones share.\n",
        work.0.path().display()
    );
    assert_eq!(tells[0].text, text);
    assert_eq!(work.pass(&mut told, 43 * GB), []);
}

/// Break: count every file, and the old one's folder is named; follow a link, and the folder outside is; take a file's
/// whole path for its folder, and `dev-1/run` is named twice; or name every folder, and the sixth is.
#[test]
fn a_message_names_the_five_folders_written_most_in_the_last_day() {
    let (work, outside) = (Work::new(), Work::new());
    work.file("dev-1/run/a", 300, Duration::ZERO);
    work.file("dev-1/run/deep/er/b", 300, DAY / 2);
    work.file("dev-2/notes", 500, Duration::ZERO);
    for (folder, kib) in [("c", 400), ("d", 300), ("e", 200), ("f", 100)] {
        work.file(&format!("dev-3/{folder}/x"), kib, Duration::ZERO);
    }
    work.file("dev-4/old/x", 4000, DAY * 2);
    outside.file("x", 4000, Duration::ZERO);
    symlink(outside.0.path(), work.0.path().join("dev-1/link")).expect("a link");
    let tells = work.pass(&mut DiskSpaceTold::default(), 53 * GB);
    assert_eq!(
        named(&tells),
        ["dev-1/run", "dev-2", "dev-3/c", "dev-3/d", "dev-3/e"]
    );
}

/// Break: look at each file of a folder that nothing entered or left for a day, and `dev-1/still` comes first; or leave
/// such a folder unopened, and `dev-2/deep` is not named.
#[test]
fn files_are_looked_at_only_in_folders_that_changed_in_the_last_day() {
    let work = Work::new();
    work.file("dev-1/still/log", 900, Duration::ZERO);
    work.file("dev-2/deep/still/new/x", 300, Duration::ZERO);
    for still in ["dev-1/still", "dev-2/deep/still", "dev-2/deep", "dev-2"] {
        let folder = File::open(work.0.path().join(still)).expect("the folder opens");
        folder
            .set_modified(SystemTime::now() - DAY * 2)
            .expect("its time");
    }
    let tells = work.pass(&mut DiskSpaceTold::default(), 53 * GB);
    assert_eq!(named(&tells), ["dev-2/deep"]);
    let empty = Work::new().pass(&mut DiskSpaceTold::default(), 53 * GB);
    let says = "one written further in an unchanged folder is not counted";
    for tell in tells.iter().chain(&empty) {
        assert!(tell.text.contains(says), "{}", tell.text);
    }
}

/// Break: count each name of a file, and `dev-1/links` comes first.
#[test]
fn a_file_with_several_names_counts_once() {
    let work = Work::new();
    let at = work.0.path();
    work.file("dev-1/links/a", 300, Duration::ZERO);
    for name in ["b", "c"] {
        fs::hard_link(at.join("dev-1/links/a"), at.join("dev-1/links").join(name))
            .expect("a name");
    }
    work.file("dev-2/one/a", 500, Duration::ZERO);
    let tells = work.pass(&mut DiskSpaceTold::default(), 53 * GB);
    assert_eq!(named(&tells), ["dev-2/one", "dev-1/links"]);
}

/// `fs::copy` clones on macOS's own file system. Break: count a file's plain size, and the clone's folder comes first
/// there too.
#[test]
fn a_clone_counts_only_what_it_shares_with_no_other_file() {
    let (work, outside) = (Work::new(), Work::new());
    outside.file("x", 4000, Duration::ZERO);
    work.file("dev-1/clone/note", 100, Duration::ZERO);
    fs::copy(
        outside.0.path().join("x"),
        work.0.path().join("dev-1/clone/x"),
    )
    .expect("a clone");
    work.file("dev-2/plain/x", 500, Duration::ZERO);
    let tells = work.pass(&mut DiskSpaceTold::default(), 53 * GB);
    let first = if cfg!(target_os = "macos") {
        ["dev-2/plain", "dev-1/clone"]
    } else {
        ["dev-1/clone", "dev-2/plain"]
    };
    assert_eq!(named(&tells), first);
}

/// Set for the process [`MANY_FOLDERS`] starts of itself, which lowers its own limit.
const FEW_FILES: &str = "CO_TEST_FEW_FILES";
const MANY_FOLDERS: &str =
    "diskspace::more_folders_than_a_process_may_open_files_all_count";

/// Break: open each folder where it is found; the folders past the limit count nothing, and `dev-2/run` comes first.
#[test]
fn more_folders_than_a_process_may_open_files_all_count() {
    if env::var_os(FEW_FILES).is_none() {
        let ran = Command::new(env::current_exe().expect("this program"))
            .args(["--exact", MANY_FOLDERS])
            .env(FEW_FILES, "1")
            .output()
            .expect("the test in its own process");
        let said = String::from_utf8_lossy(&ran.stdout);
        assert!(ran.status.success() && said.contains("1 passed"), "{said}");
        return;
    }
    let work = Work::new();
    for folder in 0..100 {
        work.file(&format!("dev-1/run/{folder}/x"), 8, Duration::ZERO);
    }
    work.file("dev-2/run/x", 600, Duration::ZERO);
    let few = Rlimit {
        current: Some(64),
        ..getrlimit(Resource::Nofile)
    };
    setrlimit(Resource::Nofile, few).expect("the limit");
    let tells = work.pass(&mut DiskSpaceTold::default(), 53 * GB);
    assert_eq!(named(&tells), ["dev-1/run", "dev-2/run"]);
}

/// Break: answer nothing free for a folder that is not there, and the duty tells of a full disk.
#[test]
fn a_lost_folder_is_an_error() {
    let work = Work::new();
    let gone = work.0.path().join("gone");
    let mut lost = DiskSpace {
        disk: Free(53 * GB),
        work: gone.clone(),
        room: room(),
    };
    assert!(
        lost.pass(&mut DiskSpaceTold::default(), Timestamp::now())
            .is_err()
    );
    assert!(DiskOf(gone).free().is_err());
}

/// Break: read marks in another order or skip one, and the defaults or the set marks are told at the wrong bytes.
#[test]
fn the_room_is_set_in_gb_and_has_small_defaults() {
    let defaults = Room::default();
    assert_eq!(defaults.update(), 2 * GB);
    assert_eq!(
        [Mark::Low, Mark::Lower, Mark::Scarce, Mark::Critical]
            .map(|mark| defaults.of(mark)),
        [10 * GB, 5 * GB, 2 * GB, GB]
    );
    let set = room();
    assert_eq!(set.update(), 43 * GB);
    assert_eq!(
        [Mark::Low, Mark::Lower, Mark::Scarce, Mark::Critical].map(|mark| set.of(mark)),
        [54 * GB, 48 * GB, 40 * GB, 20 * GB]
    );
    let update_only: Room = toml::from_str("update_gb = 7").expect("a room");
    assert_eq!(update_only.update(), 7 * GB);
    assert_eq!(update_only.of(Mark::Low), 10 * GB);
}

/// Break: take marks that rise, repeat or end at 0, and a mark is never told or told at every pass.
#[test]
fn marks_that_do_not_fall_are_refused() {
    for marks in ["[10, 5, 5, 1]", "[1, 2, 5, 10]", "[10, 5, 2, 0]"] {
        let refused =
            toml::from_str::<Room>(&format!("marks_gb = {marks}")).expect_err("refused");
        assert!(
            refused.to_string().contains("falls from mark to mark"),
            "{refused}"
        );
    }
    assert!(toml::from_str::<Room>("marks = [10, 5, 2, 1]").is_err());
}

/// Break: refuse an update for a file that the version about to serve reads, or take its default without a word.
#[test]
fn an_update_goes_on_by_the_defaults_where_the_checks_do_not_read() {
    let work = Work::new();
    let build = Build::at(work.0.path());
    let file = work.0.path().join("checks.toml");
    for (text, bytes, said) in [
        ("[room]\nupdate_gb = 7\n", 7 * GB, None),
        (
            "[room]\nupdate_gb = 7\nof_tomorrow = 1\n",
            2 * GB,
            Some("of_tomorrow"),
        ),
        ("[[check]]\nname = 7\n", 2 * GB, Some("name")),
    ] {
        fs::write(&file, text).expect("the checks");
        let mut told = Vec::new();
        let room = Room::for_update(&build, &mut told);
        let told = String::from_utf8(told).expect("its words");
        assert_eq!(room.update(), bytes, "{text}");
        assert_eq!(told.is_empty(), said.is_none(), "{told}");
        assert!(told.contains(said.unwrap_or_default()), "{told}");
    }
}
