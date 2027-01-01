//! The names of a run's tests, which lie beside its file.

use std::{
    collections::BTreeSet,
    fs,
};

use co_core::{
    Clock as _,
    SystemClock,
};
use co_run::{
    End,
    PickedTests,
    State,
    What,
};

use super::{
    Machine as Queue,
    away::{
        Bench,
        Outcome,
    },
};

/// Breaks: write the names into the run's own file; write one more than once beside it; or
/// say another number of them.
#[test]
fn the_file_of_a_run_stays_small_however_many_tests_it_keeps_to() -> Outcome {
    let queue = Queue::new();
    let what = queue.suite("Ada", false);
    let named = |number: usize| format!("{:a<54}{number:06}", "crowded::room::");
    let names: BTreeSet<String> = (0..3_000).map(named).collect();
    let what = What {
        picked: PickedTests::of(names, 9_000),
        ..what
    };
    let said = what.said();
    let place = queue.runs.add(what, SystemClock.now().into())?;
    let id = place.id();
    let size = |kind: &str| fs::metadata(queue.path(&format!("runs/{id}.{kind}")));
    let own = size("json")?.len();
    assert!(own < 20_000, "{own}");
    let beside = fs::read_to_string(queue.path(&format!("runs/{id}.tests")))?;
    assert_eq!(beside.matches(&named(7)).count(), 1);
    assert_eq!(queue.runs.one(id)?.entry.what.said(), said);
    queue.leaves(place);
    Ok(())
}

impl Queue {
    /// A run that writes the words it gets into `told`, and keeps to these tests.
    fn tells_its_words(&self, names: &[&str]) -> What {
        let told = self.path("told").display().to_string();
        let script = format!("echo \"$*\" > '{told}'");
        let names = names.iter().map(|name| (*name).to_owned()).collect();
        What {
            picked: PickedTests::of(names, 9),
            ..self.what(&["sh", "-c", &script, "sh"])
        }
    }
}

/// Breaks: start a run without the names that lie beside its file; lose those of a run that an earlier version wrote with
/// the names inside.
#[test]
fn a_run_starts_with_the_names_beside_its_file_or_inside_it() -> Outcome {
    for is_old in [false, true] {
        let queue = Queue::new();
        let what = queue.tells_its_words(&["one", "two"]);
        let place = queue.runs.add(what, SystemClock.now().into())?;
        let beside = queue.path(&format!("runs/{}.tests", place.id()));
        if is_old {
            queue.writes(place.entry());
            fs::remove_file(&beside)?;
        }
        let id = queue.begins(place, &[]);
        queue.ended(id);
        assert_eq!(queue.state(id), State::Ended(End::Passed));
        let told = fs::read_to_string(queue.path("told"))?;
        assert_eq!(told, "-- --exact one two\n", "{is_old}");
        assert!(beside.exists(), "{is_old}");
    }
    Ok(())
}

/// An earlier version wrote more beside the names of a run's tests. Break: refuse a run that ended since then.
#[test]
fn the_tests_of_a_run_of_an_earlier_version_read() -> Outcome {
    let before = include_str!("../stored/co_run.picked.PickedTests.json");
    let picked: PickedTests = serde_json::from_str(before)?;
    let names = ["tests::one", "tests::two"].map(str::to_owned);
    assert_eq!(Some(picked), PickedTests::of(names.into(), 9));
    Ok(())
}

/// Breaks: start a run, which then runs every test, where the file with the names is gone or has others.
#[test]
fn a_run_whose_names_are_gone_or_others_never_starts() -> Outcome {
    let breaks = [
        ("two", "two", true),
        ("two", "six", false),
        ("two", "two", false),
    ];
    for (at, (old, new, is_gone)) in breaks.into_iter().enumerate() {
        let queue = Queue::new();
        let what = queue.tells_its_words(&["one", "two"]);
        let place = queue.runs.add(what, SystemClock.now().into())?;
        let beside = queue.path(&format!("runs/{}.tests", place.id()));
        let text = fs::read_to_string(&beside)?;
        fs::write(&beside, text.replace(old, new))?;
        if is_gone {
            fs::remove_file(&beside)?;
        }
        let id = queue.begins(place, &[]);
        queue.ended(id);
        let is_whole = at == 2;
        assert_eq!(queue.path("told").exists(), is_whole, "{at}");
        let died = State::Died { building: false };
        assert_eq!(queue.state(id) == died, !is_whole, "{at}");
    }
    Ok(())
}

/// Break: send a job that keeps to no test, where the names lie beside the run's file and nobody read them.
#[test]
fn a_job_whose_names_nobody_read_stays() -> Outcome {
    let bench = Bench::open()?;
    let what = What {
        picked: PickedTests::of(["tests::one".to_owned()].into(), 9),
        ..bench.run(&["cargo", "test", "--workspace"])?
    };
    let queue = Queue::new();
    let place = queue.runs.add(what, SystemClock.now().into())?;
    let read = queue.runs.one(place.id())?.entry.what;
    let stays = bench.job(&read).err().ok_or("it goes")?.to_string();
    assert_eq!(
        stays,
        "the names of its tests lie beside the run's file and were not read"
    );
    queue.leaves(place);
    Ok(())
}
