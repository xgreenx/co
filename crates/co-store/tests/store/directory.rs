//! What the roster and the tasks say of the members together: who a name, a session or a role addresses, who owes
//! a task no answer on what they learned, and who a task's moves skip or add.

use co_fixtures::{
    settings::off,
    tasks::{
        TaskFolder,
        commit_id,
        pull,
        subject,
    },
};
use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fs,
    time::Duration,
};

use co_core::{
    Assigned,
    At,
    Blocker,
    Body,
    Build,
    CompanySession,
    Created,
    Decision,
    Event,
    Joined,
    PrLinked,
    PrOutside,
    Resolved,
    StepTaken,
    Verdict,
};
use co_fixtures::Suite;
use co_store::{
    log::LogRow as _,
    raised::{
        Raised,
        RaisedId,
        Stands,
        TaskQuestions,
    },
    roster::{
        CLAUDE,
        Change,
        Directory,
        Roster,
        Session,
    },
    task::Task,
};

const URL: &str = "https://github.com/ada/company/pull/9";
const AT: &str = "2026-12-17T10:33:00+00:00";
const MGR: &str = "local_m";
const DEV: &str = "local_dev";
const LEAD: &str = "local_lead";
const ARCH: &str = "local_arch";
const RED: &str = "local_red";

/// A session with its role and its name, as the staff log and a task's log each write it.
#[derive(Clone, Copy)]
struct Hand<'h> {
    name: &'h str,
    session: &'h str,
    role: &'h str,
}

