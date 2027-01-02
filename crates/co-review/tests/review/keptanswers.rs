//! What the kept checks of a repository find in a change, as its author and its reviewer meet it, and what came of it.

use co_core::PullRequestRef;
use co_fixtures::tasks::{
    HEAD,
    REPO,
    URL,
    pull,
};
use co_lints::{
    Gap,
    Kept,
    KeptAnswer,
    KeptPlace,
    KeptRules,
    KeptSaid,
    KeptStands,
    Origin,
    PlaceIn,
};
use co_review::{
    answers::LintCount,
    keptanswers::CountsKept as _,
};
use co_store::task::Tasks as _;
use jiff::Timestamp;

use crate::{
    answers::{
        Case,
        Entry,
        Place,
        SILENT,
        places,
    },
    fixture::Outcome,
    merge,
};

const NAME: &str = "stops-once";
const CHECK: &str = "check it stops once\nfind  call of stop\nmust  in main\n";
const LINES: &[&str] = &["fn go() {", "    stop(first);", "    stop(second);", "}"];

/// Why the second place stays as it is.
const WHY_NOT: Entry = Entry {
    set: "kept",
    place: Place::One(2),
    question: NAME,
    cannot: Some("the second one is another engine"),
    ..SILENT
};

/// The place in `go` whose line holds `text`, and how it stands.
fn place(text: &str, line: usize, stands: KeptStands) -> KeptPlace {
    KeptPlace {
        at: PlaceIn {
            file: "src/net.rs".to_owned(),
            function: "go".to_owned(),
            text: text.to_owned(),
            nth: 1,
        },
        line,
        stands,
        asked: stands == KeptStands::No,
        why: "it runs in `go`".to_owned(),
    }
}

/// The two places at which the check says no.
fn both() -> KeptSaid {
    KeptSaid::Looked(vec![
        place("stop(first);", 2, KeptStands::No),
        place("stop(second);", 3, KeptStands::No),
    ])
}

/// A change whose repository keeps one check.
struct Keeps {
    case: Case,
    rules: KeptRules,
}

impl Keeps {
    fn open(strength: &str) -> Outcome<Keeps> {
        let mut case = Case::open("off")?;
        case.push(HEAD, LINES);
        let rules = case.keeps(NAME, CHECK, strength)?;
        let mut keeps = Keeps { case, rules };
        keeps.says(both())?;
        Ok(keeps)
    }

    /// The check says this of the head.
    fn says(&mut self, said: KeptSaid) -> Outcome {
        let of = self.rules.of_repo(&REPO.parse()?).ok_or("its checks")?;
        let check = of.check(NAME).ok_or("the check")?;
        self.case.kept = Some(Kept {
            origin: Origin::Ours,
            checks: vec![KeptAnswer {
                name: check.name.clone(),
                sum: check.sum(),
                said,
            }],
            told: Vec::new(),
        });
        Ok(())
    }

    /// The author pushes another head, of which the check says this, and asks what is open there.
    fn goes_on(&mut self, head: &str, said: KeptSaid) -> Outcome<String> {
        self.case.push(&head.repeat(40), LINES);
        self.says(said)?;
        self.case.link("developer", None)
    }

    fn count(&self) -> Outcome<Option<LintCount>> {
        let counts = self.case.desk.store().reading();
        let counts = counts.kept_counts(Timestamp::now(), &self.rules)?;
        Ok(counts.0.get(&format!("{REPO}/{NAME}")).copied())
    }

    /// The lines about it in the log of the kept checks.
    fn log(&self) -> Outcome<String> {
        let pr: PullRequestRef = pull(URL);
        let path = format!(
            "{}/kept-answers/{}-{}.jsonl",
            self.case.desk.task,
            pr.repo.as_str().replace('/', "-"),
            pr.number
        );
        Ok(self.case.desk.store().text_at(&path)?)
    }
}

