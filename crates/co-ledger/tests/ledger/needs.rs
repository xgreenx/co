//! `co needs`: what waits on the owner, from GitHub and the company's store. Python's `test_needs`, but its
//! `Unanswered` and `ActivityQuery` cases, which are G's, and its `Cli` cases, which are the command's.

use co_fixtures::{
    github::APP_LOGIN,
    tasks::repositories,
};
use std::{
    error::Error,
    fs,
    sync::LazyLock,
    time::Duration,
};

use co_core::{
    At,
    Blocker,
    Body,
    Decision,
    Message,
    PrLinked,
    PrState,
    PullRequestRef,
    Resolved,
    Verdict,
    company::{
        BLOCKING_LABEL,
        BOARD_ACCOUNTS,
        BOARD_FIXTURES,
        OWNER,
        OWNER_NAME_WORD,
        OWNER_WORD,
    },
    details::Details,
};
use co_fixtures::{
    carry::MainMerge,
    clock::Hands,
    github::{
        ALL_METHODS,
        Batch,
        FakeGitHub,
        OWNER_LOGIN,
        Read,
        Together,
    },
    settings::{
        COMPANY_TABLE,
        with,
        without,
    },
    tasks::{
        AT as STOPPED,
        HEAD,
        TaskFolder,
        URL,
        commit_id,
        pull,
        session,
        step,
        subject,
        verdict_of,
    },
};
use co_github::{
    Activity,
    Answers,
    Association,
    Blocked,
    Carried,
    GitHub as _,
    GitHubError,
    Login,
    MergeState,
    MergeStatus,
    Note,
    ReviewDecision,
    SearchHit,
    SearchKind,
    github::pull_request::{
        Account,
        Label,
    },
};
use co_ledger::{
    needs::{
        Item,
        Needs,
        NeedsError,
        Project,
        Question,
        Reads,
        Searches,
        Tells,
        Title,
    },
    reminders::{
        Line,
        Reminders,
    },
};
use co_store::{
    log::LogRow as _,
    store::{
        Store,
        Writer,
    },
    task::{
        LoadError,
        NoCarry,
        Said,
        Step,
        Task,
        Tasks as _,
    },
};
use jiff::{
    SignedDuration,
    Timestamp,
};

type Outcome = Result<(), Box<dyn Error>>;

/// The moment the board is read at, six hours after the folder's events.
const NOW: &str = "2026-12-17T16:00:00+00:00";
/// The accounts the tests search.
const ACCOUNTS: [&str; 3] = ["ada", "acme", "acme-labs"];
/// The review groups PR 9 requires.
const GROUPS: [&[&str]; 2] = [&["developer"], &["security-auditor"]];
/// A merge of main into the head that was approved.
const MERGED: &str = "dddddddddddddddddddddddddddddddddddddddd";
const STALE_PR: &str = "https://github.com/acme-labs/Engine/pull/13";
const OTHER_PR: &str = "https://github.com/acme-labs/station/pull/8";
const REVIEW_NEW: &str = "https://github.com/acme-labs/Engine/pull/17";
const REVIEW_OLD: &str = "https://github.com/acme/app/pull/85";
const BLOCKING_P0: &str = "https://github.com/acme/infra/issues/8";
const BLOCKING_OLD: &str = "https://github.com/acme/infra/issues/7";
static FIXTURE: LazyLock<String> =
    LazyLock::new(|| format!("https://github.com/{}/pull/3", BOARD_FIXTURES[0]));
static APP: &str = APP_LOGIN;
const STACKED: &str = "https://github.com/ada/company/pull/10";

/// Who merges a PR at its merge turn, as `Gate.merge_owner` answers where only the merge table decides.
#[derive(Clone, Copy)]
enum Table {
    /// The company's table: a team lead merges PR 9's repo.
    Company,
    /// PR 9's repo as one the owner merges.
    OwnerMerges,
}

/// The fake GitHub, asked anew for each thing.
struct Asks<'c> {
    github: &'c FakeGitHub,
    /// The board's accounts.
    accounts: &'c [&'static str],
    /// Whether the owner merges a PR.
    owners: &'c (dyn Fn(&PullRequestRef) -> Result<bool, GitHubError> + Sync),
}

impl Tells for Asks<'_> {
    fn searches(&self) -> Result<Searches, NeedsError> {
        Searches::of(self.github, self.accounts)
    }

    fn merge_states(
        &self,
        prs: &[PullRequestRef],
    ) -> Result<Answers<MergeState>, GitHubError> {
        self.github.merge_states(prs)
    }

    fn activity(&self, prs: &[PullRequestRef]) -> Result<Answers<Activity>, GitHubError> {
        self.github.activity(prs)
    }

    fn pr_states(&self, prs: &[PullRequestRef]) -> Result<Answers<PrState>, GitHubError> {
        self.github.pr_states(prs)
    }

    fn owner_merges(&self, pr: &PullRequestRef, _: &Said) -> Result<bool, GitHubError> {
        (self.owners)(pr)
    }
}

/// Python's `NeedsCase`: the staffed task with PR 9, a fake GitHub, and a store whose clock a test sets.
struct Case {
    folder: TaskFolder,
    store: Store,
    clock: Hands,
    task: String,
    github: FakeGitHub,
    /// The board's accounts: [`ACCOUNTS`] unless a test sets others.
    accounts: Vec<&'static str>,
    /// Which approves of earlier commits count.
    carried: Carried,
}

impl Case {
    fn new() -> Case {
        let folder = TaskFolder::open();
        let task = folder.staffed().id;
        let clock = Hands::at(at(STOPPED).into());
        let store = Store::folder(folder.root()).with_clock(clock.clone());
        Case {
            folder,
            store,
            clock,
            task,
            github: FakeGitHub::new(),
            accounts: ACCOUNTS.to_vec(),
            carried: Carried::default(),
        }
    }

    fn at(&self, moment: &str) {
        self.clock.set(at(moment).into());
    }

    fn needs_at(&self, now: At, table: Table) -> Result<Needs, Box<dyn Error>> {
        let owners = |pr: &PullRequestRef| {
            Ok(matches!(table, Table::OwnerMerges)
                && pr.repo.as_str().to_lowercase().ends_with("company"))
        };
        let asks = Asks {
            github: &self.github,
            accounts: &self.accounts,
            owners: &owners,
        };
        let reads = Reads {
            store: &self.store,
            github: &asks,
            carried: &self.carried,
        };
        Ok(Needs::of(&reads, now)?)
    }

    fn needs(&self) -> Result<Needs, Box<dyn Error>> {
        self.needs_at(at(NOW), Table::OwnerMerges)
    }

    fn load(&self) -> Result<Task, LoadError> {
        self.store.load(&self.task)
    }

    /// `body` written by `key`'s session, with `text` for its thread.
    fn by(&self, key: &str, body: impl Into<Body>, text: Option<&str>) -> Outcome {
        self.on(&self.task.clone(), key, body, text)
    }

