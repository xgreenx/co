//! The reading of a plan's row against the owner's words that the daemon begins by itself.

use co_core::{
    At,
    DecisionId,
    OneLine as _,
    Refusal,
    System,
    SystemClock,
    WATCHER,
};
use co_ledger::decisions::{
    Claim,
    HeldRow,
    Ledger,
    OrderToml,
    Reader,
    RowText,
};
use co_reader::{
    Ordered,
    PlainCall,
    ReadError,
    ReaderToml,
};
use co_store::{
    order::Subtask,
    roster::Session,
    task::Tasks as _,
};
use co_usage::{
    JobSpend,
    Tokens,
};
use co_watch::{
    unjudged::Reading,
    unread::{
        ComparesRows,
        RowReading,
    },
};

use super::own::OwnReader;
use crate::Company;

/// How often one row is tried before it goes on without a reading.
const TRIES: usize = 2;

/// Why a reader claims nothing of a row.
enum Unclaimed {
    /// Each try ended without an answer, or there is nothing to show it: the row goes on without one.
    Failed(String),
    /// No try of any row can be made for now.
    NoneBegins(String),
}

/// A row that is held against an order.
struct Comparing<'c> {
    company: &'c Company<'c>,
    config: &'c ReaderToml,
    /// The most one try may cost.
    dollars: f64,
}

impl Comparing<'_> {
    /// What the model says of `ordered`, its price counted by `co usage`; else what came of the try, and what it cost where anybody
    /// knows.
    fn asked(
        &self,
        ordered: &Ordered,
    ) -> Result<(Vec<Claim>, f64), (Reading, Option<f64>)> {
        let free = |why: Refusal| (Reading::Stopped(why.to_string()), Some(0.0));
        let home = self.company.home().map_err(free)?;
        let call = PlainCall {
            runner: &System::default(),
            program: home.claude(),
            model: &self.config.model,
            dollars: self.dollars,
            env: self.company.env().clone(),
            folder: home.path().to_owned(),
        };
        let read = call.compare(ordered);
        let spent: Option<&Tokens> = match &read {
            Ok((_, spent)) => Some(spent),
            Err(error) => error.spent(),
        };
        if let Some(tokens) = spent {
            let job = JobSpend {
                at: self.company.now(),
                model: self.config.model.clone(),
                tokens: tokens.clone(),
                searches: 0,
            };
            if let Err(error) = self.company.add_job(&job) {
                tracing::warn!(%error, "`co usage` does not count the reading of a row");
            }
        }
        match read {
            Ok((claims, spent)) => Ok((claims, spent.usd)),
            Err(error) => {
                let why = error.to_string();
                let reading = match error.stops_all() {
                    true => Reading::Stopped(why),
                    false => Reading::Failed(why),
                };
                Err((reading, ReadError::dollars(&error)))
            }
        }
    }
}

impl OwnReader {
    /// What the model is shown of `row` and the order `id`, nothing that the members of the row's task may not read among it.
    fn ordered(
        &self,
        ledger: &Ledger,
        id: DecisionId,
        row: &RowText,
    ) -> Result<Ordered, Refusal> {
        let store = &*self.store;
        let order = ledger
            .recorded(id)
            .ok_or_else(|| Refusal::new(format!("{id} is no decision of the ledger")))?;
        let closed = self.build.closed_tasks().map_err(Refusal::of)?;
        let members = Reader::members(&row.row.task, closed);
        let typed = ledger.typed(order, store)?;
        let words = ledger.typed_for(order, store, &members).shown(&typed);
        let texts = ledger.texts(order, store, &members);
        if texts.kept_by.is_some() && words != typed.one_line() {
            return Err(Refusal::new(format!(
                "the members of the row's task may not read the words of {id}"
            )));
        }
        let holds_more = texts.kept_by.is_none() && texts.text != typed;
        Ok(Ordered {
            words,
            message: holds_more.then_some(texts.text),
            asked: texts.question,
            settles: members.reads(&order.settles, &[]).unwrap_or_default(),
            what: row.what.clone(),
            gives: row.gives.clone(),
        })
    }

