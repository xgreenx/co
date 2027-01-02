//! What will be otherwise than an order of the owner's, said as the rows that build it are written, and the place where each
//! difference is put to the owner.

use std::collections::BTreeMap;

use co_core::{
    DecisionId,
    DifferenceId,
    Refusal,
    TaskId,
    company::OWNER,
};
use co_ledger::{
    Signature,
    decisions::{
        Decision,
        Difference,
        DifferencePlans,
        Ledger,
        Moment,
        OrderWords,
        Reader,
        RowText,
        Says,
        Scales,
        WordFor,
        WordGiven,
        WordOn,
    },
};
use co_messages::question::{
    About,
    Differ,
};
use co_store::{
    OwnerCell,
    Plan,
    order::Subtask,
    roster::Roster,
    stamp::UtcDay as _,
    store::Write,
    task::Tasks,
};

use crate::{
    company::{
        Company,
        CompanyError,
    },
    plan::Rewrite,
};

/// What a write of a plan says of what its rows do otherwise than the owner's orders.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WordAnswer<'a> {
    /// This.
    Given(&'a Says),
    /// Nothing: the write is refused where a row needs it.
    Missing,
    /// Nothing, as whoever writes the rows records the word on their order in the same write.
    Beside,
}

/// Where the question about a difference stands.
#[derive(Clone, Copy, Debug)]
pub struct Asking<'a> {
    /// The ledger that holds the order.
    pub ledger: &'a Ledger,
    /// The plans on whose rows the difference can stand.
    pub plans: &'a DifferencePlans,
    /// The task that whoever gave it names for the question, where nothing else gives one.
    pub task: Option<&'a TaskId>,
}

impl Asking<'_> {
    /// The task and the row that the question about `difference` stands under: the order's task while that is open, else the
    /// task of a row that it touches. Refused where there is neither and nobody names an open one.
    pub fn about(&self, difference: &Difference) -> Result<About, Refusal> {
        let order = self.ledger.recorded(difference.id.order);
        let own = order.and_then(|order| order.task.as_deref());
        let own: Option<TaskId> = own.and_then(|task| task.parse().ok());
        let own = own.filter(|task| self.plans.is_open(task));
        let touched = self.ledger.touched(difference, self.plans);
        let row = |task: &TaskId| {
            let row = touched.iter().find(|row| row.task == *task)?;
            row.row.parse().ok()
        };
        let task = own
            .or_else(|| touched.first().map(|row| row.task.clone()))
            .or_else(|| {
                self.task
                    .filter(|task| self.plans.is_open(task))
                    .cloned()
            })
            .ok_or_else(|| {
                Refusal::new(format!(
                    "the question about {} has no open task to stand under: `co decision word {} --task T-…` names one",
                    difference.id, difference.id.order
                ))
            })?;
        Ok(About {
            row: row(&task),
            task,
        })
    }

    /// Refused where no question can put one of `differences` to the owner.
    pub fn check<'d>(
        &self,
        differences: impl IntoIterator<Item = &'d Difference>,
        moment: &Moment<'_, impl Tasks + ?Sized>,
    ) -> Result<(), Refusal> {
        for difference in differences {
            Differ::check(self.about(difference)?, difference, (self.ledger, moment))?;
        }
        Ok(())
    }
}

/// A plan before a write of it and after.
#[derive(Clone, Copy, Debug)]
pub struct PlanChange<'a> {
    /// The task of the plan.
    pub task: &'a TaskId,
    /// Its text before.
    pub before: &'a str,
    /// Its text after.
    pub after: &'a str,
}

/// The orders that rows owe a word, each with these rows.
type Owed<'l> = BTreeMap<DecisionId, (&'l Decision, Vec<RowText>)>;

