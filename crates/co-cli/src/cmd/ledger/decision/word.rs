//! `co decision word`: a place for each sentence of an order of the owner's, and what will be otherwise than the words, said
//! before the work; and the questions that put each difference to the owner.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt,
    slice,
};

use clap::Args;
use co_core::{
    Build,
    DecisionId,
    DifferenceId,
    FindingId,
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
        DifferenceStand,
        DifferenceState,
        DifferenceStates,
        Explains,
        Ledger,
        Line,
        Moment,
        Named,
        NotBuilt,
        Numbers,
        OpenSentence,
        OrderWords,
        Otherwise,
        People,
        Reader,
        Reply,
        RowText,
        Says,
        Scales,
        Sentence,
        Settled,
        WordFor,
        WordGiven,
        WordOn,
    },
};
use co_messages::{
    envelope::{
        AnsweredBy,
        Kind,
        Outgoing,
    },
    question::{
        Differ,
        DifferRoute,
        StatesRoute,
    },
};
use co_review::worded::{
    Asking,
    PlanChange,
    WordAnswer,
};
use co_store::{
    order::Subtask,
    stamp::UtcDay as _,
    store::{
        ReadStore,
        Write,
    },
    task::Tasks,
};

use crate::cmd::{
    ledger::Pen,
    msg::ANSWER,
};

/// What will be otherwise than an order says.
#[derive(Args, Clone, Debug, Default, PartialEq, Eq)]
pub struct OtherwiseFlags {
    /// What will be otherwise than the owner's words: `nothing`; or once for each, `<number of the sentence, or feature>:
    /// <what comes instead>; why: <why>`, which goes to the owner, or to a second person with `; by P-0001=<the owner's words
    /// there>; fits: <why>` behind it, where an older decision settles it; or `d1` for one that stands already, `f1: d1` where that
    /// one says what the separate reader found. Where rows build several orders, each behind its own: `P-0001/2: …`.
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
    /// The sentences that the line of the decision holds, by their numbers: `1,3`; or that an older decision settles:
    /// `1,3=P-0001: <the owner's words there>; fits: <why>`, which a second person confirms before it counts.
    #[arg(long, value_name = "NUMBERS")]
    pub settled: Vec<Settled>,
    /// The sentences that ask for nothing: `2,5-8`.
    #[arg(long, value_name = "NUMBERS")]
    pub no_wish: Option<Numbers>,
    /// A wish that gets no work, `4: <why>`, once for each: it goes to the owner, or to a second person where
    /// `; by P-0001=<the owner's words there>; fits: <why>` behind it names an older decision that settles it.
    #[arg(long, value_name = "NUMBER: WHY")]
    pub not_built: Vec<NotBuilt>,
    /// The sentences that a further decision on the same message takes.
    #[arg(long, value_name = "NUMBERS")]
    pub follows: Option<Numbers>,
    /// What the separate reader found and is no difference, `f1: <why>`, once for each. One that is a difference goes with
    /// `--otherwise "f1: <what comes instead>; why: <why>"`, and one that a difference says already with `--otherwise "f1: d1"`. A
    /// second person confirms the first and the last before the work begins.
    #[arg(long, value_name = "F…: WHY")]
    pub same: Vec<Explains>,
    /// What will be otherwise.
    #[command(flatten)]
    pub otherwise: OtherwiseFlags,
}

impl WordFlags {
    /// The word they give.
    pub fn says(&self) -> Says {
        Says {
            settled: self.settled.clone(),
            no_wish: self.no_wish.clone().unwrap_or_default(),
            not_built: self.not_built.clone(),
            follows: self.follows.clone().unwrap_or_default(),
            same: self.same.clone(),
            ..self.otherwise.says()
        }
    }

