//! Whose move a PR waits on, from the verdicts and messages in its thread: the self-review, the bound reviewers, the
//! objectors and the team lead, at the head the thread holds; how far a reviewer's reads of the change since its own
//! last verdict reach; and a manager's handover. Each case writes the events the company's commands write.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    convert::Infallible,
    iter,
    time::Duration,
};

use co_core::{
    Answer,
    Answered,
    Assigned,
    At,
    Became,
    Body,
    ChangeName,
    Created,
    Decision,
    Event,
    Joined,
    Judged,
    Leftover,
    Message,
    PrLinked,
    PrOutside,
    PrSettled,
    PrState,
    PullRequestRef,
    Raised,
    RouteName,
    Routed,
    Scope,
    Severity,
    Sha,
    StepTaken,
    TEAM_LEAD,
    Tags,
    Unassigned,
    Verdict,
    VerdictAct,
    company::OWNER_WORD,
};
use co_fixtures::{
    Suite,
    assert_alike,
    github::{
        Batch,
        FakeGitHub,
    },
    tasks::{
        TaskFolder,
        commit_id,
        found,
        pull,
        subject,
    },
};
use co_github::{
    Carry,
    Known,
    Tips,
};
use co_store::{
    Does,
    Mover,
    roster::{
        Directory,
        Roster,
        Seating,
        Session,
    },
    task::{
        Asks,
        Ballots,
        ByThread,
        Carries,
        NoCarry,
        Seated,
        SinceSize,
        Task,
        Turn,
        Voice,
    },
};
use indexmap::{
    IndexMap,
    IndexSet,
};
use jiff::{
    SignedDuration,
    Timestamp,
};

const REPO: &str = "ada/company";
const URL: &str = "https://github.com/ada/company/pull/9";
const HEAD: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const OLD: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
/// The heads of the PR the since-read tests read: its first, which the peer read whole, and its second.
const FIRST: &str = "0123456789abcdef0123456789abcdef01234567";
const SECOND: &str = "89abcdef0123456789abcdef0123456789abcdef";
/// The size of the PR's whole patch in the since tests.
const PATCH: u64 = 1000;
/// The groups the gate asks of PR 9 in `test_flow`'s pass tests.
const EVERY_SEAT: &[&[&str]] = &[
    &["developer"],
    &["security-auditor"],
    &["architect"],
    &["team-lead"],
];
const DEVELOPER_AND_AUDITOR: &[&[&str]] = &[&["developer"], &["security-auditor"]];

/// A session's id: `local_` and the key the tests name it by, or the id itself.
pub(crate) fn id(who: &str) -> String {
    if who.starts_with("local_") {
        who.to_owned()
    } else {
        format!("local_{who}")
    }
}

fn groups(required: &[&[&str]]) -> Vec<Vec<String>> {
    required
        .iter()
        .map(|group| group.iter().map(|role| (*role).to_owned()).collect())
        .collect()
}

/// What a verdict is on: its subject, the head it read and the review groups it requires.
#[derive(Clone, Copy)]
pub(crate) struct On<'o> {
    pub(crate) subject: &'o str,
    pub(crate) sha: Option<&'o str>,
    pub(crate) required: &'o [&'o [&'o str]],
}

impl On<'_> {
    /// PR 9 at `sha`, requiring `required`.
    pub(crate) fn pr<'o>(sha: &'o str, required: &'o [&'o [&'o str]]) -> On<'o> {
        On::of(URL, sha, required)
    }

    /// `subject` at `sha`, requiring `required`.
    fn of<'o>(subject: &'o str, sha: &'o str, required: &'o [&'o [&'o str]]) -> On<'o> {
        On {
            subject,
            sha: Some(sha),
            required,
        }
    }

    /// A verdict in `role` on this, in a company with a team lead.
    pub(crate) fn ballot(self, role: &str, decision: Decision) -> Verdict {
        Verdict {
            subject: subject(self.subject).into(),
            sha: self.sha.map(commit_id),
            role: role.into(),
            decision,
            checks: Vec::new(),
            note: String::new(),
            required: groups(self.required).into(),
            name: String::new(),
            base_sha: None,
            findings: Vec::new(),
            read: None,
            since_base: None,
            since: None,
            since_bytes: 0,
            unled: false,
            beside: None,
            lifts: BTreeMap::new(),
            judged: Vec::new(),
            answered: Vec::new(),
            back: Vec::new(),
            act: None,
            taken: None,
            rounds: Vec::new(),
            from_summary: false,
        }
    }
}

/// A task's log as the company's commands write it.
pub(crate) struct Case {
    pub(crate) events: Vec<Event>,
    /// When the next event is written.
    pub(crate) at: At,
    /// Whether its company has no team lead.
    unled: bool,
}

impl Case {
    /// An empty log, `title` created by the manager in execution with no route to agree, and `members` assigned:
    /// (key, role, the member it reviews for).
    fn direct(title: &str, members: &[(&str, &str, &str)]) -> Case {
        let mut case = Case {
            events: Vec::new(),
            at: "2026-12-17T10:00:00+00:00".parse().expect("a moment"),
            unled: false,
        };
        let created = Created {
            title: title.into(),
            repos: vec![REPO.into()],
            differs: None,
        };
        case.by("manager", created);
        let joined = Joined {
            claude_session: "claude-manager".into(),
        };
        case.by("manager", joined);
        for (key, role, reviews) in members {
            case.assign(role, key, reviews);
        }
        case.step("triage");
        case
    }

    /// A task's company: the manager, the author, a peer developer bound to it, a team lead, a security auditor who
    /// agreed the route and an architect; the author linked PR 9.
    pub(crate) fn new() -> Case {
        Case::staffed(&[
            ("developer", "developer", ""),
            ("peer", "developer", "developer"),
            ("team-lead", "team-lead", ""),
            ("security-auditor", "security-auditor", ""),
            ("architect", "architect", ""),
        ])
    }

    /// [`Case::new`] with `positions` alone.
    fn staffed(positions: &[(&str, &str, &str)]) -> Case {
        let mut case = Case::direct("Gate dry run", positions);
        let routed = Routed {
            route: RouteName::Direct,
            answers: IndexMap::from([("security".to_owned(), true)]),
            agree: vec!["security-auditor".into()],
            note: String::new(),
        };
        case.by("manager", routed);
        case.verdict(
            "security-auditor",
            Decision::Approve,
            On {
                subject: "route",
                sha: None,
                required: &[],
            },
        );
        case.step("execution");
        case.link("developer", URL);
        case
    }

    pub(crate) fn by(&mut self, who: &str, body: impl Into<Body>) -> &mut Case {
        self.events.push(Event {
            at: self.at,
            session: id(who),
            body: body.into(),
        });
        self
    }

    fn assign(&mut self, role: &str, who: &str, reviews: &str) -> &mut Case {
        let assigned = Assigned {
            role: role.into(),
            member: id(who),
            name: format!("dry-{who}"),
            repo: None,
            reviews: if reviews.is_empty() {
                String::new()
            } else {
                id(reviews)
            },
        };
        self.by("manager", assigned)
    }

    pub(crate) fn step(&mut self, step: &str) -> &mut Case {
        let taken = StepTaken {
            step: step.into(),
            note: String::new(),
        };
        self.by("manager", taken)
    }

    pub(crate) fn link(&mut self, who: &str, url: &str) -> &mut Case {
        let linked = PrLinked {
            url: pull(url).into(),
            author: String::new(),
        };
        self.by(who, linked)
    }

    pub(crate) fn settle(&mut self, url: &str, state: PrState) -> &mut Case {
        let settled = PrSettled {
            url: pull(url).into(),
            state,
        };
        self.by("manager", settled)
    }

    /// `co handover` as the old manager runs it once the owner assigned `local_successor` beside it: the old one's place
    /// ends.
    fn hand_over(&mut self) -> &mut Case {
        self.assign("manager", "successor", "");
        let unassigned = Unassigned {
            member: id("manager"),
        };
        self.by("manager", unassigned)
    }

    /// The role `who` holds on the task.
    fn role(&self, who: &str) -> String {
        self.task()
            .members
            .get(&id(who))
            .cloned()
            .unwrap_or_default()
    }

    /// A verdict in the role `who` holds on the task.
    pub(crate) fn verdict(
        &mut self,
        who: &str,
        decision: Decision,
        on: On<'_>,
    ) -> &mut Case {
        let role = self.role(who);
        self.verdict_as(who, &role, decision, on)
    }

    /// A verdict in `role`, as a standing member on no task or the manager for a seat records it.
    pub(crate) fn verdict_as(
        &mut self,
        who: &str,
        role: &str,
        decision: Decision,
        on: On<'_>,
    ) -> &mut Case {
        let verdict = Verdict {
            unled: self.unled,
            ..on.ballot(role, decision)
        };
        self.by(who, verdict)
    }

    /// A typed verdict on PR 9 that names no required groups: a read of the whole change, or with `since` a read of
    /// the change since that commit, of that many bytes.
    fn typed_verdict(
        &self,
        who: &str,
        sha: &str,
        decision: Decision,
        since: Option<(&str, u64)>,
    ) -> Verdict {
        Verdict {
            subject: subject(URL).into(),
            sha: Some(commit_id(sha)),
            role: self.role(who).as_str().into(),
            decision,
            checks: Vec::new(),
            note: String::new(),
            required: Default::default(),
            name: String::new(),
            base_sha: None,
            findings: Vec::new(),
            read: Some(if since.is_some() {
                Scope::Since
            } else {
                Scope::Whole
            }),
            since_base: since.map(|(base, _)| commit_id(base)),
            since: None,
            since_bytes: since.map_or(0, |(_, bytes)| bytes),
            unled: false,
            beside: None,
            lifts: BTreeMap::new(),
            judged: Vec::new(),
            answered: Vec::new(),
            back: Vec::new(),
            act: None,
            taken: None,
            rounds: Vec::new(),
            from_summary: false,
        }
    }

