//! The approved PRs still open: which one is told, when and to whom, what its line says it waits for, and what keeps a
//! line back.

use co_fixtures::{
    github::APP_LOGIN,
    settings::off,
};
use std::sync::Arc;

use co_core::{
    Body,
    Decision,
    Group,
    MergesWithoutOwner,
    PrDecided,
    PrLinked,
    PrState,
    StaffLimits,
    Verdict,
    company::OWNER,
};
use co_fixtures::{
    github::{
        Batch,
        FakeGitHub,
        open_state,
    },
    settings::settings,
    tasks::{
        HEAD,
        URL,
        blocker,
        commit_id,
        pull,
        resolved,
        session,
        subject,
        verdict_of,
    },
};
use co_github::{
    Head,
    Known,
    Login,
    MergeState,
    MergeStatus,
    ReviewDecision,
    Size,
};
use co_messages::{
    members::KeptStaff,
    messages::record::{
        PrHold,
        Record,
        Wake,
    },
};
use co_watch::{
    approved::Approved,
    duty::{
        Duty as _,
        Passed,
        RETRY,
    },
};

use crate::{
    covers::Asks,
    duties::Desk,
};

/// The staffed task (co-fixtures' `TaskFolder::staffed`), whose events are of the 17th at 10:00.
const TASK: &str = "T-0001";
/// A minute short of a day after the approve.
const EARLY: &str = "2026-12-18T09:59:00Z";
/// A day after it.
const DUE: &str = "2026-12-18T10:00:00Z";
const LEAD: &str = "local_team-lead";
const MANAGER: &str = "local_manager";
/// A PR of a repo the owner merges by `build/approvals.toml`.
const OWNERS: &str = "https://github.com/acme/site/pull/7";

/// A PR the App opened, open at [`HEAD`].
fn open() -> Head {
    Head {
        sha: commit_id(HEAD),
        title: "Keys that turn".to_owned(),
        ready_since: "2026-12-17T08:00:00+00:00".parse().unwrap(),
        size: Size {
            files: 3,
            added: 10,
            removed: 2,
        },
        state: PrState::Open,
        draft: false,
        fork: false,
        author: Login::from(APP_LOGIN),
        member: false,
        base: "main".into(),
        branch: "feature".to_owned(),
        deleted_base: None,
        asked: Vec::new(),
    }
}

/// The review groups `roles`, one role each.
fn groups(roles: &[&str]) -> Vec<Group> {
    roles.iter().map(|role| vec![(*role).to_owned()]).collect()
}

/// A desk with the staffed task, and the duty over it.
struct Merges {
    desk: Desk,
    github: Arc<FakeGitHub>,
    yes: Asks,
}

impl Merges {
    /// PR 9 open at [`HEAD`], with no verdict.
    fn new() -> Merges {
        let mut github = FakeGitHub::new();
        github.add(URL, HEAD, &[]);
        github.head_states.insert(URL.into(), open());
        github.files.insert(URL.into(), vec!["src/lib.rs".into()]);
        github
            .merge_state
            .insert(URL.into(), open_state(MergeStatus::Clean));
        Merges {
            desk: Desk::planned(&[]),
            github: Arc::new(github),
            yes: Asks::of(true),
        }
    }

    /// PR 9 with the peer's and the team lead's approve, all it requires.
    fn approved() -> Merges {
        let merges = Merges::new();
        merges.verdict("peer", "developer", Decision::Approve);
        merges.verdict("team-lead", "team-lead", Decision::Approve);
        merges
    }

    fn write(&self, by: &str, body: impl Into<Body>) {
        let by = session(&format!("local_{by}"));
        self.desk
            .tasks
            .append(TASK, &by, body.into(), None)
            .unwrap();
    }

    /// `by`'s verdict on PR 9, which requires a developer and the team lead.
    fn verdict(&self, by: &str, role: &str, decision: Decision) {
        let required = groups(&["developer", "team-lead"]);
        let verdict = verdict_of(role, decision);
        self.write(
            by,
            Verdict {
                required: required.into(),
                ..verdict
            },
        );
    }

    /// What GitHub answers the next turn.
    fn github(&mut self) -> &mut FakeGitHub {
        Arc::get_mut(&mut self.github).expect("no turn runs")
    }

    /// PR 9 as GitHub tells it.
    fn head(&mut self) -> &mut Head {
        self.github().head_states.get_mut(URL).expect("PR 9")
    }

