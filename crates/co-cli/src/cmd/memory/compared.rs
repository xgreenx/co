//! The reading of a plan's row against the owner's words that the daemon begins by itself.

use co_core::{
    At,
    DecisionId,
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
    unread::ComparesRows,
};

use super::own::OwnReader;
use crate::Company;

/// How often one row is tried before it goes on without a reading.
const TRIES: usize = 2;

/// A row that is held against an order.
struct Comparing<'c> {
    company: &'c Company<'c>,
    config: &'c ReaderToml,
    /// The most one try may cost.
    dollars: f64,
}

impl Comparing<'_> {
    /// What the model says of `ordered`, its price counted by `co usage`.
    fn asked(
        &self,
        ordered: &Ordered,
    ) -> Result<(Vec<Claim>, f64), (String, Option<f64>)> {
        let free = |why: Refusal| (why.to_string(), Some(0.0));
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
            Err(error) => Err((error.to_string(), ReadError::dollars(&error))),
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

    /// What a session says of `ordered`, or why the last of its tries gave no answer.
    fn claims(
        &self,
        company: &Company<'_>,
        ordered: Result<&Ordered, Refusal>,
    ) -> Result<Vec<Claim>, String> {
        let ordered = ordered.map_err(|why| why.to_string())?;
        let config = match self.settings() {
            Ok(config) => config,
            Err(Reading::Stopped(why)) => return Err(why),
            Err(_) => return Err("the settings have no reader".to_owned()),
        };
        let Some(OrderToml { dollars, .. }) = config.order else {
            return Err("the settings have no reader".to_owned());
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
                Err((why, dollars)) => (Reading::Failed(why), dollars),
            });
            if let Some(claims) = claims {
                return Ok(claims);
            }
            why = match reading {
                Reading::Failed(why) | Reading::Stopped(why) | Reading::Done(why) => why,
                Reading::Spent => {
                    return Err(
                        "the readings of the day cost all that they may".to_owned()
                    );
                }
                Reading::Off => return Err("the settings pay for no reading".to_owned()),
            };
        }
        Err(why)
    }
}

impl ComparesRows for OwnReader {
    fn compare(&self, row: &Subtask, id: DecisionId) -> Result<(), Refusal> {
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
            let typed = ledger.typed(order, write)?;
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
        })
    }
}