    /// Each flag given, with its value.
    pub(crate) fn given(&self) -> Vec<(&'static str, String)> {
        let numbers = [("no-wish", &self.no_wish), ("follows", &self.follows)];
        let numbers = numbers
            .into_iter()
            .filter_map(|(flag, given)| Some((flag, given.as_ref()?.to_string())));
        let settled = self.settled.iter();
        let settled = settled.map(|one| ("settled", one.to_string()));
        let wishes = self
            .not_built
            .iter()
            .map(|one| ("not-built", one.to_string()));
        let otherwise = self.otherwise.otherwise.iter();
        let otherwise = otherwise.map(|one| ("otherwise", one.to_string()));
        let same = self.same.iter().map(|one| ("same", one.to_string()));
        settled
            .chain(numbers)
            .chain(wishes)
            .chain(otherwise)
            .chain(same)
            .collect()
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

/// What a word said of an order, a line each.
#[derive(Debug)]
pub struct WordTold {
    text: String,
    /// The differences that it gave first.
    pub(crate) new: Vec<DifferenceId>,
    /// The reader's findings whose answer waits for a second person.
    pub(crate) replied: Vec<FindingId>,
}

impl WordTold {
    /// That of `given`, a word on an order of `ledger`, for `reader`, who may not have the words of each difference.
    pub(crate) fn of(
        given: &WordGiven,
        ledger: &Ledger,
        tasks: &(impl Tasks + ?Sized),
        reader: &Reader<'_>,
    ) -> WordTold {
        let WordGiven {
            order,
            places,
            otherwise,
            again,
            dropped,
            same,
            met,
            rows,
            ..
        } = given;
        let rows: Vec<String> = rows.iter().map(|row| row.row.to_string()).collect();
        let on = match rows.is_empty() {
            true => String::new(),
            false => format!(" for {}", rows.join(", ")),
        };
        let with = match places.len() {
            0 => String::new(),
            1 => ", with a place for 1 sentence".to_owned(),
            more => format!(", with a place for {more} sentences"),
        };
        let new = otherwise.iter().map(|one| one.id).collect();
        let otherwise = otherwise
            .iter()
            .map(|one| ledger.difference_for(one, tasks, reader));
        let again = again.iter().map(|id| format!("{id} stands there too"));
        let dropped = dropped.iter().map(|id| format!("{id} is dropped there"));
        let replied = same.iter().map(|one| one.finding);
        let replied = replied.chain(met.iter().map(|one| one.finding));
        let found = replied.clone().filter_map(|id| ledger.finding(id));
        let found = found.map(|(_, finding)| ledger.finding_for(finding, tasks, reader));
        let lines = otherwise.chain(again).chain(dropped).chain(found);
        let lines: String = lines.map(|line| format!("- {line}\n")).collect();
        WordTold {
            text: format!("The word on {order} stands{on}{with}.\n{lines}"),
            new,
            replied: replied.collect(),
        }
    }
}

impl fmt::Display for WordTold {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text)
    }
}

impl DecisionWord {
    /// Records the word under the store lock, for a manager, the lead of the order's task, or of each row's: the word, or
    /// none where nothing is said. `daemon` tells which differences the owner is asked about.
    pub fn run(
        &self,
        office: &Pen<'_>,
        daemon: Result<&dyn Daemon, Refusal>,
    ) -> Result<Option<WordTold>, Refusal> {
        let says = self.word.says();
        let told = office.told(self.id, daemon)?;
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
            let answers_alone = !says.says_otherwise() && !says.same.is_empty();
            if !rows.is_empty() && !says.says_otherwise() && !answers_alone {
                return Err(Refusal::new(
                    "a word for a row says what will be otherwise: `--otherwise nothing`, or each difference",
                ));
            }
            let says = says.of(self.id, &[self.id])?;
            let typed = ledger.typed(order, write)?;
            let plans = office.plans(&ledger, self.id, write)?;
            let part = match rows.as_slice() {
                // An answer to the reader is no word on what the row does otherwise.
                _ if answers_alone => WordFor::Order { built: &[], plans: &plans },
                [] => WordFor::Order { built: &[], plans: &plans },
                rows => WordFor::Rows(rows),
            };
            let word = office.worded(write, &ledger, WordOn { order, typed: &typed, part, told: told.as_ref() }, &says)?;
            let new: Vec<DifferenceId> =
                word.otherwise.iter().map(|one| one.id).collect();
            company.can_ask(write, &new, self.task.as_ref())?;
            let after = Ledger::of(write)?;
            Ok(Some(WordTold::of(&word, &after, &*write, &office.reads()?)))
        })
    }
}

