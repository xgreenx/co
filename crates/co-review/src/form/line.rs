//! A plain approve in one call: `co verdict <link> approve` with the answers on its standard input, a line each. They go into
//! the form of the review, which is handed in as ever, and the form writes the call that is still to make.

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

/// What a line that names a component that holds begins with.
const COMPONENT: &str = "held";
/// What stands behind it, as a call with a blank shows it.
const COMPONENT_HOLDS: &str =
    "<what the change can affect>: <why it holds> (<path:line>)";

/// The answers of a call, a line each: `held=<component>: <why> (<path:line>)` for a component that holds, and
/// `<what is asked>=<the answer>`. No shell reads them, so a word in them may quote any code.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Answers {
    /// The components that hold.
    pub holds: Vec<Holds>,
    /// The answers to what the form asks.
    pub says: Vec<Says>,
}

impl FromStr for Answers {
    type Err = Refusal;

    fn from_str(text: &str) -> Result<Answers, Refusal> {
        let mut answers = Answers::default();
        for line in text.lines().filter(|line| !line.trim().is_empty()) {
            let wrong = |why: Refusal| Refusal::new(format!("`{line}`: {why}"));
            let said = line.split_once('=').map(|(_, said)| said.trim());
            if said.is_some_and(|said| BLANKS.contains(&said)) {
                return Err(wrong(Refusal::new(
                    "this is the blank: put your answer there",
                )));
            }
            match line.split_once('=') {
                Some((COMPONENT, holds)) => {
                    answers.holds.push(holds.parse().map_err(wrong)?);
                }
                _ => answers.says.push(line.parse().map_err(wrong)?),
            }
        }
        Ok(answers)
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
    /// The author's answers.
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
            Kind::Bond => COMPARED,
            Kind::Answer => HELD,
            Kind::Finding => FIXED,
        }
    }
}

/// What ends the answers on standard input.
const ENDS: &str = "EOF";
/// The answer to a question or a trace, as the line with a blank shows it.
const LINE_OR_WHY: &str = "<one file:line, or a reason in words>";
/// The answer to a bond, as it shows that.
const COMPARED: &str = "<what you compared, in words>";
/// What a call shows where an answer in its writer's own words is to stand.
const BLANKS: [&str; 3] = [COMPONENT_HOLDS, LINE_OR_WHY, COMPARED];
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
    /// The answers.
    pub answers: Answers,
    /// The checks that passed.
    pub checks: Vec<String>,
    /// Why the company does not merge the request, where it says so: a check may be left out then.
    pub critical: Option<String>,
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
        let Answers { holds, says } = &line.answers;
        let numbered = says.iter().any(|one| matches!(one.to, To::Numbered(..)));
        let another = line.sha.as_ref().is_some_and(|sha| *sha != self.head);
        if another || (numbered && line.sha.is_none()) {
            return Err(Refusal::new(format!(
                "no verdict is recorded: the numbers of a line hold at one commit, and the form is of {}. Read what is asked \
                 there, then name it with --sha",
                self.head
            )));
        }
        if line.sha.is_some()
            && !self.is_given()
            && let Some(gave) = self.gave
        {
            self.gives(gave)?;
        }
        for one in says {
            self.takes(one)?;
        }
        self.review.decision =
            to_raw_value(&Decision::Approve).map_err(FormError::Unwritten)?;
        for Holds { name, why, shown } in holds {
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
        if let Some(why) = &line.critical {
            self.critical = Some(why.clone());
        }
        edited(&mut self.checks, |_, check: &mut Check| {
            let passed = line.checks.contains(&check.check);
            // The reason stands for a check that a file asks for, and for no other word of the reviewer.
            let is_left = check.passed.is_none() && !check.files.is_empty();
            let says = passed || (line.critical.is_some() && is_left);
            if says {
                check.passed = Some(passed);
            }
            says
        })
        .map_err(FormError::Unwritten)?;
        // The reason of an earlier call stands for a check that did not pass.
        let mut checks = self.checks.iter().filter_map(|raw| raw.says::<Check>());
        if line.critical.is_none() && checks.all(|check| check.passed == Some(true)) {
            self.critical = None;
        }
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
            Kind::Answer => edited(&mut review.answers, |_, said: &mut JudgedAnswer| {
                let asked = numbers.contains(&said.number);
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

    /// The call that approves the request, with a blank for each thing that this form still asks; none where something else
    /// is left too, which the form alone takes.
    pub fn line(&self) -> Option<String> {
        let checks = self.checks.iter().filter_map(|raw| raw.says::<Check>());
        let checks: Vec<String> = checks
            .filter(|check| check.passed.is_none())
            .map(|check| check.check)
            .collect();
        let own = self.review.own.iter();
        let own = own.filter_map(|raw| raw.says::<OwnAnswer>());
        let own = own.filter(OwnAnswer::is_blank).map(|own| own.question);
        let mut asked: Vec<To> = own.map(To::Question).collect();
        for kind in Kind::ALL {
            let open = self.open(kind);
            if !open.is_empty() {
                asked.push(To::Numbered(kind, open));
            }
        }
        let is_bare = self.review.components.is_empty();

        let holds = is_bare.then(|| Holds {
            name: "it".to_owned(),
            why: "it holds".to_owned(),
            shown: vec!["a:1".to_owned()],
        });
        let says = asked.iter().map(|to| Says {
            to: to.clone(),
            text: match to {
                To::Numbered(Kind::Answer, _) => HELD,
                To::Numbered(Kind::Finding, _) => FIXED,
                To::Question(_) | To::Numbered(Kind::Trace | Kind::Bond, _) => "it holds",
            }
            .to_owned(),
        });
        let whole = Approves {
            answers: Answers {
                holds: holds.into_iter().collect(),
                says: says.collect(),
            },
            checks: checks.clone(),
            critical: None,
            sha: Some(self.head.clone()),
        };
        let mut tried = self.clone();
        tried.approves(&whole).ok()?;
        tried.filled().ok()?;

        let mut call = format!(
            "co verdict {} approve{} --last --sha {}",
            self.request,
            self.names_round(),
            self.head
        );
        if !checks.is_empty() {
            call.push_str(&format!(" --checks {}", checks.join(",")));
        }
        let holds = is_bare.then(|| format!("{COMPONENT}={COMPONENT_HOLDS}"));
        let blanks = asked.iter().map(|to| match to {
            To::Question(question) => format!("{question}={LINE_OR_WHY}"),
            To::Numbered(kind, open) => {
                format!("{} {}={}", kind.name(), listed(open), kind.takes())
            }
        });
        let blanks: Vec<String> = holds.into_iter().chain(blanks).collect();
        if !blanks.is_empty() {
            call.push_str(&format!(
                " --answers - <<'{ENDS}'\n{}\n{ENDS}",
                blanks.join("\n")
            ));
        }
        Some(call)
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
                let answers = review.answers.iter();
                let answers = answers.filter_map(|raw| raw.says::<JudgedAnswer>());
                let open =
                    answers.filter(|one| one.held.is_none() && one.finding.is_none());
                open.map(|one| one.number).collect()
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
