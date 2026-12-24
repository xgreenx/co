//! A question that the owner has: the item that asks it, the word or the decision that answers it, and the decision
//! that the word becomes.

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex, PoisonError};

use co_core::company::{OWNER, OWNER_WORD};
use co_core::details::{Belongs, Choice, Details, Draft, His, Hold, Say};
use co_core::{At, DecisionId, MANAGER, QuestionId, Refusal};
use co_ledger::decisions::{self, Ledger, Level, Moment, Over, Reach, RowName};
use jiff::tz::TimeZone;
use jiff::{SignedDuration, Timestamp};

use super::{By, Given, QuestionError, Questioning, Scene, Settled};
use crate::answer;
use crate::messages::WatcherNotice;
use crate::messages::mailroom::Mailroom;
use crate::messages::questions::{Asked, Decided, How, Open, PutToOwner, Question, Undecided};
use crate::messages::record::{Awaited, Record, Sent, Wake};
use crate::question::{About, Answered, Asking, Placed, Whom};
use crate::word::{Said, Word, Words};

/// How long an answer of the owner's may stay without its decision before the managers hear of it.
const UNDECIDED: SignedDuration = SignedDuration::from_mins(10);

/// Puts the owner's answers on record.
pub trait Decides: Send + Sync {
    /// The decision that stands on the word of `answer`: the one there is, or a new one.
    fn decide(&self, answer: &OwnersAnswer<'_>) -> Result<DecisionId, Refusal>;
}

/// An answer of the owner's to a question, as it goes on record.
#[derive(Clone, Copy, Debug)]
pub struct OwnersAnswer<'a> {
    /// What the question was asked for.
    pub about: &'a About,
    /// The line it settles.
    pub settles: &'a str,
    /// The decision it replaces, which was in force when the question was asked.
    pub replaces: Option<DecisionId>,
    /// The word.
    pub said: &'a Said,
}

/// What puts the owner's answers on record, and which of them had no decision for so long that the managers heard of
/// it.
pub struct Deciding {
    decides: Arc<dyn Decides>,
    told: Mutex<BTreeSet<QuestionId>>,
}

impl Deciding {
    /// The decisions that `decides` makes.
    pub fn by(decides: Arc<dyn Decides>) -> Deciding {
        Deciding {
            decides,
            told: Mutex::default(),
        }
    }
}

/// What a manager gives a question on its way to the owner.
pub(super) struct ToOwner {
    pub(super) advice: String,
    pub(super) details: Draft,
    pub(super) recommend: Option<Say>,
}

/// `text` on one line.
fn on_a_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

impl Question {
    /// What stands still until its answer: its row or its asker, and who else it holds up.
    fn holds(&self, scene: &Scene) -> Result<Vec<Hold>, Refusal> {
        let row = |row: &RowName| Hold::Row {
            task: self.about.task.clone(),
            row: row.to_string(),
        };
        let mut holds = match &self.about.row {
            Some(name) => vec![row(name)],
            None => {
                let asker = scene.directory().heir(&self.asker).to_owned();
                scene.names(&[asker])?.into_iter().map(Hold::Member).collect()
            }
        };
        let others = self.needs.iter().filter_map(|whom| match whom {
            Whom::Member(name) => Some(Hold::Member(name.clone())),
            Whom::Row(name) => Some(row(name)),
            Whom::Role(_) => None,
        });
        for other in others {
            if !holds.contains(&other) {
                holds.push(other);
            }
        }
        Ok(holds)
    }

    /// `given`, with what the question itself says where it says nothing.
    fn details(&self, scene: &Scene, given: Draft, advice: &str) -> Result<Draft, Refusal> {
        let holds = match given.holds {
            Some(given) => given,
            None => self.holds(scene)?,
        };
        let choices = (!self.choices.is_empty()).then(|| self.choices.clone());
        Ok(Draft {
            task: given.task.or_else(|| Some(Belongs::Task(self.about.task.clone()))),
            step: given.step,
            why: given.why.or_else(|| Some(on_a_line(&self.why))),
            act: given.act.or_else(|| Some(vec!["Press your answer".to_owned()])),
            because: given.because.or_else(|| Some(on_a_line(advice))),
            choices: given.choices.or(choices),
            takes: given.takes.or_else(|| Some("one press".to_owned())),
            by: given.by,
            undo: given.undo,
            holds: Some(holds),
        })
    }
}