impl Pen<'_> {
    /// Who calls, as a reader of the owner's words.
    pub(crate) fn reads(&self) -> Result<Reader<'_>, Refusal> {
        let closed = self.build.closed_tasks().map_err(Refusal::of)?;
        Ok(Reader::member(self.office.store, self.session, closed))
    }

    /// How the differences stand with the owner that a word on `order` is held against; none where there is none, or where `daemon`
    /// does not tell.
    pub(crate) fn told(
        &self,
        order: DecisionId,
        daemon: Result<&dyn Daemon, Refusal>,
    ) -> Result<Option<DifferenceStates>, Refusal> {
        let ledger = Ledger::of(self.office.store)?;
        let held = ledger.recorded(order);
        let beside = held.map(|order| ledger.differences_beside(order));
        let ids: Vec<DifferenceId> =
            beside.into_iter().flatten().map(|one| one.id).collect();
        if ids.is_empty() {
            return Ok(None);
        }
        let told =
            daemon.and_then(|daemon| Ok(ask::<StatesRoute>(daemon, &ids, ANSWER)?));
        let told =
            told.inspect_err(|error| tracing::warn!(%error, "how the differences stand"));
        Ok(told.ok())
    }

    /// Refused where the caller does not lead the row of a finding of `ledger` that `word` answers, or where nobody is left to confirm
    /// what it says of one.
    fn answers_findings(&self, ledger: &Ledger, word: &WordGiven) -> Result<(), Refusal> {
        for id in word.answered() {
            if let Some((read, _)) = ledger.finding(id) {
                self.leads(Some(&read.row.row.task))?;
            }
        }
        let same = word.same.iter();
        let same = same.map(|one| (one.finding, Reply::Same(&one.why)));
        let met = word.met.iter();
        let met = met.map(|one| (one.finding, Reply::Met(one.difference)));
        let replies: Vec<(FindingId, Reply<'_>)> = same.chain(met).collect();
        if replies.is_empty() {
            return Ok(());
        }
        let people = People::load(self.office.store, self.build)?;
        for (id, reply) in replies {
            let Some((_, finding)) = ledger.finding(id) else {
                continue;
            };
            let said = (reply, word.by.as_str());
            if ledger
                .seconds_of(finding, said, self.office.store, &people)?
                .is_empty()
            {
                return Err(Refusal::new(format!(
                    "nobody is left to confirm that {id} {reply}: give it as a difference of its own, and {OWNER} is asked: `--otherwise \
                     \"f{}: <what comes instead>; why: <why>\"`",
                    id.number
                )));
            }
        }
        Ok(())
    }

    /// Refused where `says` says something of an order that owes no word: it would be lost.
    pub(crate) fn says_nothing(&self, says: &WordFlags) -> Result<(), Refusal> {
        match says.says().is_empty() {
            true => Ok(()),
            false => Err(Refusal::new(
                "nothing is recorded: this order owes no word, so what is said of its sentences would be lost. Leave it out here, \
                 then give it with `co decision word P-…`",
            )),
        }
    }

    /// The plans on whose rows the differences from `order` can stand; none read where it has none.
    pub(crate) fn plans(
        &self,
        ledger: &Ledger,
        order: DecisionId,
        write: &Write<'_>,
    ) -> Result<DifferencePlans, Refusal> {
        if ledger.differences(order).next().is_none() {
            return Ok(DifferencePlans::default());
        }
        let tasks = write.tasks().map_err(Refusal::of)?.tasks;
        DifferencePlans::of(
            ledger,
            &tasks,
            |id| write.plan(id),
            ledger.differences(order),
        )
    }

    /// Records `says` on what `on` names, of `ledger`. Refused where it answers a finding that is not the caller's to answer.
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
        self.answers_findings(ledger, &word)?;
        let built = match on.part {
            WordFor::Rows(_) => &[][..],
            WordFor::Order { built, .. } => built,
        };
        let words = word.with_rows(ledger, built);
        let lines: Vec<Line> = words.iter().map(WordGiven::line).collect();
        write.add_rows(&lines, "what will be otherwise than an order says")?;
        Ok(word)
    }

    /// Records the word `flags` on the decision `id`, which `write` has recorded and which owes one, and the same for each
    /// of its `rows` that came with it. Refused, with each sentence that has no place, where it is not whole.
    pub(crate) fn word_with(
        &self,
        write: &mut Write<'_>,
        id: DecisionId,
        flags: &WordFlags,
        planned: Option<PlanChange<'_>>,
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
            says.settled = vec!["1".parse().map_err(Refusal::of)?];
        } else if !says.says_otherwise() {
            return Err(Refusal::new(format!(
                "say what will be otherwise than {OWNER}'s words: `--otherwise nothing`, or once for each `--otherwise \"<number \
                 of the sentence, or feature>: <what comes instead>; why: <why>\"`"
            )));
        }
        let moment = self.moment();
        let mut built = planned.map_or_else(Vec::new, |planned| planned.rows());
        built.retain(|row| ledger.behind(row, &moment).iter().any(|one| one.id == id));
        let plans = self.plans(&ledger, id, write)?;
        let part = WordFor::Order {
            built: &built,
            plans: &plans,
        };
        let on = WordOn {
            order,
            typed: &typed,
            part,
            told: None,
        };
        let word = self.worded(write, &ledger, on, &says)?;
        let open = ledger.open_sentences(
            order,
            &typed,
            &word.places,
            // What was just said has its place, and waits for its answer there.
            |_| DifferenceStand::Settled,
        );
        let lacking = open.iter().filter(|one| !one.follows);
        let lacking: Vec<&OpenSentence<'_>> = lacking.collect();
        if !lacking.is_empty() {
            let reader = self.reads()?;
            let shown = ledger.typed_for(order, write, &reader);
            let lacking: Vec<String> = lacking
                .iter()
                .map(|one| format!("{}. {}", one.number, shown.open(one)))
                .collect();
            return Err(Refusal::new(format!(
                "nothing is recorded: these words of {OWNER} have no place. A feature builds them, `--asked <feature>=<words>`; \
                 the decision's line holds them, `--settled 1,3`; an older decision settles them, `--settled \"1,3=P-…: <its \
                 words>; fits: <why>\"`; they ask for nothing, `--no-wish 2,5-8`; they get no work, \
                 `--not-built \"4: <why>\"`; or a further decision on this message takes them, `--follows 6`.\n{}\n\nAll that \
                 {OWNER} typed there, by number:\n{}",
                lacking.join("\n"),
                ledger.numbered_for(order, write, &reader)?
            )));
        }
        let new: Vec<DifferenceId> = word.otherwise.iter().map(|one| one.id).collect();
        self.company().can_ask(write, &new, None)?;
        Ok(word)
    }
}

