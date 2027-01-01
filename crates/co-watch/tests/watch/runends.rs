//! Each member hears once that its hold of the machine's queue began and how its run there ended.

use std::{
    fs,
    os::unix::fs::symlink,
    path::PathBuf,
    sync::Arc,
    time::Duration,
};

use co_core::{
    At,
    Build,
};
use co_messages::{
    members::KeptStaff,
    messages::{
        record::{
            Sent,
            Wake,
        },
        room::Part,
    },
};
use co_run::{
    End,
    Entry,
    GRACE,
    InTurn,
    Lane,
    OfPush,
    Out,
    PickedTests,
    Place,
    Runners,
    Runs,
    SlowServer,
    Target,
    Tested,
    USUAL_BACK,
    What,
};
use co_watch::{
    duty::{
        Duty as _,
        Passed,
    },
    runends::RunEnds,
};
use jiff::{
    SignedDuration,
    Timestamp,
};
use tempfile::TempDir;

use crate::{
    duties::Desk,
    places::Leaves as _,
};

const NOW: &str = "2026-12-18T00:00:00+00:00";
const ADA: &str = "dry-ada";
/// Two commits of a clone.
const HEAD: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const OLD: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

/// A desk with one more member, and a queue.
struct Case {
    desk: Desk,
    folder: TempDir,
    runs: Runs,
    build: Build,
}

/// The words of a run that switches guards off, which nobody waits for.
pub(crate) fn hint() -> InTurn {
    InTurn {
        tree: "a".repeat(40).parse().expect("a tree"),
        option: "--word".to_owned(),
        first: "0".to_owned(),
        words: ["1", "2", "3"].map(str::to_owned).into(),
        names: ["A.sol:1 a", "A.sol:2 b", "A.sol:3 c"]
            .map(str::to_owned)
            .into(),
        sets: vec!["test/Block.t.sol".to_owned()],
    }
}

impl Case {
    fn new() -> Case {
        let desk = Desk::planned(&[]);
        desk.hire("local_ada", ADA, "developer");
        desk.at(NOW);
        let folder = tempfile::tempdir().expect("a folder");
        let runs = Runs::at(folder.path()).expect("a queue");
        Case {
            desk,
            folder,
            runs,
            build: Build::compiled(),
        }
    }

    fn add(&self, owner: &str) -> Place {
        self.add_command(owner, &["cargo", "test"])
    }

    fn add_command(&self, owner: &str, command: &[&str]) -> Place {
        self.runs
            .add(Case::what(owner, command), now())
            .expect("a place")
    }

    /// A run of `commit`.
    fn add_of(&self, owner: &str, commit: &str) -> Place {
        self.runs
            .add(Case::of_commit(owner, commit), now())
            .expect("a place")
    }

    fn of_commit(owner: &str, commit: &str) -> What {
        What {
            commit: Some(commit.parse().expect("a commit")),
            ..Case::what(owner, &["cargo", "test"])
        }
    }

    fn what(owner: &str, command: &[&str]) -> What {
        What::of(owner, "/work/engine", command.iter().copied())
    }

    /// Ends a run a minute ago, which nothing else joins any more.
    fn end(&self, place: Place, end: End) {
        self.end_at("2026-12-17T23:59:00+00:00", place, end);
    }

    /// Ends a run at `when` as its process does: its file says how, then its lock goes.
    fn end_at(&self, when: &str, place: Place, end: End) {
        self.end_told((when, None), place, end);
    }

    /// The same, a minute ago, of a run whose tests another machine told.
    fn end_as(&self, place: Place, end: End, tested: Option<Tested>) {
        self.end_told(("2026-12-17T23:59:00+00:00", tested), place, end);
    }

    fn end_told(&self, (when, tested): (&str, Option<Tested>), place: Place, end: End) {
        let mut entry: Entry = place.entry().clone();
        entry.tested = tested;
        entry.ended = Some(when.parse().expect("a moment"));
        entry.end = Some(end);
        let file = self.folder.path().join(format!("{}.json", entry.id));
        fs::write(file, serde_json::to_string(&entry).expect("a document"))
            .expect("its file");
        self.runs.leaves(place);
    }

    /// Whom a pass told, and what, that finds a folder where the file `name` of the queue stands, which nobody can read.
    fn told_without(&self, name: &str) -> Vec<(String, String)> {
        let [file, aside] = [name, "aside"].map(|name| self.folder.path().join(name));
        fs::rename(&file, &aside).expect("the file is put aside");
        fs::create_dir(&file).expect("a folder in its place");
        let told = self.told();
        fs::remove_dir(&file).expect("the folder goes");
        fs::rename(&aside, &file).expect("the file is back");
        told
    }

    /// Whom a pass told, and what.
    fn told(&self) -> Vec<(String, String)> {
        let sent = self.sent().into_iter();
        sent.map(|sent| (sent.to.join(" "), sent.text)).collect()
    }

    /// The messages of a pass.
    fn sent(&self) -> Vec<Sent> {
        self.pass().0
    }

    /// The messages of a pass, and the duty after it.
    fn pass(&self) -> (Vec<Sent>, RunEnds) {
        let staff = Arc::new(KeptStaff::of(Arc::clone(self.desk.store.reading())));
        let runs = self.runs.clone();
        let room = Arc::clone(&self.desk.room);
        let due = None;
        let mut duty = RunEnds {
            runs,
            build: self.build.clone(),
            staff,
            room,
            due,
        };
        let Passed::Told(ids) = self.desk.duties.turn(&mut duty) else {
            panic!("the pass did not run")
        };
        let sent = ids
            .into_iter()
            .map(|id| self.desk.room.logged(id))
            .collect();
        (sent, duty)
    }

    /// The text of the one notice after a run of `command` with this output ended.
    fn told_of(&self, command: What, output: &str, end: End) -> String {
        let place = self.runs.add(command, now()).expect("a place");
        self.told();
        fs::write(self.runs.log(place.id()), output).expect("its output");
        self.end(place, end);
        let [(_, text)] = self.told().try_into().expect("one notice");
        text
    }

