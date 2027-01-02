//! `msg.send`: a message from the asking member to a member's name, a session, `manager`, or one free member of a
//! role, logged in the mailroom, which wakes every wait for it.

use std::{
    collections::BTreeSet,
    iter,
    mem,
    sync::Arc,
};

use co_core::{
    At,
    ChatTaskId,
    Clock,
    CompanyRoles,
    CompanySession,
    MANAGER,
    OneLine as _,
    PassedOver,
    PullRequestRef,
    Refusal,
    RunRef,
    Sha,
    StaffLimits,
    TEAM_LEAD,
    TooLong,
    WATCHER,
    WordId,
    Work,
    company::OWNER_WORD,
};
use co_github::{
    RunStand,
    Seen,
};
use co_store::{
    action::{
        Act,
        Action,
        NamedAction,
    },
    called::called,
    exchanges::Exchanges,
    order::Subtask,
    roster::Directory,
    settings::{
        Settings,
        SettingsSet,
    },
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
        Outgoing,
        Recipient,
        SendRoute,
        SentTo,
    },
    files::Attached,
    members::{
        Reach,
        Staff,
        Standing,
        Told,
    },
    messages::{
        mailroom::{
            Instead,
            Line,
            Mailroom,
        },
        record::{
            Ending,
            MergeLine,
            MessageId,
            Record,
            Sent,
            Settling,
            Wake,
            What,
        },
        room::Room,
    },
    msg::{
        wait::Hearing,
        window::Window,
    },
};

/// What reads whether a pull request merged or closed, and how a workflow run stands: an ask parked until one that ended,
/// or an item on the owner's list, would wait for nothing.
pub trait Settlements: Send + Sync {
    /// How `pr` merged or closed, as GitHub reads it now; none while it is open.
    fn settled(&self, pr: &PullRequestRef) -> Result<Option<Ending>, Refusal>;

    /// How `pr` settled, a merge with its head and its commit, as GitHub reads it now; none while it is open.
    fn settling(&self, pr: &PullRequestRef) -> Result<Option<Settling>, Refusal>;

    /// How `run` stands, as GitHub reads it now.
    fn run(&self, run: &RunRef) -> Result<RunStand, Refusal>;
}

/// What finds a credential in a message's text.
pub trait Secrets: Send + Sync {
    /// The first credential-shaped string in `text`, shortened, or none.
    fn secret(&self, text: &str) -> Option<String>;

    /// `reason` as others read it and a log keeps it. Refused where it is empty, long, takes more than one line or holds a
    /// credential.
    fn reason(&self, reason: &str) -> Result<String, Refusal> {
        let reason = reason.trim();
        if reason.is_empty() {
            return Err(Refusal::new("the reason says why, in words: it is empty."));
        }
        if !reason.is_one_line() {
            return Err(Refusal::new(
                "the reason is one line: others read it in a notice.",
            ));
        }
        TooLong::check(reason)?;
        match self.secret(reason) {
            Some(found) => Err(Refusal::new(format!(
                "the reason holds a credential ({found}); the log keeps every reason."
            ))),
            None => Ok(reason.to_owned()),
        }
    }

    /// `why`, or that its words are left out where they hold a credential.
    fn clean(&self, why: String) -> String {
        match self.secret(&why) {
            Some(_) => {
                "The answer holds a credential, so its words are left out.".to_owned()
            }
            None => why,
        }
    }

    /// `seen` without the words of an answer that holds a credential.
    fn without_secrets(&self, seen: Seen) -> Seen {
        match seen {
            Seen::NotDone { why } => Seen::NotDone {
                why: self.clean(why),
            },
            Seen::Waits { on, why } => Seen::Waits {
                on,
                why: self.clean(why),
            },
            Seen::Unknown { why, until } => Seen::Unknown {
                why: self.clean(why),
                until,
            },
            seen @ (Seen::Done { .. } | Seen::Runs { .. }) => seen,
        }
    }
}

impl Secrets for Settings {
    fn secret(&self, text: &str) -> Option<String> {
        self.now().config.approvals.secret(text)
    }
}

/// The `msg.send` answer, and `queue.resolve`'s.
#[derive(Clone)]
pub struct Sending {
    /// The mailroom the message is logged in.
    pub room: Arc<Room>,
    /// The staff that names its recipients.
    pub staff: Arc<dyn Staff>,
    /// What finds a credential in the text, which refuses it.
    pub secrets: Arc<dyn Secrets>,
    /// What reads whether a pull request a park waits on merged or closed already.
    pub settlements: Arc<dyn Settlements>,
    /// What keeps a recipient's wait from the message: the owner's hold, a person's stop, a watcher's wake.
    pub hearing: Arc<dyn Hearing>,
    /// The time the message is logged at.
    pub clock: Arc<dyn Clock + Send + Sync>,
    /// The roles the company has, where a message to one of co's own that it lacks goes to the manager, and what the
    /// members never take: a message to a role passes over one it keeps.
    pub settings: Settings,
}

