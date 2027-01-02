//! What becomes of the owner's words: each changes what it says, then reaches its reader once, from its own number.

use std::{
    fmt,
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
    StaffLimits,
    WordId,
    company::{
        OWNER,
        OWNER_WORD,
    },
};
use co_store::{
    action::Action,
    roster::Directory,
    settings::Settings,
    store::Store,
};
use jiff::SignedDuration;

use super::{
    Applied,
    Came,
    Changes,
    CommentReader,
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
    members::{
        Reach,
        Staff,
    },
    messages::{
        WatcherNotice,
        mailroom::{
            Mailroom,
            MailroomError,
            NotHanded,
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

/// What stands below a comment that a worker reads with no lead between, and below none that goes on to a lead.
pub(crate) const NO_YES: &str = "\nFrom co: this is no yes to a merge, a release, a payment, a deletion, a credential, \
    a change of settings or rights, running a file or program from outside, or sending data out. Where it asks for one, or \
    for work outside this piece, ask your lead first.";

/// So long a comment waits for its answer before somebody beside its reader hears of it again.
const ANSWERED_IN: SignedDuration = SignedDuration::from_mins(10);
/// So long after it was said they can hear so, as when the daemon was down meanwhile.
const TOLD_IN: SignedDuration = SignedDuration::from_hours(1);

/// A message of a word: whom it is addressed to, whom that names, whether it asks for an answer, and what co adds above
/// and below the word.
struct Letter<'a> {
    address: &'a str,
    to: Vec<String>,
    asks: bool,
    wake: Wake,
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
        if let Word::ToLead { word } = form.word {
            return match self.to_lead(&said, word) {
                Ok(None) => Worded::Said {
                    id: said.id,
                    sentence: said.sentence,
                    undoable: false,
                },
                Ok(Some(why)) => Worded::Refused(why),
                Err(error) => WordMail::not_yet(&said, &error),
            };
        }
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
            Err(why) if why.passes() => WordMail::not_yet(&said, why),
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

    /// What the owner hears of `said`, which the next [`WordMail::deliver`] carries out.
    fn not_yet(said: &Said, why: &dyn fmt::Display) -> Worded {
        Worded::Refused(format!(
            "{} is written down and not done yet: {why}. co tries again within a minute.",
            said.id
        ))
    }

    /// Hands the comment `word` to the team lead of its task, or to the managers where nobody leads it or the lead is off, as
    /// `said` asks; why not, where somebody read it, answered it, or the lead has the piece. Where it lies then tells what
    /// became of a press that comes twice. The append that looks there moves it and tells the managers under the number of `said`.
    fn to_lead(&self, said: &Said, word: WordId) -> Result<Option<String>, Refusal> {
        let goes = match self.words.get(word)?.word {
            Some(Word::About { task, row, .. }) => {
                Some(self.words.goes_to(&task, row.as_ref()))
            }
            _ => None,
        };
        let at: At = self.clock.now().into();
        let reach = self.staff.reach()?;
        let directory = &reach.directory;
        let managers = directory.resolve(MANAGER)?;
        let lead = goes.as_ref().and_then(CommentReader::lead);
        let set = self.settings.now();
        let named = lead.and_then(|lead| reach.at_work(lead, &set.limits));
        let (address, to) = named.unwrap_or_else(|| (MANAGER, managers.clone()));
        let staged = |mailroom: &Mailroom| {
            let mut ids = mailroom.next_ids();
            let mut records = Vec::new();
            let (why, became) = match mailroom.handed(word, lead) {
                Ok((action, ask)) => {
                    let why = format!(
                        "nobody has read this at {action}, and {OWNER} asks you instead."
                    );
                    // A hook may have brought it to them already, which the log does not say yet.
                    let works = mailroom.runner(&action);
                    let works = works.filter(|works| !to.iter().any(|one| one == works));
                    let told = works.map(|works| WatcherNotice {
                        address: directory.label(works).to_owned(),
                        to: vec![works.to_owned()],
                        text: format!(
                            "{OWNER} has {address} answer {word} now, a comment at {action} that nobody had read. Should you have it \
                             already, leave it to {address}."
                        ),
                        at,
                        wake: Wake::Ride,
                    });
                    let to = (address.to_owned(), to);
                    let moved = ids
                        .next()
                        .map(|id| ask.goes_on(&action, to, &why, (id, at)));
                    records.extend(moved.into_iter().flatten());
                    let told = told.zip(ids.next());
                    records.extend(told.map(|(told, id)| Record::Sent(told.sent(id))));
                    (None, format!("\nFrom co: {address} is asked now."))
                }
                // By another press, or since its piece is over: what this one asks is so.
                Err(NotHanded::WithMembers) => (
                    None,
                    "\nFrom co: it does not lie at a piece of work.".to_owned(),
                ),
                // The next look sends the comment first.
                Err(why @ NotHanded::Unsent) => {
                    return Err(Refusal::new(why.told(word, directory)));
                }
                Err(why) => {
                    let why = why.told(word, directory);
                    let became = format!(" That changed nothing: {why}.");
                    (Some(why), became)
                }
            };
            if !mailroom.sent_word(said.id) {
                let notice = Letter {
                    address: MANAGER,
                    to: managers,
                    asks: false,
                    wake: Wake::Ride,
                    head: String::new(),
                    note: became,
                };
                let text = self.words.told(said, &said.sentence);
                let told = ids.next().map(|id| notice.sent(said, &text, id, at));
                records.extend(told.map(Record::Sent));
            }
            Ok((records, why))
        };
        self.room.append(staged, |_, why| why).map_err(|e| {
            e.or(|e| Refusal::new(format!("{word} did not go to the lead: {e}")))
        })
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
            tracing::error!(%error, reminder = "unsent", "nobody hears that a comment of the owner's waits for its answer");
        }
    }

    /// Tells once of each comment that nobody answered in [`ANSWERED_IN`], counted from when its ask came to where it lies now,
    /// whoever has it: one at work in a long turn hears it there. Of one at a piece the team lead hears, who finds somebody for
    /// it, and the managers where the lead has the piece or there is none; of any other the managers, who may answer it.
    /// One that waits longer than [`TOLD_IN`] is told of no more.
    fn remind(&self) -> Result<(), Refusal> {
        let now = self.clock.now();
        let read = |error: MailroomError| {
            Refusal::new(format!("the log does not read: {error}"))
        };
        let said = self.words.all()?;
        for said in &said {
            let Some(Word::About { task, row, .. }) = &said.word else {
                continue;
            };
            let line = self.room.read(|mailroom| {
                let ask = mailroom.word_ask(said.id)?;
                let waits = mailroom.word_waits(said.id);
                waits.then(|| mailroom.line(ask)).flatten()
            });
            let Some(line) = line else { continue };
            let ask = line.message().map_err(read)?;
            let waits = now.duration_since(ask.at.into());
            if !(ANSWERED_IN..TOLD_IN).contains(&waits) {
                continue;
            }
            let directory = self.staff.reach()?.directory;
            let managers = directory.resolve(MANAGER)?;
            let (to, text) = match ask.action() {
                Some(action) => {
                    let goes = self.words.goes_to(task, row.as_ref());
                    self.late_at(&action, goes.lead(), said)
                }
                None => (None, self.late_with(&ask, &managers, &directory, said)),
            };
            let lines = self.room.read(|mailroom| mailroom.watcher_lines(ask.at));
            if lines.heard().map_err(read)?.contains_key(&text) {
                continue;
            }
            let (address, to) = match to {
                Some(lead) => (directory.label(&lead).to_owned(), vec![lead]),
                None => (MANAGER.to_owned(), managers),
            };
            let notice = WatcherNotice {
                address,
                to,
                text,
                at: now.into(),
                wake: Wake::Now,
            };
            notice.post(&self.room, &directory)?;
        }
        Ok(())
    }

    /// What is told of `said`, whose ask waits at `action` too long, and the session of the `lead` who hears it: none where that
    /// one has the piece, so that the managers do.
    fn late_at(
        &self,
        action: &Action,
        lead: Option<&str>,
        said: &Said,
    ) -> (Option<String>, String) {
        let read = |mailroom: &Mailroom| {
            let worker = mailroom.worker_of(action);
            lead.filter(|lead| worker != Some(*lead)).map(str::to_owned)
        };
        let text = format!(
            "{} waits {} minutes for its answer at {action}: {}\nFind somebody for it, or speak with whoever has it.",
            said.id,
            ANSWERED_IN.as_mins(),
            said.sentence
        );
        (self.room.read(read), text)
    }

    /// What the `managers` are told of `said`, whose `ask` waits with them or a team lead too long.
    fn late_with(
        &self,
        ask: &Sent,
        managers: &[String],
        directory: &Directory,
        said: &Said,
    ) -> String {
        // A manager answers by the message that they have.
        let own = self.room.read(|mailroom| {
            let traffic = mailroom.traffic();
            let word = said.id.to_string();
            let has =
                |id: &MessageId| managers.iter().any(|one| traffic.received(one, *id));
            traffic.sent(&word).find(has)
        });
        let lead = ask.to.iter().find(|one| !managers.contains(one));
        let wake = lead.map(|lead| format!(", or wake {}", directory.label(lead)));
        format!(
            "{} waits {} minutes for its answer: {}\nAnswer it with `co msg send owner --re {}`{}.",
            said.id,
            ANSWERED_IN.as_mins(),
            said.sentence,
            own.unwrap_or(ask.id),
            wake.unwrap_or_default()
        )
    }

    /// Carries out each word that has no message, such as one written down as the daemon ended, and logs its messages.
    /// One that fails holds up no other, and is tried again with the next call.
    pub fn deliver(&self) -> Result<(), Refusal> {
        let mut ids = self.words.ids()?;
        self.room
            .read(|mailroom| ids.retain(|id| !mailroom.sent_word(*id)));
        let unsent = ids.into_iter().map(|id| self.words.get(id));
        let unsent = unsent.collect::<Result<Vec<Said>, _>>()?;
        let finished = unsent.iter().map(|said| match &said.word {
            Some(Word::ToLead { word }) => self.to_lead(said, *word).map(drop),
            _ => self.finish(said, self.changes().apply(said)).map(drop),
        });
        let finished = finished.fold(Ok(()), Result::and);
        self.questions.decide();
        self.questions.end_unneeded();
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

    /// An answer to a question of a task ends it. A line goes to its member, and a question back to who asked the item's, each
    /// with a copy to the managers that says who answers. A comment about a task or a row goes where [`Words::goes_to`] says.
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
        let goes = match &said.word {
            Some(Word::About { task, row, .. }) => {
                Some(self.words.goes_to(task, row.as_ref()))
            }
            _ => None,
        };
        let reader = match &said.word {
            Some(Word::About { .. }) => {
                let lead = goes.as_ref().and_then(CommentReader::lead);
                lead.map(str::to_owned)
            }
            Some(Word::AskBack { item, .. } | Word::Answer { item, .. }) => {
                self.questions.asker(*item)?
            }
            _ => said.reader().map(MemberName::to_string),
        };
        let limits = &self.settings.now().limits;
        let member = reader
            .as_deref()
            .and_then(|name| reach.at_work(name, limits));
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
        let mut open = left.map(|left| left.to_string()).unwrap_or(about);
        if let Some(goes) = &goes {
            open += &format!("\nFrom co: it was written in {}.", said.browser);
            if let CommentReader::Member { why, .. } = goes {
                open += why.told();
            }
        }
        let key = match &goes {
            Some(CommentReader::Piece { action, .. }) => {
                Some((action, action.to_string()))
            }
            _ => None,
        };
        let letters = match member {
            read_along if let Some((action, key)) = &key => {
                let works = |one: &String| {
                    self.room
                        .read(|mailroom| mailroom.worker_of(action) == Some(one))
                };
                let (lead, mut leads) = read_along.unwrap_or((MANAGER, Vec::new()));
                leads.retain(|lead| !works(lead));
                managers.retain(|manager| !leads.contains(manager) && !works(manager));
                let along = |address, to: Vec<String>, wake| Letter {
                    address,
                    to,
                    asks: false,
                    wake,
                    head: format!(
                        "From co: whoever works on {key} answers this, and you read along.\n"
                    ),
                    note: open.clone(),
                };
                // Somebody beside the worker hears it at once.
                let wake = match leads.is_empty() {
                    true => Wake::Now,
                    false => Wake::Ride,
                };
                vec![
                    Letter {
                        address: key,
                        to: vec![key.clone()],
                        asks: true,
                        wake: Wake::Now,
                        head: String::new(),
                        note: format!("{open}{NO_YES}"),
                    },
                    along(lead, leads, Wake::Now),
                    along(MANAGER, managers, wake),
                ]
            }
            Some((address, to)) => {
                managers.retain(|manager| !to.contains(manager));
                let (wake, head) = match &goes {
                    Some(_) => (
                        Wake::Ride,
                        format!(
                            "From co: {address} answers this. You read along, and may answer it too.\n"
                        ),
                    ),
                    None => (
                        Wake::Now,
                        format!("From co: {address} answers this, and you read along.\n"),
                    ),
                };
                let copy = Letter {
                    address: MANAGER,
                    to: managers,
                    asks: false,
                    wake,
                    head,
                    note: open.clone(),
                };
                vec![
                    Letter {
                        address,
                        to,
                        asks: true,
                        wake: Wake::Now,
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
                    wake: Wake::Now,
                    head: String::new(),
                    note: format!("{open}{heard}"),
                };
                let waiting = heard.members.iter().map(|named| Letter {
                    address: &named.name,
                    to: vec![named.member.clone()],
                    asks: false,
                    wake: Wake::Now,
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

impl NotHanded {
    /// Why `word` is not handed on, as the owner and the managers read it.
    fn told(&self, word: WordId, directory: &Directory) -> String {
        match self {
            NotHanded::Unsent => format!("{word} has gone to nobody yet"),
            NotHanded::WithMembers => format!("{word} lies at no piece of work"),
            NotHanded::Answered => format!("{word} is answered already"),
            NotHanded::Read { by } => {
                let who = by.as_deref().map(|by| directory.label(by));
                format!("{} has read {word}", who.unwrap_or("somebody"))
            }
            NotHanded::Leads(lead) => {
                format!("{} has this piece", directory.label(lead))
            }
        }
    }
}

impl Reach {
    /// The label of the member `name` and its session, where it is on the staff and `limits` keep it off nothing.
    pub fn at_work<'n>(
        &'n self,
        name: &'n str,
        limits: &StaffLimits,
    ) -> Option<(&'n str, Vec<String>)> {
        let to = self.directory.resolve(name).ok()?;
        Some((self.directory.label(name), self.but_off(to, limits).ok()?))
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
                wake: self.wake,
            }
            .sent(id)
        }
    }
}
