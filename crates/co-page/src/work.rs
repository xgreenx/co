//! `page.work`: the conversation in which a row is built or a request is read, as it goes on: what its member was asked,
//! what they write and what they do. Each answer is the whole of it, judged anew, and nothing of it is stored or logged.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    path::PathBuf,
    sync::Arc,
};

use co_core::{
    At,
    Body,
    Build,
    ChangeName,
    CompanyRoles,
    MANAGER,
    MemberName,
    PullRequestRef,
    Refusal,
    Repo,
    TEAM_LEAD,
    TaskId,
    WATCHER,
    WordId,
    daemon::{
        Route,
        Serves,
    },
};
use co_ledger::Projects;
use co_messages::{
    members::KeptStaff,
    messages::{
        record::{
            MessageId,
            Sent,
        },
        room::Room,
    },
};
use co_session::{
    steps::{
        Did,
        Step,
        Steps,
        Tool,
    },
    transcript::Transcript,
};
use co_shown::{
    Passage,
    Screens,
};
use co_store::{
    action::Action,
    order::Subtask,
    roster::Roster,
    task::{
        Task,
        Tasks as _,
    },
};
use jiff::{
    SignedDuration,
    Timestamp,
};
use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    decisions::Places,
    reader::Reader,
};

/// How long before a member had a piece an ask for hidden work still counts as held then, where nothing says that it ended:
/// a seat that one member alone can fill stays theirs for hours.
const HELD: SignedDuration = SignedDuration::from_hours(24);

/// `page.work`: the work on one piece, live.
pub struct WorkRoute;

impl WorkRoute {
    /// How many lines one answer holds, the newest ones.
    pub const MOST: usize = 500;
}

impl Route for WorkRoute {
    const NAME: &'static str = "page.work";
    type Ask = Ask;
    type Answer = Work;
    const WRITES: bool = false;
}

/// Which piece's work is asked for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Ask {
    /// That on a row.
    Row(OfRow),
    /// The review of a request by one member.
    Review(OfReview),
}

/// A row of a plan.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OfRow {
    /// The row.
    pub row: Subtask,
}

/// The seat of a reader.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OfReview {
    /// The request or change under review.
    pub change: ChangeName,
    /// Who reads it.
    pub reader: MemberName,
}

/// What the page shows of the work on a piece.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Work {
    /// The conversation.
    Chat(Chat),
    /// Nobody works on it: nobody has it, or no conversation was begun for whoever took it yet.
    Nobody,
    /// The row has ended, or nobody of that name has the seat.
    Over,
    /// It is never shown.
    NotShown(Why),
}

/// Why the work on a piece is not shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Why {
    /// A team lead or the manager has it, whose one conversation is of every task.
    Lead,
    /// Its conversation knows more than this piece, or nothing tells that it does not.
    Several,
    /// It is work that the page never names, or such work was done beside it.
    Hidden,
    /// Its member runs another program than Claude Code.
    Elsewhere,
    /// Its conversation is gone.
    Unread,
}

/// The conversation of a piece, the oldest line first.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Chat {
    /// Who has the piece.
    pub who: String,
    /// Whether their chat runs it.
    #[serde(flatten)]
    pub stands: Stands,
    /// Since when the lines are told: a review's since its seat was taken, a row's since its conversation began. None
    /// where nobody knows when that was.
    pub since: Option<At>,
    /// Its newest lines, at most [`WorkRoute::MOST`].
    pub lines: Vec<ChatLine>,
    /// Whether there are earlier ones: more than an answer holds, or some before the conversation began.
    pub more: bool,
    /// How many of its lines could not be read.
    pub broken: usize,
}

/// Whether a chat goes on in a conversation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stands {
    /// A chat runs it since then.
    Runs(At),
    /// No chat does since its last line; none before the first.
    Rests(Option<At>),
}

/// One line of the chat.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatLine {
    /// When.
    pub at: At,
    /// What.
    #[serde(flatten)]
    pub what: Doing,
}