    /// [`Case::typed_verdict`], written.
    fn typed(
        &mut self,
        who: &str,
        sha: &str,
        decision: Decision,
        since: Option<(&str, u64)>,
    ) -> &mut Case {
        let verdict = self.typed_verdict(who, sha, decision, since);
        self.by(who, verdict)
    }

    /// The peer's approve at [`FIRST`] from a read of the whole change, as each since test starts.
    fn since() -> Case {
        let mut case = Case::new();
        case.typed("peer", FIRST, Decision::Approve, None);
        case
    }

    /// The peer's since-read approves after its whole read at [`FIRST`], each of `size` bytes since another commit, the
    /// last at [`FIRST`].
    fn chain(&mut self, links: usize, size: u64) -> &mut Case {
        for n in 1..=links {
            let sha = if n < links {
                format!("{n:x}").repeat(40)
            } else {
                FIRST.to_owned()
            };
            self.typed(
                "peer",
                &sha,
                Decision::Approve,
                Some((&"e".repeat(40), size)),
            );
        }
        self
    }

    /// Why the peer's read at [`SECOND`] of the `diff_bytes` changed since its last typed verdict cannot stand for a
    /// read of the whole change.
    fn since_refusal(&self, diff_bytes: u64) -> Option<String> {
        let read = SinceSize {
            pr: &pull(URL).into(),
            voice: Voice::review("local_peer"),
            role: &"developer".into(),
            diff_bytes,
            patch_bytes: PATCH,
        };
        self.task().since_refusal(&read).map(|why| why.to_string())
    }

    /// The peer's ballot at [`SECOND`].
    fn peers_ballot(&self) -> Option<Verdict> {
        let task = self.task();
        let Ok(ballots) = task.turns(&mut NoCarry).ballots(
            &subject(URL),
            Some(&commit_id(SECOND)),
            None,
        );
        ballots
            .of(&(Voice::review("local_peer"), "developer"))
            .cloned()
    }

    /// A verdict on PR 9 that names no required groups.
    fn review(&mut self, who: &str, sha: &str, decision: Decision) -> &mut Case {
        self.verdict(who, decision, On::pr(sha, &[]))
    }

    /// A message in PR 9's thread at `sha`.
    fn thread(&mut self, who: &str, sha: &str, required: &[&[&str]]) -> &mut Case {
        let message = Message {
            subject: subject(URL).into(),
            sha: commit_id(sha),
            role: self.role(who).as_str().into(),
            required: groups(required).into(),
            name: String::new(),
        };
        self.by(who, message)
    }

    pub(crate) fn task(&self) -> Task {
        Task::fold("T-0001", self.events.clone()).expect("a task")
    }

    fn turn(&self, url: &str) -> Turn {
        self.open_turn(url).expect("an open PR")
    }

    /// The turn of the PR at `url`; none once it is settled.
    fn open_turn(&self, url: &str) -> Option<Turn> {
        let Ok(turn) = self
            .task()
            .turns(&mut NoCarry)
            .by(&ByThread)
            .turn(&pull(url));
        turn
    }

    /// What the review of PR 9 waits for at its head, where no approve is due.
    fn asks(&self) -> Option<Asks> {
        let Ok(asks) = self.task().turns(&mut NoCarry).by(&ByThread).asks(
            &pull(URL),
            Some(&commit_id(HEAD)),
            Some(&[]),
        );
        asks
    }

    /// Who and whom PR 9's turn wakes.
    fn who(&self) -> (Option<Mover>, Vec<String>) {
        let turn = self.turn(URL);
        (turn.mover(self.at), turn.notify)
    }
}

/// The move of the reviewers of each of `positions`.
fn reviewers(positions: &[&[&str]]) -> Option<Mover> {
    Some(Mover::Reviewers(groups(positions)))
}

fn ids(keys: &[&str]) -> Vec<String> {
    keys.iter().map(|key| id(key)).collect()
}

/// Break: leave it with the author whose own review answers each finding and changes nothing, and nobody moves.
#[test]
fn an_answer_at_the_same_commit_makes_it_the_leads_turn() {
    let mut case = Case::new();
    let on = On::pr(HEAD, DEVELOPER_AND_AUDITOR);
    for who in ["developer", "security-auditor", "peer"] {
        case.verdict(who, Decision::Approve, on);
    }
    case.verdict("team-lead", Decision::Changes, on);
    let raised = Raised {
        by: id("team-lead"),
        at: case.at,
        finding: 1,
    };
    let answer = Answer::Stays("nobody calls it".to_owned());
    let answers = Verdict {
        answered: vec![Answered { raised, answer }],
        ..on.ballot("developer", Decision::Approve)
    };
    assert_eq!(
        case.who(),
        (Some(Mover::Author(Does::Answer)), ids(&["developer"]))
    );
    case.by("developer", answers);
    assert_eq!(
        case.who(),
        (reviewers(&[&["team-lead"]]), ids(&["team-lead"]))
    );
    let lead = Asks::Again(groups(&[&["team-lead"]]));
    assert_eq!(
        case.asks(),
        Some(lead),
        "nothing changed, so it judges again"
    );
}

/// Breaks: leave out the seats that may ask for more, or the lead's, whose word is part of the round; tell the last
/// `changes` as the first, so that each one makes the round longer; ask its author where the lead decides.
#[test]
fn a_review_asks_its_author_the_lead_or_an_objector_beside_the_approves_it_lacks() {
    let mut case = Case::new();
    let on = On::pr(HEAD, EVERY_SEAT);
    case.thread("developer", HEAD, EVERY_SEAT);
    assert_eq!(case.asks(), Some(Asks::Own));
    case.verdict("developer", Decision::Approve, on);
    assert_eq!(case.asks(), None);
    let task = case.task();
    let auditor = groups(&[&["security-auditor"]]);
    for (due, asks) in [
        (Some(&auditor[..]), Asks::Missing(auditor.clone())),
        (None, Asks::Missing(Vec::new())),
    ] {
        let Ok(asked) = task.turns(&mut NoCarry).by(&ByThread).asks(
            &pull(URL),
            Some(&commit_id(HEAD)),
            due,
        );
        assert_eq!(asked, Some(asks), "an approve is due");
    }
    case.verdict("peer", Decision::Changes, on);
    let first = case.at;
    let round = |silent: &[&[&str]]| {
        let silent = groups(silent);
        Some(Asks::Changes { first, silent })
    };
    let open = [&["security-auditor"][..], &["architect"], &["team-lead"]];
    assert_eq!(case.asks(), round(&open));
    case.verdict("security-auditor", Decision::Changes, on);
    assert_eq!(case.asks(), round(&open[1..]));
    case.verdict("team-lead", Decision::Approve, on);
    let positions = groups(&[&["developer"], &["security-auditor"]]);
    assert_eq!(
        case.asks(),
        Some(Asks::Again(positions)),
        "the lead approved over both"
    );
    case.verdict("peer", Decision::Approve, on);
    case.verdict("peer", Decision::Changes, on);
    assert_eq!(
        case.asks(),
        Some(Asks::Lead),
        "raised again after its approve"
    );
}

#[test]
fn the_turn_waits_on_the_self_review_then_the_bound_reviewers_then_the_team_lead() {
    let mut case = Case::new();
    case.assign("developer", "other", "");
    assert_eq!(
        case.who(),
        (Some(Mover::Author(Does::Review)), ids(&["developer"])),
        "linked, not yet self-reviewed"
    );
    case.thread("security-auditor", HEAD, DEVELOPER_AND_AUDITOR);
    assert_eq!(
        case.who().0,
        Some(Mover::Author(Does::Review)),
        "no reviewer starts before the self-review at the head"
    );
    case.verdict(
        "developer",
        Decision::Approve,
        On::pr(HEAD, DEVELOPER_AND_AUDITOR),
    );
    let bound = (
        reviewers(DEVELOPER_AND_AUDITOR),
        ids(&["peer", "security-auditor"]),
    );
    assert_eq!(
        case.who(),
        bound,
        "the bound peer, never the other developer"
    );
    case.verdict(
        "security-auditor",
        Decision::Changes,
        On::pr(HEAD, DEVELOPER_AND_AUDITOR),
    );
    let waiting = (reviewers(&[&["developer"]]), ids(&["peer"]));
    assert_eq!(
        case.who(),
        waiting,
        "a position's changes wait for the seat that is silent"
    );
    case.verdict(
        "peer",
        Decision::Approve,
        On::pr(HEAD, DEVELOPER_AND_AUDITOR),
    );
    assert_eq!(
        case.who(),
        (Some(Mover::Author(Does::Answer)), ids(&["developer"])),
        "every seat spoke, so one push answers them"
    );
    case.verdict(
        "team-lead",
        Decision::Changes,
        On::pr(HEAD, DEVELOPER_AND_AUDITOR),
    );
    assert_eq!(
        case.who(),
        (Some(Mover::Author(Does::Answer)), ids(&["developer"]))
    );
    case.verdict(
        "team-lead",
        Decision::Approve,
        On::pr(HEAD, DEVELOPER_AND_AUDITOR),
    );
    let standing = (
        reviewers(&[&["security-auditor"]]),
        ids(&["security-auditor"]),
    );
    assert_eq!(case.who(), standing, "the auditor's changes still stand");
    case.verdict(
        "security-auditor",
        Decision::Approve,
        On::pr(HEAD, DEVELOPER_AND_AUDITOR),
    );
    assert_eq!(
        case.who(),
        (None, ids(&["team-lead"])),
        "the team lead merges"
    );
}