impl Sending {
    /// Refused when the text is empty or holds a credential.
    pub(crate) fn check(&self, text: &str) -> Result<(), Refusal> {
        if text.trim().is_empty() {
            return Err(Refusal::new("the message is empty."));
        }
        match self.secrets.secret(text) {
            Some(found) => Err(Refusal::new(format!(
                "the message holds a credential ({found}); the log keeps every message's text."
            ))),
            None => Ok(()),
        }
    }
}

impl Answer<SendRoute> for Sending {
    /// Checks the text and reads the staff before the mailroom's lock; under it, only the resend check, the choice of
    /// recipient, the append and the look at which recipients' waits are parked run. A recipient counts as rung when
    /// the message prompts, a wait of its was parked, which the append wakes, and nothing keeps that wait from it. The
    /// same text to the same address within [`RESENT`](crate::messages::RESENT), unanswered, is the earlier message:
    /// nothing is written, and its recipients are rung again.
    fn answer(&self, asking: &Asking, ask: Outgoing) -> Result<SentTo, Refusal> {
        let reach = match Reach::typed(&ask.address).is_none() {
            true => {
                let reach = self.staff.reach()?;
                self.to_no_worker(asking, &ask.address, &reach)?;
                Some(reach)
            }
            false => None,
        };
        self.send(asking, ask, None, reach)
            .map(|logged| logged.sent)
    }
}

/// The ask a message names to resolve for its sender: an answer to it, or its hand to another member.
pub(crate) struct Resolves {
    /// The ask.
    pub(crate) id: MessageId,
    /// The session the answer to it goes to, which returns asks parked until its answer; none for a hand, which goes to
    /// the member its address names.
    pub(crate) answers: Option<String>,
    /// Whether it is the recipient's own message to the sender: an answer to it asks nothing back even where it is no
    /// open ask.
    pub(crate) own: bool,
    /// Whether it is a comment of the owner's about a task or a row, which a manager may answer for a team lead.
    pub(crate) comment: bool,
    /// The files that go with the answer.
    pub(crate) files: Vec<Attached>,
}

/// The owner's word that a message answers.
struct Answered {
    /// Its number.
    word: WordId,
    /// Whether it is a comment, as [`Resolves::comment`] tells.
    comment: bool,
}

/// The members whose chats could come to a research, by session.
#[derive(Default)]
struct Comers {
    /// Those at work: the first of them who is free goes on with it.
    awake: Vec<String>,
    /// Those at rest, where nobody is at work: the question waits for them.
    asleep: Vec<PassedOver>,
}

/// A message as it was logged.
pub(crate) struct Logged {
    /// Who it reached.
    pub(crate) sent: SentTo,
    /// Whether it resolved an ask.
    pub(crate) resolved: bool,
}

