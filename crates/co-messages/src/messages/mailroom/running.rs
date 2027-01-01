//! The mail of actions: who works on which, what waits at each, and who reads it there.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    mem,
};

use co_core::{
    ChangeName,
    CompanyRoles,
    DEVELOPER,
    PullRequestRef,
    RoleKey,
    TEAM_LEAD,
    TaskId,
    WATCHER,
};
use co_store::{
    action::{
        Act,
        Action,
    },
    order::Subtask,
    raised::TaskQuestions,
    roster::Roster,
};

use super::Mailroom;
use crate::{
    messages::{
        WatcherNotice,
        inbox::{
            Ask,
            Inbox,
        },
        left_open::Owed,
        record::{
            Awaited,
            Matter,
            MessageId,
            Sent,
        },
    },
    msg::{
        acted::{
            AskedAct,
            Named,
        },
        decisions::LogEnd,
    },
};

/// A research where a question or an answer waits and that nobody works on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AskedResearch {
    /// The research.
    pub action: Action,
    /// The sessions of those whose questions are open there: none gets a second view from itself.
    pub askers: BTreeSet<String>,
}

impl AskedResearch {
    /// Whether the member of `session` may answer there: who asks there may only where no other member of the role comes, now or
    /// once it is free. One whose conversation nobody wrote down does not, nor one of whose chat `comes` denies it.
    pub fn may_answer(
        &self,
        session: &str,
        roster: &Roster,
        comes: impl Fn(&str) -> bool,
    ) -> bool {
        let mut members = roster.members().iter();
        !self.askers.contains(session)
            || !members.any(|member| {
                CompanyRoles::position_of(&member.role) == self.action.role.as_str()
                    && roster.rest_of(&member.name).is_none()
                    && !self.askers.contains(&member.session)
                    && roster.running.contains_key(&member.session)
                    && comes(&member.session)
            })
    }
}

/// Who works on which action, and which reviews wait for a reader.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Runners {
    /// Each action that somebody works on, by its place.
    places: BTreeMap<String, Runs>,
    /// The places of the reviews and drafts whose seat is open to its role.
    open: BTreeSet<String>,
    /// The members whose chats are on their way to an action, by its place: they read there what waits once they are there.
    coming: BTreeMap<String, BTreeSet<String>>,
    /// By the place of a row that the owner gave to somebody else, the member before whose chat is still on it. The mail there
    /// is not theirs any more.
    leaving: BTreeMap<String, String>,
    /// What each member has, whatever its chat runs now.
    has: BTreeMap<String, BTreeSet<Action>>,
    /// The work that each request or change is of.
    works: BTreeMap<ChangeName, Action>,
    /// The workers whose chats change their conversation: none of them is written to by name.
    workers: BTreeSet<String>,
    /// Who leads each open task now.
    leads: BTreeMap<TaskId, String>,
    /// Who hears what is of no task.
    all_leads: Vec<String>,
}

/// An action, and whose chat runs it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Runs {
    action: Action,
    member: String,
}

impl Runners {
    /// Notes that the chat of `member` runs `action`. An action has one read mark, so of two members the first one noted
    /// reads its mail, and what the other asks is answered by name.
    pub fn runs(&mut self, action: Action, member: impl Into<String>) {
        let place = self.places.entry(action.place());
        place.or_insert_with(|| Runs {
            action,
            member: member.into(),
        });
    }

    /// Notes that a member of its role can take `action`, a review or a draft.
    pub fn opens(&mut self, action: &Action) {
        self.open.insert(action.place());
    }

    /// Notes that the chat of `member` goes on with `action` in another conversation than it runs now.
    pub fn comes(&mut self, action: &Action, member: impl Into<String>) {
        let coming = self.coming.entry(action.place()).or_default();
        coming.insert(member.into());
    }

    /// Notes that the chat of `member` is still on `action`, which the owner took off it: whoever has it now reads what
    /// waits there, and while there is none that chat does.
    pub fn leaves(&mut self, action: Action, member: impl Into<String>) {
        let place = action.place();
        let mut had = self.has.values().flatten();
        // A lead who has it is known by the place alone.
        let is_had =
            self.places.contains_key(&place) || had.any(|one| one.place() == place);
        match is_had {
            true => _ = self.leaving.insert(place, member.into()),
            false => self.runs(action, member),
        }
    }

    /// Notes that `member` has `action`, whether its chat runs it or not.
    pub fn has(&mut self, action: Action, member: impl Into<String>) {
        self.has.entry(member.into()).or_default().insert(action);
    }

