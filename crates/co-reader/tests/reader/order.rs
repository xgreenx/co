//! One reading of a row against a `claude` that prints what a test wrote: how it is called, and what comes of its answer.

use std::error::Error;

use co_core::System;
use co_ledger::decisions::Claim;
use co_reader::{
    OrderReader,
    Ordered,
    ReadError,
};
use co_usage::Tokens;

use crate::caught::Caught;

type Outcome = Result<(), Box<dyn Error>>;

/// Holds a row against an order.
trait Holds {
    /// What is found of a row that opens the gate where @ada was to.
    fn hold(&self) -> Result<(Vec<Claim>, Tokens), ReadError>;
}

impl Holds for Caught {
    fn hold(&self) -> Result<(Vec<Claim>, Tokens), ReadError> {
        OrderReader {
            runner: &System::default(),
            program: self.program(),
            model: "claude-opus-5-6",
            dollars: 0.1,
            env: self.env(),
            folder: "/".into(),
        }
        .read(&Ordered {
            words: "Only @ada opens the gate.".into(),
            settles: "The gate opens.".into(),
            what: "opens the gate".into(),
            gives: "an open gate".into(),
            ..Ordered::default()
        })
    }
}

/// Breaks: give the call a tool; pay for a cache that no second call reads; or let an `@` in the owner's words attach a file.
#[test]
fn a_row_is_read_by_one_plain_call_without_a_tool() -> Outcome {
    let caught = Caught::printing(
        r#"{"type":"result","result":"","total_cost_usd":0.02,"structured_output":{"findings":[{"sentence":"Only @ada opens the gate.","otherwise":"anybody opens it"}]}}"#,
    )?;
    let (claims, spent) = caught.hold()?;
    let claim = Claim {
        sentence: "Only @ada opens the gate.".into(),
        otherwise: "anybody opens it".into(),
    };
    assert_eq!((claims, spent.usd), (vec![claim], 0.02));
    caught.escaped("ada opens the gate.")?;
    let env = caught.environment()?;
    assert!(
        env.iter().any(|line| line == "DISABLE_PROMPT_CACHING=1"),
        "{env:?}"
    );
    let argv = caught.argv()?;
    let after = |flag: &str| {
        let at = argv.iter().position(|word| word == flag);
        at.and_then(|at| argv.get(at + 1)).map(String::as_str)
    };
    assert_eq!(after("--tools"), Some(""));
    assert_eq!(after("--max-budget-usd"), Some("0.1"));
    assert!(!argv.iter().any(|word| word.contains("{owner}")));
    Ok(())
}

/// Breaks: take an answer without its findings for one that found nothing.
#[test]
fn an_answer_without_findings_is_an_error() -> Outcome {
    let caught = Caught::printing(
        r#"{"type":"result","result":"","total_cost_usd":0.02,"structured_output":{}}"#,
    )?;
    let read = caught.hold();
    assert!(read.is_err(), "{read:?}");
    Ok(())
}
