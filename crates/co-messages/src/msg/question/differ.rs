//! The question whether something may be done otherwise than an order of the owner's says: the words that it is from, what
//! comes instead, why, a yes and a no. The ledger holds all of it, so nobody asks of the owner what no word on the order says.

use std::collections::BTreeSet;

use co_core::{
    DifferenceId,
    QuestionId,
    Refusal,
    TooLong,
    WATCHER,
    company::OWNER,
    details::{
        Choice,
        Draft,
        His,
    },
};
use co_ledger::decisions::{
    Difference,
    DifferencePlans,
    DifferenceStates,
    Hold,
    Ledger,
    Moment,
    Reader,
};
use co_store::{
    raised::TaskQuestions,
    roster::Session,
    stamp::UtcDay as _,
    task::Tasks,
};

use super::{
    Closing,
    Ended,
    How,
    Open,
    QuestionError,
    Questioning,
    owner::Apart,
};
use crate::{
    answer::{
        self,
        Answer,
    },
    messages::{
        WatcherNotice,
        record::{
            MessageId,
            Wake,
        },
    },
    question::{
        About,
        Asking,
        Differ,
        DifferRoute,
        StatesRoute,
    },
};

impl Differ {
    /// Refused where no question about `about` can put `difference` of `ledger`, as it stands at `moment`, to the owner: where the words that it is from, those
    /// of an older decision or what comes instead are too long for one.
    pub fn check(
        about: About,
        difference: &Difference,
        (ledger, moment): (&Ledger, &Moment<'_, impl Tasks + ?Sized>),
    ) -> Result<(), Refusal> {
        Differ::asking(about, difference, (ledger, moment))?.whole()
    }

    fn asking(
        about: About,
        difference: &Difference,
        (ledger, moment): (&Ledger, &Moment<'_, impl Tasks + ?Sized>),
    ) -> Result<Asking, Refusal> {
        let (id, instead) = (difference.id, &difference.instead);
        let words = ledger.words_behind(difference).unwrap_or_default();
        // A doubt whether an older decision holds here too is a question about that one, while it holds at all.
        let older = difference.by.as_ref().and_then(|before| {
            let older = ledger.recorded(before.decision)?;
            let holds = ledger.hold(older, moment) == Hold::Holds;
            holds.then(|| (older.said.day(), before))
        });
        let said = match older {
            None => format!("You said: “{}”", words.trim()),
            Some((day, before)) => format!(
                "You said: “{}” On {day} you had said: “{}”",
                words.trim(),
                before.words.trim()
            ),
        };
        TooLong::check(&said).map_err(|_| {
            let newer = TooLong::check(&format!("You said: “{}”", words.trim()));
            match older.filter(|_| newer.is_ok()) {
                Some((_, before)) => Refusal::new(format!(
                    "the words of {} behind {id} are too long for one question beside the newer ones, and co cuts none of them: \
                     quote a shorter part of them",
                    before.decision
                )),
                None => Refusal::new(format!(
                    "the owner's words that {id} is from are too long for one question, and co cuts none of them: say it on the \
                     number of a sentence, and where that is too long by itself, ask for its part as a feature's words"
                )),
            }
        })?;
        let proposed = instead.proposed.trim().trim_end_matches('.');
        let (what, yes, no) = match (difference.not_built, older) {
            (true, Some((day, _))) => (
                format!("Does what you said on {day} settle this here too ({id})?"),
                "yes: it gets no work of its own.".to_owned(),
                "no: it gets work.",
            ),
            (false, Some((day, _))) => (
                format!(
                    "Does what you said on {day} hold here too ({id}), so: {proposed}?"
                ),
                format!("yes: it is done as {id} says."),
                "no: it is done as you said now.",
            ),
            (true, None) => (
                format!("May this wish of yours stay without work ({id})?"),
                "yes: it gets no work.".to_owned(),
                "no: it gets work.",
            ),
            (false, None) => (
                format!("May it be done otherwise than you said ({id}), so: {proposed}?"),
                // The answer is read by more members than the question.
                format!("yes: it is done as {id} says."),
                "no: it is done as you said.",
            ),
        };
        let choices: Vec<Choice> = vec![yes.parse()?, no.parse()?];
        Ok(Asking {
            about,
            what,
            why: said,
            recommend: choices.first().map(|choice| choice.say.clone()),
            choices,
            because: Some(instead.why.trim().to_owned()),
            topic: None,
            kept_by: None,
            needs: Vec::new(),
            told: Vec::new(),
            owner: Some(Box::new(Draft {
                step: Some("Nothing of it is built yet.".to_owned()),
                by: Some("before the work on it begins".to_owned()),
                undo: Some("A later word of yours changes it again.".to_owned()),
                ..Draft::default()
            })),
            unlike: Vec::new(),
            blocks: false,
        })
    }
}

impl Answer<DifferRoute> for Questioning {
    /// Asks the owner as the caller, beside whatever the list holds; a question about the difference that is out, open or
    /// answered, is not asked twice.
    fn answer(
        &self,
        by: &answer::Asking,
        Differ { difference, about }: Differ,
    ) -> Result<QuestionId, Refusal> {
        let (out, listed) = self.sending.room.read(|mailroom| {
            let listed: Vec<u32> = mailroom.awaited_items().map(|item| item.n).collect();
            (mailroom.questions().about_difference(difference), listed)
        });
        if let Some(out) = out {
            return Ok(out);
        }
        let scene = self.scene(&about.task)?;
        if !scene.task.open() {
            return Err(QuestionError::Closed(about.task).into());
        }
        let ledger = Ledger::of(&*self.store)?;
        let found = ledger.difference(difference);
        let Some(held) = found.filter(|held| ledger.words_behind(held).is_some()) else {
            return Err(Refusal::new(format!(
                "nobody gave a difference {difference}"
            )));
        };
        let moment = Moment::at(&*self.store, self.sending.clock.now().utc_day());
        let ask = Differ::asking(about, held, (&ledger, &moment))?;
        self.sending.check(&ask.texts())?;
        ask.whole()?;
        let ask = Asking {
            unlike: listed,
            ..ask
        };
        let his = Some(His::Decision(difference.order));
        let placed = self.straight_about(
            by,
            &scene,
            ask,
            Apart {
                his,
                difference: Some(difference),
            },
        )?;
        Ok(placed.id)
    }
}

impl Answer<StatesRoute> for Questioning {
    /// How each difference stands, whatever the caller may read: none of its words is told.
    fn answer(
        &self,
        _: &answer::Asking,
        asked: Vec<DifferenceId>,
    ) -> Result<DifferenceStates, Refusal> {
        Ok(self.sending.room.read(|mailroom| {
            let questions = mailroom.questions();
            asked
                .into_iter()
                .map(|difference| (difference, questions.stands(difference)))
                .collect()
        }))
    }
}

impl Questioning {
    /// The open questions about differences.
    fn on_differences(&self) -> Vec<(Open, DifferenceId)> {
        self.sending.room.read(|mailroom| {
            let open = mailroom.questions().open();
            open.filter_map(|open| Some((open.clone(), open.question.difference?)))
                .collect()
        })
    }

    /// `told`, where each question about a difference, and its answer, shows its words only to a `caller` who may read those of
    /// the order that it is from.
    pub(crate) fn without_orders(
        &self,
        told: TaskQuestions,
        caller: &Session,
    ) -> Result<TaskQuestions, Refusal> {
        let asked: Vec<(DifferenceId, QuestionId)> = self.sending.room.read(|mailroom| {
            let all = mailroom.questions().on_differences();
            all.filter(|(_, question)| told.holds(*question)).collect()
        });
        if asked.is_empty() {
            return Ok(told);
        }
        let ledger = self.ledger.read().map_err(Refusal::of)?.ledger;
        let reader = Reader::member(&self.store, caller, self.build.closed_tasks()?);
        let differences = asked.iter().map(|(difference, _)| *difference);
        let hidden = ledger.hidden_from(differences, &*self.store, &reader);
        let asked = asked.iter().filter(|(one, _)| hidden.contains(one));
        Ok(asked.fold(told, |told, (_, question)| {
            told.without_text(*question, &format!("a question to {OWNER} is open"))
        }))
    }

    /// Takes each open question off the owner's list whose difference no row holds any more.
    pub(crate) fn end_unneeded(&self) {
        let open = self.on_differences();
        if open.is_empty() {
            return;
        }
        let ended = || {
            let ledger = Ledger::of(&*self.store)?;
            let held = open.iter().filter_map(|(open, difference)| {
                Some((open, ledger.difference(*difference)?))
            });
            let held: Vec<_> = held.collect();
            let tasks = self.store.tasks().map_err(Refusal::of)?.tasks;
            let plans = DifferencePlans::of(
                &ledger,
                &tasks,
                |id| self.store.plan(id),
                held.iter().map(|(_, one)| *one),
            )?;
            let moment = Moment::at(&*self.store, self.sending.clock.now().utc_day());
            for (open, difference) in held {
                if ledger.is_needed(difference, &plans, &moment) {
                    continue;
                }
                if let Err(error) = self.ends_unneeded(open, difference) {
                    tracing::warn!(question = %open.question.id, %error, "a question that nobody needs stays on the owner's list");
                }
            }
            Ok::<_, Refusal>(())
        };
        if let Err(error) = ended() {
            tracing::warn!(%error, "questions about differences that no row holds stay on the owner's list");
        }
    }

    fn ends_unneeded(&self, open: &Open, difference: &Difference) -> Result<(), Refusal> {
        let question = &open.question;
        let scene = self.scene(&question.about.task)?;
        let asker = scene.directory().heir(&question.asker).to_owned();
        let mut to: BTreeSet<String> = self.joined(&scene, open).into_iter().collect();
        to.insert(asker);
        let at = self.now();
        let notice = WatcherNotice {
            address: scene.directory().label(&question.asker).to_owned(),
            to: self.reachable(&scene, to.into_iter().collect()),
            text: format!(
                "{} is off {OWNER}'s list, without an answer: nothing is done by {} any more.",
                question.id, difference.id
            ),
            at,
            wake: Wake::Ride,
        };
        let ended = Ended {
            id: question.id,
            by: WATCHER.to_owned(),
            at,
            how: How::TakenBack,
            item: None,
        };
        let closing = Closing {
            ended,
            joined: None,
        };
        self.end(&scene, open, closing, [notice.sent(MessageId::DAEMON)])
            .map(drop)
    }
}
