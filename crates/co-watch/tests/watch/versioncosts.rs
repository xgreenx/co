//! What a version costs: the meter over a part and its programs, the stretch on disk across a restart, and a version's first
//! full stretch against that of the version before.

use std::{
    collections::BTreeMap,
    fs,
    os::unix::fs::{
        MetadataExt as _,
        symlink,
    },
    path::PathBuf,
    process,
    sync::{
        Arc,
        Mutex,
        MutexGuard,
    },
    thread,
    time::Duration,
};

use co_core::{
    Command,
    CommandRunner as _,
    Home,
    Sha,
    System,
    TEAM_LEAD,
    Whole as _,
    company::PROGRAM_REPOSITORY,
    daemon::StoreId,
};
use co_fixtures::{
    github::FakeGitHub,
    tasks::{
        commit_id,
        linked,
        session,
    },
};
use co_github::{
    Arrived,
    Beside as _,
    GitHubError,
    Landed,
    Part,
    Work,
};
use co_sys::{
    ThisThread,
    Used,
};
use co_watch::{
    costs::{
        Compared,
        Cost,
        Costs,
        CostsTold,
        Ran,
        Serving,
        Stretch,
        Stretches,
        Table,
    },
    duty::{
        Duty as _,
        Running,
    },
    program::Program,
};
use jiff::Timestamp;
use tempfile::TempDir;

use crate::duties::{
    Desk,
    store_id,
};

const TASK: &str = "T-0001";
const DEVELOPER: &str = "local_developer";
const MINUTE: Duration = Duration::from_secs(60);
const HOUR: Duration = Duration::from_secs(3600);

/// The meter is the process's own, so the tests that take from it go one after the other.
static METER: Mutex<()> = Mutex::new(());

fn meter() -> MutexGuard<'static, ()> {
    METER.lock().whole()
}

/// A program that brought request 7, which changed the duty `offers`, and request 8, which changed a test alone.
struct Changed;

impl Changed {
    fn request(n: u64) -> String {
        format!("https://github.com/{PROGRAM_REPOSITORY}/pull/{n}")
    }

    /// The commit that request `n` became.
    fn commit(n: u64) -> Sha {
        commit_id(&format!("{n}"))
    }

    /// GitHub, which tells the request of each.
    fn github() -> FakeGitHub {
        let mut github = FakeGitHub::new();
        let landed = [8, 7].map(|n| Landed {
            commit: Changed::commit(n),
            tree: Changed::commit(n),
            parent: None,
            pr: Some(Changed::request(n).parse().expect("a request")),
        });
        github
            .merged_in
            .insert(PROGRAM_REPOSITORY.to_string(), landed.to_vec());
        github
    }
}

impl Program for Changed {
    fn holds(&self, _: &Sha) -> Result<bool, GitHubError> {
        Ok(true)
    }

    fn brought(&self, before: &str) -> Result<Vec<Arrived>, GitHubError> {
        if before != "aaaa" {
            return Err(GitHubError::Shape {
                what: "the copy".to_owned(),
                answer: "it lacks the commit".to_owned(),
            });
        }
        let brought = |n, file: &str| Arrived {
            commit: Changed::commit(n),
            files: vec![file.to_owned()],
        };
        Ok(vec![
            brought(7, "crates/co-watch/src/offers.rs"),
            brought(8, "crates/co-watch/tests/watch/offers.rs"),
            brought(8, "crates/co-core/src/whole.rs"),
        ])
    }
}

/// A company with a home for the stretches.
struct Kitchen {
    desk: Desk,
    github: Arc<FakeGitHub>,
    id: StoreId,
    folder: Arc<TempDir>,
}

impl Kitchen {
    fn open() -> Kitchen {
        let folder = Arc::new(tempfile::tempdir().expect("a folder"));
        Kitchen::under(folder, store_id('1'))
    }

    /// Another company under the same home.
    fn beside(&self) -> Kitchen {
        Kitchen::under(Arc::clone(&self.folder), store_id('2'))
    }

    fn under(folder: Arc<TempDir>, id: StoreId) -> Kitchen {
        let kitchen = Kitchen {
            desk: Desk::planned(&[]),
            github: Arc::new(Changed::github()),
            id,
            folder,
        };
        for n in [7, 8] {
            let link = linked(&Changed::request(n));
            let by = session(DEVELOPER);
            kitchen
                .desk
                .tasks
                .append(TASK, &by, link, None)
                .expect("a link");
        }
        kitchen
    }

    fn home(&self) -> Home {
        Home::at(self.folder.path())
    }

    fn kept(&self) -> Folder {
        Folder(self.home().state_dir(&self.id).join("costs"))
    }

    fn ran(&self) -> Ran {
        Ran::of(&self.home(), &self.id)
    }

    /// The duty of `version`, started at `until`.
    fn duty(&self, version: &str, until: Timestamp) -> Costs<FakeGitHub> {
        let serving = Serving {
            version: version.to_owned(),
            commit: Some("bbbb".to_owned()),
            program: Some(Arc::new(Changed)),
        };
        Costs::of(
            Arc::clone(&self.github),
            (&self.home(), &self.id),
            serving,
            until,
        )
    }

    fn stretches(&self) -> Vec<Stretch> {
        let Some(files) = fs::read_dir(self.kept().0).ok() else {
            return Vec::new();
        };
        let files = files.map(|file| file.expect("a file").path());
        let stretches = files.filter(|file| {
            file.extension()
                .is_some_and(|extension| extension == "json")
        });
        let read = |file| {
            serde_json::from_slice(&fs::read(file).expect("a file")).expect("a stretch")
        };
        let mut stretches: Vec<Stretch> = stretches.map(read).collect();
        stretches.sort_by_key(|stretch| stretch.began);
        stretches
    }

    fn keeps(&self, stretch: &Stretch) {
        self.kept().keeps(stretch);
    }
}