/// What a line of the chat tells.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Doing {
    /// The member was asked something.
    Asked {
        /// By whom.
        by: Shown,
        /// The words, where they are about this piece; none for any other message.
        text: Option<Shown>,
    },
    /// The member wrote this.
    Said {
        /// The text.
        text: Shown,
    },
    /// The member ran a command.
    Ran {
        /// What for, in the member's words; none where they gave none.
        text: Option<Shown>,
    },
    /// The member opened a file.
    Read {
        /// Its name.
        file: Shown,
    },
    /// The member changed a file.
    Changed {
        /// Its name.
        file: Shown,
    },
    /// The member searched files or tools.
    Searched,
    /// The member looked at the web.
    Browsed,
    /// The member had a subagent do something.
    Delegated,
    /// The member used another tool.
    Used,
}

/// A text as the page may show it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Shown {
    /// The text.
    Text(Passage),
    /// It is held back.
    Held,
}

/// Where the route reads who has which seat.
pub trait Seats: Send + Sync {
    /// Every seat that a member has now. Refused until the seats were first looked at since the daemon started.
    fn taken(&self) -> Result<Vec<TakenSeat>, Refusal>;
}

/// A seat that a member has.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TakenSeat {
    /// The request or change.
    pub change: ChangeName,
    /// Its task.
    pub task: String,
    /// The member's session, or the role that was asked.
    pub to: String,
    /// The member's name.
    pub name: Option<String>,
    /// Since when.
    pub since: At,
    /// What the member was asked with.
    pub text: String,
}

/// Where the route reads which conversation is that of a piece.
pub trait Lies: Send + Sync {
    /// Where the conversation lies that the daemon began for one piece alone, whose action has these `names`, by the staff log
    /// `roster`. Refused while another one lies in its place for a summary, and while either is on its way.
    fn of(&self, roster: &Roster, names: &[Action]) -> Result<Lie, Refusal>;
}

/// Where the conversation of a piece lies.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Lie {
    /// No conversation was given the piece.
    Nowhere,
    /// The one that was given it knows more than that, or may.
    WithOthers,
    /// It is gone.
    Gone,
    /// Here.
    Here(Lain),
}

/// A conversation where it lies. Of two looks that find the same, no other one lay there between them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lain {
    /// Its transcript.
    pub file: PathBuf,
    /// What the disk knows that by.
    pub inode: u64,
    /// The chat that was the last to go on in it, by its member's session.
    pub session: String,
    /// Since when that chat runs it; none while none does.
    pub runs: Option<At>,
    /// When the daemon last laid a conversation in that chat.
    pub laid: Option<At>,
    /// When it began empty; none where nobody knows.
    pub began: Option<At>,
}

/// The `page.work` route's handler.
pub struct Works {
    /// Who has which seat.
    pub seats: Arc<dyn Seats>,
    /// Where the conversations lie.
    pub lies: Arc<dyn Lies>,
    /// The tasks and the members.
    pub staff: Arc<KeptStaff>,
    /// The messages.
    pub room: Arc<Room>,
    /// Where each answer gets the judge of what it shows.
    pub screens: Arc<dyn Screens>,
    /// The build, which names each project's repositories.
    pub build: Build,
}

/// A line before it is judged.
struct Raw {
    at: Timestamp,
    what: RawWhat,
}

enum RawWhat {
    Asked { by: String, text: Option<String> },
    Did(Did),
}

impl RawWhat {
    fn into_text(self) -> Option<String> {
        match self {
            RawWhat::Asked { text, .. } | RawWhat::Did(Did::Ran(text)) => text,
            RawWhat::Did(Did::Said(text) | Did::Read(text) | Did::Changed(text)) => {
                Some(text)
            }
            RawWhat::Did(Did::Used(_)) => None,
        }
    }
}

/// A time in which a member had the piece.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Had {
    member: String,
    from: Timestamp,
    until: Timestamp,
}

impl Had {
    fn holds(&self, at: At) -> bool {
        let at = Timestamp::from(at);
        self.from <= at && at < self.until
    }
}

/// What was asked while a piece was worked on.
struct Mail {
    /// The messages that lie at the piece and that no earlier work on it read, the oldest first.
    here: Vec<Sent>,
    /// Those to each member who had it.
    own: Vec<Own>,
}

