//! A round's table: each arm beside today's, by the plan's bar.

use std::{
    error::Error,
    fs,
    num::NonZeroUsize,
    path::PathBuf,
};

use co_research::{
    AnswerMark,
    Arm,
    ArmLine,
    ArmScore,
    ArmStands,
    Asks,
    Bar,
    Case,
    Design,
    Drawn,
    Ended,
    KeyMark,
    MarkedRun,
    Name,
    Plan,
    Research,
    RoundFolder,
    RoundTable,
    Run,
    Today,
};

type Outcome = Result<(), Box<dyn Error>>;

/// Where the arm `today` asks `words` about each case.
fn today_s(words: &str) -> Today {
    let cases = ["wallet", "guard", "kept"];
    let words = cases.map(|case| ((name("today"), name(case)), words.to_owned()));
    Today(words.into())
}

fn name(text: &str) -> Name {
    text.parse().expect("a name")
}

fn plan(arms: &[&str]) -> Result<Plan, Box<dyn Error>> {
    let arm = |text: &str| Arm {
        name: name(text),
        asks: match text {
            "today" => Asks::Today,
            _ => Asks::Steps(vec!["Is there a simpler design?".to_owned()]),
        },
        role: "reviewer".to_owned(),
        runs: NonZeroUsize::MIN,
    };
    let case = |text: &str, decides| Case {
        name: name(text),
        goals: "Each platform signs for itself.".to_owned(),
        accepted: String::new(),
        design: Design::Better("Hit: policies stored once.".to_owned()),
        code: PathBuf::from("code"),
        decides,
    };
    Ok(Plan {
        question: "Which question finds the simpler design?".to_owned(),
        beside: None,
        bar: Bar {
            hits_percent: 20.try_into()?,
            false_alarms_percent: 10.try_into()?,
        },
        arms: arms.iter().copied().map(arm).collect(),
        cases: vec![
            case("wallet", false),
            case("guard", false),
            case("kept", true),
        ],
    })
}

fn judged(mark: KeyMark, alarms: usize) -> AnswerMark {
    AnswerMark {
        mark,
        false_alarms: vec!["a rebuild, factory.sol:12".to_owned(); alarms],
        quotes: Vec::new(),
    }
}

/// An arm is better where its share of hits is the bar's points above today's and its share of false alarms no more
/// than the bar's above; a half is no hit, and fewer than three runs or one case is no result. The kept case counts
/// apart. Breaks: count a half as a hit; compare counts, not shares; let the kept case into the score; give a result
/// to two runs.
#[test]
fn an_arm_is_better_only_where_it_clears_the_bar() -> Outcome {
    let plan = plan(&["today", "two-steps", "halves", "few"])?;
    let [today, two, halves, few, wallet, guard, kept] = [
        "today",
        "two-steps",
        "halves",
        "few",
        "wallet",
        "guard",
        "kept",
    ]
    .map(name);
    let hit = judged(KeyMark::Hit, 0);
    let half = judged(KeyMark::Half, 0);
    let none = judged(KeyMark::None, 0);
    let alarm = judged(KeyMark::None, 2);
    let hash = Arm::hash_of(["a"]);
    let run = |arm, case, judged: Option<_>| MarkedRun {
        asked: &hash,
        arm,
        case,
        ended: judged.map_or(&Ended::Late, |_| &Ended::Answered),
        judged,
        seconds: 60,
        cents: 10,
    };
    let scored = [
        run(&today, &wallet, Some(&hit)),
        run(&today, &wallet, Some(&alarm)),
        run(&today, &guard, Some(&none)),
        run(&today, &guard, None),
        run(&two, &wallet, Some(&hit)),
        run(&two, &wallet, Some(&hit)),
        run(&two, &guard, Some(&alarm)),
        run(&two, &guard, Some(&none)),
        run(&two, &kept, Some(&hit)),
        run(&halves, &wallet, Some(&hit)),
        run(&halves, &wallet, Some(&half)),
        run(&halves, &guard, Some(&half)),
        run(&halves, &guard, Some(&half)),
        run(&few, &wallet, Some(&hit)),
        run(&few, &guard, Some(&hit)),
    ];

    let table = RoundTable::of(&plan, &today_s("a"), &[], &scored);

    let standings: Vec<ArmStands> =
        table.lines.iter().map(|line| line.standing).collect();
    assert_eq!(
        standings,
        [
            ArmStands::Today,
            ArmStands::Better,
            ArmStands::NotBetter,
            ArmStands::NoResultYet
        ]
    );
    assert_eq!(
        table.lines[1].score,
        ArmScore {
            runs: 4,
            hits: 2,
            halves: 0,
            false_alarms: 1,
            cases: 2,
            unscored: 0,
            seconds: 240,
            cents: 40,
        }
    );
    assert_eq!(table.lines[2].score.halves, 3);
    assert_eq!(table.lines[1].kept.as_ref().map(|kept| kept.hits), Some(1));
    assert_eq!(table.lines[0].kept, None);
    assert_eq!(table.cents, 150);
    let shown = table.to_string();
    for part in [
        "| two-steps | 4 | 2 | 2 | 0 | 1 | 4 | 0.40 | better than today's |",
        "| few | 2 | 2 | 2 | 0 | 0 | 2 | 0.20 | no result yet |",
        "On the cases kept back",
        "The last round cost 1.50 USD.",
        "`two-steps` cleared the bar",
    ] {
        assert!(shown.contains(part), "{part}:\n{shown}");
    }
    Ok(())
}

