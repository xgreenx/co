//! `co decision word`: a place for each sentence of an order of the owner's, and what will be otherwise than the words, said
//! before the work; and the questions that put each difference to the owner.

use std::{
    fmt,
    slice,
};

use clap::Args;
use co_core::{
    DecisionId,
    DifferenceId,
    Refusal,
    TaskId,
    company::OWNER,
    daemon::{
        Daemon,
        ask,
    },
};
use co_ledger::{
    Signature,
    decisions::{
        Difference,
        DifferencePlans,
        DifferenceState,
        DifferenceStates,
        Ledger,
        Named,
        NotBuilt,
        Numbers,
        Otherwise,
        Reader,
        RowText,
        Says,
        Sentence,
        WordGiven,
        WordOn,
    },
};
use co_messages::question::{
    Differ,
    DifferRoute,
    StatesRoute,
};
use co_review::worded::{
    Asking,
    WordAnswer,
};
use co_store::{
    Plan,
    order::Subtask,
    store::{
        ReadStore,
        Write,
    },
    task::Tasks as _,
};

use crate::cmd::{
    ledger::Pen,
    msg::ANSWER,
};

/// What will be otherwise than an order says.
#[derive(Args, Clone, Debug, Default, PartialEq, Eq)]
pub struct OtherwiseFlags {
    /// What will be otherwise than the owner's words: `nothing`; or once for each, `<number of the sentence, or feature>:
    /// <what comes instead>; why: <why>`, which goes to the owner; or `d1` for one that stands already. Where rows build
    /// several orders, each behind its own: `P-0001/2: …`.
    #[arg(long, value_name = "WHAT")]
    pub otherwise: Vec<Otherwise>,
    /// A difference that stands on the row and that it gives up, `d1`: the row is built as the owner said.
    #[arg(long, value_name = "D…")]
    pub drop: Vec<Named>,
}

impl OtherwiseFlags {
    /// What a write of a plan says by them, `says` being the word they give.
    pub fn answer<'s>(&self, says: &'s Says) -> WordAnswer<'s> {
        match says.is_empty() {
            true => WordAnswer::Missing,
            false => WordAnswer::Given(says),
        }
    }

    /// The word they give.
    pub fn says(&self) -> Says {
        Says {
            otherwise: self.otherwise.clone(),
            dropped: self.drop.clone(),
            ..Says::default()
        }
    }
}

/// The places of an order's sentences, and what will be otherwise.
#[derive(Args, Clone, Debug, Default, PartialEq, Eq)]
pub struct WordFlags {
    /// The sentences that the line of the decision holds, by their numbers: `1,3`.
    #[arg(long, value_name = "NUMBERS")]
    pub settled: Option<Numbers>,
    /// The sentences that ask for nothing: `2,5-8`.
    #[arg(long, value_name = "NUMBERS")]
    pub no_wish: Option<Numbers>,
    /// A wish that gets no work, `4: <why>`, once for each: it goes to the owner.
    #[arg(long, value_name = "NUMBER: WHY")]
    pub not_built: Vec<NotBuilt>,
    /// The sentences that a further decision on the same message takes.
    #[arg(long, value_name = "NUMBERS")]
    pub follows: Option<Numbers>,
    /// What will be otherwise.
    #[command(flatten)]
    pub otherwise: OtherwiseFlags,
}

impl WordFlags {
    /// The word they give.
    pub fn says(&self) -> Says {
        Says {
            settled: self.settled.clone().unwrap_or_default(),
            no_wish: self.no_wish.clone().unwrap_or_default(),
            not_built: self.not_built.clone(),
            follows: self.follows.clone().unwrap_or_default(),
            ..self.otherwise.says()
        }
    }