/// The message that calls a second person for some of these. It holds none of their texts: whoever sends it may not have them all.
enum Called<'i> {
    /// Differences that an older decision is said to settle.
    Differences(&'i [DifferenceId]),
    /// Findings of the separate reader whose answer gives no difference in their place.
    Findings(&'i [FindingId]),
}

impl fmt::Display for Called<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (ids, orders, asks, prints): (Vec<String>, BTreeSet<DecisionId>, _, _) =
            match self {
                Called::Differences(ids) => (
                    ids.iter().map(ToString::to_string).collect(),
                    ids.iter().map(|id| id.order).collect(),
                    format!(
                        "do older words of {OWNER}'s settle this, so that {OWNER} is not asked again?"
                    ),
                    "both texts in whole and the words nearest to the subject since then",
                ),
                Called::Findings(ids) => (
                    ids.iter().map(ToString::to_string).collect(),
                    ids.iter().map(|id| id.order).collect(),
                    format!(
                        "a separate reader found this, and {OWNER} is not asked: does the answer given to it hold?"
                    ),
                    "the sentence, what was found and what was answered",
                ),
            };
        let shows: Vec<String> = orders
            .iter()
            .map(|order| format!("`co decision show {order} --said`"))
            .collect();
        write!(
            f,
            "{}: {asks} Your word as the second person is missing.\n{} prints {prints}, with the command that answers \
             each.\nOnce each is answered, take this message off your list: `co msg taken <its id>`.",
            ids.join(", "),
            shows.join(" and ")
        )
    }
}

/// The differences from some orders, each put to the owner who was not asked about it yet.
pub(crate) struct PutDifferences<'p> {
    /// The store.
    pub(crate) store: &'p ReadStore,
    /// The settings.
    pub(crate) build: &'p Build,
    /// Sends a message, and says who got it.
    pub(crate) tell: &'p dyn Fn(&Outgoing) -> Result<String, Refusal>,
    /// What asks the owner, or why nobody does.
    pub(crate) daemon: Result<&'p dyn Daemon, Refusal>,
    /// An open task for the questions that have no other.
    pub(crate) task: Option<&'p TaskId>,
}