    /// The duty as a daemon has it that starts.
    fn duty(&self) -> Approved<FakeGitHub> {
        Approved {
            staff: Arc::new(KeptStaff::of(Arc::clone(self.desk.store.reading()))),
            room: Arc::clone(&self.desk.room),
            settings: settings(StaffLimits::default()),
            github: Arc::clone(&self.github),
            yes: Arc::new(self.yes.clone()),
            known: Known::new(self.desk.tasks.root().join("known")),
            unread: false,
        }
    }

    /// One turn at `now` of a daemon started then: whom it told, and the lines it told each.
    fn told(&self, now: &str) -> Vec<(String, String)> {
        self.told_by(&mut self.duty(), now)
    }

    /// The same of `duty`.
    fn told_by(
        &self,
        duty: &mut Approved<FakeGitHub>,
        now: &str,
    ) -> Vec<(String, String)> {
        self.desk.at(now);
        let passed = self.desk.duties.turn(duty);
        let Passed::Told(ids) = passed else {
            panic!("the turn did not run")
        };
        ids.into_iter()
            .map(|id| self.desk.room.logged(id))
            .map(|sent| {
                assert_eq!((sent.notice, sent.wake), (true, Some(Wake::Ride)));
                let (_, lines) = sent.text.split_once('\n').expect("a first line");
                (sent.to.join(" "), lines.to_owned())
            })
            .collect()
    }

    /// PR 9's line a day after its approve: what it waits for.
    fn waits(&self) -> String {
        let told = self.told(DUE);
        let [(_, line)] = told.as_slice() else {
            panic!("one line: {told:?}")
        };
        let (_, waits) = line
            .trim_end()
            .split_once("waits for ")
            .expect("what it waits for");
        waits.to_owned()
    }
}

/// Break: count only who left as gone, and the line goes to a lead who is switched off.
#[test]
fn an_approved_pr_whose_lead_is_off_is_told_to_the_managers() {
    let merges = Merges::approved();
    let mut duty = merges.duty();
    duty.settings = settings(off("dry-team-lead"));
    let told = merges.told_by(&mut duty, DUE);
    let to: Vec<&str> = told.iter().map(|(to, _)| to.as_str()).collect();
    assert_eq!(to, [MANAGER]);
}

/// Break: count the day from the first approve's pass, or tell at each pass; drop the week, and it is told once.
#[test]
fn an_approved_pr_is_told_to_its_lead_a_day_later_and_then_weekly() {
    let merges = Merges::approved();
    let line =
        format!("- {URL} ({TASK}), approved 2026-12-17, waits for its merge line\n");
    let told = vec![(LEAD.to_owned(), line)];
    assert_eq!(merges.told(EARLY), vec![]);
    assert_eq!(merges.told(DUE), told);
    assert_eq!(merges.told("2026-12-25T09:59:00Z"), vec![]);
    assert_eq!(merges.told("2026-12-25T10:00:00Z"), told);
}

impl Merges {
    /// [`OWNERS`], approved at a head that `head` tells.
    fn of_the_owners(head: Head) -> Merges {
        let mut merges = Merges::new();
        merges.write(
            "developer",
            PrLinked {
                url: pull(OWNERS).into(),
                author: String::new(),
            },
        );
        merges.write(
            "team-lead",
            Verdict {
                subject: subject(OWNERS).into(),
                ..verdict_of("team-lead", Decision::Approve)
            },
        );
        merges.github().add(OWNERS, HEAD, &[]);
        merges.github().head_states.insert(OWNERS.into(), head);
        merges
            .github()
            .files
            .insert(OWNERS.into(), vec!["src/till/lib.rs".into()]);
        merges
    }
}

/// Break: address the lead whatever repo it is, or name the merge line there.
#[test]
fn a_pr_the_owner_merges_is_told_to_the_managers() {
    let line =
        format!("- {OWNERS} ({TASK}), approved 2026-12-17, waits for {OWNER}'s merge\n");
    let merges = Merges::of_the_owners(open());
    assert_eq!(merges.told(DUE), vec![(MANAGER.to_owned(), line)]);
}

/// Break: go by the table alone, and the managers hear that a request from outside waits for the owner's merge.
#[test]
fn a_pr_from_outside_waits_for_its_author_in_the_owner_s_repository_too() {
    let theirs = Head {
        author: "bo".into(),
        ..open()
    };
    let line = format!(
        "- {OWNERS} ({TASK}), approved 2026-12-17, waits for bo, its author, to merge it\n"
    );
    let merges = Merges::of_the_owners(theirs);
    assert_eq!(merges.told(DUE), vec![(LEAD.to_owned(), line)]);
}

