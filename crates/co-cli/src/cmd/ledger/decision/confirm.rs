//! `co decision confirm`: a second person confirms that a decision of the owner's asks for nothing to be built, that a line of the
//! owner's words holds no decision, that an older decision settles a difference from an order, or that the answer to a finding of the
//! separate reader holds. The task's lead confirms what a manager said, a manager what the lead said; nobody confirms their own word.

use std::{
    fmt,
    str::FromStr,
};

use clap::Args;
use co_core::{
    DecisionId,
    DifferenceId,
    FindingId,
    MANAGER,
    Refusal,
    company::OWNER,
    daemon::Daemon,
};
use co_ledger::{
    Signature,
    decisions::{
        DifferenceState,
        DifferenceStates,
        Ledger,
        OrderWords,
        People,
        Scales,
        Second,
        Source,
    },
};
use co_store::{
    called::called,
    roster::Directory,
    store::{
        ReadStore,
        Write,
    },
    task::Tasks as _,
};
use thiserror::Error;

use crate::cmd::ledger::Pen;

/// `co decision confirm`.
#[derive(Debug, Args)]
pub struct DecisionConfirm {
    /// The decision, P-…, that asks for nothing to be built; a difference that an older decision is said to settle, P-…/d1; what the
    /// separate reader found and was answered without a difference of its own, P-…/f1; or the line of a task's intake, `.tasks/T-0001/intake.md:3`.
    #[arg(value_name = "P-…, P-…/d1, P-…/f1 or line")]
    pub what: ToConfirm,
    /// Why the older decision may not fit a difference, or why the answer to a finding may be wrong: the owner is asked.
    #[arg(long, value_name = "WHY")]
    pub doubt: Option<String>,
}

/// What waits for a second person.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToConfirm {
    /// A decision said to ask for nothing to be built.
    Decision(DecisionId),
    /// A difference that an older decision is said to settle.
    Difference(DifferenceId),
    /// What the separate reader found, whose answer gives no difference in its place.
    Finding(FindingId),
    /// A line of the owner's words said to hold no decision.
    Line(Source),
}

/// A text that is neither a decision nor a line of a file.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[error(
    "{0:?} is neither a decision, P-…, nor a difference, P-…/d1, nor a finding, P-…/f1, nor a line, `.tasks/T-0001/intake.md:3`"
)]
pub struct ToConfirmError(String);

impl FromStr for ToConfirm {
    type Err = ToConfirmError;

    fn from_str(text: &str) -> Result<ToConfirm, ToConfirmError> {
        if let Ok(id) = text.parse() {
            return Ok(ToConfirm::Decision(id));
        }
        if let Ok(id) = text.parse() {
            return Ok(ToConfirm::Difference(id));
        }
        if let Ok(id) = text.parse() {
            return Ok(ToConfirm::Finding(id));
        }
        text.parse()
            .map(ToConfirm::Line)
            .map_err(|_| ToConfirmError(text.to_owned()))
    }
}

impl fmt::Display for ToConfirm {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ToConfirm::Decision(id) => id.fmt(f),
            ToConfirm::Difference(id) => id.fmt(f),
            ToConfirm::Finding(id) => id.fmt(f),
            ToConfirm::Line(source) => source.fmt(f),
        }
    }
}

/// One person's word, which waits for a second.
struct Word<'l> {
    /// The task it was said in; none where a decision names none.
    task: Option<&'l str>,
    /// Who said it; none in a line older than the recorder.
    by: Option<&'l str>,
    /// What was said.
    claim: String,
    /// What to do where it is wrong.
    otherwise: String,
}

impl Word<'_> {
    /// The name of the caller, who is the second person: the task's lead, or a manager where the lead said it or the
    /// task has none. Refused for any other.
    fn second(&self, office: &Pen<'_>) -> Result<String, Refusal> {
        let directory = Directory::load(office.store)?;
        let me = directory.member(office.session);
        let by = me.map_or(office.session.id.as_str(), |me| directory.label(me));
        let lead = match self.task {
            Some(task) => {
                let gone = office.gone()?;
                office.store.load(task)?.lead(&gone).map(str::to_owned)
            }
            None => None,
        };
        let manager = called(MANAGER).to_string();
        let said = self.by.unwrap_or(&manager);
        let other_lead = lead.as_deref().filter(|lead| said != directory.label(lead));
        let (second, whom) = match other_lead {
            Some(lead) => (me == Some(lead), directory.label(lead)),
            None => {
                let manages = me.is_some_and(|me| {
                    let managers = directory.roles.get(MANAGER);
                    managers.is_some_and(|all| all.contains(me))
                });
                let another = self.by.is_some_and(|said| said != by);
                (manages && another, manager.as_str())
            }
        };
        match second {
            true => Ok(by.to_owned()),
            false => Err(Refusal::new(format!(
                "{} on the word of {said}; a second person confirms it: {whom}, {}",
                self.claim, self.otherwise
            ))),
        }
    }
}

