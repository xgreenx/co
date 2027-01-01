//! A chat with nothing to do gets a stored conversation whose cache is about to end, for the summary of what it knows, and then
//! its own one back. It is the model's cache that another chat of the app reads, and that a run without a window does not.
//! Where its own conversation and the lent one lie is told by the disk, at every step.

use std::{
    collections::BTreeMap,
    fs,
    io,
    os::unix::fs::MetadataExt as _,
    path::{
        Path,
        PathBuf,
    },
};

use co_core::{
    At,
    CompanyRoles,
    Refusal,
};
use co_messages::messages::record::{
    MessageId,
    Wake,
};
use co_session::{
    transcript::Transcript,
    turns::By,
};
use co_store::{
    action::{
        Act,
        Action,
    },
    exchanges::Exchanges,
    fresh_reviews::{
        Cache,
        FreshReviews,
    },
    roster::{
        Change,
        Lent,
        Member,
        Roster,
    },
    task::Tasks as _,
};
use jiff::{
    SignedDuration,
    Timestamp,
};
use serde::{
    Deserialize,
    Serialize,
};

use super::{
    Conversations,
    KnownBy,
    Place,
    exchange::{
        Chats,
        Exchange,
        Moves as _,
        Told,
        Way,
    },
};
use crate::{
    cacheends::{
        Asked,
        Pause,
        SumUp,
    },
    duty::{
        Tell,
        To,
    },
};

/// The folder beside the conversations of a file for each chat that has a lent one, by its session, and of its own conversation.
pub(crate) const LOANS: &str = ".loans";
/// How long a chat has a lent conversation at most, where nothing keeps it: the pass after its turn takes that back.
const ONE_TURN: SignedDuration = SignedDuration::from_mins(2);

/// A conversation that lies in a chat for a summary, from before the end of the chat's process until its own one is back.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Loan {
    /// When it began.
    pub(crate) at: At,
    /// The name of the chat's conversation, which both have while they lie there.
    conversation: String,
    /// The chat's folder.
    folder: String,
    /// Where the chat reads its conversation.
    file: PathBuf,
    /// What the disk knows the chat's own conversation by.
    own: u64,
    /// What it knows the lent one by.
    lent: u64,
    /// The action that keeps the lent one.
    pub(crate) keeper: Action,
    /// What is summed up.
    actions: Vec<Action>,
    /// When the cache ends.
    end: At,
    /// Whether it is on its way back.
    back: bool,
    /// When a person typed into the chat meanwhile: the lent conversation alone holds the words.
    #[serde(default)]
    typed: Vec<At>,
}

/// How far a loan came.
enum Step {
    /// Something keeps the chat as it is, or its turn is not over.
    Waits,
    /// The conversation lies in the chat, which is asked for the summary.
    Asks(Tell),
    /// The chat has its own conversation, with what it has to know of the time between: the loan ends once that is out.
    Over(Option<Tell>),
}

/// A stored conversation whose cache is about to end.
struct Due {
    keeper: Action,
    /// What it knows best of all and that is not over.
    all: Vec<Action>,
    /// Those of them that have no summary of what it knows.
    unsummed: Vec<Action>,
    end: At,
}

impl Loan {
    /// What the disk knows the conversation in the chat by; none where none lies there.
    fn lies(&self) -> Result<Option<u64>, Refusal> {
        match fs::metadata(&self.file) {
            Ok(file) => Ok(Some(file.ino())),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(Refusal::new(format!(
                "{} does not read: {error}",
                self.file.display()
            ))),
        }
    }

    /// Whether the lent conversation lies in the store at `stored`, and no other one that came there.
    fn is_stored(&self, stored: &Path) -> bool {
        fs::metadata(stored).is_ok_and(|file| file.ino() == self.lent)
    }

    fn came_up(&self) -> Refusal {
        Refusal::new(format!(
            "another conversation came up at {}",
            self.file.display()
        ))
    }