/// A duty that looks at the commands' times every ten seconds, in one stretch.
struct Looks {
    kitchen: Kitchen,
    duty: Costs<FakeGitHub>,
    told: CostsTold,
    now: Timestamp,
}

impl Looks {
    /// After the first look, which makes the folder of the times.
    fn begun() -> Looks {
        let kitchen = Kitchen::open();
        let duty = kitchen.duty("1.0", at(0));
        let mut looks = Looks {
            kitchen,
            duty,
            told: CostsTold::default(),
            now: at(0),
        };
        looks.pass();
        looks
    }

    fn pass(&mut self) {
        self.now += Duration::from_secs(10);
        let tells = self.duty.pass(&mut self.told, self.now);
        assert_eq!(tells.expect("a pass"), []);
    }

    /// The folder of the times.
    fn costs(&self) -> PathBuf {
        let kitchen = &self.kitchen;
        kitchen.home().members_dir(&kitchen.id).join("costs")
    }

    /// The times counted so far.
    fn counted(&self) -> BTreeMap<String, Vec<u32>> {
        let stretches = self.kitchen.stretches();
        let [stretch] = stretches.as_slice() else {
            panic!("{stretches:?}");
        };
        stretch.commands.clone()
    }
}

/// A folder of stretches, as an earlier daemon left them.
struct Folder(PathBuf);

impl Folder {
    fn file(&self, stretch: &Stretch) -> PathBuf {
        self.0.join(format!(
            "{} {}.json",
            stretch.began.as_second(),
            stretch.version
        ))
    }

    fn keeps(&self, stretch: &Stretch) {
        fs::create_dir_all(&self.0).expect("the folder");
        fs::write(
            self.file(stretch),
            serde_json::to_vec(stretch).expect("a stretch"),
        )
        .expect("a file");
    }
}

/// The last of `stretches`' version against the one before, as the files of them tell.
fn against_before(stretches: &[Stretch]) -> Option<Compared> {
    let folder = tempfile::tempdir().expect("a folder");
    let (home, id) = (Home::at(folder.path()), store_id('1'));
    let kept = Folder(home.state_dir(&id).join("costs"));
    stretches.iter().for_each(|stretch| kept.keeps(stretch));
    let version = &stretches.last().expect("a stretch").version;
    Stretches::of(&home, &id)
        .compared(version)
        .expect("the stretches")
}

fn at(hours: u32) -> Timestamp {
    Timestamp::UNIX_EPOCH + HOUR * hours
}

/// A full stretch of `version` with `runs` runs of `co next` of `ms` each, and the duty `offers` at `core` seconds.
fn stretch(version: &str, began: u32, (runs, ms): (usize, u32), core: u64) -> Stretch {
    let offers = Cost {
        turns: 60,
        own_us: core * 1_000_000,
        ..Cost::default()
    };
    Stretch {
        version: version.to_owned(),
        commit: Some("aaaa".to_owned()),
        began: at(began),
        served_ms: 480_000,
        whole: Cost::default(),
        parts: BTreeMap::from([("duty offers".to_owned(), offers)]),
        commands: BTreeMap::from([("next".to_owned(), vec![ms; runs])]),
        refused: BTreeMap::new(),
    }
}

/// Breaks: leave out the programs, or the one that ran too long; read its time after it was waited for; count a thread
/// beside the part's for itself, or as a turn; count what follows an answer as a turn.
#[test]
fn a_part_costs_its_threads_time_and_its_programs() {
    let meter = meter();
    System::tell_ended(Used::ended);
    let run = |script: &str, within| {
        let argv = ["/bin/sh", "-c", script].map(str::to_owned);
        System::default().run(&Command::new(argv, within))
    };
    let busy = "i=0; while [ $i -lt 100000 ]; do i=$((i+1)); done";
    Part::route("kneads").does(|| {
        run(busy, MINUTE).expect("it runs");
        thread::scope(|scope| {
            let beside = scope.beside(|| run(busy, MINUTE).map(drop));
            beside.join().expect("the thread ends").expect("it runs");
        });
        run("while :; do :; done", MINUTE / 300).expect_err("it runs too long");
        Part::route("inside").does(|| Used::file(7));
    });
    Part::route("kneads").goes_on(|| Used::file(5));
    let parts = Work::take();
    let work = |name: &str| {
        parts
            .iter()
            .find(|(part, _)| part.to_string() == name)
            .map(|(_, work)| *work)
    };
    let kneads = work("route kneads").expect("the part");
    assert_eq!(
        (kneads.turns, kneads.used.programs, kneads.used.bytes),
        (1, 3, 12),
        "{kneads:?}"
    );
    assert!(
        kneads.used.children > MINUTE / 6000 && !kneads.own.is_zero(),
        "{kneads:?}"
    );
    assert_eq!(work("route inside"), None);
    drop(meter);
}

/// A turn that goes on for hours costs what its programs did so far. Breaks: count them once the turn ends; count them then once
/// more; or count the turn at each.
#[test]
fn a_program_counts_for_its_part_before_the_turn_ends() {
    let meter = meter();
    let work = |parts: BTreeMap<Part, Work>| {
        let found = parts
            .into_iter()
            .find(|(part, _)| part.to_string() == "route proves");
        found.map(|(_, work)| (work.turns, work.used.programs))
    };
    let (first, second) = Part::route("proves").does(|| {
        Work::ended(process::id());
        let first = work(Work::take());
        Work::ended(process::id());
        Work::ended(process::id());
        (first, work(Work::take()))
    });
    assert_eq!((first, second), (Some((0, 1)), Some((0, 2))));
    assert_eq!(work(Work::take()), Some((1, 0)));
    drop(meter);
}

