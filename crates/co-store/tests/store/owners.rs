//! Whose move a task waits on: at intake, at triage after its PR merged, at planning, at execution with no PR, and with
//! a PR that waits on the manager alone.

use std::collections::{
    BTreeMap,
    BTreeSet,
};

use co_core::{
    Blocker,
    Body,
    Created,
    Decision,
    Dispatched,
    Event,
    Group,
    Limit,
    MANAGER,
    Never,
    PrLinked,
    PrOutside,
    PrSettled,
    PrState,
    PullRequestRef,
    Resolved,
    RouteName,
    Routed,
    StaffLimits,
    Standing,
    StepTaken,
    Verdict,
    company::{
        OWNER,
        OWNER_WORD,
    },
};
use co_fixtures::{
    Suite,
    github::{
        ALL_METHODS,
        Batch,
        FakeGitHub,
    },
    member_name,
    staff::{
        hired,
        rest,
    },
    tasks::{
        assigned,
        commit_id,
        pull,
        subject,
    },
};
use co_github::{
    Carries,
    Carry,
    Known,
    MergeMethods,
    MergeStatus,
    ReviewDecision,
};
use co_store::{
    Comes,
    Does,
    Mover,
    Plan,
    Row,
    called::called,
    log::LogRow as _,
    raised::{
        Raised,
        RaisedId,
        Stands,
        TaskQuestions,
    },
    roster::{
        Change,
        Roster,
    },
    task::{
        ByThread,
        MergeState,
        Merger,
        Merges,
        Moves,
        NoCarry,
        Owners,
        Step,
        Task,
    },
};
use indexmap::IndexMap;

const REPO: &str = "ada/company";
const URL: &str = "https://github.com/ada/company/pull/9";
const HEAD: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const AT: &str = "2026-12-03T21:50:00+00:00";
const LEAD: &str = "local_lead";
const ARCH: &str = "local_arch";
const AUDIT: &str = "local_audit";
const DEV: &str = "local_dev";
const MGR: &str = "local_mgr";

/// The PR `URL` numbered `number` instead.
fn pr(number: u32) -> String {
    URL.replace("/pull/9", &format!("/pull/{number}"))
}

fn groups(names: &[&[&str]]) -> Vec<Group> {
    names
        .iter()
        .map(|g| g.iter().map(|n| (*n).to_owned()).collect())
        .collect()
}

/// The auditor's and the team lead's groups, as the developer's self-review records them.
fn required() -> Vec<Group> {
    groups(&[&["security-auditor"], &["team-lead"]])
}

