//! A plain approve in one line: `co verdict <link> approve` with the answers beside it. They go into the form of the review,
//! which is handed in as ever, and the form writes the line that is still to say.

use std::str::FromStr;

use co_core::{
    Decision,
    Refusal,
    Sha,
};
use serde_json::value::{
    RawValue,
    to_raw_value,
};

use super::{
    BlankPrior,
    Check,
    Entry as _,
    FormError,
    JudgedAnswer,
    OwnAnswer,
    ReviewForm,
    SaidOf,
    Shows,
    edited,
};
use crate::{
    answers::Places,
    outside::QuestionName,
};

/// A component that holds, as the line says it: `<component>: <why> (<path:line>, …)`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Holds {
    name: String,
    why: String,
    shown: Vec<String>,
}

impl FromStr for Holds {
    type Err = Refusal;

    fn from_str(text: &str) -> Result<Holds, Refusal> {
        let read = || {
            let (said, shown) = text.trim().strip_suffix(')')?.rsplit_once('(')?;
            let (name, why) = said.split_once(": ")?;
            let shown = shown.split(',').map(|line| line.trim().to_owned());
            Some(Holds {
                name: name.trim().to_owned(),
                why: why.trim().to_owned(),
                shown: shown.collect(),
            })
        };
        read().ok_or_else(|| {
            Refusal::new(
                "a component that holds reads `<component>: <why> (<path:line>)`",
            )
        })
    }
}

/// One answer of the line: `<what is asked>=<the answer>`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Says {
    to: To,
    text: String,
}

/// What an answer is to.
#[derive(Clone, Debug, PartialEq, Eq)]
enum To {
    /// A question of the role, by its name.
    Question(QuestionName),
    /// Entries of the form, by their numbers.
    Numbered(Kind, Vec<usize>),
}

/// The entries that have numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// The traces of the change.
    Trace,
    /// The other sides of its bonds.
    Bond,
    /// The author's answers, by their places in the form from 1.
    Answer,
    /// The reviewer's own earlier findings that are open yet.
    Finding,
}

impl Kind {
    const ALL: [Kind; 4] = [Kind::Trace, Kind::Bond, Kind::Answer, Kind::Finding];

    /// As the line names it.
    fn name(self) -> &'static str {
        match self {
            Kind::Trace => "trace",
            Kind::Bond => "bond",
            Kind::Answer => "answer",
            Kind::Finding => "finding",
        }
    }

    /// The answer that it takes, as the line with a blank shows it.
    fn takes(self) -> &'static str {
        match self {
            Kind::Trace => LINE_OR_WHY,
            Kind::Bond => "<what you compared, in words>",
            Kind::Answer => HELD,
            Kind::Finding => FIXED,
        }
    }
}

/// The answer to a question or a trace, as the line with a blank shows it.
const LINE_OR_WHY: &str = "<one file:line, or a reason in words>";
/// The one judgement of an author's answer that an approve in a line gives.
const HELD: &str = "held";
/// The one judgement of an earlier finding that it gives.
const FIXED: &str = "fixed";

impl FromStr for Says {
    type Err = Refusal;

    fn from_str(text: &str) -> Result<Says, Refusal> {
        let read = || {
            let (to, text) = text.split_once('=')?;
            let to = match to.trim().split_once(' ') {
                None => To::Question(to.trim().parse().ok()?),
                Some((kind, numbers)) => {
                    let kind = Kind::ALL.into_iter().find(|one| one.name() == kind)?;
                    let numbers = numbers.split(',').map(|one| one.trim().parse().ok());
                    To::Numbered(kind, numbers.collect::<Option<_>>()?)
                }
            };
            let text = text.trim();
            (!text.is_empty()).then(|| Says {
                to,
                text: text.to_owned(),
            })
        };
        read().ok_or_else(|| {
            Refusal::new(
                "an answer reads `<question>=<answer>`, or `trace 1,2=…`, `bond 1=…`, `answer 1=held`, `finding 1=fixed`",
            )
        })
    }
}