/// Breaks: leave the threads that read a program's output or wait on it to nobody; count them after the answer came, or
/// as turns; or count what such a thread does beside that work for no part.
#[test]
fn a_part_costs_the_threads_that_read_its_programs() {
    let meter = meter();
    System::count_beside(Part::counts_beside);
    let argv = ["/bin/sh", "-c", "head -c 100000000 /dev/zero"].map(str::to_owned);
    let command = Command::new(argv, MINUTE);
    let alone = Part::route("reads").does(|| {
        let before = ThisThread::used();
        let done = System::default().run(&command).expect("it runs");
        assert_eq!(done.stdout.len(), 100_000_000);
        drop(done);
        ThisThread::used() - before
    });
    let parts = Work::take();
    let reads = parts
        .iter()
        .find(|(part, _)| part.to_string() == "route reads");
    let (_, reads) = reads.expect("the part");
    assert_eq!(reads.turns, 1, "{reads:?}");
    assert!(
        reads.own > alone + Duration::from_millis(5),
        "{alone:?} of {reads:?}"
    );
    assert!(
        parts.keys().all(|part| part.to_string() != "unnamed"),
        "{parts:?}"
    );
    drop(meter);
}

/// Breaks: lose what a thread does before its part's work or after it, or where it has none; or count that work in both.
#[test]
fn what_a_thread_does_beside_its_parts_counts_for_its_name() {
    let meter = meter();
    let bakes = || {
        Used::file(1);
        Part::route("kneads").does(|| Used::file(10));
        Used::file(100);
        Part::route("kneads").does(|| Used::file(1_000));
        Used::file(10_000);
    };
    let baker = thread::Builder::new()
        .name("co baker".to_owned())
        .spawn(bakes);
    baker.expect("a thread").join().expect("it ends");
    let waits = || {
        Work::of_this_thread();
        Used::file(3);
    };
    let porter = thread::Builder::new()
        .name("co porter".to_owned())
        .spawn(waits);
    porter.expect("a thread").join().expect("it ends");
    let parts = Work::take();
    let work = |name: &str| {
        let part = parts.iter().find(|(part, _)| part.to_string() == name);
        part.map(|(_, work)| (work.turns, work.used.bytes))
    };
    assert_eq!(work("route kneads"), Some((2, 1_010)));
    assert_eq!(work("baker"), Some((0, 10_101)), "{parts:?}");
    assert_eq!(work("porter"), Some((0, 3)), "{parts:?}");
    drop(meter);
}

/// Break: take a duty's turns outside the meter.
#[test]
fn a_duty_s_turns_are_a_part() {
    let meter = meter();
    let kitchen = Kitchen::open();
    let mut running = Running::default();
    let duty = kitchen.duty("1.0", at(0));
    running.start(&kitchen.desk.duties, duty).expect("a thread");
    running.stop();
    let parts = Work::take();
    let costs = parts
        .iter()
        .find(|(part, _)| part.to_string() == "duty costs");
    assert_eq!(costs.map(|(_, work)| work.turns), Some(1), "{parts:?}");
    drop(meter);
}

/// Breaks: begin a new stretch at each start; count the time the daemon was away; count another version's commands; count a
/// refused run among those that did their work, or for none.
#[test]
fn a_stretch_goes_on_after_a_restart_until_it_is_full() {
    let meter = meter();
    let kitchen = Kitchen::open();
    let mut told = CostsTold::default();
    let ran = kitchen.ran();
    ran.note("1.0", "next", MINUTE, true)
        .expect("without a daemon nothing is written");
    assert_eq!(kitchen.stretches(), []);

    let mut duty = kitchen.duty("1.0", at(0));
    let mut pass = |duty: &mut Costs<FakeGitHub>, now| {
        assert_eq!(duty.pass(&mut told, now).expect("a pass"), [])
    };
    pass(&mut duty, at(0) + MINUTE * 3);
    ran.note("1.0", "next", Duration::from_millis(30), true)
        .expect("a time");
    ran.note("1.0", "next", Duration::from_millis(2), false)
        .expect("a time");
    ran.note("0.9", "next", MINUTE, true).expect("a time");
    // The first look after it moves the lines aside, the second reads them.
    pass(&mut duty, at(0) + MINUTE * 4);
    pass(&mut duty, at(0) + MINUTE * 5);

    let mut again = kitchen.duty("1.0", at(5));
    pass(&mut again, at(5) + MINUTE * 3);
    pass(&mut again, at(5) + MINUTE * 5);
    let stretches = kitchen.stretches();
    let [full, next] = stretches.as_slice() else {
        panic!("{stretches:?}");
    };
    assert!(full.is_full() && !next.is_full(), "{stretches:?}");
    assert_eq!((full.began, full.served_ms), (at(0), 480_000));
    assert_eq!(
        full.commands,
        BTreeMap::from([("next".to_owned(), vec![30])])
    );
    assert_eq!(full.refused, BTreeMap::from([("next".to_owned(), vec![2])]));
    assert_eq!(full.runs(), 2);
    assert_eq!((next.began, next.served_ms), (at(5) + MINUTE * 3, 120_000));
    assert!(full.whole.own_us > 0);

    let mut later = kitchen.duty("1.0", at(24 * 40));
    pass(&mut later, at(24 * 40) + MINUTE);
    assert_eq!(
        kitchen.stretches().len(),
        1,
        "stretches older than 30 days go"
    );
    drop(meter);
}