    /// The notice of run `id`, which stands as `state`.
    fn notice(&self, id: u64, state: &str) -> Vec<(String, String)> {
        let log = self.runs.log(id);
        let text = format!(
            "**Run {id} {state}:** `cargo test`; its output: {}",
            log.display()
        );
        vec![("local_ada".to_owned(), text)]
    }
}

/// How a run of `cargo test` ended that printed nothing.
const UNCOUNTED: &str = "passed, its output does not tell how many tests ran";

fn now() -> At {
    NOW.parse().expect("a moment")
}

/// Breaks: tell each end by itself; count the minute anew at each end, or let the next pass come after it; or keep an end
/// though nothing else of its member is open. Each run is of a commit of its own.
#[test]
fn ends_within_a_minute_are_one_message_while_others_are_open() {
    let case = Case::new();
    let commits = ["a", "b", "c", "d"].map(|digit| digit.repeat(40));
    let [first, second, third, last] = commits.map(|commit| case.add_of(ADA, &commit));
    let texts = |notices: &[(u64, &str)]| -> Vec<String> {
        let each = notices
            .iter()
            .flat_map(|(id, state)| case.notice(*id, state));
        vec![each.map(|(_, text)| text).collect::<Vec<_>>().join("\n\n")]
    };
    let pass = |at: &str| -> (Vec<String>, Duration) {
        case.desk.at(at);
        let (sent, duty) = case.pass();
        let every = duty.every(at.parse().expect("a moment"));
        (sent.into_iter().map(|sent| sent.text).collect(), every)
    };
    let failed = "failed, exit code 101";
    pass("2026-12-18T00:00:00+00:00");
    case.end_at("2026-12-18T00:00:00+00:00", first, End::Failed(Some(101)));
    let within = |seconds| (Vec::<String>::new(), Duration::from_secs(seconds));
    assert_eq!(pass("2026-12-18T00:00:10+00:00"), within(50));
    case.end_at("2026-12-18T00:00:40+00:00", second, End::Failed(Some(101)));
    assert_eq!(pass("2026-12-18T00:00:40+00:00"), within(20));
    assert_eq!(
        pass("2026-12-18T00:01:00+00:00").0,
        texts(&[(1, failed), (2, failed)])
    );

    case.end_at("2026-12-18T00:02:00+00:00", third, End::Failed(Some(101)));
    assert_eq!(pass("2026-12-18T00:02:00+00:00"), within(60));
    case.end_at("2026-12-18T00:02:05+00:00", last, End::Passed);
    assert_eq!(
        pass("2026-12-18T00:02:05+00:00").0,
        texts(&[(3, failed), (4, UNCOUNTED)])
    );
}

/// Breaks: tell a run while another one of its commit is open, the failed one too; keep it for a run of another commit, of
/// another clone or of another member; or forget it as the next pass comes.
#[test]
fn the_runs_of_a_commit_are_told_once_all_of_them_ended() {
    let case = Case::new();
    let [first, second, third, other] =
        [ADA, ADA, ADA, "dev"].map(|owner| case.add_of(owner, HEAD));
    let next = case.add_of(ADA, OLD);
    let elsewhere = What {
        clone: PathBuf::from("/work/pages"),
        ..Case::of_commit(ADA, HEAD)
    };
    let elsewhere = case.runs.add(elsewhere, now()).expect("a place");
    let texts = |notices: &[(u64, &str)]| -> Vec<(String, String)> {
        let each = notices
            .iter()
            .flat_map(|(id, state)| case.notice(*id, state));
        let text: Vec<String> = each.map(|(_, text)| text).collect();
        vec![("local_ada".to_owned(), text.join("\n\n"))]
    };
    let failed = "failed, exit code 101";
    assert_eq!(case.told(), []);
    case.end(first, End::Passed);
    assert_eq!(case.told(), []);
    case.end(second, End::Failed(Some(101)));
    assert_eq!(case.told(), []);
    let alone = next.id();
    case.end(next, End::Failed(Some(101)));
    assert_eq!(case.told(), texts(&[(alone, failed)]));
    case.end(third, End::Passed);
    assert_eq!(
        case.told(),
        texts(&[(1, UNCOUNTED), (2, failed), (3, UNCOUNTED)])
    );
    assert_eq!(case.told(), []);
    drop((other, elsewhere));
}

/// Breaks: keep a run's end for one of the same commit whose files hold other uncommitted changes; or tell it while one of
/// the same files is open.
#[test]
fn a_run_waits_for_none_of_other_uncommitted_files() {
    let case = Case::new();
    let [first, same, mended] = [OLD, OLD, HEAD].map(|tree| {
        let what = What {
            tree: Some(tree.parse().expect("a tree")),
            ..Case::of_commit(ADA, HEAD)
        };
        case.runs.add(what, now()).expect("a place")
    });
    let failed = "failed, exit code 101";
    assert_eq!(case.told(), []);
    case.end(first, End::Failed(Some(101)));
    assert_eq!(case.told(), []);
    case.end(same, End::Failed(Some(101)));
    let texts = [1, 2].map(|id| case.notice(id, failed).remove(0).1);
    assert_eq!(case.told(), [("local_ada".to_owned(), texts.join("\n\n"))]);
    drop(mended);
}

