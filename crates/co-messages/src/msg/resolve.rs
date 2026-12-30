//! `queue.resolve`: a member answers one of its asks, hands it on to another member, or parks it until an event.
//! Each is one line of the mailroom's log, written under its lock after the check that the ask is still the
//! member's and open, so two resolutions of one ask never both land.

use co_core::{
    At,
    MemberName,
    PullRequestRef,
    Refusal,
    WordId,
    company::OWNER_WORD,
};
use co_store::{
    called::called,
    roster::Directory,
};

use crate::{
    answer::{
        Answer,
        Asking,
    },
    envelope::{
        AnsweredBy,
        Kind,
        MergeAsk,
        MessageId,
        Outgoing,
        SentTo,
    },
    files::Attached,
    members::Reach,
    messages::{
        WatcherNotice,
        mailroom::{
            Line,
            Mailroom,
        },
        record::{
            Merge,
            Parked,
            Record,
            Sent,
            Settling,
            Until,
            UntilError,
            Wake,
        },
    },
    msg::answer_files::AnswerFiles,
    queue::{
        Resolve,
        ResolveRoute,
        Resolved,
    },
    send::{
        Resolves,
        Sending,
    },
};

/// The `queue.resolve` answer.
#[derive(Clone)]
pub struct Resolving {
    /// What sends the members' messages.
    pub sending: Sending,
    /// The files that go with an answer to the owner.
    pub files: AnswerFiles,
}

impl Answer<ResolveRoute> for Resolving {
    /// Answers, hands on or parks the caller's ask. An answer to a message that is no open ask of the caller's goes out
    /// and resolves nothing; its hand or park is refused.
    fn answer(&self, asking: &Asking, ask: Resolve) -> Result<Resolved, Refusal> {
        match ask {
            Resolve::Re {
                item,
                to,
                text,
                notice,
                ask,
                files,
                about,
            } => {
                let sending = &self.sending;
                if !files.is_empty() && to != OWNER_WORD {
                    return Err(Refusal::new(
                        "only an answer to the owner carries files: name a member the path in your words",
                    ));
                }
                let answer = Outgoing {
                    address: to,
                    text,
                    kind: match (notice, ask) {
                        (true, Some(_)) => {
                            return Err(Refusal::new(
                                "a notice asks nothing back: send one or the other",
                            ))
                        }
                        (_, Some(AnsweredBy::Merge(_))) => {
                            return Err(Refusal::new(
                                "a merge line is a message of its own, no answer",
                            ))
                        }
                        (true, None) => Kind::Notice,
                        (false, Some(by)) => Kind::Ask(by),
                        (false, None) => Kind::Answer,
                    },
                    no_deadline: false,
                    about,
                };
                match answer.address == OWNER_WORD {
                    true => sending.to_owner(
                        asking,
                        item,
                        answer,
                        self.files.attached(&files, &sending.room)?,
                    ),
                    false => sending.re(asking, item, answer),
                }
            }
            Resolve::Hand { item, to, text } => self
                .sending
                .hand(asking, item, &to, text)
                .map(Resolved::Sent),
            Resolve::Park {
                item,
                until,
                reason,
            } => self
                .sending
                .park(asking, item, until, reason)
                .map(Resolved::Parked),
        }
    }
}

