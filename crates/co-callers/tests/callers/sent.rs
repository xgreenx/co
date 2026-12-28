//! A record comes back whole through a run's output, or not at all.

use crate::compiled::Outcome;
use co_callers::{
    RECORD,
    RanFunction,
    Record,
    Sent,
    SentError,
    Test,
};
use std::collections::BTreeSet;

/// A record of `many` functions, each run by a test of its own, and all by one more.
fn record(many: u32) -> Outcome<Record> {
    let test = |name: String| Test {
        program: "kit::kit".to_owned(),
        name,
    };
    let functions = (0..many).map(|number| RanFunction {
        // The last one comes first by its file, so the numbers change on the way.
        file: format!("src/{:x}.rs", (many - number).wrapping_mul(2_654_435_761)),
        first: number,
        last: number + 7,
    });
    let own = (0..many).map(|number| (test(format!("own_{number}")), [number].into()));
    Ok(Record {
        version: RECORD,
        commit: "0123456789abcdef0123456789abcdef01234567".parse()?,
        functions: functions.collect(),
        tests: own
            .chain([(test("all".to_owned()), (0..many).collect())])
            .collect(),
        skipped: [test("none".to_owned())].into(),
    })
}

trait Told {
    /// What each test ran, whatever number a function has.
    fn told(&self) -> Vec<(&Test, BTreeSet<Option<&RanFunction>>)>;
}

impl Told for Record {
    fn told(&self) -> Vec<(&Test, BTreeSet<Option<&RanFunction>>)> {
        let ran = self.tests.iter().map(|(test, ran)| {
            let ran = ran.iter().map(|one| self.functions.get(*one as usize));
            (test, ran.collect())
        });
        ran.collect()
    }
}

/// Breaks: number the functions anew without the tests; take a later record's lines for an earlier one's.
#[test]
fn a_record_comes_back_from_an_output_as_it_was() -> Outcome {
    let (older, sent) = (record(3)?, record(4_000)?);
    let lines = Sent(&sent).to_string();
    assert!(lines.lines().count() > 1);
    assert!(lines.lines().all(|line| line.len() < 20_000));
    let output = format!(
        "test a ... ok\n{}test b ... ok\n{lines}the end\n",
        Sent(&older)
    );
    let came = Record::in_output(&output, &sent.commit)?.ok_or("no record")?;
    assert_eq!(came.told(), sent.told());
    assert_eq!((came.commit, came.skipped), (sent.commit, sent.skipped));
    assert_eq!(Record::in_output("test a ... ok\n", &older.commit)?, None);
    Ok(())
}

/// Breaks: take a record without some of its lines, of another commit, or whose tests ran what it does not hold.
#[test]
fn an_output_without_a_line_of_its_record_gives_none() -> Outcome {
    let sent = record(4_000)?;
    let lines = Sent(&sent).to_string();
    let all = lines.lines().count();
    for lost in 1..all {
        let rest = lines.lines().enumerate().filter(|(at, _)| *at != lost);
        let rest: Vec<&str> = rest.map(|(_, line)| line).collect();
        let refused = Record::in_output(&rest.join("\n"), &sent.commit);
        assert!(matches!(refused, Err(SentError::Cut)), "{lost}");
    }
    let other = "89abcdef0123456789abcdef0123456789abcdef".parse()?;
    let refused = Record::in_output(&lines, &other);
    assert!(matches!(refused, Err(SentError::Other(_))), "{refused:?}");
    let beyond = r#"{"version":1,"commit":"0123456789abcdef0123456789abcdef01234567",
        "functions":{"src/lib.rs":[[1,2]]},"tests":{"kit::kit a":[0,1]},"skipped":[]}"#;
    let refused = Record::read(beyond.as_bytes()).unwrap_err().to_string();
    assert!(refused.contains("beyond the 1 of its record"), "{refused}");
    Ok(())
}
