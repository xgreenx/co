//! The checks that a repository keeps, run by the program itself on a change of the station.

use std::{
    fs,
    sync::{
        Arc,
        Mutex,
    },
    time::Duration,
};

use co_callers::{
    NoIndex,
    Why,
};
use co_core::{
    Done as Ended,
    Repo,
    RunError,
    Sha,
};
use co_fixtures::github::Repo as _;
use co_lints::{
    Answers,
    Gap,
    KeptAnswer,
    KeptCheck,
    KeptSaid,
    KeptStands,
    LintMode,
    RepoChecks,
};
use co_watch::lints::{
    KeptProgram,
    KeptRuns,
};

use super::{
    Facts,
    NO,
    Out,
    Outcome,
    Runs as _,
    STATION,
    World,
    YES,
};

/// The program, with how many lines it answered each time. Where it is cut, only the first line of its answer comes whole.
struct Seen {
    program: KeptProgram,
    is_cut: bool,
    lines: Mutex<Vec<usize>>,
}

impl Answers for Seen {
    fn answer(&self, handed: Vec<u8>) -> Result<Ended, RunError> {
        let mut done = self.program.answer(handed)?;
        let lines = done.stdout.iter().filter(|byte| **byte == b'\n').count();
        self.lines.lock().expect("the counts").push(lines);
        if self.is_cut {
            let first = done.stdout.iter().position(|byte| *byte == b'\n');
            done.stdout.truncate(first.map_or(0, |at| at + 10));
        }
        Ok(done)
    }
}

/// A change of the station, and what runs its checks.
struct Change {
    world: World,
    facts: Facts,
    head: Sha,
    seen: Arc<Seen>,
    runs: KeptRuns,
}

impl Change {
    /// The change to `text`, of whose head there are no facts yet.
    fn to(text: &str, is_cut: bool, time: Duration) -> Outcome<Change> {
        let (world, facts) = World::station()?;
        fs::write(world.clone.join("src/main.rs"), text)?;
        let head = world.clone.commit_all("a change").parse()?;
        let program = [env!("CARGO_BIN_EXE_co"), "kept-checks"].map(str::to_owned);
        let seen = Arc::new(Seen {
            program: KeptProgram(program.into()),
            is_cut,
            lines: Mutex::default(),
        });
        let runs = KeptRuns::by(Arc::clone(&seen) as Arc<dyn Answers>, time);
        Ok(Change {
            world,
            facts,
            head,
            seen,
            runs,
        })
    }

    /// One in which `start` stops twice, with the facts of it.
    fn stops_twice(is_cut: bool, time: Duration) -> Outcome<Change> {
        let text = STATION.replace("    stop();\n", "    stop(); stop();\n");
        let change = Change::to(&text, is_cut, time)?;
        let twice = Out {
            words: &[],
            test: true,
            stops: 2,
            places: 0,
        };
        change
            .facts
            .keep(change.head.as_str(), false, Some(twice))?;
        Ok(change)
    }

    /// What `checks` say of it, or why none looked.
    fn says(
        &self,
        checks: &[(&str, &str)],
    ) -> Outcome<Result<Vec<KeptAnswer>, Option<Gap>>> {
        let mut of = RepoChecks::default();
        for (name, text) in checks {
            of.checks.push(KeptCheck {
                name: name.parse()?,
                because: "a link".to_owned(),
                said_no_at: "a place".to_owned(),
                text: (*text).to_owned(),
                strength: LintMode::Told,
            });
        }
        let repo: Repo = "acme/station".parse()?;
        let base: Sha = self.world.head.parse()?;
        let shelf = self.facts.shelf()?;
        let ends = (&base, &self.head);
        Ok(self
            .runs
            .looks((&repo, &of), (&self.world.clone, &shelf), ends)?)
    }

    /// The same, where each of them was asked.
    fn answers(&self, checks: &[(&str, &str)]) -> Outcome<Vec<KeptAnswer>> {
        let said = self.says(checks)?;
        said.map_err(|gap| format!("none looked: {gap:?}").into())
    }

    fn lines(&self) -> Vec<usize> {
        self.seen.lines.lock().expect("the counts").clone()
    }
}

trait Said {
    /// What the check called `name` says.
    fn said(&self, name: &str) -> &KeptSaid;
}

impl Said for [KeptAnswer] {
    fn said(&self, name: &str) -> &KeptSaid {
        let mut all = self.iter();
        let one = all.find(|one| one.name.as_str() == name);
        &one.unwrap_or_else(|| panic!("no answer of {name}: {self:?}"))
            .said
    }
}