/// Breaks: tell of each check beside the push that waits for it; keep the end of a push, or of another run, until the last of
/// them; or stay silent where the process of a push dies.
#[test]
fn a_push_tells_its_own_end_and_none_of_its_checks() {
    let case = Case::new();
    let sends = || {
        OfPush::Sends(Target {
            remote: "https://github.com/ada/engine.git".to_owned(),
            refs: ["refs/heads/lights".to_owned()].into(),
        })
    };
    let add = |push: OfPush| {
        let what = What {
            push: Some(push),
            ..Case::what(ADA, &["cargo", "test"])
        };
        case.runs.add(what, now()).expect("a place")
    };
    let push = add(sends());
    let [failed, passed] = [(); 2].map(|()| add(OfPush::Checks(push.id())));
    let own = case.add(ADA);
    assert_eq!(case.told(), []);
    let id = own.id();
    case.end(own, End::Passed);
    assert_eq!(case.told(), case.notice(id, UNCOUNTED));
    case.end(failed, End::Failed(Some(101)));
    case.end(passed, End::Passed);
    assert_eq!(case.told(), []);
    let entry = push.entry().clone();
    let file = case.folder.path().join(format!("{}.json", entry.id));
    let said = Entry {
        ended: Some("2026-12-17T23:59:00+00:00".parse().expect("a moment")),
        end: Some(End::Failed(None)),
        tells: Some("**Not pushed.**".to_owned()),
        ..entry
    };
    let own = case.add(ADA);
    fs::write(file, serde_json::to_string(&said).expect("a document")).expect("its file");
    case.runs.leaves(push);
    let to = "local_ada".to_owned();
    assert_eq!(case.told(), [(to, "**Not pushed.**".to_owned())]);
    drop(own);
    let dies = add(sends());
    case.told();
    case.runs.leaves(dies);
    let told = case.told();
    let lost = told
        .iter()
        .any(|(_, text)| text.contains("**Nothing was pushed:** its run 6 died"));
    assert!(lost, "{told:?}");
}

/// Breaks: tell the end of a push that a command waits to print, or that it printed; or keep it once that command is gone
/// without a word.
#[test]
fn a_push_whose_end_was_printed_is_told_by_no_message() {
    let case = Case::new();
    let push = || {
        let target = Target {
            remote: "https://github.com/ada/engine.git".to_owned(),
            refs: ["refs/heads/lights".to_owned()].into(),
        };
        let what = What {
            push: Some(OfPush::Sends(target)),
            ..Case::what(ADA, &["git", "push"])
        };
        case.runs.add(what, now()).expect("a place")
    };
    let [read, cut] = [(); 2].map(|()| push());
    let [reads, is_cut] = [&read, &cut]
        .map(|place| case.runs.reader(place.id()).expect("a command that waits"));
    assert_eq!(case.told(), []);
    let [printed, id] = [read.id(), cut.id()];
    case.end(read, End::Failed(None));
    case.end(cut, End::Failed(None));
    assert_eq!(case.told(), [], "both are to be printed");
    reads.printed().expect("it is printed");
    drop(is_cut);
    let told = case.told();
    assert_eq!(told.len(), 1, "{told:?}");
    let names = |id: u64| told[0].1.contains(&format!("**Run {id} "));
    assert!(names(id) && !names(printed), "{told:?}");
    assert_eq!(case.told(), []);
}

/// Breaks: wake a member at each passed run while it waits for one of another commit or in another clone; or let a failed one, the last one or
/// one beside a hold of the queue ride too, and the member rests with its answer in.
#[test]
fn a_passed_run_wakes_its_owner_once_none_of_its_others_is_open() {
    let case = Case::new();
    let [second, third] = [OLD, HEAD].map(|commit| case.add_of(ADA, commit));
    let elsewhere = What {
        clone: PathBuf::from("/work/pages"),
        ..Case::what(ADA, &["cargo", "test"])
    };
    let first = case.runs.add(elsewhere, now()).expect("a place");
    let other = case.add("dev");
    let wakes = || -> Vec<Wake> { case.sent().iter().map(Sent::wakes).collect() };
    wakes();
    case.end(first, End::Passed);
    assert_eq!(wakes(), [Wake::Ride]);
    case.end(second, End::Failed(Some(101)));
    assert_eq!(wakes(), [Wake::Now]);
    let hold = case.add_command(ADA, &[]);
    case.end(third, End::Passed);
    assert_eq!(wakes(), [Wake::Now]);
    drop((hold, other));
}

/// Break: send each run's end as a message of its own.
#[test]
fn the_runs_of_a_member_that_ended_by_one_pass_are_one_message() {
    let case = Case::new();
    let places = [case.add(ADA), case.add(ADA)];
    assert_eq!(case.told(), []);
    for (place, end) in places
        .into_iter()
        .zip([End::Passed, End::Failed(Some(101))])
    {
        case.end(place, end);
    }
    let [(ada, text)] = case.told().try_into().expect("one message");
    let each = [
        case.notice(1, UNCOUNTED),
        case.notice(2, "failed, exit code 101"),
    ]
    .concat();
    let each: Vec<String> = each.into_iter().map(|(_, text)| text).collect();
    assert_eq!((ada.as_str(), text), ("local_ada", each.join("\n\n")));
}

/// Break, for the mark: leave it where it stands at a pass.
#[test]
fn a_member_hears_once_how_its_run_ended() {
    let case = Case::new();
    let before = case.add(ADA);
    case.end(before, End::Passed);
    // The queue is older than the duty: what was over by the first pass is no news.
    assert_eq!(case.told(), []);
    let waited = case.add(ADA);
    let moves = case.desk.room.moves(Part::Runs);
    assert_eq!(case.told(), []);
    assert!(case.desk.room.moves(Part::Runs) > moves);
    case.end(waited, End::Failed(Some(101)));
    assert_eq!(case.told(), case.notice(2, "failed, exit code 101"));
    assert_eq!(case.told(), []);
    // One that came and went between two passes.
    let quick = case.add(ADA);
    case.end(quick, End::Passed);
    assert_eq!(case.told(), case.notice(3, UNCOUNTED));
}

/// Breaks: leave out a run whose record did not read at one pass, one that was open before or a new one, and the mark goes
/// past it by the run after it.
#[test]
fn a_run_whose_record_did_not_read_once_is_told_by_the_next_pass() {
    let case = Case::new();
    let [open, after] = [(); 2].map(|()| case.add(ADA));
    assert_eq!(case.told(), []);
    case.end(open, End::Failed(Some(101)));
    case.end(after, End::Failed(Some(1)));
    assert_eq!(
        case.told_without("1.json"),
        case.notice(2, "failed, exit code 1")
    );
    assert_eq!(case.told(), case.notice(1, "failed, exit code 101"));
    let [new, after] = [(); 2].map(|()| case.add(ADA));
    case.end(new, End::Failed(Some(101)));
    case.end(after, End::Failed(Some(1)));
    assert_eq!(
        case.told_without("3.json"),
        case.notice(4, "failed, exit code 1")
    );
    assert_eq!(case.told(), case.notice(3, "failed, exit code 101"));
    assert_eq!(case.told(), []);
}