/// The messages to a member by its name.
struct Own {
    /// The time in which it had the piece, and what it did after that while the conversation that is told went on.
    had: Had,
    /// Since when it had it in that conversation.
    since: Timestamp,
    /// The messages to it.
    sent: Vec<Sent>,
    /// The asks that it answered before that.
    answered: BTreeSet<MessageId>,
}

/// The piece that is asked for, as the store tells it.
struct Piece {
    task: Arc<Task>,
    /// Its action, under each name by which a conversation was given it.
    actions: Vec<Action>,
    /// The texts that name it beside its task: a row with its line, or a request.
    names: Vec<String>,
    /// Who has it, by name.
    who: String,
    /// Everybody who had it, the last one last.
    had: Vec<Had>,
    /// The seat, of a review.
    seat: Option<TakenSeat>,
}

/// The store as one look found it.
struct Look {
    roster: Arc<Roster>,
    tasks: Vec<Arc<Task>>,
    places: Places,
    reader: Reader,
}

impl Own {
    /// Notes a message to the member or from it.
    fn hears(&mut self, sent: &Sent) {
        let at = Timestamp::from(sent.at);
        let is_held = self.since.duration_since(at) <= HELD;
        if sent.sender == self.had.member {
            if at < self.since {
                self.answered.extend(sent.reply);
            }
        } else if sent.to.contains(&self.had.member) && is_held && at < self.had.until {
            self.sent.push(sent.clone());
        }
    }
}

impl OfReview {
    fn names(&self, seat: &TakenSeat) -> bool {
        seat.change == self.change && seat.name.as_deref() == Some(self.reader.as_str())
    }
}

impl Look {
    /// Whether an ask for hidden work lies at the piece, or a member had one in hand while it had the piece: it came then, or no
    /// answer and no verdict on a request that it names ended it before. A notice asks for nothing, an offer of the watcher's too,
    /// nor does an answer.
    fn asked_hidden(&self, mail: &Mail) -> bool {
        let is_hidden = |sent: &Sent| {
            !sent.notice
                && (!sent.answer || sent.asks_back)
                && self.reader.screen.names([sent.text.as_str()], &[])
        };
        let in_hand = |own: &Own, sent: &Sent| {
            let at = Timestamp::from(sent.at);
            at >= own.since
                || !own.answered.contains(&sent.id)
                    && !PullRequestRef::linked(&sent.text)
                        .any(|pr| self.judged_between(&pr, at, own))
        };
        let of = |own: &Own| {
            let mut sent = own.sent.iter();
            sent.any(|sent| is_hidden(sent) && in_hand(own, sent))
        };
        mail.here.iter().any(is_hidden) || mail.own.iter().any(of)
    }

    /// Whether the member gave a verdict on `pr` after `from` and before it had the piece.
    fn judged_between(&self, pr: &PullRequestRef, from: Timestamp, own: &Own) -> bool {
        self.tasks.iter().any(|task| {
            let given = task
                .verdicts()
                .rev()
                .skip_while(|given| Timestamp::from(given.at) >= own.since);
            given
                .take_while(|given| Timestamp::from(given.at) >= from)
                .any(|given| {
                    task.member_id(given.session) == own.had.member
                        && given.body.subject.of(task).link() == Some(pr)
                })
        })
    }

    fn names(&self, task: &Task, texts: &[&str]) -> bool {
        let repos = self.places.of_task(&task.id).unwrap_or_default();
        let own = [task.id.as_str(), task.title.as_str()];
        let texts = own.into_iter().chain(texts.iter().copied());
        self.reader.screen.names(texts, repos)
    }

    /// Whether the member of `had` wrote in a task that the page never names while it had the piece, from `began` on. A line
    /// that cannot be written out is hidden too.
    fn wrote_hidden(&self, had: &Had, began: Timestamp) -> bool {
        self.tasks.iter().any(|task| {
            let since = task.events.iter().rev();
            let since = since
                .take_while(|event| Timestamp::from(event.at) >= had.from.max(began));
            let own = since.filter(|event| {
                had.holds(event.at) && task.member_id(&event.session) == had.member
            });
            own.map(|event| event.to_json())
                .any(|line| line.map_or(true, |line| self.names(task, &[&line])))
        })
    }
}