impl Sending {
    /// `answer` to the caller's ask `item`, sent to the ask's sender, whom its address must name, or to the standing
    /// member that has the name of a sender that left the staff. With none but the caller, it is logged to the sender,
    /// so the ask closes. As a notice, it is an acknowledgement that rides with the sender's next wake, and a merge line
    /// stays open, which its pull request's merge answers. When `item` is
    /// no open ask of the caller's, the same message to its address, resolving nothing: it asks nothing back where the
    /// member it goes to sent the caller `item`, and is a new message where not. One that repeats the answer `item` got
    /// is that answer.
    fn re(
        &self,
        asking: &Asking,
        item: MessageId,
        answer: Outgoing,
    ) -> Result<Resolved, Refusal> {
        let member = asking.member.as_str();
        let sender = self.room.read(|mailroom| {
            mailroom
                .inbox(member)
                .ask(item)
                .map(|ask| ask.sender.clone())
        });
        if let Some(sender) = &sender {
            Reach::reads(sender)?;
        }
        let reach = self.staff.reach()?;
        let directory = &reach.directory;
        let asked = self.room.message(item)?.filter(|sent| {
            sent.reaches(member)
                || self.room.read(|mailroom| mailroom.reached(member, item))
        });
        let from = asked.as_ref().filter(|sent| {
            let from = sent.from.as_ref();
            from.is_some_and(|from| from.is_typed(&answer.address))
        });
        let answer = match from {
            // The piece that it was sent from names its sender too.
            Some(asked) => Outgoing {
                address: directory.heir(&asked.sender).to_owned(),
                ..answer
            },
            None => answer,
        };
        let piece = Reach::typed(&answer.address);
        if let (Some(piece), Some(_)) = (&piece, &sender) {
            return Err(Refusal::new(format!(
                "{item} was not asked from {piece}: answer it to its sender"
            )));
        }
        let to = answer.address.as_str();
        let asker = match sender.clone() {
            Some(sender) => Some(
                Asker {
                    item,
                    sender,
                    member,
                }
                .named(&answer.address, directory)?,
            ),
            None if piece.is_some() => None,
            // One member's address is the one an answer has, so the same answer sent again is told as a repeat.
            None => match directory.resolve(&answer.address)?.as_slice() {
                [one] => Some(one.clone()),
                _ => None,
            },
        };
        let own = match (&asker, &asked) {
            (Some(asker), Some(sent)) => {
                sent.sender == *asker || directory.heir(&sent.sender) == asker
            }
            _ => false,
        };
        // It answers nothing, so it has to say itself whether it asks.
        if !own && sender.is_none() && matches!(answer.kind, Kind::Answer) {
            return Err(Refusal::new(format!(
                "{item} is no message of {to}'s to you, so this is a new one: send it with --notice where it asks nothing, \
                 with --ask where words answer it, or with the act that does: --verdict, --link, --take or --end"
            )));
        }
        if !own && sender.is_none() && piece.is_none() {
            self.to_no_worker(asking, to, &reach)?;
        }
        // It goes on with the piece it was asked for, whoever works on that now.
        let asker = match asked.filter(|_| own || sender.is_some()) {
            Some(asked) => self.answers_at(&asked, member)?.or(asker),
            None => asker,
        };
        let answer = Outgoing {
            address: asker.clone().unwrap_or_else(|| to.to_owned()),
            ..answer
        };
        let resolves = asker.map(|asker| Resolves {
            id: item,
            answers: Some(asker),
            own,
            files: Vec::new(),
        });
        let mut logged = self.send(asking, answer, resolves, Some(reach))?;
        logged.sent.question = self.room.read(|mailroom| mailroom.question_of(item));
        Ok(match logged.resolved || own {
            true => Resolved::Sent(logged.sent),
            false => Resolved::Plain(logged.sent),
        })
    }

    /// `answer` to the owner's word that reached the caller as `item`, which the page shows beside the word. Refused
    /// where the word asks another member, so that it gets one answer.
    fn to_owner(
        &self,
        asking: &Asking,
        item: MessageId,
        answer: Outgoing,
        files: Vec<Attached>,
    ) -> Result<Resolved, Refusal> {
        if answer.kind.asks() {
            return Err(Refusal::new(
                "the owner has no queue for --ask: send the answer without it, and ask in its words",
            ));
        }
        let word = self
            .room
            .message(item)?
            .filter(|sent| sent.reaches(asking.member.as_str()))
            .and_then(|sent| sent.word())
            .ok_or_else(|| {
                Refusal::new(format!(
                    "{item} is no word of the owner's to you, and he reads nothing else"
                ))
            })?;
        let (instead, reach) = self.answers_instead(asking.member.as_str(), word)?;
        if let Some(name) = instead {
            return Err(Refusal::new(format!(
                "{name} answers {word}, and the owner gets one answer: write to {name} what it should say"
            )));
        }
        let resolves = Resolves {
            id: item,
            answers: Some(word.to_string()),
            own: true,
            files,
        };
        self.send(asking, answer, Some(resolves), reach)
            .map(|logged| Resolved::Sent(logged.sent))
    }

