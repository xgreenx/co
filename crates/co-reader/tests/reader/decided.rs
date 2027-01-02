//! One judgement of a decision against a `claude` that prints what a test wrote: how it is called, and which answers count.

use std::error::Error;

use co_core::System;
use co_reader::{
    AskedFeature,
    Decided,
    Draft,
    PlainCall,
    ReadError,
    Reuse,
};
use co_usage::Tokens;

use crate::caught::Caught;

type Outcome = Result<(), Box<dyn Error>>;

/// What the stand-in prints for an answer whose fields behind `why` are `rest`.
fn printed(rest: &str) -> String {
    format!(
        r#"{{"type":"result","result":"","total_cost_usd":0.02,"structured_output":{{"why":"w",{rest}}}}}"#
    )
}

fn decided() -> Decided {
    Decided {
        words: "Ask @ada before a release on Fridays.".into(),
        settles: "No release on Fridays.".into(),
        roles: vec!["developer".into()],
        repositories: vec!["ada/company".into()],
        ..Decided::default()
    }
}

/// Judges a decision.
trait Judges {
    /// Judges [`decided`].
    fn judge(&self) -> Result<(Reuse, Tokens), ReadError> {
        self.judge_one(&decided())
    }

    fn judge_one(&self, decided: &Decided) -> Result<(Reuse, Tokens), ReadError>;
}

impl Judges for Caught {
    fn judge_one(&self, decided: &Decided) -> Result<(Reuse, Tokens), ReadError> {
        PlainCall {
            runner: &System::default(),
            program: self.program(),
            model: "claude-opus-5-6",
            dollars: 0.1,
            env: self.env(),
            folder: "/".into(),
        }
        .judge(decided)
    }
}

/// Breaks: pay for a cache that no second call reads; give the call a tool; or let an `@` in the owner's words attach a file.
#[test]
fn a_decision_is_judged_by_one_plain_call_without_the_cache() -> Outcome {
    let yes = printed(
        r#""reuse":true,"no":"","text":"No release on Fridays.","when":"You plan a release.","roles":["developer"],"repositories":[]"#,
    );
    let caught = Caught::printing(&yes)?;
    let (reuse, spent) = caught.judge()?;
    let note = Draft {
        text: "No release on Fridays.".into(),
        when: "You plan a release.".into(),
        roles: vec!["developer".into()],
        repositories: Vec::new(),
    };
    assert_eq!((reuse, spent.usd), (Reuse::Yes(note), 0.02));
    caught.escaped("ada before a release")?;
    let env = caught.environment()?;
    assert!(
        env.iter().any(|line| line == "DISABLE_PROMPT_CACHING=1"),
        "{env:?}"
    );
    assert!(
        !env.iter().any(|line| line.contains("FORCE_PROMPT_CACHING")),
        "{env:?}"
    );
    let argv = caught.argv()?;
    let after = |flag: &str| {
        let at = argv.iter().position(|word| word == flag);
        at.and_then(|at| argv.get(at + 1)).map(String::as_str)
    };
    assert_eq!(after("--tools"), Some(""));
    assert_eq!(after("--effort"), Some("low"));
    assert_eq!(after("--max-budget-usd"), Some("0.1"));
    assert!(!argv.iter().any(|word| word.contains("{owner}")));
    Ok(())
}

/// Breaks: let the model say that a decision is built where nobody named a feature, or where none of them was built; or keep that
/// answer from one that is.
#[test]
fn only_what_the_record_calls_built_can_be_answered_so() -> Outcome {
    let no = printed(
        r#""reuse":false,"no":"known","text":"","when":"","roles":[],"repositories":[]"#,
    );
    for (built, offered) in [(&[][..], false), (&[false], false), (&[false, true], true)]
    {
        let feature = |built: &bool| AskedFeature {
            says: Some("It bakes.".into()),
            built: *built,
        };
        let decided = Decided {
            features: built.iter().map(feature).collect(),
            ..decided()
        };
        let caught = Caught::printing(&no)?;
        caught.judge_one(&decided)?;
        let argv = caught.argv()?;
        let schema = argv.iter().find(|word| word.starts_with('{'));
        let schema = schema.ok_or("no schema")?;
        assert_eq!(schema.contains(r#""built""#), offered, "{schema}");
        assert!(schema.contains(r#""one task""#), "{schema}");
    }
    Ok(())
}

/// Breaks: make a note of an answer that is a yes and a no at once, or of a role that is not there; or lose its price.
#[test]
fn an_answer_that_does_not_hold_together_is_no_judgement() -> Outcome {
    let no = printed(
        r#""reuse":false,"no":"built","text":"","when":"","roles":[],"repositories":[]"#,
    );
    let (reuse, _) = Caught::printing(&no)?.judge()?;
    assert_eq!(reuse, Reuse::No("built: w".into()));
    for wrong in [
        r#""reuse":true,"no":"built","text":"t","when":"w","roles":[],"repositories":[]"#,
        r#""reuse":true,"no":"","text":"t","when":" ","roles":[],"repositories":[]"#,
        r#""reuse":false,"no":"","text":"","when":"","roles":[],"repositories":[]"#,
        r#""reuse":false,"no":"built","text":"t","when":"","roles":[],"repositories":[]"#,
        r#""reuse":true,"no":"","text":"t","when":"w","roles":["cook"],"repositories":[]"#,
        r#""reuse":true,"no":"","text":"t","when":"w","roles":[],"repositories":["ada/other"]"#,
    ] {
        let judged = Caught::printing(&printed(wrong))?.judge();
        let Err(error @ ReadError::Askew { .. }) = judged else {
            return Err(format!("{wrong}: {judged:?}").into());
        };
        assert_eq!(error.spent().map(|spent| spent.usd), Some(0.02));
        assert!(!error.stops_all());
    }
    Ok(())
}