impl Piece {
    /// Where its messages lie.
    fn places(&self) -> Vec<String> {
        self.actions.iter().map(Action::place).collect()
    }

    /// When the work ended that came before the conversation which began at `began`: what nobody had read at the piece by then
    /// waited there for it. The first moment there is where none came before. A seat is anew with each of its readers and rounds.
    fn waits_since(&self, began: Timestamp) -> Timestamp {
        match &self.seat {
            None => {
                let ends = self.had.iter().map(|had| had.until);
                let ended = ends.filter(|until| *until <= began).max();
                ended.unwrap_or(Timestamp::MIN)
            }
            Some(seat) => seat.since.into(),
        }
    }

    /// Whether a message to a member is about this piece: it names the row, the request or the request's task.
    fn is_about(&self, sent: &Sent) -> bool {
        match &self.seat {
            None => sent
                .text
                .split(|sign: char| !(sign.is_alphanumeric() || "/-_.".contains(sign)))
                .any(|word| word.trim_end_matches('.') == self.names[0]),
            Some(seat) => {
                sent.text == seat.text
                    || seat.change.pull_request().is_some_and(|pr| {
                        PullRequestRef::linked(&sent.text).any(|linked| linked == *pr)
                    })
                    || TaskId::named_in(&sent.text)
                        .any(|task| task.as_str() == self.task.id)
            }
        }
    }

    /// Its lines, the oldest first: the call of a review, the messages of `mail` at the piece or about it, any other that
    /// reached the chat which runs its conversation as `lain` tells, and `steps`. The owner's comments stand in the chat of the
    /// piece.
    fn lines(&self, mail: Mail, lain: &Lain, steps: Vec<Step>) -> Vec<Raw> {
        let here = mail.here.into_iter().map(|sent| (sent.id, (sent, true)));
        let mut told: BTreeMap<MessageId, (Sent, bool)> = here.collect();
        for Own {
            had, since, sent, ..
        } in mail.own
        {
            let runs = lain.runs.filter(|_| lain.session == had.member);
            for sent in sent {
                let is_about = self.is_about(&sent);
                let is_since = Timestamp::from(sent.at) >= since;
                if is_since && (is_about || runs.is_some_and(|runs| sent.at >= runs)) {
                    told.entry(sent.id).or_insert((sent, is_about));
                }
            }
        }
        told.retain(|_, (sent, _)| sent.sender.parse::<WordId>().is_err());
        let mail: Vec<(Sent, bool)> = told.into_values().collect();
        let mut lines = Vec::new();
        if let Some(seat) = &self.seat
            && !seat.text.is_empty()
            && !mail.iter().any(|(sent, _)| sent.text == seat.text)
        {
            lines.push(Raw {
                at: seat.since.into(),
                what: RawWhat::Asked {
                    by: WATCHER.to_owned(),
                    text: Some(seat.text.clone()),
                },
            });
        }
        lines.extend(mail.into_iter().map(|(sent, is_about)| Raw {
            at: sent.at.into(),
            what: RawWhat::Asked {
                text: is_about.then_some(sent.text),
                by: sent.name,
            },
        }));
        lines.extend(steps.into_iter().map(|step| Raw {
            at: step.at,
            what: RawWhat::Did(step.did),
        }));
        lines.sort_by_key(|line| line.at);
        lines
    }
}

impl Works {
    /// The store as it is now.
    fn look(&self) -> Result<Look, Refusal> {
        let projects = Projects::of(&self.build)?;
        let roster = self.staff.members_now()?.roster;
        let (places, tasks) = self
            .staff
            .read(|index, _| (Places::of(index, projects), index.shared()))?;
        Ok(Look {
            roster,
            tasks,
            places,
            reader: Reader::of(&self.staff, &*self.screens)?,
        })
    }

    /// The piece of `ask`, or the answer where there is none whose work is shown.
    fn piece(&self, ask: &Ask, look: &Look) -> Result<Result<Piece, Work>, Refusal> {
        match ask {
            Ask::Row(OfRow { row }) => self.row(row, look),
            Ask::Review(of) => self.review(of, look),
        }
    }