impl DecisionConfirm {
    /// The order whose differences go to the owner once it ran: that of a doubt.
    pub fn asks_the_owner(&self) -> Option<DecisionId> {
        self.doubt.as_ref()?;
        match &self.what {
            ToConfirm::Difference(id) => Some(id.order),
            ToConfirm::Finding(id) => Some(id.order),
            ToConfirm::Decision(_) | ToConfirm::Line(_) => None,
        }
    }

    /// Records what the caller says of the difference `id`, where the owner's answers are `told`. Refused for whoever is no second
    /// person for it, and where the owner has the question.
    fn fits(
        &self,
        write: &mut Write<'_>,
        ledger: &Ledger,
        (id, told): (DifferenceId, Option<&DifferenceStates>),
        office: &Pen<'_>,
    ) -> Result<String, Refusal> {
        let by = office.caller()?;
        let signature = Signature {
            by: &by,
            at: office.now,
        };
        let doubt = self.doubt.as_deref();
        let fits = ledger.fit(id, doubt, signature, &office.config.approvals)?;
        let difference = ledger
            .difference(id)
            .ok_or_else(|| Refusal::new(format!("nobody gave a difference {id}")))?;
        let state = told.map_or(DifferenceState::NotAsked, |told| told.of(id));
        if state != DifferenceState::NotAsked {
            return Err(Refusal::new(format!(
                "{id} waits for no second person: {state}"
            )));
        }
        let moment = office.moment();
        let projects = OrderWords::<Ledger, ReadStore>::projects(office.build);
        let scales = Scales {
            ledger,
            moment: &moment,
            projects: &projects,
        };
        let plans = office.plans(ledger, id.order, write)?;
        let rows = ledger.touched_works(difference, &plans);
        let people = People::load(office.store, office.build)?;
        let seconds = scales.seconds(difference, &rows, &people)?;
        let directory = &people.directory;
        let me = directory.member(office.session);
        if !seconds.iter().any(|one| me == Some(one.as_str())) {
            let names: Vec<&str> =
                seconds.iter().map(|one| directory.label(one)).collect();
            return Err(Refusal::new(match names.is_empty() {
                true => format!(
                    "nobody is left to confirm {id}: `co decision word {}` asks {OWNER}",
                    id.order
                ),
                false => {
                    format!("{id} waits for another: {} confirms it", names.join(" or "))
                }
            }));
        }
        // What changed since the word was given settles nothing, and a doubt needs no check.
        if let (None, Some(before)) = (doubt, &difference.by) {
            scales.check(difference, before, &rows)?;
        }
        write.add_rows(
            &[fits.line()],
            "whether an older decision settles a difference",
        )?;
        Ok(match &fits.doubt {
            None => format!("{id}: confirmed: {} settles it\n", fits.decision),
            Some(doubt) => format!("{id}: in doubt, so {OWNER} is asked: {doubt}\n"),
        })
    }