/// What the owner's list needs of a question, whole.
struct Listing {
    advice: String,
    details: Details,
    recommend: Say,
    /// The items it holds up.
    held: Vec<u32>,
}

impl Listing {
    /// The records that put `question` on the owner's list, and its item's number.
    fn records(
        self,
        mailroom: &Mailroom,
        question: &Question,
        by: &answer::Asking,
        at: At,
    ) -> Result<(Vec<Record>, u32), Refusal> {
        mailroom.listed(self.held)?;
        let n = mailroom.next_item();
        let item = Awaited {
            n,
            by: by.member.to_string(),
            at,
            what: question.what.clone(),
            recommend: self.recommend,
            link: None,
            run: None,
            details: Some(self.details),
            button: None,
        };
        let put = PutToOwner {
            id: question.id,
            by: by.member.to_string(),
            at,
            item: n,
            advice: self.advice,
        };
        Ok((vec![Record::from(item), Record::QuestionPutToOwner(put)], n))
    }
}

impl Placed {
    /// Of the question `id`, which `item` of the owner's list asks.
    fn with_the_owner(id: QuestionId, item: u32) -> Placed {
        Placed {
            id,
            to: OWNER_WORD.to_owned(),
            members: Vec::new(),
            item: Some(item),
        }
    }
}

impl Questioning {
    /// Puts `open` on the owner's list for a manager, in the write that takes it from the members.
    pub(super) fn to_owner(
        &self,
        by: &answer::Asking,
        scene: &Scene,
        open: &Open,
        put: ToOwner,
    ) -> Result<Answered, Refusal> {
        let at = self.now();
        let listing = self.listing(scene, &open.question, put)?;
        let item = self.log(open, scene.directory(), |mailroom| {
            listing.records(mailroom, &open.question, by, at)
        })?;
        Ok(Answered::Passed(Placed::with_the_owner(open.question.id, item)))
    }

    /// Asks a question that is the owner's to answer, by `his` where something else than its answers or its asker makes
    /// it so: it goes on the owner's list in the write that asks it, and the managers read so at their next turn.
    pub(super) fn straight(
        &self,
        by: &answer::Asking,
        scene: &Scene,
        ask: Asking,
        his: Option<His>,
    ) -> Result<Placed, Refusal> {
        let put = ToOwner {
            advice: ask.because.clone().unwrap_or_default(),
            details: ask.owner.as_deref().cloned().unwrap_or_default(),
            recommend: None,
        };
        let at = self.now();
        let me = by.member.as_str();
        let question = ask.asked(QuestionId::after(0), me, at);
        let mut listing = self.listing(scene, &question, put)?;
        listing.details.his = his;
        let mut others = scene.holding(MANAGER);
        others.retain(|manager| manager != me);
        let others = self.reachable(scene, others);
        self.append(|mailroom| {
            let question = Question {
                id: mailroom.questions().next(),
                ..question
            };
            let Question { id, about, what, .. } = &question;
            let line = format!(
                "{id}, a question of {about}, is on {OWNER}'s list: {what} `co answer {id} --take-back` takes it off."
            );
            let carrying = Sent {
                id: mailroom.next_id(),
                to: others,
                notice: true,
                wake: Some(Wake::Ride),
                ..self.message(by.into(), MANAGER, line, at)
            };
            let (listed, item) = listing.records(mailroom, &question, by, at)?;
            let placed = Placed::with_the_owner(question.id, item);
            let asked = Asked {
                question,
                to: MANAGER.to_owned(),
                ask: carrying.id,
            };
            let asked = [Record::QuestionAsked(asked), Record::Sent(carrying)];
            Ok((asked.into_iter().chain(listed).collect(), placed))
        })
    }

    /// `question` with what `put` gives it, checked as an item of the owner's list.
    fn listing(&self, scene: &Scene, question: &Question, put: ToOwner) -> Result<Listing, Refusal> {
        let ToOwner {
            advice,
            details,
            recommend,
        } = put;
        self.sending.check(&advice)?;
        let recommend = recommend
            .or_else(|| question.recommend.clone())
            .ok_or_else(|| Refusal::new("the owner needs the answer you recommend: `--recommend`"))?;
        let details = question.details(scene, details, &advice)?;
        self.sending.sentence(&question.what)?;
        self.sending.recordable(&details)?;
        self.replaceable(details.choices.iter().flatten(), &question.about)?;
        let held = details.held_items().collect();
        Ok(Listing {
            advice,
            held,
            details: details.over(None, &recommend)?,
            recommend,
        })
    }

