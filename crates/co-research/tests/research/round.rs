//! Which round may start, and what may not change after it.

use co_research::{
    Broken,
    Drawn,
    Ended,
    NoRound,
    Part,
    Past,
    Plan,
    Price,
    ResearchError,
    Run,
};

use crate::plan::{
    Desk,
    name,
};

/// A second case with a key that is kept back, and another way.
const MORE: &str = r#"
[[arm]]
name = "third-way"
asks = ["asks/new-way.md"]
role = "architect"
runs = 1

[[case]]
name = "kept"
goals = "cases/better-known/goals.md"
accepted = "cases/better-known/accepted.md"
key = "cases/better-known/key.md"
code = "cases/better-known/code"
decides = true
"#;

/// Rounds that asked each arm about each case of `asked`, both by name.
fn past(asked: &[(&str, &str)]) -> Past {
    Past {
        asked: asked
            .iter()
            .map(|(arm, case)| (name(arm), name(case)))
            .collect(),
        ..Past::default()
    }
}

fn part(arms: &[&str], cases: &[&str]) -> Part {
    let [arms, cases] =
        [arms, cases].map(|names| names.iter().map(|one| name(one)).collect());
    Part { arms, cases }
}

/// What a test reads of a plan.
trait Asked {
    /// The arms and cases that a round of `part` asks.
    fn asked(&self, part: &Part, past: &Past) -> Result<Vec<(String, String)>, NoRound>;
}

impl Asked for Plan {
    fn asked(&self, part: &Part, past: &Past) -> Result<Vec<(String, String)>, NoRound> {
        let round = self.round(part, past)?;
        let pairs = round.pairs().iter();
        Ok(pairs
            .map(|ask| (ask.arm.name.to_string(), ask.case.name.to_string()))
            .collect())
    }
}

fn pairs(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
    let pairs = pairs.iter();
    pairs
        .map(|(arm, case)| ((*arm).to_owned(), (*case).to_owned()))
        .collect()
}

const SEEN: [&str; 2] = ["better-known", "right-as-it-is"];
const FIRST: [(&str, &str); 6] = [
    ("today", SEEN[0]),
    ("new-way", SEEN[0]),
    ("third-way", SEEN[0]),
    ("today", SEEN[1]),
    ("new-way", SEEN[1]),
    ("third-way", SEEN[1]),
];

/// Break: let one ask an arm after the other without a word, and three rounds take the time of one.
#[test]
fn a_part_that_leaves_out_what_nobody_asked_yet_needs_a_reason() {
    let desk = Desk::ready();
    desk.adds(MORE);
    let plan = desk.plan().unwrap();
    let (none, all) = (Past::default(), Part::default());
    assert_eq!(plan.asked(&all, &none), Ok(pairs(&FIRST)));
    let new_way = part(&["new-way"], &[]);
    let left = |names: &[&str]| {
        Err(NoRound::LeftOut(
            names.iter().map(|one| name(one)).collect(),
        ))
    };
    assert_eq!(plan.asked(&new_way, &none), left(&["third-way"]));
    assert_eq!(plan.asked(&part(&[], &[SEEN[0]]), &none), left(&[SEEN[1]]));
    // Once each was asked, a round of the best alone needs none.
    assert_eq!(
        plan.asked(&new_way, &past(&FIRST)),
        Ok(pairs(&[("new-way", SEEN[0]), ("new-way", SEEN[1])]))
    );

    desk.edits(
        "# beside = \"\"",
        "beside = \"it is written from the first answers\"",
    );
    let plan = desk.plan().unwrap();
    let with_today = [FIRST[0], FIRST[1], FIRST[3], FIRST[4]];
    assert_eq!(plan.asked(&new_way, &none), Ok(pairs(&with_today)));
}

#[test]
fn a_round_without_a_part_asks_what_nobody_asked_and_then_wants_a_name() {
    let desk = Desk::ready();
    desk.adds(MORE);
    let plan = desk.plan().unwrap();
    let all = Part::default();
    let some = past(&FIRST[..4]);
    assert_eq!(plan.asked(&all, &some), Ok(pairs(&FIRST[4..])));
    assert_eq!(plan.asked(&all, &past(&FIRST)), Err(NoRound::AllAsked));
    let unknown = part(&["no-way"], &[]);
    let unknown = plan.asked(&unknown, &past(&FIRST));
    assert_eq!(unknown, Err(NoRound::Unknown(name("no-way"))));
}