/// Breaks: keep the notice back with the log, or say nothing of a log that did not read.
#[test]
fn a_run_whose_log_does_not_read_is_told_all_the_same() {
    let case = Case::new();
    let [uncounted, counted] = [OLD, HEAD].map(|commit| case.add_of(ADA, commit));
    assert_eq!(case.told(), []);
    case.end(uncounted, End::Failed(Some(101)));
    let state = "failed, exit code 101, its output does not read";
    assert_eq!(case.told_without("1.log"), case.notice(1, state));
    case.end_as(counted, End::Passed, Some(Tested::Ran(3)));
    assert_eq!(
        case.told_without("2.log"),
        case.notice(2, "passed, 3 tests ran")
    );
}

/// Breaks: end the pass at a push of which nothing tells who reads its end, and no other run is told either; or drop it.
#[test]
fn a_push_whose_reader_is_not_known_is_told_by_the_next_pass() {
    let case = Case::new();
    let target = Target {
        remote: "https://github.com/ada/engine.git".to_owned(),
        refs: ["refs/heads/lights".to_owned()].into(),
    };
    let what = What {
        push: Some(OfPush::Sends(target)),
        ..Case::what(ADA, &["cargo", "test"])
    };
    let push = case.runs.add(what, now()).expect("a place");
    let own = case.add(ADA);
    drop(case.runs.reader(push.id()).expect("a command that is gone"));
    assert_eq!(case.told(), []);
    case.end(push, End::Failed(Some(1)));
    case.end(own, End::Failed(Some(101)));
    // A link to itself is no file that opens.
    let reads = case.folder.path().join("1.reads");
    fs::remove_file(&reads).expect("the command's file goes");
    symlink("1.reads", &reads).expect("a link");
    assert_eq!(case.told(), case.notice(2, "failed, exit code 101"));
    fs::remove_file(&reads).expect("the link goes");
    assert_eq!(case.told(), case.notice(1, "failed, exit code 1"));
}

#[test]
fn a_member_hears_that_its_run_died() {
    let case = Case::new();
    let place = case.add(ADA);
    assert_eq!(case.told(), []);
    case.runs.leaves(place);
    assert_eq!(case.told(), case.notice(1, "died"));
}

#[test]
fn a_run_taken_out_is_told_unless_its_owner_did_it() {
    let case = Case::new();
    let places = [case.add(ADA), case.add(ADA)];
    assert_eq!(case.told(), []);
    for (place, by) in places.into_iter().zip([ADA, "dry-manager"]) {
        let out = Out {
            by: by.to_owned(),
            why: "answered".to_owned(),
            at: now(),
        };
        case.runs
            .take_out(place.id(), &out, GRACE)
            .expect("it is out");
        case.runs.leaves(place);
    }
    assert_eq!(
        case.told(),
        case.notice(2, "taken out by dry-manager: answered")
    );
}

/// Breaks: tell it at each pass, or again after one at which its record did not read; or tell it before the hold's turn
/// came.
#[test]
fn a_member_hears_once_that_its_hold_began() {
    let case = Case::new();
    let hold = case.add_command(ADA, &[]);
    assert_eq!(case.told(), [], "it waits");
    let mut entry: Entry = hold.entry().clone();
    entry.started = Some(now());
    entry.what.part = Some(SignedDuration::from_mins(20));
    let file = case.folder.path().join("1.json");
    fs::write(file, serde_json::to_string(&entry).expect("a document"))
        .expect("its file");
    let end = At::from(Timestamp::from(now()) + SignedDuration::from_mins(20));
    let text = format!(
        "**Your hold 1 of the queue has begun:** nothing starts here until {end}."
    );
    assert_eq!(case.told(), [("local_ada".to_owned(), text)]);
    assert_eq!(case.told_without("1.json"), []);
    assert_eq!(case.told(), []);
}

/// Break: write the command and the log for each run, and a hold's owner reads two empty marks and an empty log's path.
/// Breaks: tell of it at each pass, before it is long, or of a run in the main lane; or give a quiet run no more time.
#[test]
fn a_member_hears_once_that_its_run_keeps_the_short_lane() {
    for (lane, quiet, minutes, told) in [
        (Lane::Short, false, 4, false),
        (Lane::Short, false, 5, true),
        (Lane::Short, true, 19, false),
        (Lane::Short, true, 20, true),
        (Lane::Main, false, 60, false),
    ] {
        let case = Case::new();
        let of = |owner| What {
            lane,
            ..Case::what(owner, &["cargo", "test"])
        };
        let [run, _behind] =
            [ADA, "dev"].map(|owner| case.runs.add(of(owner), now()).expect("a place"));
        let mut entry: Entry = run.entry().clone();
        entry.quiet = quiet;
        entry.started =
            Some((Timestamp::from(now()) - SignedDuration::from_mins(minutes)).into());
        let file = case.folder.path().join(format!("{}.json", entry.id));
        fs::write(file, serde_json::to_string(&entry).expect("a document"))
            .expect("its file");
        let text = format!(
            "**Run 1 may hang:** it has had the short lane for {minutes} minutes, and 1 run waits behind it. Look at its \
             output, {}, and end it if it hangs: `co run out 1 --because …`.",
            case.runs.log(1).display()
        );
        let expected = if told {
            vec![("local_ada".to_owned(), text)]
        } else {
            Vec::new()
        };
        assert_eq!(
            case.told(),
            expected,
            "{lane}, quiet {quiet}, {minutes} minutes"
        );
        assert_eq!(case.told(), []);
    }
}