    /// Each flag given, with its value.
    pub(crate) fn given(&self) -> Vec<(&'static str, String)> {
        let numbers = [
            ("settled", &self.settled),
            ("no-wish", &self.no_wish),
            ("follows", &self.follows),
        ];
        let numbers = numbers
            .into_iter()
            .filter_map(|(flag, given)| Some((flag, given.as_ref()?.to_string())));
        let wishes = self
            .not_built
            .iter()
            .map(|one| ("not-built", one.to_string()));
        let otherwise = self.otherwise.otherwise.iter();
        let otherwise = otherwise.map(|one| ("otherwise", one.to_string()));
        numbers.chain(wishes).chain(otherwise).collect()
    }
}

/// `co decision word`.
#[derive(Debug, Args)]
pub struct DecisionWord {
    /// The order, P-….
    pub id: DecisionId,
    /// The row that the word is for, `T-0001/Menu`, once for each; without one it is on the order itself.
    #[arg(long = "row", value_name = "TASK/ROW")]
    pub rows: Vec<Subtask>,
    /// An open task for the questions to the owner, where neither the order's is open nor a row is touched.
    #[arg(long)]
    pub task: Option<TaskId>,
    /// What it says; nothing asks again what the owner was not asked yet.
    #[command(flatten)]
    pub word: WordFlags,
}

/// What a write said of an order.
pub(crate) struct WordTold<'w> {
    given: &'w WordGiven,
    /// Each difference that it gave first.
    otherwise: Vec<String>,
}

impl<'w> WordTold<'w> {
    /// That of `given`, for who wrote it.
    pub(crate) fn own(given: &'w WordGiven) -> WordTold<'w> {
        let otherwise = given.otherwise.iter().map(ToString::to_string);
        WordTold {
            given,
            otherwise: otherwise.collect(),
        }
    }

    /// The same for `reader`, who may not have the words of each.
    pub(crate) fn shown(
        given: &'w WordGiven,
        ledger: &Ledger,
        store: &ReadStore,
        reader: &Reader<'_>,
    ) -> WordTold<'w> {
        let otherwise = given.otherwise.iter();
        let otherwise = otherwise.map(|one| ledger.difference_for(one, store, reader));
        WordTold {
            given,
            otherwise: otherwise.collect(),
        }
    }
}

impl fmt::Display for WordTold<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let WordGiven {
            order,
            places,
            again,
            dropped,
            rows,
            ..
        } = self.given;
        let rows: Vec<String> = rows.iter().map(|row| row.row.to_string()).collect();
        match rows.is_empty() {
            true => write!(f, "The word on {order} stands")?,
            false => write!(f, "The word on {order} stands for {}", rows.join(", "))?,
        }
        match places.len() {
            0 => writeln!(f, ".")?,
            1 => writeln!(f, ", with a place for 1 sentence.")?,
            more => writeln!(f, ", with a place for {more} sentences.")?,
        }
        for difference in &self.otherwise {
            writeln!(f, "- {difference}")?;
        }
        for id in again {
            writeln!(f, "- {id} stands there too")?;
        }
        for id in dropped {
            writeln!(f, "- {id} is dropped there")?;
        }
        Ok(())
    }
}