    /// Records what the caller says of the finding `id`. Refused for whoever is no second person for it, and for a doubt that no question
    /// can put to the owner.
    fn replied(
        &self,
        write: &mut Write<'_>,
        ledger: &Ledger,
        id: FindingId,
        office: &Pen<'_>,
    ) -> Result<String, Refusal> {
        let by = office.caller()?;
        let doubt = self.doubt.as_deref();
        let second = Second {
            finding: id,
            doubt,
            signature: Signature {
                by: &by,
                at: office.now,
            },
        };
        let lines = ledger.second(second, &office.config.approvals)?;
        let said = ledger.reply(id);
        if let (Some((read, finding)), Some(said)) = (ledger.finding(id), said) {
            let people = People::load(office.store, office.build)?;
            let seconds = ledger.seconds_of(finding, said, office.store, &people)?;
            let directory = &people.directory;
            let me = directory.member(office.session);
            if !seconds.iter().any(|one| me == Some(one.as_str())) {
                let names: Vec<&str> =
                    seconds.iter().map(|one| directory.label(one)).collect();
                return Err(Refusal::new(match names.is_empty() {
                    true => format!(
                        "nobody is left to confirm {id}: `co decision word {} --row {} --otherwise \"f{}: <what comes instead>; why: \
                         <why>\"` asks {OWNER}",
                        id.order, read.row.row, id.number
                    ),
                    false => format!(
                        "{id} waits for another: {} confirms it",
                        names.join(" or ")
                    ),
                }));
            }
        }
        write.add_rows(&lines, "whether what a reader found is a difference")?;
        if doubt.is_some() {
            let after = Ledger::of(write)?;
            let asked = after.differences(id.order);
            let asked = asked.filter(|one| one.finding == Some(id));
            let asked: Vec<DifferenceId> = asked.map(|one| one.id).collect();
            office.company().can_ask(write, &asked, None)?;
        }
        Ok(match doubt {
            None => {
                let holds = said.map(|(reply, _)| format!(": it {reply}"));
                format!("{id}: confirmed{}\n", holds.unwrap_or_default())
            }
            Some(doubt) => format!("{id}: in doubt, so {OWNER} is asked: {doubt}\n"),
        })
    }

    /// Records under the store lock that the caller confirms it. Refused where it waits for no confirmation, or where
    /// the caller is not the second person it waits for. `daemon` tells which differences the owner is asked about.
    pub fn run(
        self,
        office: &Pen<'_>,
        daemon: Result<&dyn Daemon, Refusal>,
    ) -> Result<String, Refusal> {
        let told = match &self.what {
            ToConfirm::Difference(id) => office.told(id.order, daemon)?,
            ToConfirm::Finding(_) | ToConfirm::Decision(_) | ToConfirm::Line(_) => None,
        };
        office.store.write(|write| {
            let ledger = Ledger::of(write)?;
            let what = &self.what;
            let takes_doubt =
                matches!(what, ToConfirm::Difference(_) | ToConfirm::Finding(_));
            if self.doubt.is_some() && !takes_doubt {
                return Err(Refusal::new(
                    "a doubt is about a difference that an older decision is said to settle, P-…/d1, or a finding, P-…/f1",
                ));
            }
            let at = office.now;
            let (row, why, done, order) = match what {
                ToConfirm::Difference(id) => {
                    return self.fits(write, &ledger, (*id, told.as_ref()), office);
                }
                ToConfirm::Finding(id) => {
                    return self.replied(write, &ledger, *id, office);
                }
                ToConfirm::Decision(id) => {
                    let order = ledger.recorded(*id);
                    let word = Word {
                        by: ledger.said_nothing(*id)?,
                        task: order.and_then(|decision| decision.task.as_deref()),
                        claim: format!("{id} asks for nothing to be built"),
                        otherwise: format!(
                            "with `co decision confirm {id}`. Where it asks for something: `co decision work {id} \
                             --features <file>`"
                        ),
                    };
                    let by = &word.second(office)?;
                    (
                        ledger.confirm(*id, Signature { by, at })?,
                        "a decision asks for nothing, confirmed",
                        "it asks for nothing to be built",
                        order,
                    )
                }
                ToConfirm::Line(source) => {
                    let mark = ledger.waiting(source)?;
                    let word = Word {
                        by: Some(&mark.by),
                        task: source.task(),
                        claim: format!("{source} holds no decision"),
                        otherwise: format!(
                            "with `co decision confirm {source}`. Where it decides something, tell {} what",
                            mark.by
                        ),
                    };
                    let by = &word.second(office)?;
                    (
                        ledger.agree(source, Signature { by, at })?,
                        "a line of the owner's words holds no decision, confirmed",
                        "it holds no decision",
                        None,
                    )
                }
            };
            write.add_rows(&[row], why)?;
            let reader = office.reads()?;
            let places: String = order.map_or_else(String::new, |order| {
                let typed = ledger.typed_for(order, &*write, &reader);
                let places = ledger.words_on(order.id);
                let places = places.flat_map(|word| word.without_work(&typed));
                places.map(|place| format!("{place}\n")).collect()
            });
            Ok(format!("{what}: confirmed: {done}\n{places}"))
        })
    }
}