    fn on(
        &self,
        task: &str,
        key: &str,
        body: impl Into<Body>,
        text: Option<&str>,
    ) -> Outcome {
        let session = session(&format!("local_{key}"));
        let writer = Writer {
            session: &session,
            routing: self.folder.routing(),
            carry: &mut NoCarry,
        };
        let body = body.into();
        self.store
            .append(task, |_| Ok::<_, LoadError>(body.clone()), writer, text)?;
        Ok(())
    }

    /// `key`'s `decision` on `url` at `sha`, requiring `required`.
    fn verdict(
        &self,
        key: &str,
        url: &str,
        decision: Decision,
        required: &[&[&str]],
    ) -> Outcome {
        let role = self
            .load()?
            .members
            .get(&format!("local_{key}"))
            .cloned()
            .unwrap_or_else(|| key.to_owned());
        let verdict = Verdict {
            subject: subject(url).into(),
            required: required
                .iter()
                .map(|group| group.iter().map(|g| (*g).to_owned()).collect())
                .collect(),
            ..verdict_of(&role, decision)
        };
        self.by(key, verdict, Some("verdict"))
    }

    fn approve(&self, url: &str, keys: &[&str]) -> Outcome {
        for key in keys {
            self.verdict(key, url, Decision::Approve, &GROUPS)?;
        }
        Ok(())
    }

    /// PR 9 self-reviewed, approved by every group it requires and by the team lead: its turn is the merge.
    fn to_merge(&self) -> Outcome {
        self.approve(URL, &["developer", "peer", "security-auditor", "team-lead"])
    }

    fn link(&self, url: &str) -> Outcome {
        let linked = PrLinked {
            url: pull(url).into(),
            author: String::new(),
        };
        self.by("developer", linked, None)
    }

    /// `key`'s blocker, numbered after the task's others, asking `to` `what`.
    fn block(&self, key: &str, what: &str, to: &str, recommend: &str) -> Outcome {
        let blocker = Blocker {
            id: format!("B{}", self.load()?.blockers.len() + 1),
            role: key.into(),
            what: what.into(),
            to: to.into(),
            options: Vec::new(),
            recommend: recommend.into(),
            details: (to == OWNER_WORD).then(details),
        };
        self.by(key, blocker, None)
    }

    fn resolve(&self, number: usize) -> Outcome {
        let resolved = Resolved {
            blocker: format!("B{number}"),
            decision: "none needed".into(),
        };
        self.by("manager", resolved, None)
    }

    fn found(&mut self, kind: SearchKind, flag: &str, hits: Vec<SearchHit>) {
        self.github.found.insert((kind, flag.to_owned()), hits);
    }

    fn merge_state(
        &mut self,
        url: &str,
        status: MergeStatus,
        decision: Option<ReviewDecision>,
        stacked_on: Option<&str>,
    ) {
        let state = MergeState {
            status,
            decision,
            rebaseable: true,
            state: PrState::Open,
            stacked_on: stacked_on.map(|base| base.parse().expect("a PR link")),
            base: stacked_on.as_ref().map_or("main", |_| "next").to_owned(),
            default_branch: "main".to_owned(),
            methods: ALL_METHODS,
            by_itself: false,
            landed: None,
            vetoers: Vec::new(),
        };
        self.github.merge_state.insert(url.to_owned(), state);
    }
}

/// What the owner needs to decide on a blocker.
fn details() -> Details {
    let choices = ["yes: a new key", "no: the old one"]
        .map(|choice| choice.parse().expect("a choice"));
    Details {
        task: None,
        step: "The key is cut.".into(),
        why: "The shed is locked.".into(),
        act: vec!["Say yes.".into()],
        because: "The old key is lost.".into(),
        choices: choices.into(),
        takes: "one press".into(),
        by: None,
        undo: "Cut the old key again.".into(),
        holds: Vec::new(),
        his: None,
    }
}

fn at(moment: &str) -> At {
    moment.parse().expect("a moment")
}

/// [`NOW`] less `days`.
fn ago(days: f64) -> At {
    let before = SignedDuration::from_secs_f64(days * 86_400.0);
    At::from(Timestamp::from(at(NOW)) - before)
}

/// One result as `gh search prs|issues` gives it.
fn hit(url: &str, created: f64, updated: f64) -> Hit {
    Hit(SearchHit {
        url: url.into(),
        title: format!("title of {}", url.rsplit('/').nth(2).unwrap_or_default()),
        author: Account {
            login: Login::from(OWNER_LOGIN),
        },
        author_association: Association::Member,
        created_at: ago(created),
        updated_at: ago(updated),
        labels: Vec::new(),
        assignees: Vec::new(),
        is_draft: false,
    })
}

/// A search result a test shapes.
struct Hit(SearchHit);

impl Hit {
    fn by(mut self, author: &str) -> Hit {
        self.0.author.login = Login::from(author);
        self
    }

    fn outside(mut self) -> Hit {
        self.0.author_association = Association::Outside;
        self
    }

    fn labelled(mut self, labels: &[&str]) -> Hit {
        self.0.labels = labels
            .iter()
            .map(|name| Label {
                name: (*name).into(),
            })
            .collect();
        self
    }

    fn draft(mut self) -> Hit {
        self.0.is_draft = true;
        self
    }
}

fn hits(found: impl IntoIterator<Item = Hit>) -> Vec<SearchHit> {
    found.into_iter().map(|Hit(hit)| hit).collect()
}

fn urls(items: &[Item]) -> Vec<&str> {
    items.iter().map(|item| item.url.as_str()).collect()
}

/// The task that an item is of.
trait OwningTask {
    fn owning_task(&self) -> &str;
}

impl OwningTask for Item {
    fn owning_task(&self) -> &str {
        self.owner.as_ref().map_or("", |owner| owner.task.as_str())
    }
}

/// A comment on a PR by `author`, `days` ago.
fn note(author: &str, days: f64) -> Note {
    Note {
        author: Login::from(author),
        at: ago(days),
        edited: None,
        url: format!("https://github.com/acme-labs/Engine/pull/14#{author}-{days}"),
        bot: false,
        says: true,
        agent: false,
        member: true,
        commit: false,
        text: String::new(),
    }
}

fn activity(notes: &[Note]) -> Activity {
    Activity {
        pushed: Some(ago(28.0)),
        notes: notes.to_vec(),
        opener: Login::from(APP),
    }
}

/// The board's five searches are in flight together, then its merge-state and activity reads: each answers only once
/// the others of its kind are asked. Break: run the searches one after another; the first waits alone and fails.
#[test]
fn the_searches_go_at_once_then_the_merge_state_and_activity_reads() -> Outcome {
    let mut case = Case::new();
    case.github.together = vec![
        Together::new(vec![Read::Search], 5),
        Together::new(
            vec![
                Read::Batch(Batch::MergeStates),
                Read::Batch(Batch::Activity),
            ],
            2,
        ),
    ];
    case.needs()?;
    Ok(())
}