    /// The name of the member whom `word` asks in `member`'s place; none where it asks `member` or nobody, or where
    /// whom it asks left the staff or is off. Returns the staff snapshot read when it had to consult it.
    fn answers_instead(
        &self,
        member: &str,
        word: WordId,
    ) -> Result<(Option<String>, Option<Reach>), Refusal> {
        let (sent, _) = self.room.read(|mailroom| mailroom.word_lines(word));
        let sent = sent
            .iter()
            .map(Line::message)
            .collect::<Result<Vec<Sent>, _>>()?;
        let asked: Vec<&str> = sent
            .iter()
            .filter(|sent| !sent.notice)
            .flat_map(|sent| sent.to.iter().map(String::as_str))
            .collect();
        if asked.contains(&member) {
            return Ok((None, None));
        }
        let reach = self.staff.reach()?;
        let directory = &reach.directory;
        let limits = &self.settings.now().limits;
        let answers = |asked: &&str| {
            directory.left(asked).is_none()
                && limits.off(directory.label(asked)).is_none()
        };
        let instead = asked
            .into_iter()
            .find(answers)
            .map(|asked| directory.label(asked).to_owned());
        Ok((instead, Some(reach)))
    }

    /// The caller's ask `item` handed on to the member `to`, with the caller's `text`, as a new ask in `to`'s queue.
    /// Only one team lead or manager of the staff, by name or session, takes it, or a worker where a message may go to one by
    /// name: never a role, the caller itself or the ask's own sender, whom an answer reaches.
    fn hand(
        &self,
        asking: &Asking,
        item: MessageId,
        to: &MemberName,
        text: String,
    ) -> Result<SentTo, Refusal> {
        let member = asking.member.as_str();
        let to = to.as_str();
        let (sender, kind) = self.room.read(|mailroom| {
            mailroom.own_ask(member, item).map(|ask| {
                // The merge line stays its author's. A member's ask from before an ask said its acts has none to hand on,
                // nor has the daemon's word to a lead.
                let by = match ask.acts.as_slice() {
                    [] => AnsweredBy::Words,
                    acts => AnsweredBy::Acts(acts.to_vec()),
                };
                (ask.sender.clone(), Kind::Ask(by))
            })
        })?;
        let reach = self.staff.reach()?;
        let directory = &reach.directory;
        let named = directory.resolve(to)?;
        if !directory.is_role(to) {
            self.to_no_worker(asking, to, &reach)?;
        }
        let taker = match named.as_slice() {
            [one] if !directory.is_role(to) && directory.staff.contains_key(one) => {
                one.clone()
            }
            _ => {
                return Err(Refusal::new(format!(
                    "{to} names no one member of the staff: hand {item} to a team lead or the manager by name"
                )));
            }
        };
        if taker == member {
            return Err(Refusal::new(format!("{item} is your own ask already")));
        }
        if taker == directory.heir(&sender) {
            return Err(Refusal::new(format!(
                "{to} sent {item}: answer it instead, `co msg send {to} --re {item} --body-file -`"
            )));
        }
        let handed = Outgoing {
            address: taker,
            text,
            kind,
            no_deadline: false,
            about: None,
        };
        let resolves = Resolves {
            id: item,
            answers: None,
            own: false,
            files: Vec::new(),
        };
        self.send(asking, handed, Some(resolves), Some(reach))
            .map(|logged| logged.sent)
    }