    /// Notes that `change` is of the work `action`.
    pub fn builds(&mut self, change: ChangeName, action: Action) {
        self.works.insert(change, action);
    }

    /// Notes that nobody writes to `member` by name.
    pub fn is_worker(&mut self, member: impl Into<String>) {
        self.workers.insert(member.into());
    }

    /// Notes that `lead` leads `task`.
    pub fn leads(&mut self, task: TaskId, lead: impl Into<String>) {
        self.leads.insert(task, lead.into());
    }

    /// Notes who hears what is of no task: the team leads at work, or a manager for them.
    pub fn all_leads(&mut self, leads: Vec<String>) {
        self.all_leads = leads;
    }

    /// The work that `change` is of; none for one of no row that somebody has.
    pub fn work_of(&self, change: &ChangeName) -> Option<&Action> {
        self.works.get(change)
    }

    /// Each action with a member whose chat runs it.
    pub fn all(&self) -> impl Iterator<Item = (&Action, &str)> {
        let all = self.places.values();
        all.map(|one| (&one.action, one.member.as_str()))
    }

    /// Whose chat runs what lies at `place`.
    fn at(&self, place: &str) -> Option<&str> {
        self.places.get(place).map(|one| one.member.as_str())
    }

    /// The places of what the chat of `member` runs.
    pub(crate) fn places_of(&self, member: &str) -> impl Iterator<Item = &str> {
        let own = self.places.iter();
        let own = own.filter(move |(_, one)| one.member == member);
        own.map(|(place, _)| place.as_str())
    }
}

impl Mailroom {
    /// Takes `runners` from now on; whether mail that is unread or open changed hands with it, or all of them are known for
    /// the first time. `staff` is how far the staff log was read for it; none while the seats of the reviews are not known
    /// yet.
    pub(crate) fn run(&mut self, runners: Runners, staff: Option<LogEnd>) -> bool {
        let first = self.staff.is_none() && staff.is_some();
        self.staff = staff;
        let before = mem::replace(&mut self.runners, runners);
        let mut inboxes = self.index.inboxes.iter();
        let moved = inboxes.any(|(address, inbox)| {
            Action::is_named(address)
                && !inbox.is_empty()
                && before.at(address) != self.runners.at(address)
        });
        let moved = first || moved;
        self.turns += u64::from(moved);
        moved
    }

    /// The staff log as far as it is known here who runs what; none while nobody told it yet.
    pub(crate) fn runs_as_of(&self) -> Option<&LogEnd> {
        self.staff.as_ref()
    }

    /// Whether it is known who works on what.
    pub fn knows_runners(&self) -> bool {
        self.staff.is_some()
    }

    /// The asks at `action` that somebody read there and nobody answered, the oldest first: whoever takes it in a
    /// conversation that does not hold them reads them so.
    pub fn owed_at(&self, action: &Action) -> Vec<Owed> {
        let inbox = self.index.inboxes.get(&action.place());
        let open = inbox.into_iter().flat_map(Inbox::open);
        open.filter(|ask| ask.read.is_some())
            .map(|ask| Owed::from(&ask.sent))
            .collect()
    }

    /// The work that `change` is of; none for one of no row that somebody has.
    pub(crate) fn work_of(&self, change: &ChangeName) -> Option<&Action> {
        self.runners.work_of(change)
    }

    /// The one review or draft that `member` has of what `named` tells, whatever its chat runs now.
    pub(crate) fn seat_on(
        &self,
        member: &str,
        named: &BTreeSet<Named>,
    ) -> Option<&Action> {
        let own = self.runners.has.get(member)?;
        let mut seats = own.iter().filter(|action| {
            let change = action.act.change();
            change.is_some_and(|change| named.contains(&Named::Request(change.clone())))
        });
        let only = seats.next()?;
        seats.next().is_none().then_some(only)
    }

    /// `notice`, which is for `member`, of its request `pr`: it lies at the work on that where the member has it.
    pub(crate) fn of_request(
        &self,
        notice: WatcherNotice,
        member: &str,
        pr: &PullRequestRef,
    ) -> WatcherNotice {
        let work = self.work_of(&pr.clone().into());
        match work.filter(|work| self.holder(work) == Some(member)) {
            Some(work) => notice.at_piece(work),
            None => self.placed(notice, &BTreeSet::from([pr.clone().into()]), None),
        }
    }