/// A judge scores each answer of a round once, and the table reads the words kept; a run without an answer has none to
/// score and counts as a run with no hit. Breaks: list a judged answer again; ask a judge about a run that gave none;
/// leave an unanswered run out of the table.
#[test]
fn each_answer_is_judged_once_and_the_table_reads_the_words_kept() -> Outcome {
    let root = tempfile::tempdir()?;
    let research = Research::at(root.path(), &name("guard"));
    research.create()?;
    let round = research.next_round()?;
    let plan = plan(&["today"])?;
    let run = |number, case: &str, ended| Run {
        number,
        arm: name("today"),
        case: name(case),
        asked: Arm::hash_of(["a"]),
        run: number,
        seconds: 90,
        cents: 25,
        ended,
    };
    let drawn = Drawn {
        runs: vec![
            run(7, "wallet", Ended::Answered),
            run(3, "guard", Ended::Answered),
            run(5, "guard", Ended::Late),
        ],
    };
    fs::write(round.answer(7), "Store each policy once.")?;
    fs::write(round.answer(3), "Leave it.")?;

    let unscored = round.unscored(&plan, &drawn)?;
    let numbers: Vec<usize> = unscored.iter().map(|answer| answer.number).collect();
    assert_eq!(numbers, [7, 3]);
    assert!(
        unscored[0]
            .judging()
            .text()
            .contains("Store each policy once.")
    );
    round.keep(7, &judged(KeyMark::Hit, 0))?;
    let numbers: Vec<usize> = round
        .unscored(&plan, &drawn)?
        .iter()
        .map(|answer| answer.number)
        .collect();
    assert_eq!(numbers, [3]);

    round.tell(&drawn)?;
    let table = research.table(&plan, &today_s("a"))?.ok_or("no table")?;

    assert_eq!(
        table.lines[0].score,
        ArmScore {
            runs: 3,
            hits: 1,
            halves: 0,
            false_alarms: 0,
            cases: 2,
            unscored: 1,
            seconds: 270,
            cents: 75,
        }
    );
    assert_eq!(round.judged(7)?, Some(judged(KeyMark::Hit, 0)));
    assert_eq!(round.judged(3)?, None);
    assert!(!table.to_string().contains("cleared the bar"));
    assert!(
        table
            .to_string()
            .contains("Answers that no judge scored yet: 1.")
    );
    Ok(())
}

/// An answered run of `arm` on each of `cases`, numbered from `first`.
fn runs(first: usize, arm: &str, cases: &[&str]) -> Vec<Run> {
    cases
        .iter()
        .enumerate()
        .map(|(n, case)| Run {
            number: first + n,
            arm: name(arm),
            case: name(case),
            asked: Arm::hash_of(["a"]),
            run: n + 1,
            seconds: 60,
            cents: 10,
            ended: Ended::Answered,
        })
        .collect()
}

