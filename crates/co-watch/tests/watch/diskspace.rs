//! The disk space duty: at which marks it tells, what it names, and the disk it reads.

use std::env;
use std::fs::{self, File};
use std::io;
use std::os::unix::fs::symlink;
use std::process::Command;
use std::time::{Duration, SystemTime};

use co_core::{MANAGER, TEAM_LEAD};
use co_messages::messages::record::Wake;
use co_watch::diskspace::{Disk, DiskOf, DiskSpace, DiskSpaceTold};
use co_watch::duty::{Duty, Tell};
use jiff::Timestamp;
use rustix::process::{Resource, Rlimit, getrlimit, setrlimit};
use tempfile::TempDir;

const GIB: u64 = 1 << 30;
const DAY: Duration = Duration::from_secs(24 * 3600);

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
        let mut duty = DiskSpace { disk: Free(free), work };
        duty.pass(told, Timestamp::now()).expect("a pass")
    }

    /// Writes `kib` KiB at `path`, last written `age` ago.
    fn file(&self, path: &str, kib: usize, age: Duration) {
        let path = self.0.path().join(path);
        fs::create_dir_all(path.parent().expect("a folder")).expect("the folder");
        fs::write(&path, vec![7; kib << 10]).expect("the file");
        let file = File::options().append(true).open(&path).expect("the file opens");
        file.set_modified(SystemTime::now() - age).expect("its time");
    }
}

/// The folders `tells` name, in their order; both messages say the same.
fn named(tells: &[Tell]) -> Vec<&str> {
    let [first, second] = tells else {
        panic!("two messages: {tells:?}")
    };
    assert_eq!(first.text, second.text);
    let folders = first.text.lines().filter_map(|line| line.strip_prefix("- `"));
    folders.filter_map(|line| Some(line.split_once('`')?.0)).collect()
}

/// Break: tell at `free <=` a mark, and 50 GB free is told; keep `told.mark` at 55 GB, and it is not kept; or forget
/// it at 50 GB, and a disk that hovers there is told twice.
#[test]
fn each_mark_is_told_once_until_the_disk_is_roomy_again() {
    let work = Work::new();
    let mut told = DiskSpaceTold::default();
    let mut tells = |free: u64| work.pass(&mut told, free).len();
    assert_eq!(tells(50 * GIB), 0);
    assert_eq!(tells(50 * GIB - 1), 2);
    assert_eq!(tells(46 * GIB), 0);
    assert_eq!(tells(55 * GIB), 0);
    assert_eq!(tells(49 * GIB), 0);
    assert_eq!(tells(45 * GIB - 1), 2);
    assert_eq!(tells(48 * GIB), 0);
    assert_eq!(tells(44 * GIB), 0);
    assert_eq!(tells(55 * GIB + 1), 0);
    assert_eq!(tells(49 * GIB), 2);
}

/// Break: look for the marks from the first to the last, and a disk that falls past both is told of 50 GB, then again.
#[test]
fn a_fall_past_both_marks_is_told_once_to_the_manager_and_a_lead() {
    let work = Work::new();
    let mut told = DiskSpaceTold::default();
    let tells = work.pass(&mut told, 40 * GIB + GIB / 2);
    let addresses: Vec<_> = tells.iter().map(|tell| tell.address.as_str()).collect();
    assert_eq!(addresses, [MANAGER, TEAM_LEAD]);
    assert!(tells.iter().all(|tell| tell.notice && tell.wake == Wake::Now));
    assert_eq!(
        tells[0].text,
        "**The disk has 40.5 GB free, under 45.0 GB.** Nothing is deleted."
    );
    assert_eq!(work.pass(&mut told, 40 * GIB), []);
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
    let tells = work.pass(&mut DiskSpaceTold::default(), 49 * GIB);
    assert_eq!(named(&tells), ["dev-1/run", "dev-2", "dev-3/c", "dev-3/d", "dev-3/e"]);
}

/// Break: count each name of a file, and `dev-1/links` comes first.
#[test]
fn a_file_with_several_names_counts_once() {
    let work = Work::new();
    let at = work.0.path();
    work.file("dev-1/links/a", 300, Duration::ZERO);
    for name in ["b", "c"] {
        fs::hard_link(at.join("dev-1/links/a"), at.join("dev-1/links").join(name)).expect("a name");
    }
    work.file("dev-2/one/a", 500, Duration::ZERO);
    let tells = work.pass(&mut DiskSpaceTold::default(), 49 * GIB);
    assert_eq!(named(&tells), ["dev-2/one", "dev-1/links"]);
}

/// `fs::copy` clones on macOS's own file system. Break: count a file's plain size, and the clone's folder comes first
/// there too.
#[test]
fn a_clone_counts_only_what_it_shares_with_no_other_file() {
    let (work, outside) = (Work::new(), Work::new());
    outside.file("x", 4000, Duration::ZERO);
    work.file("dev-1/clone/note", 100, Duration::ZERO);
    fs::copy(outside.0.path().join("x"), work.0.path().join("dev-1/clone/x")).expect("a clone");
    work.file("dev-2/plain/x", 500, Duration::ZERO);
    let tells = work.pass(&mut DiskSpaceTold::default(), 49 * GIB);
    let first = if cfg!(target_os = "macos") {
        ["dev-2/plain", "dev-1/clone"]
    } else {
        ["dev-1/clone", "dev-2/plain"]
    };
    assert_eq!(named(&tells), first);
}

/// Set for the process [`MANY_FOLDERS`] starts of itself, which lowers its own limit.
const FEW_FILES: &str = "CO_TEST_FEW_FILES";
const MANY_FOLDERS: &str = "diskspace::more_folders_than_a_process_may_open_files_all_count";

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
    let tells = work.pass(&mut DiskSpaceTold::default(), 49 * GIB);
    assert_eq!(named(&tells), ["dev-1/run", "dev-2/run"]);
}

/// Break: answer the disk's size, and more is free than the disk holds beside a file of this test.
#[test]
fn the_disk_of_a_folder_answers_what_is_free_and_a_lost_folder_an_error() {
    let work = Work::new();
    let disk = rustix::fs::statvfs(work.0.path()).expect("the disk");
    let free = DiskOf(work.0.path().to_path_buf()).free().expect("its free space");
    assert!(free > 0 && free < disk.f_blocks * disk.f_frsize, "{free}");
    let gone = work.0.path().join("gone");
    let mut lost = DiskSpace {
        disk: Free(49 * GIB),
        work: gone.clone(),
    };
    assert!(lost.pass(&mut DiskSpaceTold::default(), Timestamp::now()).is_err());
    assert!(DiskOf(gone).free().is_err());
}
