//! A question that the owner has: the item that asks it, the word or the decision that answers it, and the decision
//! that the word becomes.

use std::{
    collections::BTreeSet,
    fmt,
    sync::{
        Arc,
        Mutex,
    },
};

use co_core::{
    At,
    CompanySession,
    DecisionId,
    DifferenceId,
    MANAGER,
    OneLine as _,
    QuestionId,
    Refusal,
    Whole as _,
    WordId,
    company::{
        OWNER,
        OWNER_WORD,
    },
    details::{
        Belongs,
        Choice,
        Details,
        Draft,
        His,
        Hold,
        Say,
    },
};
use co_ledger::decisions::{
    self,
    Ledger,
    Level,
    Moment,
    Over,
    Reach,
    RowName,
};
use co_store::stamp::UtcDay as _;
use jiff::{
    SignedDuration,
    Timestamp,
};

use super::{
    By,
    Given,
    QuestionError,
    Questioning,
    Scene,
    Settled,
};
use crate::{
    answer,
    awaited::{
        Item,
        Put,
    },
    button::Mark,
    messages::{
        WatcherNotice,
        mailroom::Mailroom,
        questions::{
            Asked,
            Decided,
            How,
            Open,
            PutToOwner,
            Question,
            Undecided,
        },
        record::{
            Awaited,
            Record,
            Wake,
        },
    },
    msg::awaited::StandsStill as _,
    question::{
        About,
        Answered,
        Asking,
        Placed,
        Whom,
    },
    word::{
        Said,
        Word,
        Words,
    },
};

/// How long an answer of the owner's may stay without its decision before the managers hear of it: the third try fails
/// then.
const UNDECIDED: SignedDuration = SignedDuration::from_mins(2);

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
    /// The question as it was put to the owner; none where its item is not known any more.
    pub put: Option<&'a Put>,
    /// The decision it replaces, which was in force when the question was asked.
    pub replaces: Option<DecisionId>,
    /// Whether it is one of the answers that the question offered.
    pub chosen: bool,
    /// The difference from an order that the question puts.
    pub difference: Option<DifferenceId>,
    /// The word.
    pub said: &'a Said,
}

/// What puts the owner's answers on record, the words they are among, and which of them had no decision for so long
/// that the managers heard of it.
pub struct Deciding {
    decides: Arc<dyn Decides>,
    words: Arc<Words>,
    told: Mutex<BTreeSet<QuestionId>>,
}

impl Deciding {
    /// The decisions that `decides` makes of `words`.
    pub fn by(decides: Arc<dyn Decides>, words: Arc<Words>) -> Deciding {
        Deciding {
            decides,
            words,
            told: Mutex::default(),
        }
    }
}

/// An item that stays on the owner's list after a word to it.
pub(crate) struct StaysOpen {
    n: u32,
    question: Option<QuestionId>,
    word: WordId,
}

impl fmt::Display for StaysOpen {
    /// The line its readers get below the word.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let StaysOpen { n, question, word } = self;
        write!(
            f,
            "\nFrom co: this is none of the answers of item {n}, so the item stays open. \
             Where the words decide it all the same, "
        )?;
        match question {
            Some(id) => write!(f, "`co answer {id} --word {word}` ends it with them."),
            None => write!(f, "`co wait done {n}` takes it off the list."),
        }
    }
}