impl Sending {
    /// The role that has the duties of `role`, one of co's own the company lacks, and its members but `sender`, who
    /// asks for another's work. The manager where that leaves nobody; none where the manager asks.
    fn stand_in<'r>(
        roles: &CompanyRoles,
        directory: &Directory,
        sender: &str,
        role: &'r str,
    ) -> Option<(&'r str, Vec<String>)> {
        let holder = roles.holder(role);
        if holder == role {
            return None;
        }
        [holder, MANAGER].into_iter().find_map(|holder| {
            let mut members = directory.resolve(holder).ok()?;
            members.retain(|member| member != sender);
            (!members.is_empty()).then_some((holder, members))
        })
    }

    /// Who could come to a question at `action`, a research; nobody for any other action. Refused where nobody ever could: the
    /// staff has none of that role, or the settings `set` have none of their chats change its conversation.
    fn comers(
        &self,
        reach: &Reach,
        action: &Action,
        set: &SettingsSet,
    ) -> Result<Comers, Refusal> {
        let mut comers = Comers::default();
        if !matches!(action.act, Act::Research(_)) {
            return Ok(comers);
        }
        let role = action.role.as_str();
        if reach.standing_in(role).next().is_none() {
            return Err(Refusal::new(format!(
                "the staff has no {}, so nobody would read {action}",
                called(role)
            )));
        }
        let exchanged = self.staff.exchanged(set)?;
        let mut able = reach
            .standing_in(role)
            .filter(|member| exchanged.contains(*member))
            .peekable();
        if able.peek().is_none() {
            return Err(Refusal::new(format!(
                "no {} has a chat that changes its conversation, so nobody would read {action}: `for` in {} names whose do. \
                 Write to {role} or to a member by name",
                called(role),
                Exchanges::FILE
            )));
        }
        for member in able {
            match reach.directory.resting(member) {
                Some(rest) => comers.asleep.push(rest),
                None => comers.awake.push(member.clone()),
            }
        }
        if !comers.awake.is_empty() {
            comers.asleep.clear();
        }
        Ok(comers)
    }

    /// Those of `awake` of whom the first free one goes on with the research that `sent` lies at; none where somebody works on it
    /// or no question waits there. Who asks there answers only where nobody else could.
    fn coming(&self, sent: &Sent, mut awake: Vec<String>) -> Vec<CompanySession> {
        let Some(action) = sent.action().filter(|_| !awake.is_empty()) else {
            return Vec::new();
        };
        let mut waiting = self.room.read(Mailroom::unrun_research).into_iter();
        let Some(asked) = waiting.find(|one| one.action == action) else {
            return Vec::new();
        };
        if awake.iter().any(|member| !asked.askers.contains(member)) {
            awake.retain(|member| !asked.askers.contains(member));
        }
        awake
            .iter()
            .filter_map(|member| member.parse().ok())
            .collect()
    }

    /// Logs `ask` from the asking member, resolving `resolves` for it. That ask is read under the mailroom's lock, so
    /// two resolutions of one ask never both land. An answer that resolves none is the same answer sent again, or goes
    /// out as a message of its own. A merge line for a pull request that is over is refused.
    pub(crate) fn send(
        &self,
        asking: &Asking,
        ask: Outgoing,
        mut resolves: Option<Resolves>,
        reach: Option<Reach>,
    ) -> Result<Logged, Refusal> {
        self.check(&ask.text)?;
        let (merge, acts, asks_back) = match &ask.kind {
            Kind::Ask(AnsweredBy::Merge(merge)) => {
                (Some(merge.clone()), Vec::new(), false)
            }
            Kind::Ask(AnsweredBy::Acts(acts)) if acts.is_empty() => {
                return Err(Refusal::new("an ask for acts names at least one"));
            }
            Kind::Ask(AnsweredBy::Acts(acts)) => (None, acts.clone(), false),
            Kind::Ask(AnsweredBy::Words) => (None, Vec::new(), true),
            Kind::Answer | Kind::Notice | Kind::Prompt | Kind::Offer => {
                (None, Vec::new(), false)
            }
        };
        if ask.address == OWNER_WORD && resolves.is_none() {
            return Err(Refusal::new(format!(
                "the owner reads only an answer to his word: name that message with --re, or ask the {}.",
                called(MANAGER)
            )));
        }
        Reach::reads(&ask.address)?;
        let typed = Reach::typed(&ask.address);
        if merge.is_some() && typed.is_some() {
            return Err(Refusal::new(format!(
                "a merge line goes to the {}, not to a piece of work",
                called(MANAGER)
            )));
        }
        if let Some(merge) = &merge {
            self.to_merge(merge)?;
        }
        let at: At = self.clock.now().into();
        let set = self.settings.now();
        let reach = match reach {
            Some(reach) => reach,
            None => self.staff.reach()?,
        };
        let answers = resolves
            .as_ref()
            .and_then(|resolves| resolves.answers.clone());
        let answer = answers.is_some();
        let word = resolves.as_ref().and_then(|resolves| {
            Some(Answered {
                word: resolves.answers.as_ref()?.parse().ok()?,
                comment: resolves.comment,
            })
        });
        let mut comers = Comers::default();
        let mut research = None;
        let (address, to) = match answers {
            Some(session) => (ask.address, vec![session]),
            None if let Some(typed) = typed => {
                let action = self.open_action(asking, typed)?;
                comers = self.comers(&reach, &action, &set)?;
                let member = asking.member.as_str();
                if self
                    .room
                    .read(|mailroom| mailroom.is_run_by(&action, member))
                {
                    return Err(Refusal::new(format!(
                        "you work on {action} yourself: nobody else would read it"
                    )));
                }
                let address = action.to_string();
                research =
                    Some(action).filter(|action| matches!(action.act, Act::Research(_)));
                (address.clone(), vec![address])
            }
            None => {
                let directory = &reach.directory;
                let (address, to) = match directory.resolve(&ask.address) {
                    Ok(to) => (ask.address.as_str(), to),
                    Err(refused) => Sending::stand_in(
                        &set.config.roles,
                        directory,
                        asking.member.as_str(),
                        &ask.address,
                    )
                    .ok_or(refused)?,
                };
                (directory.address(address).to_owned(), to)
            }
        };
        let Comers { awake, asleep } = comers;
        let asked = merge.as_ref().map(|merge| merge.pr.clone());
        let files = resolves
            .as_mut()
            .map(|resolves| mem::take(&mut resolves.files))
            .unwrap_or_default();
        let follows = resolves
            .as_ref()
            .filter(|resolves| resolves.own && matches!(ask.kind, Kind::Answer))
            .map(|resolves| resolves.id);
        let notice = matches!(ask.kind, Kind::Notice);
        let works_on = self.staff.works_on(asking.member.as_str())?;
        let sent = self.room.append(
            |mailroom| {
                // Another one may have come in since it was looked for.
                if let Some(research) = &research {
                    Sending::one_spelling(mailroom.researches(), research)?;
                }
                let holds = resolves
                    .as_ref()
                    .map(|resolves| resolves.holds(mailroom, asking.member.as_str()))
                    .transpose()?;
                let item = resolves.as_ref().map(|resolves| resolves.id);
                let line =
                    item.filter(|&id| notice && answer && mailroom.ends_merge_line(id));
                let member = asking.member.as_str();
                // Whoever asked for words may stand idle until they come.
                let is_awaited = line.is_none()
                    && item
                        .and_then(|id| mailroom.inbox(member).ask(id))
                        .is_some_and(|ask| mailroom.asks_for_words(ask));
                let wake = match ask.kind {
                    Kind::Prompt => Some(Wake::Now),
                    // An acknowledgement rides, where any other answer prompts its asker.
                    Kind::Notice if answer && !is_awaited => Some(Wake::Ride),
                    Kind::Ask(_) | Kind::Answer | Kind::Notice | Kind::Offer => None,
                };
                let mut ends = Vec::new();
                if let Some(word) = word {
                    reach.answers_word(&word, member, mailroom, &set.limits)?;
                    let resolved = item.filter(|_| holds == Some(true));
                    ends = mailroom.ends_word(word.word, member, resolved, at);
                }
                // The conversation that asks reads the answer, whichever row of its member's waits for it.
                let mut own = works_on.into_iter();
                let own = own.find(|action| mailroom.is_run_by(action, member));
                let from = own.or_else(|| {
                    mailroom.asks_from(member, ask.about.as_ref(), &ask.text)
                });
                let linked = Sent {
                    id: mailroom.next_id(),
                    at,
                    sender: asking.member.to_string(),
                    name: asking.name.to_string(),
                    to: Vec::new(),
                    address,
                    text: ask.text,
                    files,
                    meeting: None,
                    notice: matches!(ask.kind, Kind::Notice | Kind::Prompt),
                    no_deadline: false,
                    answer,
                    reply: resolves.map(|resolves| resolves.id),
                    asks_back,
                    acts,
                    from,
                    moved_from: None,
                    follows: None,
                    offer: matches!(ask.kind, Kind::Offer),
                    wake,
                    about: ask.about,
                    teller: None,
                };
                // At a head whose merge was started once, a person merges.
                let is_new = |merge: &MergeAsk| {
                    let head = merge.sha.parse::<Sha>();
                    head.is_ok_and(|head| !mailroom.was_self_merged(&merge.pr, &head))
                };
                let linked = match merge
                    .as_ref()
                    .is_some_and(|merge| merge.by_itself.is_some() && is_new(merge))
                    && mailroom.self_merge().is_some()
                    && to.iter().all(|member| reach.directory.is_manager(member))
                {
                    // The daemon merges it, and tells the managers what is left to them.
                    true => Sent {
                        wake: Some(Wake::Ride),
                        ..linked
                    },
                    false => linked,
                };
                let readers = |sent: &Sent| -> Result<Vec<CompanySession>, Refusal> {
                    match sent.action() {
                        Some(action) => {
                            let runner = mailroom.runner(&action).map(str::to_owned);
                            Reach::sessions(runner.as_slice())
                        }
                        None => Reach::sessions(&sent.to),
                    }
                };
                let earlier = mailroom.repeated(&linked);
                let draft = match holds {
                    Some(true) if line.is_some() => linked.unlinked(line),
                    Some(false) if earlier.is_none() => linked.unlinked(follows),
                    _ => linked,
                };
                match earlier.or_else(|| mailroom.repeated(&draft)) {
                    Some(earlier) => Ok((
                        Vec::new(),
                        (earlier.clone(), readers(earlier)?, Vec::new()),
                    )),
                    None => {
                        let Dispatched { to, passed_over } = match Sent::waits_at(&to) {
                            true => Dispatched {
                                to,
                                passed_over: asleep,
                            },
                            false => {
                                reach.recipients(&draft, to, mailroom, &set.limits)?
                            }
                        };
                        let sent = Sent { to, ..draft };
                        let sessions = readers(&sent)?;
                        let line = merge.map(|merge| {
                            Record::MergeLine(MergeLine {
                                id: sent.id,
                                by: sent.sender.clone(),
                                pr: merge.pr,
                                sha: merge.sha,
                                tested_on: Some(merge.tested_on),
                                unnamed: merge.unnamed,
                                by_itself: merge.by_itself,
                                what: What::said(&sent.text),
                            })
                        });
                        let records = [Record::Sent(sent.clone())]
                            .into_iter()
                            .chain(line)
                            .chain(ends)
                            .collect();
                        Ok::<_, Refusal>((records, (sent, sessions, passed_over)))
                    }
                }
            },
            |_, (sent, sessions, passed_over)| {
                let parked: Vec<bool> = sessions
                    .iter()
                    .map(|member| sent.prompts() && self.room.parked(member.as_str()))
                    .collect();
                (sent, sessions, passed_over, parked)
            },
        );
        let (sent, sessions, passed_over, parked) = sent.map_err(|e| {
            e.or(|e| Refusal::new(format!("the message did not log: {e}")))
        })?;
        if let Some(pr) = &asked {
            self.settled_meanwhile(pr);
        }
        let rests = |member: &CompanySession| reach.directory.resting(member.as_str());
        // Judged with no lock held, and only for a parked wait or a member at rest: a stop is read from the members' transcripts.
        let judged = parked.contains(&true)
            || sessions.iter().any(|member| rests(member).is_some());
        let company = judged.then(|| self.hearing.look());
        let sleeps = |member: &CompanySession| {
            let rest = rests(member)?;
            let asleep = company
                .as_ref()
                .is_some_and(|company| company.asleep(member));
            asleep.then(|| {
                format!(
                    "asleep: it {}, and reads this once `co staff rest {} --end` ends that",
                    rest.limit, rest.name
                )
            })
        };
        // When `member`'s parked wait has the message due; none where something but a quiet window keeps it back.
        let opens = |member: &CompanySession| {
            let company = company.as_ref().filter(|company| {
                company.heard(member, &sent) && !company.kept(member)
            })?;
            let window = Window {
                quiet: company.quiet(member),
                rushes: |sent: &Sent| company.rushes(sent),
            };
            self.room
                .read(|mailroom| window.due(mailroom.inbox(member.as_str()).unread()))
                .or(Some(at))
        };
        let unopened = self.unopened(&sent, &sessions);
        let comes = self.coming(&sent, awake);
        let comes = comes.iter().map(|one| reach.directory.name_of(one));
        let comes = comes.collect();
        let to = sessions
            .into_iter()
            .zip(parked)
            .map(|(session, parked)| {
                let opens = if parked { opens(&session) } else { None };
                Recipient {
                    name: reach.directory.name_of(&session),
                    rang: opens.is_some_and(|opens| opens <= at),
                    due: opens.filter(|opens| *opens > at),
                    // A stop is judged only for a parked wait, so none is named here.
                    deaf: reach
                        .directory
                        .former
                        .contains_key(session.as_str())
                        .then(|| "off the staff: no member reads it".to_owned())
                        .or_else(|| sleeps(&session)),
                    session,
                }
            })
            .collect();
        Ok(Logged {
            resolved: sent.reply.is_some(),
            sent: SentTo {
                id: sent.id,
                to,
                action: sent.action(),
                unopened,
                passed_over,
                comes,
                draft: None,
                question: None,
                line: sent.follows.filter(|_| notice),
            },
        })
    }

    /// Refuses `address` where it names anybody but team leads and managers, and says where a message to them goes: the
    /// piece that the member's chat runs, or a question beside any row. Allowed where no chat of the role comes to such a
    /// question. One that names nobody is left to the send, which says who there is.
    pub(crate) fn to_no_worker(
        &self,
        asking: &Asking,
        address: &str,
        reach: &Reach,
    ) -> Result<(), Refusal> {
        Reach::reads(address)?;
        let directory = &reach.directory;
        let set = self.settings.now();
        let member = asking.member.as_str();
        let (address, to) = match directory.resolve(address) {
            Ok(to) => (address, to),
            Err(_) => {
                let holder =
                    Sending::stand_in(&set.config.roles, directory, member, address);
                match holder {
                    Some(holder) => holder,
                    None => return Ok(()),
                }
            }
        };
        let mut workers = to.iter().filter(|member| !directory.leads_work(member));
        let Some(worker) = workers.next() else {
            return Ok(());
        };
        let is_role = directory.is_role(address);
        let role = match directory.staff.get(worker) {
            _ if is_role => directory.address(address),
            Some(role) => CompanyRoles::position_of(role),
            None => "<role>",
        };
        // Where nobody comes to a question, a name or a role is the only way.
        if !reach.answers_beside(role, &self.staff.exchanged(&set)?) {
            return Ok(());
        }
        let research = format!(
            "A question or an order beside its work goes to `{role}/research/<task>/<row or subject>`, which a free one of the \
             role answers in a conversation of its own"
        );
        if is_role {
            return Err(Refusal::new(format!(
                "a message goes to a piece of work, not to a role. {research}."
            )));
        }
        let places = self.room.read(|mailroom| mailroom.places_of(worker));
        let name = directory.label(worker);
        // No conversation can be begun in its chat, so it reads no research.
        let research = match directory.launched.contains(worker) {
            true => format!(
                "A question or an order beside its work is a row whose owner is `only {name}`"
            ),
            false => research,
        };
        let own = worker == member;
        let now = match places.as_slice() {
            _ if own => "That is you.".to_owned(),
            [] => format!("{name} works on none now."),
            places => format!(
                "{name} works on {} now: send it there if it is about that.",
                places.join(" and ")
            ),
        };
        Err(Refusal::new(format!(
            "a message goes to a piece of work, not to a worker by name. {now} {research}."
        )))
    }

    /// Whom to write to about `action`, where nobody would read it there: `lead`, who leads its task now, or the manager
    /// where there is none or `asking` is that lead.
    fn lead_of(&self, asking: &Asking, lead: Option<&str>) -> Result<String, Refusal> {
        let lead = lead.filter(|lead| *lead != asking.member.as_str());
        Ok(match lead {
            Some(lead) => {
                let directory = self.staff.reach()?.directory;
                format!("{}, who leads its task", directory.label(lead))
            }
            None => format!("the {}", called(MANAGER)),
        })
    }

    /// The action that `typed` means, which a message may wait at. Refused where no plan holds its row or no task its
    /// request, where nobody takes it as a piece of work, and where nobody would read it there: it is over, a lead has
    /// it, or any other piece has neither a member nor an open seat of that role.
    fn open_action(
        &self,
        asking: &Asking,
        typed: NamedAction,
    ) -> Result<Action, Refusal> {
        let unknown = || {
            Refusal::new(format!(
                "{typed} is no work of a task: no plan has such a row, or no task links the request"
            ))
        };
        let action = self.staff.key(typed.clone())?.ok_or_else(unknown)?;
        let waits = match action.act {
            Act::Work(_)
            | Act::Review { .. }
            | Act::Cover(_)
            | Act::Draft { .. }
            | Act::Look(_)
            | Act::Research(_) => true,
            Act::Agree(_) | Act::Other { .. } => false,
        };
        let Told {
            standing,
            instead,
            lead,
        } = self.staff.told(&action, &self.settings.now())?;
        let lead = || self.lead_of(asking, lead.as_deref());
        if !waits {
            return Err(Refusal::new(format!(
                "a message waits at a row, at a research beside it, at its design, at a look at it or at a review of a request, and {typed} is \
                 none: write to {}",
                lead()?
            )));
        }
        match standing {
            Standing::Open => {}
            Standing::Over => {
                return Err(Refusal::new(format!(
                    "{typed} is over, so nobody would read it there: write to {}",
                    lead()?
                )));
            }
            Standing::Unknown => return Err(unknown()),
        }
        if let Act::Research(subject) = &action.act {
            self.is_written_as_known(&action, subject)?;
        }
        let is_leads = [MANAGER, TEAM_LEAD].contains(&action.role.as_str());
        match (&action.act, instead) {
            (Act::Work(_), Some(name)) => Err(Refusal::new(format!(
                "{name} has {typed}, and a lead is written to by name: send it to {name}"
            ))),
            (Act::Work(_), None) => Ok(action),
            _ if !is_leads && self.room.read(|mailroom| mailroom.goes_on(&action)) => {
                Ok(action)
            }
            (_, Some(name)) if is_leads => Err(Refusal::new(format!(
                "nobody reads {typed} now. {name} gave the last verdict there: send it to {name}"
            ))),
            (_, Some(name)) => Err(Refusal::new(format!(
                "nobody reads {typed} now, after the last verdict there, by {name}: write to {}",
                lead()?
            ))),
            (_, None) => Err(Refusal::new(format!(
                "nobody reads {typed}, and no seat of that role is open there: write to {}",
                lead()?
            ))),
        }
    }

    /// Refuses `research` on `subject` where only case tells its name from that of one that is known, or of a row: a disk may
    /// take the files of both for one.
    fn is_written_as_known(
        &self,
        research: &Action,
        subject: &Subtask,
    ) -> Result<(), Refusal> {
        let mut known = self.staff.researches()?;
        known.extend(self.room.read(Mailroom::researches));
        if known.contains(research) {
            return Ok(());
        }
        Sending::one_spelling(known, research)?;
        let rows = self.staff.rows(&subject.task)?.into_iter().map(|row| {
            let task = subject.task.clone();
            Action::research(research.role.clone(), Subtask { task, row })
        });
        Sending::one_spelling(rows.collect(), research)
    }

    /// Refused where `known` lacks `research` and holds one from which only case tells it.
    fn one_spelling(known: BTreeSet<Action>, research: &Action) -> Result<(), Refusal> {
        if known.contains(research) {
            return Ok(());
        }
        match known.into_iter().find(|one| one.is_miswritten(research)) {
            Some(meant) => Err(Refusal::new(format!(
                "{research} differs only in case from {meant}, which is known: write to that one, or take another name"
            ))),
            None => Ok(()),
        }
    }

    /// Where the answer that `by` gives to `asked` goes, which its sender asked from an action: there, while somebody goes on
    /// with it, and to the lead of its task once it is over or its review or draft has neither a member nor an open seat. None
    /// where the message was asked from no action, and where `by` would read it alone: then to its sender.
    pub(crate) fn answers_at(
        &self,
        asked: &Sent,
        by: &str,
    ) -> Result<Option<String>, Refusal> {
        let Some(from) = &asked.from else {
            return Ok(None);
        };
        let Some(action) = self.staff.key(NamedAction::Key(from.clone()))? else {
            return Ok(None);
        };
        let Told { standing, lead, .. } =
            self.staff.told(&action, &self.settings.now())?;
        let goes_on = |mailroom: &Mailroom| {
            mailroom
                .goes_on(&action)
                .then(|| !mailroom.is_run_by(&action, by))
        };
        let lead = || lead.filter(|lead| lead != by);
        Ok(match standing {
            Standing::Open => match self.room.read(goes_on) {
                Some(others) => others.then(|| action.to_string()),
                None => lead(),
            },
            Standing::Over => lead(),
            Standing::Unknown => None,
        })
    }

    /// The messages `sent`'s text cites by id that its sender or one of its recipients cannot open. One the sender
    /// cannot open counts whoever got it, so the answer tells the sender nothing of mail not its own. A cited line the
    /// log does not read is left out, logged, as the message went out.
    fn unopened(&self, sent: &Sent, to: &[CompanySession]) -> Vec<MessageId> {
        let readers = || {
            iter::once(sent.sender.as_str()).chain(to.iter().map(CompanySession::as_str))
        };
        let opens = |cited: &Line| -> Result<bool, Refusal> {
            let cited = cited.message().map_err(Refusal::of)?;
            for member in readers() {
                if !self.room.opens(member, &cited)? {
                    return Ok(false);
                }
            }
            Ok(true)
        };
        MessageId::cited(&sent.text)
            .into_iter()
            .filter(|&id| {
                let line = self.room.read(|mailroom| mailroom.line(id));
                match line.as_ref().map(opens).transpose() {
                    Ok(opens) => !opens.unwrap_or_default(),
                    Err(error) => {
                        tracing::warn!(%error, %id, "msg.send: a message the text cites did not read");
                        false
                    }
                }
            })
            .collect()
    }
}