    /// `notice`, which is for one member: where that is a worker, it lies at the one piece of theirs that `named` tells, else it
    /// goes to the lead of `task`, or of a row in `named`, else to every lead. A lead hears it too while the seats of the reviews
    /// are not known yet.
    pub(crate) fn placed(
        &self,
        notice: WatcherNotice,
        named: &BTreeSet<Named>,
        task: Option<&TaskId>,
    ) -> WatcherNotice {
        let [member] = notice.to.as_slice() else {
            return notice;
        };
        if !self.runners.workers.contains(member) {
            return notice;
        }
        if let Some(piece) = self.piece_on(member, named, &[]) {
            return notice.at_piece(&piece);
        }
        let of_row = named.iter().find_map(|named| match named {
            Named::Row(row) => Some(&row.task),
            Named::Request(_) => None,
        });
        let lead = task
            .or(of_row)
            .and_then(|task| self.runners.leads.get(task));
        let to = lead
            .map_or_else(|| self.runners.all_leads.clone(), |lead| vec![lead.clone()]);
        let address = match to.as_slice() {
            [] => return notice,
            [lead] => lead.clone(),
            _ => TEAM_LEAD.to_owned(),
        };
        WatcherNotice {
            address,
            to,
            ..notice
        }
    }

    /// `notice`, which is for who sent `asked`, of that message: it lies where its sender still reads what they sent it from, else
    /// where [`Mailroom::placed`] lays it by that piece, or by what the message names.
    pub(crate) fn of_asked(&self, notice: WatcherNotice, asked: &Sent) -> WatcherNotice {
        match &asked.from {
            Some(from) if self.is_read_by(from, &asked.sender) => notice.at_piece(from),
            Some(from) => self.beside(notice, from),
            None => self.placed(notice, &Named::in_text(&asked.text), None),
        }
    }

    /// `notice`, which is for one member, of the piece `action`, which that member may not work on: it is laid by the row or
    /// the change of it.
    fn beside(&self, notice: WatcherNotice, action: &Action) -> WatcherNotice {
        let row = action.act.row();
        let change = action.act.change().cloned().map(Named::from);
        let named = row.cloned().map(Named::Row).into_iter().chain(change);
        self.placed(notice, &named.collect(), row.map(|row| &row.task))
    }

    /// `notice`, which is for one member, of `item` on the owner's list: at the row that its question is about, or the work on its
    /// request, where the member has that.
    pub(crate) fn of_item(&self, notice: WatcherNotice, item: &Awaited) -> WatcherNotice {
        let mut named: BTreeSet<Named> =
            item.link.iter().cloned().map(Named::from).collect();
        if let Some(open) = self.questions().on_item(item.n)
            && let Some(row) = &open.question.about.row
        {
            named.insert(Named::Row(Subtask {
                task: open.question.about.task.clone(),
                row: row.to_string(),
            }));
        }
        self.placed(notice, &named, self.task_of_item(item.n))
    }

    /// Whether the chat of a member runs `action` or is on its way to it.
    pub(crate) fn is_read(&self, action: &Action) -> bool {
        self.runner(action).is_some() || self.runners.coming.contains_key(&action.place())
    }

    /// The member whose chat runs `action`; none while nobody works on it.
    pub fn runner(&self, action: &Action) -> Option<&str> {
        self.runners.at(&action.place())
    }

    /// The places of what the chat of `member` runs, as a message to each is addressed.
    pub(crate) fn places_of(&self, member: &str) -> Vec<String> {
        let places = self.runners.places_of(member);
        places.map(str::to_owned).collect()
    }

    /// All that the chat of `member` runs now, in one conversation; none while it runs nothing.
    pub(crate) fn run_by(&self, member: &str) -> impl Iterator<Item = &Action> {
        let all = self.runners.all();
        all.filter_map(move |(action, one)| (one == member).then_some(action))
    }

    /// Whether the chat of `member` is on `action`, though the owner may have given that to somebody else.
    pub(crate) fn is_still_on(&self, action: &Action, member: &str) -> bool {
        let leaving = self.runners.leaving.get(&action.place());
        self.is_run_by(action, member) || leaving.is_some_and(|one| one == member)
    }

    /// The work on each row of `task` that a chat runs, with whose chat that is.
    pub(crate) fn run_in(&self, task: &TaskId) -> impl Iterator<Item = (&Action, &str)> {
        let all = self.runners.all();
        all.filter(
            move |(action, _)| matches!(&action.act, Act::Work(row) if row.task == *task),
        )
    }