    fn row(&self, row: &Subtask, look: &Look) -> Result<Result<Piece, Work>, Refusal> {
        let hidden = Ok(Err(Work::NotShown(Why::Hidden)));
        let found = look.tasks.iter().find(|task| task.id == row.task.as_str());
        let Some(task) = found else {
            return hidden;
        };
        let plan = self.staff.store().plan(&task.id).map_err(Refusal::of)?;
        let Some(line) = plan.every().iter().find(|one| one.id() == row.row) else {
            return hidden;
        };
        let names = vec![row.to_string(), row.row.clone(), line.line.clone()];
        if look.names(task, &[&names[0], &names[1], &names[2]]) {
            return hidden;
        }

        let (mut had, mut last) = (Vec::<Had>::new(), None);
        for (_, event) in task.events_of(&row.row) {
            let at = Timestamp::from(event.at);
            if let Some(open) = had.last_mut().filter(|had| had.until == Timestamp::MAX) {
                open.until = at;
            }
            if let Body::Taken(taken) = &event.body {
                had.push(Had {
                    member: task.member_id(&taken.member).to_owned(),
                    from: at,
                    until: Timestamp::MAX,
                });
            }
            last = Some(&event.body);
        }
        if line.ended() {
            return Ok(Err(Work::Over));
        }
        // Once it was let go, its conversation goes on in a chat that may begin anything else, until that changes it.
        let Some(Body::Taken(taken)) = last else {
            return Ok(Err(Work::Nobody));
        };
        // A conversation is given the row in the role that its member has on the staff.
        let member = look.roster.by_session(task.member_id(&taken.member));
        let role = member.map_or(&taken.role, |member| &member.role);
        let position = CompanyRoles::position_of(role);
        let action = Action::work(position, row.clone());
        if let Some(why) = Why::of_member(look, &taken.name, position) {
            return Ok(Err(Work::NotShown(why)));
        }
        Ok(Ok(Piece {
            task: Arc::clone(task),
            actions: vec![action],
            names,
            who: taken.name.clone(),
            had,
            seat: None,
        }))
    }

    fn review(&self, of: &OfReview, look: &Look) -> Result<Result<Piece, Work>, Refusal> {
        let seats = self.seats.taken()?;
        let Some(seat) = seats.into_iter().find(|seat| of.names(seat)) else {
            return Ok(Err(Work::Over));
        };
        // The first who holds it where a role was asked; none once they left.
        let directory = &look.reader.directory;
        let members = directory.resolve(&seat.to).unwrap_or_default();
        let Some(member) = members.into_iter().next() else {
            return Ok(Err(Work::Over));
        };
        let change = seat.change.to_string();
        let task = look.tasks.iter().find(|task| task.id == seat.task);
        // Nothing tells what a task is that does not read.
        let Some(task) = task.filter(|task| !look.names(task, &[&change])) else {
            return Ok(Err(Work::NotShown(Why::Hidden)));
        };
        let role = look.roster.by_session(&member);
        let position = role.map_or("", |one| CompanyRoles::position_of(&one.role));
        if let Some(why) = Why::of_member(look, of.reader.as_str(), position) {
            return Ok(Err(Work::NotShown(why)));
        }
        let names = task.names_of(&seat.change);
        let roster = &look.roster;
        // Other members review the same change, and it is known by the name that it had as the review was taken.
        let is_own = |action: &Action| {
            let mut kept_by = roster.kept_by(action);
            kept_by.any(|keeper| roster.last_in(keeper) == Some(member.as_str()))
                || roster
                    .holding(action)
                    .iter()
                    .any(|one| one.session == member)
        };
        let given = roster.given().into_iter();
        let own = given.filter(|one| one.reviews(&names).is_some() && is_own(one));
        let actions: Vec<Action> = own.cloned().collect();
        if actions.is_empty() {
            return Ok(Err(Work::NotShown(Why::Several)));
        };
        Ok(Ok(Piece {
            task: Arc::clone(task),
            actions,
            names: vec![change],
            who: of.reader.to_string(),
            had: vec![Had {
                member,
                from: seat.since.into(),
                until: Timestamp::MAX,
            }],
            seat: Some(seat),
        }))
    }