    /// The caller's ask `item` parked until `until`, for `reason`: out of its queue until the event comes. A time
    /// parks nothing, nor an answer that has come, nor the answer to a message that asks none or to the
    /// ask itself. A pull request is read again once the park stands, so one that settled meanwhile returns the ask.
    /// What a plan's row can wait for beside these, the daemon judges once the park stands. A member that asked it hears
    /// the reason and until when, so that it goes on with something else.
    fn park(
        &self,
        asking: &Asking,
        item: MessageId,
        until: Until,
        reason: String,
    ) -> Result<Until, Refusal> {
        if reason.trim().is_empty() {
            return Err(Refusal::new("a park needs its reason: why the ask waits"));
        }
        self.check(&reason)?;
        let at = self.now();
        if let Until::Past(time) = until {
            return Err(Refusal::from(UntilError(time)));
        }
        // Read before the park logs, outside the room's lock: a webhook after the park returns the ask, and the
        // daemon's start reads every PR an ask waits on.
        if let Until::Settled(pr) = &until {
            match self.settlements.settled(pr) {
                Ok(None) => {}
                Ok(Some(_)) => {
                    return Err(Refusal::new(format!(
                        "{pr} is merged or closed already: {item} would wait for nothing"
                    )));
                }
                Err(e) => {
                    return Err(Refusal::new(format!(
                        "{pr} did not read on GitHub, so a park until it might never return: {e}; park \
                         {item} again once GitHub answers"
                    )));
                }
            }
        }
        let member = asking.member.as_str();
        let directory = self.staff.reach()?.directory;
        let staged = |mailroom: &Mailroom| {
            let ask = mailroom.own_ask(member, item)?;
            let asker = ask.sender.clone();
            // It was asked for a piece, and whoever works on that waits for it.
            let from = ask.from.clone().filter(|from| mailroom.goes_on(from));
            if let Until::Answer(answered) = until {
                if !mailroom.holds(answered) {
                    return Err(Refusal::new(format!(
                        "{answered} is in no message of the log: park {item} until the answer to a message sent"
                    )));
                }
                if mailroom.awaited(answered) == item {
                    return Err(Refusal::new(format!(
                        "{item} would wait for its own answer: park it until another ask's answer or a PR"
                    )));
                }
                if !mailroom.asks_answer(answered) {
                    return Err(Refusal::new(format!(
                        "{answered} asks no answer, so none may come: park {item} until the answer to an ask"
                    )));
                }
                if mailroom.answered(answered) {
                    return Err(Refusal::new(format!(
                        "{answered} is answered already: {item} would wait for nothing"
                    )));
                }
            }
            let told = directory.staff.contains_key(&asker).then(|| {
                let text = format!(
                    "{} answers {item} later: {}\nIt waits for {until} and comes back to their queue then, so you need \
                     not ask again.",
                    asking.name,
                    reason.trim()
                );
                let notice = WatcherNotice::to_member(&asker, text, at, Wake::Ride);
                match &from {
                    Some(from) => notice.at_piece(from),
                    None => mailroom.of_asked(notice, ask),
                }
            });
            let mut records = mailroom.numbered(told.into_iter());
            records.push(Record::from(Parked {
                id: item,
                by: member.to_owned(),
                at,
                until: until.clone(),
                reason,
            }));
            Ok((records, ()))
        };
        self.room
            .append(staged, |_, ()| ())
            .map_err(|e| e.or(|e| Refusal::new(format!("the park did not log: {e}"))))?;
        if let Until::Settled(pr) = &until {
            self.settled_meanwhile(pr);
        }
        Ok(until)
    }

    /// Refuses a merge line whose pull request is over, and says how it ended: nobody has to merge it, and another message
    /// may tell its author of the merge. One that does not read lets the line go out.
    pub(crate) fn to_merge(&self, line: &MergeAsk) -> Result<(), Refusal> {
        let MergeAsk { pr, sha, .. } = line;
        let how = match self.settlements.settling(pr) {
            Ok(None) => return Ok(()),
            Ok(Some(Settling::Closed)) => "is closed unmerged".to_owned(),
            Ok(Some(Settling::Merged(None))) => "merged already".to_owned(),
            Ok(Some(Settling::Merged(Some(Merge { head, commit })))) if head == *sha => {
                format!("merged already at {commit}")
            }
            Ok(Some(Settling::Merged(Some(Merge { head, commit })))) => format!(
                "merged already at {commit} from head {head}, not {sha} as your merge line names: check what merged"
            ),
            Err(error) => {
                tracing::warn!(%pr, %error, "queue.resolve: a PR did not read before its merge line, which goes out");
                return Ok(());
            }
        };
        Err(Refusal::new(format!("not sent: {pr} {how}.")))
    }