/// In a company without a team lead a PR is the manager's to merge once every review it needs is in, and its author's once
/// every reviewer spoke and one asked for changes. In a company that has the role and nobody in it today, it waits for
/// one. Breaks, each in turn, in `Turns::turn`: ask the team lead's verdict in both; merge past a standing `changes`.
#[test]
fn a_pr_without_a_team_lead_is_the_manager_s_to_merge_once_every_review_is_in() {
    let peers = [
        ("developer", "developer", ""),
        ("peer", "developer", "developer"),
    ];
    let turns = |unled: bool| {
        let mut case = Case::direct("A small company", &peers);
        case.unled = unled;
        case.link("developer", URL);
        [
            ("developer", Decision::Approve),
            ("peer", Decision::Changes),
            ("peer", Decision::Approve),
        ]
        .map(|(who, decision)| {
            case.verdict(who, decision, On::pr(HEAD, &[&["developer"]]))
                .who()
        })
    };
    let author = ids(&["developer"]);
    assert_eq!(
        turns(true),
        [
            (reviewers(&[&["developer"]]), ids(&["peer"])),
            (Some(Mover::Author(Does::Answer)), author.clone()),
            (None, ids(&["manager"])),
        ]
    );
    assert_eq!(
        turns(false),
        [
            (reviewers(&[&["developer"]]), ids(&["peer"])),
            (Some(Mover::Author(Does::Answer)), author.clone()),
            (reviewers(&[&["team-lead"]]), author),
        ]
    );
}

/// `changes` wait for the silent seats until their round is over; then they are the author's, by the thread as by the judge,
/// who asks for the same thing. Break: tell from the thread that the author answers at once.
#[test]
fn a_silent_seat_keeps_the_changes_from_their_author_for_a_round() {
    let mut case = Case::new();
    for (who, decision) in [
        ("developer", Decision::Approve),
        ("security-auditor", Decision::Changes),
        ("team-lead", Decision::Approve),
    ] {
        case.verdict(who, decision, On::pr(HEAD, DEVELOPER_AND_AUDITOR));
    }
    case.verdict(
        "team-lead",
        Decision::Changes,
        On::pr(HEAD, DEVELOPER_AND_AUDITOR),
    );
    let later = |minutes: i64| {
        let at = Timestamp::from(case.at) + SignedDuration::from_mins(minutes);
        let judged = case.asks().map(|asks| asks.mover(at.into()));
        (case.turn(URL).mover(at.into()), judged)
    };
    let silent = reviewers(&[&["developer"]]);
    assert_eq!(later(14), (silent.clone(), silent));
    let author = Some(Mover::Author(Does::Answer));
    assert_eq!(later(16), (author.clone(), author));
}

/// The status is written with an event and stands until the next one, so its time is that of the event. Break: take the
/// clock's, and the file says another move than the one it was written with.
#[test]
fn the_status_tells_the_move_at_the_time_of_its_newest_event() {
    let mut case = Case::new();
    for (who, decision) in [
        ("developer", Decision::Approve),
        ("security-auditor", Decision::Changes),
    ] {
        case.verdict(who, decision, On::pr(HEAD, DEVELOPER_AND_AUDITOR));
    }
    let status = case
        .task()
        .status(TaskFolder::open().routing(), &mut NoCarry);
    let reviewers = Mover::Reviewers(groups(&[&["developer"]]));
    assert!(
        status.contains(&format!("- **Waiting on**: {}, since", reviewers.step())),
        "{status}"
    );
}

/// The thread says that every review is in, never who merges, which it does not know. Breaks: name a merge by hand; or leave
/// out what the author does.
#[test]
fn a_turn_says_what_a_request_waits_for() {
    let mut case = Case::new();
    let said = |case: &Case| Mover::told(case.who().0.as_ref());
    assert_eq!(said(&case), "its author: review it yourself first");
    for who in ["developer", "peer", "team-lead"] {
        case.verdict(who, Decision::Approve, On::pr(HEAD, &[&["developer"]]));
    }
    assert_eq!(said(&case), "its merge, as every review is in");
}

/// A manager alone in the company takes its own PR to the merge: no review is needed but its own. Break: ask for a
/// required review in `Turns::turn` before the merge.
#[test]
fn a_manager_alone_merges_its_pr_once_it_reviewed_it() {
    let mut case = Case::direct("A company of one", &[]);
    case.unled = true;
    case.link("manager", URL);
    assert_eq!(
        case.who(),
        (Some(Mover::Author(Does::Review)), ids(&["manager"]))
    );
    case.verdict("manager", Decision::Approve, On::pr(HEAD, &[]));
    assert_eq!(case.who(), (None, ids(&["manager"])));
}

/// The owner's approve stands for each review that a PR needs, and not for its author's own look. Breaks: hand it to the merge
/// before the author reviewed it; wait for a review group after both; or leave the seat of one open.
#[test]
fn the_owners_approve_waits_for_the_self_review() {
    let alone = [("developer", "developer", "")];
    let mut case = Case::direct("A company of one", &alone);
    case.link("developer", URL);
    let on = On::pr(HEAD, DEVELOPER_AND_AUDITOR);
    case.events.push(Event {
        at: case.at,
        session: OWNER_WORD.to_owned(),
        body: Verdict {
            unled: true,
            ..on.ballot(OWNER_WORD, Decision::Approve)
        }
        .into(),
    });
    assert_eq!(
        case.who(),
        (Some(Mover::Author(Does::Review)), ids(&["developer"]))
    );
    case.unled = true;
    case.verdict("developer", Decision::Approve, on);
    assert_eq!(case.who().0, None);
    let Ok(seats) = case
        .task()
        .turns(&mut NoCarry)
        .by(&ByThread)
        .seats(&pull(URL), &Seating::default());
    let states: Vec<Seated> = seats.iter().map(|seat| seat.state).collect();
    assert_eq!(states, [Seated::Approved, Seated::Approved]);
}

/// The manager's verdict on a member's PR decides a round there as a team lead's does. Break: read the team lead's in
/// `Turns::turn`, and the reviewer's `changes` stands undecided.
#[test]
fn the_manager_decides_over_a_changes_where_the_company_has_no_team_lead() {
    let mut case = Case::direct(
        "A small company",
        &[
            ("developer", "developer", ""),
            ("peer", "developer", "developer"),
        ],
    );
    case.unled = true;
    case.link("developer", URL);
    let on = On::pr(HEAD, &[&["developer"]]);
    for (who, decision) in [
        ("developer", Decision::Approve),
        ("peer", Decision::Changes),
        ("manager", Decision::Approve),
    ] {
        case.verdict(who, decision, on);
    }
    assert_eq!(
        case.who(),
        (reviewers(&[&["developer"]]), ids(&["peer"])),
        "it approves or escalates"
    );
    case.verdict("peer", Decision::Approve, on);
    assert_eq!(case.who(), (None, ids(&["manager"])));
    case.verdict("manager", Decision::Changes, on);
    assert_eq!(
        case.who(),
        (Some(Mover::Author(Does::Answer)), ids(&["developer"]))
    );
}

/// A team lead who was called to its seat approves behind `changes` that it had not heard of, and again once it had.
/// Breaks: take its first approve for its word on them, and the reviewer is asked again while the author waits; or its
/// second for none, and the author mends what the lead decided against; or read the lead's verdict at an older commit as one
/// behind them.
#[test]
fn changes_that_the_lead_had_not_heard_of_stay_their_author_s() {
    let on = On::pr(HEAD, DEVELOPER_AND_AUDITOR);
    for (is_called, before) in [(true, None), (true, Some(OLD)), (false, None)] {
        let mut case = Case::new();
        if let Some(older) = before {
            case.verdict("team-lead", Decision::Approve, On::pr(older, &[]));
        }
        for who in ["developer", "peer"] {
            case.verdict(who, Decision::Approve, on);
        }
        let approve = |case: &mut Case| {
            let verdict = Verdict {
                taken: is_called.then_some(case.at),
                ..on.ballot("team-lead", Decision::Approve)
            };
            case.by("team-lead", verdict);
        };
        case.verdict("security-auditor", Decision::Changes, on);
        let overruled = (
            reviewers(&[&["security-auditor"]]),
            ids(&["security-auditor"]),
        );
        approve(&mut case);
        let first = match is_called {
            true => (Some(Mover::Author(Does::Answer)), ids(&["developer"])),
            false => overruled.clone(),
        };
        assert_eq!(case.who(), first, "called: {is_called}, before: {before:?}");
        assert!(case.turn(URL).decide.is_empty());
        approve(&mut case);
        assert_eq!(case.who(), overruled, "the lead approved again");
    }
}

/// Break: go by the seat of the `changes` that the lead had not heard of, and the next ones of the same reviewer, given after
/// its approve, are the author's again, while nobody asks the lead.
#[test]
fn changes_after_those_that_the_lead_had_not_heard_of_are_the_leads_to_decide() {
    let on = On::pr(HEAD, DEVELOPER_AND_AUDITOR);
    for approves_between in [false, true] {
        let mut case = Case::new();
        for who in ["developer", "peer"] {
            case.verdict(who, Decision::Approve, on);
        }
        case.verdict("security-auditor", Decision::Changes, on);
        let approve = Verdict {
            taken: Some(case.at),
            ..on.ballot("team-lead", Decision::Approve)
        };
        case.by("team-lead", approve);
        if approves_between {
            case.verdict("security-auditor", Decision::Approve, on);
        }
        case.verdict("security-auditor", Decision::Changes, on);
        let turn = case.turn(URL);
        assert_eq!(turn.notify, ids(&["team-lead"]), "{approves_between}");
        assert_eq!(turn.decide, ["security-auditor"]);
    }
}