/// What a test makes of a research.
trait Rounds {
    /// Its next round, whose runs are `drawn`, each answer judged `mark` where there is one.
    fn answered(
        &self,
        drawn: &Drawn,
        mark: Option<KeyMark>,
    ) -> Result<RoundFolder, Box<dyn Error>>;
}

impl Rounds for Research {
    fn answered(
        &self,
        drawn: &Drawn,
        mark: Option<KeyMark>,
    ) -> Result<RoundFolder, Box<dyn Error>> {
        let round = self.next_round()?;
        for run in &drawn.runs {
            fs::write(round.answer(run.number), "Store each policy once.")?;
            if let Some(mark) = mark {
                round.keep(run.number, &judged(mark, 0))?;
            }
        }
        round.tell(drawn)?;
        Ok(round)
    }
}

/// An answer that no judge scored, an arm's or today's, gives no arm a standing, and the table counts those answers.
/// Breaks: stand an arm better while today's answers have no score; count an unscored answer as a run with no hit.
#[test]
fn no_arm_stands_while_an_answer_has_no_score() -> Outcome {
    let root = tempfile::tempdir()?;
    let research = Research::at(root.path(), &name("guard"));
    research.create()?;
    let plan = plan(&["today", "two-steps"])?;
    let cases = ["wallet", "guard", "wallet", "guard"];
    let mut drawn = Drawn {
        runs: runs(1, "two-steps", &cases),
    };
    let round = research.answered(&drawn, Some(KeyMark::Hit))?;
    drawn.runs.extend(runs(11, "today", &cases));
    for run in &drawn.runs[4..] {
        fs::write(round.answer(run.number), "Leave it.")?;
    }
    round.tell(&drawn)?;

    let table = research.table(&plan, &today_s("a"))?.ok_or("no table")?;

    assert_eq!(table.lines[1].standing, ArmStands::NoResultYet);
    assert_eq!(table.lines[0].score.unscored, 4);
    assert_eq!(table.lines[0].score.runs, 4);
    assert!(
        table
            .to_string()
            .contains("Answers that no judge scored yet: 4."),
        "{table}"
    );
    Ok(())
}

/// An arm added in a later round is held against today's runs of the rounds before on the same cases, and the cost
/// told is the last round's. Breaks: read the last round alone; add the earlier rounds' cost to the last one's.
#[test]
fn an_arm_added_later_is_held_against_today_s_earlier_runs() -> Outcome {
    let root = tempfile::tempdir()?;
    let research = Research::at(root.path(), &name("guard"));
    research.create()?;
    let cases = ["wallet", "guard", "wallet", "guard"];
    let first = Drawn {
        runs: runs(1, "today", &cases),
    };
    research.answered(&first, Some(KeyMark::None))?;
    let second = Drawn {
        runs: runs(11, "two-steps", &cases),
    };
    research.answered(&second, Some(KeyMark::Hit))?;

    let table = research
        .table(&plan(&["today", "two-steps"])?, &today_s("a"))?
        .ok_or("no table")?;

    assert_eq!(table.lines[0].score.runs, 4);
    assert_eq!(table.lines[1].standing, ArmStands::Better);
    assert_eq!(table.cents, 40);
    Ok(())
}

/// A run that was killed or that claude failed, and one of a case that the plan has no more, take nothing from an arm: the
/// table is that of the full round after them. Break: count one of them as a run without a hit.
#[test]
fn a_run_that_tells_nothing_of_its_arm_is_in_no_score() -> Outcome {
    let failed = Ended::Failed("signed out".to_owned());
    let cases = ["wallet", "guard", "wallet", "guard"];
    let gone = ["gone"; 4];
    for (ended, of) in [
        (Ended::Killed, &cases),
        (failed, &cases),
        (Ended::Answered, &gone),
    ] {
        let root = tempfile::tempdir()?;
        let research = Research::at(root.path(), &name("guard"));
        research.create()?;
        let both = |first, of: &[&str]| -> Vec<Run> {
            [runs(first, "today", of), runs(first + 4, "two-steps", of)].concat()
        };
        let mut before = Drawn { runs: both(1, of) };
        for run in &mut before.runs {
            run.ended = ended.clone();
        }
        research.next_round()?.tell(&before)?;
        let plan = plan(&["today", "two-steps"])?;
        let table = research.table(&plan, &today_s("a"))?.ok_or("no table")?;
        assert_eq!(table.lines[1].standing, ArmStands::NoResultYet);
        assert_eq!(table.unscored(), 0);

        let after = Drawn {
            runs: both(11, &cases),
        };
        research.answered(&after, Some(KeyMark::Hit))?;

        let table = research.table(&plan, &today_s("a"))?.ok_or("no table")?;
        for ArmLine { arm, score, .. } in &table.lines {
            assert_eq!((score.runs, score.hits), (4, 4), "{ended:?}, {arm}");
        }
    }
    Ok(())
}