/// Whom a message goes to, and the members of its role whose limits kept it from them.
pub(crate) struct Dispatched {
    /// Its recipients.
    pub(crate) to: Vec<String>,
    /// The members passed over.
    pub(crate) passed_over: Vec<PassedOver>,
}

impl Reach {
    /// The action that `address` names, as a person types it; none for one of members.
    pub(crate) fn typed(address: &str) -> Option<NamedAction> {
        address
            .contains(['/', '#'])
            .then(|| address.parse().ok())
            .flatten()
    }

    /// Refuses `address` where it is a task from a chat or the watcher: neither reads a message.
    pub(crate) fn reads(address: &str) -> Result<(), Refusal> {
        if address == WATCHER {
            return Err(Refusal::new(format!(
                "{WATCHER} reads no message: do what its ask names, or say that you have it with `co msg taken <id>`."
            )));
        }
        let research = address.split_once("/research/");
        let name = research.and_then(|(_, on)| on.split_once('/'));
        if let Some((_, name)) = name
            && Reach::typed(address).is_none()
            && !Act::names_research(name)
        {
            return Err(Refusal::new(format!(
                "{name:?} names no research: its name has letters, digits, `.`, `-` and `_` of ASCII, begins with a letter or a \
                 digit, and has at most {} signs",
                Act::RESEARCH_NAME
            )));
        }
        match address.parse::<ChatTaskId>() {
            Ok(task) => Err(Refusal::new(format!(
                "{task} came from a chat, and nobody there reads a message: `co slack say {task} --body-file -` says something \
                 in its thread, and `co msg taken <id>` ends the ask of a task."
            ))),
            Err(_) => Ok(()),
        }
    }