/// Breaks: pass over a no on a line that the change touched; tell of a place that is fine; end all for one check that does not
/// read or that lists; or start the process again for what it answered already.
#[test]
fn a_new_no_is_asked_about_and_one_that_can_t_run_is_told() -> Outcome {
    let change = Change::stops_twice(false, KeptRuns::TIME)?;
    let checks = [
        ("no-words", "must\n"),
        ("only-lists", "check it\nfind  call of stop\n"),
        ("stops-warm", NO),
        ("stops-late", YES),
    ];
    let said = change.answers(&checks)?;
    assert_eq!(said.len(), 4, "{said:?}");
    for name in ["no-words", "only-lists"] {
        let said = said.said(name);
        assert!(
            matches!(said, KeptSaid::Not(Gap::Tool(_))),
            "{name}: {said:?}"
        );
    }
    assert_eq!(said.said("stops-late"), &KeptSaid::Looked(Vec::new()));
    let KeptSaid::Looked(places) = said.said("stops-warm") else {
        return Err(format!("it looked: {said:?}").into());
    };
    let [place] = places.as_slice() else {
        return Err(format!("one line: {places:?}").into());
    };
    assert_eq!(
        (place.at.file.as_str(), place.at.text.as_str(), place.line),
        ("src/main.rs", "stop(); stop();", 4)
    );
    assert_eq!(place.at.function, "station::start");
    assert!(place.stands == KeptStands::No && place.asked, "{place:?}");

    assert_eq!(change.answers(&checks)?, said);
    assert_eq!(change.lines(), [4]);
    Ok(())
}

/// Breaks: take a name that the change brought for no find at all; or blame the tool where the change took the name away.
#[test]
fn a_name_that_one_end_lacks_is_no_answer() -> Outcome {
    let change = Change::to(&STATION.replace("stop", "halt"), false, KeptRuns::TIME)?;
    let mut draft = Out::station();
    draft.runs("warm", 1, &[]);
    draft.runs("halt", 2, &[]);
    draft.runs("start", 3, &[("halt", 4)]);
    draft.runs("main", 6, &[("warm", 7), ("start", 8)]);
    let station = ("station", "", "src/main.rs", draft.written()?);
    change
        .facts
        .keep_crates(change.head.as_str(), false, vec![station])?;
    let halts = NO.replace("stop\n", "halt\n");
    let said = change.answers(&[("halts-warm", &halts), ("stops-warm", NO)])?;
    let brought = said.said("halts-warm");
    assert!(
        matches!(brought, KeptSaid::Not(Gap::Base(_))),
        "{brought:?}"
    );
    let taken = said.said("stops-warm");
    assert!(matches!(taken, KeptSaid::Not(Gap::Author(_))), "{taken:?}");
    Ok(())
}

/// Breaks: lose what a check said before the process ended; take half a line for an answer; keep an answer in which one is
/// missing; or begin with the same check again, so that the last one never runs.
#[test]
fn what_was_said_before_the_end_stands() -> Outcome {
    let change = Change::stops_twice(true, KeptRuns::TIME)?;
    let checks = [("one-stops", NO), ("other-stops", NO)];
    let looked = |said: &[KeptAnswer]| {
        checks.map(|(name, _)| matches!(said.said(name), KeptSaid::Looked(_)))
    };
    assert_eq!(looked(&change.answers(&checks)?), [true, false]);
    assert_eq!(looked(&change.answers(&checks)?), [false, true]);
    assert_eq!(change.lines(), [2, 2]);
    Ok(())
}

/// Breaks: say that a check which had no time found nothing.
#[test]
fn a_check_without_time_did_not_look() -> Outcome {
    let change = Change::stops_twice(false, Duration::ZERO)?;
    let said = change.answers(&[("stops-warm", NO)])?;
    let KeptSaid::Not(Gap::Tool(why)) = said.said("stops-warm") else {
        return Err(format!("it had no time: {said:?}").into());
    };
    assert!(why.contains("have together ended before it did"), "{why}");
    Ok(())
}

/// Breaks: start the process without the facts of both ends; take a commit without facts for one without code; or blame the
/// tool for a head that the change keeps from building.
#[test]
fn no_check_looks_without_the_facts_of_both_ends() -> Outcome {
    let checks = [("stops-warm", NO)];
    let change = Change::to(&format!("{STATION}// More.\n"), false, KeptRuns::TIME)?;
    assert_eq!(change.says(&checks)?, Err(None), "its build is to come");

    let base: Sha = change.world.head.parse()?;
    let why = Why::Hindered("error: no `Rail`".to_owned());
    let shelf = change.facts.shelf()?;
    shelf.keep_none(&change.head, Some(&base), NoIndex::Never(why))?;
    let broken = change.says(&checks)?;
    assert!(matches!(broken, Err(Some(Gap::Author(_)))), "{broken:?}");

    let world = World::with(STATION)?;
    let facts = Facts::of(&world)?;
    let later = Change {
        world,
        facts,
        ..Change::stops_twice(false, KeptRuns::TIME)?
    };
    fs::write(
        later.world.clone.join("src/main.rs"),
        format!("{STATION}// More.\n"),
    )?;
    let head: Sha = later.world.clone.commit_all("more").parse()?;
    later.facts.keep(head.as_str(), false, None)?;
    let later = Change { head, ..later };
    let bare = later.says(&checks)?;
    assert!(matches!(bare, Err(Some(Gap::Base(_)))), "{bare:?}");
    assert!(change.lines().is_empty() && later.lines().is_empty());
    Ok(())
}