/// Two members object after the team lead's approve at one head: the turn is the lead's, not theirs.
#[test]
fn a_changes_after_the_team_leads_approve_is_the_leads_to_decide_then_the_objectors() {
    let mut case = Case::new();
    for who in ["developer", "peer", "team-lead"] {
        case.verdict(who, Decision::Approve, On::pr(HEAD, DEVELOPER_AND_AUDITOR));
    }
    case.verdict(
        "security-auditor",
        Decision::Changes,
        On::pr(HEAD, DEVELOPER_AND_AUDITOR),
    );
    let turn = case.turn(URL);
    assert_eq!(
        turn.notify,
        ids(&["team-lead"]),
        "an objection newer than the lead's approve is the lead's"
    );
    assert_eq!(turn.decide, ["security-auditor"]);
    let objector = (ids(&["security-auditor"]), Vec::<String>::new());
    case.verdict(
        "team-lead",
        Decision::Approve,
        On::pr(HEAD, DEVELOPER_AND_AUDITOR),
    );
    let turn = case.turn(URL);
    assert_eq!(
        (turn.notify, turn.decide),
        objector,
        "the lead approved over it: the objector approves or escalates"
    );
    case.verdict(
        "security-auditor",
        Decision::Changes,
        On::pr(HEAD, DEVELOPER_AND_AUDITOR),
    );
    let turn = case.turn(URL);
    assert_eq!(
        (turn.notify, turn.decide),
        objector,
        "an escalation stays the objector's"
    );
    case.verdict(
        "security-auditor",
        Decision::Approve,
        On::pr(HEAD, DEVELOPER_AND_AUDITOR),
    );
    case.verdict(
        "security-auditor",
        Decision::Changes,
        On::pr(HEAD, DEVELOPER_AND_AUDITOR),
    );
    let turn = case.turn(URL);
    let raised = (ids(&["team-lead"]), vec!["security-auditor".to_owned()]);
    assert_eq!(
        (turn.notify, turn.decide),
        raised,
        "dropped, then raised again: the lead's to decide"
    );
}

#[test]
fn a_silent_group_nobody_holds_leaves_the_staffed_ones_named_after_the_authors_fix() {
    let required: &[&[&str]] = &[&["developer"], &["performance-engineer"]];
    let mut case = Case::new();
    case.verdict("developer", Decision::Approve, On::pr(OLD, required));
    case.review("peer", OLD, Decision::Changes);
    case.verdict("developer", Decision::Approve, On::pr(HEAD, required));
    assert_eq!(
        case.turn(URL).notify,
        ids(&["peer"]),
        "the author asks a performance engineer itself"
    );
}

#[test]
fn without_a_team_lead_the_author_is_woken_to_ask_one_not_the_manager() {
    let url = "https://github.com/ada/company/pull/11";
    let mut case = Case::direct("No lead", &[("developer", "developer", "")]);
    let routed = Routed {
        route: RouteName::Direct,
        answers: IndexMap::new(),
        agree: Vec::new(),
        note: String::new(),
    };
    case.by("manager", routed)
        .step("execution")
        .link("developer", url);
    case.verdict(
        "developer",
        Decision::Approve,
        On::of(url, HEAD, &[&["manager"]]),
    );
    assert_eq!(
        case.turn(url).notify,
        ids(&["developer"]),
        "the author asks a team lead itself"
    );
    case.assign("team-lead", "team-lead", "");
    assert_eq!(
        case.turn(url).notify,
        ids(&["team-lead"]),
        "once the author asked one"
    );
}

#[test]
fn a_pr_a_person_merged_is_no_ones_turn_once_synced() {
    let required: &[&[&str]] = &[&["team-lead"], &["manager"]];
    let mut case = Case::new();
    for who in ["developer", "team-lead", "manager"] {
        case.verdict(who, Decision::Approve, On::pr(HEAD, required));
    }
    let merging = (None, ids(&["team-lead"]));
    assert_eq!(case.who(), merging, "approved: the team lead merges");
    case.settle(URL, PrState::Merged);
    assert_eq!(
        case.open_turn(URL),
        None,
        "merged outside the gate, recorded by the sync"
    );
}

#[test]
fn a_closed_pr_is_no_ones_turn_once_synced() {
    let mut case = Case::new();
    case.verdict(
        "developer",
        Decision::Approve,
        On::pr(HEAD, &[&["developer"]]),
    );
    case.settle(URL, PrState::Closed);
    assert_eq!(case.open_turn(URL), None, "a closed PR waits for no review");
    case.settle(URL, PrState::Open);
    let reopened = (reviewers(&[&["developer"]]), ids(&["peer"]));
    assert_eq!(
        case.who(),
        reopened,
        "reopened: its review turns start again"
    );
}

#[test]
fn a_standing_team_lead_on_no_task_is_woken_for_ready_and_merge() {
    let url = "https://github.com/ada/company/pull/12";
    let required: &[&[&str]] = &[&["team-lead"], &["security-auditor"]];
    let mut case = Case::direct("Standing lead", &[("developer", "developer", "")]);
    let routed = Routed {
        route: RouteName::Direct,
        answers: IndexMap::new(),
        agree: Vec::new(),
        note: String::new(),
    };
    case.by("manager", routed)
        .step("execution")
        .link("developer", url);
    case.assign("security-auditor", "security-auditor", "");
    case.verdict("developer", Decision::Approve, On::of(url, HEAD, required));
    case.verdict_as(
        "lead-1",
        "team-lead",
        Decision::Approve,
        On::of(url, HEAD, &[]),
    );
    let turn = case.turn(url);
    assert_eq!(
        (turn.mover(case.at), turn.notify),
        (
            reviewers(&[&["security-auditor"]]),
            ids(&["security-auditor"])
        )
    );
    case.verdict(
        "security-auditor",
        Decision::Approve,
        On::of(url, HEAD, required),
    );
    let turn = case.turn(url);
    assert_eq!(
        (turn.mover(case.at), turn.notify),
        (None, ids(&["lead-1"])),
        "the lead merges"
    );
}

#[test]
fn a_later_review_takes_the_place_of_an_objection_of_the_same_position() {
    let mut case = Case::new();
    case.assign("security-auditor", "aud2", "");
    case.review("security-auditor", HEAD, Decision::Changes);
    case.review("aud2", HEAD, Decision::Approve);
    let task = case.task();
    let mut carry = NoCarry;
    let mut turns = task.turns(&mut carry);
    let Ok(objectors) = turns.objectors(&pull(URL), Some(&commit_id(HEAD)), None);
    assert_eq!(objectors, IndexSet::new());
    let Ok(reviews) = turns.reviews(&pull(URL), Some(&commit_id(HEAD)));
    assert_eq!(reviews["security-auditor"].decision, Decision::Approve);
}

/// One member records `changes` in two seats after the team lead's approve, as the
/// manager does acting `--for` a second seat. Break: key `Turns::objectors` by member alone, and the second seat's
/// objection replaces the first's, so the lead decides one.
#[test]
fn a_member_with_changes_in_two_seats_is_two_objectors_for_the_lead_to_decide() {
    let mut case = Case::new();
    for who in ["developer", "peer", "team-lead"] {
        case.verdict(who, Decision::Approve, On::pr(HEAD, EVERY_SEAT));
    }
    for seat in ["security-auditor", "architect"] {
        case.verdict_as("manager", seat, Decision::Changes, On::pr(HEAD, EVERY_SEAT));
    }
    let task = case.task();
    let Ok(objectors) =
        task.turns(&mut NoCarry)
            .objectors(&pull(URL), Some(&commit_id(HEAD)), None);
    assert_eq!(objectors.len(), 2, "{objectors:?}");
    let turn = case.turn(URL);
    assert_eq!(
        (turn.notify, turn.decide),
        (
            ids(&["team-lead"]),
            vec!["security-auditor".to_owned(), "architect".to_owned()]
        )
    );
}

/// Break: key `Turns::fresh`'s sets by member alone, and the member's approve in the auditor's seat drops its
/// architect `changes`, which the lead approved over, back to the lead to decide.
#[test]
fn a_members_approval_in_one_seat_leaves_its_changes_in_the_other_standing() {
    let mut case = Case::new();
    for who in ["developer", "peer"] {
        case.verdict(who, Decision::Approve, On::pr(HEAD, EVERY_SEAT));
    }
    for seat in ["security-auditor", "architect"] {
        case.verdict_as("manager", seat, Decision::Changes, On::pr(HEAD, EVERY_SEAT));
    }
    case.verdict("team-lead", Decision::Approve, On::pr(HEAD, EVERY_SEAT));
    case.verdict_as(
        "manager",
        "security-auditor",
        Decision::Approve,
        On::pr(HEAD, EVERY_SEAT),
    );
    let turn = case.turn(URL);
    assert_eq!(
        (turn.mover(case.at), turn.notify, turn.decide),
        (
            reviewers(&[&["architect"]]),
            ids(&["manager"]),
            Vec::<String>::new()
        ),
        "the lead approved over the architect's changes: its member approves or escalates"
    );
}

#[test]
fn a_peer_bound_to_a_member_that_links_prs_reviews_its_prs() {
    let mut case = Case::new();
    case.assign("developer", "x", "architect");
    let task = case.task();
    let binds: Vec<(&str, &str)> = task
        .binds
        .iter()
        .map(|(m, r)| (m.as_str(), r.as_str()))
        .collect();
    assert_eq!(
        binds,
        [
            ("local_peer", "local_developer"),
            ("local_x", "local_architect")
        ]
    );
    assert_eq!(
        task.reviewers(&pull(URL), &groups(&[&["developer"]])),
        ["local_peer"]
    );
}

