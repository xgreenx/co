//! The owner's words as messages: each reaches its reader once, from its own number.

use std::sync::Arc;

use co_core::company::OWNER_WORD;
use co_core::{At, Clock, MANAGER, MemberName, Refusal, StaffLimits, Way};

use super::{Form, Said, Word, Worded, Words};
use crate::members::Staff;
use crate::messages::WatcherNotice;
use crate::messages::mailroom::Mailroom;
use crate::messages::record::{MessageId, Record, Sent, Wake};
use crate::messages::room::Room;

/// Sends the owner's words to who reads them.
pub struct WordMail {
    /// The owner's words.
    pub words: Arc<Words>,
    /// The daemon's mailroom.
    pub room: Arc<Room>,
    /// Who the members are.
    pub staff: Arc<dyn Staff>,
    /// Which members are off: a line to one goes to the managers.
    pub limits: Arc<StaffLimits>,
    /// The time each message is logged at.
    pub clock: Arc<dyn Clock + Send + Sync>,
}

/// A message of a word: whom it is addressed to, whom that names, and whether it asks for an answer.
struct Letter<'a> {
    address: &'a str,
    to: Vec<String>,
    asks: bool,
}

impl WordMail {
    /// The sentence of `word`, for the owner to read.
    pub fn ask(&self, word: &Word) -> Worded {
        WordMail::carried(word)
            .and_then(|()| self.words.ask(word.clone()).map_err(|e| e.to_string()))
            .map_or_else(Worded::Refused, Worded::Ask)
    }

    /// Writes down the word that the owner sent from `browser`, which came in by `way`, and sends it to who reads it. One that is written and
    /// did not go is said all the same: the next call sends it.
    pub fn say(&self, browser: &str, way: Way, Form { form, word, mark }: &Form) -> Worded {
        let said = WordMail::carried(word).and_then(|()| {
            self.words
                .say(browser, way, form.clone(), mark, word.clone())
                .map_err(|e| e.to_string())
        });
        let said = match said {
            Ok(said) => said,
            Err(why) => return Worded::Refused(why),
        };
        if let Err(error) = self.deliver() {
            tracing::error!(word = %said.id, %error, "a word of the owner's is written down and did not go out as a message");
        }
        Worded::Said {
            id: said.id,
            sentence: said.sentence,
            undoable: word.undoable(),
        }
    }

    /// Refuses a word that the program itself has to carry out: the page would call it done while nothing changes.
    fn carried(word: &Word) -> Result<(), String> {
        match word.by_program() {
            true => Err("co can't do this from the page yet: nothing has changed. Tell the manager.".to_owned()),
            false => Ok(()),
        }
    }

    /// Logs the messages of each word that has none, such as one written down as the daemon ended. A word that does not
    /// go is tried again with the next call.
    pub fn deliver(&self) -> Result<(), Refusal> {
        let said = self.words.all().map_err(|e| Refusal::new(e.to_string()))?;
        let unsent: Vec<Said> = self
            .room
            .read(|mailroom| said.into_iter().filter(|said| !mailroom.sent_word(said.id)).collect());
        unsent.iter().try_for_each(|said| self.send(said))
    }

    /// A line goes to its member and a sentence about a task to the task's team lead, each with a copy to the managers.
    /// One whose reader is off or left since goes to the managers alone, as every other word does.
    fn send(&self, said: &Said) -> Result<(), Refusal> {
        let at: At = self.clock.now().into();
        let reach = self.staff.reach()?;
        let mut managers = reach.directory.resolve(MANAGER)?;
        let reader = match &said.word {
            Some(Word::About { task, .. }) => self.words.lead(task)?,
            _ => said.reader().map(MemberName::to_string),
        };
        let member = reader.as_deref().and_then(|name| {
            let to = reach.directory.resolve(name).ok()?;
            Some((reach.directory.label(name), reach.but_off(to, &self.limits).ok()?))
        });
        let letters = match member {
            Some((address, to)) => {
                managers.retain(|manager| !to.contains(manager));
                let copy = Letter {
                    address: MANAGER,
                    to: managers,
                    asks: false,
                };
                vec![
                    Letter {
                        address,
                        to,
                        asks: true,
                    },
                    copy,
                ]
            }
            None => vec![Letter {
                address: MANAGER,
                to: managers,
                asks: !said.word.as_ref().is_some_and(Word::by_program),
            }],
        };
        // Asked again under the lock: two calls may have read the same word unsent.
        let staged = |mailroom: &Mailroom| {
            let mut id = mailroom.next_id();
            let mut records = Vec::new();
            if !mailroom.sent_word(said.id) {
                for letter in letters.into_iter().filter(|letter| !letter.to.is_empty()) {
                    records.push(Record::Sent(letter.sent(said, id, at)));
                    id = id.next();
                }
            }
            Ok::<_, Refusal>((records, ()))
        };
        self.room
            .append(staged, |_, ()| ())
            .map_err(|e| e.or(|e| Refusal::new(format!("{} did not go as a message: {e}", said.id))))
    }
}

impl Letter<'_> {
    /// The message it logs as `id`, which prompts whom it goes to.
    fn sent(self, said: &Said, id: MessageId, at: At) -> Sent {
        Sent {
            sender: said.id.to_string(),
            name: OWNER_WORD.to_owned(),
            notice: !self.asks,
            ..WatcherNotice {
                address: self.address.to_owned(),
                to: self.to,
                text: said.told(),
                at,
                wake: Wake::Now,
            }
            .sent(id)
        }
    }
}