impl PutDifferences<'_> {
    /// Puts each difference from `orders` that a row still holds: a line for each, with how it stands. One that was not put says
    /// so, with the command that asks again. One that an older decision is said to settle goes to a second person in the place of
    /// the owner, by one message for all of `new`, those that the caller's word gave first; to the owner where nobody is left, where
    /// that one doubts it, and where the older decision settles it no more.
    pub(crate) fn put(
        &self,
        orders: &[DecisionId],
        new: &[DifferenceId],
    ) -> Result<String, Refusal> {
        let ledger = Ledger::of(self.store)?;
        let all = orders.iter().flat_map(|order| ledger.differences(*order));
        let all: Vec<&Difference> = all.collect();
        if all.is_empty() {
            return Ok(String::new());
        }
        let tasks = self.store.tasks()?.tasks;
        let plans = DifferencePlans::of(
            &ledger,
            &tasks,
            |id| self.store.plan(id),
            all.iter().copied(),
        )?;
        let moment = Moment::at(self.store, self.store.now().utc_day());
        let people = People::load(self.store, self.build)?;
        let ids: Vec<DifferenceId> = all.iter().map(|one| one.id).collect();
        let states = self
            .daemon()
            .and_then(|daemon| Ok(ask::<StatesRoute>(daemon, &ids, ANSWER)?));
        // Where nobody tells, no question goes through either, and a second person is called all the same.
        let states = states
            .inspect_err(|error| tracing::warn!(%error, "how the differences stand"));
        let told = states.as_ref().ok();
        let projects = OrderWords::<Ledger, ReadStore>::projects(self.build);
        let scales = Scales {
            ledger: &ledger,
            moment: &moment,
            projects: &projects,
        };
        let asking = Asking {
            ledger: &ledger,
            plans: &plans,
            task: self.task,
        };
        let mut lines = String::new();
        let mut calls: BTreeMap<String, Vec<DifferenceId>> = BTreeMap::new();
        for difference in all {
            let id = difference.id;
            let rows = ledger.touched_works(difference, &plans);
            let state = told.map_or(DifferenceState::NotAsked, |told| told.of(id));
            let asks = || match self.asks(&asking, difference, &moment) {
                Ok(question) => format!("{OWNER} is asked, {question}"),
                Err(error) => format!(
                    "{OWNER} is not asked yet: {error}. `co decision word {}` asks again",
                    id.order
                ),
            };
            let line = match scales.stand(difference, &rows, state) {
                stand if stand.goes_ahead() || stand.is_put() => stand.to_string(),
                _ if !ledger.is_needed(difference, &plans, &moment) => format!(
                    "{OWNER} is not asked, as nothing rests on it now. `co decision word {}` asks once a row does",
                    id.order
                ),
                DifferenceStand::Unconfirmed => {
                    let seconds = scales.seconds(difference, &rows, &people)?;
                    let names: Vec<&str> = seconds
                        .iter()
                        .map(|one| people.directory.label(one))
                        .collect();
                    let waits = match names.is_empty() {
                        true => format!("nobody is left to confirm it. {}", asks()),
                        false => format!(
                            "it waits for a second person, {}: `co decision confirm {id}`",
                            names.join(" or ")
                        ),
                    };
                    for second in seconds.into_iter().filter(|_| new.contains(&id)) {
                        calls.entry(second).or_default().push(id);
                    }
                    waits
                }
                _ => asks(),
            };
            lines.push_str(&format!("{id}: {line}\n"));
        }
        for (second, ids) in calls {
            lines.push_str(&self.calls(second, &Called::Differences(&ids)));
        }
        Ok(lines)
    }

    /// Calls a second person for each finding of `replied`, whose answer waits for one: a line for each, then whom a message told.
    pub(crate) fn put_findings(&self, replied: &[FindingId]) -> Result<String, Refusal> {
        if replied.is_empty() {
            return Ok(String::new());
        }
        let ledger = Ledger::of(self.store)?;
        let people = People::load(self.store, self.build)?;
        let mut lines = String::new();
        let mut calls: BTreeMap<String, Vec<FindingId>> = BTreeMap::new();
        for id in replied {
            let (Some((_, finding)), Some(said)) =
                (ledger.finding(*id), ledger.reply(*id))
            else {
                continue;
            };
            let seconds = ledger.seconds_of(finding, said, self.store, &people)?;
            let names: Vec<&str> = seconds
                .iter()
                .map(|one| people.directory.label(one))
                .collect();
            lines.push_str(&format!(
                "{id}: it waits for a second person, {}: `co decision confirm {id}`\n",
                names.join(" or ")
            ));
            for second in seconds {
                calls.entry(second).or_default().push(*id);
            }
        }
        for (second, ids) in calls {
            lines.push_str(&self.calls(second, &Called::Findings(&ids)));
        }
        Ok(lines)
    }

    /// Sends `second` the message `called`, and says how that went.
    fn calls(&self, second: String, called: &Called<'_>) -> String {
        let ask = Outgoing {
            address: second,
            text: called.to_string(),
            kind: Kind::Ask(AnsweredBy::Words),
            about: None,
        };
        match (self.tell)(&ask) {
            Ok(sent) => format!("told: {sent}\n"),
            Err(error) => format!(
                "not told: {}: {error}. `co next` of theirs lists it\n",
                ask.address
            ),
        }
    }

    fn asks(
        &self,
        asking: &Asking<'_>,
        difference: &Difference,
        moment: &Moment<'_, impl Tasks + ?Sized>,
    ) -> Result<String, Refusal> {
        asking.check(slice::from_ref(difference), moment)?;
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