/// Breaks: leave out the place, what the check says or the fault that it found; take a line that says where the code does it
/// for a reason; ask again at a later head for what has its reason; or write a word of it into the log that an older version
/// reads.
#[test]
fn one_place_is_mended_and_the_other_is_answered() -> Outcome {
    let mut keeps = Keeps::open("told")?;
    let asked = keeps.case.link("developer", None)?;
    let [first, second] = places(&asked)[..] else {
        return Err(format!("two places: {asked}").into());
    };
    assert!(first.starts_with("1. src/net.rs:2 "), "{first}");
    assert!(second.starts_with("2. src/net.rs:3 "), "{second}");
    assert!(
        first.contains("it says no here: it runs in `go`"),
        "{first}"
    );
    assert!(
        asked.contains("found the fault of https://github.com/o/r/pull/3 once"),
        "{asked}"
    );
    let open = LintCount {
        open: 2,
        ..LintCount::default()
    };
    assert_eq!(keeps.count()?, Some(open));

    let shown = Entry {
        shown: Some("src/net.rs:1"),
        cannot: None,
        ..WHY_NOT
    };
    assert!(keeps.case.link("developer", Some(&[shown])).is_err());
    keeps.case.link("developer", Some(&[WHY_NOT]))?;

    let second = KeptSaid::Looked(vec![place("stop(second);", 7, KeptStands::No)]);
    let later = keeps.goes_on("b", second)?;
    assert_eq!(places(&later), [""; 0], "{later}");
    let came = LintCount {
        mended: 1,
        why_not: 1,
        open: 0,
    };
    assert_eq!(keeps.count()?, Some(came));

    let log = keeps.log()?;
    assert!(log.contains("the second one is another engine"), "{log}");
    let other = keeps.case.record().unwrap_or_default();
    assert!(!other.contains(NAME), "{other}");
    Ok(())
}

/// Breaks: count a line that has other words and is as wrong, a no that the check can't tell of any more, or a head at which it
/// did not look, as a mend; or count no mend where the place is fine, gone, or fine beside another one that came.
#[test]
fn a_mend_is_a_place_that_is_fine_or_gone() -> Outcome {
    let no = |text| place(text, 2, KeptStands::No);
    let open = KeptPlace {
        asked: false,
        ..place("stop(first);", 2, KeptStands::Open)
    };
    let fine = place("stop(first);", 2, KeptStands::Fine);
    for (what, said, mended, open) in [
        ("the same", KeptSaid::Looked(vec![no("stop(first);")]), 0, 1),
        ("reworded", KeptSaid::Looked(vec![no("stop(it);")]), 0, 1),
        ("can't tell", KeptSaid::Looked(vec![open]), 0, 1),
        (
            "not looked",
            KeptSaid::Not(Gap::Tool("the time is over".to_owned())),
            0,
            1,
        ),
        ("gone", KeptSaid::Looked(Vec::new()), 1, 0),
        ("fine", KeptSaid::Looked(vec![fine.clone()]), 1, 0),
        (
            "fine, and a new one",
            KeptSaid::Looked(vec![fine, no("stop(other);")]),
            1,
            1,
        ),
    ] {
        let mut keeps = Keeps::open("told")?;
        keeps.says(KeptSaid::Looked(vec![no("stop(first);")]))?;
        keeps.case.link("developer", None)?;
        keeps.goes_on("b", said)?;
        let came = LintCount {
            mended,
            open,
            why_not: 0,
        };
        assert_eq!(keeps.count()?, Some(came), "{what}");
    }
    Ok(())
}

/// Breaks: ask no more about a no that the check can't tell of at the next head, or about one whose function alone moved.
#[test]
fn a_place_is_asked_about_until_it_is_fine() -> Outcome {
    let mut keeps = Keeps::open("told")?;
    keeps.case.link("developer", None)?;
    for (head, stands, asked) in [
        ("b", KeptStands::Open, 1),
        ("c", KeptStands::No, 1),
        ("d", KeptStands::Fine, 0),
    ] {
        let now = KeptPlace {
            asked: false,
            ..place("stop(first);", 9, stands)
        };
        let told = keeps.goes_on(head, KeptSaid::Looked(vec![now]))?;
        assert_eq!(places(&told).len(), asked, "{stands:?}: {told}");
    }
    Ok(())
}

/// Breaks: hold a draft or an approve by a check that tells; let an approve through before each place has its reason and the
/// reviewer's word on it; or hide the reason from the reviewer.
#[test]
fn an_approve_waits_for_the_answers_of_a_check_that_asks() -> Outcome {
    let told = Keeps::open("told")?;
    assert_eq!(told.case.stays()?, None);
    assert_eq!(told.case.refused(&[])?, "");

    let asks = Keeps::open("ask")?;
    let refused = asks.case.refused(&[])?;
    assert_eq!(places(&refused).len(), 2, "{refused}");
    let first = Entry {
        place: Place::One(1),
        ..WHY_NOT
    };
    asks.case.link("developer", Some(&[first, WHY_NOT]))?;
    let refused = asks.case.refused(&[])?;
    assert!(
        refused.contains("the second one is another engine"),
        "{refused}"
    );
    let held = Entry {
        place: Place::Several(&[1, 2]),
        cannot: None,
        held: Some(true),
        ..WHY_NOT
    };
    assert_eq!(asks.case.refused(&[held])?, "");
    assert_eq!(asks.case.refused(&[])?, "", "the judgement stands");
    Ok(())
}