    /// Each recipient's session id, or a refusal naming the first that has none, such as a task row's member written
    /// by name before members had ids: the daemon's inboxes are keyed by session, so it could never be read. The owner,
    /// whom an answer goes to by the word it answers, has none.
    pub(crate) fn sessions(to: &[String]) -> Result<Vec<CompanySession>, Refusal> {
        to.iter()
            .filter(|member| member.parse::<WordId>().is_err())
            .map(|member| {
                member.parse().map_err(|e| {
                    Refusal::new(format!("recipient {member} has no session id: {e}"))
                })
            })
            .collect()
    }

    /// Refuses the answer of `member` to the owner's word `answered` where somebody else gives it, as
    /// [`Mailroom::answers_instead`] tells. A manager stands in for a team lead at a comment, and whoever
    /// the word reached for one who left the staff or whom `limits` keep off.
    fn answers_word(
        &self,
        answered: &Answered,
        member: &str,
        mailroom: &Mailroom,
        limits: &StaffLimits,
    ) -> Result<(), Refusal> {
        let &Answered { word, comment } = answered;
        let directory = &self.directory;
        let stands_in = |asked: &str| {
            directory.left(asked).is_some()
                || limits.off(directory.label(asked)).is_some()
                || comment && directory.is_manager(member) && directory.leads_work(asked)
        };
        let instead = mailroom
            .answers_instead(word, member, stands_in)
            .map_err(Refusal::of)?;
        let why = match instead {
            None => return Ok(()),
            Some(Instead::Answered(by)) => format!(
                "{word} is answered by {} already, and the owner gets one answer",
                directory.label(&by)
            ),
            Some(Instead::Piece { place, runner }) => {
                let who = runner.as_deref().map(|runner| directory.label(runner));
                format!(
                    "{} answers {word}, and the owner gets one answer: write to {place} what it should say",
                    who.unwrap_or("whoever takes the piece on")
                )
            }
            Some(Instead::Asked(asked)) => {
                let name = directory.label(&asked);
                format!(
                    "{name} answers {word}, and the owner gets one answer: write to {name} what it should say"
                )
            }
        };
        Err(Refusal::new(why))
    }