    /// What a session says of `ordered`, or why there is no answer: that of the last of its tries.
    fn claims(
        &self,
        company: &Company<'_>,
        ordered: Result<&Ordered, Refusal>,
    ) -> Result<Vec<Claim>, Unclaimed> {
        let ordered = ordered.map_err(|why| Unclaimed::Failed(why.to_string()))?;
        let none = || Unclaimed::NoneBegins("build/reader.toml asks for none".to_owned());
        let config = self.settings().map_err(|reading| match reading {
            Reading::Stopped(why) => Unclaimed::NoneBegins(why),
            _ => none(),
        })?;
        let Some(OrderToml { dollars, .. }) = config.order else {
            return Err(none());
        };
        let comparing = Comparing {
            company,
            config: &config,
            dollars,
        };
        let mut why = String::new();
        for _ in 0..TRIES {
            let mut claims = None;
            let reading = self.paid(&config, dollars, company.now(), || match comparing
                .asked(ordered)
            {
                Ok((found, dollars)) => {
                    claims = Some(found);
                    (Reading::Done(String::new()), Some(dollars))
                }
                Err(ended) => ended,
            });
            if let Some(claims) = claims {
                return Ok(claims);
            }
            why = match reading {
                Reading::Failed(why) | Reading::Done(why) => why,
                Reading::Stopped(why) => return Err(Unclaimed::NoneBegins(why)),
                Reading::Spent => {
                    return Err(Unclaimed::NoneBegins(
                        "the readings of the day cost all that `dollars_a_day` in build/reader.toml allows, and the next day begins at \
                         midnight UTC"
                            .to_owned(),
                    ));
                }
                Reading::Off => {
                    return Err(Unclaimed::NoneBegins(
                        "`dollars_a_day` is missing in build/reader.toml".to_owned(),
                    ));
                }
            };
        }
        Err(Unclaimed::Failed(why))
    }
}

impl ComparesRows for OwnReader {
    fn compare(&self, row: &Subtask, id: DecisionId) -> Result<RowReading, Refusal> {
        let seat = Session {
            id: WATCHER.to_owned(),
            claude: None,
        };
        let company = Company::new(&self.env, self.build.clone(), SystemClock)
            .in_chat(seat, "/".into());
        let approvals = &company.config()?.approvals;
        let ledger = Ledger::of(&*self.store)?;
        let plan = self.store.plan(row.task.as_str()).map_err(Refusal::of)?;
        let found = plan.one_row(&row.row).map_err(Refusal::of)?;
        let text = RowText::of(&row.task, &found);
        let ordered = self.ordered(&ledger, id, &text);
        let claims = self.claims(&company, ordered.as_ref().map_err(Clone::clone));
        let claims = match claims {
            Ok(claims) => Ok(claims),
            Err(Unclaimed::Failed(why)) => Err(why),
            Err(Unclaimed::NoneBegins(why)) => return Ok(RowReading::NoneBegins(why)),
        };
        self.store.write(|write| {
            let ledger = Ledger::of(write)?;
            let plan = write.plan(row.task.as_str())?;
            let now = plan.one_row(&row.row).ok();
            let is_same = now.is_some_and(|now| RowText::of(&row.task, &now) == text);
            // A row that changed meanwhile is read as it is now, in its turn.
            if !is_same || ledger.reading(id, &text).is_some() {
                return Ok(());
            }
            let order = ledger.recorded(id).ok_or_else(|| {
                Refusal::new(format!("{id} is no decision of the ledger"))
            })?;
            // Where nobody claims anything, the words may not read either.
            let typed = match &claims {
                Ok(_) => ledger.typed(order, write)?,
                Err(_) => String::new(),
            };
            let held = HeldRow {
                order,
                typed: &typed,
                row: text.clone(),
                claims: claims.as_deref().map_err(Clone::clone),
                at: At::from(company.now()),
            };
            let read = ledger.compared(held, approvals);
            write.add_rows(&[read.line()], "a row held against an order")?;
            Ok::<_, Refusal>(())
        })?;
        Ok(RowReading::Done)
    }
}