/// Any member's command may write where the times lie. Breaks: read the lines as UTF-8 alone; read them through a link; wait
/// on a pipe; read a file to its end; count a line that the bound cut; leave what does not read where it lies.
#[test]
fn what_does_not_read_as_times_stops_no_later_pass() {
    let meter = meter();
    let mut looks = Looks::begun();
    let ran = looks.kitchen.ran();
    let costs = looks.costs();
    let lines = costs.join("commands.log");
    let time = |ms| {
        ran.note("1.0", "next", Duration::from_millis(ms), true)
            .expect("a time");
    };

    fs::write(&lines, b"\xff\n").expect("a byte that is no text");
    time(30);
    looks.pass();
    looks.pass();

    symlink("/dev/zero", &lines).expect("a link");
    ran.note("1.0", "next", MINUTE, true)
        .expect_err("no link is written through");
    looks.pass();
    looks.pass();

    let pipe = ["/usr/bin/mkfifo", lines.to_str().expect("a path")].map(str::to_owned);
    System::default()
        .run(&Command::new(pipe, MINUTE))
        .expect("a pipe");
    ran.note("1.0", "next", MINUTE, true)
        .expect_err("no pipe is waited on");
    looks.pass();
    looks.pass();

    // The bound of 4 MiB falls behind the first digit of the time.
    let cut = "1.0\tnext\t7";
    let mut long = "\n".repeat(4 * 1024 * 1024 - cut.len());
    long.push_str(cut);
    long.push_str("77\n");
    fs::write(&lines, long).expect("a long file");
    looks.pass();
    looks.pass();

    time(40);
    looks.pass();
    looks.pass();
    assert_eq!(
        looks.counted(),
        BTreeMap::from([("next".to_owned(), vec![30, 40])])
    );
    drop(meter);
}

/// Break: leave a folder that lies in the place of the times, or of those of the last look.
#[test]
fn a_folder_in_the_place_of_the_times_goes() {
    let meter = meter();
    let mut looks = Looks::begun();
    let costs = looks.costs();
    for (name, ms) in [("commands.log", 30), ("commands.taken", 40)] {
        let deep = costs.join(name).join("deep");
        fs::create_dir_all(&deep).expect("the folders");
        fs::write(deep.join("one"), "1.0\tnext\t7\n").expect("a file");
        looks.pass();
        looks
            .kitchen
            .ran()
            .note("1.0", "next", Duration::from_millis(ms), true)
            .expect("a time");
        looks.pass();
        looks.pass();
    }
    assert_eq!(
        looks.counted(),
        BTreeMap::from([("next".to_owned(), vec![30, 40])])
    );
    drop(meter);
}

/// Breaks: read a file with a second name; or rename the times onto their own second name, which leaves both.
#[test]
fn times_with_a_second_name_are_counted_once() {
    let meter = meter();
    let mut looks = Looks::begun();
    looks
        .kitchen
        .ran()
        .note("1.0", "next", Duration::from_millis(30), true)
        .expect("a time");
    let costs = looks.costs();
    fs::hard_link(costs.join("commands.log"), costs.join("commands.taken"))
        .expect("a second name");
    for _ in 0..4 {
        looks.pass();
    }
    assert_eq!(
        looks.counted(),
        BTreeMap::from([("next".to_owned(), vec![30])])
    );
    drop(meter);
}

/// Break: end the pass where the folder of the commands' times can't be made.
#[test]
fn a_file_in_the_place_of_their_folder_stops_no_count_of_the_daemon() {
    let meter = meter();
    let kitchen = Kitchen::open();
    let members = kitchen.home().members_dir(&kitchen.id);
    fs::create_dir_all(&members).expect("the members' folder");
    fs::write(members.join("costs"), "").expect("a file");
    let mut told = CostsTold::default();
    let mut duty = kitchen.duty("1.0", at(0));
    duty.pass(&mut told, at(0) + MINUTE).expect("a pass");
    let stretches = kitchen.stretches();
    let [stretch] = stretches.as_slice() else {
        panic!("{stretches:?}");
    };
    assert_eq!(stretch.served_ms, 60_000);
    drop(meter);
}

/// Break: go by the whole path to add a time.
#[test]
fn no_time_is_written_through_a_link_in_the_place_of_their_folder() {
    let kitchen = Kitchen::open();
    let members = kitchen.home().members_dir(&kitchen.id);
    fs::create_dir_all(&members).expect("the members' folder");
    let outside = kitchen.folder.path().join("outside");
    fs::create_dir(&outside).expect("a folder");
    symlink(&outside, members.join("costs")).expect("a link");
    kitchen
        .ran()
        .note("1.0", "next", MINUTE, true)
        .expect_err("no link is followed");
    assert_eq!(fs::read_dir(&outside).expect("it stands").count(), 0);
}

/// Breaks: keep the stretches, or the commands' times, in one folder for all companies of a home; let other users into the
/// members' folder.
#[test]
fn each_company_hears_of_its_own_costs_alone() {
    let meter = meter();
    let ours = Kitchen::open();
    let theirs = ours.beside();
    ours.keeps(&stretch("1.0", 0, (100, 50), 100));
    for kitchen in [&ours, &theirs] {
        kitchen.keeps(&stretch("2.0", 1, (100, 50), 400));
    }
    let hears = [&ours, &theirs].map(|kitchen| {
        let mut duty = kitchen.duty("2.0", at(2));
        let mut told = CostsTold::default();
        let tells = duty.pass(&mut told, at(2) + MINUTE).expect("a pass");
        (duty, told, tells.len())
    });
    assert_eq!(hears.each_ref().map(|(_, _, tells)| *tells), [1, 0]);

    let time = Duration::from_millis(30);
    theirs
        .ran()
        .note("2.0", "next", time, true)
        .expect("a time");
    for (mut duty, mut told, _) in hears {
        for minute in [2, 3] {
            duty.pass(&mut told, at(2) + MINUTE * minute)
                .expect("a pass");
        }
    }
    let runs = [&ours, &theirs].map(|kitchen| {
        let stretches = kitchen.stretches();
        stretches.last().expect("the one that goes on").runs()
    });
    assert_eq!(runs, [0, 1]);
    let members = theirs.home().members_dir(&theirs.id);
    let mode = fs::metadata(members).expect("the folder").mode();
    assert_eq!(mode & 0o777, 0o700);
    drop(meter);
}