/// A board without accounts searches no stranger's issue or request: GitHub's answers to a search without an owner are
/// all of GitHub's. The searches by the owner's login still run. Break: search for approved requests or blocking issues
/// without an account.
#[test]
fn a_board_without_accounts_lists_no_stranger_s_issue() -> Outcome {
    let mut case = Case::new();
    case.accounts = Vec::new();
    case.found(
        SearchKind::Issues,
        &format!("--label={BLOCKING_LABEL}"),
        hits([hit(BLOCKING_P0, 30.0, 30.0).labelled(&[&BLOCKING_LABEL])]),
    );
    case.found(
        SearchKind::Prs,
        &format!("--review-requested={OWNER_LOGIN}"),
        hits([hit(REVIEW_NEW, 1.0, 1.0).by("cy")]),
    );

    let needs = case.needs()?;

    assert_eq!(urls(&needs.blocking), Vec::<&str>::new());
    assert_eq!(urls(&needs.review), [REVIEW_NEW]);
    Ok(())
}

/// test_each_search_lands_in_its_section_p0_first_then_oldest
#[test]
fn each_search_lands_in_its_section_p0_first_then_oldest() -> Outcome {
    let mut case = Case::new();
    case.to_merge()?;
    let review = hits([
        hit(REVIEW_NEW, 1.0, 1.0).by("cy"),
        hit(REVIEW_OLD, 208.0, 100.0).by("cy"),
    ]);
    case.found(
        SearchKind::Prs,
        &format!("--review-requested={OWNER_LOGIN}"),
        review,
    );
    let ours = hits([
        hit(STALE_PR, 30.0, 28.0).draft(),
        hit(OTHER_PR, 5.0, 0.5),
        hit(&FIXTURE, 60.0, 60.0),
    ]);
    case.found(SearchKind::Prs, &format!("--author={OWNER_LOGIN}"), ours);
    case.found(
        SearchKind::Prs,
        &format!("--author={APP_LOGIN}"),
        hits([hit(URL, 1.0, 0.2)]),
    );
    let blocking = hits([
        hit(BLOCKING_OLD, 33.0, 33.0).labelled(&[&BLOCKING_LABEL]),
        hit(BLOCKING_P0, 30.0, 30.0).labelled(&[&BLOCKING_LABEL, "P0"]),
    ]);
    case.found(
        SearchKind::Issues,
        &format!("--label={BLOCKING_LABEL}"),
        blocking,
    );

    let needs = case.needs()?;

    let merge: Vec<(&str, &str)> = needs
        .merge
        .iter()
        .map(|i| (i.url.as_str(), i.owning_task()))
        .collect();
    assert_eq!(merge, [(URL, case.task.as_str())]);
    assert_eq!(urls(&needs.blocking), [BLOCKING_P0, BLOCKING_OLD]);
    assert_eq!(
        needs.blocking[0].priority.map(|p| p.to_string()).as_deref(),
        Some("P0")
    );
    assert_eq!(urls(&needs.review), [REVIEW_NEW]);
    assert_eq!(urls(&needs.old_review), [REVIEW_OLD]);
    // A PR waiting on the owner's merge is no stale PR of ours, however quiet; one updated a day ago is not stale; an
    // integration-test fixture stays open for good and never shows.
    let stale: Vec<(&str, bool)> = needs
        .stale
        .iter()
        .map(|i| (i.url.as_str(), i.draft))
        .collect();
    assert_eq!(stale, [(STALE_PR, true)]);
    Ok(())
}

/// Breaks: search for the owner's and the App's alone; or name an app as the REST API does, which a search finds nothing by.
#[test]
fn the_requests_of_a_listed_account_are_the_company_s() {
    with(
        COMPANY_TABLE,
        "[company]\nlogins = [\"grace\", \"acme[bot]\"]\n",
        "needs::the_child_with_two_more_accounts",
    );
}

/// The child that the case above runs with settings that list two more accounts.
#[test]
#[ignore = "the child that a company with more accounts runs"]
fn the_child_with_two_more_accounts() -> Outcome {
    let mut case = Case::new();
    for (login, url, days) in [("grace", STALE_PR, 28.0), ("app/acme", OTHER_PR, 20.0)] {
        case.found(
            SearchKind::Prs,
            &format!("--author={login}"),
            hits([hit(url, 30.0, days)]),
        );
    }
    let needs = case.needs()?;
    assert_eq!(urls(&needs.stale), [STALE_PR, OTHER_PR]);
    Ok(())
}

#[test]
fn a_merge_turn_shows_only_where_the_owner_merges() -> Outcome {
    let mut case = Case::new();
    case.to_merge()?;
    case.found(
        SearchKind::Prs,
        &format!("--author={APP_LOGIN}"),
        hits([hit(URL, 1.0, 0.2)]),
    );
    // The company's repository: the team lead merges it through the gate, and nothing waits on the owner.
    let company = case.needs_at(at(NOW), Table::Company)?;
    assert!(company.merge.is_empty());
    assert!(company.stale.is_empty());
    assert_eq!(urls(&case.needs()?.merge), [URL]);
    Ok(())
}

/// Break: count an approve at its own commit alone.
#[test]
fn a_request_that_merged_main_after_its_approves_still_waits_on_the_owner() -> Outcome {
    let mut case = Case::new();
    case.to_merge()?;
    case.found(
        SearchKind::Prs,
        &format!("--author={APP_LOGIN}"),
        hits([hit(URL, 1.0, 0.2)]),
    );
    let merged = commit_id(MERGED);
    let again = Verdict {
        sha: Some(merged.clone()),
        required: GROUPS
            .iter()
            .map(|group| group.iter().map(|role| (*role).to_owned()).collect())
            .collect(),
        ..verdict_of("developer", Decision::Approve)
    };
    case.by("developer", again, Some("verdict"))?;
    assert!(case.needs()?.merge.is_empty());
    let merge = MainMerge {
        pr: pull(URL),
        merged,
        reviewed: commit_id(HEAD),
    };
    case.carried = merge.recorded();
    assert_eq!(urls(&case.needs()?.merge), [URL]);
    Ok(())
}

/// test_a_merge_turn_shows_in_merge_not_stale_whatever_case_github_spells_its_repo_in
#[test]
fn a_merge_turn_shows_in_merge_not_stale_whatever_case_github_spells_its_repo_in()
-> Outcome {
    let mut case = Case::new();
    case.to_merge()?;
    let github_url = URL.replace("company", "Company");
    case.found(
        SearchKind::Prs,
        &format!("--author={APP_LOGIN}"),
        hits([hit(&github_url, 10.0, 10.0)]),
    );
    let needs = case.needs()?;
    assert_eq!(urls(&needs.merge), [github_url.as_str()]);
    assert!(needs.stale.is_empty());
    Ok(())
}