    /// What was asked at `piece` and of each member who `had` it in the conversation that began at `began`, and for [`HELD`]
    /// before.
    fn mail(
        &self,
        piece: &Piece,
        had: Vec<Had>,
        began: Timestamp,
    ) -> Result<Mail, Refusal> {
        let unread = |_| Refusal::new("the messages do not read");
        let places = piece.places();
        let (written, lines) = self
            .room
            .read(|mailroom| (mailroom.written(), mailroom.lines_at(&places)));
        let waits = piece.waits_since(began);
        // One that was read before was read in an earlier conversation.
        let waited = lines
            .iter()
            .filter(|(_, read)| read.is_none_or(|read| Timestamp::from(read) >= waits));
        let here = waited.map(|(line, _)| line.message());
        let here = here.collect::<Result<_, _>>().map_err(unread)?;
        let own = had.into_iter().map(|had| Own {
            since: had.from.max(began),
            had,
            sent: Vec::new(),
            answered: BTreeSet::new(),
        });
        let mut own: Vec<Own> = own.collect();
        let oldest = own.iter().map(|own| own.since).min().unwrap_or(began);
        let oldest = oldest.checked_sub(HELD).unwrap_or(Timestamp::MIN);
        let members: BTreeSet<String> =
            own.iter().map(|own| own.had.member.clone()).collect();
        let members: Vec<&str> = members.iter().map(String::as_str).collect();
        written
            .newest_of(&members, |sent| {
                let is_in = Timestamp::from(sent.at) >= oldest;
                if is_in {
                    own.iter_mut().for_each(|own| own.hears(&sent));
                }
                is_in
            })
            .map_err(unread)?;
        Ok(Mail { here, own })
    }

    /// The work that `ask` names. The store, the list of what is hidden and the place of the conversation are read again
    /// after its transcript, so a change during a long read is in the answer, or there is none.
    pub(crate) fn work(&self, ask: &Ask) -> Result<Work, Refusal> {
        let again = || Refusal::new("the work changed its place meanwhile; ask again");
        let look = self.look()?;
        let first = match self.piece(ask, &look)? {
            Ok(piece) => piece,
            Err(work) => return Ok(work),
        };
        let lie = self.lies.of(&look.roster, &first.actions)?;
        let since = |piece: &Piece, lain: &Lain| {
            let seat = piece.seat.as_ref().map(|seat| seat.since);
            seat.or(lain.began)
        };
        let lain = match &lie {
            Lie::Here(lain) => lain,
            // It was taken a moment ago.
            Lie::Nowhere if first.seat.is_none() => return Ok(Work::Nobody),
            Lie::Nowhere | Lie::WithOthers => {
                return Ok(Work::NotShown(Why::Several));
            }
            Lie::Gone => return Ok(Work::NotShown(Why::Unread)),
        };
        let told = since(&first, lain);
        let began = told.map_or(Timestamp::MIN, Timestamp::from);
        let steps = Transcript::at(lain.file.clone())
            .steps(began, WorkRoute::MOST)
            .map_err(|error| {
                let kind = error.kind();
                Refusal::new(format!("the conversation does not read: {kind}"))
            })?;

        let look = self.look()?;
        let piece = match self.piece(ask, &look)? {
            Ok(piece) => piece,
            Err(work) => return Ok(work),
        };
        if piece.actions != first.actions
            || since(&piece, lain) != told
            || self.lies.of(&look.roster, &piece.actions)? != lie
        {
            return Err(again());
        }
        let Steps { mut steps, broken } = steps.ok_or_else(again)?;
        // Who sums the conversation up in its member's place writes into it, and had the piece at no time.
        steps.retain(|step| {
            let by = look.roster.lent_to(&piece.actions, step.at);
            by.is_none_or(|by| piece.had.iter().any(|had| had.member == by))
        });

        // Whoever let the piece go writes in its conversation still until the daemon takes that from the chat: up to the last
        // line, or until the chat that runs it now got it. So long all that they did and were asked counts.
        let last = steps.last().map(|step| step.at);
        let end = last.map_or(Timestamp::MIN, |at| {
            at.checked_add(SignedDuration::from_secs(1)).unwrap_or(at)
        });
        let had = piece.had.iter().filter(|had| had.until > began);
        let had = had.map(|had| {
            let others = lain.runs.filter(|_| lain.session != had.member);
            let left = others.map_or(end, |runs| end.min(runs.into()));
            Had {
                until: had.until.max(left),
                ..had.clone()
            }
        });
        let had: Vec<Had> = had.collect();
        let wrote_hidden = had.iter().any(|had| look.wrote_hidden(had, began));
        let mail = self.mail(&piece, had, began)?;
        if wrote_hidden || look.asked_hidden(&mail) {
            return Ok(Work::NotShown(Why::Hidden));
        }

        let is_emptied = lain.began.is_some_and(|at| Timestamp::from(at) > began);
        let mut lines = piece.lines(mail, lain, steps);
        let over = lines.len().saturating_sub(WorkRoute::MOST);
        let shown = lines.split_off(over);
        let mut judge = Judge {
            reader: &look.reader,
            about: [&piece.names[0], &piece.task.id, &piece.task.title],
            repos: look.places.of_task(&piece.task.id).unwrap_or_default(),
            // The last text left out is what the first line shown stands under.
            before: lines
                .into_iter()
                .rev()
                .find_map(|line| line.what.into_text())
                .unwrap_or_default(),
        };
        Ok(Work::Chat(Chat {
            who: piece.who,
            stands: lain
                .runs
                .map_or(Stands::Rests(last.map(At::from)), Stands::Runs),
            since: told,
            lines: shown.into_iter().map(|line| judge.line(line)).collect(),
            more: over > 0 || is_emptied,
            broken,
        }))
    }
}