/// `role`'s verdict on `url` at HEAD, with nothing else recorded.
fn verdict(url: &str, role: &str, decision: Decision) -> Verdict {
    Verdict {
        subject: subject(url).into(),
        sha: Some(commit_id(HEAD)),
        role: role.into(),
        decision,
        checks: Vec::new(),
        note: String::new(),
        required: Default::default(),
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

fn steps(steps: &[Step]) -> Vec<(&'static str, Body)> {
    steps
        .iter()
        .map(|step| {
            let taken = StepTaken {
                step: step.name().to_owned(),
                note: String::new(),
            };
            (MGR, taken.into())
        })
        .collect()
}

fn linked(url: &str, author: &str) -> Body {
    PrLinked {
        url: pull(url).into(),
        author: author.to_owned(),
    }
    .into()
}

/// PR 9 linked by the developer, self-reviewed at HEAD, then approved by each (member, position).
fn reviewed(roles: &[(&'static str, &str)]) -> Vec<(&'static str, Body)> {
    let own = Verdict {
        required: required().into(),
        ..verdict(URL, "developer", Decision::Approve)
    };
    let mut bodies = vec![(DEV, linked(URL, "")), (DEV, own.into())];
    bodies.extend(
        roles.iter().map(|(member, role)| {
            (*member, verdict(URL, role, Decision::Approve).into())
        }),
    );
    bodies
}

/// A task staffed with a team lead, an architect, an auditor and a developer, then `bodies`.
fn task(bodies: impl IntoIterator<Item = (&'static str, Body)>) -> Task {
    let created = Created {
        title: "T-0196".into(),
        repos: vec![REPO.into()],
        differs: None,
    };
    let mut head = vec![(MGR, Body::from(created))];
    for (role, member, name) in [
        ("team-lead", LEAD, "lead-1"),
        ("architect", ARCH, "arch-1"),
        ("security-auditor", AUDIT, "aud-1"),
        ("developer", DEV, "dev-3"),
    ] {
        head.push((MGR, assigned(role, member, name)));
    }
    let events = head
        .into_iter()
        .chain(bodies)
        .map(|(session, body)| Event {
            at: AT.parse().expect("a moment"),
            session: session.into(),
            body,
        })
        .collect();
    Task::fold("T-0196", events).expect("a task")
}

/// The gate's and GitHub's answers: who merges, and the merge state of every PR.
struct AtMerge {
    owner: fn(&PullRequestRef, Option<&MergeState>) -> Merger,
    state: Option<MergeState>,
    /// Whose move each request was judged to be.
    mover: Option<Mover>,
}

impl AtMerge {
    fn by(owner: fn(&PullRequestRef, Option<&MergeState>) -> Merger) -> AtMerge {
        AtMerge {
            owner,
            state: None,
            mover: None,
        }
    }

    fn lead() -> AtMerge {
        AtMerge::by(|_, _| Merger::TeamLead)
    }

    fn owner() -> AtMerge {
        AtMerge::by(|_, _| Merger::Owner)
    }

    fn at(self, state: MergeState) -> AtMerge {
        AtMerge {
            state: Some(state),
            ..self
        }
    }
}

impl Merges for AtMerge {
    fn owner(&self, url: &PullRequestRef, state: Option<&MergeState>) -> Option<Merger> {
        Some((self.owner)(url, state))
    }

    fn state(&self, _: &PullRequestRef) -> Option<MergeState> {
        self.state.clone()
    }

    fn mover(&self, _: &PullRequestRef) -> Option<Mover> {
        self.mover.clone()
    }
}

fn state(status: MergeStatus, decision: Option<ReviewDecision>) -> MergeState {
    MergeState {
        status,
        decision,
        rebaseable: true,
        state: PrState::Open,
        stacked_on: None,
        base: "main".to_owned(),
        default_branch: "main".to_owned(),
        by_itself: false,
        landed: None,
        vetoers: Vec::new(),
        methods: ALL_METHODS,
    }
}

/// What the task's owners read besides its events.
struct Around {
    gone: BTreeSet<String>,
    rows: Vec<Row>,
    merges: AtMerge,
    questions: TaskQuestions,
}

impl Around {
    fn new() -> Around {
        Around {
            gone: BTreeSet::new(),
            rows: Vec::new(),
            merges: AtMerge::lead(),
            questions: TaskQuestions::default(),
        }
    }

    /// Nobody gone, and `merges` answering for the gate and GitHub.
    fn merging(merges: AtMerge) -> Around {
        Around {
            merges,
            ..Around::new()
        }
    }

    fn owners(&self, task: &Task) -> Owners {
        self.owners_by(task, &mut NoCarry)
    }

    /// The task's owners, with `carry` telling which earlier verdicts count.
    fn owners_by(&self, task: &Task, carry: &mut impl Carries) -> Owners {
        let mut roster = Roster::default();
        roster.fired = self.gone.clone();
        let moves = Moves {
            gone: &roster.gone(&StaffLimits::default()),
            rows: &self.rows,
            merges: &self.merges,
            questions: &self.questions,
            now: AT.parse().expect("a moment"),
        };
        task.turns(carry).by(&ByThread).next_owners(&moves)
    }
}

/// What a test expects of a task's owners.
trait Expected {
    /// They name `by` and rest as `held`, in any order, as two owners compare.
    fn is(&self, by: &[(&str, &str)], held: &str);
}

impl Expected for Owners {
    #[track_caller]
    fn is(&self, by: &[(&str, &str)], held: &str) {
        let by: IndexMap<String, String> = by
            .iter()
            .map(|(m, w)| ((*m).to_owned(), (*w).to_owned()))
            .collect();
        assert_eq!((&self.by, self.held.as_str()), (&by, held));
    }
}

fn approved(more: impl IntoIterator<Item = (&'static str, Body)>) -> Task {
    let mut bodies = steps(&[Step::Execution]);
    bodies.extend(reviewed(&[
        (AUDIT, "security-auditor"),
        (LEAD, "team-lead"),
        (MGR, "manager"),
    ]));
    bodies.extend(more);
    task(bodies)
}

#[test]
fn intake_is_the_managers_to_route() {
    Around::new().owners(&task([])).is(&[(MGR, "route it")], "");
}

fn routed(agree: &[&str]) -> Vec<(&'static str, Body)> {
    let mut bodies = steps(&[Step::Triage]);
    let routed = Routed {
        route: if agree.is_empty() {
            RouteName::Direct
        } else {
            RouteName::Discovery
        },
        answers: IndexMap::new(),
        agree: agree.iter().map(|a| (*a).to_owned()).collect(),
        note: String::new(),
    };
    bodies.push((MGR, routed.into()));
    bodies
}

#[test]
fn triage_waits_on_each_member_whose_route_agreement_is_missing() {
    let routed = routed(&["architect", "security-auditor"]);
    Around::new()
        .owners(&task(routed.clone()))
        .is(&[(ARCH, "agree the route"), (AUDIT, "agree the route")], "");
    let agreed = Verdict {
        sha: None,
        ..verdict("route", "architect", Decision::Approve)
    };
    let mut bodies = routed;
    bodies.push((ARCH, agreed.into()));
    Around::new()
        .owners(&task(bodies))
        .is(&[(AUDIT, "agree the route")], "");
}

/// A routed task waits for its next step, not for a second route. Break: ask for the route whatever the task holds.
#[test]
fn triage_with_every_agreement_in_is_the_managers_to_move_on() {
    Around::new()
        .owners(&task(routed(&[])))
        .is(&[(MGR, "move triage on")], "");
    let unrouted = task(steps(&[Step::Triage]));
    Around::new().owners(&unrouted).is(&[(MGR, "route it")], "");
}

#[test]
fn planning_is_the_team_leads() {
    let mut bodies = steps(&[
        Step::Triage,
        Step::Discovery,
        Step::Clarification,
        Step::Planning,
    ]);
    let dispatched = Dispatched {
        subject: "https://github.com/acme-labs/browser-tests".into(),
        entry: String::new(),
        window: String::new(),
    };
    bodies.push((MGR, dispatched.into()));
    Around::new()
        .owners(&task(bodies))
        .is(&[(LEAD, "move planning on")], "");
}

#[test]
fn discovery_and_knowledge_are_the_team_leads() {
    for step in [Step::Discovery, Step::Knowledge] {
        Around::new()
            .owners(&task(steps(&[step])))
            .is(&[(LEAD, &format!("move {step} on"))], "");
    }
}

#[test]
fn a_step_of_a_task_with_no_team_lead_falls_to_the_managers() {
    let around = Around {
        gone: BTreeSet::from([LEAD.to_owned()]),
        ..Around::new()
    };
    around
        .owners(&task(steps(&[Step::Planning])))
        .is(&[(MGR, "move planning on")], "");
}

fn merged() -> Vec<(&'static str, Body)> {
    let settled = PrSettled {
        url: pull(URL).into(),
        state: PrState::Merged,
    };
    vec![(MGR, settled.into())]
}

#[test]
fn execution_with_no_open_pr_is_the_team_leads() {
    let task_ = task(steps(&[Step::Triage, Step::Execution]));
    Around::new()
        .owners(&task_)
        .is(&[(LEAD, "name the next PR or step on")], "");
    let merged = task(
        steps(&[Step::Execution])
            .into_iter()
            .chain(reviewed(&[]))
            .chain(merged()),
    );
    Around::new()
        .owners(&merged)
        .is(&[(LEAD, "name the next PR or step on")], "");
}

#[test]
fn a_standing_task_with_nothing_open_rests() {
    let standing = (MGR, Body::from(Standing {}));
    let bodies = steps(&[Step::Execution])
        .into_iter()
        .chain([standing])
        .chain(reviewed(&[]))
        .chain(merged());
    let merged = task(bodies);
    Around::new()
        .owners(&merged)
        .is(&[], "standing: waits on the next alert");
    let around = Around {
        rows: Plan::from(
            "| task | owner | state |\n|---|---|---|\n| B. Applies | rel-1 | open |",
        )
        .open_rows(),
        ..Around::new()
    };
    around
        .owners(&merged)
        .is(&[(LEAD, "close or move on plan rows B (rel-1)")], "");
}

#[test]
fn a_standing_task_with_an_idle_open_pr_names_its_author() {
    let bodies = steps(&[Step::Execution])
        .into_iter()
        .chain([(MGR, Standing {}.into()), (DEV, linked(URL, ""))]);
    Around::new()
        .owners(&task(bodies))
        .is(&[(DEV, &format!("{URL}: review it yourself first"))], "");
}

#[test]
fn execution_held_by_open_plan_rows_names_each_row_to_the_team_lead() {
    let merged = task(
        steps(&[Step::Execution])
            .into_iter()
            .chain(reviewed(&[]))
            .chain(merged()),
    );
    let plan = "| task | owner | state |\n|---|---|---|\n| B. Applies | rel-1 | open |\n| C. Check | rel-1 |  |";
    let around = Around {
        rows: Plan::from(plan).open_rows(),
        ..Around::new()
    };
    around.owners(&merged).is(
        &[(LEAD, "close or move on plan rows B (rel-1); C (rel-1)")],
        "",
    );
}

#[test]
fn an_open_pr_is_its_turns() {
    let linked_ = task(
        steps(&[Step::Execution])
            .into_iter()
            .chain([(DEV, linked(URL, ""))]),
    );
    Around::new()
        .owners(&linked_)
        .is(&[(DEV, &format!("{URL}: review it yourself first"))], "");
    let reviewed_ = task(steps(&[Step::Execution]).into_iter().chain(reviewed(&[])));
    let why = format!("{URL}: your verdict (security-auditor, team-lead missing)");
    Around::new().owners(&reviewed_).is(&[(AUDIT, &why)], "");
}

/// Breaks: name by the thread alone who moves next, though the judge found a conflict, a hold or a merge; or name somebody
/// where nobody can act.
#[test]
fn a_judged_pr_is_its_movers_whatever_its_thread_says() {
    let open = approved([]);
    let owners = |mover: Mover| {
        let merges = AtMerge {
            mover: Some(mover),
            ..AtMerge::lead()
        };
        Around::merging(merges).owners(&open)
    };
    for (mover, who, why) in [
        (
            Mover::Author(Does::Solve),
            DEV,
            "take in the branch it goes into, with which it conflicts",
        ),
        (Mover::Author(Does::HandIn), DEV, "hand it in"),
        (Mover::Lead, LEAD, "decide the round of reviews"),
        (
            Mover::Reviewers(groups(&[&["security-auditor"]])),
            AUDIT,
            "your verdict (security-auditor missing)",
        ),
        (Mover::Merger, LEAD, "your merge, by hand"),
        (Mover::Manager, MGR, "your merge"),
    ] {
        owners(mover).is(&[(who, &format!("{URL}: {why}"))], "");
    }
    for (mover, rests) in [
        (Mover::Holder, "is held"),
        (Mover::Nobody(Comes::Checks), "waits for its checks"),
        (Mover::Nobody(Comes::Merge), "merges by itself"),
    ] {
        owners(mover).is(&[], &format!("{URL} {rests}"));
    }
}

/// With no developer bound to a PR's author, its turn names the author.
#[test]
fn an_author_whose_reviewers_hold_no_task_seat_is_told_to_ask_them() {
    let own = Verdict {
        required: groups(&[&["code-owner"], &["team-lead"]]).into(),
        ..verdict(URL, "developer", Decision::Approve)
    };
    let bodies = steps(&[Step::Execution])
        .into_iter()
        .chain([(DEV, linked(URL, "")), (DEV, own.into())]);
    let why = format!("{URL}: ask code-owner, team-lead for a verdict");
    Around::new().owners(&task(bodies)).is(&[(DEV, &why)], "");
}

#[test]
fn a_pr_waiting_on_its_author_keeps_its_owner_beside_one_waiting_on_the_owner() {
    let other = pr(10);
    let bodies = steps(&[Step::Execution])
        .into_iter()
        .chain(reviewed(&[
            (AUDIT, "security-auditor"),
            (LEAD, "team-lead"),
            (MGR, "manager"),
        ]))
        .chain([(DEV, linked(&other, ""))]);
    let around = Around {
        merges: AtMerge::by(|pr, _| {
            if *pr == pull(URL) {
                Merger::Owner
            } else {
                Merger::TeamLead
            }
        }),
        ..Around::new()
    };
    around
        .owners(&task(bodies))
        .is(&[(DEV, &format!("{other}: review it yourself first"))], "");
}

#[test]
fn a_member_whose_position_is_not_required_objects_with_no_position_missing() {
    let objected = (
        ARCH,
        Body::from(verdict(URL, "architect", Decision::Changes)),
    );
    let mut approvals = reviewed(&[
        (AUDIT, "security-auditor"),
        (LEAD, "team-lead"),
        (MGR, "manager"),
    ]);
    let own = approvals.remove(1);
    approvals.remove(0);
    let bodies = steps(&[Step::Execution])
        .into_iter()
        .chain([(DEV, linked(URL, "")), own, objected])
        .chain(approvals);
    // The lead approved over it: the architect approves or escalates.
    Around::new()
        .owners(&task(bodies))
        .is(&[(ARCH, &format!("{URL}: your verdict"))], "");
}

/// The line that asks the team lead to decide a round on the architect's changes.
fn decide() -> String {
    format!(
        "{URL}: decide the round on the {} changes: keep it with `changes`, or approve again to hand it back to its \
         objector",
        called("architect")
    )
}

#[test]
fn a_changes_after_the_leads_approve_is_the_leads_round_to_decide() {
    let task_ = approved([(ARCH, verdict(URL, "architect", Decision::Changes).into())]);
    Around::new().owners(&task_).is(&[(LEAD, &decide())], "");
}

/// Two members object, on either side of the lead's approve. Break: give every name the turn holds the
/// decide line.
#[test]
fn an_objector_the_lead_approved_over_answers_while_the_lead_decides_a_newer_one() {
    let own = reviewed(&[]).remove(1);
    let bodies = steps(&[Step::Execution]).into_iter().chain([
        (DEV, linked(URL, "")),
        own,
        (
            AUDIT,
            verdict(URL, "security-auditor", Decision::Changes).into(),
        ),
        (LEAD, verdict(URL, "team-lead", Decision::Approve).into()),
        (ARCH, verdict(URL, "architect", Decision::Changes).into()),
    ]);
    let answer = format!("{URL}: your verdict");
    Around::new()
        .owners(&task(bodies))
        .is(&[(LEAD, &decide()), (AUDIT, &answer)], "");
}

/// A move only fired members held falls to the managers, who staff it again; it is never a task
/// nobody owns.
#[test]
fn a_fired_reviewers_verdict_falls_to_the_managers() {
    let around = Around {
        gone: BTreeSet::from([AUDIT.to_owned()]),
        ..Around::new()
    };
    let owners = around.owners(&task(
        steps(&[Step::Execution]).into_iter().chain(reviewed(&[])),
    ));
    assert!(!owners.by.contains_key(AUDIT), "{owners:?}");
    assert_eq!(owners.by.keys().collect::<Vec<_>>(), [MGR], "{owners:?}");
    assert!(
        owners.by[MGR].starts_with(&format!("{URL}: your verdict")),
        "{owners:?}"
    );
}

#[test]
fn a_blocker_to_a_fired_role_falls_to_the_managers() {
    let around = Around {
        gone: BTreeSet::from([ARCH.to_owned()]),
        ..Around::new()
    };
    let open = [(DEV, blocker("B1", "developer", "which store?", "architect"))];
    around
        .owners(&task(steps(&[Step::Execution]).into_iter().chain(open)))
        .is(&[(MGR, "answer blocker B1")], "");
}

/// A PR that recorded `manager` as a group rings no manager: no merge takes that approve. Break: keep recorded manager groups in `Task::required_at`, and the manager is rung.
#[test]
fn a_pr_that_recorded_a_manager_group_is_its_leads_merge() {
    let own = Verdict {
        required: groups(&[&["security-auditor"], &["team-lead"], &[MANAGER]]).into(),
        ..verdict(URL, "developer", Decision::Approve)
    };
    let bodies = steps(&[Step::Execution]).into_iter().chain([
        (DEV, linked(URL, "")),
        (DEV, own.into()),
        (
            AUDIT,
            verdict(URL, "security-auditor", Decision::Approve).into(),
        ),
        (LEAD, verdict(URL, "team-lead", Decision::Approve).into()),
    ]);
    Around::new()
        .owners(&task(bodies))
        .is(&[(LEAD, &format!("{URL}: your merge"))], "");
}

#[test]
fn a_pr_at_merge_is_its_leads_unless_the_owner_merges_it() {
    let task_ = approved([]);
    Around::new()
        .owners(&task_)
        .is(&[(LEAD, &format!("{URL}: your merge"))], "");
    let owned = Around {
        merges: AtMerge::owner(),
        ..Around::new()
    };
    owned
        .owners(&task_)
        .is(&[], &format!("{URL} waits on {OWNER}'s merge"));
}

/// Break: give the managers a move on it, and they are rung for an approve that lets nothing merge.
#[test]
fn an_approve_that_names_a_covering_decision_leaves_the_merge_with_the_owner() {
    let covered = Verdict {
        checks: vec!["covers:P-0003".into()],
        ..verdict(URL, "security-auditor", Decision::Approve)
    };
    let owned = Around {
        merges: AtMerge::owner(),
        ..Around::new()
    };
    let bodies = steps(&[Step::Execution])
        .into_iter()
        .chain(reviewed(&[
            (AUDIT, "security-auditor"),
            (LEAD, "team-lead"),
        ]))
        .chain([(AUDIT, covered.into())]);
    owned
        .owners(&task(bodies))
        .is(&[], &format!("{URL} waits on {OWNER}'s merge"));
}

#[test]
fn an_approved_pr_that_conflicts_or_is_behind_is_its_authors_to_merge_its_base() {
    for status in [MergeStatus::Dirty, MergeStatus::Behind] {
        let around = Around::merging(AtMerge::owner().at(MergeState {
            base: "trunk".to_owned(),
            default_branch: "trunk".to_owned(),
            ..state(status, Some(ReviewDecision::Approved))
        }));
        around
            .owners(&approved([]))
            .is(&[(DEV, &format!("{URL}: merge trunk"))], "");
    }
}

#[test]
fn an_approved_draft_sends_its_author_to_its_last_comment() {
    let around = Around::merging(
        AtMerge::owner().at(state(MergeStatus::Draft, Some(ReviewDecision::Approved))),
    );
    let rests = format!("{URL}: on hold or unfinished: read its last comment first");
    around.owners(&approved([])).is(&[(DEV, &rests)], "");
}

#[test]
fn an_approved_pr_a_person_asked_to_change_is_its_authors() {
    let around = Around::merging(AtMerge::lead().at(state(
        MergeStatus::Blocked,
        Some(ReviewDecision::ChangesRequested),
    )));
    let answer = format!("{URL}: answer the changes requested on GitHub");
    around.owners(&approved([])).is(&[(DEV, &answer)], "");
}

/// A repository without review rules has no decision. Break: go by GitHub's decision alone, and the lead reads that the
/// merge is theirs.
#[test]
fn an_approved_pr_that_a_plain_review_asks_to_change_is_its_authors() {
    let vetoed = MergeState {
        vetoers: vec!["grace".to_owned()],
        ..state(MergeStatus::Clean, None)
    };
    let answer = format!("{URL}: answer the changes requested on GitHub");
    Around::merging(AtMerge::lead().at(vetoed))
        .owners(&approved([]))
        .is(&[(DEV, &answer)], "");
}

/// A PR GitHub holds for a review waits on the owner, whose own PR waits on a grant. The merge owner judges the merge
/// state it is handed. Break: ask the merge owner with no state, or keep the REVIEW_REQUIRED rest in the merge stop.
#[test]
fn an_approved_pr_github_holds_for_an_approval_rests_on_the_owner_unless_a_word_covers_it()
 {
    let blocked = state(MergeStatus::Blocked, Some(ReviewDecision::ReviewRequired));
    let uncovered = AtMerge::by(|_, state| match state {
        Some(state)
            if state.status == MergeStatus::Blocked
                && state.decision == Some(ReviewDecision::ReviewRequired) =>
        {
            Merger::Owner
        }
        _ => Merger::TeamLead,
    });
    let around = Around::merging(uncovered.at(blocked.clone()));
    around
        .owners(&approved([]))
        .is(&[], &format!("{URL} waits on {OWNER}'s merge"));
    let around = Around::merging(AtMerge::lead().at(blocked));
    around
        .owners(&approved([]))
        .is(&[(LEAD, &format!("{URL}: your merge"))], "");
}

/// The owner's own PR under a window: only the window owners' `--admin` merge reads it, so a ring to its lead is
/// one it cannot act on. Break: drop the manager arm of the PR owners.
#[test]
fn the_owners_own_pr_only_a_window_covers_is_the_managers_merge() {
    let around = Around::merging(AtMerge::by(|_, _| Merger::Manager).at(state(
        MergeStatus::Blocked,
        Some(ReviewDecision::ReviewRequired),
    )));
    let merge = format!("{URL}: your merge, under {OWNER}'s window");
    around.owners(&approved([])).is(&[(MGR, &merge)], "");
}

/// A stacked PR's base is another PR's branch, which needs no review, so GitHub says CLEAN; merged then, it would land
/// in that branch. Break: drop the `stacked_on` case in the merge stop.
#[test]
fn a_pr_stacked_on_an_open_pr_rests_on_it_however_its_own_base_reads() {
    let base = pr(7);
    let stacked = MergeState {
        stacked_on: Some(base.parse().expect("a PR link")),
        base: "next".to_owned(),
        default_branch: "main".to_owned(),
        by_itself: false,
        ..state(MergeStatus::Clean, None)
    };
    for merges in [AtMerge::lead(), AtMerge::owner()] {
        let around = Around::merging(merges.at(stacked.clone()));
        let rests = format!("{URL} waits on {base}, its base, to merge first");
        around.owners(&approved([])).is(&[], &rests);
    }
    let around = Around::merging(AtMerge::lead().at(state(MergeStatus::Clean, None)));
    around
        .owners(&approved([]))
        .is(&[(LEAD, &format!("{URL}: your merge"))], "");
}

/// Break: judge the stacked one alone, and its lead is rung for a merge that is refused.
#[test]
fn an_approved_pr_into_another_branch_than_the_default_one_is_its_authors() {
    let around = Around::merging(AtMerge::lead().at(MergeState {
        base: "next".to_owned(),
        default_branch: "trunk".to_owned(),
        ..state(MergeStatus::Clean, None)
    }));
    let retarget = format!("{URL}: set its base to trunk");
    around.owners(&approved([])).is(&[(DEV, &retarget)], "");
}

#[test]
fn an_approved_pr_github_cannot_rebase_is_its_authors_only_where_the_repo_rebases_alone()
{
    let unrebaseable = |methods| MergeState {
        base: "trunk".to_owned(),
        default_branch: "trunk".to_owned(),
        rebaseable: false,
        methods,
        ..state(MergeStatus::Clean, Some(ReviewDecision::Approved))
    };
    let with_squash = MergeMethods {
        merge: false,
        ..ALL_METHODS
    };
    let rebase_alone = MergeMethods {
        squash: false,
        ..with_squash
    };
    let around = Around::merging(AtMerge::lead().at(unrebaseable(rebase_alone)));
    let again = format!(
        "{URL}: open it again from trunk with its own commits: GitHub cannot rebase it"
    );
    around.owners(&approved([])).is(&[(DEV, &again)], "");
    for methods in [ALL_METHODS, with_squash] {
        Around::merging(AtMerge::lead().at(unrebaseable(methods)))
            .owners(&approved([]))
            .is(&[(LEAD, &format!("{URL}: your merge"))], "");
    }
}

#[test]
fn an_approved_pr_github_gives_no_state_for_stays_the_merge_owners() {
    let unknown = MergeState {
        rebaseable: false,
        ..state(MergeStatus::Unknown, Some(ReviewDecision::Approved))
    };
    for merges in [
        AtMerge::lead(),
        AtMerge::lead().at(state(MergeStatus::Unknown, None)),
        AtMerge::lead().at(unknown),
    ] {
        Around::merging(merges)
            .owners(&approved([]))
            .is(&[(LEAD, &format!("{URL}: your merge"))], "");
    }
}

#[test]
fn an_outside_authors_pr_rests_on_its_author_once_reviewed() {
    let linked_ = || {
        steps(&[Step::Execution])
            .into_iter()
            .chain([(DEV, linked(URL, "outsider"))])
    };
    Around::new().owners(&task(linked_())).is(
        &[(DEV, &format!("{URL}: ask its reviewers for a verdict"))],
        "",
    );
    let back = Verdict {
        required: required().into(),
        ..verdict(URL, "team-lead", Decision::Changes)
    };
    let audit = Verdict {
        required: required().into(),
        ..verdict(URL, "security-auditor", Decision::Approve)
    };
    let bodies = linked_().chain([(LEAD, back.into()), (AUDIT, audit.into())]);
    Around::new()
        .owners(&task(bodies))
        .is(&[], &format!("{URL} waits on its outside author"));
}

/// An author pushes once every seat has answered the head. Break: hand the lead's changes to the author before
/// the silent seats in the turn, and the author is rung while the auditor has not read it.
#[test]
fn the_team_leads_changes_wait_for_every_seat_at_the_head() {
    let own = Verdict {
        required: required().into(),
        ..verdict(URL, "developer", Decision::Approve)
    };
    let back = Verdict {
        required: required().into(),
        ..verdict(URL, "team-lead", Decision::Changes)
    };
    let linked_ = || {
        steps(&[Step::Execution]).into_iter().chain([
            (DEV, linked(URL, "")),
            (DEV, own.clone().into()),
            (LEAD, back.clone().into()),
        ])
    };
    let why = format!("{URL}: your verdict (security-auditor, team-lead missing)");
    Around::new()
        .owners(&task(linked_()))
        .is(&[(AUDIT, &why)], "");
    let audit = Verdict {
        required: required().into(),
        ..verdict(URL, "security-auditor", Decision::Approve)
    };
    let answered = task(linked_().chain([(AUDIT, audit.into())]));
    Around::new().owners(&answered).is(
        &[(DEV, &format!("{URL}: make the changes that are asked for"))],
        "",
    );
}

/// A review-only task's PRs, by an author outside the company: with every position's approve, the lead is not rung to
/// merge them.
#[test]
fn an_outside_authors_pr_approved_by_every_position_rests_on_its_author() {
    let approvals = [
        (DEV, "developer"),
        (AUDIT, "security-auditor"),
        (LEAD, "team-lead"),
        (MGR, "manager"),
    ];
    let approvals = approvals.map(|(member, role)| {
        let approve = Verdict {
            required: required().into(),
            ..verdict(URL, role, Decision::Approve)
        };
        (member, Body::from(approve))
    });
    let outside = PrOutside {
        url: pull(URL),
        author: "outsider".into(),
    };
    let links = [
        vec![(DEV, linked(URL, "outsider"))],
        vec![(DEV, linked(URL, "")), (MGR, outside.into())],
    ];
    for linked_ in links {
        let task_ = task(
            steps(&[Step::Execution])
                .into_iter()
                .chain(linked_)
                .chain(approvals.clone()),
        );
        Around::new()
            .owners(&task_)
            .is(&[], &format!("{URL} waits on its outside author's merge"));
    }
}

/// Breaks: let a lead who is off decide nothing, or let one who left the staff decide; or leave the right with leads who
/// rest or are off alone, though another one works.
#[test]
fn a_lead_who_is_off_still_decides_and_one_who_left_does_not() {
    let task = task([]);
    let mut roster = Roster::default();
    let deciding = |task: &Task, roster: &Roster, limits: &StaffLimits| {
        let gone = roster.gone(limits);
        [LEAD, MGR, DEV].map(|member| task.decided_by(member, roster, &gone))
    };
    let none = StaffLimits::default();
    assert_eq!(deciding(&task, &roster, &none), [true, false, false]);
    roster.fired.insert(LEAD.to_owned());
    assert_eq!(deciding(&task, &roster, &none), [false, true, false]);

    let staff = [
        hired(AT, LEAD, "lead-1", "team-lead"),
        hired(AT, MGR, "mia", "manager"),
    ];
    let roster: Roster = staff.join("\n").parse().expect("the staff");
    let off = StaffLimits {
        limits: vec![Limit {
            member: member_name("lead-1"),
            never: Never::Anything,
            reason: "a test".into(),
        }],
        ..StaffLimits::default()
    };
    assert_eq!(deciding(&task, &roster, &off), [true, true, false]);
}

/// Breaks: leave what the lead decides to nobody while it rests; or tell a lead at rest what somebody at work has to hear.
#[test]
fn while_a_lead_rests_whoever_is_at_work_decides_and_hears_too() {
    let task = task([]);
    let hired = |session: &str, name: &str, role: &str| hired(AT, session, name, role);
    let staff = [
        hired(LEAD, "lead-1", "team-lead"),
        hired(MGR, "mia", "manager"),
    ];
    let rests = |name: &str| Change::Rest(rest(name, AT)).line().expect("a line");
    let stands = |rests: &[String]| {
        let log = [&staff[..], rests].concat().join("\n");
        let roster: Roster = log.parse().expect("the staff");
        let gone = roster.gone(&StaffLimits::default());
        let decides =
            [LEAD, MGR, DEV].map(|member| task.decided_by(member, &roster, &gone));
        let hears = task.leads_at_work(&gone);
        let hears: Vec<String> = hears.into_iter().map(str::to_owned).collect();
        (decides, hears, task.lead(&gone).map(str::to_owned))
    };
    let one = |member: &str| (vec![member.to_owned()], Some(member.to_owned()));
    let (hears, leads) = one(LEAD);
    assert_eq!(stands(&[]), ([true, false, false], hears, leads));
    let lead = rests("lead-1");
    let both = [lead.clone(), rests("mia")];
    let (hears, leads) = one(MGR);
    assert_eq!(stands(&[lead]), ([true, true, false], hears, leads));
    let (_, hears, leads) = stands(&both);
    assert_eq!((hears, leads), (vec![MANAGER.to_owned()], None));
}

#[test]
fn a_fired_authors_pr_is_the_team_leads() {
    let around = Around {
        gone: BTreeSet::from([DEV.to_owned()]),
        ..Around::new()
    };
    let task_ = task(
        steps(&[Step::Execution])
            .into_iter()
            .chain([(DEV, linked(URL, ""))]),
    );
    around
        .owners(&task_)
        .is(&[(LEAD, &format!("{URL}: review it yourself first"))], "");
}

fn blocker(id: &str, role: &str, what: &str, to: &str) -> Body {
    Blocker {
        id: id.into(),
        role: role.into(),
        what: what.into(),
        to: to.into(),
        options: Vec::new(),
        recommend: String::new(),
        details: None,
    }
    .into()
}

#[test]
fn an_open_blocker_is_its_addressees() {
    let open = [(DEV, blocker("B1", "developer", "which chain?", "team-lead"))];
    Around::new()
        .owners(&task(steps(&[Step::Execution]).into_iter().chain(open)))
        .is(&[(LEAD, "answer blocker B1")], "");
    let resolved = Resolved {
        blocker: "B1".into(),
        decision: "sepolia".into(),
    };
    let bodies = [
        (DEV, blocker("B1", "developer", "?", "team-lead")),
        (LEAD, resolved.into()),
    ];
    let task_ = task(steps(&[Step::Execution]).into_iter().chain(bodies));
    Around::new()
        .owners(&task_)
        .is(&[(LEAD, "name the next PR or step on")], "");
}

#[test]
fn a_blocker_to_the_owner_holds_the_task() {
    let bodies = [
        (MGR, blocker("B1", "manager", "merge 306?", OWNER_WORD)),
        (DEV, blocker("B2", "developer", "?", "team-lead")),
    ];
    let task_ = task(steps(&[Step::Execution]).into_iter().chain(bodies));
    Around::new()
        .owners(&task_)
        .is(&[], &format!("blocker B1 to {OWNER}"));
}

/// Break: count each open question as one that blocks, or none.
#[test]
fn only_a_question_that_blocks_takes_the_place_of_the_other_moves() {
    let task_ = task(steps(&[Step::Execution]));
    let asking = |to: &str, blocks| {
        let raised = Raised {
            id: RaisedId::Question("Q-0003".parse().expect("an id")),
            to: to.to_owned(),
            since: AT.parse().expect("a moment"),
            blocks,
            stands: Stands::Open {
                asker: DEV.to_owned(),
                what: "which chain?".to_owned(),
                beside: Vec::new(),
            },
        };
        let task = task_.id.parse().expect("an id");
        let around = Around {
            questions: [(task, raised)].into_iter().collect(),
            ..Around::new()
        };
        around.owners(&task_)
    };
    asking("team-lead", false).is(&[(LEAD, "name the next PR or step on")], "");
    asking("manager", true).is(&[(MGR, "answer question Q-0003")], "");
    asking(OWNER_WORD, true).is(&[], &format!("question Q-0003 to {OWNER}"));
}

#[test]
fn learning_is_the_managers_to_close() {
    let task_ = task(steps(&[Step::Execution, Step::Knowledge, Step::Learning]));
    Around::new().owners(&task_).is(&[(MGR, "close it")], "");
}

/// At clarification with a question to the owner open and a PR that waits on the manager's approval alone, the
/// questions hold the task's own move, not its PRs'. Break: return held at clarification before reading PRs.
#[test]
fn at_clarification_an_open_prs_turn_still_rings() {
    let bodies = steps(&[Step::Triage, Step::Discovery, Step::Clarification])
        .into_iter()
        .chain(reviewed(&[(AUDIT, "security-auditor")]));
    let why = format!("{URL}: your verdict (team-lead missing)");
    Around::new().owners(&task(bodies)).is(&[(LEAD, &why)], "");
    let bodies = steps(&[Step::Clarification])
        .into_iter()
        .chain(reviewed(&[
            (AUDIT, "security-auditor"),
            (LEAD, "team-lead"),
        ]))
        .chain([(MGR, verdict(URL, "manager", Decision::Approve).into())]);
    let owned = Around::merging(AtMerge::owner());
    // A PR waiting on the owner's merge rests.
    owned
        .owners(&task(bodies))
        .is(&[], &format!("{URL} waits on {OWNER}'s merge"));
}

#[test]
fn clarification_and_done_rest() {
    let held = format!("clarification: its questions wait on {OWNER}");
    Around::new()
        .owners(&task(steps(&[Step::Clarification])))
        .is(&[], &held);
    Around::new()
        .owners(&task(steps(&[Step::Done])))
        .is(&[], "done");
}

/// A PR whose earlier verdicts GitHub does not tell of keeps the task from resting as idle, and is named unread. Break:
/// drop the reason from `pr_owners`, and the team lead is asked to close a task whose PR is open.
#[test]
fn a_pr_whose_earlier_verdicts_github_does_not_tell_of_holds_the_task() {
    let earlier = Verdict {
        sha: Some(commit_id(&"b".repeat(40))),
        base_sha: Some(commit_id(&"c".repeat(40))),
        ..verdict(URL, "security-auditor", Decision::Approve)
    };
    let mut bodies = steps(&[Step::Execution]);
    bodies.push((AUDIT, earlier.into()));
    bodies.extend(reviewed(&[]));
    let github = FakeGitHub {
        failing: [Batch::Tips].into(),
        ..FakeGitHub::new()
    };
    let suite = Suite::open().expect("a folder");
    let mut carry = Carry::new(&github, Known::new(suite.root()), Carry::monotonic());
    let owners = Around::new().owners_by(&task(bodies), &mut carry);
    owners.is(
        &[],
        &format!("{URL}: GitHub did not tell which earlier verdicts count"),
    );
    assert_eq!(owners.unread, [pull(URL)]);
}
