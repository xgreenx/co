//! The reviewers' calls: who hears that a seat of a request is open, who gets it, how long they have it alone, and what
//! an author is told who asks a reviewer by hand.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
        HashMap,
    },
    fs,
    num::NonZeroUsize,
    ops::RangeInclusive,
    slice,
    sync::{
        Arc,
        Mutex,
        mpsc,
    },
    thread,
    time::Duration,
};

use co_core::{
    Answer as AuthorSays,
    Answered,
    At,
    Body,
    Build,
    ChangeName,
    ChangeOpened,
    ChangeShown,
    Clock,
    Config,
    Decision,
    Group,
    Left,
    Live,
    Message,
    PrCoworkers,
    PrJoined,
    PrLinked,
    PrMends,
    PrOutside,
    PrRow,
    PrSettled,
    PrState,
    PrTagged,
    Presence,
    PullRequestRef,
    Raised,
    Refusal,
    ReviewOwed,
    Scope,
    ScopePlaces,
    Sha,
    StaffLimits,
    StaffRow,
    Subject,
    Tags,
    TakeSaid,
    Taken,
    Verdict,
    WATCHER,
    company::OWNER_WORD,
};
use co_fixtures::{
    clock::Hands,
    github::{
        FakeGitHub,
        OWNER_LOGIN,
        app,
        ci_at,
    },
    movers::FoundLast,
    settings::{
        configured,
        settings,
    },
    tasks::{
        AT,
        HEAD,
        REPO,
        URL,
        blocker,
        commit_id,
        found,
        linked,
        pull,
        session,
        step,
        verdict_of,
    },
};
use co_github::{
    Head,
    Login,
    OpenPull,
    RollupState,
};
use co_ledger::{
    reviews::{
        ReviewStands,
        TellsReviews as _,
    },
    times::Waits,
};
use co_messages::{
    answer::Answer,
    doubles::{
        OpenPrs,
        Password,
        Unasked,
    },
    envelope::{
        AnsweredBy,
        Asking,
        Kind,
        MessageId,
        Outgoing,
        SentTo,
    },
    members::KeptStaff,
    messages::{
        mailroom::Mailroom,
        record::{
            PrHold,
            Record,
            Sent,
            Wake,
        },
        room::Part,
        taken::Taken as Marked,
    },
    msg::{
        acted::AskedAct,
        notices::WatcherSends,
        runs::Sitting as _,
    },
    send::Sending,
};
use co_store::{
    Does,
    Mover,
    action::Action,
    roster::{
        Assigned,
        Began,
        Change,
        Holds,
        Roster,
        SeatOf,
    },
    task::Step,
};
use co_watch::{
    attendance::Attendance,
    calls::{
        CallBoard,
        CallNews,
        CalledSends,
        Calls,
        Design,
        HearRoute,
        Idle,
        KnowsDesigns,
        KnowsIdle,
        KnowsSides,
        KnowsSizes,
        LeaveRoute,
        Looked,
        ReadingRoute,
        SeatTakes,
        Taken as TakenSeat,
    },
    duty::{
        Duty as _,
        Passed,
        news::Bell,
    },
    event::GitHubEvent,
    headchecks::HeadChecks,
    hook::Kind as EventKind,
    prs::Hears as _,
    recalls::{
        Push,
        Pushes,
    },
};

use crate::{
    covers::Asks,
    crowded::{
        Judge,
        open,
    },
    duties::Desk,
};

/// The staffed task (co-fixtures' `TaskFolder::staffed`), whose developer linked PR 9 on the 17th at 10:00.
pub(crate) const TASK: &str = "T-0001";
const LINKED: &str = "2026-12-17T10:00:00Z";
pub(crate) const NOW: &str = "2026-12-17T10:05:00Z";
pub(crate) const AUTHOR: &str = "local_developer";
pub(crate) const FIRST: &str = "local_peer";
pub(crate) const SECOND: &str = "local_second";
const THIRD: &str = "local_third";
pub(crate) const LEAD: &str = "local_team-lead";
const OTHER_LEAD: &str = "local_other-lead";
pub(crate) const ARCHITECT: &str = "local_architect";
const MANAGER: &str = "local_manager";
/// The request's next commit.
pub(crate) const NEXT: &str = "cccccccccccccccccccccccccccccccccccccccc";
/// A file that no seat but the usual two reads, and one that an architect reads too.
const PLAIN: &str = "src/menu.rs";
pub(crate) const DESIGN: &str = "build/roles.toml";

/// What the members do, as a test sets it.
#[derive(Clone, Default)]
pub(crate) struct Rows(pub(crate) Arc<Mutex<Vec<StaffRow>>>);

impl Attendance for Rows {
    fn rows(&self) -> Result<Vec<StaffRow>, Refusal> {
        Ok(self.0.lock().unwrap().clone())
    }
}

/// A request as GitHub tells it: its head, whether it is a draft, and what its checks came to there.
#[derive(Clone)]
pub(crate) struct Told {
    pub(crate) sha: &'static str,
    /// The login of the person who opened it; none for our App.
    pub(crate) by: Option<&'static str>,
    pub(crate) state: PrState,
    pub(crate) draft: bool,
    /// None where the head runs none.
    pub(crate) checks: Option<RollupState>,
    pub(crate) file: &'static str,
}

/// PR 9 at its first commit, ready, with its checks still running.
pub(crate) const READY: Told = Told {
    sha: HEAD,
    by: None,
    state: PrState::Open,
    draft: false,
    checks: Some(RollupState::Pending),
    file: PLAIN,
};

/// PR 9 at its first commit, ready, with its checks passed.
pub(crate) const PASSED: Told = Told {
    checks: Some(RollupState::Success),
    ..READY
};

/// PR 9 at its first commit while it is a draft.
pub(crate) const DRAFT: Told = Told {
    draft: true,
    ..READY
};

impl From<Told> for FakeGitHub {
    fn from(told: Told) -> FakeGitHub {
        let mut github = FakeGitHub::new();
        told.add(URL, &mut github);
        github
    }
}

impl Told {
    /// Has `github` tell it of the request at `url`.
    fn add(&self, url: &str, github: &mut FakeGitHub) {
        let told = self;
        github.add(url, told.sha, &[told.file]);
        let head = Head {
            sha: commit_id(told.sha),
            title: "Keys that turn".to_owned(),
            ready_since: "2026-12-17T08:00:00+00:00".parse().unwrap(),
            additions: 10,
            deletions: 2,
            files: 1,
            state: told.state,
            draft: told.draft,
            fork: false,
            author: told.by.map_or_else(app, Login::from),
            member: false,
            base: "main".into(),
            branch: "feature".to_owned(),
            deleted_base: None,
            asked: Vec::new(),
        };
        github.head_states.insert(url.into(), head);
        let mut ci = ci_at(told.sha, told.checks, "menu", "main");
        let named = match told.checks {
            Some(RollupState::Success) => &mut ci.passed,
            Some(RollupState::Pending) => &mut ci.running,
            _ => &mut ci.failing,
        };
        if told.checks.is_some() {
            named.push("ci".to_owned());
        }
        github.ci.insert(url.into(), ci);
    }
}

/// A desk with the staffed task, whose developer wrote PR 9, and the duty over it.
pub(crate) struct Seats {
    pub(crate) desk: Desk,
    rows: Rows,
    pub(crate) duty: Calls<FakeGitHub, Rows>,
    /// Whose move each request waits for.
    movers: Arc<FoundLast>,
}

impl Seats {
    /// GitHub answers as `github` does from now on, and nothing it told before stands.
    pub(crate) fn reads(&mut self, github: Arc<FakeGitHub>) {
        self.duty.carry = self.desk.carry(&github);
        let room = Arc::clone(&self.desk.room);
        self.duty.checks = Arc::new(HeadChecks::of(Arc::clone(&github), room));
        self.duty.github = github;
    }

    /// The work of every task but one is stopped.
    fn stops(&mut self) {
        let hold = Change::Held {
            at: NOW.parse::<jiff::Timestamp>().unwrap().into(),
            entry: "u-1".into(),
            words: "all but T-0999".into(),
            except: ["T-0999".to_owned()].into(),
        };
        self.desk.roster(hold, "staff hold");
    }

    /// The request is held by the architect, for the finding of `finder`.
    fn held(&self, finder: Option<&str>) {
        let hold = PrHold {
            pr: pull(URL),
            by: ARCHITECT.into(),
            at: "2026-12-17T10:00:00+00:00".parse().unwrap(),
            reason: "The index is missing.".into(),
            finder: finder.map(str::to_owned),
        };
        self.desk.room.add(vec![Record::PrHeld(hold)]).unwrap();
    }

    /// How the page shows the review of the request that `role` gives.
    pub(crate) fn stands(&self, role: &str) -> ReviewStands {
        let reviews = self.duty.board.reviews().remove(&pull(URL)).unwrap();
        let mut of_role = reviews.into_iter().filter(|one| one.group == [role]);
        of_role.next().unwrap().stands
    }

    /// `told` with a peer, a team lead, an architect and the manager, each at rest, and its author at work.
    pub(crate) fn of(told: Told) -> Seats {
        let desk = Desk::planned(&[]);
        desk.at(NOW);
        let mut config = Config::load(&Build::compiled()).unwrap();
        config.routing.reviewers_called =
            Some(LINKED.parse::<jiff::Timestamp>().unwrap().into());
        let rows = Rows::default();
        let github: Arc<FakeGitHub> = Arc::new(told.into());
        let staff = Arc::new(KeptStaff::of(Arc::clone(desk.store.reading())));
        let (news, board) = (
            CallNews::of(Arc::clone(&desk.room)),
            CallBoard::of(Live::default()),
        );
        let duty = Calls {
            staff,
            store: Arc::clone(&desk.store),
            sends: desk.duties.sends.clone(),
            checks: Arc::new(HeadChecks::of(Arc::clone(&github), Arc::clone(&desk.room))),
            carry: desk.carry(&github),
            github,
            settings: configured(config, StaffLimits::default()),
            attendance: rows.clone(),
            news,
            board,
            pushes: Pushes(desk.tasks.suite().root().join("told").join(Pushes::FILE)),
            sides: Arc::new(Other(Vec::new())),
            designs: Arc::new(NoDesigns),
            yes: Arc::new(Asks::of(false)),
            sizes: Arc::new(Sizes::default()),
            idle: Arc::new(Idling::default()),
            exchange: Bell::hung().0,
            seed: 0,
            looked: Looked::default(),
        };
        let seats = Seats {
            desk,
            rows,
            duty,
            movers: Arc::new(FoundLast::of(None)),
        };
        seats.is(AUTHOR, "developer", Presence::Working);
        seats.is(LEAD, "team-lead", Presence::Idle);
        seats.is(MANAGER, "manager", Presence::Idle);
        for (member, role) in [(FIRST, "developer"), (ARCHITECT, "architect")] {
            seats.desk.hire(member, &name(member), role);
            seats.is(member, role, Presence::Idle);
        }
        seats
    }

    /// [`Seats::of`], whose calls wait as `waits` says in `times.toml`.
    pub(crate) fn waiting(told: Told, waits: &str) -> Seats {
        let mut seats = Seats::of(told);
        let build = tempfile::tempdir().unwrap();
        let text = format!("[waits]\n{waits}\n");
        fs::write(build.path().join("times.toml"), text).unwrap();
        let waits = Waits::of(&Build::at(build.path())).unwrap();
        seats.duty.board = CallBoard::of(waits.into());
        seats
    }

    /// A second developer who may read it, in `state`.
    pub(crate) fn second(&self, called: &str, state: Presence) {
        self.desk.hire(SECOND, called, "developer");
        self.is(SECOND, "developer", state);
    }

    /// A second team lead at rest, whose task it is not.
    fn other_lead(&self) {
        self.desk.hire(OTHER_LEAD, &name(OTHER_LEAD), "team-lead");
        self.is(OTHER_LEAD, "team-lead", Presence::Idle);
    }

    /// The author links the requests `new`, each ready; GitHub tells all from 10 on beside PR 9.
    fn requests(&mut self, new: RangeInclusive<u64>) {
        self.requests_of(AUTHOR, new);
    }

    /// The same, linked by the member `by`.
    fn requests_of(&mut self, by: &str, new: RangeInclusive<u64>) {
        self.requests_like(&READY, by, new);
    }

    /// The same, GitHub telling of each what `told` says.
    pub(crate) fn requests_like(
        &mut self,
        told: &Told,
        by: &str,
        new: RangeInclusive<u64>,
    ) {
        let mut github = FakeGitHub::from(told.clone());
        for number in 10..=*new.end() {
            let url = URL.replace("/pull/9", &format!("/pull/{number}"));
            told.add(&url, &mut github);
            if new.contains(&number) {
                self.write(by, linked(&url));
            }
        }
        self.reads(Arc::new(github));
    }

    pub(crate) fn is(&self, session: &str, role: &str, state: Presence) {
        let mut rows = self.rows.0.lock().unwrap();
        rows.retain(|row| row.session != session);
        rows.push(StaffRow {
            session: session.into(),
            name: name(session),
            role: role.into(),
            hired: "2026-12-01".into(),
            state,
            since: None,
            unread: 0,
            woke: None,
            limits: Vec::new(),
            older_settings: false,
        });
    }

    /// GitHub tells `told` from now on, and an event of the request says that something moved.
    pub(crate) fn github(&mut self, told: Told) {
        self.reads(Arc::new(told.into()));
        self.duty.news.hear(&moved());
    }

    pub(crate) fn write(&self, by: &str, body: impl Into<Body>) {
        self.desk
            .tasks
            .append(TASK, &session(by), body.into(), None)
            .unwrap();
    }

    /// `by`'s verdict at [`HEAD`] in `role`.
    pub(crate) fn verdict(&self, by: &str, role: &str, decision: Decision) {
        self.found(by, role, decision, Vec::new());
    }

    /// The same, with `findings`.
    fn found(&self, by: &str, role: &str, decision: Decision, findings: Vec<Tags>) {
        let required: Vec<Group> = ["developer", "team-lead"]
            .map(|role| vec![role.to_owned()])
            .into();
        let verdict = Verdict {
            required: required.into(),
            name: name(by),
            findings,
            ..verdict_of(role, decision)
        };
        self.write(by, verdict);
    }

    /// The author opens the branch `brakes` as the change `C-0001`, which stands at `head` and needs an architect
    /// beside the developer and the team lead that every change needs.
    fn opens(&self, head: &str) {
        let change = "C-0001".parse().unwrap();
        self.write(
            AUTHOR,
            ChangeOpened {
                change,
                repo: pull(URL).repo,
                branch: "brakes".to_owned(),
                base: commit_id("b"),
                head: commit_id(head),
            },
        );
        let required: Vec<Group> = ["architect", "developer", "team-lead"]
            .map(|role| vec![role.to_owned()])
            .into();
        self.write(
            AUTHOR,
            Message {
                subject: Subject::Change(change).into(),
                sha: commit_id(head),
                role: "developer".into(),
                required: required.into(),
                name: name(AUTHOR),
            },
        );
    }

    /// The request is the design of a row, which an architect and a developer read.
    pub(crate) fn calls_designers(&self) {
        self.calls_all_but(&[]);
    }

    /// The same, in which the members `without` have no part.
    fn calls_all_but(&self, without: &[&str]) {
        for role in ["architect", "developer"] {
            self.reads_design(role, without);
        }
    }

    /// The request is the design of a row, which `role` reads.
    pub(crate) fn calls_designer(&self, role: &str) {
        self.reads_design(role, &[]);
    }

    fn reads_design(&self, role: &str, without: &[&str]) {
        self.desk.plan(&[("Menu", "free (developer)", "open")]);
        let row = PrRow {
            url: pull(URL).into(),
            row: "Menu".to_owned(),
            beside: Vec::new(),
        };
        self.write(LEAD, row);
        let seat = PrTagged {
            url: pull(URL).into(),
            importance: format!("design:{role}"),
            groups: vec![vec![role.to_owned()]],
            holds: ScopePlaces::default(),
            without: without.iter().map(|&one| one.to_owned()).collect(),
        };
        self.write(LEAD, seat);
    }

    /// What gives the seats.
    pub(crate) fn takes(&self) -> SeatTakes {
        SeatTakes {
            board: self.duty.board.clone(),
            sends: WatcherSends {
                settings: self.duty.settings.clone(),
                ..self.desk.duties.sends.clone()
            },
            news: self.duty.news.clone(),
            movers: self.movers.clone(),
            staff: Arc::clone(&self.duty.staff),
            store: Arc::clone(&self.desk.store),
            idle: Arc::clone(&self.duty.idle),
            exchange: self.duty.exchange.clone(),
        }
    }

    /// `member` takes the seat of `url`, or the oldest.
    pub(crate) fn take(&self, member: &str, url: Option<&str>) -> Result<String, String> {
        self.taken(member, url).map(|taken| taken.said)
    }

    /// The same, with how much of the change the member reads.
    pub(crate) fn taken(
        &self,
        member: &str,
        url: Option<&str>,
    ) -> Result<TakenSeat, String> {
        self.taken_from(member, "c-1", url)
    }

    /// The same, asked from `conversation`.
    pub(crate) fn taken_from(
        &self,
        member: &str,
        conversation: &str,
        url: Option<&str>,
    ) -> Result<TakenSeat, String> {
        let url = url.map(|name| name.parse().unwrap());
        let runs = conversation.to_owned();
        let taken = self.takes().take(&asking(member), &runs, url);
        taken.map_err(|refusal| refusal.to_string())
    }