/// Breaks: count a verdict beside the seats as any other; or take it for its member's last, and the approve given before
/// the limit came is gone at the next head.
#[test]
fn a_verdict_beside_the_seats_fills_no_place_and_holds_no_merge() {
    let mut case = Case::new();
    let beside = |who: &str, decision| Verdict {
        beside: Some("takes no reviews (a word)".to_owned()),
        ..On::pr(HEAD, &[]).ballot(who, decision)
    };
    case.by("peer", beside("developer", Decision::Approve));
    case.by("architect", beside("architect", Decision::Changes));
    let task = case.task();
    let mut carry = NoCarry;
    let mut turns = task.turns(&mut carry);
    let Ok(reviews) = turns.reviews(&pull(URL), Some(&commit_id(HEAD)));
    assert!(reviews.is_empty(), "{reviews:?}");
    let Ok(objectors) = turns.objectors(&pull(URL), Some(&commit_id(HEAD)), None);
    assert!(objectors.is_empty(), "{objectors:?}");
    assert!(task.rounds(&pull(URL)).is_empty());
    let thread = task.thread(&subject(URL));
    let shown = thread
        .last()
        .map(|entry| task.heading(entry))
        .expect("an entry");
    assert!(shown.ends_with("changes, beside the seats"), "{shown}");

    let mut case = Case::new();
    case.verdict("peer", Decision::Approve, On::pr(HEAD, &[]));
    case.by("peer", beside("developer", Decision::Changes));
    let task = case.task();
    let Ok(reviews) = task
        .turns(&mut NoCarry)
        .reviews(&pull(URL), Some(&commit_id(HEAD)));
    let stands = reviews.get("developer").map(|verdict| verdict.decision);
    assert_eq!(stands, Some(Decision::Approve), "the place filled before");
}

/// The team lead approved over a member's `changes`; what the member says beside the seats takes nothing from that.
/// Breaks: let `approved` of `Turns::fresh` read any verdict, and the first case turns; let `recast`, and the second.
#[test]
fn a_verdict_beside_the_seats_leaves_the_leads_decision_as_it_is() {
    let mut fresh = Vec::new();
    for (at, later) in [(HEAD, Decision::Approve), (OLD, Decision::Changes)] {
        let mut case = Case::new();
        // The changes at the older commit count at this one, which the thread already held.
        case.review("peer", HEAD, Decision::Approve);
        case.review("peer", at, Decision::Changes);
        case.review("team-lead", HEAD, Decision::Approve);
        let beside = Verdict {
            beside: Some("takes no reviews (a word)".to_owned()),
            ..On::pr(HEAD, &[]).ballot("developer", later)
        };
        case.by("peer", beside);
        let task = case.task();
        let mut carry = NoCarry;
        let mut turns = task.turns(&mut carry);
        let (pr, head) = (pull(URL), commit_id(HEAD));
        let Ok(objectors) = turns.objectors(&pr, Some(&head), None);
        assert_eq!(objectors.len(), 1, "the changes that counted, at {at}");
        let Ok(reviews) = turns.reviews(&pr, Some(&head));
        let Ok(seats) = turns.fresh(&pr, Some(&head), reviews["team-lead"], &objectors);
        fresh.push(seats.len());
    }
    assert_eq!(fresh, [0, 0]);
}

/// Each verdict a minute apart, so the round's time names one verdict. Break: take the first request's time, and the
/// round reads 10:01, the security auditor's.
#[test]
fn rounds_list_each_head_sent_back_with_its_last_request_and_positions() {
    let (first, second) = ("1".repeat(40), "2".repeat(40));
    let mut case = Case::new();
    let verdicts = [
        ("developer", Decision::Changes, &first),
        ("security-auditor", Decision::Changes, &first),
        ("team-lead", Decision::Changes, &first),
        ("team-lead", Decision::Approve, &second),
    ];
    for (minute, (who, decision, sha)) in verdicts.into_iter().enumerate() {
        case.at = format!("2026-12-01T10:{minute:02}:00+00:00")
            .parse()
            .expect("a moment");
        case.review(who, sha, decision);
    }
    let rounds = case.task().rounds(&pull(URL));
    let read: Vec<(Option<&str>, &[String])> = rounds
        .iter()
        .map(|r| (r.sha.as_ref().map(Sha::as_str), r.by.as_slice()))
        .collect();
    let sent_back = ["security-auditor".to_owned(), "team-lead".to_owned()];
    assert_eq!(
        read,
        [(Some(first.as_str()), sent_back.as_slice())],
        "the author's own and an approve send nothing"
    );
    assert_eq!(
        rounds[0].at.to_string(),
        "2026-12-01T10:02:00+00:00",
        "the team lead's request, the last at that head"
    );
}

/// Breaks: count the lifted verdict; or the approve that its giver took back with it.
#[test]
fn a_changes_that_another_lifted_counts_nowhere_and_nor_does_what_came_before_it() {
    let mut case = Case::new();
    case.review("peer", HEAD, Decision::Approve);
    case.review("peer", HEAD, Decision::Changes);
    let lifting = Verdict {
        lifts: [(id("peer"), case.at)].into(),
        ..case.typed_verdict("developer", HEAD, Decision::Approve, None)
    };
    case.by("other", lifting);
    let task = case.task();
    let Ok(ballots) =
        task.turns(&mut NoCarry)
            .ballots(&subject(URL), Some(&commit_id(HEAD)), None);
    let counted: Vec<&str> = ballots
        .everyones()
        .map(|((voice, _), _)| voice.member)
        .collect();
    assert_eq!(counted, ["local_other"]);
    assert!(task.asking(&pull(URL), &"developer".into()).is_empty());
}

#[test]
fn a_changes_at_an_older_commit_takes_back_its_members_approve_at_the_head() {
    let peer = (Voice::review("local_peer"), "developer");
    let mut case = Case::new();
    case.review("peer", OLD, Decision::Changes);
    case.review("peer", HEAD, Decision::Approve);
    case.review("developer", HEAD, Decision::Approve);
    let task = case.task();
    let Ok(ballots) =
        task.turns(&mut NoCarry)
            .ballots(&subject(URL), Some(&commit_id(HEAD)), None);
    assert_eq!(
        ballots.of(&peer).map(|given| given.decision),
        Some(Decision::Approve),
        "the one before the head is stale"
    );
    case.review("peer", OLD, Decision::Changes);
    let task = case.task();
    let mut carry = NoCarry;
    let mut turns = task.turns(&mut carry);
    let Ok(ballots) = turns.ballots(&subject(URL), Some(&commit_id(HEAD)), None);
    assert_eq!(
        ballots.of(&peer).map(|given| given.decision),
        Some(Decision::Changes)
    );
    let Ok(objectors) = turns.objectors(&pull(URL), Some(&commit_id(HEAD)), None);
    assert_eq!(objectors, IndexSet::from([peer]));
    let Ok(reviews) = turns.reviews(&pull(URL), Some(&commit_id(HEAD)));
    assert_eq!(reviews["developer"].decision, Decision::Changes);
    let Ok(own) = turns.own(&pull(URL), Some(&commit_id(HEAD)));
    assert_eq!(
        own.map(|v| v.decision),
        Some(Decision::Approve),
        "the author's own stands"
    );
    case.review("peer", HEAD, Decision::Approve);
    let task = case.task();
    let Ok(objectors) =
        task.turns(&mut NoCarry)
            .objectors(&pull(URL), Some(&commit_id(HEAD)), None);
    assert!(
        objectors.is_empty(),
        "its approve at the head is the latest"
    );
}

#[test]
fn a_changes_is_stale_at_a_head_pushed_after_it() {
    let mut case = Case::new();
    case.review("peer", OLD, Decision::Changes);
    case.review("developer", HEAD, Decision::Approve);
    let task = case.task();
    let mut carry = NoCarry;
    let mut turns = task.turns(&mut carry);
    let Ok(objectors) = turns.objectors(&pull(URL), Some(&commit_id(HEAD)), None);
    let Ok(reviews) = turns.reviews(&pull(URL), Some(&commit_id(HEAD)));
    assert!(objectors.is_empty() && reviews.is_empty());
}

#[test]
fn a_changes_counts_at_a_head_the_thread_holds_by_a_message_alone() {
    let mut case = Case::new();
    case.review("peer", OLD, Decision::Changes);
    case.thread("developer", HEAD, &[]);
    case.review("peer", OLD, Decision::Changes);
    let task = case.task();
    let Ok(objectors) =
        task.turns(&mut NoCarry)
            .objectors(&pull(URL), Some(&commit_id(HEAD)), None);
    assert_eq!(
        objectors,
        IndexSet::from([(Voice::review("local_peer"), "developer")])
    );
}

#[test]
fn a_changes_at_the_head_stands_whatever_its_member_says_of_an_older_commit() {
    let mut case = Case::new();
    case.review("peer", OLD, Decision::Approve);
    case.review("peer", HEAD, Decision::Changes);
    for decision in [Decision::Changes, Decision::Approve] {
        case.review("peer", OLD, decision);
        let task = case.task();
        let Ok(objectors) =
            task.turns(&mut NoCarry)
                .objectors(&pull(URL), Some(&commit_id(HEAD)), None);
        assert_eq!(
            objectors,
            IndexSet::from([(Voice::review("local_peer"), "developer")]),
            "{decision:?}"
        );
    }
}

#[test]
fn the_position_verdict_is_the_last_one_given_by_any_of_its_members() {
    let mut case = Case::new();
    case.assign("security-auditor", "aud2", "");
    case.review("security-auditor", HEAD, Decision::Approve);
    case.review("aud2", HEAD, Decision::Changes);
    case.review("security-auditor", HEAD, Decision::Approve);
    let task = case.task();
    let Ok(reviews) = task
        .turns(&mut NoCarry)
        .reviews(&pull(URL), Some(&commit_id(HEAD)));
    assert_eq!(reviews["security-auditor"].decision, Decision::Approve);
}

#[test]
fn a_release_verdict_counts_at_its_commit_alone() {
    let release = format!("release:{REPO}@v1");
    let mut case = Case::new();
    for (decision, sha) in [
        (Decision::Approve, HEAD),
        (Decision::Changes, OLD),
        (Decision::Changes, OLD),
    ] {
        case.verdict_as(
            "manager",
            "release-operator",
            decision,
            On::of(&release, sha, &[]),
        );
    }
    let task = case.task();
    let Ok(ballots) = task.turns(&mut NoCarry).ballots(
        &subject(&release),
        Some(&commit_id(HEAD)),
        None,
    );
    assert_eq!(
        ballots
            .of(&(Voice::review("local_manager"), "release-operator"))
            .map(|given| given.decision),
        Some(Decision::Approve)
    );
}