    /// Reads `pr` once more after a park until it or a merge line naming it logged, and logs its settle when it merged or
    /// closed meanwhile: its webhook came before any ask waited on it, so `watch.github` logged nothing. One that does not
    /// read is left to the next webhook or the daemon's next start.
    pub(crate) fn settled_meanwhile(&self, pr: &PullRequestRef) {
        match self.settlements.settling(pr) {
            Ok(None) => {}
            Ok(Some(how)) => {
                if let Err(error) = self.room.settle(pr, self.now(), how) {
                    tracing::warn!(%pr, %error, "queue.resolve: a PR that settled before an ask waited on it did not log");
                }
            }
            Err(error) => {
                tracing::warn!(%pr, %error, "queue.resolve: a PR did not read again after an ask that waits on it logged");
            }
        }
    }

    pub(crate) fn now(&self) -> At {
        self.clock.now().into()
    }
}

impl Resolves {
    /// Whether the ask it names is an open one of `member`'s, which the message then resolves. An answer to any other
    /// message resolves nothing; a hand of one is refused.
    pub(crate) fn holds(
        &self,
        mailroom: &Mailroom,
        member: &str,
    ) -> Result<bool, Refusal> {
        match mailroom.open_ask(member, self.id) {
            Err(_) if self.answers.is_some() => Ok(false),
            ask => ask.map(|_| true),
        }
    }
}

/// The ask `item` of the caller `member`, by the session that sent it.
struct Asker<'a> {
    item: MessageId,
    sender: String,
    member: &'a str,
}

impl Asker<'_> {
    /// The session an answer addressed to `to` goes to, or the refusal of a `to` that does not name the asker.
    fn named(self, to: &str, directory: &Directory) -> Result<String, Refusal> {
        let asker = match directory.heir(&self.sender) {
            heir if heir == self.member => self.sender.as_str(),
            heir => heir,
        };
        let left = directory.former.contains_key(&self.sender)
            && (to == self.sender || to == directory.label(&self.sender));
        if !left {
            let named = directory.resolve(to)?;
            if named != [asker] {
                return Err(NotAsker {
                    item: self.item,
                    asker,
                    to,
                    named: &named,
                    directory,
                }
                .into());
            }
        }
        Ok(asker.to_owned())
    }
}

/// An answer to `item` addressed to `to`, which names `named` and not the `asker`. Two sessions of one name are told
/// apart by their ids.
struct NotAsker<'a> {
    item: MessageId,
    asker: &'a str,
    to: &'a str,
    named: &'a [String],
    directory: &'a Directory,
}

impl From<NotAsker<'_>> for Refusal {
    fn from(refused: NotAsker<'_>) -> Refusal {
        let NotAsker {
            item,
            asker,
            to,
            named,
            directory,
        } = refused;
        let name = match asker.parse::<WordId>() {
            Ok(_) => OWNER_WORD,
            Err(_) => directory.label(asker),
        };
        let namesakes: Vec<&str> = named
            .iter()
            .map(String::as_str)
            .filter(|one| *one != asker && directory.label(one) == name)
            .collect();
        Refusal::new(match namesakes.as_slice() {
            [] => format!(
                "{item} came from {}, not {}: answer it to its sender",
                called(name),
                called(to)
            ),
            others => format!(
                "{item} came from {}, session {asker}, not session {}: answer it to its sender's session",
                called(name),
                others.join(" or ")
            ),
        })
    }
}

impl Mailroom {
    /// [`Mailroom::open_ask`], of one that came to `member` by name, which alone is theirs to hand on or to park.
    fn own_ask(&self, member: &str, item: MessageId) -> Result<&Sent, Refusal> {
        let ask = self.open_ask(member, item)?;
        match self.lies_at(item) {
            Some(place) => Err(Refusal::new(format!(
                "{item} waits at {place} for whoever works on that, so nobody hands it on or parks it: answer it, or leave it \
                 there"
            ))),
            None => Ok(ask),
        }
    }

    /// `member`'s ask `item`, open or parked: refused when the message is none of its asks, or one it has answered or
    /// handed on already.
    fn open_ask(&self, member: &str, item: MessageId) -> Result<&Sent, Refusal> {
        self.inbox(member)
            .ask(item)
            .ok_or_else(|| Refusal::new(format!("{item} is no open ask of yours")))
    }
}