    /// The staff log gives `member` the developer's seat of the request at `at`, and nothing else tells of it.
    fn gives(&self, member: &str, at: &str) {
        let assigned = Assigned {
            at: at.parse::<jiff::Timestamp>().unwrap().into(),
            action: Action::review("developer", pull(URL).into()),
            session: member.to_owned(),
            group: vec!["developer".to_owned()],
        };
        self.desk.roster(assigned.into(), "seats");
    }

    /// Who has the developer's seat of the request by the logs.
    pub(crate) fn reader(&self) -> Option<String> {
        self.reader_of(&["developer"])
    }

    /// Who has the seat of `roles` by the logs.
    fn reader_of(&self, roles: &[&str]) -> Option<String> {
        let have = self.duty.staff.assignments(&self.duty.settings.now());
        let have = have.unwrap();
        let of = SeatOf::Change(pull(URL).into());
        let has = have.seat(&of, &roles.iter().map(|&role| role.to_owned()).collect())?;
        Some(has.session.clone())
    }

    /// `member` gives its seat of `url` back.
    pub(crate) fn leave(&self, member: &str, url: &str) -> Result<String, String> {
        let url = url.parse().unwrap();
        let left = Answer::<LeaveRoute>::answer(&self.takes(), &asking(member), url);
        left.map_err(|refusal| refusal.to_string())
    }

    /// Since when `member` has the review.
    fn reading(&self, member: &str) -> Option<At> {
        Answer::<ReadingRoute>::answer(&self.takes(), &asking(member), pull(URL).into())
            .unwrap()
    }

    /// What `member` hears as its turn ends.
    pub(crate) fn hears(&self, member: &str) -> Option<String> {
        Answer::<HearRoute>::answer(&self.takes(), &asking(member), ()).unwrap()
    }

    /// One turn: whom it told, in the order of their names, and the words.
    pub(crate) fn turn(&mut self) -> Vec<(String, String)> {
        let passed = self.desk.duties.turn(&mut self.duty);
        let Passed::Told(ids) = passed else {
            panic!("the turn did not run: {passed:?}")
        };
        let mut told: Vec<_> = ids
            .into_iter()
            .map(|id| self.desk.room.logged(id))
            .map(|sent| {
                let offer = sent.text.contains("makes it yours");
                let rows = self.rows.0.lock().unwrap();
                let works = |to: &String| {
                    rows.iter()
                        .any(|row| row.session == *to && row.state == Presence::Working)
                };
                let wake = match offer && sent.to.iter().all(works) {
                    true => Wake::Ride,
                    false => Wake::Now,
                };
                assert_eq!(
                    sent.wake,
                    Some(wake),
                    "an offer alone lets a member at work go on"
                );
                assert_eq!(
                    sent.notice, offer,
                    "an offer is a notice, an ask is none: {}",
                    sent.text
                );
                // A design without a row has no action.
                let is_named = Action::is_named(&sent.address)
                    || sent.text.contains(" waits for a design of ");
                assert!(
                    !offer || is_named,
                    "an offer names its seat, not its reader: {}",
                    sent.address
                );
                (sent.to.join(" "), sent.text)
            })
            .collect();
        told.sort();
        told
    }

    /// Whom one turn told.
    pub(crate) fn called(&mut self) -> Vec<String> {
        self.turn().into_iter().map(|(to, _)| to).collect()
    }