#[test]
fn the_turn_stays_at_the_head_while_older_commits_are_spoken_of() {
    let required: &[&[&str]] = &[&["developer"], &["code-owner"]];
    let older = "c".repeat(40);
    let mut case = Case::new();
    case.verdict("developer", Decision::Approve, On::pr(OLD, required));
    case.verdict("developer", Decision::Approve, On::pr(HEAD, required));
    for sha in [OLD, older.as_str()] {
        case.thread("security-auditor", sha, &[]);
        let turn = case.turn(URL);
        assert_eq!(
            (turn.sha.as_ref().map(Sha::as_str), turn.notify),
            (Some(HEAD), ids(&["peer"])),
            "{sha}"
        );
    }
    let task = case.task();
    let Ok(seats) = task
        .turns(&mut NoCarry)
        .by(&ByThread)
        .seats(&pull(URL), &Seating::default());
    let seated: BTreeSet<Vec<String>> =
        seats.into_iter().map(|seat| seat.group).collect();
    assert_eq!(seated, groups(required).into_iter().collect());
    case.verdict("developer", Decision::Approve, On::pr(&older, required));
    assert_eq!(
        case.turn(URL).sha,
        Some(commit_id(&older)),
        "a commit that became the head later is the head"
    );
    case.verdict("developer", Decision::Approve, On::pr(HEAD, required));
    assert_eq!(
        case.turn(URL).sha,
        Some(commit_id(&older)),
        "the turn never moves back"
    );
}

/// Break: drop the member or the role filter in `Task::verdicts_of`, and another member's or position's verdict is
/// listed; reverse it, and the order is newest first.
#[test]
fn a_members_own_verdicts_in_its_role_come_oldest_first() {
    let mut case = Case::since();
    case.review("developer", FIRST, Decision::Changes);
    case.verdict_as("peer", "team-lead", Decision::Approve, On::pr(FIRST, &[]));
    case.review("peer", SECOND, Decision::Changes);
    let task = case.task();
    let mine: Vec<(Option<&str>, Decision)> = task
        .verdicts_of(&pull(URL), Voice::review("local_peer"), &"developer".into())
        .into_iter()
        .map(|v| (v.sha.as_ref().map(Sha::as_str), v.decision))
        .collect();
    assert_eq!(
        mine,
        [
            (Some(FIRST), Decision::Approve),
            (Some(SECOND), Decision::Changes)
        ]
    );
}

/// Break: drop the decision check in `Task::prior`, and the findings of an approve from before a finding said its severity
/// are judged again; read any member's last verdict, and another member's findings are.
#[test]
fn the_prior_findings_are_those_of_the_members_own_last_changes() {
    let mut case = Case::since();
    let prior = |case: &mut Case| {
        let task = case.task();
        let prior =
            task.prior(&pull(URL), Voice::review("local_peer"), &"developer".into());
        prior
            .iter()
            .map(|one| (one.verdict.findings.clone(), one.open.clone()))
            .collect::<Vec<_>>()
    };
    let gave = |case: &Case, who: &str, decision, findings: Vec<Tags>| Verdict {
        findings,
        ..case.typed_verdict(who, SECOND, decision, None)
    };
    let changes = gave(&case, "peer", Decision::Changes, vec![found()]);
    case.by("peer", changes);
    assert_eq!(prior(&mut case), [(vec![found()], vec![1])]);
    let other = Tags {
        place: "b.txt:1".into(),
        ..found()
    };
    let theirs = gave(&case, "developer", Decision::Changes, vec![other]);
    case.by("developer", theirs);
    assert_eq!(prior(&mut case), [(vec![found()], vec![1])]);
    let approve = gave(&case, "peer", Decision::Approve, vec![found()]);
    case.by("peer", approve);
    assert_eq!(prior(&mut case), []);
}

/// A finding that says its severity is open until a later verdict or a row names it: by whoever judges it, in whichever
/// verdict it was raised. Breaks: count those of the last verdict alone; let a later verdict of its giver end what it does
/// not name; or read no row.
#[test]
fn a_finding_is_open_until_a_verdict_or_a_row_names_it() {
    let mut case = Case::since();
    let small = Tags {
        severity: Some(Severity::Low),
        ..found()
    };
    let first = Verdict {
        findings: vec![small.clone(), small.clone(), small],
        ..case.typed_verdict("peer", FIRST, Decision::Approve, None)
    };
    case.by("peer", first);
    let raised: Vec<Raised> = {
        let task = case.task();
        let open = task.open_findings(&pull(URL));
        open.into_iter().map(|one| one.raised).collect()
    };
    let open = |case: &mut Case| {
        let task = case.task();
        let open = task.open_findings(&pull(URL));
        let prior =
            task.prior(&pull(URL), Voice::review("local_peer"), &"developer".into());
        let own: Vec<usize> = prior.into_iter().flat_map(|one| one.open).collect();
        let open: Vec<usize> = open.iter().map(|one| one.raised.finding).collect();
        assert_eq!(open, own);
        open
    };
    assert_eq!(open(&mut case), [1, 2, 3]);
    let nothing = case.typed_verdict("peer", SECOND, Decision::Approve, None);
    case.by("peer", nothing);
    assert_eq!(open(&mut case), [1, 2, 3]);
    let ended = Verdict {
        judged: vec![Judged {
            raised: raised[1].clone(),
            became: Became::Fixed,
        }],
        ..case.typed_verdict("developer", SECOND, Decision::Approve, None)
    };
    case.by("developer", ended);
    assert_eq!(open(&mut case), [1, 3]);
    let row = Leftover {
        url: ChangeName::from(pull(URL)).into(),
        task: None,
        row: "Small9".to_owned(),
        findings: vec![raised[0].clone()],
    };
    case.by("team-lead", row);
    assert_eq!(open(&mut case), [3]);
}

/// A member that read the whole change as the PR's author reads on from there once another is its author: what it read
/// it read, though that verdict counts nowhere. Break: skip a replaced author's verdict before it starts a chain.
#[test]
fn a_replaced_author_s_whole_read_starts_its_since_reads() {
    let mut case = Case::new();
    case.link("peer", URL)
        .typed("peer", FIRST, Decision::Approve, None);
    case.link("developer", URL);
    assert_eq!(case.peers_ballot().map(|v| v.since_base), None);
    case.typed("peer", SECOND, Decision::Approve, Some((FIRST, 1)));
    let task = case.task();
    let Ok(ballots) =
        task.turns(&mut NoCarry)
            .ballots(&subject(URL), Some(&commit_id(SECOND)), None);
    let read: Vec<(&str, Option<&str>)> = ballots
        .everyones()
        .map(|((voice, _), v)| (voice.member, v.since_base.as_ref().map(Sha::as_str)))
        .collect();
    assert_eq!(read, [("local_peer", Some(FIRST))]);
}

/// An event written past `co verdict`, whose `since_base` is not the head of the member's typed verdict just before
/// it. Break: drop the check in `Turns::ballots`, and it counts at the second head; ask that verdict to be an approve,
/// as runs did, and a since-read after the member's own `changes` counts nowhere.
#[test]
fn a_since_read_outside_its_chain_counts_for_nothing() {
    let mut case = Case::since();
    case.typed(
        "peer",
        SECOND,
        Decision::Approve,
        Some((&"f".repeat(40), 1)),
    );
    assert_alike!(case.peers_ballot(), None, "since a commit it never read");
    case.typed("peer", FIRST, Decision::Changes, None);
    case.typed("peer", SECOND, Decision::Approve, Some((FIRST, 1)));
    let ballot = case.peers_ballot().map(|v| (v.decision, v.since_base));
    assert_eq!(
        ballot,
        Some((Decision::Approve, Some(commit_id(FIRST)))),
        "since its own changes"
    );
}

/// The base of a since-read is its member's last typed verdict, so the ballot chains it from that one. Break: chain
/// from any verdict in `Turns::ballots`, and a since-read after a plain approve counts nowhere.
#[test]
fn a_since_read_after_a_verdict_that_read_nothing_chains_from_the_last_typed_one() {
    let mid = "d".repeat(40);
    let mut case = Case::since();
    case.review("peer", &mid, Decision::Approve);
    case.typed("peer", SECOND, Decision::Approve, Some((FIRST, 1)));
    let ballot = case.peers_ballot().map(|v| (v.read, v.since_base));
    assert_eq!(ballot, Some((Some(Scope::Since), Some(commit_id(FIRST)))));
    case.typed("peer", SECOND, Decision::Approve, Some((&mid, 1)));
    assert_eq!(
        case.peers_ballot().and_then(|v| v.since_base),
        Some(commit_id(FIRST)),
        "a read since the plain approve's head counts on no ballot"
    );
}

/// Break: take a skipped since-read as the member's verdict before the next, and a chain whose
/// bottom link the gate refused counts.
#[test]
fn a_since_read_on_a_skipped_one_counts_for_nothing() {
    let mid = "d".repeat(40);
    let mut case = Case::since();
    case.typed("peer", &mid, Decision::Approve, Some((&"f".repeat(40), 1)));
    case.typed("peer", SECOND, Decision::Approve, Some((&mid, 1)));
    assert_alike!(case.peers_ballot(), None);
}

/// lead-1: never 30% per step. Break: compare only this read's diff with the patch, and small steps pass any share.
#[test]
fn the_share_counts_the_since_reads_before_this_one() {
    let mut case = Case::since();
    case.chain(2, 150);
    let refused = "the changes since your last read of the whole change pass 30% of the PR's patch: read the whole change";
    assert_eq!(case.since_refusal(1).as_deref(), Some(refused));
    assert_eq!(case.since_refusal(0), None, "at the share, not past it");
}