    /// The standing members in the position `role`, by session.
    fn standing_in(&self, role: &str) -> impl Iterator<Item = &String> {
        let staff = self.directory.staff.iter();
        staff
            .filter(move |(_, has)| CompanyRoles::position_of(has) == role)
            .map(|(member, _)| member)
    }

    /// Whether a question beside a row is read in the position `role`: a member of it has one of the chats `exchanged`.
    fn answers_beside(&self, role: &str, exchanged: &BTreeSet<String>) -> bool {
        self.standing_in(role)
            .any(|member| exchanged.contains(member))
    }

    /// Where a question for the role of `research` goes: there, where the chat of a member of that role is one of `exchanged`,
    /// which alone come to it; else to the role. Refused, with the form that works, where such a chat would come and the row can
    /// name no research, or only case tells its name from that of one of `known`; and where `roles` has that role and nobody
    /// holds it.
    pub fn asks_at(
        &self,
        research: &Action,
        exchanged: &BTreeSet<String>,
        known: BTreeSet<Action>,
        roles: &CompanyRoles,
    ) -> Result<String, Refusal> {
        let role = research.role.as_str();
        if self.answers_beside(role, exchanged) {
            if let Some(on) = research.act.row()
                && !Act::names_research(&on.row)
            {
                return Err(Refusal::new(format!(
                    "`{}` can name no research, so nobody would read the question there: ask it without `--to`, and send it to \
                     `{role}/research/{}/<subject>` under a name of its own",
                    on.row, on.task
                )));
            }
            Sending::one_spelling(known, research)?;
            return Ok(research.to_string());
        }
        if roles.holder(role) == role && self.directory.holders(role).is_empty() {
            return Err(Refusal::new(format!(
                "nobody is {}, so nobody would read it",
                called(role)
            )));
        }
        Ok(role.to_owned())
    }