/// Breaks: tell a run under ten minutes; take the time of another command, or of other tests, for its own; count a quiet run; look back at every
/// run that is kept; or tell it at each pass.
#[test]
fn a_member_hears_once_that_its_run_takes_far_longer_than_usual() {
    for (before, usual, quiet, minutes, since, told) in [
        (5, 4, false, 12, 0, true),
        (5, 4, false, 11, 0, false),
        (5, 1, false, 9, 0, false),
        (5, 4, true, 60, 0, false),
        (4, 4, false, 60, 0, false),
        (5, 4, false, 60, USUAL_BACK, false),
    ] {
        let case = Case::new();
        let went = |place: &Place, minutes: i64| {
            let mut entry: Entry = place.entry().clone();
            entry.started = Some(
                (Timestamp::from(now()) - SignedDuration::from_mins(minutes)).into(),
            );
            entry.quiet = quiet;
            entry
        };
        let write = |entry: &Entry| {
            let file = case.folder.path().join(format!("{}.json", entry.id));
            fs::write(file, serde_json::to_string(entry).expect("a document"))
                .expect("its file");
        };
        let picks = |name: &str| PickedTests::of([name.to_owned()].into(), 2);
        for (command, picked, minutes) in [
            ("test", picks("one"), usual),
            ("bench", picks("one"), 60),
            ("test", picks("other"), 60),
            ("test", None, 60),
        ]
        .into_iter()
        .flat_map(|one| vec![one; before])
        {
            let place = case.add_command(ADA, &["cargo", command]);
            let mut entry = went(&place, minutes);
            entry.what.picked = picked;
            write(&Entry {
                ended: Some(now()),
                end: Some(End::Passed),
                ..entry
            });
            case.runs.leaves(place);
        }
        if since > 0 {
            // The queue gives the number after the one in this file.
            fs::write(case.folder.path().join("order"), since.to_string())
                .expect("the last number");
        }
        let run = case.add(ADA);
        let mut entry = went(&run, minutes);
        entry.what.picked = picks("one");
        write(&entry);
        let texts: Vec<String> = case.told().into_iter().map(|(_, text)| text).collect();
        let slow = format!(
            "**Run {} is slow:** it has gone for {minutes} minutes, and the same command usually takes {usual} minutes here.",
            run.id()
        );
        let of = format!(
            "{before} of {usual} minutes {since} runs before, quiet {quiet}, {minutes} minutes: {texts:?}"
        );
        assert_eq!(
            texts.iter().any(|text| text.starts_with(&slow)),
            told,
            "{of}"
        );
        assert_eq!(texts.len(), usize::from(told), "{of}");
        assert_eq!(case.told(), [], "{of}");
    }
}

/// Breaks: tell of the same server at each run; or of a second one never.
#[test]
fn a_lead_hears_once_of_each_cache_on_the_slow_cores() {
    let case = Case::new();
    case.desk.hire("local_lead", "dry-lead", "team-lead");
    let passes_by = |pid| {
        let run = case.add(ADA);
        let mut entry: Entry = run.entry().clone();
        entry.slow_server = Some(SlowServer {
            port: 4228,
            pid,
            since: Some(now()),
            taken: 4229,
        });
        let file = case.folder.path().join(format!("{}.json", entry.id));
        fs::write(file, serde_json::to_string(&entry).expect("a document"))
            .expect("its file");
        let told = case.told();
        (run, told)
    };
    let (_first, told) = passes_by(71);
    let text = format!(
        "**The compiler's cache on port 4228 is in the background class,** so all it compiles goes on the slow cores: \
         process 71, started at {}. Run 1 took port 4229 in its place, as each run does while it stands. Whoever started it \
         ends it.",
        now()
    );
    let [(_, said)] = &told[..] else {
        panic!("{told:?}")
    };
    assert_eq!(*said, text);
    let (_second, told) = passes_by(71);
    assert_eq!(told, []);
    let (_third, told) = passes_by(72);
    assert_eq!(told.len(), 1, "{told:?}");
}

#[test]
fn a_hold_somebody_else_ended_is_told_without_a_command() {
    let case = Case::new();
    let hold = case.add_command(ADA, &[]);
    assert_eq!(case.told(), []);
    let out = Out {
        by: "dry-manager".to_owned(),
        why: "enough".to_owned(),
        at: now(),
    };
    case.runs
        .take_out(hold.id(), &out, GRACE)
        .expect("it is out");
    case.runs.leaves(hold);
    let text =
        "**Run 1 taken out by dry-manager: enough.** It was your hold of the queue.";
    assert_eq!(case.told(), [("local_ada".to_owned(), text.to_owned())]);
}

/// Break: write the whole command, and a script fills the message.
#[test]
fn a_script_is_told_by_its_first_line() {
    let case = Case::new();
    let run = case.add_command(ADA, &["sh", "-c", "cd engine\ncargo test"]);
    assert_eq!(case.told(), []);
    case.end(run, End::Passed);
    let [(_, text)] = case.told().try_into().expect("one notice");
    assert!(
        text.starts_with("**Run 1 passed:** `sh -c cd engine …`; its output: "),
        "{text}"
    );
}

#[test]
fn a_run_of_nobody_on_the_staff_is_told_to_nobody() {
    let case = Case::new();
    let place = case.add("local_stranger");
    assert_eq!(case.told(), []);
    case.end(place, End::Passed);
    assert_eq!(case.told(), []);
}

/// Break: tell the staff alone, and a session that a task names and nobody hired, as the first one of a new company,
/// never hears how its runs ended.
#[test]
fn a_run_of_a_task_s_member_whom_nobody_hired_is_told_to_its_session() {
    let case = Case::new();
    for owner in ["dry-security-auditor", "local_security-auditor"] {
        let place = case.add(owner);
        case.told();
        case.end(place, End::Passed);
        let told = case.told();
        assert_eq!(told.len(), 1, "{owner}: {told:?}");
        assert_eq!(told[0].0, "local_security-auditor", "{owner}");
    }
}