impl PlanChange<'_> {
    /// The open rows that nobody took and that are new, or say otherwise what they do, what they give or what they build.
    pub fn rows(&self) -> Vec<RowText> {
        let texts = |text: &str| -> Vec<(RowText, bool)> {
            let rows = Plan::from(text).open_rows();
            rows.iter()
                .map(|row| {
                    (
                        RowText::of(self.task, row),
                        matches!(row.cell(), Some(OwnerCell::Took { .. })),
                    )
                })
                .collect()
        };
        let held = texts(self.before);
        texts(self.after)
            .into_iter()
            .filter(|(row, taken)| !taken && !held.iter().any(|(old, _)| old == row))
            .map(|(row, _)| row)
            .collect()
    }

    fn owed<'l>(&self, ledger: &'l Ledger, write: &Write<'_>) -> Owed<'l> {
        let moment = Moment::at(write, write.now().utc_day());
        let mut owed = Owed::new();
        for row in self.rows() {
            for order in ledger.unsaid_on(&row, &moment) {
                let (_, rows) = owed.entry(order.id).or_insert((order, Vec::new()));
                rows.push(row.clone());
            }
        }
        owed
    }

    /// A line for each other order than `order` behind these rows that nobody gave a word for them on, with the command that
    /// gives it: the word that came with `order` is on that one alone.
    pub fn unsaid_beside(
        &self,
        order: DecisionId,
        ledger: &Ledger,
        write: &Write<'_>,
    ) -> String {
        let owed = self.owed(ledger, write);
        let others = owed.into_iter().filter(|(id, _)| *id != order);
        let lines = others.map(|(id, (_, rows))| {
            let names: Vec<String> = rows.iter().map(|row| row.row.to_string()).collect();
            format!(
                "{id} is behind {} too: say what is done otherwise than it says, `co decision word {id} --row {} --otherwise …`\n",
                names.join(", "),
                names.join(" --row ")
            )
        });
        lines.collect()
    }
}