/// Break: hold rounded shares against the bar: 3 of 3 beside 2 of 3 is 33.3 points more, and 100 less 66 is 34.
#[test]
fn an_arm_below_the_bar_by_a_part_of_a_point_is_not_better() -> Outcome {
    let root = tempfile::tempdir()?;
    let research = Research::at(root.path(), &name("guard"));
    research.create()?;
    let cases = ["wallet", "guard", "wallet"];
    let drawn = Drawn {
        runs: [runs(1, "today", &cases), runs(4, "two-steps", &cases)].concat(),
    };
    let round = research.answered(&drawn, Some(KeyMark::Hit))?;
    round.keep(3, &judged(KeyMark::None, 0))?;
    let mut plan = plan(&["today", "two-steps"])?;
    for (bar, stands) in [(33, ArmStands::Better), (34, ArmStands::NotBetter)] {
        plan.bar.hits_percent = bar.try_into()?;
        let table = research.table(&plan, &today_s("a"))?.ok_or("no table")?;
        assert_eq!(table.lines[1].standing, stands, "{bar}");
    }
    Ok(())
}

/// Break: call an arm better than a today whose runs claude failed.
#[test]
fn no_arm_is_better_than_a_today_that_never_answered() -> Outcome {
    let root = tempfile::tempdir()?;
    let research = Research::at(root.path(), &name("guard"));
    research.create()?;
    assert!(research.table(&plan(&["today"])?, &today_s("a"))?.is_none());
    let cases = ["wallet", "guard", "wallet", "guard"];
    let mut drawn = Drawn {
        runs: runs(1, "two-steps", &cases),
    };
    let round = research.answered(&drawn, Some(KeyMark::Hit))?;
    drawn.runs.extend(runs(11, "today", &cases));
    for run in &mut drawn.runs[4..] {
        run.ended = Ended::Failed("signed out".to_owned());
    }
    round.tell(&drawn)?;

    let table = research
        .table(&plan(&["today", "two-steps"])?, &today_s("a"))?
        .ok_or("no table")?;

    assert_eq!(table.lines[1].score.hits, 4);
    assert_eq!(table.lines[1].standing, ArmStands::NoResultYet);
    Ok(())
}

/// Once the company asks something else, today's runs under the older words are none of today's, whether it was asked anew
/// or not. Breaks: add both up; or hold an arm against words that nobody is asked any more.
#[test]
fn today_s_runs_under_older_words_are_left_out() -> Outcome {
    let root = tempfile::tempdir()?;
    let research = Research::at(root.path(), &name("guard"));
    research.create()?;
    let cases = ["wallet", "guard", "wallet", "guard"];
    let plan = plan(&["today", "two-steps"])?;
    let older = Drawn {
        runs: [runs(1, "today", &cases), runs(5, "two-steps", &cases)].concat(),
    };
    research.answered(&older, Some(KeyMark::Hit))?;
    let table = research.table(&plan, &today_s("b"))?.ok_or("no table")?;
    assert_eq!(table.lines[0].score.runs, 0);
    assert_eq!(table.lines[1].score.runs, 4);
    assert_eq!(table.lines[1].standing, ArmStands::NoResultYet);

    let mut newer = Drawn {
        runs: runs(11, "today", &cases),
    };
    for run in &mut newer.runs {
        run.asked = Arm::hash_of(["b"]);
    }
    research.answered(&newer, Some(KeyMark::None))?;

    let table = research.table(&plan, &today_s("b"))?.ok_or("no table")?;

    let today = &table.lines[0].score;
    assert_eq!((today.runs, today.hits), (4, 0));
    assert_eq!(table.lines[1].standing, ArmStands::Better);
    Ok(())
}