    /// The recipients of `draft`'s address, which names the members `to`: a role with standing members takes its work
    /// there, one free member at a time; a role without them still reaches every
    /// holder in an open task.
    /// A member of the role that was put to rest or whose `limits` keep it from the message is passed over, and so is one who wrote a pull request
    /// that an ask links, while another can take it. Refused when a recipient,
    /// or every standing member of the role, is passed over. A member that is off gets no message, and one to
    /// it alone is refused; only an answer to its own ask goes to it, which closes that ask for the answerer.
    pub(crate) fn recipients(
        &self,
        draft: &Sent,
        to: Vec<String>,
        mailroom: &Mailroom,
        limits: &StaffLimits,
    ) -> Result<Dispatched, Refusal> {
        let to = if draft.answer {
            to
        } else {
            self.but_off(to, limits)?
        };
        let address = draft.address.as_str();
        let standing: Vec<&str> = to
            .iter()
            .map(String::as_str)
            .filter(|member| self.directory.staff.contains_key(*member))
            .collect();
        if self.directory.is_role(address) && address != MANAGER && !standing.is_empty() {
            let over = |member: &str| {
                limits
                    .over(self.directory.label(member), Work::Message(&draft.text))
                    .or_else(|| self.directory.resting(member))
            };
            let mut passed_over: Vec<PassedOver> =
                standing.iter().filter_map(|member| over(member)).collect();
            let able: Vec<&str> = standing
                .into_iter()
                .filter(|member| over(member).is_none())
                .collect();
            if able.is_empty() {
                let kept: Vec<String> =
                    passed_over.iter().map(PassedOver::to_string).collect();
                let holders = self.directory.holders(address);
                let rests = holders
                    .into_iter()
                    .any(|member| self.directory.resting(member).is_some());
                let end = match rests {
                    true => {
                        " One at rest reads it once `co staff rest <name> --end` ends that."
                    }
                    false => "",
                };
                return Err(Refusal::new(format!(
                    "no standing {} takes this: {}; send it to the {}.{end}",
                    called(address),
                    kept.join("; "),
                    called(MANAGER)
                )));
            }
            // Its author answers an ask on a change only where nobody else of the role can: a message begins no conversation, so
            // the one that wrote the change would read it. A review is called by its seat, which begins one.
            let wrote = |member: &str| {
                let pr = self.directory.wrote(member, &draft.text)?;
                Some(PassedOver {
                    name: self.directory.label(member).parse().ok()?,
                    limit: format!("wrote {pr}"),
                })
            };
            let (authors, others): (Vec<&str>, Vec<&str>) = able
                .iter()
                .partition(|member| !draft.notice && wrote(member).is_some());
            let able = match others.is_empty() {
                true => able,
                false => {
                    passed_over.extend(authors.into_iter().filter_map(wrote));
                    others
                }
            };
            let one = mailroom.dispatch(&able);
            return Ok(Dispatched {
                to: one.map(str::to_owned).into_iter().collect(),
                passed_over,
            });
        }
        Ok(Dispatched {
            to,
            passed_over: Vec::new(),
        })
    }

    /// Those of `to` that `limits` do not keep off; refused when that leaves none.
    pub fn but_off(
        &self,
        to: Vec<String>,
        limits: &StaffLimits,
    ) -> Result<Vec<String>, Refusal> {
        let off = |member: &String| limits.off(self.directory.label(member));
        let refused = to.iter().find_map(off).map(|limit| {
            Refusal::new(format!(
                "{} is off ({}): no message goes to it.",
                limit.member, limit.reason
            ))
        });
        let on: Vec<String> = to
            .into_iter()
            .filter(|member| off(member).is_none())
            .collect();
        match refused {
            Some(refused) if on.is_empty() => Err(refused),
            _ => Ok(on),
        }
    }
}
