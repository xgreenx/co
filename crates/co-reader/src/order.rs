//! Where a row of a plan would come out otherwise than the owner's words say: one plain call to a model, without a tool and
//! without the prompt cache, which no second call would read.

use co_ledger::decisions::Claim;
use co_usage::Tokens;
use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    plain::{
        Asks,
        PlainCall,
    },
    session::ReadError,
};

/// The call's whole system prompt, the owner's name written `{owner}`.
const PROMPT: &str = include_str!("order.md");
/// The schema of an [`Answer`].
const SCHEMA: &str = include_str!("order.json");
/// What the model is shown of an order and of the row that builds it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Ordered {
    /// What the owner typed.
    pub words: String,
    /// The whole message, where it holds more: what was pasted or quoted there.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// What the owner was asked.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub asked: Option<String>,
    /// What was recorded that the words settle.
    pub settles: String,
    /// What the row does.
    pub what: String,
    /// What it gives.
    pub gives: String,
}

/// The model's answer.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Answer {
    findings: Vec<Claim>,
}

impl PlainCall<'_> {
    /// Where the row of `ordered` would come out otherwise than its words, as the model says, and what the call cost.
    pub fn compare(&self, ordered: &Ordered) -> Result<(Vec<Claim>, Tokens), ReadError> {
        let asks = Asks {
            prompt: PROMPT,
            schema: SCHEMA,
            what: "order",
        };
        let (Answer { findings }, spent) = self.ask(&asks, ordered)?;
        Ok((findings, spent))
    }
}