/// What the line says beside the approve.
#[derive(Clone, Debug, Default)]
pub struct Approves {
    /// The components that hold.
    pub holds: Vec<Holds>,
    /// The answers.
    pub says: Vec<Says>,
    /// The checks that passed.
    pub checks: Vec<String>,
    /// Whether it says why the company does not merge the request, so that a check may be left out.
    pub critical: bool,
    /// The commit that it names.
    pub sha: Option<Sha>,
}

impl Places {
    /// Whether `numbers` name each of them.
    fn within(&self, numbers: &[usize]) -> bool {
        self.each().iter().all(|one| numbers.contains(one))
    }
}

impl ReviewForm {
    /// Fills in what `line` says, in place of what stood there. Refused where it answers what this form does not ask, or by the
    /// numbers of another commit.
    pub fn approves(&mut self, line: &Approves) -> Result<(), Refusal> {
        let numbered = line
            .says
            .iter()
            .any(|one| matches!(one.to, To::Numbered(..)));
        let another = line.sha.as_ref().is_some_and(|sha| *sha != self.head);
        if another || (numbered && line.sha.is_none()) {
            return Err(Refusal::new(format!(
                "no verdict is recorded: the numbers of a line hold at one commit, and the form is of {}. Read what is asked \
                 there, then say:\n{}",
                self.head,
                self.line()
            )));
        }
        for one in &line.says {
            self.takes(one)?;
        }
        self.review.decision =
            to_raw_value(&Decision::Approve).map_err(FormError::Unwritten)?;
        for Holds { name, why, shown } in &line.holds {
            self.review.components.retain(|raw| {
                let said: Option<Shows> = raw.says();
                said.is_none_or(|said| said.name != *name)
            });
            let held = to_raw_value(&Shows {
                name: name.clone(),
                held: true,
                why: why.clone(),
                shown: shown.clone(),
            });
            self.review
                .components
                .push(held.map_err(FormError::Unwritten)?);
        }
        edited(&mut self.checks, |_, check: &mut Check| {
            let passed = line.checks.contains(&check.check);
            let says = passed || (line.critical && check.passed.is_none());
            if says {
                check.passed = Some(passed);
            }
            says
        })
        .map_err(FormError::Unwritten)?;
        Ok(())
    }

    /// Fills in the one answer `says`.
    fn takes(&mut self, says: &Says) -> Result<(), Refusal> {
        let text = &says.text;
        let review = &mut self.review;
        let (kind, numbers) = match &says.to {
            To::Question(question) => {
                let found = edited(&mut review.own, |_, own: &mut OwnAnswer| {
                    let asked = own.question == *question;
                    if asked {
                        own.shown = Some(text.clone());
                        own.cannot = None;
                    }
                    asked
                })
                .map_err(FormError::Unwritten)?;
                return match found {
                    0 => Err(Refusal::new(format!(
                        "no verdict is recorded: the form asks no `{question}`"
                    ))),
                    _ => Ok(()),
                };
            }
            To::Numbered(kind, numbers) => (*kind, numbers),
        };
        let only = match kind {
            Kind::Answer | Kind::Finding => Some(kind.takes()),
            Kind::Trace | Kind::Bond => None,
        };
        if let Some(only) = only.filter(|only| only != text) {
            return Err(Refusal::new(format!(
                "no verdict is recorded: a line says `{} <number>={only}` alone, and the form takes any other judgement",
                kind.name()
            )));
        }
        let found = match kind {
            Kind::Trace => edited(&mut review.traces, |_, said: &mut SaidOf| {
                let asked = said.trace.as_ref().is_some_and(|one| one.within(numbers));
                if asked {
                    said.shown = Some(text.clone());
                    said.cannot = None;
                }
                asked
            }),
            Kind::Bond => edited(&mut review.bonds, |_, said: &mut SaidOf| {
                let asked = said.bond.as_ref().is_some_and(|one| one.within(numbers));
                if asked {
                    said.compared = Some(text.clone());
                }
                asked
            }),
            Kind::Answer => edited(&mut review.answers, |at, said: &mut JudgedAnswer| {
                let asked = numbers.contains(&at);
                if asked {
                    said.held = Some(true);
                    said.finding = None;
                }
                asked
            }),
            Kind::Finding => edited(&mut review.prior, |_, said: &mut BlankPrior| {
                let asked = numbers.contains(&said.finding);
                if asked {
                    said.fixed = Some(true);
                }
                asked
            }),
        };
        let found = found.map_err(FormError::Unwritten)?;
        // Two verdicts may each have a finding of one number, and an entry may answer several at once.
        let fits = match kind {
            Kind::Finding | Kind::Answer => found == numbers.len(),
            Kind::Trace | Kind::Bond => found > 0,
        };
        match fits {
            true => Ok(()),
            false => Err(Refusal::new(format!(
                "no verdict is recorded: `{} {}` names no one entry each of the form",
                kind.name(),
                listed(numbers)
            ))),
        }
    }