/// Break: judge without the tasks that link it, and its lead is asked for a merge line the merge then refuses.
#[test]
fn a_pr_whose_task_asks_the_owner_is_told_to_the_managers() {
    let merges = Merges::approved();
    let asks = MergesWithoutOwner {
        on: false,
        decision: None,
        word: None,
    };
    merges.write("developer", asks);
    let line =
        format!("- {URL} ({TASK}), approved 2026-12-17, waits for {OWNER}'s merge\n");
    assert_eq!(merges.told(DUE), vec![(MANAGER.to_owned(), line)]);
}

/// Breaks, each in turn: tell the managers that it waits for the owner while others have yet to say whether his decision
/// covers it; wait for a word that nobody asks for; tell it though the decisions did not read; or name the owner for a merge that they
/// decided.
#[test]
fn a_pr_whose_decision_waits_for_a_word_says_so() {
    let deciding = |asks: Option<bool>| {
        let mut merges = Merges::approved();
        let theirs = vec!["CODEOWNERS".to_owned()];
        merges.github().files.insert(URL.into(), theirs);
        let named = PrDecided {
            url: pull(URL).into(),
            decision: "P-0001".parse().unwrap(),
        };
        merges.write("developer", named);
        merges.yes.set(asks);
        merges
    };
    let owners = format!("{OWNER}'s merge");

    // What did not read is told at the next turn.
    let merges = deciding(None);
    assert_eq!(merges.told(DUE), vec![]);
    merges.yes.set(Some(true));
    let waits = merges.waits();
    let yes = format!("a yes to {OWNER}'s decision P-0001: ");
    assert!(waits.starts_with(&yes), "{waits}");
    assert_eq!(waits.matches("nobody reviewed it").count(), 2, "{waits}");
    assert!(!waits.contains(&owners), "{waits}");

    let managers = format!("a manager's merge by {OWNER}'s decision P-0001");
    assert_eq!(deciding(Some(false)).waits(), managers);
    let ended = deciding(Some(false));
    ended.yes.end();
    assert_eq!(ended.waits(), owners);

    let said = deciding(Some(true));
    for role in ["architect", "security-auditor"] {
        let verdict = Verdict {
            checks: vec!["covers:P-0001".into()],
            ..verdict_of(role, Decision::Approve)
        };
        said.write(role, verdict);
    }
    assert_eq!(said.waits(), managers);
}

/// Break: judge by the repo alone, and its lead is asked for a merge line; tell it though its files were not read, and a
/// week passes on a guess; or judge without the checks its approves say, and the managers hear of what the auditor
/// cleared.
#[test]
fn a_pr_of_the_companys_repo_with_a_path_the_owner_keeps_is_told_to_the_managers_once_its_files_are_read()
 {
    let gate = || vec!["build/routing.toml".to_owned()];
    let mut merges = Merges::approved();
    merges.verdict("security-auditor", "security-auditor", Decision::Approve);
    merges.verdict("architect", "architect", Decision::Approve);
    merges.github().files.insert(URL.into(), gate());
    let files = std::mem::take(&mut merges.github().files);
    assert_eq!(merges.told(DUE), vec![]);
    merges.github().files = files;
    let line =
        format!("- {URL} ({TASK}), approved 2026-12-17, waits for {OWNER}'s merge\n");
    assert_eq!(merges.told(DUE), vec![(MANAGER.to_owned(), line)]);

    let mut cleared = Merges::approved();
    cleared.github().files.insert(URL.into(), gate());
    cleared.verdict("architect", "architect", Decision::Approve);
    let verdict = Verdict {
        required: groups(&["developer", "team-lead"]).into(),
        checks: vec!["not-critical".into()],
        ..verdict_of("security-auditor", Decision::Approve)
    };
    cleared.write("security-auditor", verdict);
    assert_eq!(cleared.waits(), "its merge line");
}

/// Break: wait for every group's approve, and the PR is never told; count the author's self-review as a peer's, and the
/// developer is not named.
#[test]
fn a_silent_seat_is_named() {
    let merges = Merges::new();
    merges.verdict("developer", "developer", Decision::Approve);
    assert_eq!(merges.waits(), "a verdict of developer, team-lead");
}

/// Break: drop the conflict, or the missing seat beside it.
#[test]
fn a_conflict_is_named_beside_a_silent_seat() {
    let mut merges = Merges::new();
    merges.verdict("peer", "developer", Decision::Approve);
    merges
        .github()
        .merge_state
        .insert(URL.into(), open_state(MergeStatus::Dirty));
    assert_eq!(
        merges.waits(),
        "a verdict of team-lead and a merge of main, which it conflicts with"
    );
}

