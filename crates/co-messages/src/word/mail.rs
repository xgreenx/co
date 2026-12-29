//! What becomes of the owner's words: each changes what it says, then reaches its reader once, from its own number.

use std::{
    iter,
    sync::{
        Arc,
        mpsc::SyncSender,
    },
};

use co_core::{
    At,
    Clock,
    MANAGER,
    MemberName,
    Refusal,
    company::OWNER_WORD,
};
use co_store::{
    settings::Settings,
    store::Store,
};
use jiff::SignedDuration;

use super::{
    Applied,
    Came,
    Changes,
    Form,
    NotChanged,
    Said,
    Word,
    Worded,
    Words,
    WorkNotices,
};
use crate::{
    awaited::NotListed,
    files::Picked,
    members::Staff,
    messages::{
        WatcherNotice,
        mailroom::{
            Mailroom,
            MailroomError,
        },
        record::{
            MessageId,
            Record,
            Sent,
            Wake,
        },
        room::{
            Part,
            Room,
        },
    },
    msg::question::{
        Heard,
        Questioning,
    },
};

/// Carries out the owner's words and sends them to who reads them. A word that has its message is done, or was refused
/// for good.
pub struct WordMail {
    /// The store the owner's words change.
    pub store: Arc<Store>,
    /// The owner's words.
    pub words: Arc<Words>,
    /// The daemon's mailroom.
    pub room: Arc<Room>,
    /// Who the members are.
    pub staff: Arc<dyn Staff>,
    /// Which members are off, where a line to one goes to the managers, and the routing for a task's changes.
    pub settings: Settings,
    /// Tells those at work what a word changed for them.
    pub notices: WorkNotices,
    /// The questions of the tasks, which an answer to their item ends.
    pub questions: Questioning,
    /// The time each message is logged at.
    pub clock: Arc<dyn Clock + Send + Sync>,
    /// Wakes what calls [`WordMail::tend`]: putting an answer on record waits for the store, and the owner does not.
    pub wakes: SyncSender<()>,
}

/// So long a comment at a row waits for its answer before the managers hear of it again.
const ANSWERED_IN: SignedDuration = SignedDuration::from_mins(10);
/// So long after it was said they can hear so, as when the daemon was down meanwhile.
const TOLD_IN: SignedDuration = SignedDuration::from_hours(1);

/// A message of a word: whom it is addressed to, whom that names, whether it asks for an answer, and what co adds above
/// and below the word.
struct Letter<'a> {
    address: &'a str,
    to: Vec<String>,
    asks: bool,
    head: String,
    note: String,
}

impl WordMail {
    /// The sentence of `word` with `files`, for the owner to read.
    pub fn ask(&self, word: &Word, files: &[Picked]) -> Worded {
        self.words
            .ask(word.clone(), files)
            .map_or_else(|e| Worded::Refused(e.to_string()), Worded::Ask)
    }

    /// Writes down the word that the owner sent, as it `came` in, changes what it says, and sends it to who reads it.
    /// One that is done and did not go is said all the same: the next [`WordMail::deliver`] sends it, and puts an answer
    /// on record as a decision.
    pub fn say(&self, came: Came<'_>, form: &Form) -> Worded {
        let said = match self.words.say(came, form.clone()) {
            Ok(said) => said,
            Err(why) => return Worded::Refused(why.to_string()),
        };
        if let Word::Answer { .. } | Word::AskBack { .. } = form.word {
            self.room.moved(Part::Answers);
        }
        let done = self.changes().apply(&said);
        let answer = match &done {
            Ok(_) => Worded::Said {
                id: said.id,
                sentence: said.sentence.clone(),
                undoable: form.word.undoable(),
            },
            Err(why) if why.passes() => Worded::Refused(format!(
                "{} is written down and not done yet: {why}. co tries again within a minute.",
                said.id
            )),
            Err(why) => Worded::Refused(why.to_string()),
        };
        let finished = self.finish(&said, done);
        if self.questions.undecided() {
            // A wake that waits already covers this one.
            let _ = self.wakes.try_send(());
        }
        match finished {
            Ok(None) => answer,
            Ok(Some(NotListed(n))) => Worded::Refused(format!(
                "Question {n} left your list before your answer went: {} went to the manager alone.",
                said.id
            )),
            Err(error) => {
                tracing::error!(word = %said.id, %error, "a word of the owner's is written down and waits");
                answer
            }
        }
    }