impl DecisionWord {
    /// Records the word under the store lock, for a manager, the lead of the order's task, or of each row's: the word, or
    /// none where nothing is said.
    pub fn run(&self, office: &Pen<'_>) -> Result<Option<WordGiven>, Refusal> {
        let says = self.word.says();
        office.store.write(|write| {
            let ledger = Ledger::of(write)?;
            let order = ledger.recorded(self.id).ok_or_else(|| {
                Refusal::new(format!("{} is no decision of the ledger", self.id))
            })?;
            let own: Option<TaskId> = order
                .task
                .as_deref()
                .map(str::parse)
                .transpose()
                .map_err(Refusal::of)?;
            match self.rows.as_slice() {
                [] => office.leads(own.as_ref())?,
                rows => rows
                    .iter()
                    .try_for_each(|row| office.leads(Some(&row.task)))?,
            }
            if says.is_empty() {
                return Ok(None);
            }
            let company = office.company();
            let rows = self
                .rows
                .iter()
                .map(|row| company.row_text(write, row).map_err(Refusal::of));
            let rows: Vec<RowText> = rows.collect::<Result<_, _>>()?;
            let moment = office.moment();
            if let Some(stray) = rows.iter().find(|row| {
                let behind = ledger.behind(row, &moment);
                !behind.iter().any(|one| one.id == self.id)
            }) {
                return Err(Refusal::new(format!(
                    "{} builds nothing of {}: neither names it, nor a feature that it asks for",
                    stray.row, self.id
                )));
            }
            if !rows.is_empty() && !says.says_otherwise() {
                return Err(Refusal::new(
                    "a word for a row says what will be otherwise: `--otherwise nothing`, or each difference",
                ));
            }
            let says = says.of(self.id, &[self.id])?;
            let typed = ledger.typed(order, write)?;
            let word = office.worded(write, &ledger, WordOn { order, typed: &typed, rows: &rows }, &says)?;
            let new: Vec<DifferenceId> =
                word.otherwise.iter().map(|one| one.id).collect();
            company.can_ask(write, &new, self.task.as_ref())?;
            Ok(Some(word))
        })
    }
}

impl Pen<'_> {
    /// Records `says` on what `on` names, of `ledger`.
    pub(crate) fn worded(
        &self,
        write: &mut Write<'_>,
        ledger: &Ledger,
        on: WordOn<'_>,
        says: &Says,
    ) -> Result<WordGiven, Refusal> {
        let by = self.caller()?;
        let signature = Signature {
            by: &by,
            at: self.now,
        };
        let approvals = &self.config.approvals;
        let word = ledger.word(on, says, signature, approvals)?;
        write.add_rows(&[word.line()], "what will be otherwise than an order says")?;
        Ok(word)
    }

    /// Records the word `flags` on the decision `id`, which `write` has recorded and which owes one, and the same for each
    /// of its `rows` that came with it. Refused, with each sentence that has no place, where it is not whole.
    pub(crate) fn word_with(
        &self,
        write: &mut Write<'_>,
        id: DecisionId,
        flags: &WordFlags,
        planned: Option<(&TaskId, &str, &str)>,
    ) -> Result<WordGiven, Refusal> {
        let ledger = Ledger::of(write)?;
        let order = ledger
            .recorded(id)
            .ok_or_else(|| Refusal::new(format!("{id} is no decision of the ledger")))?;
        let typed = ledger.typed(order, write)?;
        let mut says = flags.says().of(id, &[id])?;
        let sentences = Sentence::all(&typed);
        // One sentence that asks for nothing is what the decision's line says.
        let is_plain = order.points().is_empty() && sentences.len() == 1;
        if is_plain && says.is_empty() {
            says.settled = "1".parse().map_err(Refusal::of)?;
        } else if !says.says_otherwise() {
            return Err(Refusal::new(format!(
                "say what will be otherwise than {OWNER}'s words: `--otherwise nothing`, or once for each `--otherwise \"<number \
                 of the sentence, or feature>: <what comes instead>; why: <why>\"`"
            )));
        }
        let word = self.worded(
            write,
            &ledger,
            WordOn {
                order,
                typed: &typed,
                rows: &[],
            },
            &says,
        )?;
        let open = ledger.open_sentences(
            order,
            &typed,
            &word.places,
            &DifferenceStates::default(),
        );
        let lacking = open.iter().filter(|one| !one.follows);
        let lacking: Vec<String> = lacking
            .map(|one| format!("{}. {}", one.number, one.text))
            .collect();
        if !lacking.is_empty() {
            let closed = self.build.closed_tasks().map_err(Refusal::of)?;
            let reader = Reader::member(self.office.store, self.session, closed);
            return Err(Refusal::new(format!(
                "nothing is recorded: these words of {OWNER} have no place. A feature builds them, `--asked <feature>=<words>`; \
                 the decision's line holds them, `--settled 1,3`; they ask for nothing, `--no-wish 2,5-8`; they get no work, \
                 `--not-built \"4: <why>\"`; or a further decision on this message takes them, `--follows 6`.\n{}\n\nAll that \
                 {OWNER} typed there, by number:\n{}",
                lacking.join("\n"),
                ledger.numbered_for(order, write, &reader)?
            )));
        }
        let new: Vec<DifferenceId> = word.otherwise.iter().map(|one| one.id).collect();
        self.company().can_ask(write, &new, None)?;
        if let Some((task, before, after)) = planned {
            let held: Vec<RowText> = Plan::from(before)
                .open_rows()
                .iter()
                .map(|row| RowText::of(task, row))
                .collect();
            let rows = Plan::from(after).open_rows();
            let rows = rows.iter().map(|row| RowText::of(task, row));
            let moment = self.moment();
            let builds = |row: &RowText| {
                !held.contains(row)
                    && ledger.behind(row, &moment).iter().any(|one| one.id == id)
            };
            let rows: Vec<RowText> = rows.filter(builds).collect();
            if !rows.is_empty() {
                let of_rows = WordGiven {
                    rows,
                    places: Vec::new(),
                    otherwise: Vec::new(),
                    ..word.clone()
                };
                write.add_rows(
                    &[of_rows.line()],
                    "what will be otherwise than an order says",
                )?;
            }
        }
        Ok(word)
    }
}