    /// Whether the turn that the ask began is over, where none runs; or the cache ended before one began. The model's answer
    /// tells of a turn too: the prompt of another chat that started this one stands there as the app's own context.
    fn is_done(
        &self,
        conversations: &Conversations,
        now: Timestamp,
    ) -> Result<bool, Refusal> {
        let (transcript, lent) = (Transcript::at(self.file.clone()), self.at.into());
        let begun = transcript.begun_after(lent).map_err(|error| {
            Refusal::new(format!("{} does not read: {error}", self.file.display()))
        })?;
        let answered = || conversations.last_call_in(&transcript);
        Ok(!begun.prompts.is_empty()
            || Timestamp::from(self.end) <= now
            || answered().is_some_and(|call| call.at > lent))
    }

    /// Logs `why` the chat of `session` has the lent conversation still, once that is longer than one turn takes.
    fn stays(&self, session: &str, why: &str, now: Timestamp) {
        let lent = now.duration_since(self.at.into());
        if lent > ONE_TURN {
            tracing::info!(session, keeper = %self.keeper, ?lent, why, "a lent conversation stays in its chat");
        }
    }

    /// The line of the staff log that lends the conversation, or takes it back.
    fn line(&self, session: &str, at: At, actions: &[Action]) -> Change {
        Change::Lent(Lent {
            at,
            session: session.to_owned(),
            folder: self.folder.clone(),
            actions: actions.to_vec(),
        })
    }

    fn asks(&self, session: &str) -> Tell {
        let Loan { actions, end, .. } = self;
        let text = format!(
            "This chat holds another member's conversation for this one turn: nobody else is there to say what it knows. Your own \
             one comes back after it. Take nothing, and answer no message here.\n{}",
            SumUp { actions, end: *end }
        );
        Tell::act(To::chat(session), text, Wake::Now)
    }

    /// When a person typed into the chat since the loan began.
    fn typed(&self) -> Result<Vec<At>, Refusal> {
        let turns = Transcript::at(self.file.clone())
            .turns(self.at.into(), Timestamp::MAX)
            .map_err(|error| {
                Refusal::new(format!("{} does not read: {error}", self.file.display()))
            })?;
        let typed = turns.into_iter().filter(|turn| turn.by == By::Person);
        Ok(typed.map(|turn| turn.at.into()).collect())
    }

    /// What the chat of `session` is told once its own conversation is back: which messages it `read` meanwhile, and that a
    /// person typed there, whose words lie with the lent conversation at `stored`.
    fn returns(&self, session: &str, read: &[MessageId], stored: &Path) -> Option<Tell> {
        let mut parts = Vec::new();
        if !read.is_empty() {
            let read: Vec<String> = read.iter().map(MessageId::to_string).collect();
            parts.push(format!(
                "It read {}: `co msg show <id>` prints each.",
                read.join(", ")
            ));
        }
        if !self.typed.is_empty() {
            let typed: Vec<String> = self.typed.iter().map(At::to_string).collect();
            parts.push(format!(
                "A person typed here at {}. The conversation of `{keeper}` holds the words and the answer, in {} while no chat \
                 goes on in it: read them before you go on. Once a chat does, `co action {keeper}` prints which one, and its \
                 conversation.",
                typed.join(", "),
                stored.display(),
                keeper = self.keeper
            ));
        }
        let text = format!(
            "This chat wrote down how far another piece is, in the conversation of that piece. This one does not know what came \
             meanwhile.\n{}",
            parts.join("\n")
        );
        (!parts.is_empty()).then(|| Tell::act(To::chat(session), text, Wake::Now))
    }
}

impl Conversations {
    /// Those that lie in a chat for a summary, by its session.
    pub(crate) fn loans(&self) -> Result<BTreeMap<String, Loan>, Refusal> {
        self.under_way(LOANS)
    }

    /// Whether the conversation that `action` keeps is lent to a chat, or the chat of `session` has a lent one.
    pub(crate) fn is_lent(
        &self,
        action: &Action,
        session: Option<&str>,
    ) -> Result<bool, Refusal> {
        let loans = self.loans()?;
        Ok(loans
            .iter()
            .any(|(chat, loan)| session == Some(chat) || loan.keeper == *action))
    }

    /// Forgets the loan of the chat of `session`.
    pub(crate) fn end_loan(&self, session: &str) -> Result<(), Refusal> {
        self.end_under_way(LOANS, session)
    }

    /// Where the own conversation of the chat of `session` lies meanwhile: nobody else goes on in it.
    fn own_of(&self, session: &str) -> PathBuf {
        self.stored.join(LOANS).join(format!("{session}.jsonl"))
    }
}