/// What a manager gives a question on its way to the owner.
pub(crate) struct ToOwner {
    pub(crate) advice: String,
    pub(crate) details: Draft,
    pub(crate) recommend: Option<Say>,
    /// The items its asker read and that ask something else.
    pub(crate) unlike: Vec<u32>,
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
                scene
                    .names(&[asker])?
                    .into_iter()
                    .map(Hold::Member)
                    .collect()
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
    fn details(
        &self,
        scene: &Scene,
        given: Draft,
        advice: &str,
    ) -> Result<Draft, Refusal> {
        let holds = match given.holds {
            Some(given) => given,
            None => self.holds(scene)?,
        };
        let choices = (!self.choices.is_empty()).then(|| self.choices.clone());
        Ok(Draft {
            task: given
                .task
                .or_else(|| Some(Belongs::Task(self.about.task.clone()))),
            step: given.step,
            why: given.why.or_else(|| Some(self.why.one_line())),
            act: given
                .act
                .or_else(|| Some(vec!["Press your answer".to_owned()])),
            because: given.because.or_else(|| Some(advice.one_line())),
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
    /// The items that ask something else.
    unlike: Vec<u32>,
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
        mailroom.asked_once(&item, &self.unlike)?;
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
    pub(crate) fn with_the_owner(id: QuestionId, item: u32) -> Placed {
        Placed {
            id,
            to: OWNER_WORD.to_owned(),
            members: Vec::new(),
            item: Some(item),
        }
    }
}

/// What sets a question that goes straight to the owner apart from others.
pub(crate) struct Apart {
    /// What makes it the owner's, where neither its answers nor its asker does.
    pub(crate) his: Option<His>,
    /// The difference from an order that it asks about.
    pub(crate) difference: Option<DifferenceId>,
}

impl Questioning {
    /// Puts `open` on the owner's list for a manager, in the write that takes it from the members.
    pub(crate) fn to_owner(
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
        Ok(Answered::Passed(Placed::with_the_owner(
            open.question.id,
            item,
        )))
    }

    /// Asks a question that is the owner's to answer, by `his` where something else than its answers or its asker makes
    /// it so: it goes on the owner's list in the write that asks it, and the managers read so at their next turn.
    pub(crate) fn straight(
        &self,
        by: &answer::Asking,
        scene: &Scene,
        ask: Asking,
        his: Option<His>,
    ) -> Result<Placed, Refusal> {
        self.straight_about(
            by,
            scene,
            ask,
            Apart {
                his,
                difference: None,
            },
        )
    }

    /// The same, with what sets the question `Apart`: refused where one about its difference is out already.
    pub(crate) fn straight_about(
        &self,
        by: &answer::Asking,
        scene: &Scene,
        ask: Asking,
        Apart { his, difference }: Apart,
    ) -> Result<Placed, Refusal> {
        let put = ToOwner {
            advice: ask.because.clone().unwrap_or_default(),
            details: ask.owner.as_deref().cloned().unwrap_or_default(),
            recommend: None,
            unlike: ask.unlike.clone(),
        };
        let at = self.now();
        let me = by.member.as_str();
        let question = Question {
            difference,
            ..ask.asked(QuestionId::after(0), me, at)
        };
        let mut listing = self.listing(scene, &question, put)?;
        listing.details.his = his;
        let mut others = scene.holding(MANAGER);
        others.retain(|manager| manager != me);
        let others = self.reachable(scene, others);
        self.append(|mailroom| {
            let out = difference
                .and_then(|one| mailroom.questions().about_difference(one));
            if let Some((difference, out)) = difference.zip(out) {
                return Err(Refusal::new(format!("{out} asks about {difference} already")));
            }
            let question = Question {
                id: mailroom.questions().next(),
                ..question
            };
            let Question { id, about, what, .. } = &question;
            let line = format!(
                "{id}, a question of {about}, is on {OWNER}'s list: {what} `co answer {id} --take-back` takes it off."
            );
            let carrying = WatcherNotice {
                address: MANAGER.to_owned(),
                to: others,
                text: line,
                at,
                wake: Wake::Ride,
            }
            .sent(mailroom.next_id());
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

    /// Asks the owner `ask` for the program, in the name of the first manager of its task, and beside whatever the list
    /// holds. It may be about the whole of a task that has open rows: its answer decides on all of them.
    pub fn for_the_program(&self, ask: Asking) -> Result<Placed, Refusal> {
        let scene = self.scene(&ask.about.task)?;
        let manager = scene.holding(MANAGER).into_iter().next();
        let manager = manager.ok_or_else(|| {
            Refusal::new(format!("{} has no {MANAGER}", ask.about.task))
        })?;
        let member: CompanySession = manager
            .parse()
            .map_err(|_| Refusal::new(format!("{manager} is no session")))?;
        let by = answer::Asking {
            name: scene.directory().name_of(&member),
            session: member.clone(),
            member,
        };
        let listed = self
            .sending
            .room
            .read(|mailroom| mailroom.awaited_items().map(|item| item.n).collect());
        self.straight(
            &by,
            &scene,
            Asking {
                unlike: listed,
                ..ask
            },
            None,
        )
    }

    /// `question` with what `put` gives it, checked as an item of the owner's list.
    fn listing(
        &self,
        scene: &Scene,
        question: &Question,
        put: ToOwner,
    ) -> Result<Listing, Refusal> {
        let ToOwner {
            advice,
            details,
            recommend,
            unlike,
        } = put;
        self.sending.check(&advice)?;
        let recommend = recommend
            .or_else(|| question.recommend.clone())
            .ok_or_else(|| {
                Refusal::new("the owner needs the answer you recommend: `--recommend`")
            })?;
        let details = question.details(scene, details, &advice)?;
        self.sending.sentence(&question.what)?;
        self.sending.recordable(&details)?;
        self.replaceable(details.choices.iter().flatten(), &question.about)?;
        let held = details.held_items().collect();
        Ok(Listing {
            advice,
            held,
            unlike,
            details: details.over(None, &recommend)?,
            recommend,
        })
    }

    /// Refused unless each decision that one of `choices` replaces is in force and reaches no further than the answer
    /// to a question about `about`: one that did would end for others too.
    pub(crate) fn replaceable<'c>(
        &self,
        choices: impl IntoIterator<Item = &'c Choice>,
        about: &About,
    ) -> Result<(), Refusal> {
        let mut replaced = choices
            .into_iter()
            .filter_map(|choice| choice.replaces)
            .peekable();
        if replaced.peek().is_none() {
            return Ok(());
        }
        let ledger = Ledger::of(&*self.store)?;
        let today = self.sending.clock.now().utc_day();
        let moment = Moment::at(&*self.store, today);
        replaced.try_for_each(|id| {
            let refused =
                |why: String| Err(QuestionError::NotReplaced { id, why }.into());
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
                return refused(format!(
                    "it holds for more than {about}, where the answer holds"
                ));
            }
            match ledger.hold(older, &moment) {
                decisions::Hold::Holds => Ok(()),
                _ => refused("it does not hold any more".to_owned()),
            }
        })
    }

    /// Ends the question whose item `said` answers; false for a word that answers none, and for one that is none of the
    /// item's answers.
    pub(crate) fn answered(&self, said: &Said) -> Result<bool, Refusal> {
        let Some(Word::Answer {
            item: n,
            mark,
            text,
        }) = &said.word
        else {
            return Ok(false);
        };
        let asked = self.sending.room.read(|mailroom| {
            let open = mailroom.questions().on_item(*n)?.clone();
            Some((open, mailroom.item(mailroom.awaited_item(*n)?)))
        });
        let Some((open, item)) = asked.filter(|(_, item)| item.offers(text)) else {
            return Ok(false);
        };
        let scene = self.scene(&open.question.about.task)?;
        self.ends(&scene, &open, item, (said, mark, text))
            .map(|_| true)
    }

    /// Ends `open` with what the owner wrote to its item as `word`.
    pub(crate) fn word(
        &self,
        scene: &Scene,
        open: &Open,
        word: WordId,
    ) -> Result<Answered, Refusal> {
        let said = self.deciding.words.get(word)?;
        let item = self
            .sending
            .room
            .read(|mailroom| Some(mailroom.item(mailroom.awaited_item(open.item?)?)));
        let other = || QuestionError::OtherWord {
            word,
            id: open.question.id,
        };
        let (
            Some(
                Word::Answer {
                    item: n,
                    mark,
                    text,
                }
                | Word::AskBack {
                    item: n,
                    mark,
                    text,
                },
            ),
            Some(item),
        ) = (&said.word, item)
        else {
            return Err(other().into());
        };
        if *n != item.n {
            return Err(other().into());
        }
        let ended = self.ends(scene, open, item, (&said, mark, text))?;
        self.decide();
        Ok(ended)
    }

    /// Ends `open`, which `item` asks, with the text of `said`, written to the item as it had `mark`.
    fn ends(
        &self,
        scene: &Scene,
        open: &Open,
        item: Item,
        (said, mark, text): (&Said, &Mark, &str),
    ) -> Result<Answered, Refusal> {
        // Written anew since the owner answered, the item no longer says what they read; their sentence does.
        let read = item.mark().is_ok_and(|stands| stands == *mark);
        let pressed = read && said.typed().is_some();
        let chose = item.chosen(text).filter(|_| pressed).cloned();
        let choices = item
            .details
            .map(|details| details.choices)
            .unwrap_or_default();
        let settled = Settled::of(&choices, text);
        let settles = said.typed().map(|typed| match settled.choice {
            _ if !read => said.sentence.one_line(),
            Some(choice) => choice.then.clone(),
            None => format!(
                "{} {OWNER}: {}",
                item.what,
                typed.lines().next().unwrap_or_default()
            ),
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
            said: self.deciding.words.told(said, &text),
            struck: &[],
            listed: read.then_some(item.what),
            joins: None,
            how: How::Owner {
                word: said.id,
                settles,
                replaces: settled.replaces().filter(|_| pressed),
                chose,
                words: said.typed().map(|_| text.clone()),
            },
        };
        self.settle(by, scene, open, given)
    }

    /// The item that `said` leaves open though it was sent as its answer: it gives none of those the item offers.
    pub(crate) fn left_open(&self, said: &Said) -> Option<StaysOpen> {
        let Some(Word::Answer { item: n, text, .. }) = &said.word else {
            return None;
        };
        let item = self
            .sending
            .room
            .read(|mailroom| Some(mailroom.item(mailroom.awaited_item(*n)?)))?;
        (!item.offers(text)).then_some(StaysOpen {
            n: *n,
            question: item.question,
            word: said.id,
        })
    }

    /// The session of who asked the open question that item `n` asks.
    pub(crate) fn asker(&self, n: u32) -> Result<Option<String>, Refusal> {
        let asker = self.sending.room.read(|mailroom| {
            Some(mailroom.questions().on_item(n)?.question.asker.clone())
        });
        let Some(asker) = asker else {
            return Ok(None);
        };
        Ok(Some(
            self.sending
                .staff
                .reach()?
                .directory
                .heir(&asker)
                .to_owned(),
        ))
    }

    /// Ends `open` with `decision`, which the owner took elsewhere since it was asked.
    pub(crate) fn decision(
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
        let ledger = Ledger::of(&*self.store)?;
        let taken = ledger
            .recorded(decision)
            .ok_or_else(|| refused("nobody recorded it".to_owned()))?;
        // The ledger keeps the minute it was said in, not the second.
        let asked =
            Timestamp::from(question.at).saturating_sub(SignedDuration::from_mins(1));
        let asked = asked.unwrap_or(question.at.into());
        let now = self.sending.clock.now();
        if !taken.said.between(asked, now) {
            return Err(
                refused(format!("{OWNER} said it before the question was asked")).into(),
            );
        }
        let task = question.about.task.as_str();
        if let Some(other) = taken.reaches_only().filter(|only| *only != task) {
            return Err(refused(format!("it holds for {other} alone")).into());
        }
        let today = now.utc_day();
        match ledger.hold(taken, &Moment::at(&*self.store, today)) {
            decisions::Hold::Holds | decisions::Hold::Over(Over::Used) => {}
            decisions::Hold::Over(_) | decisions::Hold::Unsorted => {
                return Err(refused("it does not hold".to_owned()).into());
            }
        }
        let listed = self.sending.room.read(|mailroom| {
            let item = mailroom.awaited_item(open.item?)?;
            Some(item.what.clone())
        });
        let given = Given {
            said: format!("{decision}, {}", taken.settles),
            struck: &[],
            listed,
            joins: None,
            how: How::Decision {
                decision,
                words: Some(taken.words.clone()),
            },
        };
        self.settle(by.into(), scene, open, given)
    }

    /// Whether an answer of the owner's is no decision yet.
    pub(crate) fn undecided(&self) -> bool {
        let room = &self.sending.room;
        room.read(|mailroom| mailroom.questions().undecided().next().is_some())
    }

    /// Puts each answer of the owner's that is no decision yet on record as one. One that fails is tried again
    /// with the next call, and the managers hear of one that fails for too long.
    pub(crate) fn decide(&self) {
        let undecided: Vec<Undecided> = self
            .sending
            .room
            .read(|mailroom| mailroom.questions().undecided().cloned().collect());
        for one in undecided {
            let Err(error) = self.decide_one(&one) else {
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

    fn decide_one(&self, one: &Undecided) -> Result<(), Refusal> {
        let said = self.deciding.words.get(one.word)?;
        let put = one
            .item
            .and_then(|n| self.sending.room.read(|mailroom| mailroom.put(n)));
        let decision = self.deciding.decides.decide(&OwnersAnswer {
            about: &one.about,
            settles: &one.settles,
            put: put.as_ref(),
            replaces: one.replaces,
            chosen: one.chosen,
            difference: one.difference,
            said: &said,
        })?;
        let decided = Decided {
            id: one.id,
            decision,
            at: self.now(),
        };
        // Two calls may have read the same answer undecided.
        self.append(|mailroom| {
            let waits = mailroom
                .questions()
                .undecided()
                .any(|other| other.id == one.id);
            let records = waits
                .then_some(Record::QuestionDecided(decided))
                .into_iter()
                .collect();
            Ok((records, ()))
        })
    }

    /// Tells the managers once that `one` became no decision, for `why`.
    fn tell_undecided(&self, one: &Undecided, why: &Refusal) -> Result<(), Refusal> {
        let mut told = self.deciding.told.lock().whole();
        if told.contains(&one.id) {
            return Ok(());
        }
        let Undecided { id, word, .. } = one;
        let text = format!(
            "{OWNER} answered {id} with {word}, and its decision does not record: {why}. co tries again each minute; `co decision add --word {word}` records it by hand."
        );
        let reach = self.sending.staff.reach()?;
        let notice =
            WatcherNotice::to_managers(&reach.directory, text, self.now(), Wake::Now)?;
        self.append(|mailroom| {
            Ok((vec![Record::Sent(notice.sent(mailroom.next_id()))], ()))
        })?;
        told.insert(*id);
        Ok(())
    }
}