    /// Whether `member` is a worker whose chat changes its conversation, to whom nobody writes by name.
    pub(crate) fn is_worker(&self, member: &str) -> bool {
        self.runners.workers.contains(member)
    }

    /// Whether the chat of `member` runs `action`.
    pub fn is_run_by(&self, action: &Action, member: &str) -> bool {
        self.runner(action) == Some(member)
    }

    /// Whether the chat of `member` runs `action`, or is on its way to the conversation of it.
    pub(crate) fn is_read_by(&self, action: &Action, member: &str) -> bool {
        let coming = self.runners.coming.get(&action.place());
        self.is_run_by(action, member)
            || coming.is_some_and(|coming| coming.contains(member))
    }

    /// Whether somebody reads what waits at `action`, or will once they take it or are there: the work on a row goes on until
    /// its end, as a research does, and a review or a draft while somebody has it or its seat is open. All do while it is not known yet who works on what.
    pub fn goes_on(&self, action: &Action) -> bool {
        let place = action.place();
        matches!(action.act, Act::Work(_) | Act::Research(_))
            || self.staff.is_none()
            || self.runners.open.contains(&place)
            || self.runners.coming.contains_key(&place)
            || self.runners.at(&place).is_some()
    }

    /// The action that `member` asks from: the one its chat runs of the row `about`, else the only one whose row or change
    /// `text` names, else the only one that it runs: that conversation asked. None where it runs several and names none.
    pub(crate) fn asks_from(
        &self,
        member: &str,
        about: Option<&Subtask>,
        text: &str,
    ) -> Option<Action> {
        let named = match about {
            Some(row) => BTreeSet::from([Named::Row(row.clone())]),
            None => Named::in_text(text),
        };
        let is_named = |action: &&Action| match &action.act {
            Act::Work(row) | Act::Draft { row, .. } | Act::Research(row) => {
                named.contains(&Named::Row(row.clone()))
            }
            Act::Review { change, .. } | Act::Cover(change) => {
                named.contains(&Named::Request(change.clone()))
            }
            // The row that a look is at names the work on it.
            Act::Agree(_) | Act::Look(_) | Act::Other { .. } => false,
        };
        let own = self.runners.all().filter(|(_, one)| *one == member);
        let own: Vec<&Action> = own.map(|(action, _)| action).collect();
        let named: Vec<&Action> = own.iter().copied().filter(is_named).collect();
        match (named.as_slice(), own.as_slice()) {
            ([only], _) | ([], [only]) => Some((*only).clone()),
            _ => None,
        }
    }

    /// The piece of `member`'s that `sent`, one of the watcher's to them, is about, and where it waits for whoever works on
    /// that: by what a field of it names, else by what its text does where no duty sent it, which says itself what it is
    /// about. None where [`Mailroom::piece_on`] knows none.
    pub fn piece_of(&self, member: &str, sent: &Sent) -> Option<Action> {
        let row = sent.teller.as_ref().and_then(|teller| match &teller.of {
            Some(Matter::Row(row)) => Some(Named::Row(row.clone())),
            Some(Matter::Message(_)) | None => None,
        });
        let fields = sent.acts.iter().map(AskedAct::on).chain(row);
        let mut named: BTreeSet<Named> = fields.collect();
        if named.is_empty() && sent.teller.is_none() {
            named = Named::in_text(&sent.text);
        }
        self.piece_on(member, &named, &sent.acts)
    }

    /// The one piece of `member`'s that `named` tells of, for a message that `acts` answer. None where that is no piece of
    /// theirs or more than one, for a review that their chat neither runs nor is on its way to, and while it is not known yet who works on what.
    pub fn piece_on(
        &self,
        member: &str,
        named: &BTreeSet<Named>,
        acts: &[AskedAct],
    ) -> Option<Action> {
        if !self.knows_runners() {
            return None;
        }
        // Its author may review it too: what waits for a verdict is of the review.
        let judges = acts.iter().any(|act| matches!(act, AskedAct::Verdict(_)));
        let is_work = |action: &&Action| {
            named.iter().any(|named| match (named, &action.act) {
                (Named::Row(named), Act::Work(row)) => named == row,
                (Named::Request(change), Act::Work(_)) => {
                    self.runners.work_of(change) == Some(*action)
                }
                _ => false,
            })
        };
        let is_review = |action: &&Action| {
            let change = action.act.change();
            change.is_some_and(|change| named.contains(&Named::Request(change.clone())))
                && self.is_read_by(action, member)
        };
        let own = self.runners.has.get(member)?;
        let mut pieces: Vec<&Action> = match judges {
            true => Vec::new(),
            false => own.iter().filter(is_work).collect(),
        };
        if pieces.is_empty() {
            pieces = own.iter().filter(is_review).collect();
        }
        match pieces.as_slice() {
            [only] => Some((*only).clone()),
            _ => None,
        }
    }

