//! Which round may start, and what may not change after it.

use std::fs;

use co_core::Build;
use co_research::{
    Arm,
    Broken,
    Dollars,
    Drawn,
    Ended,
    NoDollars,
    NoRound,
    Over,
    Part,
    Past,
    Plan,
    Price,
    ResearchError,
    ResearchToml,
    Run,
    Today,
};
use co_staff::agent::Cents;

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

/// Break: leave the bar, the goals, the key, what was accepted or an arm's questions out of the seal; or seal a case that no agent was asked about.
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
    for text in ["goals.md", "key.md", "accepted.md"]
        .map(|text| format!("cases/{}/{text}", SEEN[0]))
    {
        desk.writes(&text, "what the answers say");
        assert_eq!(broken(), Some(Broken::Case(name(SEEN[0]))), "{text}");
        desk.writes(&text, &text);
        assert_eq!(broken(), None);
    }
    let code = format!("cases/{}/code/later.sol", SEEN[0]);
    desk.writes(&code, "what an agent never saw");
    assert_eq!(broken(), Some(Broken::Case(name(SEEN[0]))));
    fs::remove_file(desk.at(&code)).unwrap();
    desk.writes("asks/new-way.md", "another question");
    let arm = broken();
    assert!(matches!(arm, Some(Broken::Arm(_))), "{arm:?}");
    desk.writes("asks/new-way.md", "asks/new-way.md");
    assert_eq!(broken(), None);
    // Nobody was asked about the case that is kept back.
    desk.edits(
        "name = \"kept\"\ngoals = \"cases/better-known/goals.md\"",
        "name = \"kept\"\ngoals = \"cases/right-as-it-is/goals.md\"",
    );
    assert_eq!(broken(), None);
}

/// Break: let a case be kept back, or no more, once its answers are known.
#[test]
fn a_case_that_was_asked_about_stays_kept_back_or_not() {
    let kept = part(&[], &["kept"]);
    for (first, then, part, past) in [
        ("false", "true", Part::default(), Past::default()),
        ("true", "false", kept, past(&FIRST)),
    ] {
        let desk = Desk::ready();
        desk.adds(&MORE.replace("decides = true", &format!("decides = {first}")));
        let plan = desk.plan().unwrap();
        desk.research.begin(&plan, &part, &past).unwrap();

        desk.edits(
            &format!("\ndecides = {first}"),
            &format!("\ndecides = {then}"),
        );

        let broken = desk.plan().unwrap_err();
        assert!(
            matches!(&broken, ResearchError::Broken(Broken::Case(case)) if *case == name("kept")),
            "{broken}"
        );
    }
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
        asked: Arm::hash_of(["a"]),
        run: 1,
        seconds: 90,
        cents,
        ended,
    };
    let first = desk.research.next_round().unwrap();
    let runs = vec![
        run("today", 120, Ended::Answered),
        run("new-way", 80, Ended::Over),
        run("new-way", 100, Ended::Late),
        run("new-way", 100, Ended::Killed),
    ];
    first.tell(&Drawn { runs }).unwrap();
    desk.research.next_round().unwrap();
    let words = ((name("today"), name(SEEN[0])), "a".to_owned());
    let today = Today([words].into());
    let past = Past::of(&desk.research, &plan, &today).unwrap();
    assert_eq!(past.asked, self::past(&[("today", SEEN[0])]).asked);
    assert_eq!((past.steps, past.dollars), ((1, 1.2), 4.0));
}

/// Breaks: let a round cost more than the manager agreed to, or than what is left of the research; or count a yes to less
/// than the round may need.
#[test]
fn a_round_costs_no_more_than_was_agreed_or_than_both_limits_leave() {
    // The sample's limits: 25 dollars a round, 75 a research.
    let settings = ResearchToml::of(&Build::compiled()).unwrap().unwrap();
    let cap = |round, before, agreed: Option<&str>| {
        let agreed = agreed.map(|typed| typed.parse().unwrap());
        Price { round, before }.cap(&settings, agreed)
    };
    assert_eq!(cap(4.0, 0.0, None), Some(25.0));
    assert_eq!(cap(4.0, 65.0, None), Some(10.0));
    assert_eq!(cap(4.0, 70.0, None), None);
    assert_eq!(cap(4.0, 70.0, Some("6")), Some(6.0));
    assert_eq!(cap(40.0, 0.0, Some("60")), Some(60.0));
    assert_eq!(cap(40.0, 0.0, Some("59")), None);
}

/// Break: take what is no sum for a yes.
#[test]
fn a_yes_is_to_a_sum_above_zero_with_an_end() {
    for typed in ["inf", "NaN", "0", "-5", "0.001", "1e12", "much"] {
        assert_eq!(typed.parse::<Dollars>(), Err(NoDollars), "{typed}");
    }
    assert_eq!("30.5".parse(), Ok(Dollars(Cents(3050))));
}

/// Breaks: give a judge as much as an agent; give an agent no more than a mean step; or share out more than the round has.
#[test]
fn an_agent_has_more_than_a_mean_step_and_all_shares_fit_the_round() {
    let desk = Desk::ready();
    let plan = desk.plan().unwrap();
    let round = plan.round(&Part::default(), &Past::default()).unwrap();
    let price = Price {
        round: 12.0,
        before: 0.0,
    };
    let shares = round.shares(price.most(), 0);
    // Twelve answers of one step, a dollar each with its judge.
    assert_eq!(round.asks().count(), 12);
    assert_eq!(shares.step, Cents(120));
    assert_eq!(shares.judge, Cents(30));
    assert!(12 * (shares.step.0 + shares.judge.0) <= 1800);
    // The judges of answers that an earlier round left are paid by it too.
    let shares = round.shares(price.most(), 12);
    assert_eq!((shares.step, shares.judge), (Cents(100), Cents(25)));
}

/// Break: let the judges of earlier answers start above the limit of the research, since no agent starts with them.
#[test]
fn the_judges_of_earlier_answers_count_to_the_limits() {
    let settings = ResearchToml::of(&Build::compiled()).unwrap().unwrap();
    let price = |dollars| {
        let past = Past {
            dollars,
            ..Past::default()
        };
        Price::of_judges(12, &past, &settings)
    };
    assert_eq!(price(0.0).over(&settings), None);
    assert_eq!(price(74.0).over(&settings), Some(Over::Research(75.0)));
    assert_eq!(price(74.0).cap(&settings, None), None);
}
