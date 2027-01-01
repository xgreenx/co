//! Kimi Code's session logs: each agent of each session writes its own `wire.jsonl`, one billed request per
//! `usage.record`.

use jiff::{
    Timestamp,
    tz::TimeZone,
};
use serde::{
    Deserialize,
    Serialize,
};
use serde_json::value::RawValue;

use crate::{
    json::{
        Given,
        Raw,
        object,
    },
    prices::Prices,
    refs::refs,
    tokens::Tokens,
    turn::{
        ClosedTurn,
        Turn,
    },
};

/// The most tokens of one kind one request can hold: Kimi's context is a few hundred thousand. A count over it is a
/// line no request wrote, and counts nothing, so a forged line moves no task's spend past what one request could.
pub(crate) const REQUEST_TOKENS: u64 = 10_000_000;

/// One line of a `wire.jsonl`, each field read on its own.
#[derive(Deserialize)]
struct Line<'a> {
    #[serde(default, rename = "type", borrow)]
    kind: Option<&'a RawValue>,
    #[serde(default, borrow)]
    time: Option<&'a RawValue>,
    #[serde(default, borrow)]
    input: Option<&'a RawValue>,
    #[serde(default, borrow)]
    usage: Option<&'a RawValue>,
    #[serde(default, borrow)]
    model: Option<&'a RawValue>,
    #[serde(default, borrow)]
    event: Option<&'a RawValue>,
}

/// A prompt's input part.
#[derive(Deserialize)]
struct Part<'a> {
    #[serde(default, rename = "type", borrow)]
    kind: Option<&'a RawValue>,
    #[serde(default, borrow)]
    text: Option<&'a RawValue>,
}

/// A `usage.record`'s counts.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Usage<'a> {
    #[serde(default, borrow)]
    input_other: Option<&'a RawValue>,
    #[serde(default, borrow)]
    input_cache_creation: Option<&'a RawValue>,
    #[serde(default, borrow)]
    input_cache_read: Option<&'a RawValue>,
    #[serde(default, borrow)]
    output: Option<&'a RawValue>,
}

/// A loop event.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Event<'a> {
    #[serde(default, rename = "type", borrow)]
    kind: Option<&'a RawValue>,
    #[serde(default, borrow)]
    name: Option<&'a RawValue>,
    #[serde(default, borrow)]
    tool_call_id: Option<&'a RawValue>,
    #[serde(default, borrow)]
    args: Option<&'a RawValue>,
    #[serde(default, borrow)]
    result: Option<&'a RawValue>,
}

/// A tool result, by its output.
#[derive(Deserialize)]
struct Outcome<'a> {
    #[serde(default, borrow)]
    output: Option<&'a RawValue>,
}

/// One line as the reader takes it: a prompt's text, a billed request's tokens, a tool call or its result.
enum Record<'a> {
    Prompt(String),
    Billed(Tokens),
    Call {
        name: String,
        id: String,
        arguments: Option<&'a RawValue>,
    },
    Result {
        id: Option<String>,
        output: String,
    },
    Other,
}

impl Usage<'_> {
    /// Its counts; none when one is no count a request can hold, a whole number from 0 to [`REQUEST_TOKENS`]. A falsy
    /// one is 0.
    fn tokens(&self) -> Option<Tokens> {
        let count = |raw: Option<&RawValue>| match raw.given() {
            None => Some(0),
            Some(raw) => serde_json::from_str::<u64>(raw.get())
                .ok()
                .filter(|n| *n <= REQUEST_TOKENS),
        };
        Some(Tokens::counted(
            count(self.input_other)?,
            count(self.input_cache_creation)?,
            count(self.input_cache_read)?,
            count(self.output)?,
        ))
    }
}

impl<'a> Line<'a> {
    /// When it was written: its `time` in epoch milliseconds, to the microsecond; none for a time that is missing, no
    /// number, or out of the years 1 to 9999.
    fn at(&self) -> Option<Timestamp> {
        let ms: f64 = serde_json::from_str(self.time?.get()).ok()?;
        let micros = (ms * 1000.0).round_ties_even();
        if !micros.is_finite() {
            return None;
        }
        let at = Timestamp::from_microsecond(micros as i64).ok()?;
        (TimeZone::UTC.to_datetime(at).year() >= 1).then_some(at)
    }