/// Breaks: give the shared folder to the company that looks first; leave it, or its commands' times, behind; take it again.
#[test]
fn the_shared_stretches_go_once_to_the_company_that_wrote_them() {
    let meter = meter();
    let ours = Kitchen::open();
    let new = ours.beside();
    let shared = Folder(ours.home().state().join("costs"));
    shared.keeps(&stretch("1.0", 0, (100, 50), 100));
    shared.keeps(&stretch("2.0", 1, (100, 50), 100));
    fs::write(shared.0.join("commands.log"), "2.0\tnext\t30\n").expect("a time");
    let pass = |kitchen: &Kitchen, told: &str, began| {
        let mut told: CostsTold = serde_json::from_str(told).expect("what was told");
        let mut duty = kitchen.duty("3.0", at(began));
        duty.pass(&mut told, at(began) + MINUTE).expect("a pass");
        let stretches = kitchen.stretches();
        stretches
            .into_iter()
            .map(|stretch| stretch.version)
            .collect::<Vec<_>>()
    };
    assert_eq!(pass(&new, r#"{"compared": []}"#, 2), ["3.0"]);
    let wrote = r#"{"compared": ["2.0"]}"#;
    assert_eq!(pass(&ours, wrote, 2), ["1.0", "2.0", "3.0"]);
    assert!(!shared.0.exists(), "it is moved");
    assert!(!ours.kept().0.join("commands.log").exists());

    shared.keeps(&stretch("2.0", 1, (100, 50), 100));
    for kitchen in [&ours, &new] {
        let before = kitchen.stretches().len();
        assert_eq!(pass(kitchen, wrote, 2).len(), before);
    }
    drop(meter);
}

/// Breaks: compare by the stretch alone, or by the run alone.
#[test]
fn a_part_is_costlier_by_the_stretch_and_by_the_run() {
    let before = stretch("1.0", 0, (100, 50), 100);
    let costlier = |now: Stretch| {
        let found = against_before(&[before.clone(), now])
            .expect("a version before")
            .costlier();
        found
            .into_iter()
            .map(|one| one.what.to_string())
            .collect::<Vec<_>>()
    };
    assert_eq!(costlier(stretch("2.0", 2, (100, 50), 200)), ["duty offers"]);
    assert_eq!(
        costlier(stretch("2.0", 2, (200, 50), 200)),
        [""; 0],
        "twice the load"
    );
    assert_eq!(
        costlier(stretch("2.0", 2, (50, 50), 140)),
        [""; 0],
        "half the load"
    );
    assert_eq!(
        costlier(stretch("2.0", 2, (100, 50), 130)),
        [""; 0],
        "not clearly"
    );
    assert_eq!(costlier(stretch("2.0", 2, (100, 200), 100)), ["co next"]);
    assert_eq!(
        costlier(stretch("2.0", 2, (10, 200), 10)),
        [""; 0],
        "too few runs"
    );

    let mut new = stretch("2.0", 1, (100, 50), 40);
    new.parts = BTreeMap::from([("route fresh".to_owned(), new.parts["duty offers"])]);
    let stretches = [stretch("1.0", 0, (100, 50), 40), new];
    let compared = against_before(&stretches).expect("a version before");
    let said: Vec<String> = compared
        .costlier()
        .iter()
        .map(ToString::to_string)
        .collect();
    assert_eq!(
        said,
        ["- **route fresh:** 40.0 s of processor time, none before"]
    );

    let small = [
        stretch("1.0", 0, (100, 50), 1),
        stretch("2.0", 1, (100, 50), 9),
    ];
    let compared = against_before(&small).expect("a version before");
    assert_eq!(
        compared.costlier(),
        [],
        "eight seconds a stretch are nothing"
    );
    let alone = stretch("1.0", 0, (100, 50), 1);
    assert!(against_before(&[alone]).is_none());
}

/// What a build reads goes with what is built, whichever version serves. Breaks: compare with a version's first stretch alone;
/// with its last one alone; or take a part for one that seldom runs which ran in a later stretch of each version before.
#[test]
fn each_stretch_of_a_version_before_counts() {
    let told = |later: Stretch| {
        let stretches = [
            stretch("1.0", 0, (100, 50), 100),
            later,
            stretch("1.0", 2, (100, 50), 100),
            stretch("2.0", 3, (100, 200), 500),
        ];
        let compared = against_before(&stretches).expect("a version before");
        assert_eq!(compared.earlier(), "1.0");
        let found = compared.costlier();
        found.iter().map(ToString::to_string).collect::<Vec<_>>()
    };
    assert_eq!(told(stretch("1.0", 1, (100, 200), 450)), [""; 0]);
    let said = [
        "- **co next:** 200 ms in the middle, before 60 ms in the middle",
        "- **duty offers:** 500.0 s of processor time, before 250.0 s of processor time; 2.0 times as much for each command \
         that ran",
    ];
    assert_eq!(told(stretch("1.0", 1, (100, 60), 250)), said);

    let stretches = [
        with_disk(stretch("1.0", 0, (100, 50), 1), None),
        with_disk(stretch("1.0", 1, (100, 50), 1), Some(790)),
        with_disk(stretch("2.0", 2, (100, 50), 1), Some(790)),
    ];
    let compared = against_before(&stretches).expect("a version before");
    assert_eq!((compared.costlier(), compared.aside()), (vec![], None));
}

/// What a part does only now and then costs much in some stretches, whichever version serves. Breaks: compare with the
/// last version alone, with the least of the three, or with a fourth; count one that served for less than a stretch;
/// want three before.
#[test]
fn a_version_is_set_against_the_dearest_of_the_three_before() {
    let told = |cores: &[u64]| {
        let stretches: Vec<Stretch> = cores
            .iter()
            .zip(0..)
            .map(|(core, n)| stretch(&format!("{n}.0"), n, (100, 50), *core))
            .collect();
        against_before(&stretches).map(|compared| {
            let costlier = compared.costlier();
            costlier.iter().map(ToString::to_string).collect::<Vec<_>>()
        })
    };
    let said = |before: &str, times: &str| {
        Some(vec![format!(
            "- **duty offers:** 500.0 s of processor time, before {before} s of processor time; {times} times as much \
             for each command that ran"
        )])
    };
    assert_eq!(told(&[400, 100, 120, 500]), Some(vec![]));
    assert_eq!(told(&[900, 250, 100, 120, 500]), said("250.0", "2.0"));
    assert_eq!(told(&[100, 250, 500]), said("250.0", "2.0"), "two before");
    assert_eq!(told(&[100, 500]), said("100.0", "5.0"), "one before");
    assert_eq!(told(&[500]), None, "none before");

    let short = Stretch {
        served_ms: 420_000,
        ..stretch("1.0", 1, (100, 50), 500)
    };
    let stretches = [
        stretch("0.0", 0, (100, 50), 100),
        short,
        stretch("2.0", 2, (100, 50), 500),
    ];
    let compared = against_before(&stretches).expect("a version before");
    assert_eq!(compared.earlier(), "0.0");
    assert_eq!(compared.costlier().len(), 1);
}

/// `stretch` in which the part `disk` ran too, at `core` seconds, which the whole daemon's cost holds beside 100 s of its own.
fn with_disk(mut stretch: Stretch, core: Option<u64>) -> Stretch {
    let seconds = |core: u64| Cost {
        turns: 1,
        own_us: core * 1_000_000,
        ..Cost::default()
    };
    stretch.whole = seconds(100 + core.unwrap_or_default());
    stretch
        .parts
        .extend(core.map(|core| ("disk".to_owned(), seconds(core))));
    stretch
}

/// Breaks: hold a part that a version before lacks against the three versions alone; take one stretch in which it ran, or a
/// fourth; one from more than a week before; one that is not full or lasted too long; or leave the part in the whole daemon's
/// cost, of the version or of one before.
#[test]
fn a_part_that_seldom_runs_is_set_against_the_last_times_it_ran() {
    const NOW: u32 = 24 * 8;
    let told = |earlier: &[(u32, Option<u64>)], now: Option<u64>| {
        let ran = earlier
            .iter()
            .map(|&(ago, core)| with_disk(stretch("0.0", NOW - ago, (100, 50), 1), core));
        let before = [("1.0", 3), ("1.1", 2), ("1.2", 1)];
        let before = before.map(|(version, ago)| {
            with_disk(stretch(version, NOW - ago, (100, 50), 1), None)
        });
        let now = with_disk(stretch("2.0", NOW, (100, 50), 1), now);
        let stretches: Vec<Stretch> = ran.chain(before).chain([now]).collect();
        let found = against_before(&stretches)
            .expect("a version before")
            .costlier();
        found.iter().map(ToString::to_string).collect::<Vec<_>>()
    };
    let said = |before: &str| {
        vec![format!(
            "- **disk:** 790.0 s of processor time, before {before} s of processor time; {:.1} times as much for each \
             command that ran",
            790.0 / before.parse::<f64>().expect("a number")
        )]
    };
    assert_eq!(told(&[(9, Some(824))], Some(790)), [""; 0]);
    assert_eq!(told(&[(9, Some(400))], Some(790)), said("400.0"));
    assert_eq!(
        told(&[(9, Some(824)), (8, Some(100))], Some(790)),
        [""; 0],
        "the dearest of them"
    );
    assert_eq!(
        told(
            &[
                (9, Some(824)),
                (8, Some(100)),
                (7, Some(100)),
                (6, None),
                (5, Some(400))
            ],
            Some(790)
        ),
        said("400.0"),
        "the last three in which it ran"
    );
    let new = [
        "- **disk:** 790.0 s of processor time, none before",
        "- **the whole daemon:** 890.0 s of processor time, before 100.0 s of processor time; 8.9 times as much for each \
         command that ran",
    ];
    assert_eq!(told(&[], Some(790)), new, "it never ran");
    assert_eq!(
        told(&[(24 * 7 + 1, Some(824))], Some(790)),
        new,
        "more than a week before"
    );
}

/// Breaks: count a stretch that is not full, or one that lasted too long, among those in which a part ran, or among those of a
/// version before.
#[test]
fn only_a_stretch_as_long_as_another_tells_what_a_seldom_part_costs() {
    for served_ms in [420_000, 1_080_000] {
        let ran = Stretch {
            served_ms,
            ..with_disk(stretch("1.0", 1, (100, 50), 1), Some(2_000))
        };
        let stretches = [
            with_disk(stretch("1.0", 0, (100, 50), 1), None),
            ran,
            with_disk(stretch("2.0", 2, (100, 50), 1), Some(790)),
        ];
        let compared = against_before(&stretches).expect("a version before");
        assert_eq!(compared.costlier().len(), 2, "{served_ms}");
    }
}

/// A part that ran in one version's first minutes hides nothing of the next one's cost. Breaks: take it out of the version's cost
/// alone; take out a part that ran in each version before.
#[test]
fn the_whole_daemon_is_compared_without_the_parts_that_seldom_run() {
    let whole = |disk: [Option<u64>; 2]| {
        let [first, second] = disk;
        let mut now = with_disk(stretch("3.0", 2, (100, 50), 1), None);
        now.whole.own_us = 300_000_000;
        let stretches = [
            with_disk(stretch("1.0", 0, (100, 50), 1), first),
            with_disk(stretch("2.0", 1, (100, 50), 1), second),
            now,
        ];
        let compared = against_before(&stretches).expect("versions before");
        let found = compared.costlier();
        let found = found.iter().map(|one| one.what.to_string());
        (found.collect::<Vec<_>>(), compared.aside())
    };
    let aside = "Not in each of these versions: disk. Such a part is set against the last times it ran, up to a week back, and \
                 the whole daemon is compared without it.";
    assert_eq!(
        whole([None, Some(790)]),
        (vec!["the whole daemon".to_owned()], Some(aside.to_owned()))
    );
    assert_eq!(whole([Some(790), Some(790)]), (vec![], None));
}

/// A start weighs less in a stretch that lasted longer, so the two are not set against each other. Breaks: compare with
/// one of 18 minutes; look for a later stretch of the same version; add the two stretches of a version that served for
/// eleven minutes.
#[test]
fn a_stretch_that_lasted_too_long_is_passed_over() {
    let of = |served_ms, version, began, core| Stretch {
        served_ms,
        ..stretch(version, began, (100, 50), core)
    };
    let long = of(1_080_000, "1.0", 1, 100);
    let now = stretch("2.0", 4, (100, 50), 500);
    let earlier = |stretches: &[Stretch]| {
        against_before(stretches).map(|compared| compared.earlier())
    };
    assert_eq!(earlier(&[long.clone(), now.clone()]), None);
    let later = stretch("1.0", 2, (100, 50), 100);
    assert_eq!(earlier(&[long.clone(), later, now.clone()]), None);
    let before = stretch("0.0", 0, (100, 50), 100);
    assert_eq!(
        earlier(&[before, long, now.clone()]).as_deref(),
        Some("0.0")
    );

    let eleven = [
        stretch("1.0", 1, (100, 50), 100),
        of(180_000, "1.0", 2, 900),
        now,
    ];
    let compared = against_before(&eleven).expect("a version before");
    let said = compared.costlier();
    assert!(said[0].to_string().contains("before 100.0 s"), "{said:?}");
}

/// A team lead hears once of each part that costs more, with the request that changed it. Breaks: tell its author; tell
/// before the stretch is full; tell again after a restart; tell whoever changed a test; or ask GitHub for each commit.
#[test]
fn a_team_lead_hears_which_request_made_a_part_cost_more() {
    let meter = meter();
    let kitchen = Kitchen::open();
    kitchen.keeps(&stretch("1.0", 0, (100, 50), 100));
    kitchen.keeps(&Stretch {
        served_ms: 480_000 - 60_000,
        whole: Cost {
            own_us: 400_000_000,
            ..Cost::default()
        },
        ..stretch("2.0", 1, (100, 200), 400)
    });
    let mut told = CostsTold::default();
    let mut duty = kitchen.duty("2.0", at(2));
    let short = duty.pass(&mut told, at(2) + MINUTE / 2).expect("a pass");
    assert_eq!(short, []);
    let tells = duty.pass(&mut told, at(2) + MINUTE).expect("a pass");
    assert_eq!(kitchen.github.take_calls()["merged"].calls, 1);
    let [tell] = tells.as_slice() else {
        panic!("one message: {tells:?}")
    };
    assert_eq!(tell.address, TEAM_LEAD);
    for part in [
        "duty offers",
        "400.0 s",
        "100.0 s",
        "4.0 times",
        &format!("\n  Changed by {}", Changed::request(7)),
        "**co next:** 200 ms",
        "**the whole daemon:**",
    ] {
        assert!(tell.text.contains(part), "{part} in {}", tell.text);
    }
    assert!(!tell.text.contains(&Changed::request(8)), "{}", tell.text);

    assert_eq!(duty.pass(&mut told, at(4)).expect("a pass"), []);
    let mut again = kitchen.duty("2.0", at(5));
    assert_eq!(again.pass(&mut told, at(6)).expect("a pass"), []);
    drop(meter);
}

/// Breaks: keep the last version alone; keep those whose stretches are gone.
#[test]
fn a_way_back_tells_nothing_again() {
    let meter = meter();
    let kitchen = Kitchen::open();
    kitchen.keeps(&stretch("1.0", 0, (100, 50), 100));
    kitchen.keeps(&stretch("2.0", 1, (100, 50), 400));
    kitchen.keeps(&stretch("3.0", 2, (100, 50), 1600));
    let mut told = CostsTold::default();
    let mut tells = |version: &str, began: u32| {
        let mut duty = kitchen.duty(version, at(began));
        duty.pass(&mut told, at(began) + MINUTE)
            .expect("a pass")
            .len()
    };
    let told = ["2.0", "3.0", "2.0", "3.0"]
        .into_iter()
        .zip(3..)
        .map(|(version, began)| tells(version, began));
    assert_eq!(told.collect::<Vec<_>>(), [1, 1, 0, 0]);
    drop(meter);
}

/// Breaks: set the first stretch alone against the dearest before; tell at each pass, or again what the first stretch told;
/// tell of a few dear stretches among the others, of as few before, or of a version in which more commands ran.
#[test]
fn a_rise_that_stays_is_told_once_below_the_dearest_stretch_before() {
    let meter = meter();
    let of = |version, began, runs, core: u64| Stretch {
        whole: Cost {
            own_us: core * 1_000_000,
            ..Cost::default()
        },
        ..stretch(version, began, (runs, 50), 0)
    };
    let mixed = [100, 400, 100, 100, 100];
    let few = [110, 110, 390, 390, 110];
    for (before, runs, later, tells) in [
        (&mixed[..], 100, [220; 5], [0, 0, 0, 0, 1, 0]),
        (&mixed, 100, few, [0; 6]),
        (&mixed, 250, [220; 5], [0; 6]),
        (&mixed[..4], 100, [220; 5], [0; 6]),
        (&[100; 5], 100, [220; 5], [1, 0, 0, 0, 0, 0]),
    ] {
        let kitchen = Kitchen::open();
        for (began, core) in (0..).zip(before) {
            kitchen.keeps(&of("1.0", began, 100, *core));
        }
        let mut told = CostsTold::default();
        let mut hears = Vec::new();
        for (began, core) in (0..).zip(later) {
            kitchen.keeps(&of("2.0", 10 + 2 * began, runs, core));
            let until = at(11 + 2 * began);
            let mut duty = kitchen.duty("2.0", until);
            hears.extend(duty.pass(&mut told, until + MINUTE));
        }
        let mut again = kitchen.duty("2.0", at(30));
        hears.extend(again.pass(&mut told, at(30) + MINUTE));
        let counts: Vec<usize> = hears.iter().map(Vec::len).collect();
        assert_eq!(counts, tells, "{before:?}, then {later:?} with {runs} runs");
        for tell in hears.iter().flatten() {
            assert_eq!(tell.address, TEAM_LEAD);
            let said = "**the whole daemon:** 220.0 s of processor time, before 100.0 s of processor time; 2.2 times as much";
            assert!(tell.text.contains(said), "{}", tell.text);
        }
    }
    drop(meter);
}

/// Break: fail the pass.
#[test]
fn a_team_lead_hears_of_them_all_where_no_request_is_known() {
    let meter = meter();
    let kitchen = Kitchen::open();
    kitchen.keeps(&Stretch {
        commit: Some("gone".to_owned()),
        ..stretch("1.0", 0, (100, 50), 100)
    });
    kitchen.keeps(&stretch("2.0", 1, (100, 50), 400));
    let mut duty = kitchen.duty("2.0", at(2));
    let tells = duty
        .pass(&mut CostsTold::default(), at(2) + MINUTE)
        .expect("a pass");
    let [tell] = tells.as_slice() else {
        panic!("{tells:?}")
    };
    assert!(
        tell.address == TEAM_LEAD && tell.text.contains("duty offers"),
        "{tell:?}"
    );
    drop(meter);
}

/// Break: compare what stands in the two files.
#[test]
fn a_stretch_that_lasted_longer_counts_by_its_pace() {
    let long = |version, began, core| Stretch {
        served_ms: 600_000,
        ..stretch(version, began, (125, 50), core)
    };
    let stretches = [long("1.0", 0, 125), stretch("2.0", 10, (100, 50), 400)];
    let compared = against_before(&stretches).expect("a version before");
    let said: Vec<String> = compared
        .costlier()
        .iter()
        .map(ToString::to_string)
        .collect();
    let costlier = "- **duty offers:** 400.0 s of processor time, before 100.0 s of processor time; 4.0 times as much for \
                    each command that ran";
    assert_eq!(said, [costlier]);
    let stretches = [stretch("1.0", 0, (100, 50), 100), long("2.0", 1, 180)];
    let compared = against_before(&stretches).expect("a version before");
    assert_eq!(compared.costlier(), []);
}

/// Break: compare the refused runs too: most of those before ended at once, and the middle of all is then theirs.
#[test]
fn a_command_is_compared_by_the_runs_that_did_their_work() {
    let refusing = |version, began, (runs, ms), refused| Stretch {
        refused: BTreeMap::from([("next".to_owned(), vec![210; refused])]),
        ..stretch(version, began, (runs, ms), 100)
    };
    let before = refusing("1.0", 0, (25, 3_100), 75);
    let same = [before.clone(), refusing("2.0", 1, (62, 3_200), 0)];
    let compared = against_before(&same).expect("a version before");
    assert_eq!(compared.costlier(), []);
    let slower = [before, refusing("2.0", 1, (25, 6_200), 75)];
    let compared = against_before(&slower).expect("a version before");
    let said: Vec<String> = compared
        .costlier()
        .iter()
        .map(ToString::to_string)
        .collect();
    assert_eq!(
        said,
        ["- **co next:** 6200 ms in the middle, before 3100 ms in the middle"]
    );
}

/// A stretch of an earlier version may lack a number that this one counts, and the others are never opened. Breaks: ask for
/// each field; read all stretches; look for the last times that a part ran which costs too little to be told.
#[test]
fn only_the_stretches_that_are_compared_are_read() {
    let kitchen = Kitchen::open();
    let kept = kitchen.kept();
    kitchen.keeps(&stretch("1.0", 1, (100, 50), 30));
    let fewer = r#"{"version": "2.0", "served_ms": 480000, "whole": {"own_us": 5}}"#;
    fs::write(kept.file(&stretch("2.0", 2, (0, 0), 0)), fewer).expect("a file");
    kitchen.keeps(&stretch("2.5", 3, (100, 50), 30));
    kitchen.keeps(&stretch("3.0", 4, (100, 50), 30));
    for (version, began) in [("0.0", 0), ("3.0", 5)] {
        fs::write(kept.file(&stretch(version, began, (0, 0), 0)), "no stretch")
            .expect("a file");
    }
    let compared = Stretches::of(&kitchen.home(), &kitchen.id)
        .compared("3.0")
        .expect("the stretches")
        .expect("a version before");
    assert_eq!(
        compared
            .before
            .iter()
            .map(|before| (&*before.version, before.whole.own_us))
            .collect::<Vec<_>>(),
        [("2.5", 0), ("2.0", 5), ("1.0", 0)]
    );
    assert_eq!(compared.now.began, at(4));
}

/// Breaks: sort by name; leave out what belongs to no part, the refused runs, or a command that was only refused.
#[test]
fn the_table_begins_with_the_dearest() {
    let mut now = stretch("2.0", 1, (100, 50), 5);
    let dear = Cost {
        children_us: 9_000_000,
        ..Cost::default()
    };
    now.parts.insert("route zeta".to_owned(), dear);
    now.whole.children_us = 20_000_000;
    now.commands.insert("slow".to_owned(), vec![10, 900, 700]);
    now.refused.insert("slow".to_owned(), vec![5, 5]);
    now.refused.insert("never".to_owned(), vec![5]);
    let printed = Table {
        stretch: now,
        compared: None,
    }
    .to_string();
    let place = |text: &str| {
        printed
            .find(text)
            .unwrap_or_else(|| panic!("{text} in {printed}"))
    };
    assert!(place("route zeta") < place("duty offers"), "{printed}");
    assert!(place("\nslow") < place("\nnext"), "{printed}");
    let line = |name: &str| {
        let line = printed.lines().find(|line| line.starts_with(name));
        line.expect("a line").split_whitespace().collect::<Vec<_>>()
    };
    assert_eq!(line("slow"), ["slow", "3", "700", "900", "2"]);
    assert_eq!(line("never"), ["never", "0", "0", "0", "1"]);
    assert_eq!(line("of it in no part")[7], "11.0", "{printed}");
}