/// Breaks: leave a failed test out, or how many ran; or name a page's test by its file alone.
#[test]
fn a_failed_run_names_its_tests() {
    let case = Case::new();
    let failed: String = (1..=6)
        .map(|n| format!("test turns::t{n} ... FAILED\n"))
        .collect();
    let cargo = format!(
        "test turns::stops ... ok\n{failed}\ntest result: FAILED. 1 passed; 6 failed; 0 ignored; 0 measured\n"
    );
    let command = Case::what(ADA, &["cargo", "test"]);
    assert_eq!(
        case.told_of(command, &cargo, End::Failed(Some(101))),
        format!(
            "**Run 1 failed, exit code 101, 7 tests ran:** `cargo test`; its output: {}\n  - turns::t1\n  - turns::t2\n  \
             - turns::t3\n  - turns::t4\n  - turns::t5\n  - turns::t6",
            case.runs.log(1).display()
        )
    );
    let pages = "\n  1) [laptop] › tests/map.spec.ts:26:1 › tell @everyone \n\n    Error: no\n\n  1 failed\n    \
                 [laptop] › tests/map.spec.ts:26:1 › tell @everyone \n  2 passed (5.2s)\n";
    let command = Case::what(ADA, &["npx", "playwright", "test"]);
    assert_eq!(
        case.told_of(command, pages, End::Failed(Some(1))),
        format!(
            "**Run 2 failed, exit code 1, 3 tests ran:** `npx playwright test`; its output: {}\n  - \
             tests/map.spec.ts:26 in laptop",
            case.runs.log(2).display()
        )
    );
}

/// Breaks: leave the last line out, and its owner looks for where it hung; or quote one whose output may be private.
#[test]
fn a_run_that_fell_silent_is_told_with_its_last_line() {
    let case = Case::new();
    let output = "running 1 test\n\u{1b}[1mtest turns::waits\u{1b}[0m has been running for over 60 seconds\n\n";
    let silent = || End::Silent(SignedDuration::from_mins(10));
    let command = Case::what(ADA, &["cargo", "test"]);
    assert_eq!(
        case.told_of(command, output, silent()),
        format!(
            "**Run 1 ended: it said nothing for 10m:** `cargo test`; its last line: test turns::waits has been running for \
             over 60 seconds; its output: {}",
            case.runs.log(1).display()
        )
    );
    let private = What {
        front: Some("logs".to_owned()),
        ..Case::what(ADA, &["cargo", "test"])
    };
    assert!(
        !case
            .told_of(private, output, silent())
            .contains("turns::waits")
    );
}

/// Breaks: leave out a count of nothing, and a name that no test has reads as a pass.
#[test]
fn a_passed_run_says_how_many_tests_ran() {
    let case = Case::new();
    let result = |passed: u8| {
        format!(
            "test result: ok. {passed} passed; 0 failed; 0 ignored; 0 measured; 9 filtered out\n"
        )
    };
    for (output, ran) in [
        (result(0) + &result(0), ", no test ran"),
        (result(1) + &result(0), ", 1 test ran"),
        (result(1) + &result(3), ", 4 tests ran"),
        (
            "     Summary [   0.018s] 5 tests run: 5 passed, 0 skipped\n".to_owned(),
            ", 5 tests ran",
        ),
        (
            "     Summary [   0.018s] 2/9 tests run: 1 passed, 1 failed, 0 skipped\n    \
             test result: FAILED. 0 passed; 1 failed; 0 ignored\n"
                .to_owned(),
            ", 2 tests ran",
        ),
        (
            "  1 flaky\n  49 passed (52.9s)\n".to_owned(),
            ", 50 tests ran",
        ),
        (
            "    Finished `dev` profile\n".to_owned(),
            ", its output does not tell how many tests ran",
        ),
    ] {
        let text =
            case.told_of(Case::what(ADA, &["cargo", "test"]), &output, End::Passed);
        let (_, end) = text.split_once(" passed").expect("it passed");
        assert!(
            end.starts_with(&format!("{ran}:** `cargo test`; its output: ")),
            "{text}"
        );
    }
}

/// Breaks: count again from the output what the other machine told, where a test may have printed a runner's words; take a
/// number that is not known for none; or ask for one where no test program started.
#[test]
fn a_run_says_the_number_of_tests_that_the_other_machine_told() {
    let case = Case::new();
    let output = "test result: ok. 25 passed; 0 failed\n";
    let failed = || End::Failed(Some(1));
    for (tested, end, ran) in [
        (Tested::Ran(1), End::Passed, "passed, 1 test ran:**"),
        (
            Tested::Ran(1),
            failed(),
            "failed, exit code 1, 1 test ran:**",
        ),
        (
            Tested::Unknown,
            End::Passed,
            "passed, how many tests ran is not known:**",
        ),
        (Tested::Unknown, failed(), "failed, exit code 1:**"),
        (Tested::Nothing, End::Passed, "passed:**"),
    ] {
        let place = case.add(ADA);
        case.told();
        fs::write(case.runs.log(place.id()), output).expect("its output");
        case.end_as(place, end, Some(tested));
        let [(_, text)] = case.told().try_into().expect("one notice");
        assert!(text.contains(ran), "{tested:?}: {text}");
    }
}