    /// What is written of each push, oldest first.
    fn pushed(&self) -> Vec<Push> {
        let text = fs::read_to_string(&self.duty.pushes.0).unwrap_or_default();
        text.lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    /// How many messages wait for `member` to read them.
    pub(crate) fn unread(&self, member: &str) -> usize {
        self.desk
            .room
            .read(|mailroom| mailroom.inbox(member).unread().count())
    }

    /// How many asks `member` has open.
    pub(crate) fn open(&self, member: &str) -> usize {
        self.desk
            .room
            .read(|mailroom| mailroom.inbox(member).queue().count())
    }

    /// `member` closes its asks and says no more than that it has them.
    fn close(&self, member: &str) {
        let now = self.desk.duties.clock.now().into();
        let taken = |id| Marked {
            id,
            by: member.to_owned(),
            to: WATCHER.to_owned(),
            at: now,
            acts: Vec::new(),
            missed: Vec::new(),
        };
        let ids: Vec<MessageId> = self.desk.room.read(|mailroom| {
            mailroom.inbox(member).queue().map(|sent| sent.id).collect()
        });
        let closed = ids.into_iter().map(taken).map(Record::Taken);
        self.desk.room.add(closed.collect()).unwrap();
    }

    /// Why the duty refuses the author's words `text` to `to` as `kind`; none where it leaves them to the send.
    fn by_hand(&self, to: &str, text: &str, kind: Kind) -> Option<String> {
        let refused = self.sends(to, text, kind).err()?.to_string();
        refused.contains("ask nobody by hand").then_some(refused)
    }

    /// What the author is answered who sends `to` the words `text` as `kind`.
    pub(crate) fn sends(
        &self,
        to: &str,
        text: &str,
        kind: Kind,
    ) -> Result<SentTo, Refusal> {
        let sends = &self.desk.duties.sends;
        let called = CalledSends {
            sending: Sending {
                room: Arc::clone(&sends.room),
                staff: Arc::clone(&sends.staff),
                secrets: Arc::new(Password),
                settlements: Arc::new(OpenPrs),
                hearing: Arc::new(Unasked),
                clock: Arc::clone(&sends.clock),
                settings: sends.settings.clone(),
            },
            board: self.duty.board.clone(),
            news: self.duty.news.clone(),
            offers: Bell::hung().0,
        };
        let ask = Outgoing {
            address: to.to_owned(),
            text: text.to_owned(),
            kind,
            about: None,
        };
        called.answer(&asking(AUTHOR), ask)
    }
}

/// An ask that words answer.
pub(crate) fn asks() -> Kind {
    Kind::Ask(AnsweredBy::Words)
}

/// An ask for the verdict on PR 9.
pub(crate) fn judge() -> Kind {
    let verdict = AskedAct::Verdict(pull(URL).into());
    Kind::Ask(AnsweredBy::Acts(vec![verdict]))
}

/// An event of PR 9.
fn moved() -> GitHubEvent {
    moved_at(URL)
}

/// An event of the request at `url`.
pub(crate) fn moved_at(url: &str) -> GitHubEvent {
    let PullRequestRef { repo, number } = pull(url);
    GitHubEvent {
        delivery: None,
        kind: EventKind::PullRequest,
        repo,
        number: Some(number),
        head: None,
        outside: None,
        going: false,
        change: None,
        branch: None,
        workflow: None,
        base: None,
        draft: None,
    }
}

pub(crate) fn asking(member: &str) -> Asking {
    Asking {
        name: name(member).parse().unwrap(),
        member: member.parse().unwrap(),
        session: member.parse().unwrap(),
    }
}

fn name(session: &str) -> String {
    session.replace("local_", "dry-")
}

/// Breaks: wait for the checks before the first call; leave out the seat that a file asks for; count the author's own
/// approve as the developer's; or call again at each pass.
#[test]
fn a_ready_request_opens_every_seat_of_its_route_at_once() {
    let mut seats = Seats::of(Told {
        file: DESIGN,
        ..READY
    });
    seats.verdict(AUTHOR, "developer", Decision::Approve);
    let calls = seats.turn();
    let to: Vec<&str> = calls.iter().map(|(to, _)| to.as_str()).collect();
    assert_eq!(to, [ARCHITECT, FIRST, LEAD]);
    for (_, text) in &calls {
        assert!(
            text.starts_with(&format!("{URL} waits for a review as ")),
            "{text}"
        );
        assert!(
            text.contains(&format!("`co pr take {URL}` makes it yours")),
            "{text}"
        );
        assert!(
            text.contains("at `aaaaaaa`. It is dry-developer's, for T-0001"),
            "{text}"
        );
    }
    assert_eq!(seats.called(), Vec::<String>::new());
    assert_eq!(
        [ARCHITECT, FIRST, LEAD].map(|member| seats.open(member)),
        [0; 3]
    );
}

/// A change has reviewers before any request shows it, and the same seats under both names once one does. Breaks: follow
/// the requests alone; read the groups from the files, which only its author's checkout has; or show the seats under
/// the link alone.
#[test]
fn a_change_that_no_request_shows_calls_its_reviewers() {
    let mut seats = Seats::of(DRAFT);
    seats.opens(HEAD);
    let calls = seats.turn();
    let to: Vec<&str> = calls.iter().map(|(to, _)| to.as_str()).collect();
    assert_eq!(to, [ARCHITECT, FIRST, LEAD]);
    for (_, text) in &calls {
        assert!(text.starts_with("C-0001 waits for a review as "), "{text}");
        assert!(
            text.contains("`co change take C-0001` makes it yours"),
            "{text}"
        );
    }
    let ask = seats.take(FIRST, Some("C-0001")).unwrap();
    let shown = format!("branch `brakes` of {}: `co pr diff C-0001`", pull(URL).repo);
    assert!(ask.contains(&shown), "{ask}");
    assert!(ask.contains("`co verdict T-0001 C-0001 --sha"), "{ask}");

    let approve = Verdict {
        subject: Subject::Change("C-0001".parse().unwrap()).into(),
        name: name(FIRST),
        ..verdict_of("developer", Decision::Approve)
    };
    seats.write(FIRST, approve);
    seats.turn();
    let number: ChangeName = "C-0001".parse().unwrap();
    let groups = |seats: &Seats| {
        let followed = seats.duty.board.seats(&number).unwrap();
        let open = followed.seats.into_iter();
        open.map(|seat| seat.group.join(" ")).collect::<Vec<_>>()
    };
    assert_eq!(groups(&seats), ["architect", "team-lead"]);
    assert_eq!(seats.open(FIRST), 0, "its verdict ends the ask");
    seats.opens(NEXT);
    assert_eq!(
        seats.called(),
        [FIRST],
        "it stands at a commit it did not read"
    );
    assert_eq!(groups(&seats), ["architect", "developer", "team-lead"]);

    let shown = ChangeShown {
        change: "C-0001".parse().unwrap(),
        url: pull(URL),
    };
    seats.write(AUTHOR, shown);
    seats.github(READY);
    seats.turn();
    let board = &seats.duty.board;
    assert_eq!(board.seats(&pull(URL)), board.seats(&number));
    assert_eq!(
        groups(&seats),
        ["team-lead"],
        "at the commit that was approved"
    );
}

/// Break: look up the calls that are out by the link alone.
#[test]
fn who_reads_a_change_keeps_the_seat_once_a_request_shows_it() {
    let mut seats = Seats::of(DRAFT);
    seats.opens(HEAD);
    seats.turn();
    seats.take(FIRST, Some("C-0001")).unwrap();
    seats.turn();
    let shown = ChangeShown {
        change: "C-0001".parse().unwrap(),
        url: pull(URL),
    };
    seats.write(AUTHOR, shown);
    seats.github(READY);
    seats.turn();
    let followed = seats.duty.board.seats(&pull(URL)).unwrap();
    let mut open = followed.seats.into_iter();
    let read = open.find(|seat| seat.group == ["developer"]).unwrap();
    assert_eq!(read.to.as_deref(), Some(FIRST));
    assert_eq!(seats.open(FIRST), 1, "its ask stands");
}

/// Break: have the duty that reads the seats wait for who works on what, which is known by them alone, and no duty ever goes on.
#[test]
fn the_seats_are_read_while_all_others_wait_for_them() {
    let mut seats = Seats::of(READY);
    let duties = seats.desk.exchanging(&[FIRST]);
    let passed = duties.turn(&mut seats.duty);
    assert!(matches!(passed, Passed::Told(_)), "{passed:?}");
    assert!(seats.takes().open().is_some());
}

/// Breaks: take a board that no pass has filled for one without a seat; tell of an open seat as of one that is read.
#[test]
fn the_taken_seats_are_known_from_the_first_pass_on() {
    let mut seats = Seats::of(READY);
    let readers = |seats: &Seats| {
        let taken = seats.duty.board.taken()?;
        let seats = taken.into_iter().flat_map(|(_, one)| one.seats);
        Some(seats.map(|seat| seat.to).collect::<Vec<_>>())
    };
    assert_eq!(readers(&seats), None);
    assert!(seats.takes().open().is_none());
    seats.turn();
    assert_eq!(readers(&seats), Some(vec![]));
    let open = |seats: &Seats| {
        let open = seats.takes().open().unwrap().into_iter();
        open.map(|action| action.to_string()).collect::<Vec<_>>()
    };
    let review = |role: &str| format!("{role}/review/ada/company#9");
    let [developers, leads] = ["developer", "team-lead"].map(review);
    assert_eq!(open(&seats), [developers.clone(), leads.clone()]);
    seats.take(FIRST, Some(URL)).unwrap();
    assert_eq!(open(&seats), [leads]);
    let have = seats.duty.staff.assignments(&seats.duty.settings.now());
    let have = have.unwrap();
    let read: Vec<_> = have.iter().map(|one| one.action.to_string()).collect();
    assert_eq!(read, [developers]);
    assert_eq!(readers(&seats), Some(vec![Some(FIRST.to_owned())]));
}

/// A clock on which a second ends between two looks.
struct Ticks(Hands);

impl Clock for Ticks {
    fn now(&self) -> jiff::Timestamp {
        self.0.pass(jiff::SignedDuration::from_secs(1));
        self.0.now()
    }
}

/// Break: take the time of the seat from the clock, and not from its ask.
#[test]
fn a_seat_keeps_the_time_that_it_was_taken_at() {
    let mut seats = Seats::of(READY);
    seats.turn();
    let mut takes = seats.takes();
    takes.sends.clock = Arc::new(Ticks(Hands::at(seats.desk.duties.clock.now())));
    let change = Some(URL.parse().unwrap());
    takes
        .take(&asking(FIRST), &"c-1".to_owned(), change)
        .unwrap();
    let since = |seats: &Seats| {
        let taken = seats.duty.board.taken().unwrap();
        taken[0].1.seats[0].since
    };
    let taken = since(&seats);
    seats.turn();
    assert_eq!(since(&seats), taken);
}

/// Breaks: leave a request that was linked before the switch without a seat for good; or call before the switch.
#[test]
fn a_request_linked_before_the_switch_calls_its_reviewers_from_then_on() {
    let mut seats = Seats::of(READY);
    let now: jiff::Timestamp = NOW.parse().unwrap();
    let mut switched = |from: jiff::Timestamp| {
        let mut config = seats.duty.settings.now().config.clone();
        config.routing.reviewers_called = Some(from.into());
        seats.duty.settings = configured(config, StaffLimits::default());
        (seats.called(), seats.take(FIRST, Some(URL)))
    };
    let (called, taken) = switched(now + jiff::SignedDuration::from_mins(1));
    assert_eq!(called, Vec::<String>::new());
    let why = taken.expect_err("no seat");
    assert!(why.contains("`reviewers_called` of routing.toml"), "{why}");
    let (called, taken) = switched(now);
    assert_eq!(called, [FIRST, LEAD]);
    taken.expect("the seat");
}

/// Breaks: close the seats of a request whose hold stops the merge alone; or take one back that is read.
#[test]
fn a_hold_without_a_finding_leaves_the_seats_open() {
    let mut seats = Seats::of(READY);
    seats.held(None);
    assert_eq!(seats.called(), [FIRST, LEAD]);
    seats.take(FIRST, Some(URL)).expect("the seat");
    assert_eq!(seats.called(), Vec::<String>::new());
    assert_eq!(seats.open(FIRST), 1, "its ask stands");
}

/// Breaks: refuse a take without the reason, or with the one of another request.
#[test]
fn a_request_without_an_open_seat_says_what_keeps_it_closed() {
    let refused = |mut seats: Seats| {
        seats.turn();
        seats.take(FIRST, Some(URL)).expect_err("no seat")
    };
    let draft = Seats::of(Told {
        draft: true,
        ..READY
    });
    let why = refused(draft);
    assert!(why.contains("it is a draft"), "{why}");

    let held = Seats::of(READY);
    held.held(Some(ARCHITECT));
    let why = refused(held);
    assert!(
        why.contains("for a finding of its own: The index is missing."),
        "{why}"
    );

    let mut stopped = Seats::of(READY);
    stopped.stops();
    let why = refused(stopped);
    assert!(why.contains("the work of its task is stopped"), "{why}");

    let blocked = Seats::of(READY);
    let what = format!("{URL} waits on its outside author.");
    blocked.write(LEAD, blocker("B1", &what));
    let why = refused(blocked);
    assert!(why.contains("an open question or blocker"), "{why}");

    let mut silent = FakeGitHub::from(READY);
    silent.head_states.clear();
    let mut unread = Seats::of(READY);
    unread.reads(Arc::new(silent));
    let why = refused(unread);
    assert!(why.contains("did not tell how it stands"), "{why}");
}

/// Breaks: look the reason up by the link alone, and a take by the number of the change hears that it is over; or say that
/// of a request that two open tasks link.
#[test]
fn a_closed_seat_says_why_by_each_name_and_in_each_task() {
    let mut seats = Seats::of(DRAFT);
    seats.opens(HEAD);
    let shown = ChangeShown {
        change: "C-0001".parse().unwrap(),
        url: pull(URL),
    };
    seats.write(AUTHOR, shown);
    seats.turn();
    for name in ["C-0001", URL] {
        let why = seats.take(FIRST, Some(name)).expect_err("no seat");
        assert!(why.contains("it is a draft"), "{name}: {why}");
    }

    let mut seats = Seats::of(READY);
    seats
        .desk
        .tasks
        .create_up_to("T-0002", "Mend the brakes", &session(LEAD));
    let link = linked(URL);
    let linked = seats
        .desk
        .tasks
        .append("T-0002", &session(AUTHOR), link, None);
    linked.unwrap();
    seats.turn();
    let why = seats.take(FIRST, Some(URL)).expect_err("no seat");
    assert!(why.contains("T-0001 and T-0002 link it"), "{why}");
}

/// Breaks: go by the link and not by the draft; or judge a draft that calls no role, which reads as one whose reviews are
/// all in.
#[test]
fn a_draft_calls_nobody() {
    let mut seats = Seats::of(Told {
        draft: true,
        ..READY
    });
    assert_eq!(seats.called(), Vec::<String>::new());
    let shown = seats.duty.board.seats(&pull(URL));
    assert!(shown.is_none(), "no review of a draft is judged");
    seats.github(READY);
    assert_eq!(seats.called(), [FIRST, LEAD]);
}

/// Breaks: call nobody on a design that is a draft, or each who reads it once it is ready; say in the message what its take
/// prints, so that the writer reads it twice; or take the seat back while they write.
#[test]
fn a_design_that_is_a_draft_calls_one_architect_who_writes_it() {
    let mut seats = Seats::of(DRAFT);
    seats.calls_designers();
    let calls = seats.turn();
    let [(to, text)] = calls.as_slice() else {
        panic!("one call: {calls:?}")
    };
    assert_eq!(to, ARCHITECT);
    assert!(text.contains("waits for a design"), "{text}");
    assert!(
        seats.take(FIRST, Some(URL)).is_err(),
        "nobody writes beside them"
    );

    let brief = "What [\"Menu\"] of T-0001 is for.";
    let taken = seats.taken(ARCHITECT, Some(URL)).unwrap();
    let action = taken.action.as_ref().map(ToString::to_string);
    assert_eq!(action.as_deref(), Some("architect/draft/T-0001/Menu/1"));
    for part in [
        brief,
        "design.md",
        "a line for each point of the owner",
        "rows.md",
    ] {
        assert!(taken.said.contains(part), "{part}: {}", taken.said);
    }
    let asked = |mailroom: &Mailroom| {
        let inbox = mailroom.inbox(ARCHITECT);
        inbox.queue().map(|ask| ask.text.clone()).collect()
    };
    let asked: Vec<String> = seats.desk.room.read(asked);
    assert!(!asked.iter().any(|text| text.contains(brief)), "{asked:?}");

    seats.is(ARCHITECT, "architect", Presence::Working);
    seats.desk.at("2026-12-17T18:00:00Z");
    assert_eq!(seats.called(), [""; 0], "it has no clock");
    assert!(seats.reading(ARCHITECT).is_some());
    let again = seats.take(ARCHITECT, Some(URL)).unwrap();
    assert!(again.contains(brief), "{again}");
    seats.is(ARCHITECT, "architect", Presence::Off);
    seats.desk.hire(THIRD, "dry-third", "architect");
    seats.is(THIRD, "architect", Presence::Idle);
    assert_eq!(seats.called(), [THIRD], "its writer went off");
}

/// Breaks: give the author of a design a seat on it; take the design from them while it is read; or leave out what its readers do with it.
#[test]
fn nobody_reads_a_design_of_their_own() {
    let mut seats = Seats::of(DRAFT);
    seats.calls_designers();
    seats.called();
    seats.take(ARCHITECT, Some(URL)).unwrap();
    let linked = PrLinked {
        url: pull(URL).into(),
        author: String::new(),
    };
    seats.write(ARCHITECT, linked);
    assert_eq!(seats.called(), [""; 0]);
    assert!(seats.reading(ARCHITECT).is_some(), "they write on");

    seats.github(READY);
    let calls = seats.turn();
    let of_design = |(to, _): &&(String, String)| [ARCHITECT, FIRST].contains(&&**to);
    let told: Vec<&(String, String)> = calls.iter().filter(of_design).collect();
    let [(to, text)] = told.as_slice() else {
        panic!("the developer alone: {calls:?}")
    };
    assert_eq!(to, FIRST);
    assert!(seats.take(ARCHITECT, Some(URL)).is_err());
    let shown = seats.duty.board.seats(&pull(URL)).unwrap().seats;
    let architects = shown.iter().find(|seat| seat.group == ["architect"]);
    assert!(architects.unwrap().able.is_empty(), "{architects:?}");
    let read = seats.take(FIRST, Some(URL)).unwrap();
    assert!(read.contains("read it to prove it wrong"), "{text} {read}");

    let has = |seats: &Seats| {
        let set = seats.duty.settings.now();
        let have = seats.duty.staff.seats(&set).unwrap();
        have.iter().any(|one| one.session == ARCHITECT)
    };
    assert!(has(&seats), "a word at their design reaches them");
    let is_busy = |seats: &Seats| {
        let set = seats.duty.settings.now();
        seats.duty.staff.seats(&set).unwrap().reads(ARCHITECT)
    };
    assert!(is_busy(&seats));
    seats.verdict(ARCHITECT, "architect", Decision::Approve);
    seats.called();
    assert!(!is_busy(&seats), "they handed it in, and may read another");
    assert!(has(&seats));
    seats.github(Told {
        state: PrState::Merged,
        ..READY
    });
    seats.called();
    let settled = PrSettled {
        url: pull(URL).into(),
        state: PrState::Merged,
    };
    seats.write(WATCHER, settled);
    seats.called();
    assert!(!has(&seats), "it is over");
}

/// Break: know the author of a design by their link alone, and one who forgot it reads their own.
#[test]
fn who_wrote_a_design_and_never_linked_it_gets_no_seat_on_it() {
    let mut seats = Seats::of(DRAFT);
    seats.calls_designers();
    seats.called();
    seats.take(ARCHITECT, Some(URL)).unwrap();
    seats.github(READY);
    for _ in 0..2 {
        assert!(!seats.called().contains(&ARCHITECT.to_owned()));
        assert!(seats.take(ARCHITECT, Some(URL)).is_err());
    }
}

/// Breaks: call somebody who was left out to write the design, or to read it.
#[test]
fn who_was_left_out_of_a_design_neither_writes_nor_reads_it() {
    let mut seats = Seats::of(DRAFT);
    seats.calls_all_but(&[ARCHITECT, FIRST]);
    let calls = seats.turn();
    let [(to, text)] = calls.as_slice() else {
        panic!("one word to the lead: {calls:?}")
    };
    assert_ne!(to, ARCHITECT);
    assert!(text.contains("Nobody can write the design"), "{text}");
    seats.github(READY);
    seats.turn();
    for member in [ARCHITECT, FIRST] {
        assert!(seats.take(member, Some(URL)).is_err(), "{member}");
    }
}

/// Breaks: go by the switch for a request from outside, and its new commit calls nobody; or leave out whose verdict is
/// of an older one.
#[test]
fn a_new_commit_from_outside_calls_the_reviewers_without_the_switch() {
    let mut seats = Seats::of(READY);
    let mut config = seats.duty.settings.now().config.clone();
    config.routing.reviewers_called = None;
    seats.duty.settings = configured(config, StaffLimits::default());
    let outside = PrOutside {
        url: pull(URL),
        author: "grace".to_owned(),
    };
    seats.write(WATCHER, outside);
    seats.called();
    seats.verdict(FIRST, "developer", Decision::Approve);
    seats.verdict(LEAD, "team-lead", Decision::Approve);
    seats.called();
    assert!(seats.take(SECOND, Some(URL)).is_err(), "every review is in");

    seats.second("dry-second", Presence::Idle);
    seats.is(FIRST, "developer", Presence::Working);
    seats.github(Told { sha: NEXT, ..READY });
    let calls = seats.turn();
    let told: Vec<&str> = calls.iter().map(|(to, _)| to.as_str()).collect();
    assert_eq!(told, [SECOND, LEAD]);
    let ask = seats.take(SECOND, Some(URL)).unwrap();
    assert!(ask.contains("there is of an older commit"), "{ask}");
}

/// Breaks: close the seats of a coworker's request at its merge, before its review is over; or leave them open at the merge of any
/// other.
#[test]
fn a_coworkers_merged_request_is_read_to_its_end() {
    for goes_on in [true, false] {
        let mut seats = Seats::of(READY);
        let outside = PrOutside {
            url: pull(URL),
            author: "grace".to_owned(),
        };
        seats.write(WATCHER, outside);
        let merged = Told {
            state: PrState::Merged,
            ..READY
        };
        seats.github(merged);
        // The look at GitHub comes before the word of the task.
        assert_eq!(seats.called(), Vec::<String>::new());
        if goes_on {
            let owed = ReviewOwed {
                url: pull(URL),
                head: commit_id(HEAD),
            };
            seats.write(WATCHER, owed);
        }
        let settled = PrSettled {
            url: pull(URL).into(),
            state: PrState::Merged,
        };
        seats.write(WATCHER, settled);
        let calls = seats.turn();
        let call = calls.iter().find(|(to, _)| to == FIRST);
        let says = "It merged or closed, and its review goes on";
        assert_eq!(call.is_some_and(|(_, text)| text.contains(says)), goes_on);
        assert_eq!(seats.take(FIRST, Some(URL)).is_ok(), goes_on);
    }
}

/// Break: close the seats once GitHub shows the merge, before the task tells that the review goes on, and a second member reads all of
/// it anew.
#[test]
fn a_reader_keeps_the_seat_of_a_coworkers_request_over_its_merge() {
    let mut seats = Seats::of(READY);
    let outside = PrOutside {
        url: pull(URL),
        author: "grace".to_owned(),
    };
    seats.write(WATCHER, outside);
    seats.write(WATCHER, PrCoworkers { url: pull(URL) });
    seats.called();
    seats.take(FIRST, Some(URL)).unwrap();
    let merged = Told {
        state: PrState::Merged,
        ..READY
    };
    seats.github(merged);
    seats.called();
    assert_eq!(seats.reader().as_deref(), Some(FIRST));
    let owed = ReviewOwed {
        url: pull(URL),
        head: commit_id(HEAD),
    };
    seats.write(WATCHER, owed);
    let settled = PrSettled {
        url: pull(URL).into(),
        state: PrState::Merged,
    };
    seats.write(WATCHER, settled);
    seats.called();
    assert_eq!(seats.reader().as_deref(), Some(FIRST));
}

/// Breaks: take the member that linked a request from outside for its author, and nobody hears of its older verdict; it
/// is never called again; or the call says that the request is that member's.
#[test]
fn the_member_that_linked_a_request_from_outside_reviews_it_like_any_other() {
    for (state, told) in [(Presence::Working, FIRST), (Presence::Idle, AUTHOR)] {
        let theirs = Told {
            by: Some("grace"),
            ..READY
        };
        let mut seats = Seats::of(theirs.clone());
        let outside = PrOutside {
            url: pull(URL),
            author: "grace".to_owned(),
        };
        seats.write(WATCHER, outside);
        seats.verdict(AUTHOR, "developer", Decision::Approve);
        seats.verdict(LEAD, "team-lead", Decision::Approve);
        assert_eq!(seats.called(), Vec::<String>::new(), "every review is in");

        seats.is(AUTHOR, "developer", state);
        seats.github(Told {
            sha: NEXT,
            ..theirs
        });
        let calls = seats.turn();
        let (to, text) = &calls[0];
        assert_eq!(to, told, "{state:?}: {calls:?}");
        assert!(
            text.contains("It is grace's, from outside the company,"),
            "{text}"
        );
        let older = "The verdict of dry-developer there is of an older commit.";
        let again = "waits for your review again, at a commit newer than your verdict";
        let says = if told == AUTHOR { again } else { older };
        assert!(text.contains(says), "{text}");
    }
}

/// Breaks: take the program, which links its own requests by its name, for a person outside; or take a person who has that
/// name on GitHub for the program.
#[test]
fn who_opened_a_request_says_whether_it_is_from_outside_and_not_the_name_alone() {
    for (by, whose) in [
        (None, "It is co-watch's, for T-0001,"),
        (
            Some(WATCHER),
            "It is co-watch's, from outside the company, for T-0001,",
        ),
    ] {
        let mut seats = Seats::of(READY);
        let url = URL.replace("/pull/9", "/pull/10");
        let linked = PrLinked {
            url: pull(&url).into(),
            author: WATCHER.to_owned(),
        };
        seats.write(WATCHER, linked);
        let mut github = FakeGitHub::from(READY);
        Told { by, ..READY }.add(&url, &mut github);
        seats.reads(Arc::new(github));
        let calls = seats.turn();
        let call = calls.iter().find(|(_, text)| text.contains(&url));
        let (_, text) = call.expect("a call for it");
        assert!(text.contains(whose), "{text}");
    }
}

/// Break: take the requests of a task that was stopped, and members are called to the review that was called off, at once and at
/// its author's next push.
#[test]
fn a_review_that_was_called_off_calls_nobody() {
    let mut seats = Seats::of(READY);
    let outside = PrOutside {
        url: pull(URL),
        author: "grace".to_owned(),
    };
    seats.write(WATCHER, outside);
    seats.write(WATCHER, PrCoworkers { url: pull(URL) });
    seats.write(LEAD, step(Step::Done, "stopped: not now"));
    assert_eq!(seats.called(), [""; 0]);
    seats.github(Told { sha: NEXT, ..READY });
    assert_eq!(seats.called(), [""; 0]);
}

/// The first review ended while the request was open, a push opened another, and that one was called off. Break: go by the first
/// task that closed, and its reviewers are called for good.
#[test]
fn a_review_that_was_called_off_last_calls_nobody_for_an_older_one() {
    let mut seats = Seats::of(READY);
    let outside = || PrOutside {
        url: pull(URL),
        author: "grace".to_owned(),
    };
    seats.write(WATCHER, outside());
    seats.write(WATCHER, PrCoworkers { url: pull(URL) });
    seats.write(LEAD, step(Step::Done, "finished: read"));
    let tasks = &seats.desk.tasks;
    tasks.create_up_to("T-0002", "The review anew", &session(LEAD));
    let coworkers: Body = PrCoworkers { url: pull(URL) }.into();
    for (by, body) in [
        (WATCHER, linked(URL)),
        (WATCHER, outside().into()),
        (WATCHER, coworkers),
        (LEAD, step(Step::Done, "stopped: not now")),
    ] {
        tasks.append("T-0002", &session(by), body, None).unwrap();
    }
    seats.github(Told { sha: NEXT, ..READY });
    assert_eq!(seats.called(), [""; 0]);
}

/// Break: go by the account alone, and the owner's own request is called its linker's.
#[test]
fn a_request_that_the_owner_opened_is_theirs_and_not_its_linkers() {
    let mut seats = Seats::of(Told {
        by: Some(OWNER_LOGIN),
        ..READY
    });
    let outside = PrOutside {
        url: pull(URL),
        author: OWNER_LOGIN.to_owned(),
    };
    seats.write(WATCHER, outside);
    seats.write(WATCHER, PrCoworkers { url: pull(URL) });
    let calls = seats.turn();
    let (_, text) = calls.first().expect("a call for it");
    let whose = format!("It is {OWNER_LOGIN}'s, from outside the company,");
    assert!(text.contains(&whose), "{text}");
}

/// Breaks: keep the open seats whichever settings they were found by, and the architect hears of it with the next event
/// alone; or take the seats that changed so for a push, and it is written down once more.
#[test]
fn a_review_that_new_settings_ask_for_is_called_without_an_event() {
    let mut seats = Seats::of(READY);
    assert_eq!(seats.called(), [FIRST, LEAD]);
    let pushed = seats.pushed().len();
    let before = seats.duty.settings.now();
    let mut config = before.config.clone();
    config.routing.always.push(vec!["architect".to_owned()]);
    let after = configured(config, before.limits.clone());

    seats.duty.settings = after;

    assert_eq!(seats.called(), [ARCHITECT]);
    assert_eq!(seats.called(), Vec::<String>::new());
    assert_eq!(seats.pushed().len(), pushed);
}

/// Break: keep the call by the commit too, and each push asks a reader anew who has not judged yet.
#[test]
fn a_push_before_the_verdict_calls_nobody_again() {
    let mut seats = Seats::of(READY);
    assert_eq!(seats.called(), [FIRST, LEAD]);
    seats.take(FIRST, None).unwrap();
    seats.github(Told { sha: NEXT, ..READY });
    assert_eq!(seats.called(), Vec::<String>::new());
    assert_eq!([FIRST, LEAD].map(|member| seats.open(member)), [1, 0]);
}

/// Breaks: go by the commit that GitHub told last though its readers judged a newer one, and they are called for the older;
/// or ask GitHub again at each pass after a verdict.
#[test]
fn a_verdict_at_a_newer_commit_calls_nobody_for_the_older_one() {
    let mut seats = Seats::of(READY);
    seats.called();
    seats.take(FIRST, None).unwrap();
    seats.called();
    let judged = |seats: &Seats, sha: &str| {
        let verdict = Verdict {
            sha: Some(commit_id(sha)),
            ..verdict_of("developer", Decision::Approve)
        };
        seats.desk.tasks.clock().set(seats.desk.duties.clock.now());
        seats.write(FIRST, verdict);
    };
    seats.desk.at("2026-12-17T10:06:00Z");
    // GitHub's event of the push comes later.
    seats.reads(Arc::new(Told { sha: NEXT, ..READY }.into()));
    judged(&seats, NEXT);
    assert_eq!(seats.called(), [""; 0]);
    assert_eq!(seats.open(FIRST), 0);

    seats.desk.at("2026-12-17T10:07:00Z");
    judged(&seats, HEAD);
    let read = |seats: &mut Seats| {
        seats.called();
        let calls = seats.duty.github.take_calls();
        calls.get("heads").map_or(0, |heads| heads.calls)
    };
    read(&mut seats);
    seats.desk.at("2026-12-17T10:07:10Z");
    assert_eq!([read(&mut seats), read(&mut seats)], [0, 0]);
}

/// Break: read with a carry of its own at each pass, and GitHub is asked for the base at every line of the task's log.
#[test]
fn a_verdict_alone_asks_github_for_no_base_again() {
    let mut seats = Seats::of(READY);
    seats.called();
    seats.verdict(FIRST, "developer", Decision::Approve);
    seats.called();
    let read = seats.duty.github.pulls();
    assert_eq!(read, 1);
    seats.verdict(LEAD, "team-lead", Decision::Changes);
    seats.called();
    assert_eq!(seats.duty.github.pulls(), read);
}

/// Breaks: wait for the checks before a seat is open again; pass over the free member who knows the request; or wait
/// for one who is at work, also where they asked for changes; leave out that another can end those; or open
/// the seat of one whose changes have no findings, which nobody else can end.
#[test]
fn a_push_gives_the_seat_to_its_last_reader_while_free_and_else_to_the_role() {
    use Decision::{
        Approve,
        Changes,
    };
    let ran = [
        RollupState::Pending,
        RollupState::Failure,
        RollupState::Success,
    ]
    .map(Some);
    for checks in ran.into_iter().chain([None]) {
        for (decision, findings, state, told) in [
            (Approve, 0, Presence::Idle, FIRST),
            (Approve, 0, Presence::Working, SECOND),
            (Changes, 1, Presence::Idle, FIRST),
            (Changes, 1, Presence::Working, SECOND),
            (Changes, 0, Presence::Working, FIRST),
        ] {
            let mut seats = Seats::of(READY);
            seats.called();
            seats.take(FIRST, None).unwrap();
            seats.found(FIRST, "developer", decision, vec![found(); findings]);
            assert_eq!(seats.called(), Vec::<String>::new(), "{decision:?}");
            assert_eq!(seats.open(FIRST), 0, "its verdict ends the ask");

            seats.second("dry-second", Presence::Idle);
            seats.is(FIRST, "developer", state);
            seats.github(Told {
                sha: NEXT,
                checks,
                ..READY
            });
            let calls = seats.turn();
            let [(to, text)] = calls.as_slice() else {
                panic!("one hears at {checks:?}: {calls:?}")
            };
            assert_eq!(to, told, "{decision:?} {state:?}");
            let again = text.contains("your review again")
                && text.contains("since your last verdict");
            assert_eq!(again, told == FIRST, "{text}");
            if told == FIRST {
                let taken = seats.taken(FIRST, Some(URL)).unwrap();
                assert_eq!(taken.reads, Scope::Since);
            }
            if told == SECOND {
                let ask = seats.take(SECOND, None).unwrap();
                assert_eq!(ask.contains("`lifts`"), decision == Changes, "{ask}");
            }
            assert_eq!(seats.called(), Vec::<String>::new());
        }
    }
}

/// Break: name to the last reader the changes of the one whose place it took, which hold nothing any more.
#[test]
fn a_reader_asked_again_hears_nothing_of_whom_it_replaced() {
    let mut seats = Seats::of(READY);
    seats.second("dry-second", Presence::Idle);
    for member in [FIRST, SECOND] {
        seats.found(member, "developer", Decision::Changes, vec![found()]);
    }
    seats.is(FIRST, "developer", Presence::Working);
    seats.github(Told { sha: NEXT, ..READY });
    let told = seats.turn();
    let (_, ask) = told.iter().find(|(to, _)| to == SECOND).unwrap();
    assert!(
        ask.contains("your review again") && ask.contains("since your last verdict"),
        "{ask}"
    );
    assert!(!ask.contains(&name(FIRST)), "{ask}");
}

/// Breaks: ask the last reader again without a word of the changes of the seat's other role, which hold the merge on; or give
/// it what changed since its verdict alone, from which its review can end none of them.
#[test]
fn a_reader_asked_again_hears_whose_changes_stand_beside_its_own() {
    let mut seats = Seats::of(READY);
    let mut config = seats.duty.settings.now().config.clone();
    config.routing.always = vec![vec!["developer".into(), "architect".into()]];
    seats.duty.settings = configured(config, StaffLimits::default());
    for (member, role) in [(FIRST, "developer"), (ARCHITECT, "architect")] {
        seats.found(member, role, Decision::Changes, vec![found()]);
    }
    seats.is(FIRST, "developer", Presence::Working);
    seats.github(Told { sha: NEXT, ..READY });
    let told = seats.turn();
    let (_, ask) = told.iter().find(|(to, _)| to == ARCHITECT).unwrap();
    assert!(
        ask.contains("your review again") && !ask.contains("since your last verdict"),
        "{ask}"
    );
    assert!(
        ask.contains(&format!(
            "{} asked for changes that still stand",
            name(FIRST)
        )),
        "{ask}"
    );
    let taken = seats.taken(ARCHITECT, Some(URL)).unwrap();
    assert_eq!(taken.reads, Scope::Whole);
}

/// Breaks: leave a reviewer whom no path of the change needs out of the calls, though their `changes` stand; or call them
/// again at the commit that they judged.
#[test]
fn a_push_that_answers_a_reviewer_calls_them_back_though_no_path_needs_them() {
    let mut seats = Seats::of(READY);
    seats.found(ARCHITECT, "architect", Decision::Changes, vec![found()]);
    seats.is(ARCHITECT, "architect", Presence::Idle);
    assert!(!seats.called().contains(&ARCHITECT.to_owned()));
    seats.github(Told { sha: NEXT, ..READY });
    assert!(seats.called().contains(&ARCHITECT.to_owned()));
}

/// Breaks: leave a request still whose author has nothing to push, since each answer is why the finding stays; call its
/// reader for a review of the author's that answers nothing; or call again after the reader's next `changes` there.
#[test]
fn an_answer_with_nothing_to_push_calls_the_reader_back() {
    let mut seats = Seats::of(READY);
    seats.found(FIRST, "developer", Decision::Changes, vec![found()]);
    seats.is(FIRST, "developer", Presence::Idle);
    seats.called();
    let own = verdict_of("developer", Decision::Approve);
    seats.write(AUTHOR, own.clone());
    assert_eq!(seats.called(), Vec::<String>::new());
    let raised = Raised {
        by: FIRST.to_owned(),
        at: NOW.parse::<jiff::Timestamp>().unwrap().into(),
        finding: 1,
    };
    let answer = AuthorSays::Stays("nobody calls it".to_owned());
    let answered = vec![Answered { raised, answer }];
    seats.write(AUTHOR, Verdict { answered, ..own });
    assert_eq!(seats.called(), [FIRST]);
    seats.found(FIRST, "developer", Decision::Changes, vec![found()]);
    assert_eq!(seats.called(), Vec::<String>::new());
}

/// Breaks: leave a call with a member that went off; or leave its ask open beside the one that takes its place.
#[test]
fn a_member_that_goes_off_leaves_its_call_to_another_and_keeps_no_ask() {
    let mut seats = Seats::of(READY);
    assert_eq!(seats.called(), [FIRST, LEAD]);
    seats.take(FIRST, None).unwrap();
    seats.second("dry-second", Presence::Idle);
    seats.is(FIRST, "developer", Presence::Off);
    assert_eq!(seats.called(), [SECOND]);
    assert_eq!(seats.open(FIRST), 0);
    assert_eq!(seats.called(), Vec::<String>::new());
}

/// Break: count who was put to rest among the seat's takers, and it is called though it is free.
#[test]
fn a_seat_passes_over_who_was_put_to_rest() {
    let mut seats = Seats::of(READY);
    seats.second("dry-second", Presence::Idle);
    seats.desk.rests(&name(FIRST));
    assert_eq!(seats.called(), [SECOND, LEAD]);
}

/// Breaks: tell every member at rest; tell the next one early, or never; or have no pass come when their time is over.
#[test]
fn one_member_hears_of_an_open_seat_and_the_next_one_three_minutes_later() {
    let mut seats = Seats::of(READY);
    seats.second("dry-second", Presence::Idle);
    assert_eq!(seats.called(), [FIRST, LEAD]);
    assert_eq!(seats.called(), [""; 0], "FIRST has time to take it");
    let after = "2026-12-17T10:08:00Z";
    let now = NOW.parse().unwrap();
    assert_eq!(seats.duty.next(now), Some(after.parse().unwrap()));
    for (at, told) in [
        ("2026-12-17T10:07:59Z", &[] as &[&str]),
        (after, &[SECOND]),
        ("2026-12-17T10:11:00Z", &[]),
    ] {
        seats.desk.at(at);
        assert_eq!(seats.called(), told, "{at}");
    }
}

/// Break: go by who heard alone, and a seat that somebody took rings the next one.
#[test]
fn a_take_in_time_lets_nobody_else_hear() {
    let mut seats = Seats::of(READY);
    seats.second("dry-second", Presence::Idle);
    seats.called();
    seats.take(FIRST, Some(URL)).unwrap();
    seats.desk.at("2026-12-17T10:08:00Z");
    assert_eq!(seats.called(), [""; 0]);
}

/// Breaks: ask by name alone; put a long conversation first; or one whose length is not known before one that is.
#[test]
fn the_shortest_conversation_hears_first() {
    let cases: [(&[(&str, u64)], &str); 3] = [
        (&[(FIRST, 900), (SECOND, 100)], SECOND),
        (&[(FIRST, 100), (SECOND, 900)], FIRST),
        (&[(SECOND, 900)], SECOND),
    ];
    for (sizes, first) in cases {
        let mut seats = Seats::of(READY);
        seats.second("dry-second", Presence::Idle);
        seats.duty.sizes = Arc::new(Sizes::of(sizes));
        assert_eq!(seats.called(), [first, LEAD], "{sizes:?}");
    }
}

/// Break: go by the conversations' lengths alone, or by the last reader alone, who is at work.
#[test]
fn who_judged_the_request_before_hears_first() {
    let mut seats = Seats::of(READY);
    seats.second("dry-second", Presence::Idle);
    seats.verdict(SECOND, "developer", Decision::Approve);
    seats.verdict(FIRST, "developer", Decision::Approve);
    seats.is(FIRST, "developer", Presence::Working);
    seats.desk.hire(THIRD, "dry-third", "developer");
    seats.is(THIRD, "developer", Presence::Idle);
    seats.duty.sizes = Arc::new(Sizes::of(&[(SECOND, 900), (THIRD, 100)]));
    seats.github(Told { sha: NEXT, ..READY });
    assert_eq!(seats.called(), [SECOND, LEAD]);
}

/// Break: forget who let the time of a seat pass once the next member heard, and it goes back to them before the others.
#[test]
fn who_let_the_time_of_a_seat_pass_hears_after_all_others() {
    let mut seats = Seats::of(READY);
    seats.second("dry-second", Presence::Idle);
    seats.desk.hire(THIRD, "dry-third", "developer");
    seats.is(THIRD, "developer", Presence::Idle);
    let sizes = [(FIRST, 100), (SECOND, 500), (THIRD, 900)];
    seats.duty.sizes = Arc::new(Sizes::of(&sizes));
    assert_eq!(seats.called(), [FIRST, LEAD]);
    seats.take(FIRST, Some(URL)).unwrap();
    assert_eq!(seats.called(), [""; 0]);
    for (at, told) in [("10:20", SECOND), ("10:23", THIRD), ("10:26", FIRST)] {
        seats.desk.at(&format!("2026-12-17T{at}:00Z"));
        assert_eq!(seats.called(), [told], "{at}");
    }
}

/// Break: choose for each seat by itself, and one member hears of both while another rests.
#[test]
fn two_open_requests_go_to_two_members() {
    let mut seats = Seats::of(READY);
    seats.second("dry-second", Presence::Idle);
    seats.requests(10..=10);
    let mut calls = seats.called();
    calls.retain(|to| to != LEAD);
    assert_eq!(calls, [FIRST, SECOND]);
}

/// Break: ask one whatever the settings say.
#[test]
fn the_settings_say_how_many_hear_at_a_time() {
    let mut seats = Seats::of(READY);
    seats.second("dry-second", Presence::Idle);
    let mut config = seats.duty.settings.now().config.clone();
    config.routing.calls_at_once = NonZeroUsize::new(2).unwrap();
    seats.duty.settings = configured(config, StaffLimits::default());
    assert_eq!(seats.called(), [FIRST, SECOND, LEAD]);
}

/// Break: go by today's three minutes where the settings say another time, in the calls, in what they say, or at the end of a
/// turn.
#[test]
fn the_settings_say_when_the_next_ones_hear() {
    let mut seats = Seats::waiting(READY, "next = \"6m\"");
    seats.second("dry-second", Presence::Working);
    let told = seats.turn();
    let (_, ask) = told.iter().find(|(to, _)| to == FIRST).unwrap();
    assert!(ask.contains("Without a take in 6 minutes"), "{ask}");
    seats.desk.at("2026-12-17T10:10:00Z");
    assert_eq!(seats.hears(SECOND), None, "FIRST has time to take it");
    seats.is(SECOND, "developer", Presence::Idle);
    assert_eq!(seats.called(), [""; 0]);
    let due = "2026-12-17T10:11:00Z".parse().unwrap();
    assert_eq!(
        seats.duty.next("2026-12-17T10:10:00Z".parse().unwrap()),
        Some(due)
    );
    seats.desk.at("2026-12-17T10:11:00Z");
    assert_eq!(seats.called(), [SECOND]);
}

/// Break: go by today's quarter of an hour where the settings say another time, in the calls or in what they say.
#[test]
fn the_settings_say_how_long_a_seat_is_one_s_alone() {
    let mut seats = Seats::waiting(READY, "seat = \"40m\"");
    seats.second("dry-second", Presence::Working);
    seats.called();
    let mut said = seats.take(FIRST, None).unwrap();
    said.extend(seats.turn().into_iter().map(|(_, text)| text));
    assert!(said.contains("In 40 minutes without one"), "{said}");
    seats.is(SECOND, "developer", Presence::Idle);
    seats.desk.at("2026-12-17T10:44:00Z");
    assert_eq!(seats.called(), [""; 0]);
    seats.desk.at("2026-12-17T10:45:00Z");
    assert_eq!(seats.called(), [SECOND]);
}

/// Break: go by today's twenty minutes where the settings say another time, in the ask or in what it says.
#[test]
fn the_settings_say_when_the_lead_hears_of_the_last_seat() {
    let mut seats = Seats::waiting(PASSED, "alone = \"7m\"");
    seats.verdict(LEAD, "team-lead", Decision::Approve);
    assert_eq!(seats.called(), [FIRST]);
    seats.desk.at("2026-12-17T10:11:00Z");
    assert_eq!(seats.called(), [""; 0]);
    seats.desk.at("2026-12-17T10:12:00Z");
    let told = seats.turn();
    let [(to, text)] = told.as_slice() else {
        panic!("{told:?}")
    };
    assert_eq!(to, LEAD);
    assert!(text.contains("7 minutes"), "{text}");
}

/// Breaks: tell one whose turn ends while another has time to take the seat; tell it twice, or of a seat that is not for
/// it; or ring the next one at rest though this one just heard.
#[test]
fn a_member_whose_turn_ends_hears_of_a_seat_that_nobody_was_just_told_of() {
    let mut seats = Seats::of(READY);
    seats.second("dry-second", Presence::Working);
    seats.desk.hire(THIRD, "dry-third", "developer");
    seats.is(THIRD, "developer", Presence::Working);
    assert_eq!(seats.called(), [FIRST, LEAD]);
    assert_eq!(seats.hears(SECOND), None, "FIRST has time to take it");
    seats.is(THIRD, "developer", Presence::Idle);
    seats.desk.at("2026-12-17T10:08:00Z");
    assert_eq!(seats.hears(ARCHITECT), None, "no seat of its role");
    assert_eq!(seats.hears(AUTHOR), None, "its own request");
    assert_eq!(seats.hears(FIRST), None, "it heard");
    assert!(seats.hears(SECOND).is_some());
    assert_eq!(seats.hears(SECOND), None, "once");
    assert_eq!(seats.called(), [""; 0], "SECOND has time to take it");
    seats.desk.at("2026-12-17T10:11:00Z");
    assert_eq!(seats.called(), [THIRD]);
}

/// Breaks: tell nobody while a whole role is at work; wake it; tell all of it at once; tell it beside one who is at rest;
/// or count what rode as heard, and a turn that ends unread names no review.
#[test]
fn a_role_that_is_all_at_work_hears_of_an_open_seat_beside_its_work() {
    use Presence::{
        Idle,
        Working,
    };
    let mut seats = Seats::of(READY);
    seats.second("dry-second", Working);
    seats.is(FIRST, "developer", Working);
    let Passed::Told(ids) = seats.desk.duties.turn(&mut seats.duty) else {
        panic!("the turn did not run")
    };
    let sent = ids.into_iter().map(|id| seats.desk.room.logged(id));
    let mut told: Vec<_> = sent
        .map(|sent| (sent.to.join(" "), sent.wake, sent.notice))
        .collect();
    told.sort_by(|one, other| one.0.cmp(&other.0));
    let drawn = told[0].0.clone();
    let other = if drawn == FIRST { SECOND } else { FIRST };
    let rides = (drawn.clone(), Some(Wake::Ride), true);
    let wakes = (LEAD.to_owned(), Some(Wake::Now), true);
    assert_eq!(told, [rides, wakes]);
    assert_eq!(seats.called(), [""; 0], "once");
    seats.desk.at("2026-12-17T10:08:00Z");
    assert_eq!(seats.called(), [other], "the next one");

    seats.desk.at("2026-12-17T10:11:00Z");
    assert!(seats.hears(&drawn).is_some(), "its turn ends");
    seats.desk.at("2026-12-17T10:14:00Z");
    seats.is(other, "developer", Idle);
    assert_eq!(seats.called(), [other]);
    seats.take(other, Some(URL)).unwrap();
}

/// Breaks: ask those at work by their conversations or by who judged before, and one of them hears first each time; or
/// draw the author or a member that is off.
#[test]
fn of_a_role_that_is_all_at_work_anyone_may_hear_first() {
    let mut first = BTreeSet::new();
    for seed in 0..8 {
        let mut seats = Seats::of(READY);
        seats.second("dry-second", Presence::Working);
        seats.is(FIRST, "developer", Presence::Working);
        seats.desk.hire(THIRD, "dry-third", "developer");
        seats.is(THIRD, "developer", Presence::Off);
        seats.verdict(FIRST, "developer", Decision::Approve);
        seats.duty.sizes = Arc::new(Sizes::of(&[(FIRST, 100), (SECOND, 900)]));
        seats.duty.seed = seed;
        seats.github(Told { sha: NEXT, ..READY });
        let mut told = seats.called();
        told.retain(|to| to != LEAD);
        assert_eq!(told.len(), 1, "one at a time: {told:?}");
        first.extend(told);
    }
    assert_eq!(first, [FIRST, SECOND].map(str::to_owned).into());
}

/// Breaks: give a seat to two; give it to one of another role or to who wrote the request; tell nobody who has it; or send
/// who took it a message of what its command said.
#[test]
fn the_first_take_gets_the_seat() {
    let mut seats = Seats::of(READY);
    seats.second("dry-second", Presence::Idle);
    assert!(
        seats
            .take(FIRST, Some(URL))
            .unwrap_err()
            .contains("has no open seat: `co` started just now"),
        "before a look"
    );
    seats.called();
    let nothing = "no review waits that you can take: you hear of the next one";
    assert_eq!(seats.take(ARCHITECT, None).unwrap_err(), nothing);
    assert_eq!(seats.take(AUTHOR, None).unwrap_err(), nothing);
    assert_eq!(seats.reading(FIRST), None, "nobody has it");
    let before = seats.unread(FIRST);
    let ask = seats.take(FIRST, Some(URL)).unwrap();
    assert_eq!(seats.unread(FIRST), before, "its command says it");
    let since = seats.duty.board.seats(&pull(URL)).unwrap().seats;
    let since = since.iter().find(|seat| seat.name.is_some()).unwrap().since;
    assert_eq!(seats.reading(FIRST), Some(since));
    assert_eq!(seats.reading(SECOND), None, "it is another's");
    assert!(
        ask.contains("waits for your review, as developer")
            && ask.contains(&format!("`co verdict {URL} --last` hands the form in")),
        "{ask}"
    );
    let refused = seats.take(SECOND, Some(URL)).unwrap_err();
    assert!(
        refused.contains("developer: dry-peer reads since"),
        "{refused}"
    );
    assert_eq!(seats.take(SECOND, None).unwrap_err(), nothing);
    assert_eq!(seats.called(), Vec::<String>::new());
    assert_eq!([FIRST, SECOND].map(|member| seats.open(member)), [1, 0]);
    assert!(seats.take(SECOND, Some(URL)).is_err(), "after a look too");
}

/// Breaks: leave a seat with its first reader once it passed on; keep an approve that a push made old; say anything of a
/// request before the first look; leave a change of it without a word to the page; or send one where nothing changed.
#[test]
fn the_reviews_of_a_request_show_how_each_stands_and_who_reads() {
    let at = |at: &str| At::from(at.parse::<jiff::Timestamp>().expect("a moment"));
    let free = |since| ReviewStands::Free { since: at(since) };
    let read = |by: &str, since| ReviewStands::Read {
        by: by.to_owned(),
        since: at(since),
    };
    let mut seats = Seats::of(READY);
    seats.second("dry-second", Presence::Working);
    let mut rung = 0;
    let mut shows = |seats: &Seats, now: [&ReviewStands; 2], rings: u64| {
        let reviews = seats.duty.board.reviews().remove(&pull(URL));
        let reviews: BTreeMap<Group, ReviewStands> = reviews
            .expect("its reviewers are called")
            .into_iter()
            .map(|one| (one.group, one.stands))
            .collect();
        let of = |role: &str| &reviews[&vec![role.to_owned()]];
        assert_eq!([of("developer"), of("team-lead")], now);
        rung += rings;
        assert_eq!(seats.desk.room.moves(Part::Seats), rung, "{now:?}");
    };
    assert_eq!(seats.duty.board.reviews(), BTreeMap::new());
    seats.called();
    shows(&seats, [&free(NOW), &free(NOW)], 1);
    seats.called();
    shows(&seats, [&free(NOW), &free(NOW)], 0);
    seats.take(FIRST, None).unwrap();
    shows(&seats, [&read(FIRST, NOW), &free(NOW)], 1);

    seats.verdict(LEAD, "team-lead", Decision::Approve);
    seats.called();
    let given = ReviewStands::Given {
        by: LEAD.to_owned(),
        decision: Decision::Approve,
        at: at(AT),
    };
    shows(&seats, [&read(FIRST, NOW), &given], 1);

    let later = "2026-12-17T10:20:00Z";
    seats.desk.at(later);
    seats.is(SECOND, "developer", Presence::Idle);
    seats.called();
    shows(&seats, [&free(later), &given], 1);
    seats.take(SECOND, None).unwrap();
    shows(&seats, [&read(SECOND, later), &given], 1);

    seats.github(Told { sha: NEXT, ..READY });
    seats.called();
    shows(&seats, [&read(SECOND, later), &read(LEAD, later)], 1);
}

/// Break: look for a verdict in a role of the group alone, and the page shows no review once the owner approved.
#[test]
fn the_owners_approve_stands_for_each_review() {
    let mut seats = Seats::of(READY);
    seats.called();
    seats.verdict(OWNER_WORD, OWNER_WORD, Decision::Approve);
    seats.called();
    let reviews = seats.duty.board.reviews().remove(&pull(URL));
    let given = ReviewStands::Given {
        by: OWNER_WORD.to_owned(),
        decision: Decision::Approve,
        at: At::from(AT.parse::<jiff::Timestamp>().expect("a moment")),
    };
    let stands: Vec<ReviewStands> = reviews
        .expect("it needs reviews")
        .into_iter()
        .map(|one| one.stands)
        .collect();
    assert_eq!(stands, [given.clone(), given]);
}

/// Break: take the first request of the list, and the one that waits longest goes on waiting.
#[test]
fn a_take_without_a_link_gets_the_seat_that_waited_longest() {
    let mut seats = Seats::of(READY);
    seats.requests(10..=10);
    let tenth = URL.replace("/pull/9", "/pull/10");
    seats.duty.news.hear(&moved());
    seats.called();
    seats.take(FIRST, Some(URL)).unwrap();
    seats.verdict(FIRST, "developer", Decision::Approve);
    seats.called();
    seats.second("dry-second", Presence::Idle);
    seats.is(FIRST, "developer", Presence::Working);
    seats.desk.at("2026-12-17T10:09:00Z");
    let mut github = FakeGitHub::from(Told { sha: NEXT, ..READY });
    READY.add(&tenth, &mut github);
    seats.reads(Arc::new(github));
    seats.duty.news.hear(&moved());
    seats.called();
    let taken = [(); 2].map(|()| seats.take(SECOND, None).unwrap());
    let links = taken.each_ref().map(|ask| ask.split(' ').next().unwrap());
    assert_eq!(links, [&tenth, URL]);
}

/// Break: give the seat that waited longest all the same, and whoever asked at the other review waits on.
#[test]
fn a_take_without_a_link_gets_the_seat_that_an_ask_waits_at() {
    let mut seats = Seats::of(READY);
    seats.requests(10..=10);
    seats.second("dry-second", Presence::Idle);
    seats.duty.news.hear(&moved());
    seats.called();
    let tenth = URL.replace("/pull/9", "/pull/10");
    let address = format!(
        "developer/review/{}",
        tenth
            .replace("https://github.com/", "")
            .replace("/pull/", "#")
    );
    let ask = seats.desk.room.read(Mailroom::next_id);
    let line = format!(
        r#"{{"id":"{ask}","at":"2026-12-17T10:00:00+00:00","sender":"{AUTHOR}","name":"dry-author","to":["{address}"],"address":"{address}","text":"Which base?"}}"#
    );
    let sent: Sent = serde_json::from_str(&line).unwrap();
    seats.desk.room.add(vec![Record::Sent(sent)]).unwrap();
    let taken = seats.take(SECOND, None).unwrap();
    assert_eq!(taken.split(' ').next(), Some(&*tenth));
}

/// Break: tell the lead of the task though it rests, and nobody reads that the seat stays empty.
#[test]
fn a_seat_that_nobody_can_fill_is_told_to_somebody_at_work_while_its_lead_rests() {
    let mut seats = Seats::of(READY);
    seats.other_lead();
    seats.is(FIRST, "developer", Presence::Off);
    seats.desk.rests(&name(LEAD));
    let nobody = format!("Nobody can review {URL} as developer");
    let calls = seats.turn();
    let told = calls.iter().filter(|(_, text)| text.starts_with(&nobody));
    let told: Vec<&str> = told.map(|(to, _)| to.as_str()).collect();
    assert_eq!(told, [MANAGER], "{calls:?}");
}

/// Breaks: call a member whose limits say that it takes no review; or leave a seat that nobody can fill without a word,
/// or with one at each pass; or take the word about it for the lead's own call, which is then taken back; or show the
/// page that the seat is free.
#[test]
fn a_seat_that_nobody_can_fill_is_the_leads_once() {
    let mut seats = Seats::of(READY);
    seats.is(FIRST, "developer", Presence::Off);
    seats.second("dev-7", Presence::Idle);
    seats.duty.sends.settings = settings(Build::compiled().limits().unwrap());
    let calls = seats.turn();
    let to: Vec<&str> = calls.iter().map(|(to, _)| to.as_str()).collect();
    assert_eq!(to, [LEAD, LEAD]);
    let nobody = format!("Nobody can review {URL} as developer");
    assert_eq!(
        calls
            .iter()
            .filter(|(_, text)| text.starts_with(&nobody))
            .count(),
        1,
        "{calls:?}"
    );
    let names = format!("`co msg send {URL}#<role> --verdict {URL} --body-file -`");
    assert!(
        calls
            .iter()
            .any(|(_, text)| text.starts_with(&nobody) && text.contains(&names)),
        "{calls:?}"
    );
    assert_eq!(seats.stands("developer"), ReviewStands::NobodyCan);
    let told = seats.desk.room.moves(Part::Seats);
    for _ in 0..2 {
        assert_eq!(seats.called(), Vec::<String>::new());
        assert_eq!(seats.open(LEAD), 1, "the word about the seat");
    }
    seats.is(FIRST, "developer", Presence::Idle);
    assert_eq!(seats.called(), [FIRST]);
    let stands = seats.stands("developer");
    assert!(matches!(stands, ReviewStands::Free { .. }), "{stands:?}");
    assert_eq!(seats.desk.room.moves(Part::Seats), told + 1);
    assert_eq!(
        seats.open(LEAD),
        0,
        "the word goes once somebody can fill the seat"
    );
}

/// Breaks: go by when the seat opened and not by its last call; ask at each pass; leave out whom `co` called or who takes
/// such reviews; or let the ask stand once somebody reads.
#[test]
fn the_last_seat_that_nobody_takes_is_the_leads_once_until_a_take() {
    let mut seats = Seats::of(PASSED);
    seats.second("dry-second", Presence::Idle);
    seats.verdict(LEAD, "team-lead", Decision::Approve);
    assert_eq!(seats.called(), [FIRST]);
    seats.desk.at("2026-12-17T10:08:00Z");
    assert_eq!(seats.called(), [SECOND]);
    seats.is(SECOND, "developer", Presence::Off);
    seats.desk.hire(THIRD, "dry-third", "developer");
    seats.is(THIRD, "developer", Presence::Off);
    for at in ["2026-12-17T10:12:00Z", "2026-12-17T10:27:59Z"] {
        seats.desk.at(at);
        assert_eq!(seats.called(), [""; 0], "{at}");
    }
    let due = "2026-12-17T10:28:00Z";
    let next = seats.duty.next(due.parse().unwrap());
    assert_eq!(next, Some(due.parse().unwrap()));
    seats.desk.at(due);
    let told = seats.turn();
    let [(to, text)] = told.as_slice() else {
        panic!("{told:?}")
    };
    assert_eq!(to, LEAD);
    let says = [
        format!("{URL} lacks one review alone, as developer"),
        "**Called:** dry-peer, dry-second.".to_owned(),
        "**Takes such reviews now:** dry-peer.".to_owned(),
        format!("`co msg send {URL}#<role> --verdict {URL} --body-file -`"),
    ];
    for says in says {
        assert!(text.contains(&says), "{says}: {text}");
    }
    seats.desk.at("2026-12-17T11:28:00Z");
    assert_eq!(seats.called(), [""; 0]);
    assert_eq!(seats.open(LEAD), 1);
    seats.take(FIRST, Some(URL)).unwrap();
    seats.called();
    assert_eq!(seats.open(LEAD), 0);
}

/// Break: let the ask stand after the verdict.
#[test]
fn a_verdict_ends_the_leads_ask_about_the_last_seat() {
    let mut seats = Seats::of(PASSED);
    seats.verdict(LEAD, "team-lead", Decision::Approve);
    seats.called();
    seats.desk.at("2026-12-17T10:25:00Z");
    assert_eq!(seats.called(), [LEAD]);
    seats.verdict(FIRST, "developer", Decision::Approve);
    assert_eq!(seats.called(), [""; 0]);
    assert_eq!(seats.open(LEAD), 0);
}

/// Breaks: go on counting from the last commit's call, or let the ask about that one stand.
#[test]
fn a_new_commit_starts_the_last_seats_time_anew() {
    let mut seats = Seats::of(PASSED);
    seats.verdict(LEAD, "team-lead", Decision::Approve);
    seats.called();
    seats.desk.at("2026-12-17T10:25:00Z");
    assert_eq!(seats.called(), [LEAD]);
    seats.github(Told {
        sha: NEXT,
        ..PASSED
    });
    let approves = Verdict {
        name: name(LEAD),
        sha: Some(commit_id(NEXT)),
        ..verdict_of("team-lead", Decision::Approve)
    };
    seats.write(LEAD, approves);
    assert_eq!(seats.called(), [""; 0]);
    assert_eq!(seats.open(LEAD), 0);
    seats.desk.at("2026-12-17T10:44:59Z");
    assert_eq!(seats.called(), [""; 0]);
    seats.desk.at("2026-12-17T10:45:00Z");
    assert_eq!(seats.called(), [LEAD]);
}

/// Breaks: ask while a second seat is open, a check runs or failed, or the author has changes to answer; of a design that
/// is a draft; or by the checks of another commit.
#[test]
fn a_seat_that_is_not_all_a_request_lacks_is_no_ask_of_the_lead() {
    let late = "2026-12-17T10:26:00Z";
    let mut two = Seats::of(Told {
        file: DESIGN,
        ..PASSED
    });
    two.verdict(LEAD, "team-lead", Decision::Approve);
    two.called();
    two.desk.at(late);
    assert_eq!(two.called(), [""; 0], "the architect's seat is open too");

    let mut asked = Seats::of(PASSED);
    asked.found(LEAD, "team-lead", Decision::Changes, vec![found()]);
    asked.called();
    asked.desk.at(late);
    assert_eq!(asked.called(), [""; 0], "its author has to push");

    let mut draft = Seats::of(Told {
        draft: true,
        ..PASSED
    });
    draft.calls_designer("developer");
    assert_eq!(draft.called(), [ARCHITECT]);
    draft.desk.at(late);
    assert_eq!(draft.called(), [""; 0], "it is a draft");

    let mut older = FakeGitHub::from(PASSED);
    older.ci.get_mut(URL).unwrap().head = commit_id(NEXT);
    let mut other = Seats::of(PASSED);
    other.reads(Arc::new(older));
    other.verdict(LEAD, "team-lead", Decision::Approve);
    other.called();
    other.desk.at(late);
    assert_eq!(other.called(), [""; 0], "another commit passed");

    for checks in [RollupState::Pending, RollupState::Failure] {
        let mut seats = Seats::of(Told {
            checks: Some(checks),
            ..READY
        });
        seats.verdict(LEAD, "team-lead", Decision::Approve);
        seats.called();
        seats.desk.at(late);
        assert_eq!(seats.called(), [""; 0], "{checks:?}");
        let again = "2026-12-17T10:31:00Z".parse().unwrap();
        assert_eq!(seats.duty.next(again), Some(again), "{checks:?}");
        seats.github(PASSED);
        assert_eq!(seats.called(), [LEAD], "{checks:?} until now");
    }
}

/// Breaks: leave out who heard beside its work, or who had the seat and gave no verdict.
#[test]
fn the_leads_ask_names_who_heard_at_work_and_who_let_the_time_pass() {
    let mut seats = Seats::of(PASSED);
    seats.second("dry-second", Presence::Working);
    seats.verdict(LEAD, "team-lead", Decision::Approve);
    seats.called();
    seats.take(FIRST, Some(URL)).unwrap();
    seats.is(FIRST, "developer", Presence::Working);
    seats.called();
    seats.desk.at("2026-12-17T10:20:00Z");
    assert_eq!(seats.called(), [SECOND], "it hears beside its work");
    seats.is(FIRST, "developer", Presence::Off);
    seats.desk.at("2026-12-17T10:40:00Z");
    let told = seats.turn();
    let [(to, text)] = told.as_slice() else {
        panic!("{told:?}")
    };
    assert_eq!(to, LEAD);
    assert!(text.contains("**Called:** dry-peer, dry-second."), "{text}");
}

/// Breaks: show the page that nobody can take a free seat of stopped work; or say nothing of the stop, or at each pass.
#[test]
fn a_free_seat_of_stopped_work_stands_as_stopped() {
    let mut seats = Seats::of(READY);
    assert!(!seats.called().is_empty());
    let free = seats.stands("developer");
    assert!(matches!(free, ReviewStands::Free { .. }), "{free:?}");
    let told = seats.desk.room.moves(Part::Seats);
    seats.stops();
    for _ in 0..2 {
        assert_eq!(seats.called(), [""; 0]);
        assert_eq!(seats.stands("developer"), ReviewStands::Stopped);
        assert_eq!(seats.desk.room.moves(Part::Seats), told + 1);
    }
}

/// Break: take the lead's ask back while the work is stopped, or GitHub does not tell of the request.
#[test]
fn the_leads_ask_stands_through_a_stop_and_a_silent_github() {
    for stops in [true, false] {
        let mut seats = Seats::of(PASSED);
        seats.verdict(LEAD, "team-lead", Decision::Approve);
        seats.called();
        seats.desk.at("2026-12-17T10:25:00Z");
        assert_eq!(seats.called(), [LEAD]);
        if stops {
            seats.stops();
        } else {
            let mut silent = FakeGitHub::from(PASSED);
            silent.head_states.clear();
            seats.reads(Arc::new(silent));
            seats.duty.news.hear(&moved());
        }
        assert_eq!(seats.called(), [""; 0], "stops: {stops}");
        assert_eq!(seats.open(LEAD), 1, "stops: {stops}");
    }
}

/// Break: read the checks while the takes wait.
#[test]
fn a_member_hears_of_a_seat_while_github_tells_the_checks() {
    let mut seats = Seats::of(PASSED);
    seats.verdict(LEAD, "team-lead", Decision::Approve);
    seats.called();
    let takes = seats.takes();
    let (says, heard) = mpsc::channel();
    let answered = Arc::new(Mutex::new(None));
    let keeps = Arc::clone(&answered);
    let ask = move || {
        thread::spawn(move || {
            let offer = Answer::<HearRoute>::answer(&takes, &asking(FIRST), ());
            let _ = says.send(offer.is_ok());
        });
        *keeps.lock().unwrap() = heard.recv_timeout(Duration::from_secs(5)).ok();
    };
    *seats.duty.github.while_checking.lock().unwrap() = Some(Box::new(ask));
    seats.desk.at("2026-12-17T10:25:00Z");
    assert_eq!(seats.called(), [LEAD]);
    assert_eq!(*answered.lock().unwrap(), Some(true));
}

/// Break: take a request without any check for one whose checks are not in.
#[test]
fn the_last_seat_of_a_request_without_checks_is_the_leads_too() {
    let mut seats = Seats::of(Told {
        checks: None,
        ..READY
    });
    seats.verdict(LEAD, "team-lead", Decision::Approve);
    seats.called();
    seats.desk.at("2026-12-17T10:25:00Z");
    assert_eq!(seats.called(), [LEAD]);
}

/// Breaks: let who took a seat keep it for good; take it from who said that they read before their time; count a push for
/// a new take; give no more time to who asks; or give it twice.
#[test]
fn a_seat_without_a_verdict_goes_back_to_the_role_after_a_quarter_of_an_hour() {
    for (closes, longer) in [(false, false), (true, false), (false, true), (true, true)] {
        let mut seats = Seats::of(READY);
        seats.second("dry-second", Presence::Working);
        seats.called();
        seats.take(FIRST, None).unwrap();
        seats.called();
        if closes {
            seats.close(FIRST);
        }
        let ends = if longer {
            assert!(
                seats
                    .take(FIRST, Some(URL))
                    .unwrap()
                    .contains("stays yours")
            );
            assert!(seats.take(FIRST, Some(URL)).unwrap().contains("once"));
            ["2026-12-17T10:34:00Z", "2026-12-17T10:35:00Z"]
        } else {
            ["2026-12-17T10:19:00Z", "2026-12-17T10:20:00Z"]
        };
        seats.is(SECOND, "developer", Presence::Idle);
        seats.github(Told { sha: NEXT, ..READY });
        for (at, told) in ends.into_iter().zip([&[] as &[&str], &[SECOND]]) {
            seats.desk.at(at);
            assert_eq!(seats.called(), told, "{at}: {closes} {longer}");
        }
        assert_eq!(seats.open(FIRST), 0, "its ask went back");
        assert_eq!(seats.called(), Vec::<String>::new());
        seats.take(SECOND, None).unwrap();
    }
}

/// Breaks: leave out of a call, or of a taken seat's ask, that the verdict ends it; or say so of a design, which no verdict
/// ends.
#[test]
fn a_call_says_that_the_verdict_ends_it_and_a_design_s_does_not() {
    let acts = |seats: &Seats, member: &str| -> Vec<Vec<AskedAct>> {
        let asks = |mailroom: &Mailroom| {
            let inbox = mailroom.inbox(member);
            inbox.queue().map(|ask| ask.acts.clone()).collect()
        };
        seats.desk.room.read(asks)
    };
    let verdict = vec![AskedAct::Verdict(pull(URL).into())];
    let mut seats = Seats::of(READY);
    seats.verdict(FIRST, "developer", Decision::Approve);
    seats.github(Told { sha: NEXT, ..READY });
    seats.called();
    assert_eq!(acts(&seats, FIRST), slice::from_ref(&verdict), "called");
    seats.take(LEAD, Some(URL)).unwrap();
    assert_eq!(acts(&seats, LEAD), [verdict], "taken");

    let mut seats = Seats::of(DRAFT);
    seats.calls_designers();
    seats.called();
    seats.take(ARCHITECT, Some(URL)).unwrap();
    assert_eq!(acts(&seats, ARCHITECT), [Vec::new()]);
}

/// Breaks: leave the seat its reader's until the time ends; hand it to the one who gave it back, as its last reader; tell them
/// of it again at that commit, or never after a push; or keep their ask.
#[test]
fn a_seat_given_back_is_the_roles_at_once_and_not_its_givers_at_that_commit() {
    let mut seats = Seats::of(READY);
    seats.verdict(FIRST, "developer", Decision::Approve);
    seats.github(Told { sha: NEXT, ..READY });
    assert_eq!(seats.called(), [FIRST, LEAD], "its last reader has it");
    seats.second("dry-second", Presence::Idle);
    assert_eq!(
        seats.leave(FIRST, URL),
        Ok(format!("{URL} is open to its role again."))
    );
    assert_eq!((seats.open(FIRST), seats.reading(FIRST)), (0, None));
    let twice = seats.leave(FIRST, URL).unwrap_err();
    assert!(twice.contains("you have no review"), "{twice}");
    assert_eq!(seats.hears(FIRST), None, "nor as its turn ends");
    assert_eq!(seats.called(), [SECOND]);

    // Who took it lets the time pass, and its giver still hears nothing.
    seats.take(SECOND, None).unwrap();
    assert_eq!(seats.called(), [""; 0]);
    seats.is(SECOND, "developer", Presence::Off);
    for at in ["2026-12-17T10:21:00Z", "2026-12-17T10:24:00Z"] {
        seats.desk.at(at);
        assert!(!seats.called().contains(&FIRST.to_owned()), "{at}");
    }
    let third = "dddddddddddddddddddddddddddddddddddddddd";
    seats.github(Told {
        sha: third,
        ..READY
    });
    assert!(seats.called().contains(&FIRST.to_owned()), "after a push");
    seats.take(FIRST, None).unwrap();
}

/// Breaks: keep a seat closed that is given back and taken by another before a pass; or forget there who gave it back.
#[test]
fn a_seat_given_back_can_be_taken_before_the_next_pass() {
    let mut seats = Seats::of(READY);
    seats.second("dry-second", Presence::Working);
    seats.called();
    seats.take(FIRST, None).unwrap();
    seats.called();
    seats.leave(FIRST, URL).unwrap();
    seats.take(SECOND, Some(URL)).unwrap();
    assert_eq!(seats.called(), [""; 0]);
    assert_eq!((seats.open(FIRST), seats.open(SECOND)), (0, 1));
    assert!(seats.reading(SECOND).is_some());

    seats.leave(SECOND, URL).unwrap();
    seats.take(FIRST, Some(URL)).unwrap();
    assert_eq!(seats.called(), [""; 0]);
    assert!(
        seats.reading(FIRST).is_some(),
        "who gave it back may take it"
    );
}

/// Break: give who heard of a seat, took it and gave it back the time to take it, and the next one hears later.
#[test]
fn a_seat_given_back_before_a_pass_saw_it_taken_waits_for_nobody() {
    let mut seats = Seats::of(READY);
    seats.second("dry-second", Presence::Idle);
    assert_eq!(seats.called(), [FIRST, LEAD]);
    seats.take(FIRST, None).unwrap();
    seats.leave(FIRST, URL).unwrap();
    assert_eq!(seats.called(), [SECOND]);
}

/// Break: take the seat from the one who alone can fill it, and the next pass calls them again.
#[test]
fn who_alone_can_fill_a_seat_does_not_give_it_back() {
    let mut seats = Seats::of(READY);
    seats.is(LEAD, "team-lead", Presence::Off);
    seats.called();
    let refused = seats.leave(LEAD, URL).unwrap_err();
    assert!(refused.contains("stays yours"), "{refused}");
    assert_eq!(seats.open(LEAD), 1);
}

/// Break: give the seat back to the last reader, who let its time pass, at the pass after the one that opened it.
#[test]
fn a_seat_that_its_last_reader_let_pass_stays_open_to_the_role() {
    let mut seats = Seats::of(READY);
    seats.second("dry-second", Presence::Idle);
    seats.called();
    seats.take(FIRST, None).unwrap();
    seats.verdict(FIRST, "developer", Decision::Approve);
    seats.called();
    seats.github(Told { sha: NEXT, ..READY });
    assert_eq!(seats.called(), [FIRST], "the last reader has it first");
    seats.desk.at("2026-12-17T10:20:00Z");
    assert_eq!(seats.called(), [SECOND], "its time is over");
    assert_eq!(seats.called(), Vec::<String>::new(), "the seat stays open");
    seats.take(SECOND, None).unwrap();
}

/// Who reads on after its time still reviews, until a verdict fills the seat. Breaks: count who has the seat now alone; count everybody
/// once the board is filled; or say that nobody reviews while nobody knows it.
#[test]
fn a_reader_whose_time_is_over_still_reviews() {
    let mut seats = Seats::of(READY);
    seats.second("dry-second", Presence::Idle);
    let board = seats.duty.board.clone();
    assert_eq!(board.reviews_now(FIRST), None);
    seats.called();
    assert_eq!(board.reviews_now(FIRST), Some(false));
    seats.take(FIRST, Some(URL)).unwrap();
    assert_eq!(board.reviews_now(FIRST), Some(true));
    seats.desk.at("2026-12-17T10:20:00Z");
    seats.called();
    assert_eq!(seats.reader(), None, "its time is over");
    assert_eq!(board.reviews_now(FIRST), Some(true));
    seats.take(SECOND, Some(URL)).unwrap();
    seats.called();
    for (member, reviews) in [(FIRST, true), (SECOND, true), (LEAD, false)] {
        assert_eq!(board.reviews_now(member), Some(reviews), "{member}");
    }
    seats.verdict(SECOND, "developer", Decision::Approve);
    seats.called();
    for member in [FIRST, SECOND] {
        assert_eq!(board.reviews_now(member), Some(false), "{member}");
    }
}

/// Break: hand an open seat to its last reader, who rests again, though the role heard that the first take gets it.
#[test]
fn an_open_seat_is_only_taken() {
    let mut seats = Seats::of(READY);
    seats.second("dry-second", Presence::Idle);
    seats.verdict(FIRST, "developer", Decision::Approve);
    seats.is(FIRST, "developer", Presence::Working);
    seats.github(Told { sha: NEXT, ..READY });
    assert_eq!(seats.called(), [SECOND, LEAD]);
    seats.is(FIRST, "developer", Presence::Idle);
    seats.called();
    assert_eq!(seats.open(FIRST), 0, "it hears of the seat and has no ask");
    seats.take(SECOND, None).unwrap();
}

/// Breaks: know a review of no lead, whose conversation no log tells of; give the one of somebody else, or one whose verdict is given;
/// or count the look at it as an ask for more time.
#[test]
fn the_review_that_a_member_reads_is_told_by_its_seat() {
    let mut seats = Seats::of(READY);
    seats.called();
    let held = |seats: &Seats, member: &str| {
        let held = seats
            .takes()
            .held(&asking(member), &"c-1".to_owned())
            .unwrap();
        held.map(|taken| taken.change)
    };
    for member in [FIRST, LEAD] {
        assert_eq!(held(&seats, member), None, "{member}");
        seats.take(member, Some(URL)).unwrap();
        for _ in 0..2 {
            assert_eq!(held(&seats, member), Some(pull(URL).into()), "{member}");
        }
        let longer = seats.take(member, Some(URL)).unwrap();
        assert_eq!(longer, format!("{URL} stays yours."));
    }
    seats.verdict(FIRST, "developer", Decision::Approve);
    seats.called();
    assert_eq!(held(&seats, FIRST), None);
    assert_eq!(held(&seats, LEAD), Some(pull(URL).into()));
}

/// A reviewer's chat is compacted once its verdict is given, and it finds a fault then. Breaks: refuse it the change, which its second
/// verdict needs; give it a seat or an ask for that; or give the change to who judged nothing, or a push has it read again.
#[test]
fn who_judged_a_change_may_read_it_once_more() {
    for decision in [Decision::Approve, Decision::Changes] {
        let mut seats = Seats::of(READY);
        seats.second("dry-second", Presence::Idle);
        seats.called();
        seats.take(FIRST, Some(URL)).unwrap();
        seats.verdict(FIRST, "developer", decision);
        seats.called();
        for _ in 0..2 {
            let taken = seats.taken(FIRST, Some(URL)).unwrap();
            assert!(taken.said.contains("is recorded"), "{}", taken.said);
            assert_eq!(
                (taken.reads, taken.action),
                (
                    Scope::Whole,
                    Some(Action::review("developer", pull(URL).into()))
                )
            );
        }
        assert_eq!(seats.open(FIRST), 0, "nothing is asked of it");
        seats.take(SECOND, Some(URL)).unwrap_err();
        seats.github(Told { sha: NEXT, ..READY });
        seats.called();
        let anew = seats.taken(FIRST, Some(URL)).unwrap();
        assert!(!anew.said.contains("is recorded"), "{}", anew.said);
    }
}

/// Break: tell who alone can fill a seat that others get it after a time.
#[test]
fn who_alone_can_fill_a_seat_is_told_of_no_time() {
    let mut seats = Seats::of(READY);
    seats.is(LEAD, "team-lead", Presence::Off);
    let told = seats.turn();
    let (_, ask) = told.iter().find(|(to, _)| to == LEAD).unwrap();
    assert!(
        ask.contains("your review") && !ask.contains("minutes"),
        "{ask}"
    );
    for _ in 0..2 {
        assert_eq!(
            seats.take(LEAD, Some(URL)),
            Ok(format!("{URL} stays yours."))
        );
    }
}

/// Break: keep the call of a member that left the staff, and nobody reads.
#[test]
fn a_member_that_leaves_the_staff_leaves_its_call_to_another() {
    let mut seats = Seats::of(READY);
    assert_eq!(seats.called(), [FIRST, LEAD]);
    seats.take(FIRST, None).unwrap();
    seats.second("dry-second", Presence::Idle);
    let fired = Change::Fired {
        at: NOW.parse::<jiff::Timestamp>().unwrap().into(),
        name: name(FIRST),
    };
    seats.desk.roster(fired, "staff fire");
    assert_eq!(seats.called(), [SECOND]);
    assert_eq!(seats.called(), Vec::<String>::new());
}

/// Breaks: look at the author alone, and a member judges what they wrote together; or refuse the author's ask of them.
#[test]
fn who_works_on_the_requests_row_is_not_called_for_it() {
    let mut seats = Seats::of(READY);
    seats.second("dry-second", Presence::Idle);
    seats
        .desk
        .plan(&[("Menu the menu", "dry-developer, dry-peer", "open")]);
    let row = PrRow {
        url: pull(URL).into(),
        row: "Menu".to_owned(),
        beside: Vec::new(),
    };
    seats.write(AUTHOR, row);
    assert_eq!(seats.called(), [SECOND, LEAD]);
    let help = format!("Which test shows the menu of {URL}?");
    assert_eq!(seats.by_hand("dry-peer", &help, judge()), None);
    assert!(seats.by_hand("dry-second", &help, judge()).is_some());
    assert_eq!(
        seats.by_hand("dry-second", &help, asks()),
        None,
        "a question reaches who has the seat"
    );
}

/// Breaks: pass over the author of now alone, in the calls or in a take.
#[test]
fn who_wrote_a_part_of_a_request_holds_no_review_seat_of_it() {
    let mut seats = Seats::of(READY);
    seats.second("dry-second", Presence::Idle);
    let left = Left {
        name: "dry-developer".to_owned(),
        row: "Menu".to_owned(),
        waits: Vec::new(),
        branch: None,
        done: String::new(),
        left: String::new(),
        tried: String::new(),
        known: String::new(),
        changes: String::new(),
        because: None,
        back: Some("Another row comes first.".to_owned()),
        handed_on: BTreeMap::from([(pull(URL).into(), "dry-peer".to_owned())]).into(),
    };
    seats.write(AUTHOR, left);
    seats.write(FIRST, linked(URL));
    seats.is(AUTHOR, "developer", Presence::Idle);
    assert_eq!(seats.called(), [SECOND, LEAD]);
    assert!(seats.take(AUTHOR, Some(URL)).is_err());
    assert!(seats.take(SECOND, Some(URL)).is_ok());
}

/// Breaks: keep the seat from the author while another of its role is free; call it in a conversation that knows more than the
/// review; go by the staff log alone, and an ask from the conversation of its work gets the seat; or
/// leave the seat to nobody where the author's conversation was begun for it.
#[test]
fn an_author_reads_its_own_request_only_in_the_conversation_of_its_review() {
    let mut seats = Seats::of(READY);
    seats.is(AUTHOR, "developer", Presence::Idle);
    let knows = |seats: &Seats, conversation: &str, actions: &[&str]| {
        let at: At = NOW.parse::<jiff::Timestamp>().unwrap().into();
        let began = Began {
            at,
            session: AUTHOR.to_owned(),
            conversation: conversation.to_owned(),
            empty: true,
        };
        seats.desk.roster(Change::Began(began), "began");
        let holds = Holds {
            at,
            session: AUTHOR.to_owned(),
            conversation: conversation.to_owned(),
            actions: actions.iter().map(|one| one.parse().unwrap()).collect(),
            begun: true,
            given: Vec::new(),
        };
        seats.desk.roster(Change::Holds(holds), "holds");
    };
    let review = Action::review("developer", pull(URL).into()).to_string();
    let work = format!("developer/work/{TASK}/Menu");
    knows(&seats, "c-1", &[&work, &review]);
    seats.is(FIRST, "developer", Presence::Working);
    seats.called();
    assert!(seats.take(AUTHOR, Some(URL)).is_err(), "it knows the work");
    knows(&seats, "c-2", &[&review]);
    seats.is(FIRST, "developer", Presence::Idle);
    seats.called();
    let from = |seats: &Seats, conversation: &str, url: Option<&str>| {
        seats.taken_from(AUTHOR, conversation, url)
    };
    let refused = from(&seats, "c-1", Some(URL)).expect_err("it asks from its work");
    assert!(refused.contains("you wrote a part of"), "{refused}");
    assert!(from(&seats, "c-1", None).is_err(), "nor the oldest seat");
    assert!(from(&seats, "c-2", Some(URL)).is_ok(), "a peer is free too");
    seats.called();
    assert!(seats.take(FIRST, Some(URL)).is_err(), "it keeps the seat");
}

/// Break: read the log of the request's own task alone, in the calls or in a take.
#[test]
fn who_joined_a_row_of_another_task_holds_no_review_seat_of_the_request() {
    let mut seats = Seats::of(READY);
    seats.second("dry-second", Presence::Idle);
    let other = seats.desk.tasks.create("Roofs", &session(LEAD)).id;
    let taken = Taken {
        role: "developer".to_owned(),
        member: FIRST.to_owned(),
        name: "dry-peer".to_owned(),
        row: "Roof".to_owned(),
        repos: Vec::new(),
        word: None,
        leaves: None,
        said: TakeSaid::default(),
    };
    let joined = PrJoined {
        url: pull(URL).into(),
        rows: vec!["Roof".to_owned()],
    };
    for body in [Body::from(taken), joined.into()] {
        seats
            .desk
            .tasks
            .append(&other, &session(FIRST), body, None)
            .unwrap();
    }
    assert_eq!(seats.called(), [SECOND, LEAD]);
    assert!(seats.take(FIRST, Some(URL)).is_err());
    assert!(seats.take(SECOND, Some(URL)).is_ok());
}

/// Break: ask the lead about its own request; or leave its seat to nobody.
#[test]
fn the_manager_is_called_for_a_request_that_the_lead_wrote() {
    let mut seats = Seats::of(READY);
    seats.write(LEAD, linked(URL));
    let called = seats.called();
    assert!(
        called.contains(&MANAGER.to_owned()) && !called.contains(&LEAD.to_owned()),
        "{called:?}"
    );
}

/// Break: tell the task's own lead alone, and its requests wait while another lead is free.
#[test]
fn a_leads_seat_is_open_to_every_lead() {
    let mut seats = Seats::of(READY);
    seats.other_lead();
    assert_eq!(seats.called(), [OTHER_LEAD, FIRST]);
    seats.take(OTHER_LEAD, None).unwrap();
    assert!(seats.take(LEAD, Some(URL)).is_err());
}

/// Break: leave the seat to the manager where another lead can judge what a lead wrote.
#[test]
fn another_lead_is_called_for_a_request_that_a_lead_wrote() {
    let mut seats = Seats::of(READY);
    seats.other_lead();
    seats.write(LEAD, linked(URL));
    let called = seats.called();
    assert!(called.contains(&OTHER_LEAD.to_owned()), "{called:?}");
    assert_eq!((seats.open(MANAGER), seats.open(LEAD)), (0, 0));
}

/// The daemon stopped right after the staff log had a seat, before its ask went out or after that, and nobody knows of the seat
/// but the log. Breaks: call the role again; ask the reader twice; or never, though the ask is what the review is read by.
#[test]
fn a_seat_that_a_stop_cut_off_gets_its_one_ask() {
    for is_asked in [false, true] {
        let mut seats = Seats::of(READY);
        seats.second("dry-second", Presence::Working);
        seats.gives(FIRST, NOW);
        if is_asked {
            let verdict = [AskedAct::Verdict(pull(URL).into())];
            let sends = &seats.desk.duties.sends;
            let worded = format!("{URL} is yours to review.");
            sends.ask(FIRST, &worded, &verdict, Wake::Now).unwrap();
        }
        let told: &[&str] = if is_asked { &[LEAD] } else { &[FIRST, LEAD] };
        assert_eq!(seats.called(), told, "asked: {is_asked}");
        assert_eq!(seats.called(), [""; 0], "asked: {is_asked}");
        assert_eq!(seats.open(FIRST), 1, "asked: {is_asked}");
        assert_eq!(seats.reader().as_deref(), Some(FIRST));
        assert!(seats.take(SECOND, Some(URL)).is_err());
    }
}

/// Breaks: end the seats of a request that a pass told nothing of, since the work is stopped or GitHub is silent; or leave one
/// whose time is over with its reader.
#[test]
fn a_pass_ends_no_seat_of_a_request_that_it_did_not_judge() {
    for (stops, silent) in [(true, false), (false, true), (false, false)] {
        let mut seats = Seats::of(READY);
        seats.called();
        seats.take(FIRST, Some(URL)).unwrap();
        if stops {
            seats.stops();
        }
        if silent {
            let mut github = FakeGitHub::from(READY);
            github.head_states.clear();
            seats.reads(Arc::new(github));
            seats.duty.news.hear(&moved());
        }
        seats.desk.at("2026-12-17T10:40:00Z");
        seats.called();
        let reads = (stops || silent).then_some(FIRST);
        assert_eq!(seats.reader().as_deref(), reads, "{stops} {silent}");
    }
}

/// Break: end each seat that a member has of a request with one of them, and the new one ends with the old.
#[test]
fn a_seat_whose_roles_changed_stays_with_its_reader() {
    let mut seats = Seats::of(READY);
    seats.found(FIRST, "developer", Decision::Changes, vec![found()]);
    seats.github(Told { sha: NEXT, ..READY });
    seats.called();
    assert_eq!(seats.reader().as_deref(), Some(FIRST));
    let before = seats.duty.settings.now();
    let mut config = before.config.clone();
    let roles = ["developer", "security-auditor"];
    config.routing.always = vec![roles.map(str::to_owned).into()];
    seats.duty.settings = configured(config, before.limits.clone());
    seats.turn();
    assert_eq!(seats.reader(), None);
    assert_eq!(seats.reader_of(&roles).as_deref(), Some(FIRST));
}

/// Break: count the ask of one seat for another that its reader could fill too, and one reader holds both.
#[test]
fn the_ask_of_one_seat_is_none_for_another_of_the_same_reader() {
    let mut seats = Seats::of(READY);
    let before = seats.duty.settings.now();
    let mut config = before.config.clone();
    let either = vec!["architect".to_owned(), "developer".to_owned()];
    let other = vec!["developer".to_owned(), "security-auditor".to_owned()];
    config.routing.always = vec![either, other];
    seats.duty.settings = configured(config, before.limits.clone());
    seats.turn();
    seats.take(FIRST, None).unwrap();
    for _ in 0..2 {
        seats.turn();
        let followed = seats.duty.board.seats(&pull(URL)).unwrap();
        let mut readers = followed.seats.into_iter().filter_map(|seat| seat.to);
        assert_eq!(readers.next().as_deref(), Some(FIRST));
        assert_eq!(readers.next(), None);
    }
}

/// Break: take any ask that names the request for its call, and who was asked a question is never asked for a review.
#[test]
fn a_question_about_a_request_is_no_call_for_it() {
    let mut seats = Seats::of(Told {
        draft: true,
        ..READY
    });
    let question = format!("Which test shows the menu of {URL}?");
    let conflict = format!("{URL} conflicts with `main`.");
    for (to, text) in [(FIRST, &question), (LEAD, &conflict)] {
        let sends = &seats.desk.duties.sends;
        sends.ask(to, text, &[], Wake::Now).unwrap();
    }
    seats.github(READY);
    assert_eq!(seats.called(), [FIRST, LEAD]);
    assert_eq!([FIRST, LEAD].map(|member| seats.open(member)), [1; 2]);
}

/// What every request does one thing with.
pub(crate) struct Other(pub(crate) Vec<String>);

impl KnowsSides for Other {
    fn sides(&self, _: &str, _: &PullRequestRef) -> Vec<String> {
        self.0.clone()
    }