impl Company<'_> {
    /// Refused where no question can put one of `differences`, which are in `write`, to the owner, or where an older decision that
    /// one names cannot stand in the place of the question.
    pub fn can_ask(
        &self,
        write: &Write<'_>,
        differences: &[DifferenceId],
        task: Option<&TaskId>,
    ) -> Result<(), CompanyError> {
        if differences.is_empty() {
            return Ok(());
        }
        let ledger = Ledger::of(write).map_err(Refusal::of)?;
        let held: Vec<&Difference> = differences
            .iter()
            .filter_map(|id| ledger.difference(*id))
            .collect();
        let tasks = write.tasks()?.tasks;
        let plans = DifferencePlans::of(
            &ledger,
            &tasks,
            |id| write.plan(id),
            held.iter().copied(),
        )?;
        let asking = Asking {
            ledger: &ledger,
            plans: &plans,
            task,
        };
        let projects = OrderWords::<Ledger, Write<'_>>::projects(self.build);
        let moment = Moment::at(write, write.now().utc_day());
        let scales = Scales {
            ledger: &ledger,
            moment: &moment,
            projects: &projects,
        };
        for one in &held {
            if let Some(before) = &one.by {
                scales.check(one, before, &ledger.touched_works(one, &plans))?;
            }
        }
        Ok(asking.check(held, &moment)?)
    }

    /// The words on the owner's orders that `rewrite`, which makes `after` of the plan `before`, gives for its rows: one on
    /// each order behind a row that nobody took and that is new, or says otherwise what it does, what it gives or what it
    /// builds, a difference that stands already on its own rows alone. Refused, with the owner's words, where one is missing.
    pub(crate) fn words_on_rows(
        &self,
        write: &Write<'_>,
        rewrite: &Rewrite<'_>,
        (before, after): (&str, &str),
    ) -> Result<Vec<WordGiven>, CompanyError> {
        let asks = self.config.routing.asks_word;
        let is_quiet = match rewrite.word {
            WordAnswer::Given(_) => false,
            WordAnswer::Missing => !asks,
            WordAnswer::Beside => true,
        };
        if is_quiet {
            return Ok(Vec::new());
        }
        let ledger = Ledger::of(write).map_err(Refusal::of)?;
        let change = PlanChange {
            task: rewrite.task_id,
            before,
            after,
        };
        let owed = match asks {
            true => change.owed(&ledger, write),
            false => Owed::new(),
        };
        let says = match rewrite.word {
            WordAnswer::Given(says) if owed.is_empty() => {
                return match says.is_empty() {
                    true => Ok(Vec::new()),
                    false => Err(Refusal::new(
                        "no row of this write needs a word on an order: leave it out, or give it with `co decision word`",
                    )
                    .into()),
                };
            }
            WordAnswer::Given(says) => says,
            WordAnswer::Missing | WordAnswer::Beside if owed.is_empty() => {
                return Ok(Vec::new());
            }
            WordAnswer::Missing | WordAnswer::Beside => &Says::default(),
        };
        let among: Vec<DecisionId> = owed.keys().copied().collect();
        let staff = Roster::of(write)?;
        let task = write.load(rewrite.task_id.as_str())?;
        let member = task.member_of(&self.session).unwrap_or(&self.session.id);
        let by = task.name_of(member, &staff).to_owned();
        let mut given = Vec::new();
        for (id, (order, rows)) in &owed {
            let says = says.of(*id, &among)?;
            if !says.says_otherwise() {
                return Err(self.unsaid(write, &ledger, &owed)?.into());
            }
            let typed = ledger.typed(order, write)?;
            let signature = Signature {
                by: &by,
                at: write.now().into(),
            };
            let word = ledger.word(
                WordOn {
                    order,
                    typed: &typed,
                    part: WordFor::Rows(rows),
                    told: None,
                },
                &says,
                signature,
                &self.config.approvals,
            )?;
            let other = word
                .answered()
                .filter_map(|id| ledger.finding(id))
                .find(|(read, _)| read.row.row.task != *rewrite.task_id);
            if let Some((read, finding)) = other {
                return Err(Refusal::new(format!(
                    "{} was found on {}, which is no row of this plan: whoever leads that one answers it with `co decision word {id} \
                     --row {}`",
                    finding.id, read.row.row, read.row.row
                ))
                .into());
            }
            given.extend(word.by_row(&ledger)?);
        }
        Ok(given)
    }

    /// Refused where a write of another file than the plan comes with a word: it would be lost.
    pub(crate) fn no_word(rewrite: &Rewrite<'_>) -> Result<(), Refusal> {
        match rewrite.word {
            WordAnswer::Given(says) if !says.is_empty() => Err(Refusal::new(format!(
                "{} holds no row, so no word on an order goes with it: leave it out, or give it with `co decision word`",
                rewrite.file.name()
            ))),
            _ => Ok(()),
        }
    }

    /// The refusal that asks for a word on each of `owed`, with the owner's words as the caller may have them.
    fn unsaid(
        &self,
        write: &Write<'_>,
        ledger: &Ledger,
        owed: &Owed<'_>,
    ) -> Result<Refusal, CompanyError> {
        let closed = self.build.closed_tasks().map_err(Refusal::of)?;
        let reader = Reader::member(self.store.reading(), &self.session, closed);
        let mut asks = vec![format!(
            "nothing is written yet: say what will be otherwise than {OWNER}'s words, `--otherwise nothing`, or once for each \
             `--otherwise \"<number of the sentence, or feature>: <what comes instead>; why: <why>\"`. Each goes to {OWNER} \
             before the work."
        )];
        if owed.len() > 1 {
            asks.push(
                "These rows build several orders: name the one before each difference, `P-0001/2: …`. `nothing` is for all the \
                 others."
                    .to_owned(),
            );
        }
        for (id, (order, rows)) in owed {
            let names: Vec<String> = rows.iter().map(|row| row.row.to_string()).collect();
            asks.push(format!("{id}, for {}:", names.join(", ")));
            asks.push(ledger.numbered_for(order, write, &reader)?);
            let standing: Vec<String> = ledger
                .differences(*id)
                .filter(|one| rows.iter().any(|row| ledger.is_on(one, row)))
                .map(|one| format!("- {}", ledger.difference_for(one, write, &reader)))
                .collect();
            if !standing.is_empty() {
                asks.push(format!(
                    "These stand already: name each with `--otherwise d1`, or with `--drop d1` where a row is built as {OWNER} \
                     said.\n{}",
                    standing.join("\n")
                ));
            }
        }
        Ok(Refusal::new(asks.join("\n")))
    }

    /// The row `row` as the plan in `write` has it.
    pub fn row_text(
        &self,
        write: &Write<'_>,
        row: &Subtask,
    ) -> Result<RowText, CompanyError> {
        let plan = write.plan(row.task.as_str())?;
        let found = plan.one_row(&row.row).map_err(Refusal::of)?;
        Ok(RowText::of(&row.task, &found))
    }
}