impl<C: Chats> Exchange<C> {
    /// The stored conversations whose cache ends within the company's time and that worked on since their summaries, the first
    /// end first, and when the next one has to be looked at. `asked` tells which ones were asked, by the action that keeps each.
    fn due(
        &self,
        conversations: &Conversations,
        roster: &Roster,
        (asked, loans): (&mut BTreeMap<Action, Asked>, &BTreeMap<String, Loan>),
        now: Timestamp,
    ) -> Result<(Vec<Due>, Option<Timestamp>), Refusal> {
        let rest = FreshReviews::of(&self.build).map_err(Refusal::of)?;
        let Some(before) = rest.and_then(|rule| rule.rest?.summed_before) else {
            return Ok((Vec::new(), None));
        };
        let store = self.store.reading();
        let mut stored: BTreeMap<Action, Pause> = BTreeMap::new();
        let open = conversations.open(store, roster).map_err(Refusal::of)?;
        for held in open.into_iter().filter(|held| Pause::lasts(&held.action)) {
            // What a chat did later knows more.
            let read = held.known_by.into_iter();
            let read = read.filter_map(|KnownBy { place, last }| Some((place, last?)));
            let newest = read.max_by_key(|(_, last)| last.at);
            if let Some((Place::Store(keeper), last)) = newest
                && held.action.task(store).map_err(Refusal::of)?.is_some()
            {
                let one = stored.entry(keeper).or_insert_with(|| Pause {
                    last,
                    actions: Vec::new(),
                });
                one.actions.push(held.action);
            }
        }
        asked.retain(|keeper, _| {
            stored.contains_key(keeper) || loans.values().any(|one| one.keeper == *keeper)
        });
        let mut next: Option<Timestamp> = None;
        let mut due = Vec::new();
        for (keeper, pause) in stored {
            let Some(Cache::Until(end)) = pause.last.cache else {
                continue;
            };
            let ends = Timestamp::from(end);
            let from = ends.checked_sub(before).unwrap_or(Timestamp::MIN);
            if from > now {
                next = Some(next.map_or(from, |next| next.min(from)));
            }
            if from > now || ends <= now {
                continue;
            }
            let transcript = Transcript::at(conversations.stored(&keeper));
            let last = (asked.get(&keeper), before);
            let unsummed =
                pause.unsummed(last, store, |since| transcript.begun_after(since));
            match unsummed {
                Ok(unsummed) if unsummed.is_empty() => {}
                Ok(unsummed) => due.push(Due {
                    keeper,
                    all: pause.actions,
                    unsummed,
                    end,
                }),
                Err(error) => {
                    tracing::warn!(%error, %keeper, "a stored conversation is not summed up");
                }
            }
        }
        due.sort_by_key(|one| one.end);
        Ok((due, next))
    }

    /// Whether `member` may read what a conversation knows of `action`: it wrote no part of the change that this reviews.
    fn may_read(&self, member: &Member, action: &Action) -> Result<bool, Refusal> {
        let (Act::Review { change, .. } | Act::Cover(change)) = &action.act else {
            return Ok(true);
        };
        let store = self.store.reading();
        let Some(task) = action.task(store).map_err(Refusal::of)? else {
            return Ok(true);
        };
        let own = task.member_id(&member.session);
        let tasks = store.tasks().map_err(Refusal::of)?;
        Ok(!tasks.has_written(change, own))
    }