/// test_a_review_request_carries_the_open_task_that_links_it_whatever_the_case
#[test]
fn a_review_request_carries_the_open_task_that_links_it_whatever_the_case() -> Outcome {
    let mut case = Case::new();
    let review = hits([
        hit(&URL.replace("company", "Company"), 1.0, 1.0),
        hit(REVIEW_NEW, 1.0, 1.0),
    ]);
    case.found(
        SearchKind::Prs,
        &format!("--review-requested={OWNER_LOGIN}"),
        review,
    );
    let needs = case.needs()?;
    let [tagged, untagged] = needs.review.as_slice() else {
        return Err(format!("two review requests: {:?}", needs.review).into());
    };
    let owner = tagged.owner.as_ref().ok_or("an owner")?;
    assert_eq!(
        (owner.task.as_str(), owner.title.clone()),
        (case.task.as_str(), case.load()?.title)
    );
    assert!(untagged.owner.is_none());
    Ok(())
}

/// test_a_done_task_still_names_the_review_requests_it_links_while_they_stay_open
///
/// And an open task that links the same PR names it in the done task's place.
#[test]
fn a_done_task_still_names_the_review_requests_it_links_while_they_stay_open() -> Outcome
{
    let mut case = Case::new();
    case.by(
        "manager",
        step(Step::Done, "stopped: the review was sent"),
        None,
    )?;
    case.found(
        SearchKind::Prs,
        &format!("--review-requested={OWNER_LOGIN}"),
        hits([hit(URL, 1.0, 1.0)]),
    );
    let needs = case.needs()?;
    let [item] = needs.review.as_slice() else {
        return Err(format!("one review request: {:?}", needs.review).into());
    };
    assert_eq!(item.owning_task(), case.task);
    let again = case
        .folder
        .create("Review again", &session("local_manager"))
        .id;
    let linked = PrLinked {
        url: pull(URL).into(),
        author: String::new(),
    };
    case.on(&again, "developer", linked, None)?;
    let needs = case.needs()?;
    let tasks: Vec<&str> = needs.review.iter().map(Item::owning_task).collect();
    assert_eq!(tasks, [again.as_str()]);
    Ok(())
}

/// A merge turn on a link the store spells in capitals finds its PR among ours, which GitHub spells in lower case.
#[test]
fn a_merge_turn_on_a_link_the_store_spells_in_capitals_shows_in_merge() -> Outcome {
    let mut case = Case::new();
    let spelt = "https://github.com/Ada/Company/pull/12";
    case.link(spelt)?;
    case.approve(
        spelt,
        &["developer", "peer", "security-auditor", "team-lead"],
    )?;
    let github = spelt.to_lowercase();
    case.found(
        SearchKind::Prs,
        &format!("--author={APP_LOGIN}"),
        hits([hit(&github, 1.0, 0.2)]),
    );
    let needs = case.needs()?;
    let merge: Vec<(&str, &str)> = needs
        .merge
        .iter()
        .map(|i| (i.url.as_str(), i.owning_task()))
        .collect();
    assert_eq!(merge, [(github.as_str(), case.task.as_str())]);
    Ok(())
}

/// test_a_merge_turn_shows_only_while_its_pr_is_open_on_github
#[test]
fn a_merge_turn_shows_only_while_its_pr_is_open_on_github() -> Outcome {
    let mut case = Case::new();
    case.to_merge()?;
    // The store still says merge, but GitHub lists no open PR 9: it was merged and `co task sync` has not run.
    case.found(
        SearchKind::Prs,
        &format!("--author={APP_LOGIN}"),
        Vec::new(),
    );
    assert!(case.needs()?.merge.is_empty());
    Ok(())
}

/// A PR with its approvals in on which nothing was written for half an hour.
mod approved_ours {
    use super::*;

    impl Case {
        /// The board `time` after the last entry of PR 9's thread, the company's merge table.
        fn after(&self, time: SignedDuration) -> Result<Needs, Box<dyn Error>> {
            let last = self
                .load()?
                .thread(&subject(URL))
                .last()
                .map(|entry| entry.event.at)
                .ok_or("an entry")?;
            self.needs_at(At::from(Timestamp::from(last) + time), Table::Company)
        }
    }

    /// test_it_is_listed_from_the_thirtieth_minute_until_its_merge
    #[test]
    fn it_is_listed_from_the_thirtieth_minute_until_its_merge() -> Outcome {
        let mut case = Case::new();
        case.to_merge()?;
        case.github.states.insert(URL.into(), PrState::Open);
        assert!(
            case.after(SignedDuration::from_secs(29 * 60 + 54))?
                .approved
                .is_empty()
        );
        let needs = case.after(SignedDuration::from_mins(30))?;
        let [row] = needs.approved.as_slice() else {
            return Err(format!("one approved: {:?}", needs.approved).into());
        };
        assert_eq!(
            (row.pr.to_string(), row.task.as_str(), row.leads.clone()),
            (
                URL.to_owned(),
                case.task.as_str(),
                vec!["dry-team-lead".to_owned()]
            )
        );
        let shown = format!(
            "\nApproved, ours: the lead's merge\n  {URL}  {}  dry-team-lead  30 min\n",
            case.task
        );
        assert!(needs.text().contains(&shown), "{}", needs.text());
        for state in [PrState::Merged, PrState::Closed] {
            case.github.states.insert(URL.into(), state);
            assert!(
                case.after(SignedDuration::from_mins(30))?
                    .approved
                    .is_empty(),
                "{state}"
            );
        }
        Ok(())
    }

    /// test_one_that_still_lacks_an_approval_or_is_sent_back_is_not_listed
    #[test]
    fn one_that_still_lacks_an_approval_or_is_sent_back_is_not_listed() -> Outcome {
        let mut case = Case::new();
        case.approve(URL, &["developer", "peer", "team-lead"])?;
        case.github.states.insert(URL.into(), PrState::Open);
        assert!(
            case.after(SignedDuration::from_mins(60))?
                .approved
                .is_empty()
        );
        case.approve(URL, &["security-auditor"])?;
        assert_eq!(case.after(SignedDuration::from_mins(60))?.approved.len(), 1);
        case.verdict("architect", URL, Decision::Changes, &[])?;
        assert!(
            case.after(SignedDuration::from_mins(60))?
                .approved
                .is_empty()
        );
        Ok(())
    }

    /// test_one_whose_author_pushed_since_is_not_listed
    #[test]
    fn one_whose_author_pushed_since_is_not_listed() -> Outcome {
        let mut case = Case::new();
        case.to_merge()?;
        case.github.states.insert(URL.into(), PrState::Open);
        assert_eq!(case.after(SignedDuration::from_mins(60))?.approved.len(), 1);
        let pushed = Message {
            subject: subject(URL).into(),
            sha: commit_id(&"c".repeat(40)),
            role: "developer".into(),
            required: vec![vec!["developer".to_owned()], vec!["manager".to_owned()]]
                .into(),
            name: String::new(),
        };
        case.by("peer", pushed, Some("reading the push"))?;
        assert!(
            case.after(SignedDuration::from_mins(60))?
                .approved
                .is_empty()
        );
        Ok(())
    }