impl<'h> Hand<'h> {
    fn of(name: &'h str, session: &'h str, role: &'h str) -> Hand<'h> {
        Hand {
            name,
            session,
            role,
        }
    }

    /// Hired to run in `harness`.
    fn hired(self, harness: &str) -> Change {
        Change::Hired {
            at: AT.parse::<At>().expect("a moment"),
            session: self.session.to_owned(),
            name: self.name.to_owned(),
            role: self.role.to_owned(),
            harness: harness.to_owned(),
        }
    }

    /// Assigned to a task for every repo of it.
    fn assigned(self) -> Body {
        Assigned {
            role: self.role.into(),
            member: self.session.into(),
            name: self.name.into(),
            repo: None,
            reviews: String::new(),
        }
        .into()
    }
}

fn fired(name: &str) -> Change {
    Change::Fired {
        at: AT.parse::<At>().expect("a moment"),
        name: name.to_owned(),
    }
}

/// The roster `changes` write.
fn roster(changes: &[Change]) -> Roster {
    let text: String = changes
        .iter()
        .map(|c| c.line().expect("a line") + "\n")
        .collect();
    text.parse().expect("a roster")
}

fn verdict(on: &str, sha: Option<&str>, role: &str, decision: Decision) -> Body {
    Verdict {
        subject: subject(on).into(),
        sha: sha.map(commit_id),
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
    .into()
}

/// A task `id` opened by the manager and staffed with a developer, a team lead, an architect and a red team member,
/// then `bodies`.
fn task(id: &str, bodies: impl IntoIterator<Item = (&'static str, Body)>) -> Task {
    let created = Created {
        title: id.into(),
        repos: vec!["ada/company".into()],
        differs: None,
    };
    let staff = [
        Hand::of("dev-3", DEV, "developer").assigned(),
        Hand::of("lead-1", LEAD, "team-lead").assigned(),
        Hand::of("", ARCH, "architect").assigned(),
        Hand::of("ruby-1", RED, "red-team").assigned(),
    ];
    let head = [(MGR, Body::from(created))]
        .into_iter()
        .chain(staff.map(|body| (MGR, body)));
    let events = head
        .chain(bodies)
        .map(|(session, body)| Event {
            at: AT.parse().expect("a moment"),
            session: session.into(),
            body,
        })
        .collect();
    Task::fold(id, events).expect("a task")
}

/// The PR linked by the developer and self-reviewed at its head.
fn linked() -> Vec<(&'static str, Body)> {
    let link = PrLinked {
        url: pull(URL).into(),
        author: String::new(),
    };
    vec![
        (DEV, link.into()),
        (DEV, verdict(URL, Some("a"), "developer", Decision::Approve)),
    ]
}

fn done() -> (&'static str, Body) {
    let step = StepTaken {
        step: "done".into(),
        note: String::new(),
    };
    (MGR, step.into())
}

fn members(set: &BTreeSet<&str>) -> Vec<String> {
    set.iter().map(|m| (*m).to_owned()).collect()
}

#[test]
fn a_task_is_quiet_with_a_pr_no_changes_verdict_and_nobody_blocked() {
    let quiet = |task: &Task| TaskQuestions::default().quiet(task);
    assert!(quiet(&task("T-0001", linked())));
    assert!(!quiet(&task("T-0001", [])), "no PR");
    let blocker = Blocker {
        id: "B1".into(),
        role: "developer".into(),
        what: "Which lock?".into(),
        to: "manager".into(),
        options: Vec::new(),
        recommend: String::new(),
        details: None,
    };
    let resolved = Resolved {
        blocker: "B1".into(),
        decision: "none needed".into(),
    };
    let blocked = linked()
        .into_iter()
        .chain([(DEV, blocker.into()), (MGR, resolved.into())]);
    assert!(!quiet(&task("T-0001", blocked)), "a resolved blocker");
    let after = |blocks| -> TaskQuestions {
        let raised = Raised {
            id: RaisedId::Question("Q-0001".parse().expect("an id")),
            to: "manager".to_owned(),
            since: AT.parse().expect("a moment"),
            blocks,
            stands: Stands::Ended(AT.parse().expect("a moment")),
        };
        [("T-0001".parse().expect("an id"), raised)]
            .into_iter()
            .collect()
    };
    let linked_ = task("T-0001", linked());
    assert!(
        !after(true).quiet(&linked_),
        "a blocking question that ended"
    );
    assert!(
        after(false).quiet(&linked_),
        "a question that blocks nothing"
    );
    let route = linked()
        .into_iter()
        .chain([(ARCH, verdict("route", None, "architect", Decision::Changes))]);
    assert!(!quiet(&task("T-0001", route)), "the route sent back");
    let own = linked()
        .into_iter()
        .chain([(DEV, verdict(URL, Some("b"), "developer", Decision::Changes))]);
    assert!(
        !quiet(&task("T-0001", own)),
        "the PR author's own change request"
    );
}

/// A quiet task closes with its manager's row alone; once it was sent back every member owes but its standing team
/// leads, its members on a company brief, and the fired. Breaks: drop the quiet branch, and the developer owes on a
/// quiet task; drop `briefed`, and ruby-1 owes a row it has no command to write.
#[test]
fn the_members_owing_no_answer_are_the_quiet_tasks_and_the_standing_leads_the_briefed_and_the_fired()
 {
    let build = Build::compiled();
    let staff = roster(&[
        Hand::of("lead-1", LEAD, "team-lead").hired(CLAUDE),
        Hand::of("arch-2", ARCH, "architect").hired(CLAUDE),
        fired("arch-2"),
    ]);
    let none = TaskQuestions::default();
    let quiet = task("T-0001", linked());
    let owe_none = staff.owe_none(&quiet, &none, &build).expect("the roles");
    assert_eq!(members(&owe_none), [ARCH, DEV, LEAD, RED]);
    let sent_back = linked().into_iter().chain([(
        LEAD,
        verdict(URL, Some("a"), "team-lead", Decision::Changes),
    )]);
    let sent_back = task("T-0001", sent_back);
    let owe_none = staff
        .owe_none(&sent_back, &none, &build)
        .expect("the roles");
    assert_eq!(members(&owe_none), [ARCH, LEAD, RED]);
    let nobody_standing = roster(&[])
        .owe_none(&sent_back, &none, &build)
        .expect("the roles");
    assert_eq!(
        members(&nobody_standing),
        [RED],
        "a team lead on the task alone owes its row"
    );
}

#[test]
fn who_was_fired_or_is_off_is_gone_and_nobody_else() {
    let staff = roster(&[
        Hand::of("arch-1", "local_a1", "architect").hired(CLAUDE),
        Hand::of("dev-9", "local_d9", "developer").hired("codex"),
        Hand::of("arch-2", "local_a2", "architect").hired("kimi"),
        Hand::of("dev-8", "local_d8", "developer").hired(CLAUDE),
        fired("dev-8"),
    ]);
    let gone = staff.gone(&off("dev-9"));
    let all = [
        "local_a1",
        "local_d9",
        "local_a2",
        "local_d8",
        "local_unhired",
    ];
    let gone: Vec<&str> = all.into_iter().filter(|one| gone.has(one)).collect();
    assert_eq!(gone, ["local_d9", "local_d8"]);
}

fn session(id: &str, claude: Option<&str>) -> Session {
    Session {
        id: id.into(),
        claude: claude.map(str::to_owned),
    }
}

/// Two tasks and the staff: the first open, the second done, which names the developer `dev-3b` later, assigns ruby-1
/// again with no name, and holds a second manager with none.
fn directory() -> Directory {
    let joined = Joined {
        claude_session: "claude-uuid".into(),
    };
    let open = task("T-0001", [(DEV, Body::from(joined))]);
    let later = [
        (MGR, Hand::of("dev-3b", DEV, "developer").assigned()),
        (MGR, Hand::of("", RED, "red-team").assigned()),
        (
            MGR,
            Hand::of("", "local_aud", "security-auditor").assigned(),
        ),
        (MGR, Hand::of("", "local_m_old", "manager").assigned()),
        done(),
    ];
    let closed = task("T-0002", later);
    let staff =
        roster(&[Hand::of("lead-1", "local_standing", "team-lead").hired(CLAUDE)]);
    Directory::of([&open, &closed], &staff)
}

#[test]
fn the_directory_names_each_member_by_its_latest_name_and_roles_in_open_tasks() {
    let directory = directory();
    let names: BTreeMap<&str, &str> = directory
        .names
        .iter()
        .map(|(m, n)| (m.as_str(), n.as_str()))
        .collect();
    let expected = BTreeMap::from([
        (ARCH, ""),
        (DEV, "dev-3b"),
        (LEAD, "lead-1"),
        (MGR, "manager"),
        (RED, "ruby-1"),
        ("local_aud", ""),
        ("local_m_old", "manager"),
        ("local_standing", "lead-1"),
    ]);
    assert_eq!(names, expected);
    let auditors = directory.roles.get("security-auditor");
    assert_eq!(auditors, None, "a role held in a closed task alone");
    let leads: Vec<&String> = directory.roles["team-lead"].iter().collect();
    assert_eq!(leads, [LEAD, "local_standing"]);
    assert_eq!(
        directory.staff,
        BTreeMap::from([("local_standing".to_owned(), "team-lead".to_owned())])
    );
    assert_eq!(directory.label(DEV), "dev-3b");
    assert_eq!(directory.label(ARCH), ARCH);
    assert_eq!(directory.label("local_unknown"), "local_unknown");
}

/// A member holds the roles of its open tasks and its standing role, and none a closed task alone gave it. Break: every
/// role the directory names given to each member, or a closed task's role kept.
#[test]
fn a_member_holds_the_roles_of_its_open_tasks_and_its_standing_role() {
    let directory = directory();
    let held = |member: &str| directory.held_by(member).collect::<Vec<_>>();

    assert_eq!(held(MGR), ["manager"]);
    assert_eq!(held(DEV), ["developer"]);
    assert_eq!(held("local_standing"), ["team-lead"]);
    assert_eq!(held("local_aud"), Vec::<&str>::new());
    assert_eq!(held("local_unknown"), Vec::<&str>::new());
}

/// Breaks: take a standing member, or one with an open task, for past since it sits on a closed one too; or a session that
/// nothing names.
#[test]
fn a_member_that_closed_tasks_alone_name_is_past() {
    let later = [
        (MGR, Hand::of("dev-3", DEV, "developer").assigned()),
        (
            MGR,
            Hand::of("lead-1", "local_standing", "team-lead").assigned(),
        ),
        (
            MGR,
            Hand::of("dev-2", "local_never", "developer").assigned(),
        ),
        done(),
    ];
    let closed = task("T-0002", later);
    let staff =
        roster(&[Hand::of("lead-1", "local_standing", "team-lead").hired(CLAUDE)]);
    let directory = Directory::of([&task("T-0001", []), &closed], &staff);

    assert!(directory.is_past("local_never"));
    for member in [DEV, "local_standing", "local_unknown"] {
        assert!(!directory.is_past(member), "{member}");
    }
}

#[test]
fn a_session_is_its_member_by_its_id_or_the_claude_session_that_joined() {
    let directory = directory();
    assert_eq!(directory.member(&session(DEV, None)), Some(DEV));
    assert_eq!(
        directory.member(&session("local_other", Some("claude-uuid"))),
        Some(DEV)
    );
    assert_eq!(
        directory.member(&session("local_other", Some("claude-other"))),
        None
    );
    assert_eq!(directory.member(&session("local_other", None)), None);
}

/// Breaks: name the manager for a member's session, or for one that nobody has.
#[test]
fn the_managers_session_alone_names_a_manager() {
    let directory = directory();
    assert_eq!(directory.manager_in(&session(MGR, None)), Some(MGR));
    for other in [DEV, LEAD, "local_standing", "local_unknown"] {
        assert_eq!(directory.manager_in(&session(other, None)), None, "{other}");
    }
}

/// The Claude sessions a member joined from keep the order the task recorded the joins, so the newest join is the last a
/// reader finds; a session joined again keeps its first place. Break: keep the aliases in a `BTreeMap`, and `c-aa` sorts
/// first.
#[test]
fn a_members_joined_sessions_keep_the_order_they_joined_in() {
    let join = |claude: &str| {
        let joined = Joined {
            claude_session: claude.into(),
        };
        (DEV, Body::from(joined))
    };
    let open = task("T-0001", [join("c-zz"), join("c-aa"), join("c-zz")]);
    let directory = Directory::of([&open], &Roster::default());
    let joined: Vec<(&str, &str)> = directory
        .aliases
        .iter()
        .map(|(c, m)| (c.as_str(), m.as_str()))
        .collect();
    assert_eq!(joined, [("c-zz", DEV), ("c-aa", DEV)]);
}

/// Breaks: say that who linked a request from outside the company wrote it; go by a closed task; or ask only about the first
/// request that a text links.
#[test]
fn a_member_wrote_what_it_linked_in_an_open_task() {
    let asks = format!("does {URL} hold beside https://github.com/ada/company/pull/8?");
    let wrote = |tasks: &[&Task], text: &str| {
        let directory = Directory::of(tasks.iter().copied(), &Roster::default());
        directory.wrote(DEV, text).map(|pr| pr.to_string())
    };
    let open = task("T-0001", linked());
    assert_eq!(wrote(&[&open], &asks).as_deref(), Some(URL));
    let other_first = format!("https://github.com/ada/company/pull/8 and {URL}");
    assert_eq!(wrote(&[&open], &other_first).as_deref(), Some(URL));
    assert_eq!(
        wrote(&[&open], "https://github.com/ada/company/pull/8"),
        None
    );
    let outside = PrOutside {
        url: pull(URL),
        author: "ada".into(),
    };
    let theirs = task(
        "T-0002",
        linked().into_iter().chain([(DEV, Body::from(outside))]),
    );
    assert_eq!(wrote(&[&theirs], &asks), None, "somebody outside wrote it");
    let closed = task("T-0003", linked().into_iter().chain([done()]));
    assert_eq!(wrote(&[&closed], &asks), None, "its task is closed");
}

/// A standing member's name comes before a task's row holding that name as a session id, then a session id, a
/// session name, a role; `manager` as a name addresses no one but through the role.
#[test]
fn an_address_resolves_to_the_staff_then_an_id_a_name_and_a_role() {
    let directory = directory();
    assert_eq!(
        directory.resolve("lead-1").expect("the staff's"),
        ["local_standing"]
    );
    assert_eq!(directory.resolve(DEV).expect("an id"), [DEV]);
    assert_eq!(directory.resolve("ruby-1").expect("a name"), [RED]);
    assert_eq!(
        directory.resolve("team-lead").expect("a role"),
        [LEAD, "local_standing"]
    );
    assert_eq!(directory.resolve("manager").expect("the role"), [MGR]);
    let refused = directory
        .resolve("nobody")
        .expect_err("no such address")
        .to_string();
    assert_eq!(
        refused,
        "no member, session name or role \"nobody\"; known: architect, dev-3b, developer, lead-1, manager, red-team, \
         ruby-1, team-lead"
    );
    assert!(directory.is_role("developer"));
    assert!(!directory.is_role("lead-1"));
    assert!(
        !directory.is_role("manager"),
        "the session name of a manager the task names no otherwise"
    );
    assert!(!directory.is_role("nobody"));
}

/// A role leaves out the standing member of another role that has it in a task alone, and names it where nobody else
/// has it. A manager of a task is one beside the standing one, who is the company's. Breaks: leave nobody out, and the
/// standing release operator gets the developers' messages; or take a task's manager for the company's.
#[test]
fn a_role_leaves_out_a_standing_member_of_another_role() {
    let developing = task(
        "T-0001",
        [(MGR, Hand::of("rel-1", "local_rel", "developer").assigned())],
    );
    let hands = [
        (MGR, Hand::of("rel-1", "local_rel", "code-owner").assigned()),
        (MGR, Hand::of("m-2", "local_m2", "manager").assigned()),
        (
            MGR,
            Hand::of("dev-1", "local_standing", "manager").assigned(),
        ),
    ];
    let owning = task("T-0002", hands);
    let staff = roster(&[
        Hand::of("dev-1", "local_standing", "developer").hired(CLAUDE),
        Hand::of("rel-1", "local_rel", "release-operator").hired(CLAUDE),
        Hand::of("manager-1", "local_m1", "manager").hired(CLAUDE),
    ]);
    let directory = Directory::of([&developing, &owning], &staff);
    let named = |role: &str| directory.resolve(role).expect("a role");
    let mut managers = named("manager");
    managers.retain(|member| member != MGR);

    assert_eq!(named("developer"), [DEV, "local_standing"]);
    assert_eq!(named("release-operator"), ["local_rel"]);
    assert_eq!(named("code-owner"), ["local_rel"], "nobody else has it");
    assert_eq!(managers, ["local_m1", "local_m2", "local_standing"]);
    assert_eq!(directory.manager(), Some("local_m1"), "the standing one");
}

#[test]
fn a_manager_waits_out_its_five_minute_quiet_window_and_others_none() {
    let directory = directory();
    assert_eq!(directory.quiet(MGR), Duration::from_secs(300));
    assert_eq!(directory.quiet(DEV), Duration::ZERO);
}

#[test]
fn a_standing_member_on_no_task_resolves_by_its_name() {
    let staff = roster(&[Hand::of("dev-9", "local_d9", "developer").hired(CLAUDE)]);
    let directory = Directory::of([], &staff);
    assert_eq!(
        directory.resolve("dev-9").expect("the staff's"),
        ["local_d9"]
    );
}

/// A session on the open task as its developer, joined there by `claude-uuid`, and `changes` of the staff.
fn beside(changes: &[Change]) -> Directory {
    let joined = Joined {
        claude_session: "claude-uuid".into(),
    };
    let open = task("T-0001", [(DEV, Body::from(joined))]);
    Directory::of([&open], &roster(changes))
}

/// A session that left the staff is no member through its open task, its id or its Claude session, and its successor is
/// the one its name and role reach. Break: a directory that takes the tasks' members whatever the roster says.
#[test]
fn a_session_that_left_the_staff_is_no_member_and_the_one_with_its_name_is() {
    let directory = beside(&[
        Hand::of("dev-3", DEV, "developer").hired(CLAUDE),
        fired("dev-3"),
        Hand::of("dev-3", "local_new", "developer").hired(CLAUDE),
    ]);
    assert_eq!(directory.member(&session(DEV, None)), None);
    assert_eq!(directory.member(&session(DEV, Some("claude-uuid"))), None);
    assert_eq!(
        directory.member(&session("local_other", Some("claude-uuid"))),
        None
    );
    assert_eq!(
        directory.member(&session("local_new", None)),
        Some("local_new")
    );
    assert_eq!(directory.resolve("dev-3").expect("a name"), ["local_new"]);
    assert_eq!(
        directory.resolve("developer").expect("a role"),
        ["local_new"]
    );
    let refused = directory
        .resolve(DEV)
        .expect_err("a session off the staff")
        .to_string();
    assert_eq!(
        refused,
        "session local_dev left the staff: dev-3 is session local_new now."
    );
    assert_eq!(
        directory.label(DEV),
        "dev-3",
        "its old messages keep its name"
    );
    assert_eq!(directory.heir(DEV), "local_new");
}

/// A session may stand under two names, and a directory names it by the last. Break: look for the heir among the names of
/// the directory, and who left the first of them has none there, while the roster names one.
#[test]
fn a_session_that_left_has_the_same_heir_in_the_roster_and_the_directory() {
    let roster = roster(&[
        Hand::of("dev-3", DEV, "developer").hired(CLAUDE),
        Hand::of("dev-3", "local_new", "developer").hired(CLAUDE),
        Hand::of("lead-3", "local_new", "team-lead").hired(CLAUDE),
        Hand::of("dev-4", "local_gone", "developer").hired(CLAUDE),
        fired("dev-4"),
    ]);
    let directory = Directory::of([], &roster);
    for (left, heir) in [(DEV, Some("local_new")), ("local_gone", None)] {
        assert_eq!(roster.left(left).expect("it left").heir, heir);
        assert_eq!(directory.left(left), roster.left(left));
        assert_eq!(directory.heir(left), heir.unwrap_or(left));
    }
    assert_eq!(directory.left("local_new"), None);
}

/// Break: trust the recorded text, and a name with a separator in it leaves its folder.
#[test]
fn a_member_recorded_under_no_name_goes_by_its_session() {
    let member: CompanySession = "local_x-1".parse().expect("a session");
    let known = |name: &str| Directory {
        names: BTreeMap::from([(member.to_string(), name.to_owned())]),
        ..Directory::default()
    };
    assert_eq!(known("dev-3").name_of(&member).as_str(), "dev-3");
    assert_eq!(known("../dev-3").name_of(&member).as_str(), "local_x-1");
    assert_eq!(known("").name_of(&member).as_str(), "local_x-1");
}

/// A session that left the staff speaks for no one, also from a conversation that joined a task as a standing member.
/// Break: read its Claude session's join before its own id.
#[test]
fn a_former_session_joined_to_a_member_is_none() {
    let mut directory = beside(&[
        Hand::of("dev-9", "local_old", "developer").hired(CLAUDE),
        fired("dev-9"),
    ]);
    directory.aliases.insert("claude-old".into(), DEV.into());
    assert_eq!(
        directory.member(&session("local_old", Some("claude-old"))),
        None
    );
    assert_eq!(
        directory.member(&session("local_other", Some("claude-old"))),
        Some(DEV)
    );
}

/// Break: a refusal that names a successor for each session that left.
#[test]
fn a_session_that_left_a_name_no_one_has_is_refused_by_that_name() {
    let directory = beside(&[
        Hand::of("dev-3", DEV, "developer").hired(CLAUDE),
        fired("dev-3"),
    ]);
    let refused = directory
        .resolve(DEV)
        .expect_err("a session off the staff")
        .to_string();
    assert_eq!(
        refused,
        "session local_dev left the staff, where it was dev-3; no member has that name now."
    );
    assert_eq!(directory.heir(DEV), DEV);
}

/// Break: a session once fired off the staff for good.
#[test]
fn a_fired_session_hired_again_under_another_name_is_a_member() {
    let directory = beside(&[
        Hand::of("dev-3", DEV, "developer").hired(CLAUDE),
        fired("dev-3"),
        Hand::of("dev-4", DEV, "developer").hired(CLAUDE),
    ]);
    assert_eq!(directory.member(&session(DEV, None)), Some(DEV));
    assert_eq!(directory.resolve("dev-4").expect("a name"), [DEV]);
}

/// A task's member the staff never held keeps its place beside a standing member of its name. Break: take a member off
/// for its name alone.
#[test]
fn a_task_member_never_on_the_staff_stays_one_beside_a_namesake() {
    let directory = beside(&[Hand::of("dev-3", "local_new", "developer").hired(CLAUDE)]);
    assert_eq!(directory.member(&session(DEV, None)), Some(DEV));
    assert_eq!(directory.resolve(DEV).expect("an id"), [DEV]);
    assert_eq!(
        directory.resolve("developer").expect("a role"),
        [DEV, "local_new"]
    );
}

#[test]
fn an_address_that_is_a_member_id_or_a_session_name_is_no_role() {
    let directory = Directory {
        names: BTreeMap::from([("developer".to_owned(), "dev-1".to_owned())]),
        roles: BTreeMap::from([(
            "developer".to_owned(),
            BTreeSet::from(["developer".to_owned()]),
        )]),
        ..Directory::default()
    };
    assert!(!directory.is_role("developer"));
}

/// A message to a role goes to its holders by its key and by what the company calls it, and is kept under the key; a
/// name that a member has and a role is called reaches neither, and the refusal names both. Break: keep the address as
/// it was typed, look a role up by its key alone, or leave out the look for both.
#[test]
fn a_role_called_otherwise_is_addressed_by_both_names_unless_a_member_has_one() {
    let suite = Suite::open().expect("a folder");
    let roles = "[role.manager]\ncalled = \"chef\"\n[role.developer]\ncalled = \"engineer\"\n\
                 [role.architect]\ncalled = \"ruby-1\"\n";
    fs::write(suite.root().join("roles.toml"), roles).expect("the roles are written");
    let called = Build::at(suite.root())
        .role_names()
        .expect("the names read");
    let directory = directory().calling(called);
    for typed in ["chef", "manager"] {
        assert_eq!(directory.address(typed), "manager");
        assert_eq!(directory.resolve(typed).expect("the role"), [MGR]);
    }
    assert!(directory.is_role("engineer"), "by what it is called");
    assert_eq!(
        directory
            .resolve("ruby-1")
            .expect_err("both have it")
            .to_string(),
        format!(
            "ruby-1 names the member {RED} and is what role.architect is called: call the role otherwise in roles.toml, \
             or write to {RED} or architect"
        )
    );
    assert_eq!(directory.resolve(RED).expect("the member"), [RED]);
}

/// Who may repair or move the store: a team lead of the staff, and a manager by the staff or by an open task alone.
/// Breaks: ask the staff alone, and the manager of an open task is refused; ask the open tasks for a team lead too; or
/// count the manager of a closed task.
#[test]
fn a_manager_by_an_open_task_leads_as_the_staff_s_manager_and_team_leads_do() {
    let folder = TaskFolder::open();
    let staff: String = [
        Hand::of("boss", "local_boss", "manager"),
        Hand::of("lead-2", "local_lead2", "team-lead"),
        Hand::of("dev-3", DEV, "developer"),
    ]
    .map(|hand| hand.hired("claude").line().expect("a line") + "\n")
    .concat();
    fs::create_dir_all(folder.root().join("staff")).expect("the staff's folder");
    fs::write(folder.root().join("staff/events.jsonl"), staff).expect("the staff");
    let open = folder.create("Open", &session(MGR, None)).id;
    let lead = Hand::of("lead-1", LEAD, "team-lead").assigned();
    folder
        .append(&open, &session(MGR, None), lead, None)
        .expect("a team lead of the task");
    let ended = folder.create("Ended", &session("local_past", None)).id;
    let (_, done) = done();
    folder
        .append(&ended, &session("local_past", None), done, None)
        .expect("the task's end");

    let leads =
        |key| Directory::leads(folder.store(), &session(key, None)).expect("an answer");

    assert!(leads("local_lead2"), "a team lead of the staff");
    assert!(leads("local_boss"), "the staff's manager");
    assert!(leads(MGR), "a manager by an open task alone");
    assert!(!leads("local_past"), "the manager of a closed task");
    assert!(!leads(LEAD), "a team lead by a task alone");
    assert!(!leads(DEV), "a developer");
}