/// Break: know a conflict alone, and its lead reads that it waits for a merge line, which is refused.
#[test]
fn what_keeps_an_approved_pr_from_merging_is_named() {
    let stacked = MergeState {
        stacked_on: Some(OWNERS.parse().expect("a PR link")),
        base: "next".to_owned(),
        default_branch: "main".to_owned(),
        ..open_state(MergeStatus::Clean)
    };
    let other_base = MergeState {
        base: "next".to_owned(),
        default_branch: "main".to_owned(),
        ..open_state(MergeStatus::Clean)
    };
    let vetoed = MergeState {
        decision: Some(ReviewDecision::ChangesRequested),
        ..open_state(MergeStatus::Blocked)
    };
    let plainly = MergeState {
        vetoers: vec!["bo".to_owned()],
        ..open_state(MergeStatus::Clean)
    };
    for (merge, waits) in [
        (stacked, format!("the merge of {OWNERS}, its base")),
        (
            other_base,
            "its base to be the repo's default branch".to_owned(),
        ),
        (
            open_state(MergeStatus::Behind),
            "a merge of main, which it is behind".to_owned(),
        ),
        (vetoed, "the changes a review on GitHub asks for".to_owned()),
        (
            plainly,
            "the changes a review on GitHub asks for".to_owned(),
        ),
        (
            open_state(MergeStatus::Unstable),
            "its merge line".to_owned(),
        ),
    ] {
        let mut merges = Merges::approved();
        merges.github().merge_state.insert(URL.into(), merge);
        assert_eq!(merges.waits(), waits);
    }
}

/// Break: leave the holds out, and a held PR is told as waiting for its merge; or name them alone, and its conflict is
/// news on the day of the lift.
#[test]
fn a_held_pr_is_told_with_who_holds_it_since_when_and_why() {
    let mut merges = Merges::approved();
    let hold = PrHold {
        pr: URL.parse().unwrap(),
        by: LEAD.into(),
        at: "2026-12-17T12:00:00+00:00".parse().unwrap(),
        reason: "The index is missing.".into(),
        finder: None,
    };
    merges.desk.room.add(vec![Record::PrHeld(hold)]).unwrap();
    let held = "the end of dry-team-lead's hold, set 2026-12-17T12:00:00+00:00: The index is missing.";
    assert_eq!(
        merges.told(DUE),
        vec![(
            LEAD.to_owned(),
            format!("- {URL} ({TASK}), approved 2026-12-17, waits for {held}\n")
        )]
    );

    merges
        .github()
        .merge_state
        .insert(URL.into(), open_state(MergeStatus::Dirty));
    let next = merges.told("2026-12-25T10:00:00Z");
    assert!(
        next[0].1.contains(&format!(
            "a merge of main, which it conflicts with and {held}"
        )),
        "{next:?}"
    );
}

/// Break: ask the merge line of every PR no other seat waits on.
#[test]
fn a_pr_from_outside_waits_for_its_author() {
    let mut merges = Merges::approved();
    merges.head().author = "bo".into();
    assert_eq!(merges.waits(), "bo, its author, to merge it");
}

/// Break: take whoever is neither the App nor the owner for a person outside.
#[test]
fn a_bot_s_pr_is_ours_to_merge() {
    let mut merges = Merges::approved();
    merges.head().author = "dependabot[bot]".into();
    assert_eq!(merges.waits(), "its merge line");
}

/// Break: look at the last verdict alone.
#[test]
fn a_pr_with_a_standing_changes_is_not_told() {
    let merges = Merges::new();
    merges.verdict("peer", "developer", Decision::Changes);
    merges.verdict("team-lead", "team-lead", Decision::Approve);
    assert_eq!(merges.told(DUE), vec![]);
    merges.verdict("peer", "developer", Decision::Approve);
    assert_eq!(merges.told(DUE).len(), 1);
}

/// Break: take the thread's last verdict whether it counts or not, and the approved PR is told to nobody.
#[test]
fn a_changes_beside_the_seats_keeps_no_approved_pr_back() {
    let merges = Merges::approved();
    let beside = Some("takes no reviews (a word)".to_owned());
    let changes = verdict_of("developer", Decision::Changes);
    merges.write("limited", Verdict { beside, ..changes });
    assert_eq!(merges.told(DUE).len(), 1);
}

/// Break: read the approves at the thread's head instead of GitHub's.
#[test]
fn a_pr_pushed_since_its_approve_is_not_told() {
    let mut merges = Merges::approved();
    merges.head().sha = commit_id(&"b".repeat(40));
    assert_eq!(merges.told(DUE), vec![]);
}