    /// test_one_a_person_merges_shows_in_merge_alone_and_a_stale_one_here_too
    #[test]
    fn one_a_person_merges_shows_in_merge_alone_and_a_stale_one_here_too() -> Outcome {
        let mut case = Case::new();
        case.approve(
            URL,
            &[
                "developer",
                "peer",
                "security-auditor",
                "team-lead",
                "manager",
            ],
        )?;
        case.github.states.insert(URL.into(), PrState::Open);
        case.found(
            SearchKind::Prs,
            &format!("--author={APP_LOGIN}"),
            hits([hit(URL, 30.0, 28.0)]),
        );
        let last = case
            .load()?
            .thread(&subject(URL))
            .last()
            .map(|entry| entry.event.at)
            .ok_or("an entry")?;
        let now = At::from(Timestamp::from(last) + SignedDuration::from_mins(30));
        let needs = case.needs_at(now, Table::OwnerMerges)?;
        assert_eq!(
            (urls(&needs.merge), needs.approved.len(), needs.stale.len()),
            (vec![URL], 0, 0)
        );
        let needs = case.needs_at(now, Table::Company)?;
        let approved: Vec<String> =
            needs.approved.iter().map(|a| a.pr.to_string()).collect();
        assert_eq!(
            (urls(&needs.merge), approved, urls(&needs.stale)),
            (vec![], vec![URL.to_owned()], vec![URL])
        );
        Ok(())
    }

    /// Break: read the approvals from the store alone, and the parked one stays the lead's to merge.
    #[test]
    fn a_parked_one_is_not_listed() -> Outcome {
        let mut case = Case::new();
        case.to_merge()?;
        case.github.states.insert(URL.into(), PrState::Open);
        for (labels, listed) in [(vec![], 1), (vec!["parked"], 0)] {
            case.found(
                SearchKind::Prs,
                &format!("--author={APP_LOGIN}"),
                hits([hit(URL, 30.0, 28.0).labelled(&labels)]),
            );
            assert_eq!(
                case.after(SignedDuration::from_mins(60))?.approved.len(),
                listed,
                "{labels:?}"
            );
        }
        Ok(())
    }

    /// test_the_leads_merges_list_oldest_first_with_their_wait
    ///
    /// Breaks: `Approved::listed` newest first, or no hours in the wait, or minutes behind full hours, and A, B and C swap or
    /// lose their wait.
    #[test]
    fn the_leads_merges_list_oldest_first_with_their_wait() -> Outcome {
        let mut case = Case::new();
        let (a, b, c) = (URL, STACKED, "https://github.com/ada/company/pull/11");
        for url in [b, c] {
            case.link(url)?;
        }
        for (url, time) in [(a, "05:00"), (c, "05:10"), (b, "06:30")] {
            case.at(&format!("2026-12-18T{time}:00+00:00"));
            case.approve(url, &["developer", "peer", "security-auditor", "team-lead"])?;
        }
        for url in [a, b, c] {
            case.github.states.insert(url.into(), PrState::Open);
        }
        let needs = case.needs_at(at("2026-12-18T07:10:00+00:00"), Table::Company)?;
        let listed: Vec<String> =
            needs.approved.iter().map(|m| m.pr.to_string()).collect();
        assert_eq!(listed, [a, c, b]);
        let text = needs.text();
        let task = &case.task;
        let shown = format!(
            "\nApproved, ours: the lead's merge\n  {a}  {task}  dry-team-lead  2 h 10 min\n  {c}  {task}  dry-team-lead  \
             2 h\n  {b}  {task}  dry-team-lead  40 min\n"
        );
        assert!(text.contains(&shown), "{text}");
        assert!(text.contains(" · 3 approved · "), "{text}");
        Ok(())
    }
}

/// A PR at its merge turn that the gate's merge owner holds for the owner shows under Merge, and a PR stacked on
/// it follows it. Where the owner merges is the merge table's to answer; here, each case names them.
mod waits_on_the_owner {
    use super::*;

    impl Case {
        /// What shows under Merge where `owners` are the PRs the owner merges.
        fn under_merge(
            &self,
            owners: &[&str],
        ) -> Result<Vec<(String, String)>, Box<dyn Error>> {
            let asks = Asks {
                github: &self.github,
                accounts: &self.accounts,
                owners: &|pr| Ok(owners.contains(&pr.to_string().as_str())),
            };
            let reads = Reads {
                store: &self.store,
                github: &asks,
                carried: &Carried::default(),
            };
            let needs = Needs::of(&reads, at(NOW))?;
            Ok(needs
                .merge
                .iter()
                .map(|i| (i.url.clone(), i.blocker()))
                .collect())
        }
    }

    fn case() -> Result<Case, Box<dyn Error>> {
        let mut case = Case::new();
        case.found(
            SearchKind::Prs,
            &format!("--author={OWNER_LOGIN}"),
            hits([hit(URL, 1.0, 0.2), hit(STACKED, 1.0, 0.2)]),
        );
        case.to_merge()?;
        Ok(case)
    }

    #[test]
    fn the_owners_own_pr_github_holds_for_an_approval_shows_under_merge() -> Outcome {
        let mut case = case()?;
        case.merge_state(
            URL,
            MergeStatus::Blocked,
            Some(ReviewDecision::ReviewRequired),
            None,
        );
        assert_eq!(
            case.under_merge(&[URL])?,
            [(URL.to_owned(), "needs an approval".to_owned())]
        );
        assert!(case.under_merge(&[])?.is_empty());
        Ok(())
    }

    /// Break: skip the stacked PRs in `Needs::of`, and the stacked PR shows alone or not at all.
    #[test]
    fn a_pr_stacked_on_one_waiting_on_the_owner_follows_it() -> Outcome {
        let mut case = case()?;
        case.link(STACKED)?;
        case.approve(
            STACKED,
            &["developer", "peer", "security-auditor", "team-lead"],
        )?;
        case.merge_state(
            URL,
            MergeStatus::Blocked,
            Some(ReviewDecision::ReviewRequired),
            None,
        );
        case.merge_state(STACKED, MergeStatus::Clean, None, Some(URL));
        let both = [
            (URL.to_owned(), "needs an approval".to_owned()),
            (STACKED.to_owned(), format!("after {URL}")),
        ];
        assert_eq!(case.under_merge(&[URL])?, both);
        // Stacked and itself held for the owner: once, after its base. Break: drop the filter on `stacked_on`.
        case.merge_state(
            STACKED,
            MergeStatus::Blocked,
            Some(ReviewDecision::ReviewRequired),
            Some(URL),
        );
        assert_eq!(case.under_merge(&[URL, STACKED])?, both);
        // Its base the team lead merges: neither shows.
        case.merge_state(URL, MergeStatus::Clean, None, None);
        case.merge_state(STACKED, MergeStatus::Clean, None, Some(URL));
        assert!(case.under_merge(&[])?.is_empty());
        // Its base merged and it moved to main: it shows by itself.
        case.github.merge_state.clear();
        case.merge_state(
            STACKED,
            MergeStatus::Blocked,
            Some(ReviewDecision::ReviewRequired),
            None,
        );
        assert_eq!(
            case.under_merge(&[STACKED])?,
            [(STACKED.to_owned(), "needs an approval".to_owned())]
        );
        Ok(())
    }
}