    /// Whether somebody has `row` and works on something else now.
    pub fn is_left(&self, row: &Subtask) -> bool {
        self.knows_runners()
            && self.runners.at(&row.to_string()).is_none()
            && self.holder(&Action::work(DEVELOPER, row.clone())).is_some()
    }

    /// The member that has `action`, whatever its chat runs now.
    pub fn holder(&self, action: &Action) -> Option<&str> {
        let place = action.place();
        let mut all = self.runners.has.iter();
        let holds = |own: &BTreeSet<Action>| own.iter().any(|own| own.place() == place);
        all.find_map(|(member, own)| holds(own).then_some(member.as_str()))
    }

    /// The first open ask that calls `member` to its seat of the change that has `names`, whatever it says: one of its own
    /// mail, or one that it read at `action`, though its chat may run something else by now, or will read there.
    pub fn called(
        &self,
        member: &str,
        action: Option<&Action>,
        names: &[ChangeName],
    ) -> Option<&Sent> {
        let calls = |sent: &&Sent| {
            let judges = sent.acts.iter().any(
                |act| matches!(act, AskedAct::Verdict(change) if names.contains(change)),
            );
            // No act of its reader's ends the call for a draft.
            let is_there = action.is_some() && sent.action().as_ref() == action;
            sent.is_call() && (judges || is_there)
        };
        let reads = action.is_some_and(|action| self.is_read_by(action, member));
        let read = |sent: &&Sent| reads || self.index.traffic.received(member, sent.id);
        let there = || {
            let inbox = self.index.inboxes.get(&action?.place())?;
            let open = inbox.open().map(|ask| &ask.sent);
            open.filter(calls).find(read)
        };
        let own = self.inbox(member).open().map(|ask| &ask.sent).find(calls);
        own.or_else(there)
    }

    /// The watcher's open asks that say `text`, wherever they lie, whether somebody works there or not.
    fn open_saying(&self, text: &str) -> impl Iterator<Item = &Ask> {
        let open = self.index.inboxes.values().flat_map(Inbox::open);
        open.filter(move |ask| ask.sent.sender == WATCHER && ask.sent.text == text)
    }

    /// The ids of the watcher's open asks that say `text`.
    pub(crate) fn asks_saying(&self, text: &str) -> BTreeSet<MessageId> {
        self.open_saying(text).map(|ask| ask.sent.id).collect()
    }

    /// Whether an ask of the watcher's that says `text` is open.
    pub fn is_asked(&self, text: &str) -> bool {
        self.open_saying(text).next().is_some()
    }

    /// Whether an ask of the watcher's that says `text` is open and nobody read it.
    pub fn is_asked_unread(&self, text: &str) -> bool {
        self.open_saying(text).any(|ask| ask.read.is_none())
    }

    /// How a message to whoever has `asks`, which lie at `address`, is addressed: by the member, or by the action's key, as
    /// the asks were.
    pub(crate) fn written_to(&self, address: &str, asks: &[MessageId]) -> String {
        let asked = || {
            let inbox = self.index.inboxes.get(address)?;
            inbox.ask(*asks.first()?)?.action()
        };
        asked().map_or_else(|| address.to_owned(), |action| action.to_string())
    }

    /// Who reads what `address` gets: the member itself, or the one whose chat runs the action; nobody for an action that
    /// nobody works on.
    pub(crate) fn reader<'a>(&'a self, address: &'a str) -> Option<&'a str> {
        match Action::is_named(address) {
            true => self.runners.at(address),
            false => Some(address),
        }
    }

    /// What waits in `inbox`, one of an action, for whoever works on it next: its open asks, and each unread message that
    /// asks nothing and prompts or answers.
    fn waiting<'a>(&'a self, inbox: &'a Inbox) -> impl Iterator<Item = &'a Sent> {
        let told = inbox.unread().filter(|sent| {
            (sent.prompts() || sent.answer) && !self.index.asked.contains(&sent.id)
        });
        inbox.open().map(|ask| &ask.sent).chain(told)
    }