    fn brief(&self, task: &str, rows: &[String]) -> String {
        format!("What {rows:?} of {task} is for.")
    }
}

/// Nobody asks about a design.
pub(crate) struct NoDesigns;

impl KnowsDesigns for NoDesigns {
    fn design(&self, _: &str, _: &PullRequestRef, _: &Sha) -> Design {
        Design::Unasked
    }
}

/// How long the members' conversations are, by their sessions.
#[derive(Default)]
pub(crate) struct Sizes(HashMap<String, u64>);

impl Sizes {
    pub(crate) fn of(known: &[(&str, u64)]) -> Sizes {
        let sizes = known
            .iter()
            .map(|(member, size)| ((*member).to_owned(), *size));
        Sizes(sizes.collect())
    }
}

/// Those who have nothing in hand, whether or not a turn of theirs runs still.
#[derive(Default)]
pub(crate) struct Idling(pub(crate) BTreeSet<String>);

impl KnowsIdle for Idling {
    fn idle(&self, _: &Roster) -> Result<Idle, Refusal> {
        Ok(Idle {
            free: self.0.clone(),
            kept: false,
        })
    }

    fn ends(&self, _: &Roster, session: &str) -> Result<bool, Refusal> {
        Ok(self.0.contains(session))
    }
}

impl KnowsSizes for Sizes {
    fn sizes(&self, members: &BTreeSet<&str>) -> HashMap<String, u64> {
        let known = self.0.iter();
        known
            .filter(|(member, _)| members.contains(member.as_str()))
            .map(|(member, size)| (member.clone(), *size))
            .collect()
    }
}

/// Breaks: call a reviewer without the other request; or name it in the offer, which goes to everybody.
#[test]
fn whoever_reads_a_request_is_told_what_it_does_one_thing_with() {
    const SIDE: &str =
        "T-0002/Marks shares the marks: https://github.com/acme/infra/pull/5 at ccccccc";
    let mut seats = Seats::of(READY);
    seats.duty.sides = Arc::new(Other(vec![SIDE.to_owned()]));
    let line =
        format!("\n- **Read beside it, since they do one thing together:** {SIDE}\n");
    let offers = seats.turn();
    assert!(!offers.is_empty());
    assert!(
        offers.iter().all(|(_, text)| !text.contains(SIDE)),
        "{offers:?}"
    );
    let ask = seats.take(FIRST, None).expect("the seat");
    assert!(ask.contains(&line), "{ask}");
}

/// Breaks: keep a call whose request merged, closed, turned draft or is held for a finding; or call nobody once the hold is lifted.
#[test]
fn a_call_is_taken_back_once_its_request_waits_for_no_review() {
    let closed = |seats: &mut Seats| {
        let settled = PrSettled {
            url: pull(URL).into(),
            state: PrState::Closed,
        };
        seats.write(MANAGER, settled);
    };
    let held = |seats: &mut Seats| seats.held(Some(ARCHITECT));
    let draft = |seats: &mut Seats| {
        seats.github(Told {
            draft: true,
            ..READY
        })
    };
    let ends: [&dyn Fn(&mut Seats); 3] = [&closed, &held, &draft];
    for (n, end) in ends.into_iter().enumerate() {
        let mut seats = Seats::of(READY);
        assert_eq!(seats.called().len(), 2, "{n}");
        for member in [FIRST, LEAD] {
            seats.take(member, None).unwrap();
        }
        seats.called();
        end(&mut seats);
        assert_eq!(seats.called(), Vec::<String>::new(), "{n}");
        assert_eq!(
            [FIRST, LEAD].map(|member| seats.open(member)),
            [0; 2],
            "{n}"
        );
    }
}

/// Break: read a request that GitHub does not show as one that waits for nobody, and its calls go and come again.
#[test]
fn a_call_stays_while_github_does_not_show_its_request() {
    let mut seats = Seats::of(READY);
    assert_eq!(seats.called().len(), 2);
    for member in [FIRST, LEAD] {
        seats.take(member, None).unwrap();
    }
    seats.called();
    seats.github(READY);
    let mut silent = FakeGitHub::from(READY);
    silent.head_states.clear();
    seats.reads(Arc::new(silent));
    assert_eq!(seats.called(), Vec::<String>::new());
    assert_eq!([FIRST, LEAD].map(|member| seats.open(member)), [1; 2]);
    seats.github(READY);
    assert_eq!(seats.called(), Vec::<String>::new());
}

/// Breaks: let an author ask a reader by hand whom `co` called; or refuse a word that asks for no review.
#[test]
fn an_author_asks_no_reader_by_hand_whom_the_duty_calls() {
    let review = format!("Please review {URL}.");
    let mut seats = Seats::of(READY);
    seats.called();
    let refused = seats.by_hand("dry-peer", &review, judge()).unwrap();
    assert!(
        refused.contains("Whoever of that role is free takes it"),
        "{refused}"
    );
    let at = format!("{URL}#developer");
    let refused = seats.by_hand(&at, &review, judge()).unwrap();
    assert!(refused.contains("ask nobody by hand"), "{refused}");
    seats.take(FIRST, None).unwrap();
    let refused = seats.by_hand("dry-peer", &review, judge()).unwrap();
    assert!(
        refused.contains("dry-peer has it")
            && refused.contains("co msg send developer/review/"),
        "{refused}"
    );
    for (to, text, kind) in [
        ("dry-peer", review.as_str(), Kind::Notice),
        ("dry-peer", "Which menu is the new one?", asks()),
        ("dry-peer", review.as_str(), asks()),
        ("dry-architect", review.as_str(), judge()),
    ] {
        assert_eq!(seats.by_hand(to, text, kind), None, "{to}: {text}");
    }
}

/// Breaks: tell no sender that the request is a draft; tell it of a question or a notice; refuse
/// the message; or go on telling it once the request is ready.
#[test]
fn who_asks_for_a_review_of_a_draft_is_told_so() {
    let mut seats = Seats::of(Told {
        draft: true,
        ..READY
    });
    seats.called();
    let review = format!("Please review {URL}.");
    let question = format!("Which menu does {URL} show first?");
    for (to, text, kind, told) in [
        ("dry-team-lead", review.as_str(), judge(), true),
        ("dry-team-lead", "Is the menu right?", judge(), true),
        ("dry-team-lead", &review, asks(), false),
        ("dry-team-lead", &question, asks(), false),
        ("dry-team-lead", &review, Kind::Notice, false),
    ] {
        let sent = seats.sends(to, text, kind).unwrap();
        assert_eq!(sent.draft.is_some(), told, "{to}: {text}");
    }
    seats.github(READY);
    seats.called();
    let refused = seats.by_hand("dry-peer", &review, judge()).unwrap();
    assert!(refused.contains("ask nobody by hand"), "{refused}");
}

/// Break: ask again for the review of a commit that its reader approved before the request went back to a draft.
#[test]
fn an_approve_stands_for_a_request_that_was_a_draft_again() {
    let mut seats = Seats::of(READY);
    seats.called();
    seats.take(FIRST, Some(URL)).unwrap();
    seats.verdict(FIRST, "developer", Decision::Approve);
    seats.github(Told {
        draft: true,
        ..READY
    });
    assert_eq!(seats.called(), [""; 0]);
    seats.github(READY);
    seats.called();
    let given = seats.take(FIRST, Some(URL)).unwrap();
    assert!(given.contains("is recorded"), "{given}");
    assert_eq!(seats.open(FIRST), 0);
}

/// Breaks: take back an ask as the work stops; or give a seat meanwhile.
#[test]
fn a_stop_leaves_who_reads_their_ask_and_gives_no_seat() {
    let mut seats = Seats::of(READY);
    seats.requests(10..=10);
    seats.called();
    seats.take(FIRST, Some(URL)).unwrap();
    let tasks = "every task but this one".to_owned();
    let hold = Change::Held {
        at: NOW.parse::<jiff::Timestamp>().unwrap().into(),
        entry: "u-1".into(),
        words: tasks,
        except: Default::default(),
    };
    seats.desk.roster(hold, "staff hold");
    seats
        .duty
        .pass(&mut Default::default(), NOW.parse().unwrap())
        .unwrap();
    assert_eq!(seats.open(FIRST), 1);
    assert!(seats.take(LEAD, None).is_err());
}

/// Breaks: send the calls under a stop of the work; or lose them, and nobody is called once it ends.
#[test]
fn a_stop_of_the_work_calls_nobody_until_it_ends() {
    let mut seats = Seats::of(READY);
    let at = NOW.parse::<jiff::Timestamp>().unwrap().into();
    let held = Change::Held {
        at,
        entry: "u-1".into(),
        words: "stop all".into(),
        except: Default::default(),
    };
    seats.desk.roster(held, "staff hold");
    assert_eq!(seats.desk.duties.turn(&mut seats.duty), Passed::Held);
    assert_eq!([FIRST, LEAD].map(|member| seats.open(member)), [0; 2]);
    let lifted = Change::Lifted {
        at,
        entry: "u-2".into(),
        words: "go on".into(),
        stops: None,
    };
    seats.desk.roster(lifted, "staff lift");
    assert_eq!(seats.called(), [FIRST, LEAD]);
}

/// Breaks: hold the review of a request from outside with the products' work, or give no seat of it; or call for one of
/// our own under the same stop.
#[test]
fn a_stop_that_excepts_some_work_leaves_the_review_of_a_request_from_outside() {
    let held = Change::Held {
        at: NOW.parse::<jiff::Timestamp>().unwrap().into(),
        entry: "u-1".into(),
        words: "all but T-0999".into(),
        except: ["T-0999".to_owned()].into(),
    };
    let mut ours = Seats::of(READY);
    ours.desk.roster(held.clone(), "staff hold");
    assert_eq!(ours.called(), Vec::<String>::new());

    let mut theirs = Seats::of(READY);
    theirs.desk.roster(held, "staff hold");
    let outside = PrOutside {
        url: pull(URL),
        author: "grace".to_owned(),
    };
    theirs.write(WATCHER, outside);
    assert!(theirs.called().contains(&FIRST.to_owned()));
    theirs.take(FIRST, Some(URL)).unwrap();
}

/// Breaks: let one request whose files do not read end the whole pass; or wait an hour to read it again.
#[test]
fn a_request_whose_files_do_not_read_is_read_again_soon() {
    let mut seats = Seats::of(READY);
    let mut silent = FakeGitHub::from(READY);
    silent.files.clear();
    seats.reads(Arc::new(silent));
    assert_eq!(seats.called(), Vec::<String>::new());
    assert_eq!(
        seats.duty.every(NOW.parse().unwrap()),
        Duration::from_secs(5 * 60)
    );
    seats.reads(Arc::new(READY.into()));
    assert_eq!(seats.called(), [FIRST, LEAD]);
}

/// Break: let one request whose files GitHub does not give keep the others beside it from their calls.
#[test]
fn a_request_whose_files_do_not_read_stops_no_other() {
    let mut seats = Seats::of(READY);
    let second = URL.replace("/pull/9", "/pull/10");
    seats.write(AUTHOR, linked(&second));
    let mut github = FakeGitHub::from(READY);
    READY.add(&second, &mut github);
    github.files.remove(&second);
    seats.reads(Arc::new(github));
    assert_eq!(seats.called(), [FIRST, LEAD]);
    for member in [FIRST, LEAD] {
        seats.take(member, Some(URL)).unwrap();
    }
    assert_eq!(seats.called(), [""; 0]);
    assert_eq!(
        seats.duty.every(NOW.parse().unwrap()),
        Duration::from_secs(5 * 60)
    );
}

/// Breaks: write a push that nobody judged a commit before, write one at each pass, or leave out who asked for a change.
#[test]
fn each_push_to_a_judged_request_is_written_once() {
    let mut seats = Seats::of(READY);
    seats.called();
    assert_eq!(seats.pushed(), []);
    seats.verdict(FIRST, "developer", Decision::Changes);
    seats.called();
    seats.github(Told { sha: NEXT, ..READY });
    seats.called();
    seats.write(AUTHOR, linked("https://github.com/ada/company/pull/77"));
    seats.called();
    let pushed = seats.pushed();
    let [push] = pushed.as_slice() else {
        panic!("one push: {pushed:?}")
    };
    assert_eq!(
        (&push.pr, &push.head, push.enforced),
        (&pull(URL), &commit_id(NEXT), true)
    );
    let [reader] = push.readers.as_slice() else {
        panic!("one reader: {push:?}")
    };
    assert_eq!(
        (reader.name.as_str(), reader.role.as_str()),
        (name(FIRST).as_str(), "developer")
    );
    assert_eq!(reader.given, Some(commit_id(HEAD)));
    assert_eq!(reader.called.as_deref(), Some("asked for a change"));
}

/// Break: read the verdicts alone, and a join sends back who has begun to read.
#[test]
fn a_request_whose_seat_somebody_took_comes_after_one_of_as_many_shared_files() {
    let mut seats = Seats::of(READY);
    seats.requests(10..=10);
    let mut github = FakeGitHub::default();
    github
        .open_in
        .insert(REPO.to_owned(), vec![open(9, PLAIN), open(10, PLAIN)]);
    let judge = Judge::over(&seats.desk, Arc::new(github), seats.duty.board.clone());
    seats.turn();
    assert_eq!(judge.nearest(&[PLAIN]), Some(9), "its seats are open");
    let first = || judge.open_ones(FIRST, &[PLAIN]).swap_remove(0);
    let gives =
        format!("needs a review by developer, which you can give: `co pr take {URL}`.");
    assert!(first().contains(&gives), "{}", first());
    seats.take(FIRST, Some(URL)).expect("the seat");
    assert_eq!(judge.nearest(&[PLAIN]), Some(10));
    let read = first();
    assert!(!read.contains("co pr take"), "{read}");
}

/// Breaks: let a word at an older commit stand, though another of that role approved the newest since; or say of a request
/// with all its reviews that its seats are not the caller's, and name none.
#[test]
fn a_request_whose_seats_are_all_filled_has_all_its_reviews() {
    let mut seats = Seats::of(READY);
    seats.second("dry-second", Presence::Idle);
    let old = Verdict {
        sha: Some(commit_id(NEXT)),
        name: name(SECOND),
        ..verdict_of("developer", Decision::Changes)
    };
    seats.write(SECOND, old);
    seats.verdict(FIRST, "developer", Decision::Approve);
    seats.verdict(LEAD, "team-lead", Decision::Approve);
    let mut github = FakeGitHub::default();
    let ninth = OpenPull {
        commits: vec![commit_id(NEXT), commit_id(HEAD)],
        ..open(9, PLAIN)
    };
    github.open_in.insert(REPO.to_owned(), vec![ninth]);
    let board = seats.duty.board.clone();
    let judge = Judge::over(&seats.desk, Arc::new(github), board);
    seats.turn();
    assert!(judge.through(9).is_some(), "all its reviews are in");
    let why = seats.take(SECOND, Some(URL)).expect_err("no seat");
    assert!(why.ends_with("all its reviews are in"), "{why}");
    seats.movers.finds(Some(Mover::Author(Does::Solve)));
    let why = seats.take(SECOND, Some(URL)).expect_err("no seat");
    assert!(why.ends_with(&Mover::Author(Does::Solve).step()), "{why}");
}

/// Breaks: go by the commit that the changes name: those at an older one may stand still, and those at the newest may be
/// ended by another's review; or name nobody who asked for them where a request says what it needs.
#[test]
fn the_changes_that_stand_say_whether_its_author_has_to_push() {
    let older = Verdict {
        sha: Some(commit_id(NEXT)),
        name: name(FIRST),
        ..verdict_of("developer", Decision::Changes)
    };
    let newest = Verdict {
        sha: Some(commit_id(HEAD)),
        ..older.clone()
    };
    for (changes, lifted) in [(older, false), (newest, true)] {
        let mut seats = Seats::of(READY);
        seats.second("dry-second", Presence::Idle);
        seats.requests(10..=10);
        seats.verdict(LEAD, "team-lead", Decision::Approve);
        seats.write(FIRST, changes);
        if lifted {
            let ends = Verdict {
                name: name(SECOND),
                lifts: [(FIRST.to_owned(), AT.parse().expect("a moment"))].into(),
                ..verdict_of("developer", Decision::Approve)
            };
            seats.write(SECOND, ends);
        }
        let mut github = FakeGitHub::default();
        let ninth = OpenPull {
            commits: vec![commit_id(NEXT), commit_id(HEAD)],
            ..open(9, PLAIN)
        };
        github
            .open_in
            .insert(REPO.to_owned(), vec![ninth, open(10, "elsewhere.rs")]);
        let board = seats.duty.board.clone();
        let judge = Judge::over(&seats.desk, Arc::new(github), board.clone());
        seats.turn();
        let open = board.seats(&pull(URL)).map(|followed| followed.seats.len());
        assert_eq!(open, Some(0), "lifted: {lifted}");
        assert_eq!(judge.through(9).is_some(), lifted);
        let help = judge.open_ones(SECOND, &[PLAIN]).swap_remove(0);
        let asked = format!("needs the changes that {} asked for", name(FIRST));
        assert_eq!(help.contains(&asked), !lifted, "{help}");
    }
}

/// Breaks: name one that every reviewer approved, or hold one back that its author has to push to.
#[test]
fn a_request_with_all_its_reviews_takes_no_other_in() {
    for (decision, named) in [(Decision::Approve, 10), (Decision::Changes, 9)] {
        let mut seats = Seats::of(READY);
        seats.requests(10..=10);
        seats.verdict(FIRST, "developer", decision);
        seats.verdict(LEAD, "team-lead", Decision::Approve);
        let tenth = URL.replace("/pull/9", "/pull/10");
        for by in [FIRST, SECOND, LEAD] {
            let given = Verdict {
                subject: (&pull(&tenth)).into(),
                ..verdict_of("developer", Decision::Changes)
            };
            seats.write(by, given);
        }
        let mut github = FakeGitHub::default();
        github.open_in.insert(
            REPO.to_owned(),
            vec![open(9, PLAIN), open(10, "elsewhere.rs")],
        );
        let board = seats.duty.board.clone();
        let judge = Judge::over(&seats.desk, Arc::new(github), board);
        seats.turn();
        let through = judge.through(9);
        assert_eq!(through.is_some(), named == 10, "{decision:?}: {through:?}");
        let reviews = "all of its reviews (2 given)";
        assert!(through.is_none_or(|through| through.contains(reviews)));
        assert_eq!(judge.nearest(&[PLAIN]), Some(named), "{decision:?}");
    }
}

/// Breaks: offer it to the whole role; ask that reader while it works; call it without a word of what it mends.
#[test]
fn a_repair_goes_first_to_who_read_the_merged_request() {
    for (state, told) in [
        (Presence::Idle, vec![SECOND]),
        (Presence::Working, vec![FIRST]),
    ] {
        let mut seats = Seats::of(READY);
        seats.second("dry-second", Presence::Idle);
        seats.verdict(SECOND, "developer", Decision::Approve);
        let settled = PrSettled {
            url: pull(URL).into(),
            state: PrState::Merged,
        };
        seats.write(MANAGER, settled);
        seats.is(SECOND, "developer", state);
        let tenth = URL.replace("/pull/9", "/pull/10");
        seats.requests(10..=10);
        let mend = PrMends {
            url: pull(&tenth).into(),
            mends: pull(URL).into(),
        };
        seats.write(AUTHOR, mend);

        let calls = seats.turn();

        let of_developers: Vec<&(String, String)> = calls
            .iter()
            .filter(|(to, _)| [FIRST, SECOND].contains(&to.as_str()))
            .collect();
        let heard: Vec<&str> = of_developers.iter().map(|(to, _)| to.as_str()).collect();
        assert_eq!(heard, told, "{calls:?}");
        for (_, text) in of_developers {
            assert!(text.contains(&format!("It mends {URL}: ")), "{text}");
            assert!(!text.contains("your review again"), "{text}");
        }
    }
}

/// Breaks: count the self-review of the merged request's author as a reader's verdict.
#[test]
fn a_repair_by_another_member_goes_first_to_the_reader_and_not_to_the_merged_requests_author()
 {
    let mut seats = Seats::of(READY);
    seats.second("dry-second", Presence::Idle);
    seats.is(AUTHOR, "developer", Presence::Idle);
    seats.verdict(SECOND, "developer", Decision::Approve);
    seats.verdict(AUTHOR, "developer", Decision::Approve);
    let settled = PrSettled {
        url: pull(URL).into(),
        state: PrState::Merged,
    };
    seats.write(MANAGER, settled);
    let tenth = URL.replace("/pull/9", "/pull/10");
    seats.requests_of(FIRST, 10..=10);
    let mend = PrMends {
        url: pull(&tenth).into(),
        mends: pull(URL).into(),
    };
    seats.write(FIRST, mend);

    let calls = seats.turn();

    let developers = calls.iter().map(|(to, _)| to.as_str());
    let heard: Vec<&str> = developers
        .filter(|to| [AUTHOR, FIRST, SECOND].contains(to))
        .collect();
    assert_eq!(heard, [SECOND], "{calls:?}");
}

/// Breaks: call nobody while one account's limit is used up; or wait an hour with the request that was not read.
#[test]
fn a_paused_account_holds_up_the_calls_of_its_own_requests_alone() {
    let mut seats = Seats::of(READY);
    let elsewhere = "https://github.com/elsewhere/shop/pull/3";
    seats.write(AUTHOR, linked(elsewhere));
    let told = |paused: &[&str]| {
        let mut github = FakeGitHub::from(READY);
        READY.add(elsewhere, &mut github);
        github.paused = paused.iter().map(|account| (*account).to_owned()).collect();
        Arc::new(github)
    };
    seats.reads(told(&["elsewhere"]));
    let calls = seats.turn();
    assert!(!calls.is_empty());
    assert!(
        calls.iter().all(|(_, text)| text.contains(URL)),
        "{calls:?}"
    );
    let now = NOW.parse::<jiff::Timestamp>().unwrap();
    assert!(
        seats
            .duty
            .next(now)
            .is_some_and(|next| next <= now + Duration::from_secs(300))
    );
    seats.reads(told(&[]));
    let calls = seats.turn();
    assert!(
        calls.iter().any(|(_, text)| text.contains(elsewhere)),
        "{calls:?}"
    );
}

/// Breaks: know who reads by whose chat runs the review, and a reader that answers a question of another piece loses the
/// seat; or leave the ask with the reader, in whatever it works on next.
#[test]
fn who_took_a_review_keeps_the_seat_while_its_chat_works_on_something_else() {
    let mut seats = Seats::of(READY);
    seats.second("dry-second", Presence::Idle);
    seats.called();
    let review = "developer/review/ada/company#9";
    seats.desk.works(&[], &[]);
    let taken = seats.taken(FIRST, Some(URL)).expect("the seat");
    assert_eq!(
        taken.action.map(|action| action.to_string()).as_deref(),
        Some(review)
    );
    seats.desk.works(&[(review, FIRST)], &[]);
    assert_eq!(seats.open(FIRST), 0, "it lies at the review");
    assert_eq!(seats.called(), Vec::<String>::new());
    assert!(seats.take(SECOND, Some(URL)).is_err());
    seats.desk.works(&[(review, FIRST)], &[(review, FIRST)]);
    assert_eq!(seats.open(FIRST), 1);
}

/// Break: leave the ask of a lead who took a review at the review, which no lead runs, and its verdict settles nothing.
#[test]
fn whoever_takes_a_review_has_its_ask_a_lead_too() {
    for (member, role) in [(FIRST, "developer"), (LEAD, "team-lead")] {
        let mut seats = Seats::of(READY);
        seats.called();
        seats.desk.works(&[], &[]);
        let taken = seats.taken(member, Some(URL)).expect("the seat");
        let action = taken.action.expect("an action");
        assert_eq!(action.role.as_str(), role);
        let set = seats.desk.duties.sends.settings.now();
        let runners = seats.desk.staff.runs(Some(&[]), &set);
        seats.desk.knows(runners.expect("who runs what"));
        assert_eq!(seats.open(member), 1, "{role}");
    }
}