/// Breaks: let a draft or an approve through for a reason where the check refuses; or hold it once the places are gone.
#[test]
fn a_check_that_refuses_holds_until_its_places_are_gone() -> Outcome {
    let mut keeps = Keeps::open("refuse")?;
    let first = Entry {
        place: Place::One(1),
        ..WHY_NOT
    };
    keeps.case.link("developer", Some(&[first, WHY_NOT])).ok();
    assert!(keeps.case.stays()?.is_some());
    assert_eq!(places(&keeps.case.refused(&[])?).len(), 2);
    keeps.goes_on("b", KeptSaid::Looked(Vec::new()))?;
    assert_eq!(keeps.case.stays()?, None);
    assert_eq!(keeps.case.refused(&[])?, "");
    Ok(())
}

/// Breaks: let an approve through where a check that asks has not looked yet, or where the change keeps one that refuses from
/// running; or hold one for what its author can't mend.
#[test]
fn a_check_that_did_not_look_holds_by_its_strength() -> Outcome {
    let why = || "it did not look".to_owned();
    for (gap, holding) in [
        (Gap::NotYet(why()), &["ask", "refuse"][..]),
        (Gap::Author(why()), &["refuse"]),
        (Gap::Base(why()), &[]),
        (Gap::Tool(why()), &[]),
    ] {
        for strength in ["told", "ask", "refuse"] {
            let mut keeps = Keeps::open(strength)?;
            keeps.says(KeptSaid::Not(gap.clone()))?;
            let refused = keeps.case.refused(&[])?;
            let holds = holding.contains(&strength);
            assert_eq!(!refused.is_empty(), holds, "{strength}, {gap:?}: {refused}");
            assert_eq!(refused.contains(NAME), holds, "{refused}");
        }
    }
    Ok(())
}

/// Breaks: merge a request whose refusing check nobody asked at its newest head.
#[test]
fn a_merge_waits_until_a_check_that_refuses_has_looked() -> Outcome {
    for (strength, waits) in [("told", false), ("refuse", true)] {
        let mut case = Keeps::open(strength)?.case;
        case.kept = None;
        case.github = merge::github();
        case.push(HEAD, LINES);
        case.desk = case.desk.approved(URL)?.later();
        let stops = case.stops()?;
        let named = stops.iter().any(|stop| stop.why.contains(NAME));
        assert_eq!(named, waits, "{strength}: {stops:?}");
    }
    Ok(())
}

/// Breaks: take a reason that was given to another text of the check for one to this text; or count what that text asked for the
/// one that stands.
#[test]
fn another_text_of_a_check_asks_anew() -> Outcome {
    let mut keeps = Keeps::open("told")?;
    keeps.case.link("developer", Some(&[WHY_NOT]))?;
    let sharper = CHECK.replace("must  in main", "must  in start");
    keeps.rules = keeps.case.keeps(NAME, &sharper, "told")?;
    assert_eq!(keeps.count()?, None);
    keeps.says(both())?;
    let asked = keeps.case.link("developer", None)?;
    assert_eq!(places(&asked).len(), 2, "{asked}");
    let open = LintCount {
        open: 2,
        ..LintCount::default()
    };
    assert_eq!(keeps.count()?, Some(open));
    Ok(())
}

/// Breaks: forget what a check said of a head once its time runs out there at a later ask.
#[test]
fn a_check_that_looked_at_a_head_has_looked() -> Outcome {
    let mut keeps = Keeps::open("ask")?;
    keeps.case.link("developer", None)?;
    keeps.says(KeptSaid::Not(Gap::Tool("the time is over".to_owned())))?;
    let asked = keeps.case.link("developer", None)?;
    assert_eq!(places(&asked).len(), 2, "{asked}");
    assert_eq!(places(&keeps.case.refused(&[])?).len(), 2);
    Ok(())
}