impl Why {
    /// Why no work of the member `name` in `position` is shown; none where it may be.
    fn of_member(look: &Look, name: &str, position: &str) -> Option<Why> {
        if [TEAM_LEAD, MANAGER].contains(&position) {
            return Some(Why::Lead);
        }
        let member = look.roster.member(name);
        member
            .is_some_and(|member| member.is_launched())
            .then_some(Why::Elsewhere)
    }
}

/// Judges the lines of a chat, each whole and with the last text before it, so that a name split over the two shows in
/// neither the second nor any later one.
struct Judge<'j> {
    reader: &'j Reader,
    /// The row or the request, its task and that task's title.
    about: [&'j str; 3],
    repos: &'j [Repo],
    before: String,
}

impl Judge<'_> {
    fn judged(&self, text: &str) -> Shown {
        let [change, task, title] = self.about;
        let above = [change, task, title, self.before.as_str()];
        Passage::of(text, &above, &self.reader.screen, self.repos)
            .map_or(Shown::Held, Shown::Text)
    }

    fn text(&mut self, text: String) -> Shown {
        let shown = self.judged(&text);
        self.before = text;
        shown
    }

    fn line(&mut self, Raw { at, what }: Raw) -> ChatLine {
        let what = match what {
            RawWhat::Asked { by, text } => Doing::Asked {
                by: self.judged(&by),
                text: text.map(|text| self.text(text)),
            },
            RawWhat::Did(Did::Said(text)) => Doing::Said {
                text: self.text(text),
            },
            RawWhat::Did(Did::Ran(text)) => Doing::Ran {
                text: text.map(|text| self.text(text)),
            },
            RawWhat::Did(Did::Read(file)) => Doing::Read {
                file: self.text(file),
            },
            RawWhat::Did(Did::Changed(file)) => Doing::Changed {
                file: self.text(file),
            },
            RawWhat::Did(Did::Used(Tool::Search)) => Doing::Searched,
            RawWhat::Did(Did::Used(Tool::Web)) => Doing::Browsed,
            RawWhat::Did(Did::Used(Tool::Helper)) => Doing::Delegated,
            RawWhat::Did(Did::Used(Tool::Other)) => Doing::Used,
        };
        ChatLine {
            at: at.into(),
            what,
        }
    }
}

impl Serves for Works {
    type Route = WorkRoute;
    type Error = Refusal;

    fn serve(&self, ask: Ask) -> Result<Work, Refusal> {
        self.work(&ask)
    }
}