/// GitHub does not tell what the merged head carries: the turn runs on and tells nobody, and the next one asks again.
///
/// Break: fail the turn with the read, or count the failed read as told.
#[test]
fn a_pr_whose_carry_github_does_not_tell_is_told_at_a_later_turn() {
    let mut merges = Merges::approved();
    merges.github().failing.insert(Batch::Tips);
    merges.github().parents_fail = true;
    assert_eq!(merges.told(DUE), vec![]);
    merges.github().failing.clear();
    merges.github().parents_fail = false;
    assert_eq!(merges.told(DUE).len(), 1);
}

/// Break: take the log's word that it is open.
#[test]
fn a_pr_github_closed_is_not_told() {
    let mut merges = Merges::approved();
    merges.head().state = PrState::Closed;
    assert_eq!(merges.told(DUE), vec![]);
}

/// The notice counts as the merge does. Break: allow it to no task there, and it waits for the lead's verdict.
#[test]
fn a_pr_its_author_stands_for_waits_for_its_merge_line() {
    let url = "https://github.com/acme-labs/plugins/pull/3";
    let mut merges = Merges::new();
    let linked = PrLinked {
        url: pull(url).into(),
        author: String::new(),
    };
    merges.write("developer", linked);
    let approve = Verdict {
        subject: subject(url).into(),
        required: groups(&["developer", "team-lead"]).into(),
        ..verdict_of("developer", Decision::Approve)
    };
    merges.write("developer", approve);
    merges.github().add(url, HEAD, &["docs/flow.md"]);
    merges.github().head_states.insert(url.into(), open());
    assert_eq!(merges.waits(), "its merge line");
}

/// Break: tell drafts; keep no time a draft was seen, and its line goes out the hour it is marked ready.
#[test]
fn a_draft_is_told_a_day_after_it_is_marked_ready() {
    let mut merges = Merges::approved();
    merges.head().draft = true;
    assert_eq!(merges.told("2026-12-20T10:00:00Z"), vec![]);
    merges.head().draft = false;
    assert_eq!(merges.told("2026-12-20T11:00:00Z"), vec![]);
    assert_eq!(merges.told("2026-12-21T10:00:00Z").len(), 1);
}

/// Break: read no blocks, or read the resolved ones too.
#[test]
fn a_block_that_links_the_pr_keeps_its_line_back_until_it_is_resolved() {
    let merges = Merges::approved();
    let what = format!("{URL} waits on its outside author ({OWNER}).");
    merges.write("team-lead", blocker("B1", &what));
    assert_eq!(merges.told(DUE), vec![]);
    merges.write("manager", resolved("B1"));
    assert_eq!(merges.told(DUE).len(), 1);
}

/// Breaks: tell nobody while one account's limit is used up; count the request that was not read as told; or ask about it
/// an hour later.
#[test]
fn a_paused_accounts_request_is_told_later_and_the_other_now() {
    let mut merges = Merges::approved();
    merges.write(
        "developer",
        PrLinked {
            url: pull(OWNERS).into(),
            author: String::new(),
        },
    );
    merges.write(
        "team-lead",
        Verdict {
            subject: subject(OWNERS).into(),
            ..verdict_of("team-lead", Decision::Approve)
        },
    );
    let github = merges.github();
    github.add(OWNERS, HEAD, &[]);
    github.head_states.insert(OWNERS.into(), open());
    github
        .files
        .insert(OWNERS.into(), vec!["src/till/lib.rs".into()]);
    github.paused.insert("ada".to_owned());
    let whom = |told: Vec<(String, String)>| {
        told.into_iter().map(|(to, _)| to).collect::<Vec<_>>()
    };
    let mut duty = merges.duty();
    assert_eq!(whom(merges.told_by(&mut duty, DUE)), [MANAGER]);
    let now = DUE.parse().expect("a moment");
    assert_eq!(duty.every(now), RETRY);
    drop(duty);
    merges.github().paused.clear();
    assert_eq!(whom(merges.told(DUE)), [LEAD]);
}

/// Breaks, each in turn: wait for the auditor's word though a decision that holds covers the merge; or name that role twice
/// where the request lacks its review as well.
#[test]
fn a_decision_goes_before_the_word_that_a_role_may_still_say() {
    let asked = || {
        let mut merges = Merges::approved();
        let theirs = vec![".github/dependabot.yml".to_owned()];
        merges.github().files.insert(URL.into(), theirs);
        merges
    };
    let waits = asked().waits();
    assert_eq!(waits.matches("security-auditor").count(), 1, "{waits}");

    let decided = asked();
    let named = PrDecided {
        url: pull(URL).into(),
        decision: "P-0001".parse().unwrap(),
    };
    decided.write("developer", named);
    decided.yes.set(Some(false));
    let waits = decided.waits();
    assert!(!waits.contains("security-auditor"), "{waits}");
}