    /// The line as the reader takes it, and when it was written; none when a field it reads has another type (a
    /// hand-written line, or a Kimi Code release that changed the shape): that line counts nothing, and the lines
    /// around it still do.
    fn record(&self, prices: &Prices) -> Option<(Option<Timestamp>, Record<'a>)> {
        let kind = self.kind?.text()?;
        let at = self.at();
        let record = match kind.as_str() {
            "turn.prompt" => {
                let parts = match self.input.given() {
                    None => Vec::new(),
                    Some(input) => {
                        serde_json::from_str::<Vec<&RawValue>>(input.get()).ok()?
                    }
                };
                let mut texts = Vec::new();
                for part in parts {
                    if !part.is_object() {
                        return None;
                    }
                    let part: Part<'_> = serde_json::from_str(part.get()).ok()?;
                    if part.kind.and_then(Raw::text).as_deref() == Some("text") {
                        texts.push(match part.text {
                            None => String::new(),
                            Some(raw) => raw.text()?,
                        });
                    }
                }
                Record::Prompt(texts.join(" "))
            }
            "usage.record" => {
                let usage = match self.usage.given() {
                    None => Usage {
                        input_other: None,
                        input_cache_creation: None,
                        input_cache_read: None,
                        output: None,
                    },
                    Some(usage) if usage.is_object() => {
                        serde_json::from_str(usage.get()).ok()?
                    }
                    Some(_) => return None,
                };
                let model = match self.model {
                    None => String::new(),
                    Some(model) => model.text()?,
                };
                Record::Billed(usage.tokens()?.priced(prices, &model, 0))
            }
            _ => match self.event.given() {
                None => Record::Other,
                Some(event) if event.is_object() => {
                    Line::event(serde_json::from_str(event.get()).ok()?)?
                }
                Some(_) => return None,
            },
        };
        Some((at, record))
    }

    fn event(event: Event<'a>) -> Option<Record<'a>> {
        match event.kind.and_then(Raw::text).as_deref() {
            Some("tool.call") => {
                let arguments = event.args.given();
                if arguments.is_some_and(|arguments| !arguments.is_object()) {
                    return None;
                }
                Some(Record::Call {
                    name: event.name?.text()?,
                    id: event.tool_call_id?.text()?,
                    arguments,
                })
            }
            Some("tool.result") => {
                let output = match event.result.given() {
                    None => String::new(),
                    Some(result) if result.is_object() => {
                        let outcome: Outcome<'_> =
                            serde_json::from_str(result.get()).ok()?;
                        outcome
                            .output
                            .given()
                            .map(|output| {
                                output.text().unwrap_or_else(|| output.get().to_owned())
                            })
                            .unwrap_or_default()
                    }
                    Some(_) => return None,
                };
                Some(Record::Result {
                    id: event.tool_call_id.and_then(Raw::text),
                    output,
                })
            }
            _ => Some(Record::Other),
        }
    }
}

/// What reading a `wire.jsonl` keeps between reads: its last turn.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct WireRead {
    /// The last turn, which later lines extend.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub open: Option<Turn>,
}

impl WireRead {
    /// Adds one line: a `turn.prompt` starts a turn; each `usage.record` is one billed request, a step's or, at session
    /// scope, a compaction's (`step.end` repeats a step's usage and is skipped); a Bash call and its result name the
    /// tasks as in Claude Code. Requests before any prompt, as in a subagent's log, form a turn naming nothing.
    pub fn take(&mut self, line: &[u8], prices: &Prices, closed: &mut Vec<ClosedTurn>) {
        let Some((at, record)) =
            object::<Line<'_>>(line).and_then(|line| line.record(prices))
        else {
            return;
        };
        if let Record::Prompt(text) = &record {
            if let Some(done) = self.open.replace(Turn::new(at, refs(text), false)) {
                closed.push(done.into());
            }
            return;
        }
        let turn = match (&mut self.open, &record) {
            (Some(turn), _) => turn,
            (open @ None, Record::Billed(_)) => {
                open.insert(Turn::new(at, Vec::new(), false))
            }
            (None, _) => return,
        };
        turn.reach(at);
        match record {
            Record::Billed(tokens) => turn.bill(tokens),
            Record::Call {
                name,
                id,
                arguments,
            } => turn.call(&name, Some(&id), arguments),
            Record::Result {
                id: Some(id),
                output,
            } => turn.printed(&id, &output),
            Record::Result { id: None, .. } | Record::Prompt(_) | Record::Other => {}
        }
    }
}