/// test_every_approved_pr_a_person_merges_shows_once_in_merge_with_what_blocks_it
#[test]
fn every_approved_pr_a_person_merges_shows_once_in_merge_with_what_blocks_it() -> Outcome
{
    let mut case = Case::new();
    case.to_merge()?;
    let theirs = "https://github.com/acme/app/pull/145";
    let ours = "https://github.com/acme-labs/Engine/pull/12";
    let red = "https://github.com/acme-labs/Engine-tools/pull/22";
    let parked = "https://github.com/acme/app/pull/9";
    let draft = "https://github.com/acme/app/pull/10";
    case.found(
        SearchKind::Prs,
        &format!("--author={APP_LOGIN}"),
        hits([hit(URL, 1.0, 0.2).by(APP)]),
    );
    let approved = hits([
        hit(theirs, 4.0, 1.0).by("bo"),
        hit(ours, 6.0, 1.0),
        hit(red, 2.0, 1.0).by("cy"),
        hit(parked, 3.0, 1.0).labelled(&["parked"]).by("bo"),
        hit(draft, 3.0, 1.0).draft().by("bo"),
        hit(URL, 1.0, 0.2).by(APP),
        hit(&FIXTURE, 9.0, 1.0),
    ]);
    case.found(SearchKind::Prs, "--review=approved", approved);
    case.found(
        SearchKind::Prs,
        &format!("--review-requested={OWNER_LOGIN}"),
        hits([
            hit(theirs, 4.0, 1.0).by("bo"),
            hit(parked, 3.0, 1.0).labelled(&["parked"]).by("bo"),
        ]),
    );
    case.merge_state(
        red,
        MergeStatus::Unstable,
        Some(ReviewDecision::Approved),
        None,
    );
    case.merge_state(
        theirs,
        MergeStatus::Clean,
        Some(ReviewDecision::Approved),
        None,
    );
    case.merge_state(
        ours,
        MergeStatus::Blocked,
        Some(ReviewDecision::Approved),
        None,
    );
    case.merge_state(
        URL,
        MergeStatus::Blocked,
        Some(ReviewDecision::ReviewRequired),
        None,
    );

    let needs = case.needs()?;

    // The gate's merge turn shows once; another author's approved PR shows with the author for the task; a parked PR,
    // a draft and a fixture never do.
    let merge: Vec<(&str, String, String)> = needs
        .merge
        .iter()
        .map(|i| {
            (
                i.url.as_str(),
                i.owner
                    .as_ref()
                    .map_or(i.author.clone(), |o| o.task.clone()),
                i.blocker(),
            )
        })
        .collect();
    let expected = [
        (ours, OWNER_LOGIN.to_owned(), "a required check".to_owned()),
        (theirs, "bo".to_owned(), String::new()),
        (red, "cy".to_owned(), "CI red".to_owned()),
        (URL, case.task.clone(), "needs an approval".to_owned()),
    ];
    assert_eq!(merge, expected);
    let mut asked = case.github.batched(Batch::MergeStates);
    asked.sort();
    let mut lower: Vec<String> = [URL, theirs, ours, red]
        .iter()
        .map(|u| u.to_lowercase())
        .collect();
    lower.sort();
    assert_eq!(asked, lower);
    // A PR already in Merge is no review request too, nor is a parked one.
    assert!(needs.review.is_empty());
    let text = needs.text();
    assert!(
        text.contains(&format!(
            "Merge\n  {ours}  {OWNER_LOGIN}  a required check  title of"
        )),
        "{text}"
    );
    assert!(
        text.contains(&format!("  {red}  cy  CI red  title of")),
        "{text}"
    );
    Ok(())
}

/// test_a_draft_at_its_merge_turn_shows_with_its_authors_move
#[test]
fn a_draft_at_its_merge_turn_shows_with_its_authors_move() -> Outcome {
    let mut case = Case::new();
    case.to_merge()?;
    case.found(
        SearchKind::Prs,
        &format!("--author={APP_LOGIN}"),
        hits([hit(URL, 1.0, 0.2).draft().by(APP)]),
    );
    case.merge_state(
        URL,
        MergeStatus::Draft,
        Some(ReviewDecision::Approved),
        None,
    );
    let needs = case.needs()?;
    let merge: Vec<(&str, Option<&Blocked>)> = needs
        .merge
        .iter()
        .map(|i| (i.url.as_str(), i.blocked.as_ref()))
        .collect();
    assert_eq!(merge, [(URL, Some(&Blocked::Draft))]);
    assert_eq!(
        Blocked::Draft.to_string(),
        "a draft: its author marks it ready"
    );
    Ok(())
}

/// test_an_approved_pr_an_open_task_links_waits_for_its_gate_turn_even_where_a_person_merges
#[test]
fn an_approved_pr_an_open_task_links_waits_for_its_gate_turn_even_where_a_person_merges()
-> Outcome {
    let mut case = Case::new();
    case.found(
        SearchKind::Prs,
        "--review=approved",
        hits([hit(URL, 1.0, 0.2).by(APP)]),
    );
    case.found(
        SearchKind::Prs,
        &format!("--author={APP_LOGIN}"),
        hits([hit(URL, 1.0, 0.2).by(APP)]),
    );
    // Approved on GitHub, but the company's reviews have not passed: no merge turn yet, so it does not show.
    assert!(case.needs()?.merge.is_empty());
    case.to_merge()?;
    let needs = case.needs()?;
    let tasks: Vec<&str> = needs.merge.iter().map(Item::owning_task).collect();
    assert_eq!(tasks, [case.task.as_str()]);
    // Labelled `parked`, it waits for someone outside: no list to merge names it.
    case.found(
        SearchKind::Prs,
        &format!("--author={APP_LOGIN}"),
        hits([hit(URL, 1.0, 0.2).by(APP).labelled(&["parked"])]),
    );
    assert!(case.needs()?.merge.is_empty());
    Ok(())
}