/// The logs are what each program printed over a few small tests, or over none. Breaks: count a skipped test or a test's own
/// parts; read a run of none as one that tells nothing; count cargo's tests alone where another runner
/// ran beside it; or let a run pass without a word that its tests are not counted.
#[test]
fn the_settings_tell_how_other_runners_count() {
    let case = Case::new();
    let untold = ", its output does not tell how many tests ran";
    for (command, output, ran) in [
        ("pytest", include_str!("logs/pytest.log"), ", 2 tests ran"),
        (
            "pytest -q",
            include_str!("logs/pytest-q.log"),
            ", 2 tests ran",
        ),
        (
            "pytest -k nothing",
            include_str!("logs/pytest-none.log"),
            ", no test ran",
        ),
        (
            "pytest",
            include_str!("logs/pytest-empty.log"),
            ", no test ran",
        ),
        (
            "python3 -m unittest",
            include_str!("logs/unittest.log"),
            ", 2 tests ran",
        ),
        (
            "python3 -m unittest",
            include_str!("logs/unittest-none.log"),
            ", no test ran",
        ),
        ("npm test", include_str!("logs/jest.log"), ", 2 tests ran"),
        (
            "npx jest nothing",
            include_str!("logs/jest-none.log"),
            ", no test ran",
        ),
        (
            "go test -v ./...",
            include_str!("logs/go.log"),
            ", 2 tests ran",
        ),
        (
            "pnpm test",
            include_str!("logs/vitest.log"),
            ", 2 tests ran",
        ),
        (
            "vitest run lid --passWithNoTests",
            include_str!("logs/vitest-none.log"),
            ", no test ran",
        ),
        (
            "pnpm -r test",
            "packages/door test:       Tests  26 passed (26)\n\
             packages/oven test:       Tests  1 failed | 15 passed | 6 skipped (22)\n",
            ", 42 tests ran",
        ),
        (
            "npm test",
            "door:       Tests  no tests\noven:       Tests  2 passed (2)\n",
            ", 2 tests ran",
        ),
        (
            "forge test",
            "No tests found in project! Forge looks for functions\n",
            ", no test ran",
        ),
        (
            "forge test",
            include_str!("logs/forge.log"),
            ", 3 tests ran",
        ),
        (
            "forge test --match-contract Lid",
            include_str!("logs/forge-none.log"),
            ", no test ran",
        ),
        (
            "make test",
            "test result: ok. 3 passed; 0 failed; 0 ignored\n\
             packages/door test:       Tests  26 passed (26)\n\
             packages/oven test:       Tests  1 failed | 15 passed (16)\n",
            ", 45 tests ran",
        ),
        ("go test ./...", "ok  \texample.com/oven\t0.671s\n", untold),
        ("node_modules/.bin/jest", "", untold),
        ("cargo test --no-run", "", ""),
        ("cargo check", "", ""),
    ] {
        let words: Vec<&str> = command.split(' ').collect();
        let text = case.told_of(Case::what(ADA, &words), output, End::Passed);
        let (_, end) = text.split_once(" passed").expect("it passed");
        assert!(
            end.starts_with(&format!("{ran}:** `{command}`; ")),
            "{text}"
        );
    }
    let failed = End::Failed(Some(1));
    let text = case.told_of(Case::what(ADA, &["go", "test"]), "", failed);
    assert!(text.contains("failed, exit code 1:**"), "{text}");
}

/// Break: take a row that says both ways or neither, a `number` that holds none, or a `report` without a place for its file.
#[test]
fn a_runner_says_one_way_in_which_it_counts() {
    let folder = tempfile::tempdir().expect("a folder");
    let build = Build::at(folder.path());
    assert!(Runners::of(&build).is_ok(), "no file");
    for (row, why) in [
        ("", "needs either"),
        ("summary = 'a'", "needs either"),
        ("summary = 'a'\nnumber = '(b)'\neach = 'c'", "needs either"),
        ("summary = 'a'\nnumber = 'b'", "has no group"),
        ("each = '('", "regex parse error"),
        (
            "report = { form = 'junit', words = ['{report}'] }",
            "needs either",
        ),
        (
            "each = 'c'\nreport = { form = 'junit', words = ['--xml'] }",
            "holds `{report}`",
        ),
    ] {
        let text = format!("[[runner]]\nname = \"oven\"\n{row}\n");
        fs::write(folder.path().join("tests.toml"), text).expect("the settings");
        let error = Runners::of(&build).expect_err(row).to_string();
        assert!(error.contains(why), "{row}: {error}");
    }
}

/// Breaks: leave the program out; name one of a build that did not pass.
#[test]
fn a_build_s_owner_hears_where_its_program_is() {
    let case = Case::new();
    let run = case.add_command(ADA, &["cargo", "build"]);
    case.told();
    let folder = case.folder.path().join("1.programs");
    fs::create_dir(&folder).expect("a folder");
    fs::write(folder.join("engine"), "").expect("a program");
    case.end(run, End::Passed);
    let [(_, text)] = case.told().try_into().expect("one notice");
    let built = format!(
        "**Run 1 passed:** `cargo build`; it built `{}`; its output: ",
        folder.join("engine").display()
    );
    assert!(text.starts_with(&built), "{text}");

    let cut = case.add_command(ADA, &["cargo", "build"]);
    case.told();
    fs::rename(&folder, case.folder.path().join("2.programs")).expect("its programs");
    case.end(cut, End::Failed(Some(101)));
    let [(_, text)] = case.told().try_into().expect("one notice");
    assert!(!text.contains("it built"), "{text}");
}

/// Breaks: say nothing of what the run found, or name a guard that a test noticed; name one as untested though a test that
/// told nothing may hold it; or send the author back for an answer that nobody waits for, or not where somebody does.
#[test]
fn a_run_that_switched_guards_off_names_those_that_no_test_missed() {
    let mut case = Case::new();
    let what = What {
        in_turn: Some(hint()),
        ..Case::what(ADA, &["forge", "test"])
    };
    let own = "Ran 9 tests for test/A.t.sol:ATest\n[PASS] test_a()\n\
               Ran 1 test for test/Block.t.sol:BlockTest\n[SKIP] test_b()\n";
    let turn = "in turn: 4\nran test/A.t.sol\n1 noticed\n2 missed\n3 unsure\n";
    let text = case.told_of(what.clone(), &format!("{own}{turn}"), End::Passed);
    let says = "with this guard off, every test still passes:** `A.sol:2 b`.";
    assert!(text.contains(says), "{text}");
    assert!(text.contains("1 of the 3 guards were not tried"), "{text}");
    assert!(!text.contains("co pr link"), "{text}");
    let ran = turn.replace("A.t.sol", "Block.t.sol");
    let text = case.told_of(what.clone(), &format!("{own}{ran}"), End::Passed);
    let says = "no test misses 1 of the 3 guards that it switched off, but test/Block.t.sol set the block";
    assert!(text.contains(says), "{text}");
    assert!(!text.contains("every test still passes"), "{text}");
    let log = "9 tests passed, 0 failed\nin turn: 4\n1 noticed\n2 noticed\n3 noticed\n";
    let text = case.told_of(what.clone(), log, End::Passed);
    assert!(
        text.contains("a test misses each of the 3 guards"),
        "{text}"
    );
    let build = tempfile::tempdir().expect("a folder");
    let settings = "[lint.untested-guard]\nmode = \"ask\"\n";
    fs::write(build.path().join("lints.toml"), settings).expect("the settings");
    case.build = Build::at(build.path());
    let text = case.told_of(what, log, End::Passed);
    assert!(text.contains("run `co pr link` again"), "{text}");
}