#[test]
fn two_since_reads_in_a_row_leave_room_for_a_third() {
    let mut case = Case::since();
    case.chain(2, 1);
    assert_eq!(case.since_refusal(1), None);
}

#[test]
fn a_read_of_the_whole_change_resets_the_count() {
    let mut case = Case::since();
    case.chain(3, 1);
    case.typed("peer", FIRST, Decision::Approve, None);
    assert_eq!(case.since_refusal(1), None);
}

/// Three since-reads in a row need the whole change, and an approve agreeing with the lead read nothing. Breaks: drop the
/// count; or count every verdict in `Task::since_refusal`, and the agreement breaks the run, so a fourth since-read in a
/// row stands.
#[test]
fn a_verdict_that_read_nothing_neither_breaks_nor_starts_a_run_of_since_reads() {
    let mut case = Case::since();
    case.chain(2, 1);
    case.review("peer", FIRST, Decision::Approve);
    case.chain(1, 1);
    let refused =
        "3 since-reads since your last read of the whole change: read the whole change";
    assert_eq!(case.since_refusal(1).as_deref(), Some(refused));
}

/// A since-read approve never clears another member's changes. Break: let `fresh` count
/// the lead's since-read approve, and the auditor's changes reads as decided.
#[test]
fn a_leads_since_read_approve_decides_no_other_members_changes() {
    let mut case = Case::since();
    case.typed("team-lead", FIRST, Decision::Approve, None);
    case.review("security-auditor", SECOND, Decision::Changes);
    case.typed("team-lead", SECOND, Decision::Approve, Some((FIRST, 1)));
    let task = case.task();
    let mut carry = NoCarry;
    let mut turns = task.turns(&mut carry);
    let Ok(objectors) = turns.objectors(&pull(URL), Some(&commit_id(SECOND)), None);
    let Ok(reviews) = turns.reviews(&pull(URL), Some(&commit_id(SECOND)));
    let lead = reviews["team-lead"];
    assert_eq!(lead.since_base.as_ref().map(Sha::as_str), Some(FIRST));
    let Ok(fresh) = turns.fresh(&pull(URL), Some(&commit_id(SECOND)), lead, &objectors);
    assert_eq!(fresh, objectors);
}

/// A co before `read` kept the base of a since-run in `since`. Break: read only `since_base` in
/// `Verdict::read_since`, and the lead's approve decides the auditor's `changes`; chain it as a typed since-read in
/// `Turns::ballots`, and the approve leaves the lead's ballot.
#[test]
fn a_since_run_an_older_co_recorded_decides_no_other_members_changes_and_still_counts() {
    let mut case = Case::since();
    case.typed("team-lead", OLD, Decision::Approve, None);
    case.review("security-auditor", SECOND, Decision::Changes);
    let old = Verdict {
        read: None,
        since: Some(commit_id(FIRST)),
        ..case.typed_verdict("team-lead", SECOND, Decision::Approve, None)
    };
    case.by("team-lead", old);
    let task = case.task();
    let mut carry = NoCarry;
    let mut turns = task.turns(&mut carry);
    let Ok(reviews) = turns.reviews(&pull(URL), Some(&commit_id(SECOND)));
    let lead = reviews["team-lead"];
    assert_eq!(lead.since.as_ref().map(Sha::as_str), Some(FIRST));
    let Ok(objectors) = turns.objectors(&pull(URL), Some(&commit_id(SECOND)), None);
    let Ok(fresh) = turns.fresh(&pull(URL), Some(&commit_id(SECOND)), lead, &objectors);
    assert_eq!(fresh, objectors);
}

#[test]
fn after_a_handover_the_new_session_manages_the_task_and_the_old_one_holds_no_role() {
    let mut case = Case::new();
    let task = case.hand_over().task();
    let old = Session {
        id: id("manager"),
        claude: Some("claude-manager".into()),
    };
    assert_eq!(task.role_of(&old), None);
    let resolved = Directory::of([&task], &Roster::default())
        .resolve("manager")
        .expect("the manager");
    assert_eq!(
        resolved,
        ["local_successor"],
        "a message to the manager rings the new session alone"
    );
}

#[test]
fn the_old_managers_verdict_still_counts_at_its_head_after_a_handover() {
    let mut case = Case::new();
    case.verdict_as("manager", "manager", Decision::Approve, On::pr(HEAD, &[]));
    let task = case.hand_over().task();
    let Ok(ballots) =
        task.turns(&mut NoCarry)
            .ballots(&subject(URL), Some(&commit_id(HEAD)), None);
    assert_eq!(
        ballots
            .of(&(Voice::review("local_manager"), "manager"))
            .map(|given| given.decision),
        Some(Decision::Approve)
    );
}

#[test]
fn a_joined_claude_session_of_the_old_manager_holds_no_role_after_a_handover() {
    let mut case = Case::new();
    let task = case.hand_over().task();
    let joined = Session {
        id: "local_other".into(),
        claude: Some("claude-manager".into()),
    };
    assert_eq!(task.role_of(&joined), None);
}

#[test]
fn the_author_of_a_pr_is_none_of_its_reviewers_in_any_position() {
    let url = "https://github.com/ada/company/pull/10";
    let mut case = Case::new();
    case.link("architect", url);
    assert_eq!(
        case.task()
            .reviewers(&pull(url), &groups(&[&["architect"]])),
        Vec::<&str>::new()
    );
}

/// The author asks standing members by role, so a group no task member holds wakes it once the team lead reviewed.
#[test]
fn a_silent_group_nobody_holds_after_the_leads_review_wakes_the_author() {
    let required: &[&[&str]] = &[&["developer"], &["performance-engineer"]];
    let mut case = Case::new();
    for who in ["developer", "peer", "team-lead"] {
        case.verdict(who, Decision::Approve, On::pr(HEAD, required));
    }
    assert_eq!(
        case.who(),
        (reviewers(&[&["performance-engineer"]]), ids(&["developer"]))
    );
}

/// A merge waits until a write at the head recorded the groups the PR requires.
#[test]
fn no_pr_is_merged_before_its_required_groups_are_recorded() {
    let mut case = Case::new();
    for who in ["developer", "peer", "team-lead"] {
        case.review(who, HEAD, Decision::Approve);
    }
    assert_eq!(case.who(), (reviewers(&[]), ids(&["team-lead"])));
}

#[test]
fn the_authors_own_changes_is_no_objection() {
    let mut case = Case::new();
    case.review("developer", HEAD, Decision::Changes);
    let task = case.task();
    let Ok(objectors) =
        task.turns(&mut NoCarry)
            .objectors(&pull(URL), Some(&commit_id(HEAD)), None);
    assert!(objectors.is_empty());
}

#[test]
fn a_position_that_sends_a_head_back_twice_is_named_once() {
    let mut case = Case::new();
    case.review("security-auditor", HEAD, Decision::Changes);
    case.review("security-auditor", HEAD, Decision::Changes);
    let by: Vec<Vec<String>> = case
        .task()
        .rounds(&pull(URL))
        .into_iter()
        .map(|round| round.by)
        .collect();
    assert_eq!(by, [["security-auditor"]]);
}

/// An outside author's PR has no self-review: the member that linked it reviews it like any seat. Break: skip each
/// entry of the linking member, as on a member's own PR, and the head reads as never sent back.
#[test]
fn the_linking_members_changes_on_an_outside_pr_is_a_round() {
    let mut case = Case::new();
    let outside = PrOutside {
        url: pull(URL),
        author: "outsider".into(),
    };
    case.by("developer", outside);
    case.review("developer", HEAD, Decision::Changes);
    let by: Vec<Vec<String>> = case
        .task()
        .rounds(&pull(URL))
        .into_iter()
        .map(|round| round.by)
        .collect();
    assert_eq!(by, [["developer"]]);
}

/// Nobody wrote on it yet. Break: ask an author outside the company for the review of their own that only a member gives.
#[test]
fn an_outside_request_that_nobody_wrote_on_waits_for_a_reviewer() {
    let mut case = Case::new();
    assert_eq!(case.who().0, Some(Mover::Author(Does::Review)));
    let outside = PrOutside {
        url: pull(URL),
        author: "outsider".into(),
    };
    case.by("developer", outside);
    assert_eq!(case.who().0, Some(Mover::Reviewers(Vec::new())));
}

/// Whether an earlier verdict counts at the head is not known while GitHub does not answer. Break: read a `kept` that
/// fails as no, in `Turns::kept`, and the auditor's `changes` is gone from the ballots with no word.
#[test]
fn ballots_fail_while_github_does_not_tell_whether_an_earlier_verdict_counts() {
    let mut case = Case::new();
    let earlier = Verdict {
        base_sha: Some(commit_id(FIRST)),
        ..case.typed_verdict("security-auditor", OLD, Decision::Changes, None)
    };
    case.by("security-auditor", earlier);
    case.review("developer", HEAD, Decision::Approve);
    let github = FakeGitHub {
        failing: [Batch::Tips].into(),
        ..FakeGitHub::new()
    };
    let suite = Suite::open().expect("a folder");
    let mut carry = Carry::new(&github, Known::new(suite.root()), Carry::monotonic());
    let ballots = case
        .task()
        .turns(&mut carry)
        .ballots(&subject(URL), Some(&commit_id(HEAD)), None)
        .map(|_| ());
    ballots.expect_err("GitHub told no base");
}

/// A carry of a PR whose base branch holds the base of no verdict, or, with `moved`, one whose base moved away
/// after the verdicts at [`FIRST`].
struct OtherBase {
    moved: bool,
}

impl Carries for OtherBase {
    type Error = Infallible;