    /// Refused unless each decision that one of `choices` replaces is in force and reaches no further than the answer
    /// to a question about `about`: one that did would end for others too.
    pub(super) fn replaceable<'c>(
        &self,
        choices: impl IntoIterator<Item = &'c Choice>,
        about: &About,
    ) -> Result<(), Refusal> {
        let mut replaced = choices.into_iter().filter_map(|choice| choice.replaces).peekable();
        if replaced.peek().is_none() {
            return Ok(());
        }
        let ledger = Ledger::of(&*self.store).map_err(|e| Refusal::new(e.to_string()))?;
        let today = self.sending.clock.now().to_zoned(TimeZone::UTC).date();
        let moment = Moment::at(&*self.store, today);
        replaced.try_for_each(|id| {
            let refused = |why: String| Err(QuestionError::NotReplaced { id, why }.into());
            let Some(older) = ledger.recorded(id) else {
                return refused("nobody recorded it".to_owned());
            };
            let rows = match older.reach.as_ref().map(Reach::level) {
                Some(Level::Task { rows, .. }) => rows.as_slice(),
                _ => &[],
            };
            let within = match &about.row {
                Some(row) => !rows.is_empty() && rows.iter().all(|other| other == row),
                None => true,
            };
            if older.reaches_only() != Some(about.task.as_str()) || !within {
                return refused(format!("it holds for more than {about}, where the answer holds"));
            }
            match ledger.hold(older, &moment) {
                decisions::Hold::Holds => Ok(()),
                _ => refused("it does not hold any more".to_owned()),
            }
        })
    }

    /// Ends the question whose item `said` answers, with the messages that `told` makes of a text; false for a word
    /// that answers none.
    pub(crate) fn answered(&self, said: &Said, told: impl FnOnce(&str) -> String) -> Result<bool, Refusal> {
        let Some(Word::Answer { item: n, mark, text }) = &said.word else {
            return Ok(false);
        };
        let asked = self.sending.room.read(|mailroom| {
            let open = mailroom.questions().on_item(*n)?.clone();
            Some((open, mailroom.items().find(|item| item.n == *n)?))
        });
        let Some((open, item)) = asked else {
            return Ok(false);
        };
        let scene = self.scene(&open.question.about.task)?;
        // Written anew since the owner answered, the item no longer says what they read; their sentence does.
        let read = item.mark().is_ok_and(|stands| stands == *mark);
        let choices = item.details.map(|details| details.choices).unwrap_or_default();
        let settled = Settled::of(&choices, text);
        let settles = said.typed().map(|typed| match settled.then {
            _ if !read => on_a_line(&said.sentence),
            Some(then) => then.to_owned(),
            None => format!("{} {OWNER}: {}", item.what, typed.lines().next().unwrap_or_default()),
        });
        let text = match said.typed() {
            Some(_) if read => settled.to_string(),
            _ => said.sentence.clone(),
        };
        let word = said.id.to_string();
        let by = By {
            sender: &word,
            name: OWNER_WORD,
        };
        let given = Given {
            said: told(&text),
            struck: &[],
            listed: read.then_some(item.what),
            how: How::Owner {
                word: said.id,
                settles,
                replaces: settled.replaces.filter(|_| read && said.typed().is_some()),
            },
        };
        self.settle(by, &scene, &open, given).map(|_| true)
    }

    /// The session of who asked the open question that item `n` asks.
    pub(crate) fn asker(&self, n: u32) -> Result<Option<String>, Refusal> {
        let asker = self
            .sending
            .room
            .read(|mailroom| Some(mailroom.questions().on_item(n)?.question.asker.clone()));
        let Some(asker) = asker else {
            return Ok(None);
        };
        Ok(Some(self.sending.staff.reach()?.directory.heir(&asker).to_owned()))
    }

    /// Ends `open` with `decision`, which the owner took elsewhere since it was asked.
    pub(super) fn decision(
        &self,
        by: &answer::Asking,
        scene: &Scene,
        open: &Open,
        decision: DecisionId,
    ) -> Result<Answered, Refusal> {
        let question = &open.question;
        let refused = |why: String| QuestionError::NoAnswer {
            decision,
            id: question.id,
            why,
        };
        let ledger = Ledger::of(&*self.store).map_err(|e| Refusal::new(e.to_string()))?;
        let taken = ledger
            .recorded(decision)
            .ok_or_else(|| refused("nobody recorded it".to_owned()))?;
        // The ledger keeps the minute it was said in, not the second.
        let asked = Timestamp::from(question.at).saturating_sub(SignedDuration::from_mins(1));
        let asked = asked.unwrap_or(question.at.into());
        let now = self.sending.clock.now();
        if !taken.said.between(asked, now) {
            return Err(refused(format!("{OWNER} said it before the question was asked")).into());
        }
        let task = question.about.task.as_str();
        if let Some(other) = taken.reaches_only().filter(|only| *only != task) {
            return Err(refused(format!("it holds for {other} alone")).into());
        }
        let today = now.to_zoned(TimeZone::UTC).date();
        match ledger.hold(taken, &Moment::at(&*self.store, today)) {
            decisions::Hold::Holds | decisions::Hold::Over(Over::Used) => {}
            decisions::Hold::Over(_) | decisions::Hold::Unsorted => {
                return Err(refused("it does not hold".to_owned()).into());
            }
        }
        let listed = self.sending.room.read(|mailroom| {
            let item = mailroom.awaited_items().find(|item| Some(item.n) == open.item)?;
            Some(item.what.clone())
        });
        let given = Given {
            said: format!("{decision}, {}", taken.settles),
            struck: &[],
            listed,
            how: How::Decision { decision },
        };
        self.settle(by.into(), scene, open, given)
    }

    /// Puts each answer of the owner's among `words` that is no decision yet on record as one. One that fails is tried
    /// again with the next call, and the managers hear of one that fails for too long.
    pub(crate) fn decide(&self, words: &Words) {
        let undecided: Vec<Undecided> = self
            .sending
            .room
            .read(|mailroom| mailroom.questions().undecided().cloned().collect());
        for one in undecided {
            let Err(error) = self.decide_one(&one, words) else {
                continue;
            };
            tracing::error!(question = %one.id, word = %one.word, %error, "an answer of the owner's is no decision yet");
            let since = self.sending.clock.now().duration_since(one.at.into());
            if since >= UNDECIDED
                && let Err(error) = self.tell_undecided(&one, &error)
            {
                tracing::error!(question = %one.id, %error, "the managers did not hear that it is none");
            }
        }
    }

    fn decide_one(&self, one: &Undecided, words: &Words) -> Result<(), Refusal> {
        let said = words.get(one.word).map_err(|e| Refusal::new(e.to_string()))?;
        let decision = self.deciding.decides.decide(&OwnersAnswer {
            about: &one.about,
            settles: &one.settles,
            replaces: one.replaces,
            said: &said,
        })?;
        let decided = Decided {
            id: one.id,
            decision,
            at: self.now(),
        };
        // Two calls may have read the same answer undecided.
        self.append(|mailroom| {
            let waits = mailroom.questions().undecided().any(|other| other.id == one.id);
            let records = waits.then_some(Record::QuestionDecided(decided)).into_iter().collect();
            Ok((records, ()))
        })
    }

    /// Tells the managers once that `one` became no decision, for `why`.
    fn tell_undecided(&self, one: &Undecided, why: &Refusal) -> Result<(), Refusal> {
        let mut told = self.deciding.told.lock().unwrap_or_else(PoisonError::into_inner);
        if told.contains(&one.id) {
            return Ok(());
        }
        let Undecided { id, word, .. } = one;
        let notice = WatcherNotice {
            address: MANAGER.to_owned(),
            to: self.sending.staff.reach()?.directory.resolve(MANAGER)?,
            text: format!(
                "{OWNER} answered {id} with {word}, and its decision does not record: {why}. co tries again each minute; `co decision add --word {word}` records it by hand."
            ),
            at: self.now(),
            wake: Wake::Now,
        };
        self.append(|mailroom| Ok((vec![Record::Sent(notice.sent(mailroom.next_id()))], ())))?;
        told.insert(*id);
        Ok(())
    }
}