/// Break: let a case that is kept back be asked about until an arm looks good on it.
#[test]
fn a_case_that_is_kept_back_serves_one_round_with_todays_questions() {
    let desk = Desk::ready();
    desk.adds(MORE);
    let plan = desk.plan().unwrap();
    let decides = part(&["new-way"], &["kept"]);
    let mut before = past(&FIRST);
    assert_eq!(
        plan.asked(&decides, &before),
        Ok(pairs(&[("today", "kept"), ("new-way", "kept")]))
    );
    before.asked.insert((name("new-way"), name("kept")));
    let third = part(&["third-way"], &["kept"]);
    let served = Err(NoRound::Served(name("kept")));
    assert_eq!(plan.asked(&third, &before), served);
}

/// Break: leave the bar, the goals or the key out of the seal; or seal a case that no agent was asked about.
#[test]
fn what_the_answers_are_held_against_stays_as_it_was_at_the_first_round() {
    let desk = Desk::ready();
    desk.adds(MORE);
    desk.edits(
        "key.md\"\ncode = \"cases/better-known/code\"\ndecides",
        "goals.md\"\ncode = \"cases/better-known/code\"\ndecides",
    );
    desk.edits("[bar]\nhits_percent = 50", "[bar]\nhits_percent = 40");
    let plan = desk.plan().unwrap();
    let round = desk
        .research
        .begin(&plan, &Part::default(), &Past::default());
    assert_eq!(round.unwrap().pairs().len(), 6);
    let broken = || match desk.plan() {
        Err(ResearchError::Broken(broken)) => Some(broken),
        Ok(_) => None,
        Err(other) => panic!("{other}"),
    };
    assert_eq!(broken(), None);

    desk.edits("hits_percent = 40", "hits_percent = 30");
    assert_eq!(broken(), Some(Broken::Bar));
    desk.edits("hits_percent = 30", "hits_percent = 40");
    for text in ["goals.md", "key.md"].map(|text| format!("cases/{}/{text}", SEEN[0])) {
        desk.writes(&text, "what the answers say");
        assert_eq!(broken(), Some(Broken::Case(name(SEEN[0]))), "{text}");
        desk.writes(&text, &text);
        assert_eq!(broken(), None);
    }
    // Nobody was asked about the case that is kept back.
    desk.edits(
        "name = \"kept\"\ngoals = \"cases/better-known/goals.md\"",
        "name = \"kept\"\ngoals = \"cases/right-as-it-is/goals.md\"",
    );
    assert_eq!(broken(), None);
}

/// Breaks: count the steps of a run that was broken off; count a run that gave no answer as asked, and nobody asks it again; or let a round that was broken off keep every
/// later one from starting.
#[test]
fn the_rounds_before_tell_what_was_answered_and_what_a_step_cost() {
    let desk = Desk::ready();
    let plan = desk.plan().unwrap();
    let run = |arm: &str, cents, ended| Run {
        number: 1,
        arm: name(arm),
        case: name(SEEN[0]),
        run: 1,
        seconds: 90,
        cents,
        ended,
    };
    let first = desk.research.next_round().unwrap();
    let runs = vec![
        run("today", Some(120), Ended::Answered),
        run("new-way", Some(80), Ended::Over),
        run("new-way", None, Ended::Late),
    ];
    first.tell(&Drawn { runs }).unwrap();
    desk.research.next_round().unwrap();
    let past = Past::of(&desk.research, &plan).unwrap();
    assert_eq!(past.asked, self::past(&[("today", SEEN[0])]).asked);
    assert_eq!((past.steps, past.dollars), ((1, 1.2), 2.0));
}

/// Breaks: let one yes start every later round; or let it start one that costs more.
#[test]
fn a_yes_is_for_one_round_up_to_its_price() {
    let desk = Desk::ready();
    let costs = |round| Price { round, before: 0.0 };
    assert!(
        !desk.research.agreed(&costs(1.0)).unwrap(),
        "nobody said yes"
    );
    let agreed = desk.research.agree(36.0).unwrap();
    assert_eq!((agreed.round, agreed.dollars), (1, 36.0));
    let within = [36.0, 36.5].map(|round| desk.research.agreed(&costs(round)).unwrap());
    assert_eq!(within, [true, false]);
    desk.research.next_round().unwrap();
    assert!(
        !desk.research.agreed(&costs(1.0)).unwrap(),
        "the round after it"
    );
}