    fn heads(
        &mut self,
        _url: &PullRequestRef,
        _sha: &Sha,
    ) -> Result<Vec<Sha>, Infallible> {
        Ok(Vec::new())
    }

    fn kept(
        &mut self,
        _url: &PullRequestRef,
        _sha: &Sha,
        _verdict: &Verdict,
    ) -> Result<bool, Infallible> {
        Ok(false)
    }

    fn on_base(
        &mut self,
        _url: &PullRequestRef,
        _verdict: &Verdict,
    ) -> Result<bool, Infallible> {
        Ok(self.moved)
    }

    fn reads_on(
        &mut self,
        _url: &PullRequestRef,
        before: &Verdict,
        _after: &Verdict,
    ) -> Result<bool, Infallible> {
        Ok(!(self.moved && before.sha.as_ref().map(Sha::as_str) == Some(FIRST)))
    }

    fn hold(&mut self, _held: bool) {}

    fn expect(&mut self, _urls: &[&PullRequestRef]) {}

    fn told(&mut self, _: &PullRequestRef, _: &Tips, _: Duration) {}
}

/// An approve counts on the base it was read on; a `changes` stands whatever the base. Break: leave `on_base` out of
/// `Turns::ballots`, or ask it of each verdict.
#[test]
fn an_approve_given_on_another_base_does_not_count_and_a_changes_does() {
    let mut case = Case::new();
    case.review("developer", HEAD, Decision::Approve);
    case.review("security-auditor", HEAD, Decision::Changes);
    let task = case.task();
    let roles = |ballots: Ballots<'_>| {
        ballots
            .everyones()
            .map(|(_, v)| v.role.clone())
            .collect::<Vec<_>>()
    };
    let mut carry = NoCarry;
    let Ok(all) =
        task.turns(&mut carry)
            .ballots(&subject(URL), Some(&commit_id(HEAD)), None);
    assert_eq!(roles(all), ["developer", "security-auditor"]);
    let mut carry = OtherBase { moved: false };
    let Ok(left) =
        task.turns(&mut carry)
            .ballots(&subject(URL), Some(&commit_id(HEAD)), None);
    assert_eq!(roles(left), ["security-auditor"]);
}

/// A since-read's approve rests on the whole read it goes on from, each step on a base that holds the last one's; a
/// `changes` stands whatever they were. Break: leave `reads_on` out of `Turns::ballots`, ask it of the last step alone,
/// or keep the steps past a whole read.
#[test]
fn an_approve_since_a_verdict_on_another_base_does_not_count_until_the_whole_is_read() {
    let standing = |case: &Case| {
        let mut carry = OtherBase { moved: true };
        let task = case.task();
        let Ok(ballots) =
            task.turns(&mut carry)
                .ballots(&subject(URL), Some(&commit_id(SECOND)), None);
        ballots
            .everyones()
            .map(|(_, v)| v.decision)
            .collect::<Vec<_>>()
    };
    let mut case = Case::since();
    case.typed("peer", SECOND, Decision::Approve, Some((FIRST, 1)));
    assert_eq!(standing(&case), []);
    case.typed("peer", SECOND, Decision::Approve, Some((SECOND, 1)));
    assert_eq!(
        standing(&case),
        [],
        "the step before the last one left the base"
    );
    case.typed("peer", SECOND, Decision::Changes, Some((SECOND, 1)));
    assert_eq!(standing(&case), [Decision::Changes]);
    case.typed("peer", SECOND, Decision::Approve, None);
    case.typed("peer", SECOND, Decision::Approve, Some((SECOND, 1)));
    assert_eq!(standing(&case), [Decision::Approve]);
}

/// A pull request's thread holds its own verdicts in the order written, whatever stands between them and even from
/// before its link; one nobody linked or wrote on has none.
#[test]
fn a_thread_holds_the_entries_of_its_own_pull_request() {
    const OTHER: &str = "https://github.com/ada/company/pull/10";
    let mut case = Case::new();
    case.verdict("peer", Decision::Changes, On::pr(OLD, &[]));
    case.verdict("architect", Decision::Approve, On::of(OTHER, OLD, &[]));
    case.verdict("team-lead", Decision::Approve, On::pr(HEAD, &[]));
    case.link("architect", OTHER);
    case.verdict(
        "security-auditor",
        Decision::Approve,
        On::of(OTHER, HEAD, &[]),
    );
    case.verdict("peer", Decision::Approve, On::pr(HEAD, &[]));
    let task = case.task();
    let writers = |on: &str| -> Vec<&str> {
        task.thread(&subject(on))
            .iter()
            .map(|entry| entry.event.session.as_str())
            .collect()
    };
    assert_eq!(
        writers(URL),
        ["local_peer", "local_team-lead", "local_peer"]
    );
    assert_eq!(
        writers(OTHER),
        ["local_architect", "local_security-auditor"]
    );
    assert!(writers("https://github.com/ada/company/pull/11").is_empty());
}

/// Breaks: keep the votes of a member in a role under one key, and its self-review takes the place of its review; or go by
/// who gave a verdict in place of the act that speaks in it, and the author's review is none, or its finding is its own
/// to end.
#[test]
fn an_authors_review_apart_from_its_work_counts_as_a_peers() {
    let mut case = Case::new();
    let author = id("developer");
    let gives = |case: &mut Case, act, decision, findings| {
        let given = Verdict {
            act: Some(act),
            findings,
            ..On::pr(HEAD, &[&["developer"]]).ballot("developer", decision)
        };
        case.by("developer", given);
    };
    let severe = Tags {
        severity: Some(Severity::High),
        ..found()
    };
    gives(
        &mut case,
        VerdictAct::Review,
        Decision::Changes,
        vec![severe],
    );
    gives(&mut case, VerdictAct::Work, Decision::Approve, Vec::new());
    let (pr, role) = (pull(URL), "developer".into());
    let head = commit_id(HEAD);
    let stands = |case: &Case| {
        let task = case.task();
        let mut carry = NoCarry;
        let mut turns = task.turns(&mut carry);
        let Ok(reviews) = turns.reviews(&pr, Some(&head));
        let Ok(own) = turns.own(&pr, Some(&head));
        let review = reviews.get("developer").map(|given| given.decision);
        (review, own.map(|given| given.decision))
    };
    assert_eq!(
        stands(&case),
        (Some(Decision::Changes), Some(Decision::Approve))
    );
    let task = case.task();
    assert_eq!(task.faults_to_answer(&pr).len(), 1, "its author answers it");
    assert!(task.prior(&pr, Voice::work(&author), &role).is_empty());
    assert_eq!(task.prior(&pr, Voice::review(&author), &role).len(), 1);
    let asking = task.asking(&pr, &role);
    let asking: Vec<&str> = asking.iter().map(|one| one.member).collect();
    assert_eq!(asking, [author.as_str()]);

    gives(&mut case, VerdictAct::Review, Decision::Approve, Vec::new());
    assert_eq!(
        stands(&case),
        (Some(Decision::Approve), Some(Decision::Approve))
    );
    let mut alone = Case::new();
    gives(&mut alone, VerdictAct::Work, Decision::Approve, Vec::new());
    assert_eq!(
        stands(&alone),
        (None, Some(Decision::Approve)),
        "a self-review is no review"
    );
}

/// Break: take the approve of a reviewer for its self-review once it is the author, and nobody waits for the author's own word.
#[test]
fn a_reviewer_that_becomes_the_author_has_yet_to_review_itself() {
    let mut case = Case::new();
    let approve = |key: &str, case: &mut Case| {
        let given =
            On::pr(HEAD, &[&["developer"]]).ballot("developer", Decision::Approve);
        case.by(key, given);
    };
    let own = |case: &Case| {
        let task = case.task();
        let mut carry = NoCarry;
        let Ok(own) = task
            .turns(&mut carry)
            .own(&pull(URL), Some(&commit_id(HEAD)));
        own.map(|given| given.decision)
    };
    approve("developer", &mut case);
    approve("peer", &mut case);
    assert_eq!(own(&case), Some(Decision::Approve));
    case.link("peer", URL);
    assert_eq!(own(&case), None);
    approve("peer", &mut case);
    assert_eq!(own(&case), Some(Decision::Approve));
}

/// A role's word is read from its reviews alone.
#[test]
fn a_role_s_word_is_read_from_its_reviews_alone() {
    let says = |role: &str, checks: &[&str]| Verdict {
        checks: checks.iter().map(|one| (*one).to_owned()).collect(),
        ..On::pr(HEAD, DEVELOPER_AND_AUDITOR).ballot(role, Decision::Approve)
    };
    let mut case = Case::new();
    case.by("peer", says("security-auditor", &["read"]));
    case.by("developer", says("security-auditor", &["tried"]));
    case.by("developer", says("developer", &["read"]));
    let task = case.task();
    assert_eq!(task.self_reviewer(&pull(URL)), Some("local_developer"));
    let Ok(said) =
        task.turns(&mut NoCarry)
            .said(&pull(URL), Some(&commit_id(HEAD)), iter::empty());
    assert!(said.holds("security-auditor", "read"));
    assert!(!said.holds("security-auditor", "tried"));
    assert!(!said.holds("developer", "read"));
}

/// A lead that wrote the change says its own word on it, which judges nothing.
#[test]
fn the_lead_that_wrote_a_change_is_none_that_judged_it() {
    let mut case = Case::staffed(&[
        ("developer", "developer", ""),
        ("security-auditor", "security-auditor", ""),
    ]);
    let on = || On::pr(HEAD, &[&[TEAM_LEAD]]);
    case.verdict_as("developer", TEAM_LEAD, Decision::Approve, on());
    case.verdict_as("other-lead", TEAM_LEAD, Decision::Approve, on());
    let task = case.task();
    let mut carry = NoCarry;
    let Ok(leads) = task.turns(&mut carry).by(&ByThread).leads(&pull(URL));
    assert_eq!(leads, ["local_other-lead"]);
}
