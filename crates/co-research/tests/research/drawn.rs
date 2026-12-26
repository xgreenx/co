//! What a round leaves in its folder.

use std::{
    error::Error,
    fs,
};

use co_research::{
    Drawn,
    Ended,
    Research,
    RoundError,
    Run,
};

type Outcome = Result<(), Box<dyn Error>>;

#[test]
fn each_round_has_a_folder_of_its_own() -> Outcome {
    let root = tempfile::tempdir()?;
    let research = Research::at(root.path(), &"guard".parse()?);
    research.create()?;

    let made = [research.next_round()?, research.next_round()?];

    assert_eq!(research.rounds()?, made);
    assert!(made[1].path().ends_with("guard/round-2"));
    Ok(())
}

#[test]
fn whose_each_answer_is_reads_back_as_it_was_told() -> Outcome {
    let root = tempfile::tempdir()?;
    let research = Research::at(root.path(), &"guard".parse()?);
    research.create()?;
    let round = research.next_round()?;
    let run = |number, cents, ended| -> Result<Run, Box<dyn Error>> {
        Ok(Run {
            number,
            arm: "two-steps".parse()?,
            case: "wallet".parse()?,
            asked: "a".to_owned(),
            run: number,
            seconds: 90,
            cents,
            ended,
        })
    };
    let drawn = Drawn {
        runs: vec![
            run(1, 12, Ended::Answered)?,
            run(2, 0, Ended::Late)?,
            run(3, 80, Ended::Over)?,
            run(4, 3, Ended::Failed("signed out".to_owned()))?,
        ],
    };

    assert_eq!(round.drawn()?, None);

    round.tell(&drawn)?;

    assert_eq!(round.drawn()?, Some(drawn));
    fs::write(round.path().join("drawn.json"), "[]")?;
    assert!(matches!(round.drawn(), Err(RoundError::Json { .. })));
    Ok(())
}