    /// Finds a chat for each stored conversation that is due, and adds it to `loans`. One with nothing to do takes it, and none
    /// that `moves`; one that a chat goes on in now needs none: `wanted` has the action of each such chat, by its session. With
    /// nobody free the conversation stays where it is, and is looked at again until its cache ends.
    pub(crate) fn lends(
        &mut self,
        (conversations, set, roster): (&Conversations, &Exchanges, &Roster),
        (asked, loans): (&mut BTreeMap<Action, Asked>, &mut BTreeMap<String, Loan>),
        (wanted, moves): (&BTreeMap<String, Action>, impl Fn(&str) -> bool),
        now: Timestamp,
    ) -> Result<(), Refusal> {
        let (due, next) = self.due(conversations, roster, (asked, loans), now)?;
        self.looks_at = next;
        if due.is_empty() {
            return Ok(());
        }
        let free = self.chats.free(roster)?;
        for one in due {
            // Whoever goes on with it has it in a moment.
            let known = roster.content(&one.keeper).0;
            if wanted.values().any(|action| known.contains(action)) {
                continue;
            }
            let mut lent = None;
            for member in roster.members() {
                let session = &member.session;
                // Nobody wakes a member at rest.
                if !free.contains(session)
                    || roster.rest_of(&member.name).is_some()
                    || !set.may_keep(member)
                    || moves(session)
                    || loans.contains_key(session)
                    || self.is_kept(session)?
                {
                    continue;
                }
                let position = CompanyRoles::position_of;
                let stands =
                    |one: &Action| position(one.role.as_str()) == position(&member.role);
                let mut can = one.unsummed.iter().all(stands);
                // It reads all that lies there, not that alone which it writes of.
                for action in known {
                    can &= self.may_read(member, action)?;
                }
                if can {
                    let loan = self.loan((conversations, roster), session, &one, now)?;
                    lent = loan.map(|loan| (session.clone(), loan));
                }
                if lent.is_some() {
                    break;
                }
            }
            match lent {
                Some((session, loan)) => {
                    let all = one.all.into_iter().collect();
                    asked.insert(
                        one.keeper,
                        Asked {
                            at: now,
                            actions: all,
                        },
                    );
                    loans.insert(session, loan);
                }
                None => self.waits = true,
            }
        }
        Ok(())
    }

    /// The loan of `due` to the chat of `session`, of which nothing is done yet; none where that said nothing yet, or where the
    /// staff log and its processes differ on what it runs.
    fn loan(
        &self,
        (conversations, roster): (&Conversations, &Roster),
        session: &str,
        due: &Due,
        now: Timestamp,
    ) -> Result<Option<Loan>, Refusal> {
        let Some(own) = self.ran(roster, session)? else {
            return Ok(None);
        };
        let stored = conversations.stored(&due.keeper);
        let lent = fs::metadata(&stored).map_err(|error| {
            Refusal::new(format!("{} does not read: {error}", stored.display()))
        })?;
        Ok(Some(Loan {
            at: now.into(),
            conversation: own.conversation,
            folder: own.folder,
            file: own.file,
            own: own.inode,
            lent: lent.ino(),
            keeper: due.keeper.clone(),
            actions: due.unsummed.clone(),
            end: due.end,
            back: false,
            typed: Vec::new(),
        }))
    }

    /// Takes each of `loans` as far as it goes now, and says what is told of it.
    pub(crate) fn go_on_all(
        &mut self,
        conversations: &Conversations,
        (roster, told): (&Roster, &mut Told),
        loans: &mut BTreeMap<String, Loan>,
        now: Timestamp,
    ) -> Vec<Tell> {
        let mut tells = Vec::new();
        for (session, loan) in loans {
            let is_asked = told.lent.get(session) == Some(&loan.at);
            let step = self.go_on(conversations, (session, loan), is_asked, now);
            if step.is_ok() {
                told.stuck.remove(session);
            }
            tells.extend(match step {
                Ok(Step::Waits) => {
                    self.waits = true;
                    None
                }
                Ok(Step::Asks(tell)) => {
                    self.waits = true;
                    told.lent.insert(session.clone(), loan.at);
                    Some(tell)
                }
                Ok(Step::Over(tell)) => {
                    // One that was not asked is still to be.
                    if told.lent.remove(session).is_none() {
                        told.asked.remove(&loan.keeper);
                    }
                    if tell.is_some() {
                        self.waits = true;
                        told.back.insert(session.clone(), loan.at);
                    }
                    tell
                }
                Err(why) => self.stays(roster, told, (session, &loan.keeper), &why),
            });
        }
        tells
    }

    /// Whether something keeps the chat of `session` while it has the lent conversation of `loan`.
    fn keeps_lent(
        &self,
        session: &str,
        loan: &Loan,
        now: Timestamp,
    ) -> Result<bool, Refusal> {
        let why = self.chats.keeps(session)?;
        if let Some(why) = &why {
            loan.stays(session, &why.to_string(), now);
        }
        Ok(why.is_some())
    }