    fn changes(&self) -> Changes<'_> {
        Changes {
            store: &self.store,
            settings: self.settings.now(),
            room: &self.room,
            words: &self.words,
        }
    }

    /// [`WordMail::deliver`] and [`WordMail::remind`], with what fails in the log.
    pub fn tend(&self) {
        if let Err(error) = self.deliver() {
            tracing::error!(%error, words = "unsent", "a word of the owner's waits: it did not go out as a message");
        }
        if let Err(error) = self.remind() {
            tracing::error!(%error, reminder = "unsent", "no manager hears that a comment of the owner's waits for its answer");
        }
    }

    /// Tells the managers once of each comment at a row that nobody answered in [`ANSWERED_IN`], whoever has it: one
    /// at work in a long turn hears it there. One that waits longer than [`TOLD_IN`] is told of no more.
    fn remind(&self) -> Result<(), Refusal> {
        let now = self.clock.now();
        let said = self.words.all()?;
        let due = said.iter().filter(|said| {
            let waits = now.duration_since(said.at.into());
            said.word
                .as_ref()
                .is_some_and(|word| word.at_row().is_some())
                && (ANSWERED_IN..TOLD_IN).contains(&waits)
        });
        for said in due {
            let (sent, answers) = self.room.read(|mailroom| mailroom.word_lines(said.id));
            let (Some(ask), true) = (sent.first(), answers.is_empty()) else {
                continue;
            };
            let read = |error: MailroomError| {
                Refusal::new(format!("the log does not read: {error}"))
            };
            let ask = ask.message().map_err(read)?.id;
            let text = format!(
                "{} waits {} minutes for its answer: {}\nAnswer it with `co msg send owner --re {ask}`.",
                said.id,
                ANSWERED_IN.as_mins(),
                said.sentence
            );
            let lines = self.room.read(|mailroom| mailroom.watcher_lines(said.at));
            if lines.heard().map_err(read)?.contains_key(&text) {
                continue;
            }
            let directory = self.staff.reach()?.directory;
            let notice = WatcherNotice {
                address: MANAGER.to_owned(),
                to: directory.resolve(MANAGER)?,
                text,
                at: now.into(),
                wake: Wake::Now,
            };
            notice.post(&self.room, &directory)?;
        }
        Ok(())
    }

    /// Carries out each word that has no message, such as one written down as the daemon ended, and logs its messages.
    /// One that fails holds up no other, and is tried again with the next call.
    pub fn deliver(&self) -> Result<(), Refusal> {
        let mut ids = self.words.ids()?;
        self.room
            .read(|mailroom| ids.retain(|id| !mailroom.sent_word(*id)));
        let unsent = ids.into_iter().map(|id| self.words.get(id));
        let unsent = unsent.collect::<Result<Vec<Said>, _>>()?;
        let finished = unsent
            .iter()
            .map(|said| self.finish(said, self.changes().apply(said)).map(drop));
        let finished = finished.fold(Ok(()), Result::and);
        self.questions.decide();
        finished
    }

    /// Tells of `said` what became of it, `done`; not yet where a later try may still do it. The item it answers, where
    /// that had left the owner's list.
    fn finish(
        &self,
        said: &Said,
        done: Result<Applied, NotChanged>,
    ) -> Result<Option<NotListed>, Refusal> {
        match done {
            Ok(applied) => {
                self.notices.tell(said, &applied)?;
                self.send(said, &said.sentence)
            }
            Err(why) if why.passes() => Err(why.into()),
            Err(why) => self.send(
                said,
                &format!("{} That changed nothing: {why}.", said.sentence),
            ),
        }
    }

    /// An answer to a question of a task ends it. A line goes to its member, a question back to who asked the item's,
    /// and a sentence about a task to the task's team lead, each with a copy to the managers that says who answers. One
    /// about a row of a task goes to the managers, who answer it or hand it on.
    /// Words that are none of an item's answers go as a question back does, with a line that the item stays open. An
    /// answer to an item that asks no question goes to the managers, who read who else got it, and to the members the
    /// item names as waiting for it. One whose reader is off or left since goes to the managers alone, as every other
    /// word does; so does an answer to an item that left the list, which is answered here once, by the call that sends
    /// it.
    fn send(&self, said: &Said, text: &str) -> Result<Option<NotListed>, Refusal> {
        if self.questions.answered(said)? {
            return Ok(None);
        }
        let at: At = self.clock.now().into();
        let reach = self.staff.reach()?;
        let mut managers = reach.directory.resolve(MANAGER)?;
        let reader = match &said.word {
            Some(Word::About {
                task, row: None, ..
            }) => self.words.lead(task)?,
            Some(Word::AskBack { item, .. } | Word::Answer { item, .. }) => {
                self.questions.asker(*item)?
            }
            _ => said.reader().map(MemberName::to_string),
        };
        let limits = &self.settings.now().limits;
        let member = reader.as_deref().and_then(|name| {
            let to = reach.directory.resolve(name).ok()?;
            Some((reach.directory.label(name), reach.but_off(to, limits).ok()?))
        });
        let left = self.questions.left_open(said);
        let heard = match &said.word {
            Some(Word::Answer { item, .. }) if left.is_none() => {
                self.questions.heard(*item, &managers)?
            }
            _ => Heard::default(),
        };
        let gone = heard.gone;
        // The managers take an item off the list by its number, which the sentence leaves out.
        let about = match &said.word {
            Some(Word::Answer { item, .. }) if left.is_none() && gone.is_none() => {
                format!("\nFrom co: this answers item {item}.")
            }
            Some(Word::AskBack { item, .. }) => {
                format!("\nFrom co: this asks back about item {item}.")
            }
            _ => String::new(),
        };
        let open = left.map(|left| left.to_string()).unwrap_or(about);
        let letters = match member {
            Some((address, to)) => {
                managers.retain(|manager| !to.contains(manager));
                let copy = Letter {
                    address: MANAGER,
                    to: managers,
                    asks: false,
                    head: format!(
                        "From co: {address} answers this, and you read along.\n"
                    ),
                    note: open.clone(),
                };
                vec![
                    Letter {
                        address,
                        to,
                        asks: true,
                        head: String::new(),
                        note: open,
                    },
                    copy,
                ]
            }
            None => {
                let own = Letter {
                    address: MANAGER,
                    to: managers,
                    asks: !said.word.as_ref().is_some_and(Word::by_program),
                    head: String::new(),
                    note: format!("{open}{heard}"),
                };
                let waiting = heard.members.iter().map(|named| Letter {
                    address: &named.name,
                    to: vec![named.member.clone()],
                    asks: false,
                    head: String::new(),
                    note: "\nFrom co: the item names you as waiting for this answer."
                        .to_owned(),
                });
                iter::once(own).chain(waiting).collect()
            }
        };
        let text = self.words.told(said, text);
        // Asked again under the lock: two calls may have read the same word unsent.
        let staged = |mailroom: &Mailroom| {
            let mut records = Vec::new();
            if !mailroom.sent_word(said.id) {
                let letters = letters.into_iter().filter(|letter| !letter.to.is_empty());
                let numbered = letters.zip(mailroom.next_ids());
                records.extend(
                    numbered.map(|(letter, id)| {
                        Record::Sent(letter.sent(said, &text, id, at))
                    }),
                );
            }
            let sent = !records.is_empty();
            Ok::<_, Refusal>((records, gone.filter(|_| sent)))
        };
        self.room.append(staged, |_, gone| gone).map_err(|e| {
            e.or(|e| Refusal::new(format!("{} did not go as a message: {e}", said.id)))
        })
    }
}

impl Letter<'_> {
    /// The message it logs as `id`, which prompts whom it goes to.
    fn sent(self, said: &Said, text: &str, id: MessageId, at: At) -> Sent {
        Sent {
            sender: said.id.to_string(),
            name: OWNER_WORD.to_owned(),
            notice: !self.asks,
            ..WatcherNotice {
                address: self.address.to_owned(),
                to: self.to,
                text: format!("{}{text}{}", self.head, self.note),
                at,
                wake: Wake::Now,
            }
            .sent(id)
        }
    }
}