/// test_our_prs_waiting_on_an_answer_show_with_their_owner_and_leave_stale
#[test]
fn our_prs_waiting_on_an_answer_show_with_their_owner_and_leave_stale() -> Outcome {
    let mut case = Case::new();
    let parked = "https://github.com/acme-labs/Engine/pull/12";
    let draft = "https://github.com/acme-labs/Engine/pull/15";
    let ours = hits([
        hit(STALE_PR, 30.0, 20.0),
        hit(OTHER_PR, 30.0, 20.0),
        hit(parked, 30.0, 20.0).labelled(&["parked"]),
        hit(draft, 30.0, 20.0).draft(),
    ]);
    case.found(SearchKind::Prs, &format!("--author={OWNER_LOGIN}"), ours);
    case.found(
        SearchKind::Prs,
        &format!("--author={APP_LOGIN}"),
        hits([hit(URL, 30.0, 20.0).by(APP)]),
    );
    let (asked, own) = (note("bo", 20.0), note(OWNER_LOGIN, 0.5));
    for (url, notes) in [
        (STALE_PR, vec![asked.clone()]),
        (OTHER_PR, Vec::new()),
        (parked, vec![asked.clone()]),
        (draft, vec![asked.clone()]),
        (URL, vec![own.clone()]),
    ] {
        case.github.activities.insert(url.into(), activity(&notes));
    }

    let needs = case.needs()?;

    // Drafts and parked PRs are never asked about; a parked PR stays off the board, a draft stays stale.
    let mut asked_for = case.github.batched(Batch::Activity);
    asked_for.sort();
    let mut lower: Vec<String> = [STALE_PR, OTHER_PR, URL]
        .iter()
        .map(|u| u.to_lowercase())
        .collect();
    lower.sort();
    assert_eq!(asked_for, lower);
    // The App's PR waits on the owner's comment and is owned by the task that links it; the other has no owner yet.
    let answer: Vec<(&str, &str, &str, &str)> = needs
        .answer
        .iter()
        .map(|i| {
            let a = i
                .asked
                .as_ref()
                .map_or(("", ""), |a| (a.by.as_str(), a.url.as_str()));
            (i.url.as_str(), i.owning_task(), a.0, a.1)
        })
        .collect();
    assert_eq!(
        answer,
        [
            (STALE_PR, "", "bo", asked.url.as_str()),
            (URL, case.task.as_str(), OWNER_LOGIN, own.url.as_str())
        ]
    );
    let stale: Vec<(&str, &str)> = needs
        .stale
        .iter()
        .map(|i| (i.url.as_str(), i.owning_task()))
        .collect();
    assert_eq!(stale, [(OTHER_PR, ""), (draft, "")]);
    let shown = format!(
        "Answer, ours\n  {STALE_PR}  no owner  bo  {}\n  {URL}  {}  {OWNER_LOGIN}  {}\n",
        asked.url, case.task, own.url
    );
    assert!(needs.text().contains(&shown), "{}", needs.text());
    Ok(())
}

#[test]
fn open_questions_and_blockers_addressed_to_the_owner_show_answered_ones_do_not()
-> Outcome {
    let case = Case::new();
    let questions = "# questions\n\n\
        ## Q1 Lamp\n\n- **Situation**: the lamp is for indoors only.\n- **Choice**: a\n- **Example**: b\n\
        - **Answer**: indoors only.\n\n\
        ## Q2 Crates\n\n- **Situation**: no crate says which way is up.\n- **Choice**: paint an arrow on each\n\
        - **Example**: b\n- **Answer**:\n\n\
        ## Q3\n\n- **Situation**:\n- **Choice**:\n- **Example**:\n- **Answer**:\n";
    fs::write(
        case.folder.root().join(&case.task).join("questions.md"),
        questions,
    )?;
    case.block("manager", "Shed door key", OWNER_WORD, "rotate it")?;
    case.block("manager", "Old question", OWNER_WORD, "drop it")?;
    case.resolve(2)?;
    case.block("manager", "Which lamp", &OWNER_NAME_WORD, "the small one")?;
    case.block("developer", "Which crate", "team-lead", "serde")?;

    let questions = case.needs()?.questions;

    // A question reads as its title, with its situation, choice and example behind it; a blocker as its id and what
    // it asks, the situation its details give, its options and recommendation as the choice.
    let read: Vec<(String, &str, &str, &str, &str)> = questions
        .iter()
        .map(|q| {
            (
                q.project.to_string(),
                q.task.as_str(),
                q.what.as_str(),
                q.situation.as_str(),
                q.choice.as_str(),
            )
        })
        .collect();
    let task = case.task.as_str();
    assert_eq!(
        read,
        [
            (
                "company".to_owned(),
                task,
                "Q2 Crates",
                "no crate says which way is up.",
                "paint an arrow on each"
            ),
            (
                "company".to_owned(),
                task,
                "B1: Shed door key",
                "The shed is locked.",
                "recommended: rotate it"
            ),
            (
                "company".to_owned(),
                task,
                "B3: Which lamp",
                "",
                "recommended: the small one"
            ),
        ]
    );
    assert_eq!(questions[0].example, "b");
    let blocker = case.load()?.blockers.get("B1").map(|b| b.at).ok_or("B1")?;
    assert_eq!(questions[1].since, blocker);
    assert!(
        questions[0].since.to_string().starts_with("20"),
        "{}",
        questions[0].since
    );
    Ok(())
}

/// A question's line names the UTC day it waits since, whatever offset its moment is written at. Break: cut the day
/// from the moment's text, and a question of the 17th at 23:30 in New York reads as the 17th's.
#[test]
fn a_question_waits_since_its_utc_day() -> Outcome {
    let mut needs = Case::new().needs()?;
    needs.questions = vec![Question {
        project: Project::Company,
        task: "T-0001".to_owned(),
        task_title: "Board".to_owned(),
        what: "Q1 Lamp".to_owned(),
        situation: String::new(),
        choice: String::new(),
        example: String::new(),
        since: at("2026-12-17T23:30:00-05:00"),
    }];
    let text = needs.text();
    assert!(
        text.contains("\n  company  T-0001  Q1 Lamp  2026-12-18\n"),
        "{text}"
    );
    Ok(())
}

#[test]
fn a_question_the_owner_answered_on_a_later_answer_line_leaves() -> Outcome {
    let case = Case::new();
    // The template's empty Answer line stays, and the owner's answer is recorded further down.
    let questions = &format!(
        "# questions\n\n\
        ## Q4 Courier door-bell\n\n- **Situation**: a new neighbour has no bell.\n- **Choice**: A or B\n\
        - **Example**: b\n- **Answer**:\n- **{OWNER} (2026-11-26 ~09:15 UTC, chat):** \"a new bell can be hung, no?\"\n\
        - **Answer ({OWNER}, 2026-11-26 ~10:05 UTC):** \"Yes, let's ask the porter\".\n\n\
        ## Q5 Open\n\n- **Situation**: still open.\n- **Choice**: a\n- **Example**: b\n- **Answer**:\n\
        - **Answer ({OWNER}):**\n"
    );
    fs::write(
        case.folder.root().join(&case.task).join("questions.md"),
        questions,
    )?;
    let what: Vec<String> = case
        .needs()?
        .questions
        .into_iter()
        .map(|q| q.what)
        .collect();
    assert_eq!(what, ["Q5 Open"]);
    Ok(())
}

/// test_a_task_belongs_to_the_project_of_its_first_repo
#[test]
fn a_task_belongs_to_the_project_of_its_first_repo() -> Outcome {
    let case = Case::new();
    let mut task = case.load()?;
    let [core, site] = [(1, "core"), (0, "site")]
        .map(|(account, name)| format!("{}/{name}", BOARD_ACCOUNTS[account]));
    task.repos = repositories(&[&core, &site]);
    assert_eq!(Project::of(&task), Project::Account(BOARD_ACCOUNTS[1]));
    assert_eq!(Project::of(&task).to_string(), BOARD_ACCOUNTS[1]);
    task.repos = repositories(&["ada/company"]);
    assert_eq!(Project::of(&task).to_string(), "company");
    task.repos = Vec::new();
    assert_eq!(Project::of(&task), Project::Company);
    Ok(())
}