    /// Takes the loan of the chat of `session` from where it stands as far as it goes now; `is_asked` where the message to the
    /// chat is out.
    fn go_on(
        &self,
        conversations: &Conversations,
        (session, loan): (&str, &mut Loan),
        is_asked: bool,
        now: Timestamp,
    ) -> Result<Step, Refusal> {
        let (stored, own) = (
            conversations.stored(&loan.keeper),
            conversations.own_of(session),
        );
        if !loan.back {
            match loan.lies()? {
                Some(lies) if lies == loan.lent => {
                    if !is_asked {
                        return Ok(Step::Asks(loan.asks(session)));
                    }
                    if self.keeps_lent(session, loan, now)? {
                        return Ok(Step::Waits);
                    }
                    if !loan.is_done(conversations, now)? {
                        loan.stays(session, "no turn began in it", now);
                        return Ok(Step::Waits);
                    }
                }
                Some(lies) if lies == loan.own => {
                    // Nothing was moved yet.
                    let is_late =
                        Timestamp::from(loan.end) <= now || !loan.is_stored(&stored);
                    if is_late || self.is_kept(session)? {
                        self.notes(&loan.conversation, &own, Way::Back)?;
                        conversations.end_loan(session)?;
                        return Ok(Step::Over(None));
                    }
                    conversations.write_under_way(LOANS, session, loan)?;
                    self.chats.end(session)?;
                    self.notes(&loan.conversation, &own, Way::Away)?;
                    loan.file.move_to(&own)?;
                    return self.lays(session, loan, &stored);
                }
                Some(_) => return Err(loan.came_up()),
                None if loan.is_stored(&stored) => {
                    return self.lays(session, loan, &stored)
                }
                // It went from the store: the chat goes on in its own one.
                None => {}
            }
            loan.back = true;
            conversations.write_under_way(LOANS, session, loan)?;
        }
        self.brings_back(conversations, (session, loan), (&stored, &own), now)
    }

    /// Lays the lent conversation in the chat, where none lies, and asks for the summary.
    fn lays(&self, session: &str, loan: &Loan, stored: &Path) -> Result<Step, Refusal> {
        if self.ends_new(session)? {
            return Ok(Step::Waits);
        }
        // Before the chat reads the ask, whose answer it lets pass.
        let lines = [loan.line(session, loan.at, &loan.actions)];
        self.store.write(|write| write.add_rows(&lines, "lent"))?;
        self.notes(&loan.conversation, stored, Way::Back)?;
        stored.move_to(&loan.file)?;
        Ok(Step::Asks(loan.asks(session)))
    }

    /// Moves the lent conversation back into the store and the chat's own one to the chat.
    fn brings_back(
        &self,
        conversations: &Conversations,
        (session, loan): (&str, &mut Loan),
        (stored, own): (&Path, &Path),
        now: Timestamp,
    ) -> Result<Step, Refusal> {
        match loan.lies()? {
            Some(lies) if lies == loan.lent => {
                if self.keeps_lent(session, loan, now)? {
                    return Ok(Step::Waits);
                }
                self.chats.end(session)?;
                // Before it goes to the store, where another chat may take it.
                loan.typed = loan.typed()?;
                conversations.write_under_way(LOANS, session, loan)?;
                // Another one that came there under the same action is older.
                self.step_aside(stored, now)?;
                self.notes(&loan.conversation, stored, Way::Away)?;
                loan.file.move_to(stored)?;
            }
            Some(lies) if lies != loan.own => return Err(loan.came_up()),
            _ => {}
        }
        if loan.lies()?.is_none() {
            if self.ends_new(session)? {
                return Ok(Step::Waits);
            }
            self.notes(&loan.conversation, own, Way::Back)?;
            own.move_to(&loan.file)?;
        }
        // Once: a pass that tells the message again finds the line written.
        if self.store.reading().roster()?.lent.contains_key(session) {
            let lines = [loan.line(session, now.into(), &[])];
            self.store
                .write(|write| write.add_rows(&lines, "returned"))?;
        }
        let read = self.chats.read_since(session, loan.at)?;
        let tell = loan.returns(session, &read, stored);
        if tell.is_none() {
            conversations.end_loan(session)?;
        }
        Ok(Step::Over(tell))
    }
}