/// The differences from some orders, each put to the owner who was not asked about it yet.
pub(crate) struct PutDifferences<'p> {
    /// The store.
    pub(crate) store: &'p ReadStore,
    /// What asks the owner, or why nobody does.
    pub(crate) daemon: Result<&'p dyn Daemon, Refusal>,
    /// An open task for the questions that have no other.
    pub(crate) task: Option<&'p TaskId>,
}

impl PutDifferences<'_> {
    /// Puts each difference from `orders` that a row still holds: a line for each, with how it stands. One that could not be
    /// put says so, with the command that asks again.
    pub(crate) fn put(&self, orders: &[DecisionId]) -> Result<String, Refusal> {
        let ledger = Ledger::of(self.store)?;
        let all = orders.iter().flat_map(|order| ledger.differences(*order));
        let all: Vec<&Difference> = all.collect();
        if all.is_empty() {
            return Ok(String::new());
        }
        let tasks = self.store.tasks()?.tasks;
        let plans =
            DifferencePlans::of(&tasks, |id| self.store.plan(id), all.iter().copied())?;
        let needed = all.into_iter().filter(|one| ledger.is_needed(one, &plans));
        let needed: Vec<&Difference> = needed.collect();
        let ids: Vec<DifferenceId> = needed.iter().map(|one| one.id).collect();
        let states = self
            .daemon()
            .and_then(|daemon| Ok(ask::<StatesRoute>(daemon, &ids, ANSWER)?));
        let states = states
            .inspect_err(|error| tracing::warn!(%error, "how the differences stand"))
            .unwrap_or_default();
        let asking = Asking {
            ledger: &ledger,
            plans: &plans,
            task: self.task,
        };
        let lines = needed.into_iter().map(|difference| {
            let id = difference.id;
            match states.of(id) {
                DifferenceState::NotAsked => match self.asks(&asking, difference) {
                    Ok(question) => format!("{id}: {OWNER} is asked, {question}\n"),
                    Err(error) => format!(
                        "{id}: {OWNER} is not asked yet: {error}. `co decision word {}` asks again\n",
                        id.order
                    ),
                },
                state => format!("{id}: {state}\n"),
            }
        });
        Ok(lines.collect())
    }

    fn asks(
        &self,
        asking: &Asking<'_>,
        difference: &Difference,
    ) -> Result<String, Refusal> {
        asking.check(slice::from_ref(difference))?;
        let differ = Differ {
            difference: difference.id,
            about: asking.about(difference)?,
        };
        Ok(ask::<DifferRoute>(self.daemon()?, &differ, ANSWER)?.to_string())
    }

    fn daemon(&self) -> Result<&dyn Daemon, Refusal> {
        self.daemon.clone()
    }
}