/// A gripe that nobody answered for a week waits on the owner, from the day it opened last. Break: count from its first
/// naming, list one that is answered, or show one of a task that is held back.
#[test]
fn a_gripe_open_for_a_week_shows_on_the_board() -> Outcome {
    let case = Case::new();
    let log = case.folder.root().join("gripes");
    fs::create_dir_all(&log)?;
    let line = |kind: &str, id: u32, day: &str, more: &str| {
        let naming = format!(
            "\"by\":\"bo\",\"text\":\"The oven queue is long\",\"row\":\"T-0001/Oven\"{more}"
        );
        format!(
            "{{\"v\":1,\"kind\":\"{kind}\",\"id\":\"G-000{id}\",\"at\":\"{day}T10:00:00+00:00\",{naming}}}\n"
        )
    };
    let now = Timestamp::from(at(STOPPED));
    let ago = |days: i64| {
        (now - SignedDuration::from_hours(24 * days))
            .strftime("%Y-%m-%d")
            .to_string()
    };
    let no = ",\"how\":\"no\",\"reason\":\"w\"";
    let text = [
        line("added", 1, &ago(9), ",\"minutes\":40"),
        line("added", 2, &ago(3), ""),
        line("added", 3, &ago(9), ""),
        line("ended", 3, &ago(8), no),
        line("added", 4, &ago(9), ""),
        line("ended", 4, &ago(8), no),
        line("again", 4, &ago(2), ",\"opens\":true"),
    ];
    fs::write(log.join("events.jsonl"), text.concat())?;
    let needs = case.needs()?;
    let ids: Vec<String> = needs
        .gripes
        .iter()
        .map(|gripe| gripe.id.to_string())
        .collect();
    assert_eq!(ids, ["G-0001"]);
    let text = needs.text();
    assert!(
        text.contains("  G-0001  named 1  40 min lost  The oven queue is long\n"),
        "{text}"
    );
    assert!(needs.shown(|task| task != "T-0001").gripes.is_empty());
    Ok(())
}

/// The board lists the reminders still due; `reminders.rs` tests their order and that a done one goes.
#[test]
fn a_reminder_shows_on_the_board() -> Outcome {
    let case = Case::new();
    let log = case.folder.root().join(Line::FOLDER);
    fs::create_dir_all(&log)?;
    let (reminder, line) = Reminders::of(&case.store)?.add(
        "2026-10-07".parse()?,
        "Decide who opens the shop on Monday",
        None,
        at(STOPPED),
    )?;
    fs::write(log.join("events.jsonl"), format!("{}\n", line.line()?))?;
    assert_eq!(case.needs()?.reminders, [reminder]);
    Ok(())
}

/// Break: take each title as it comes, or tell the App and the owner by their tie to the repository.
#[test]
fn a_title_from_outside_is_named_as_one_and_every_other_stands() -> Outcome {
    let mut case = Case::new();
    let review = [
        hit(REVIEW_NEW, 1.0, 1.0).by("someone").outside(),
        hit(REVIEW_OLD, 208.0, 100.0).by("someone").outside(),
        hit(STALE_PR, 1.0, 1.0).by("cy"),
        hit(OTHER_PR, 1.0, 1.0).by(APP).outside(),
        hit(STACKED, 1.0, 1.0).by(OWNER_LOGIN).outside(),
    ];
    case.found(
        SearchKind::Prs,
        &format!("--review-requested={OWNER_LOGIN}"),
        hits(review),
    );
    let needs = case.needs()?;
    let outside: Vec<&str> = needs
        .review
        .iter()
        .chain(&needs.old_review)
        .filter(|item| item.title == Title::Outside)
        .map(|item| item.url.as_str())
        .collect();
    assert_eq!(outside, [REVIEW_NEW, REVIEW_OLD]);
    let text = needs.text();
    assert_eq!(text.matches("from outside").count(), 2, "{text}");
    assert_eq!(text.matches("title of").count(), 3, "{text}");
    Ok(())
}

/// Breaks: print no board while one account's limit is used up; or leave out what was not read and say nothing.
#[test]
fn a_paused_accounts_requests_are_named_as_not_read_beside_the_board() -> Outcome {
    let mut case = Case::new();
    case.to_merge()?;
    case.found(
        SearchKind::Prs,
        &format!("--author={APP_LOGIN}"),
        hits([
            hit(URL, 1.0, 0.5).by(APP),
            hit(OTHER_PR, 30.0, 20.0).by(APP),
            hit(STALE_PR, 30.0, 20.0).by(APP),
        ]),
    );
    case.merge_state(URL, MergeStatus::Clean, None, None);
    case.github
        .activities
        .insert(URL.to_owned(), activity(&[note("bo", 0.5)]));
    case.github.paused.insert("acme-labs".to_owned());
    let needs = case.needs()?;
    assert_eq!(urls(&needs.merge), [URL]);
    assert_eq!(needs.unread, [OTHER_PR, STALE_PR].map(pull).into());
    let text = needs.text();
    let (_, said) = text
        .split_once("Not read, so a section may lack them\n")
        .expect("the section");
    assert!(said.contains(OTHER_PR), "{text}");
    Ok(())
}

/// Break: fail where whose merge it is could not be told for a used-up limit.
#[test]
fn a_merge_turn_of_a_paused_account_is_named_as_not_read() -> Outcome {
    let mut case = Case::new();
    case.to_merge()?;
    case.found(
        SearchKind::Prs,
        &format!("--author={APP_LOGIN}"),
        hits([hit(URL, 1.0, 0.5).by(APP)]),
    );
    case.github.paused.insert("ada".to_owned());
    let asks = Asks {
        github: &case.github,
        accounts: &case.accounts,
        owners: &|_| {
            Err(GitHubError::Paused {
                left: Duration::from_secs(60),
            })
        },
    };
    let reads = Reads {
        store: &case.store,
        github: &asks,
        carried: &Carried::default(),
    };
    let needs = Needs::of(&reads, at(NOW))?;
    assert_eq!((needs.merge.len(), needs.unread), (0, [pull(URL)].into()));
    Ok(())
}

/// A company that names no login of its owner asks GitHub for no request of theirs and none that waits for their review.
/// Break: search with no name behind the flag, which GitHub refuses, and the board is not read.
#[test]
fn a_board_without_the_owner_s_login_searches_nothing_by_it() {
    without(
        "login = \"ada\"\n",
        "needs::the_child_without_the_owner_s_login",
    );
}

/// The child that the case above runs with settings without the owner's login.
#[test]
#[ignore = "the child that a company without the owner's login runs"]
fn the_child_without_the_owner_s_login() -> Outcome {
    let mut case = Case::new();
    for flag in ["--review-requested=ada", "--review-requested="] {
        case.found(
            SearchKind::Prs,
            flag,
            hits([hit(REVIEW_NEW, 1.0, 1.0).by("cy")]),
        );
    }

    let needs = case.needs()?;

    assert_eq!(urls(&needs.review), Vec::<&str>::new());
    let searches = case.github.take_calls()["search"].calls;
    assert_eq!(searches, 3, "the App's, the approved, the blocking");
    Ok(())
}