/// Break: let the end of a member's run ride along until a run is over that the member does not wait for.
#[test]
fn a_run_that_nobody_waits_for_keeps_no_end_of_its_owner_back() {
    let case = Case::new();
    let what = What {
        in_turn: Some(hint()),
        clone: PathBuf::from("/state/copies/engine.git"),
        lane: Lane::Away,
        ..Case::what(ADA, &["forge", "test"])
    };
    let guards = case.runs.add(what, now()).expect("a place");
    let own = case.add(ADA);
    case.sent();
    case.end(own, End::Passed);
    let wakes: Vec<Wake> = case.sent().iter().map(Sent::wakes).collect();
    drop(guards);
    assert_eq!(wakes, [Wake::Now]);
}

/// Breaks: leave out the two sides of a comparison, for which its owner then opens the output; or tell them of each of many
/// places, and the message is as long as the output.
#[test]
fn a_failed_run_tells_what_stands_under_its_first_places() {
    let case = Case::new();
    let panics = (1..=6).map(|nth| {
        format!("thread 't{nth}' panicked at a.rs:{nth}:1:\nunlike\n  left: {nth}\n right: 0\n\n")
    });
    let output = panics.collect::<String>();
    let what = Case::what(ADA, &["cargo", "test"]);
    let text = case.told_of(what, &output, End::Failed(Some(101)));
    let first = "\n  - a.rs:1:1 t1: unlike\n      left: 1\n     right: 0\n  - a.rs:2:1 t2: unlike\n";
    assert!(text.contains(first), "{text}");
    assert!(text.contains("\n      left: 5\n"), "{text}");
    let last = "\n  - a.rs:6:1 t6: unlike\n  - the lines under 1 of them stand in its output alone";
    assert!(text.ends_with(last), "{text}");
}

/// What an output holds is anybody's. Breaks: take the line whole, or with its control characters; tell it of a run
/// over what is private; leave out the `main` that the run was tested as merged with; or name one that it was not.
#[test]
fn a_run_that_does_not_compile_tells_its_errors_unless_it_may_read_what_is_private() {
    let case = Case::new();
    let output = "\u{1b}[1m\u{1b}[91merror[E0063]\u{1b}[0m: missing\u{7} field `lid`\n  --> crates/box/src/lib.rs:64:5\n   |\n\
                  error[E0004]: not covered\nerror: could not compile `box` (lib) due to 2 previous errors\n";
    let told = |what: What, output: &str| {
        let text = case.told_of(what, output, End::Failed(Some(101)));
        let (_, failed) = text.split_once(".log\n  - ").expect("what failed");
        failed.to_owned()
    };
    let what = || Case::what(ADA, &["cargo", "check"]);
    assert_eq!(
        told(what(), output),
        "crates/box/src/lib.rs:64:5 error[E0063]: missing field `lid`"
    );
    let long = format!("error: {}\n", "é".repeat(300));
    assert!(told(what(), &long).len() <= 200);
    let reason = || Some("logs".to_owned());
    for private in [
        What {
            front: reason(),
            ..what()
        },
        What {
            mac: reason(),
            ..what()
        },
    ] {
        assert_eq!(told(private, output), "box does not compile");
    }
}

/// Breaks: join the ends of two pieces into one message, which can lie at one of them alone; or tell a run of a row to its
/// owner, whose chat works on something else.
#[test]
fn the_end_of_a_run_lies_at_the_row_that_it_was_for() {
    let case = Case::new();
    let row = "developer/work/T-0001/Menu";
    case.desk.works(&[(row, "local_ada")], &[]);
    let of_the_row = What {
        task: Some("T-0001".parse().expect("a task")),
        row: Some("Menu".to_owned()),
        ..Case::of_commit(ADA, HEAD)
    };
    let menu = case.runs.add(of_the_row, now()).expect("a place");
    let other = case.add_of(ADA, OLD);
    case.told();
    case.end(menu, End::Failed(Some(101)));
    case.end(other, End::Failed(Some(101)));
    let told = case.told().into_iter();
    let to: Vec<String> = told.map(|(to, _)| to).collect();
    assert_eq!(to, ["local_ada", row]);
}

/// Breaks: forget from which piece a run was started, and the end of a reviewer's run comes to them at other work; or tell the
/// ends of two pieces in one message.
#[test]
fn the_end_of_a_run_lies_at_the_piece_that_it_was_started_from() {
    let case = Case::new();
    let [row, review] = ["developer/work/T-0001/Menu", "developer/review/acme/shop#7"];
    let both = [(row, "local_ada"), (review, "local_ada")];
    case.desk.works(&both, &both);
    let places = [(row, HEAD), (review, OLD)].map(|(action, commit)| {
        let what = What {
            action: Some(action.to_owned()),
            ..Case::of_commit(ADA, commit)
        };
        case.runs.add(what, now()).expect("a place")
    });
    case.told();
    for place in places {
        case.end(place, End::Failed(Some(101)));
    }
    let told = case.told().into_iter();
    let to: Vec<String> = told.map(|(to, _)| to).collect();
    assert_eq!(to, [row, review]);
}