    /// The open asks and the unread messages that prompt at an action nobody works on, with that action, by the time they
    /// were sent. None while it is not known yet who works on what.
    pub fn unrun(&self) -> Vec<(Action, &Sent)> {
        if self.staff.is_none() {
            return Vec::new();
        }
        let inboxes = self.index.inboxes.iter();
        let mut waiting: Vec<(Action, &Sent)> = inboxes
            .filter(|(address, _)| self.reader(address).is_none())
            .flat_map(|(_, inbox)| self.waiting(inbox))
            .filter_map(|sent| Some((sent.action()?, sent)))
            .collect();
        waiting.sort_by_key(|(_, sent)| sent.at);
        waiting
    }

    /// Each research among those actions where a question or an answer waits, the one that waits longest first: a notice alone
    /// has nobody come.
    pub fn unrun_research(&self) -> Vec<AskedResearch> {
        let mut all: Vec<AskedResearch> = Vec::new();
        for (action, sent) in self.unrun() {
            let is_open = self.is_open(sent.id);
            if !(sent.answer || is_open) || !matches!(action.act, Act::Research(_)) {
                continue;
            }
            let asker = is_open.then(|| sent.sender.clone());
            match all.iter_mut().find(|one| one.action == action) {
                Some(one) => one.askers.extend(asker),
                None => all.push(AskedResearch {
                    action,
                    askers: asker.into_iter().collect(),
                }),
            }
        }
        all
    }

    /// Each research that a message was sent to.
    pub(crate) fn researches(&self) -> BTreeSet<Action> {
        let addresses = self.index.inboxes.keys();
        let named = addresses.filter_map(|address| address.parse::<Action>().ok());
        named
            .filter(|action| matches!(action.act, Act::Research(_)))
            .collect()
    }

    /// Each action that an open ask or an unread message that prompts waits at, whoever works on it.
    pub fn waited_at(&self) -> BTreeSet<Action> {
        let inboxes = self.index.inboxes.iter();
        let inboxes = inboxes.filter(|(address, _)| Action::is_named(address));
        let waiting = inboxes.flat_map(|(_, inbox)| self.waiting(inbox));
        waiting.filter_map(Sent::action).collect()
    }

    /// The roles whose verdict on each change a member's open ask waits for at a review of theirs. An ask of the watcher's
    /// follows a seat and opens none.
    pub fn asked_verdicts(&self) -> BTreeMap<ChangeName, BTreeSet<RoleKey>> {
        let inboxes = self.index.inboxes.iter();
        let inboxes = inboxes.filter(|(address, _)| Action::is_named(address));
        let asks = inboxes.flat_map(|(_, inbox)| inbox.open());
        let mut called: BTreeMap<ChangeName, BTreeSet<RoleKey>> = BTreeMap::new();
        for sent in asks
            .map(|ask| &ask.sent)
            .filter(|sent| sent.sender != WATCHER)
        {
            let Some(action) = sent.action() else {
                continue;
            };
            if let Act::Review { change, .. } = action.act
                && sent.acts.contains(&AskedAct::Verdict(change.clone()))
            {
                called.entry(change).or_default().insert(action.role);
            }
        }
        called
    }

    /// The questions of `tasks`, and each row that a message waits at.
    pub fn told_of(&self, tasks: &[TaskId]) -> TaskQuestions {
        let rows = self.waited_at().into_iter();
        let rows = rows.filter_map(|action| match action.act {
            Act::Work(row) => Some(row),
            _ => None,
        });
        self.questions().of(tasks).with_asks_at(rows)
    }

    /// The action that the message `id` lies at; none for one to members.
    pub(crate) fn lies_at(&self, id: MessageId) -> Option<&str> {
        self.index.mailed.get(&id).map(String::as_str)
    }

    /// Whether the message `id` is `member`'s to end: sent to it, or to an action that its chat runs now.
    pub(crate) fn has(&self, member: &str, id: MessageId) -> bool {
        match self.lies_at(id) {
            Some(place) => self.runners.at(place) == Some(member),
            None => self.index.traffic.received(member, id),
        }
    }

    /// Whether the message `id` reached `member`: sent to it, or to an action that it runs or read the message at.
    pub fn reached(&self, member: &str, id: MessageId) -> bool {
        self.index.traffic.received(member, id) || self.has(member, id)
    }

    /// Whether somebody still owes the ask `id` an answer.
    pub(crate) fn is_open(&self, id: MessageId) -> bool {
        let mut inboxes = self.index.inboxes.values();
        inboxes.any(|inbox| inbox.ask(id).is_some())
    }
}