    /// The line that approves the request, with a blank for each thing that this form still asks and a line can say.
    pub fn line(&self) -> String {
        let mut line = format!("co verdict {} approve --sha {}", self.request, self.head);
        if self.review.components.is_empty() {
            line.push_str(
                r#" --held "<what the change can affect>: <why it holds> (<path:line>)""#,
            );
        }
        let own = self
            .review
            .own
            .iter()
            .filter_map(|raw| raw.says::<OwnAnswer>());
        for own in own.filter(OwnAnswer::is_blank) {
            line.push_str(&format!(r#" --says "{}={LINE_OR_WHY}""#, own.question));
        }
        for kind in Kind::ALL {
            let open = self.open(kind);
            if !open.is_empty() {
                let (name, takes) = (kind.name(), kind.takes());
                line.push_str(&format!(r#" --says "{name} {}={takes}""#, listed(&open)));
            }
        }
        let checks = self.checks.iter().filter_map(|raw| raw.says::<Check>());
        let checks: Vec<String> = checks
            .filter(|check| check.passed.is_none())
            .map(|check| check.check)
            .collect();
        if !checks.is_empty() {
            line.push_str(&format!(" --checks {}", checks.join(",")));
        }
        line
    }

    /// The numbers of the entries of `kind` that nobody answered.
    fn open(&self, kind: Kind) -> Vec<usize> {
        let review = &self.review;
        let said = |raw: &[Box<RawValue>]| -> Vec<SaidOf> {
            let said = raw.iter().filter_map(|raw| raw.says());
            said.filter(SaidOf::is_blank).collect()
        };
        let numbers = |places: Option<Places>| {
            places
                .map(|places| places.each().to_vec())
                .unwrap_or_default()
        };
        match kind {
            Kind::Trace => {
                let open = said(&review.traces).into_iter();
                open.flat_map(|one| numbers(one.trace)).collect()
            }
            Kind::Bond => {
                let open = said(&review.bonds).into_iter();
                open.flat_map(|one| numbers(one.bond)).collect()
            }
            Kind::Answer => {
                let answers = (1..).zip(&review.answers);
                let open = answers.filter(|(_, raw)| {
                    let said: Option<JudgedAnswer> = raw.says();
                    said.is_some_and(|one| one.held.is_none() && one.finding.is_none())
                });
                open.map(|(at, _)| at).collect()
            }
            Kind::Finding => {
                let prior = review.prior.iter();
                let prior = prior.filter_map(|raw| raw.says::<BlankPrior>());
                let open = prior.filter(|one| one.fixed.is_none());
                open.map(|one| one.finding).collect()
            }
        }
    }
}

/// `numbers` as the line names them: `1,2`.
fn listed(numbers: &[usize]) -> String {
    let numbers: Vec<String> = numbers.iter().map(usize::to_string).collect();
    numbers.join(",")
}
