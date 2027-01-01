//! `co pr merge`: who merges where, what stops a merge, what `--read` passes, and the head and method GitHub is asked
//! for.

use std::{
    cell::{
        Cell,
        RefCell,
    },
    collections::{
        BTreeMap,
        VecDeque,
    },
    fs,
    mem,
    path::Path,
    slice,
    sync::Mutex,
    time::Duration,
};

use co_core::{
    Account,
    Acts,
    AskedMethod,
    At,
    Decision,
    Doer,
    MergesWithoutOwner,
    PrLinked,
    PrRow,
    PrState,
    PrTagged,
    PullRequestRef,
    Sha,
    UnreadFiles,
    Verdict,
    company::OWNER,
    daemon::{
        Daemon,
        Unanswered,
    },
};
use co_fixtures::{
    github::{
        FakeGitHub,
        app,
        ci_at,
        open_state,
        opened,
    },
    pr,
    tasks::{
        AT,
        HEAD,
        REPO,
        URL,
        commit_id,
        pull,
        step,
        subject,
        verdict_of,
    },
};
use co_github::{
    Act,
    ActError,
    Acting,
    Activity,
    AskAgain,
    Association,
    Before,
    Carry,
    Ci,
    GitHubReview,
    Head,
    HeldBack,
    IssueText,
    Lent,
    Login,
    MergeMethod,
    MergeMethods,
    MergeState,
    MergeStatus,
    Note,
    OpenPull,
    PR_FILES,
    ReviewDecision,
    ReviewState,
    RollupState,
    Seen,
    Size,
    Tips,
};
use co_lints::Gap;
use co_messages::queue::HeldPr;
use co_review::{
    lints_pass::LintsPass,
    merge::{
        Attempt,
        Joint,
        MergeRequest,
        MergeWay,
        Merged,
        Merging,
        Reading,
        StopKind,
        Trunk,
    },
    tested::Tested,
};
use co_store::{
    roster::Change,
    task::{
        Carries,
        CarryError,
        Step,
        Turn,
    },
};
use serde_json::value::RawValue;
use tempfile::TempDir;

use crate::fixture::{
    Answered,
    Desk,
    LATER,
    Outcome,
    RUN,
    SECOND_REPO,
    Told,
    approve,
};

/// A head PR 9 was at before [`HEAD`].
pub(crate) const OLD: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
/// Before every verdict a desk writes.
const LONG_AGO: &str = "2020-01-01T00:00:00+00:00";
/// After every verdict a desk writes, before [`LATER`].
const BETWEEN: &str = "2026-12-17T10:30:00+00:00";
/// A moment that has not come.
const FAR_AHEAD: &str = "2100-01-01T00:00:00+00:00";

/// Asks GitHub again twice, without a wait.
pub(crate) const AT_ONCE: AskAgain = AskAgain {
    times: 2,
    apart: Duration::ZERO,
};

/// A GitHub that merges for whom a company without a table of doers names.
pub(crate) trait Merges: Sized {
    fn github(&self) -> &FakeGitHub;

    fn merging(&self) -> Merging<'_, FakeGitHub, Self> {
        Merging {
            github: self.github(),
            acting: self,
            acts: Acts::read(Path::new("no folder"), true).expect("no table"),
            again: AT_ONCE,
            trunk: Trunk::default(),
            files: None,
            asks: None,
        }
    }
}

impl Merges for FakeGitHub {
    fn github(&self) -> &FakeGitHub {
        self
    }
}

/// Answers each start of a merge with the first of `seen`, and each later look with the next one.
struct Answers {
    github: FakeGitHub,
    draft: bool,
    seen: RefCell<VecDeque<Seen>>,
    starts: Cell<usize>,
}

impl Answers {
    fn of(seen: impl IntoIterator<Item = Seen>) -> Answers {
        Answers {
            github: github(),
            draft: false,
            seen: RefCell::new(seen.into_iter().collect()),
            starts: Cell::new(0),
        }
    }

    /// What came of the manager's merge of PR 9 at [`HEAD`]: whose login it shows, or why it did not merge.
    fn merged(&self) -> Outcome<Result<Option<String>, String>> {
        let desk = Desk::open()?.approved(URL)?;
        let request = MergeRequest {
            pr: URL.parse()?,
            sha: HEAD.parse()?,
            unnamed: None,
            read: None,
            decision: None,
            reverts: None,
        };
        let mut co = desk.co("manager");
        let mut attempts = co.merge(self.merging(), slice::from_ref(&request), |_, _| ());
        let merged = attempts.next().ok_or("the attempt")?.merged;
        Ok(merged
            .map(|merged| merged.by)
            .map_err(|why| why.to_string()))
    }
}

impl Merges for Answers {
    fn github(&self) -> &FakeGitHub {
        &self.github
    }
}

impl Acting for Answers {
    fn before(&self, act: &Act, doer: &Doer, pressed: bool) -> Result<Before, ActError> {
        let before = self.github.before(act, doer, pressed)?;
        Ok(Before {
            draft: self.draft,
            ..before
        })
    }

    fn start(&self, act: &Act, doer: &Doer, before: &Before) -> Seen {
        assert_eq!(*doer, Doer::Account(Account::Owner));
        assert!(
            matches!(act, Act::Merge { base, approves: false, .. } if base == "main"),
            "{act:?}"
        );
        self.starts.set(self.starts.get() + 1);
        self.seen(act, before, None)
    }

    fn seen(&self, _: &Act, _: &Before, _: Option<&str>) -> Seen {
        self.seen
            .borrow_mut()
            .pop_front()
            .expect("one look more than the test gave")
    }

    fn waits(&self, _: &Act, _: &Before) -> Option<HeldBack> {
        None
    }
}

/// Holds PR 9 while its doer takes the last look at it.
struct HeldAtTheLook<'d> {
    github: FakeGitHub,
    holds: &'d Told,
    hold: HeldPr,
}

impl Merges for HeldAtTheLook<'_> {
    fn github(&self) -> &FakeGitHub {
        &self.github
    }
}

impl Acting for HeldAtTheLook<'_> {
    fn before(&self, act: &Act, doer: &Doer, pressed: bool) -> Result<Before, ActError> {
        self.holds.0.replace(Some(vec![self.hold.clone()]));
        self.github.before(act, doer, pressed)
    }

    fn start(&self, act: &Act, _: &Doer, _: &Before) -> Seen {
        panic!("a held PR was started: {act:?}")
    }

    fn seen(&self, act: &Act, _: &Before, _: Option<&str>) -> Seen {
        panic!("a held PR was looked for: {act:?}")
    }

    fn waits(&self, _: &Act, _: &Before) -> Option<HeldBack> {
        None
    }
}

/// GitHub with PR 9 open at [`HEAD`], its one check passed and nothing said.
pub(crate) fn github() -> FakeGitHub {
    let mut ci = ci_at(HEAD, Some(RollupState::Success), "feature", "main");
    ci.passed = vec!["tests".to_owned()];
    let merge = open_state(MergeStatus::Clean);
    let activity = Activity {
        pushed: None,
        notes: Vec::new(),
        opener: app(),
    };
    let text = IssueText {
        opened: AT.parse().expect("a time"),
        body: None,
    };
    FakeGitHub {
        issue_texts: BTreeMap::from([(URL.to_owned(), text)]),
        ci: BTreeMap::from([(URL.to_owned(), ci)]),
        merge_state: BTreeMap::from([(URL.to_owned(), merge)]),
        activities: BTreeMap::from([(URL.to_owned(), activity)]),
        files: BTreeMap::from([(URL.to_owned(), vec!["docs/flow.md".to_owned()])]),
        ..FakeGitHub::default()
    }
}

/// [`github`] with one thing about PR 9 changed.
pub(crate) fn with(
    change: impl FnOnce(&mut Ci, &mut MergeState, &mut Activity),
) -> Outcome<FakeGitHub> {
    let mut github = github();
    change(
        github.ci.get_mut(URL).ok_or("PR 9's checks")?,
        github
            .merge_state
            .get_mut(URL)
            .ok_or("PR 9's merge state")?,
        github.activities.get_mut(URL).ok_or("PR 9's activity")?,
    );
    Ok(github)
}

/// A comment one of the repo's people wrote at `at`.
fn comment(at: &str) -> Outcome<Note> {
    Ok(Note {
        author: Login::from("bo"),
        at: at.parse::<At>()?,
        edited: None,
        url: format!("{URL}#issuecomment-1"),
        bot: false,
        says: true,
        agent: false,
        member: true,
        commit: false,
        text: "Please rename it".to_owned(),
    })
}

/// The review `id` of one of the repo's people, in `state`.
pub(crate) fn review(id: u64, state: ReviewState) -> GitHubReview {
    GitHubReview {
        commit: Some(commit_id(HEAD)),
        body: String::new(),
        state,
        author: "bo".to_owned(),
        association: Association::Member,
        bot: false,
        id,
        at: None,
    }
}

/// A merge of PR 9 at [`HEAD`], with the moment `--read` names or none.
pub(crate) struct Merge<'a> {
    pub(crate) desk: &'a Desk,
    pub(crate) github: &'a FakeGitHub,
    pub(crate) read: Option<At>,
}

impl Merge<'_> {
    /// The method GitHub was asked to merge by when the member `key` asks, or why it was refused.
    pub(crate) fn by(&self, key: &str) -> Outcome<Result<MergeMethod, String>> {
        let Merge { desk, github, read } = *self;
        let request = MergeRequest {
            pr: URL.parse()?,
            sha: HEAD.parse()?,
            unnamed: None,
            read: read.map(Reading::from),
            decision: None,
            reverts: None,
        };
        let mut co = desk.co(key);
        let attempt = co
            .merge(github.merging(), slice::from_ref(&request), |_, _| ())
            .next()
            .ok_or("the attempt")?;
        let refused = attempt.merged.err().map(|refused| refused.to_string());
        let merges = github.merged.lock().map_err(|_| "the merges")?.clone();
        match (refused, merges.as_slice()) {
            (None, [(url, head, method)]) if url == URL && head == HEAD => {
                Ok(Ok(*method))
            }
            (Some(why), []) => Ok(Err(why)),
            (refused, merges) => Err(format!("{refused:?} with {merges:?}").into()),
        }
    }
}

#[test]
fn an_owner_of_the_gate_merges_at_the_head_it_names_by_the_repos_method() -> Outcome {
    let desk = Desk::open()?.approved(URL)?;
    for key in ["manager", "team-lead"] {
        assert_eq!(
            Merge {
                desk: &desk,
                github: &github(),
                read: None
            }
            .by(key)?,
            Ok(MergeMethod::Squash)
        );
    }
    Ok(())
}

/// Break: drop the owners from `may_merge`, and the developer merges its own PR.
#[test]
fn a_member_that_owns_no_merge_gate_merges_nothing() -> Outcome {
    let desk = Desk::open()?.later();
    let why = Merge {
        desk: &desk,
        github: &github(),
        read: Some(LATER.parse()?),
    }
    .by("developer")?
    .unwrap_err();
    assert!(
        why.contains("this belongs to team-lead or code-owner or manager"),
        "{why}"
    );
    let why = Merge {
        desk: &desk,
        github: &github(),
        read: Some(LATER.parse()?),
    }
    .by("stranger")?
    .unwrap_err();
    assert!(why.contains("is not a member of"), "{why}");
    Ok(())
}

/// Each refusal stands with `--read` too.
#[test]
fn a_pr_that_must_not_merge_is_refused_whatever_its_merger_read() -> Outcome {
    let desk = Desk::open()?.approved(URL)?.later();
    let stacked: PullRequestRef = pr!(8).parse()?;
    let mut vetoed = github();
    vetoed.posted.insert(
        URL.to_owned(),
        vec![
            review(1, ReviewState::Approved),
            review(2, ReviewState::ChangesRequested),
            review(3, ReviewState::Commented),
        ],
    );
    for (github, says) in [
        (
            with(|_, merge, _| merge.state = PrState::Merged)?,
            "is merged",
        ),
        (
            with(|ci, _, _| ci.head = commit_id(&"b".repeat(40)))?,
            "read what changed first",
        ),
        (with(|ci, _, _| ci.draft = true)?, "is a draft"),
        (
            with(|_, merge, _| merge.stacked_on = Some(stacked.clone()))?,
            "merges after",
        ),
        (
            with(|ci, merge, _| {
                ci.base = "t010-merged".to_owned();
                merge.base = "next".to_owned();
            })?,
            "would merge into t010-merged",
        ),
        (
            with(|_, merge, _| merge.status = MergeStatus::Unknown)?,
            "run it again",
        ),
        (
            with(|_, merge, _| merge.status = MergeStatus::Dirty)?,
            "conflicts",
        ),
        (vetoed, "bo asked for changes"),
    ] {
        let why = Merge {
            desk: &desk,
            github: &github,
            read: Some(LATER.parse()?),
        }
        .by("manager")?
        .unwrap_err();
        assert!(why.contains(says), "{says}: {why}");
    }
    Ok(())
}

/// Break: list GitHub's block beside the person it stands for, and one cause makes two stops.
#[test]
fn a_persons_changes_request_is_one_stop_and_names_them() -> Outcome {
    let desk = Desk::open()?.approved(URL)?.later();
    let mut github = with(|_, merge, _| {
        merge.status = MergeStatus::Blocked;
        merge.decision = Some(ReviewDecision::ChangesRequested);
    })?;
    let request = MergeRequest {
        pr: URL.parse()?,
        sha: HEAD.parse()?,
        unnamed: None,
        read: Some(LATER.parse()?),
        decision: None,
        reverts: None,
    };
    let mut co = desk.co("manager");
    for says in ["does not merge: changes requested", "bo asked for changes"] {
        let state = co.state(&github, &request.pr)?;
        let stops = co.stops(&github, &request, &state)?;
        let [stop] = stops.as_slice() else {
            return Err(format!("{stops:?}").into());
        };
        assert!(
            says.starts_with("does") == (stop.kind == StopKind::Rule)
                && stop.why.contains(says),
            "{stop:?}"
        );
        github.posted.insert(
            URL.to_owned(),
            vec![review(1, ReviewState::ChangesRequested)],
        );
    }
    Ok(())
}

/// GitHub tells an App that may not write workflows that a request with one is blocked: where every check its rules
/// require passed, the start asks GitHub with the login that merges. Breaks, each in turn: stop at that word, merge while a check runs or where none is required, or tell a
/// refusal at the start in other words than GitHub's.
#[test]
fn a_block_that_the_checks_deny_leaves_the_merge_to_its_start() -> Outcome {
    let desk = Desk::open()?.approved(URL)?;
    let blocked = |passed: &[&str], required: &[&str]| {
        with(|ci, merge, _| {
            let names = |names: &[&str]| {
                names
                    .iter()
                    .map(|name| (*name).to_owned())
                    .collect::<Vec<_>>()
            };
            ci.passed = names(passed);
            ci.required = names(required);
            merge.status = MergeStatus::Blocked;
            merge.decision = Some(ReviewDecision::Approved);
        })
    };
    let merged = |github: &FakeGitHub| -> Outcome<Result<(), String>> {
        let request = MergeRequest {
            pr: URL.parse()?,
            sha: HEAD.parse()?,
            unnamed: None,
            read: None,
            decision: None,
            reverts: None,
        };
        let mut co = desk.co("manager");
        let attempt = co
            .merge(github.merging(), slice::from_ref(&request), |_, _| ())
            .next();
        let merged = attempt.ok_or("the attempt")?.merged;
        Ok(merged.map(|_| ()).map_err(|why| why.to_string()))
    };
    let stopped = "does not merge: a required check";
    for (passed, required) in [(&[][..], &["ci"][..]), (&["ci"], &[])] {
        let why = merged(&blocked(passed, required)?)?.unwrap_err();
        assert!(why.contains(stopped), "{passed:?} {required:?}: {why}");
    }
    let mut denied = blocked(&["ci"], &["ci"])?;
    let why = merged(&denied)?.unwrap_err();
    assert!(
        why.contains("a rule holds it back") && !why.contains(stopped),
        "{why}"
    );
    denied.unblocked = true;
    assert_eq!(merged(&denied)?, Ok(()));
    Ok(())
}

/// Break: tell nothing of the run, and a change of these files merges with no word that nobody ran its tests; take the
/// missing run for a stop that stands, and it does not merge.
#[test]
fn a_merge_tells_the_run_no_line_names_and_goes_on() -> Outcome {
    let desk = Desk::open()?.approved(URL)?;
    let cases = [
        ("build/checks.toml", None, Some(RUN)),
        ("build/checks.toml", Some(vec![RUN.to_owned()]), Some(RUN)),
        ("build/checks.toml", Some(Vec::new()), None),
        ("docs/flow.md", None, None),
    ];
    for (file, unnamed, told) in cases {
        let mut github = github();
        github.files.insert(URL.to_owned(), vec![file.to_owned()]);
        let request = MergeRequest {
            pr: URL.parse()?,
            sha: HEAD.parse()?,
            unnamed: unnamed.clone(),
            read: None,
            decision: None,
            reverts: None,
        };
        let mut co = desk.co("manager");
        let attempt = co
            .merge(github.merging(), slice::from_ref(&request), |_, _| ())
            .next();
        let merged = attempt.ok_or("the attempt")?.merged?;
        match (merged.told.as_slice(), told) {
            ([], None) => {}
            ([line], Some(told)) => assert!(line.contains(told), "{line}"),
            (lines, _) => return Err(format!("{file} {unnamed:?}: {lines:?}").into()),
        }
    }
    Ok(())
}

/// Break: return the list after its first stop, and it holds the draft alone.
#[test]
fn every_stop_of_a_merge_is_listed_with_what_lifts_it() -> Outcome {
    let desk = Desk::open()?.later();
    let mut github = with(|ci, merge, _| {
        ci.draft = true;
        ci.failing = vec!["lint".to_owned()];
        ci.state = Some(RollupState::Failure);
        merge.status = MergeStatus::Blocked;
        merge.decision = Some(ReviewDecision::ReviewRequired);
    })?;
    github.posted.insert(
        URL.to_owned(),
        vec![review(1, ReviewState::ChangesRequested)],
    );
    github
        .files
        .insert(URL.to_owned(), vec!["build/checks.toml".to_owned()]);
    let all = [
        (StopKind::Draft, "is a draft"),
        (StopKind::Approval, "needs an approval"),
        (StopKind::Veto { by_rule: false }, "bo asked for changes"),
        (StopKind::Review, "has no approval of its newest version"),
        (StopKind::Run, "holds the words `cargo test -p company`"),
        (StopKind::Checks, "these checks failed: lint"),
    ];
    for (read, expected) in [(None, &all[..]), (Some(LATER.parse()?), &all[..5])] {
        let request = MergeRequest {
            pr: URL.parse()?,
            sha: HEAD.parse()?,
            unnamed: None,
            read,
            decision: None,
            reverts: None,
        };
        let mut co = desk.co("manager");
        let state = co.state(&github, &request.pr)?;
        let stops = co.stops(&github, &request, &state)?;
        assert_eq!(stops.len(), expected.len(), "{stops:?}");
        for (stop, (kind, says)) in stops.iter().zip(expected) {
            assert!(
                stop.kind == *kind && stop.why.contains(says),
                "{says}: {stop:?}"
            );
        }
    }
    Ok(())
}

#[test]
fn a_persons_approval_after_their_changes_request_lifts_it() -> Outcome {
    let desk = Desk::open()?.approved(URL)?;
    let mut github = github();
    let reviews = vec![
        review(1, ReviewState::ChangesRequested),
        review(2, ReviewState::Approved),
    ];
    github.posted.insert(URL.to_owned(), reviews);
    assert!(
        Merge {
            desk: &desk,
            github: &github,
            read: None
        }
        .by("manager")?
        .is_ok()
    );
    Ok(())
}

/// Breaks, each in turn: count points from the last push, and the comment no reviewer approved after merges unseen; pass
/// one written in the second of the look; take a moment that has not come; count an edited one from when it was written.
#[test]
fn a_persons_point_newer_than_the_last_approval_stops_the_merge_until_read() -> Outcome {
    let desk = Desk::open()?.approved(URL)?.later();
    let merge = |at: &str, read: Option<&str>| -> Outcome<Result<MergeMethod, String>> {
        let note = comment(at)?;
        let github = with(|_, _, activity| {
            activity.pushed = Some(note.at);
            activity.notes = vec![note];
        })?;
        Merge {
            desk: &desk,
            github: &github,
            read: read.map(str::parse).transpose()?,
        }
        .by("manager")
    };
    assert_eq!(merge(LONG_AGO, None)?, Ok(MergeMethod::Squash));
    let why = merge(BETWEEN, None)?.unwrap_err();
    assert!(
        why.contains("> Please rename it")
            && why.ends_with(&format!("add --read {LATER}.")),
        "{why}"
    );
    assert_eq!(merge(BETWEEN, Some(LATER))?, Ok(MergeMethod::Squash));
    for (at, read) in [(LATER, LATER), (BETWEEN, AT), (BETWEEN, FAR_AHEAD)] {
        let why = merge(at, Some(read))?.unwrap_err();
        assert!(why.contains("> Please rename it"), "{at} {read}: {why}");
    }
    for (edited, read, merges) in [
        (BETWEEN, None, false),
        (BETWEEN, Some(LATER), true),
        (LATER, Some(LATER), false),
    ] {
        let note = Note {
            edited: Some(edited.parse()?),
            ..comment(LONG_AGO)?
        };
        let merged = Merge {
            desk: &desk,
            github: &with(|_, _, activity| activity.notes = vec![note])?,
            read: read.map(str::parse).transpose()?,
        }
        .by("manager")?;
        assert_eq!(
            merged.is_ok(),
            merges,
            "edited at {edited}, read {read:?}: {merged:?}"
        );
        assert!(
            merged
                .err()
                .is_none_or(|why| why.contains(&format!(", edited {edited}, {URL}")))
        );
    }
    Ok(())
}

/// Breaks, each in turn: pass a check that failed after the look, one that started after it, or one that never started; or
/// hold a merge for one that billing kept from starting.
#[test]
fn a_failed_running_or_unstarted_check_stops_the_merge_until_read() -> Outcome {
    let desk = Desk::open()?.approved(URL)?.later();
    let red = |started: bool, ended: Option<&str>| {
        let owed = ended.map(str::parse).transpose()?;
        with(|ci, merge, _| {
            merge.status = MergeStatus::Unstable;
            ci.state = Some(RollupState::Failure);
            ci.failing = vec!["lint".to_owned()];
            ci.last_owed = owed;
            ci.unstarted = ci.failing.iter().filter(|_| !started).cloned().collect();
        })
    };
    let running = |started: Option<&str>| {
        let owed = started.map(str::parse).transpose()?;
        with(|ci, _, _| {
            ci.state = Some(RollupState::Pending);
            ci.last_owed = owed;
        })
    };
    let why = Merge {
        desk: &desk,
        github: &red(true, None)?,
        read: None,
    }
    .by("manager")?
    .unwrap_err();
    assert!(why.contains("these checks failed: lint"), "{why}");
    let why = Merge {
        desk: &desk,
        github: &running(None)?,
        read: None,
    }
    .by("manager")?
    .unwrap_err();
    assert!(why.contains("checks still running"), "{why}");
    assert!(
        Merge {
            desk: &desk,
            github: &red(true, None)?,
            read: Some(LATER.parse()?)
        }
        .by("manager")?
        .is_ok()
    );
    let unstarted = |read: Option<&str>| {
        let read = read.map(str::parse).transpose()?;
        Merge {
            desk: &desk,
            github: &red(false, None)?,
            read,
        }
        .by("manager")
    };
    let why = unstarted(None)?.unwrap_err();
    assert!(why.contains("GitHub never started these: lint"), "{why}");
    assert!(unstarted(Some(LATER))?.is_ok());
    let refused = with(|ci, merge, _| {
        merge.status = MergeStatus::Unstable;
        ci.state = Some(RollupState::Failure);
        ci.failing = vec!["lint".to_owned()];
        ci.refused = ci.failing.clone();
    })?;
    let merged = Merge {
        desk: &desk,
        github: &refused,
        read: None,
    };
    assert!(merged.by("manager")?.is_ok());
    for (at, merges) in [(BETWEEN, true), (LATER, false)] {
        for github in [red(true, Some(at))?, running(Some(at))?] {
            let merged = Merge {
                desk: &desk,
                github: &github,
                read: Some(LATER.parse()?),
            }
            .by("manager")?;
            assert_eq!(merged.is_ok(), merges, "{at}: {merged:?}");
        }
    }
    let read = Merge {
        desk: &desk,
        github: &running(None)?,
        read: Some(LATER.parse()?),
    };
    assert!(read.by("manager")?.is_ok());
    Ok(())
}

/// Breaks, each in turn: ask to read a check that no rule requires; or tell nothing of it.
#[test]
fn a_check_that_no_rule_requires_is_told_and_holds_no_merge() -> Outcome {
    for (state, told) in [
        (RollupState::Failure, "these checks failed: browsers"),
        (RollupState::Pending, "checks still running"),
    ] {
        let desk = Desk::open()?.approved(URL)?.later();
        let github = with(|ci, merge, _| {
            merge.status = MergeStatus::Unstable;
            ci.state = Some(state);
            ci.required = vec!["ci".to_owned()];
            ci.passed = ci.required.clone();
            let browsers = vec!["browsers".to_owned()];
            match state {
                RollupState::Failure => ci.failing = browsers,
                _ => ci.running = browsers,
            }
        })?;
        let request = MergeRequest {
            pr: URL.parse()?,
            sha: HEAD.parse()?,
            unnamed: Some(Vec::new()),
            read: None,
            decision: None,
            reverts: None,
        };
        let mut co = desk.co("manager");
        let attempt = co
            .merge(github.merging(), slice::from_ref(&request), |_, _| ())
            .next();
        let merged = attempt.ok_or("the attempt")?.merged?;
        assert_eq!(merged.told, [told], "{state}");
    }
    Ok(())
}

/// Break: merge a head on which every check passed, though the one that tests it has not started; let the merger's
/// read lift that; or say nothing of it beside a check that failed.
#[test]
fn a_head_whose_tests_have_not_started_does_not_merge() -> Outcome {
    let desk = Desk::open()?.approved(URL)?.later();
    let checks = |passed: &[&str]| {
        let passed: Vec<String> = passed.iter().map(ToString::to_string).collect();
        with(|ci, _, _| (ci.passed, ci.tests) = (passed, vec!["ci".to_owned()]))
    };
    let merge = |github: &FakeGitHub, read| {
        Merge {
            desk: &desk,
            github,
            read,
        }
        .by("manager")
    };
    let untested = checks(&["DCO"])?;
    for read in [None, Some(LATER.parse()?)] {
        let why = merge(&untested, read)?.unwrap_err();
        assert!(why.contains("is not tested yet: ci."), "{why}");
    }
    let red = with(|ci, _, _| {
        ci.state = Some(RollupState::Failure);
        (ci.failing, ci.tests) = (vec!["format".to_owned()], vec!["ci".to_owned()]);
    })?;
    let why = merge(&red, Some(LATER.parse()?))?.unwrap_err();
    assert!(why.contains("is not tested yet: ci."), "{why}");
    assert!(merge(&checks(&["DCO", "ci"])?, None)?.is_ok());
    Ok(())
}

/// Breaks: merge a head that no server and no run of this computer tested; ask about one on which a check ran or that must
/// pass one; merge one of which no test is asked without a word; or leave out of `co pr state` what the merge stops at.
#[test]
fn a_request_without_any_check_merges_once_its_tests_passed() -> Outcome {
    let attempt =
        |desk: &Desk, github: &FakeGitHub| -> Outcome<(String, Option<String>)> {
            let request = MergeRequest {
                pr: URL.parse()?,
                sha: HEAD.parse()?,
                unnamed: None,
                read: None,
                decision: None,
                reverts: None,
            };
            let mut co = desk.co("manager");
            let mut attempts =
                co.merge(github.merging(), slice::from_ref(&request), |_, _| ());
            let Attempt { state, merged, .. } = attempts.next().ok_or("the attempt")?;
            let told = state.ok_or("where it stood")?.to_string();
            Ok((told, merged.err().map(|why| why.to_string())))
        };
    let desk = Desk::open()?.approved(URL)?;
    let bare = || with(|ci, _, _| ci.state = None);
    let why = "its files ask for a run of `make test`, and none ended on them.";
    desk.tests.0.replace(Tested::Owed(why.to_owned()));
    let (told, refused) = attempt(&desk, &bare()?)?;
    assert!(told.contains(&format!("\ntests: {why}\n")), "{told}");
    let refused = refused.ok_or("it merged untested")?;
    assert!(refused.contains(why), "{refused}");
    let asked = desk.tests.1.take();
    assert!(!asked.is_empty());
    for head in asked {
        assert_eq!((head.pr, head.sha), (URL.parse()?, HEAD.parse()?));
        assert_eq!(head.task.as_ref(), Some(&desk.task));
        assert!(!head.fork);
    }

    let (told, refused) = attempt(&desk, &github())?;
    assert_eq!(refused, None, "a check ran");
    assert!(!told.contains("\ntests: "), "{told}");
    let waits = with(|ci, _, _| {
        (ci.state, ci.required) = (None, vec!["ci".to_owned()]);
    })?;
    let (told, _) = attempt(&desk, &waits)?;
    assert!(!told.contains("\ntests: "), "{told}");
    assert_eq!(desk.tests.1.take(), []);

    desk.tests.0.replace(Tested::Passed {
        runs: vec![7],
        left: None,
    });
    let (told, refused) = attempt(&desk, &bare()?)?;
    assert_eq!(refused, None);
    assert!(
        told.contains("\ntests: passed on its files: run 7\n"),
        "{told}"
    );

    let desk = Desk::open()?.asking_no_run()?.approved(URL)?;
    let (told, refused) = attempt(&desk, &bare()?)?;
    assert_eq!(refused, None);
    assert!(
        told.contains("\ntests: no test was asked: no row "),
        "{told}"
    );
    Ok(())
}

#[test]
fn red_checks_github_names_none_of_stop_the_merge_until_read() -> Outcome {
    let desk = Desk::open()?.approved(URL)?.later();
    let red = with(|ci, _, _| ci.state = Some(RollupState::Error))?;
    let merge = |read| {
        Merge {
            desk: &desk,
            github: &red,
            read,
        }
        .by("manager")
    };
    let why = merge(None)?.unwrap_err();
    assert!(why.contains("its checks failed"), "{why}");
    assert!(merge(Some(LATER.parse()?))?.is_ok());
    Ok(())
}

/// Break: let `State::counted` give every last verdict, and both cases turn.
#[test]
fn a_verdict_beside_the_seats_neither_stops_a_merge_nor_answers_a_persons_point()
-> Outcome {
    let mut merges = Vec::new();
    for (decision, notes) in [
        (Decision::Changes, Vec::new()),
        (Decision::Approve, vec![comment(BETWEEN)?]),
    ] {
        let desk = Desk::open()?.approved(URL)?.later();
        let beside = Verdict {
            sha: Some(commit_id(HEAD)),
            beside: Some("takes no reviews (a word)".to_owned()),
            ..verdict_of("developer", decision)
        };
        desk.write_as("developer", beside)?;
        let github = with(|_, _, activity| activity.notes = notes)?;
        let merge = Merge {
            desk: &desk,
            github: &github,
            read: None,
        };
        let merged = merge.by("team-lead")?;
        merges.push(merged.map_err(|why| why.contains("> Please rename it")));
    }
    assert_eq!(merges, [Ok(MergeMethod::Squash), Err(true)]);
    Ok(())
}

/// Break: pass a reviewer's changes recorded after the look.
#[test]
fn the_managers_changes_at_the_head_hold_the_merge_and_any_others_stop_it_until_read()
-> Outcome {
    let read = Some(LATER.parse()?);
    for (role, sha, since, read, says) in [
        (
            "manager",
            HEAD,
            false,
            read,
            Some("the manager asked for changes on"),
        ),
        ("manager", OLD, false, None, Some("at an older head")),
        ("manager", OLD, false, read, None),
        ("developer", HEAD, false, None, Some("at this head")),
        ("developer", HEAD, false, read, None),
        ("developer", HEAD, true, read, Some("at this head")),
    ] {
        let desk = Desk::open()?.approved(URL)?;
        let desk = if since { desk.later() } else { desk };
        let changes = Verdict {
            sha: Some(commit_id(sha)),
            ..verdict_of(role, Decision::Changes)
        };
        desk.write_as(role, changes)?;
        let desk = desk.later();
        let github = github();
        let merge = Merge {
            desk: &desk,
            github: &github,
            read,
        };
        match (merge.by("team-lead")?, says) {
            (Err(why), Some(says)) => assert!(why.contains(says), "{why}"),
            (Ok(_), None) => {}
            (merged, says) => return Err(format!("{merged:?}, not {says:?}").into()),
        }
    }
    Ok(())
}

impl Desk {
    /// PR 9's stops at [`HEAD`] for a merger that read what it had to, the files it changes being `files`.
    fn stops(&self, carry: Option<MainMerge>, files: &[&str]) -> Outcome<Vec<String>> {
        let mut github = github();
        let files = files.iter().map(|path| (*path).to_owned()).collect();
        github.files.insert(URL.to_owned(), files);
        let request = MergeRequest {
            pr: URL.parse()?,
            sha: HEAD.parse()?,
            unnamed: None,
            read: Some(LATER.parse()?),
            decision: None,
            reverts: None,
        };
        let mut co = self.co("manager");
        co.carry = Box::new(carry);
        let state = co.state(&github, &request.pr)?;
        let stops = co.stops(&github, &request, &state)?;
        Ok(stops.into_iter().map(|stop| stop.why).collect())
    }
}

/// A daemon that is down.
pub(crate) struct Down;

impl Daemon for Down {
    fn ask_line(
        &self,
        _: &str,
        _: &RawValue,
        _: Duration,
    ) -> Result<Box<RawValue>, Unanswered> {
        Err(Unanswered::NotRunning)
    }
}

impl Down {
    /// What an act on PR 9 that rests on an approval says without the daemon.
    pub(crate) fn unknown() -> String {
        format!(
            "which earlier verdicts count on {URL} at {HEAD} is not known: co's daemon did not tell it"
        )
    }
}

/// The carry of a merge of main: [`HEAD`] of PR 9 carries [`OLD`]. `on_base`: its base holds the one that each verdict was
/// given on.
pub(crate) struct MainMerge {
    pub(crate) on_base: bool,
}

impl Carries for MainMerge {
    type Error = CarryError;

    fn heads(&mut self, url: &PullRequestRef, sha: &Sha) -> Result<Vec<Sha>, CarryError> {
        let carried = *url == pull(URL) && sha.as_str() == HEAD;
        Ok(carried.then(|| commit_id(OLD)).into_iter().collect())
    }

    fn kept(
        &mut self,
        _url: &PullRequestRef,
        _sha: &Sha,
        _verdict: &Verdict,
    ) -> Result<bool, CarryError> {
        Ok(false)
    }

    fn on_base(
        &mut self,
        _url: &PullRequestRef,
        _verdict: &Verdict,
    ) -> Result<bool, CarryError> {
        Ok(self.on_base)
    }

    fn reads_on(
        &mut self,
        _url: &PullRequestRef,
        _before: &Verdict,
        _after: &Verdict,
    ) -> Result<bool, CarryError> {
        Ok(true)
    }

    fn hold(&mut self, _held: bool) {}

    fn expect(&mut self, _urls: &[&PullRequestRef]) {}

    fn told(&mut self, _: &PullRequestRef, _: &Tips, _: Duration) {}
}

/// Why PR 9 stops for the approves of `positions`.
fn lacks(positions: &str) -> [String; 1] {
    [format!(
        "{URL} has no approval of its newest version by {positions}."
    )]
}

/// Breaks, each in turn: refuse it, tell nothing, or name first what every PR needs.
#[test]
fn a_missing_review_is_told_and_the_pr_merges() -> Outcome {
    let desk = Desk::open()?;
    let needs = ["developer", "team-lead", "release-operator"];
    desk.write_as("peer", approve(URL, "developer", &needs))?;
    let mut github = github();
    github
        .files
        .insert(URL.to_owned(), vec!["deploy/app.yaml".to_owned()]);
    let request = MergeRequest {
        pr: URL.parse()?,
        sha: HEAD.parse()?,
        unnamed: None,
        read: None,
        decision: None,
        reverts: None,
    };
    let mut co = desk.co("manager");
    let mut attempts = co.merge(github.merging(), slice::from_ref(&request), |_, _| ());
    let Attempt { state, merged, .. } = attempts.next().ok_or("the attempt")?;
    let told = state.ok_or("where it stood")?.to_string();
    assert!(merged.is_ok(), "{merged:?}");
    assert!(
        told.contains("\nmissing: no approval of its newest version by release-operator, team-lead\n"),
        "{told}"
    );
    Ok(())
}

/// Break: tell the missing review alone, and the only member of a company waits for a reviewer who never comes.
#[test]
fn a_missing_review_names_the_owners_yes_where_one_member_works() -> Outcome {
    let desk = Desk::open()?;
    desk.hire("developer", "developer", "claude")?;
    let yes = format!("co yes {URL} --sha {HEAD}");
    let stops = desk.stops(None, &["docs/flow.md"])?;
    assert!(stops.iter().any(|stop| stop.ends_with(&yes)), "{stops:?}");
    Ok(())
}

/// Break: push no stop of the kind `Review`, and whoever asks for the stops hears of no missing auditor.
#[test]
fn a_review_the_change_needs_is_a_stop_until_it_approves() -> Outcome {
    let desk = Desk::open()?.audited("docs/**")?;
    let needs = ["developer", "team-lead", "security-auditor"];
    let none = format!("{URL} has no approval of its newest version.");
    assert_eq!(desk.stops(None, &["docs/flow.md"])?, [none]);
    for (key, role, left) in [
        ("peer", "developer", "security-auditor, team-lead"),
        ("team-lead", "team-lead", "security-auditor"),
    ] {
        desk.write_as(key, approve(URL, role, &needs))?;
        assert_eq!(desk.stops(None, &["docs/flow.md"])?, lacks(left));
    }
    desk.write_as("security-auditor", approve(URL, "security-auditor", &needs))?;
    assert_eq!(desk.stops(None, &["docs/flow.md"])?, [""; 0]);
    Ok(())
}

/// Break: go by what the verdicts wrote down where GitHub does not tell the files, and a review that the settings ask for
/// since is passed over.
#[test]
fn a_merge_whose_files_were_not_read_is_refused() -> Outcome {
    let desk = Desk::open()?.approved(URL)?;
    let mut github = github();
    let files = mem::take(&mut github.files);
    let request = MergeRequest {
        pr: URL.parse()?,
        sha: HEAD.parse()?,
        unnamed: None,
        read: Some(LATER.parse()?),
        decision: None,
        reverts: None,
    };
    let mut co = desk.co("manager");
    let state = co.state(&github, &request.pr)?;
    // It answers again before the merge looks.
    github.files = files;
    let refused = co
        .stops(&github, &request, &state)
        .err()
        .ok_or("no refusal")?;
    let why = refused.to_string();
    assert!(why.contains("its files were not read"), "{why}");
    Ok(())
}

/// The caller of the reviewers goes by the settings of now too. Breaks: go by what the verdicts wrote down, and a request
/// merges without a review that the settings ask for since, or waits for one that nobody is called to any more.
#[test]
fn a_merge_waits_for_the_reviews_that_the_settings_ask_for_now() -> Outcome {
    let stops = |desk: &Desk| desk.stops(None, &["docs/flow.md"]);
    let desk = Desk::open()?.approved(URL)?;
    let more = ["developer", "team-lead", "architect"];
    desk.write_as("peer", approve(URL, "developer", &more))?;
    assert_eq!(stops(&desk)?, [""; 0], "nobody is called to it any more");

    let desk = Desk::open()?.approved(URL)?.also_reviewed_by("architect");
    assert_eq!(stops(&desk)?, lacks("architect"));
    Ok(())
}

/// What a merge line's sender reads, in a task whose author may stand for the reviews every PR needs. Break: count the
/// author's own approve, or let that rule lift the developer's review.
#[test]
fn a_place_is_empty_until_another_member_approves_there() -> Outcome {
    let task = Desk::open()?.task;
    let desk = Desk::open()?.on_own_checks(vec![&task])?;
    let needs = ["developer", "team-lead"];
    let empty = || -> Outcome<Option<String>> {
        let empty = desk.co("developer").empty_places(
            &github(),
            &URL.parse()?,
            &commit_id(HEAD),
        )?;
        Ok(empty.map(|groups| Turn::positions(&groups)))
    };
    assert_eq!(empty()?, None);
    for (key, role, left) in [
        ("developer", "developer", "developer, team-lead"),
        ("team-lead", "team-lead", "developer"),
        ("peer", "developer", ""),
    ] {
        desk.write_as(key, approve(URL, role, &needs))?;
        assert_eq!(empty()?.as_deref(), Some(left), "{key}");
    }
    Ok(())
}

/// Break: count the approves given at the head alone; or take what the PR needs from the entries there alone.
#[test]
fn approves_a_merge_of_main_carries_count_with_the_checks_they_say() -> Outcome {
    let desk = Desk::open()?;
    for (key, role) in [("peer", "developer"), ("team-lead", "team-lead")] {
        let approve = Verdict {
            sha: Some(commit_id(OLD)),
            checks: vec!["on-staging".to_owned()],
            ..approve(URL, role, &["developer", "team-lead"])
        };
        desk.write_as(key, approve)?;
    }
    assert_eq!(desk.stops(None, &["docs/flow.md"])?.len(), 1);
    assert_eq!(
        desk.stops(Some(MainMerge { on_base: true }), &["docs/flow.md"])?,
        [""; 0]
    );
    let mut co = desk.co("manager");
    co.carry = Box::new(MainMerge { on_base: true });
    let approved = co.state(&github(), &URL.parse()?)?.approved;
    assert!(
        approved.said.holds("team-lead", "on-staging")
            && !approved.said.holds("architect", "on-staging")
    );
    Ok(())
}

/// Break: count no earlier approval in place of the refusal, and the merge asks for reviews that were given.
#[test]
fn a_merge_without_the_daemon_is_refused_with_what_is_not_known() -> Outcome {
    let desk = Desk::open()?;
    desk.write_as("team-lead", approve(URL, "team-lead", &["team-lead"]))?;
    let mut co = desk.co("manager");
    co.carry = Box::new(Lent::new(&Down, Carry::monotonic()).anew());
    let why = co
        .state(&github(), &URL.parse()?)
        .expect_err("no answer came")
        .to_string();
    assert!(why.contains(&Down::unknown()), "{why}");
    Ok(())
}

/// Breaks, each in turn: lift the reviews by any approve; in any task; lift every group; lift those a path
/// or a tag asks for, or those alone that equal one of them.
#[test]
fn the_authors_approve_stands_for_the_reviews_every_pr_needs_where_the_table_names_its_task()
-> Outcome {
    let every = ["developer", "team-lead"];
    let task = Desk::open()?.task;
    let docs = ["docs/flow.md"];
    for (tasks, key, left) in [
        (vec![task.as_str()], "developer", None),
        (vec![task.as_str()], "peer", Some("team-lead")),
        (vec!["T-9999"], "developer", Some("developer, team-lead")),
        (vec![], "developer", Some("developer, team-lead")),
    ] {
        let desk = Desk::open()?.on_own_checks(tasks)?;
        desk.write_as(key, approve(URL, "developer", &every))?;
        let expected: Vec<String> = left.into_iter().flat_map(lacks).collect();
        assert_eq!(desk.stops(None, &docs)?, expected, "{key}");
    }
    let workflow = [".github/workflows/ci.yaml"];
    let needs = ["developer", "team-lead", "security-auditor"];
    let mut desk = Desk::open()?.on_own_checks(vec![&task])?;
    desk.write_as("developer", approve(URL, "developer", &needs))?;
    assert_eq!(desk.stops(None, &workflow)?, lacks("security-auditor"));
    for roles in [&["architect", "team-lead"][..], &["team-lead"]] {
        desk = desk.with_workflows_of(roles);
        assert_eq!(
            desk.stops(None, &workflow)?,
            lacks("security-auditor, team-lead"),
            "{roles:?}"
        );
    }
    let desk = Desk::open()?.on_own_checks(vec![&task])?;
    desk.write_as("developer", approve(URL, "developer", &every))?;
    let tagged = PrTagged {
        url: pull(URL).into(),
        importance: "design".to_owned(),
        groups: vec![vec!["architect".to_owned(), "team-lead".to_owned()]],
        holds: co_core::ScopePlaces::default(),
    };
    desk.write_as("team-lead", tagged)?;
    assert_eq!(desk.stops(None, &docs)?, lacks("team-lead"));
    Ok(())
}

/// Breaks: take the approve that a member gave as a peer for its author's word once the request is theirs; or name them
/// among those who approve.
#[test]
fn an_approve_from_before_the_request_was_theirs_stands_for_no_review() -> Outcome {
    let task = Desk::open()?.task;
    let desk = Desk::open()?.on_own_checks(vec![&task])?;
    let docs = ["docs/flow.md"];
    let needs = ["developer", "team-lead"];
    let link = PrLinked {
        url: pull(URL).into(),
        author: String::new(),
    };
    desk.write_as("peer", approve(URL, "developer", &needs))?;
    desk.write_as("peer", link)?;
    let approvers = || -> Outcome<usize> {
        let state = desk.co("manager").state(&github(), &pull(URL))?;
        Ok(state.approved.by.len())
    };
    assert_eq!(desk.stops(None, &docs)?, lacks("developer, team-lead"));
    assert_eq!(approvers()?, 0);
    desk.write_as("peer", approve(URL, "developer", &needs))?;
    assert_eq!(desk.stops(None, &docs)?, [""; 0]);
    assert_eq!(approvers()?, 1);
    Ok(())
}

/// Break: leave the pinned lines out of `OwnChecks::whatever_it_changes`.
#[test]
fn the_authors_approve_never_stands_for_the_review_of_a_pinned_line() -> Outcome {
    let task = Desk::open()?.task;
    let desk = Desk::open()?
        .on_own_checks(vec![&task])?
        .with_a_line_pinned(REPO, "docs/site.toml", SECOND_REPO, &["team-lead"])?;
    desk.write_as("developer", approve(URL, "developer", &["team-lead"]))?;
    let unproven = "since its pinned line's fact fails: it changes more than the `commit` line of docs/site.toml";
    let [lacks] = lacks("team-lead");
    let lacks = lacks.replace("team-lead.", &format!("team-lead, {unproven}."));
    assert_eq!(desk.stops(None, &["docs/site.toml"])?, [lacks]);
    assert_eq!(desk.stops(None, &["docs/flow.md"])?, [""; 0]);
    Ok(())
}

/// Break: ask the first task that links the PR alone, or take a closed one.
#[test]
fn the_authors_approve_stands_for_no_review_once_its_task_closed_or_another_links_the_pr()
-> Outcome {
    let task = Desk::open()?.task;
    let desk = || -> Outcome<Desk> {
        let desk = Desk::open()?.on_own_checks(vec![&task])?;
        desk.write_as(
            "developer",
            approve(URL, "developer", &["developer", "team-lead"]),
        )?;
        Ok(desk)
    };
    let docs = ["docs/flow.md"];
    let closed = desk()?;
    closed.write_as("manager", step(Step::Done, "stopped: dry run"))?;
    assert_eq!(closed.stops(None, &docs)?, lacks("developer, team-lead"));
    let shared = desk()?;
    assert_eq!(shared.stops(None, &docs)?, [""; 0]);
    let linked = PrLinked {
        url: pull(URL).into(),
        author: String::new(),
    };
    shared.write_to(&shared.open_task("Another")?, "developer", linked)?;
    assert_eq!(shared.stops(None, &docs)?, lacks("developer, team-lead"));
    Ok(())
}

/// Break: drop `company_merges` from `mergeable`, and the refusal names the missing task instead.
#[test]
fn a_repo_the_owner_merges_and_a_pr_no_task_links_are_refused() -> Outcome {
    let desk = Desk::open()?;
    for (url, says) in [
        (
            format!("https://github.com/{SECOND_REPO}/pull/4"),
            format!(
                "{OWNER} merges https://github.com/{SECOND_REPO}/pull/4 (build/approvals.toml): alerts/a.yaml: "
            ),
        ),
        (pr!(4).to_owned(), "no task links".to_owned()),
    ] {
        let mut github = github();
        let ci = github.ci.remove(URL).ok_or("PR 9's checks")?;
        let merge = github.merge_state.remove(URL).ok_or("PR 9's merge state")?;
        let activity = github.activities.remove(URL).ok_or("PR 9's activity")?;
        github.ci.insert(url.clone(), ci);
        github.merge_state.insert(url.clone(), merge);
        github.activities.insert(url.clone(), activity);
        github
            .files
            .insert(url.clone(), vec!["alerts/a.yaml".to_owned()]);
        let pr: PullRequestRef = url.parse()?;
        let mut co = desk.co("manager");
        let state = co.state(&github, &pr)?;
        let request = MergeRequest {
            pr,
            sha: HEAD.parse()?,
            unnamed: None,
            read: Some(LATER.parse()?),
            decision: None,
            reverts: None,
        };
        let why = co
            .mergeable(&github, &request, &state)
            .err()
            .ok_or("a refusal")?;
        assert!(why.to_string().contains(&says), "{why}");
        assert_eq!(
            co.stops(&github, &request, &state)?,
            [],
            "who may merge is no stop of the PR"
        );
    }
    Ok(())
}

/// Where the owner merges, the company merges a routine change, and one its table asks a reviewer about once that
/// reviewer's last verdict approves this head and says so. Break: ask `merger_of` alone, take the check at any head or
/// of any decision, keep an earlier verdict beside the last one, or judge a list GitHub may have cut short.
#[test]
fn a_routine_change_merges_in_the_owners_repo_and_an_asked_one_once_its_check_is_said()
-> Outcome {
    let url = format!("https://github.com/{SECOND_REPO}/pull/4");
    let desk = Desk::open()?.with_second_repo()?;
    let linked = PrLinked {
        url: pull(&url).into(),
        author: String::new(),
    };
    desk.write_as("developer", linked)?;
    let desk = desk.approved(&url)?;
    let refusal = |path: &str, listed: usize| -> Outcome<Option<String>> {
        let mut github = github();
        let ci = github.ci.remove(URL).ok_or("PR 9's checks")?;
        let merge = github.merge_state.remove(URL).ok_or("PR 9's merge state")?;
        let activity = github.activities.remove(URL).ok_or("PR 9's activity")?;
        github.ci.insert(url.clone(), ci);
        github.merge_state.insert(url.clone(), merge);
        github.activities.insert(url.clone(), activity);
        github
            .files
            .insert(url.clone(), vec![path.to_owned(); listed]);
        let request = MergeRequest {
            pr: url.parse()?,
            sha: HEAD.parse()?,
            unnamed: None,
            read: Some(LATER.parse()?),
            decision: None,
            reverts: None,
        };
        let mut co = desk.co("manager");
        let state = co.state(&github, &request.pr)?;
        let refused = co.mergeable(&github, &request, &state).err();
        Ok(refused.map(|why| why.to_string()))
    };
    assert_eq!(refusal("docs/flow.md", 1)?, None);
    let cut = refusal("docs/flow.md", PR_FILES)?.ok_or("a list at the cap merged")?;
    assert!(
        cut.contains("GitHub does not list every file it changes"),
        "{cut}"
    );
    let live = "live/shop.yaml";
    let said = |role: &str, decision, sha: &str, check: &str| Verdict {
        subject: subject(&url).into(),
        sha: Some(commit_id(sha)),
        checks: vec![check.to_owned()],
        ..verdict_of(role, decision)
    };
    for (role, decision, sha, check, merges) in [
        ("developer", Decision::Approve, HEAD, "on-staging", false),
        ("team-lead", Decision::Approve, OLD, "on-staging", false),
        ("team-lead", Decision::Changes, HEAD, "on-staging", false),
        ("team-lead", Decision::Approve, HEAD, "on staging", false),
        ("team-lead", Decision::Approve, HEAD, "on-staging", true),
        ("team-lead", Decision::Approve, HEAD, "", false),
    ] {
        desk.write_as(role, said(role, decision, sha, check))?;
        match (refusal(live, 1)?, merges) {
            (None, true) => {}
            (Some(why), false) => assert!(why.contains("--checks on-staging"), "{why}"),
            (refused, _) => {
                return Err(
                    format!("{role} {decision:?} {sha} {check}: {refused:?}").into()
                );
            }
        }
    }
    Ok(())
}

/// GitHub may show a merge only seconds later. Breaks: start it again while it is not shown, and `starts` is 2; take the
/// first look for the end, and the one shown next is told as unknown; leave out whose login it shows; tell the last look
/// alone, and what the start met is lost; keep its line breaks, and whoever reads the last line misses the reason.
#[test]
fn a_merge_is_started_once_and_then_read_until_github_tells() -> Outcome {
    let unknown = |until| Seen::Unknown {
        why: "GitHub did not answer".to_owned(),
        until,
    };
    let late = Some(FAR_AHEAD.parse::<At>()?);
    let done = Seen::Done {
        link: Some(URL.to_owned()),
        by: Some("bo".to_owned()),
    };
    let shown = Answers::of([unknown(late), unknown(late), done]);
    assert_eq!(shown.merged()?, Ok(Some("bo".to_owned())));
    assert_eq!(shown.starts.get(), 1);

    for looks in [vec![unknown(late); 3], vec![unknown(None)]] {
        let never = Answers::of(looks);
        let why = never.merged()?.expect_err("nobody knows");
        assert_eq!(
            why,
            format!(
                "whether {URL} merged is not known: GitHub did not answer. `co pr state {URL}` tells."
            )
        );
        assert_eq!(never.starts.get(), 1);
        assert!(
            never.seen.borrow().is_empty(),
            "it was asked for less often"
        );
    }

    let nothing = Seen::Unknown {
        why: "GitHub shows nothing of it yet".to_owned(),
        until: late,
    };
    let met = Seen::Unknown {
        why: "GitHub refused it:\nserver error".to_owned(),
        until: late,
    };
    let failed = Answers::of([met, nothing.clone(), nothing]);
    let why = failed.merged()?.expect_err("nobody knows");
    assert_eq!(
        why,
        format!(
            "whether {URL} merged is not known: GitHub refused it: server error; then: GitHub shows nothing of it yet. \
             `co pr state {URL}` tells."
        )
    );

    let not = Answers::of([Seen::NotDone {
        why: "it goes into release now, not into main".to_owned(),
    }]);
    let why = not.merged()?.expect_err("not merged");
    assert_eq!(
        why,
        format!("{URL} is not merged as asked: it goes into release now, not into main.")
    );
    Ok(())
}

/// What a merge asks of the company is answered before it starts, and the answer is kept however it ends. Breaks: start it
/// without an answer; or keep the answer once the merge is done.
#[test]
fn a_merge_that_asks_something_starts_once_that_is_answered() -> Outcome {
    let desk = Desk::open()?.approved(URL)?;
    let request = MergeRequest {
        pr: URL.parse()?,
        sha: HEAD.parse()?,
        unnamed: None,
        read: None,
        decision: None,
        reverts: None,
    };
    let done = || Seen::Done {
        link: None,
        by: None,
    };
    let unknown = || Seen::Unknown {
        why: "GitHub does not answer".to_owned(),
        until: None,
    };
    for (said, seen, starts, kept) in [
        (None, done(), 0, 0),
        (Some("named it"), unknown(), 1, 1),
        (Some("named it"), done(), 1, 1),
    ] {
        let asks = Answered::by(said);
        let github = Answers::of([seen]);
        let by = Merging {
            asks: Some(&asks),
            ..github.merging()
        };
        let mut co = desk.co("manager");
        let attempt = co.merge(by, slice::from_ref(&request), |_, _| ()).next();
        let merged = attempt.ok_or("the attempt")?.merged;
        assert_eq!(github.starts.get(), starts, "{said:?}: {merged:?}");
        assert_eq!(asks.kept.borrow().len(), kept, "{said:?}: {merged:?}");
    }
    Ok(())
}

/// Break: start the merge all the same, or don't say that nothing merged.
#[test]
fn a_merge_whose_answer_is_not_kept_does_not_start() -> Outcome {
    let desk = Desk::open()?.approved(URL)?;
    let request = MergeRequest {
        pr: URL.parse()?,
        sha: HEAD.parse()?,
        unnamed: None,
        read: None,
        decision: None,
        reverts: None,
    };
    let asks = Answered {
        full: true,
        ..Answered::by(Some("named it"))
    };
    let github = Answers::of([]);
    let by = Merging {
        asks: Some(&asks),
        ..github.merging()
    };
    let mut co = desk.co("manager");
    let attempt = co.merge(by, slice::from_ref(&request), |_, _| ()).next();
    let why = attempt.ok_or("the attempt")?.merged.expect_err("no answer");
    assert_eq!(
        why.to_string(),
        format!("{URL} is not merged: its answer is not kept: the disk is full")
    );
    assert_eq!(github.starts.get(), 0);
    Ok(())
}

/// The doer's own look comes later than the read of the stops, and an account marks a draft ready to merge it. Break:
/// leave the draft of that look out, and a member merges what its author holds back.
#[test]
fn a_draft_at_the_last_look_is_not_started() -> Outcome {
    let drafted = Answers {
        draft: true,
        ..Answers::of([])
    };
    let why = drafted.merged()?.expect_err("a draft");
    assert_eq!(why, format!("{URL} is a draft: its author marks it ready."));
    assert_eq!(drafted.starts.get(), 0);
    Ok(())
}

/// Break: end at the first refusal, and PR 9 behind it does not merge; read each PR after the one before it merged, and
/// the reads and merges alternate.
#[test]
fn of_several_merges_one_refused_stops_no_other() -> Outcome {
    let desk = Desk::open()?.approved(URL)?;
    let github = github();
    let request = |pr: &str| -> Outcome<MergeRequest> {
        Ok(MergeRequest {
            pr: pr.parse()?,
            sha: HEAD.parse()?,
            unnamed: None,
            read: None,
            decision: None,
            reverts: None,
        })
    };
    let requests = [request(pr!(4))?, request(URL)?];
    let mut co = desk.co("manager");
    let attempts: Vec<Attempt<'_>> =
        co.merge(github.merging(), &requests, |_, _| ()).collect();
    let [unread, merged] = attempts.as_slice() else {
        return Err(format!("{attempts:?}").into());
    };
    assert_eq!(unread.request, &requests[0]);
    assert!(
        unread.state.is_none() && unread.merged.is_err(),
        "{unread:?}"
    );
    assert!(merged.state.is_some(), "{merged:?}");
    let method = merged.merged.as_ref().map(|merged| merged.method);
    assert!(matches!(method, Ok(MergeMethod::Squash)), "{merged:?}");
    assert_eq!(
        *github.merged.lock().map_err(|_| "the merges")?,
        [(URL.to_owned(), HEAD.to_owned(), MergeMethod::Squash)]
    );
    Ok(())
}

/// Two PRs GitHub still works out at the first reads, and what becomes of each once it was asked again.
struct Unsettled {
    desk: Desk,
    github: FakeGitHub,
}

impl Unsettled {
    /// The link of the second PR.
    const OTHER: &str = pr!(10);

    /// GitHub knows whether PR 9 merges only after its first `reads` answers, and of the second PR after two.
    fn open(reads: usize) -> Outcome<Unsettled> {
        let desk = Desk::open()?.approved(URL)?;
        desk.write_as(
            "developer",
            PrLinked {
                url: pull(Self::OTHER).into(),
                author: String::new(),
            },
        )?;
        let desk = desk.approved(Self::OTHER)?;
        let mut github = github();
        let ci = github.ci.get(URL).ok_or("PR 9's checks")?.clone();
        let merge = github
            .merge_state
            .get(URL)
            .ok_or("PR 9's merge state")?
            .clone();
        let activity = github.activities.get(URL).ok_or("PR 9's activity")?.clone();
        let files = github.files.get(URL).ok_or("PR 9's files")?.clone();
        github.ci.insert(Self::OTHER.to_owned(), ci);
        github.activities.insert(Self::OTHER.to_owned(), activity);
        github.files.insert(Self::OTHER.to_owned(), files);
        let unknown = MergeState {
            status: MergeStatus::Unknown,
            ..merge.clone()
        };
        github
            .merge_state
            .insert(Self::OTHER.to_owned(), merge.clone());
        let first = BTreeMap::from([
            (URL.to_owned(), unknown.clone()),
            (Self::OTHER.to_owned(), unknown),
        ]);
        let mut firsts = vec![first; reads];
        for asked in firsts.iter_mut().skip(2) {
            asked.insert(Self::OTHER.to_owned(), merge.clone());
        }
        github.merge_states_first = Mutex::new(firsts.into());
        Ok(Unsettled { desk, github })
    }

    /// Why each PR did not merge, the first before the second.
    fn refusals(&self) -> Outcome<Vec<Option<String>>> {
        self.refusals_of([URL, Self::OTHER])
    }

    /// Why each of `prs` did not merge, in their order.
    fn refusals_of(&self, prs: [&str; 2]) -> Outcome<Vec<Option<String>>> {
        let request = |pr: &str| -> Outcome<MergeRequest> {
            Ok(MergeRequest {
                pr: pr.parse()?,
                sha: HEAD.parse()?,
                unnamed: None,
                read: None,
                decision: None,
                reverts: None,
            })
        };
        let requests = [request(prs[0])?, request(prs[1])?];
        let mut co = self.desk.co("manager");
        let attempts = co.merge(self.github.merging(), &requests, |_, _| ());
        Ok(attempts
            .map(|attempt| attempt.merged.err().map(|why| why.to_string()))
            .collect())
    }
}

/// GitHub works out anew whether the second PR merges once the first did. Break: judge the second PR by the look before
/// the first merged, or look again without a wait for GitHub, and it is refused; look again though nothing merged, and
/// the one in front is no longer refused.
#[test]
fn a_pr_the_one_before_it_frees_merges_in_the_same_call() -> Outcome {
    for (first, second, refused) in [
        (URL, Unsettled::OTHER, [false, false]),
        (Unsettled::OTHER, URL, [true, false]),
    ] {
        let mut unsettled = Unsettled::open(0)?;
        let clean = unsettled.github.merge_state.clone();
        let other = |status| -> Outcome<BTreeMap<String, MergeState>> {
            let mut states = clean.clone();
            let state = states
                .get_mut(Unsettled::OTHER)
                .ok_or("the second PR's merge state")?;
            state.status = status;
            Ok(states)
        };
        let before = other(MergeStatus::Dirty)?;
        let firsts = [before.clone(), before, other(MergeStatus::Unknown)?];
        unsettled.github.merge_states_first = Mutex::new(firsts.into());
        let refusals = unsettled.refusals_of([first, second])?;
        let was: Vec<bool> = refusals.iter().map(Option::is_some).collect();
        assert_eq!(was, refused, "{refusals:?}");
    }
    Ok(())
}

/// Break: ask GitHub once, or until it knows of any PR, and PR 9 is refused.
#[test]
fn prs_github_works_out_merge_once_it_answers() -> Outcome {
    // The two first reads, and both asks after them.
    assert_eq!(Unsettled::open(4)?.refusals()?, [None, None]);
    Ok(())
}

/// Break: decide from what was read before the wait, and the merge of the pushed PR is asked for.
#[test]
fn a_push_while_github_works_it_out_stops_the_merge() -> Outcome {
    let mut unsettled = Unsettled::open(3)?;
    let github = &mut unsettled.github;
    github.ci_first = Some(github.ci.clone());
    github.ci.get_mut(URL).ok_or("PR 9's checks")?.head = commit_id(OLD);
    let refusals = unsettled.refusals()?;
    let [Some(why), None] = refusals.as_slice() else {
        return Err(format!("{refusals:?}").into());
    };
    assert!(why.contains("read what changed first"), "{why}");
    Ok(())
}

/// Break: drop the other requests once the asks are spent, and the PR GitHub knows of does not merge.
#[test]
fn a_pr_github_never_works_out_stops_no_other() -> Outcome {
    let mut unsettled = Unsettled::open(0)?;
    let merge = unsettled
        .github
        .merge_state
        .get_mut(URL)
        .ok_or("PR 9's merge state")?;
    merge.status = MergeStatus::Unknown;
    let refusals = unsettled.refusals()?;
    let [Some(why), None] = refusals.as_slice() else {
        return Err(format!("{refusals:?}").into());
    };
    assert!(why.contains("run it again"), "{why}");
    Ok(())
}

/// Break: leave the holds out of `stops`, and it merges once read; take no answer for no hold, and it merges while
/// nobody tells whether it is held.
#[test]
fn a_held_pr_merges_once_it_is_let_go_and_never_while_nobody_tells() -> Outcome {
    let desk = Desk::open()?.approved(URL)?;
    let looked = Some(LATER.parse()?);
    let merge = |read| {
        let github = github();
        let merge = Merge {
            desk: &desk,
            github: &github,
            read,
        };
        merge.by("team-lead")
    };
    desk.holds.0.replace(Some(vec![Told::hold()?]));
    let refused = merge(looked)?.expect_err("a held PR");
    let ends = format!("(dev-1 or the manager ends it: co pr unhold {URL})");
    assert_eq!(refused, format!("{} {ends}", Told::hold()?));

    desk.holds.0.replace(None);
    let refused = merge(looked)?.expect_err("holds nobody tells");
    assert!(refused.contains("nobody tells"), "{refused}");

    desk.holds.0.replace(Some(Vec::new()));
    assert!(merge(None)?.is_ok());
    Ok(())
}

/// Breaks: leave the lints out of `stops`, or merge while they have not looked.
#[test]
fn a_merge_waits_for_what_the_lints_say_of_its_last_commit() -> Outcome {
    let desk = Desk::open()?.approved(URL)?;
    let merge = || {
        let github = github();
        let merge = Merge {
            desk: &desk,
            github: &github,
            read: Some(LATER.parse()?),
        };
        merge.by("team-lead")
    };
    for gap in [
        Gap::Author("`a.rs` does not compile".to_owned()),
        Gap::NotYet("its build waits".to_owned()),
    ] {
        desk.lints.0.replace(Some(gap.clone()));
        let refused = merge()?.expect_err("the lints keep it");
        assert!(refused.contains(gap.why()), "{refused}");
    }
    desk.lints.0.replace(None);
    assert!(merge()?.is_ok());
    Ok(())
}

/// Breaks, each in turn: tell of no refused merge that its lints alone kept it; tell so of one that merged, that lacks a
/// review too, or that its author mends; or of one by a member who may merge nothing.
#[test]
fn a_refused_merge_tells_whether_the_lints_alone_kept_it() -> Outcome {
    let approved = Desk::open()?.approved(URL)?;
    let request = MergeRequest {
        pr: URL.parse()?,
        sha: HEAD.parse()?,
        unnamed: None,
        read: Some(Reading::from(LATER.parse::<At>()?)),
        decision: None,
        reverts: None,
    };
    let unread = |desk: &Desk, key: &str, gap: Option<Gap>| -> Outcome<bool> {
        desk.lints.0.replace(gap);
        let github = github();
        let mut co = desk.co(key);
        let mut attempts =
            co.merge(github.merging(), slice::from_ref(&request), |_, _| ());
        Ok(attempts.next().ok_or("the attempt")?.unread)
    };
    let waits = || Some(Gap::NotYet("its build waits".to_owned()));
    assert!(unread(&approved, "team-lead", waits())?);
    assert!(!unread(&approved, "peer", waits())?);
    let mends = Some(Gap::Author("`a.rs` does not compile".to_owned()));
    assert!(!unread(&approved, "team-lead", mends)?);
    assert!(!unread(&approved, "team-lead", None)?);
    assert!(!unread(&Desk::open()?, "team-lead", waits())?);
    Ok(())
}

/// Breaks: let another member than the team lead pass a file, or one that no such fault keeps; take a pass without a
/// reason; or ask nothing of the store at the merge.
#[test]
fn a_file_that_the_tool_can_not_read_keeps_a_merge_until_a_team_lead_lets_it_pass()
-> Outcome {
    for gap in [Gap::Tool, Gap::Base] {
        let desk = Desk::open()?.approved(URL)?;
        desk.lints.0.replace(Some(gap("no such crate".to_owned())));
        let merge = || {
            let github = github();
            let merge = Merge {
                desk: &desk,
                github: &github,
                read: Some(LATER.parse()?),
            };
            merge.by("team-lead")
        };
        let refused = merge()?.expect_err("nothing read it");
        assert!(refused.contains("co pr pass"), "{refused}");

        let lints = |lint: &str| [lint.to_owned()].into();
        let unread = UnreadFiles([("a.rs".to_owned(), lints("free-function"))].into());
        let pass = |file: &str, because: &str| LintsPass {
            change: URL.parse().expect("a pull request"),
            sha: None,
            files: vec![file.to_owned()],
            because: because.to_owned(),
        };
        let why = "the crate comes tomorrow";
        for (key, pass) in [
            ("developer", pass("a.rs", why)),
            ("team-lead", pass("b.rs", why)),
            ("team-lead", pass("a.rs", " ")),
        ] {
            assert!(
                desk.co(key).pass_lints(&pass, &unread).is_err(),
                "{key}: {pass:?}"
            );
        }
        assert!(merge()?.is_err());
        let passed = desk
            .co("team-lead")
            .pass_lints(&pass("a.rs", why), &unread)?;
        assert_eq!(passed, unread);
        assert!(merge()?.is_ok());
    }
    Ok(())
}

/// Break: let a file of a request from outside pass at each later push, where nobody read what else it brings.
#[test]
fn a_file_let_pass_at_one_commit_keeps_the_merge_of_the_next() -> Outcome {
    let desk = Desk::open()?.approved(URL)?;
    let gap = Gap::Tool("it does not build".to_owned());
    desk.lints.0.replace(Some(gap));
    let lints = ["free-function".to_owned()].into();
    let unread = UnreadFiles([("a.rs".to_owned(), lints)].into());
    let merges_once_passed_at = |sha: Sha| -> Outcome<bool> {
        let pass = LintsPass {
            change: URL.parse()?,
            sha: Some(sha),
            files: vec!["a.rs".to_owned()],
            because: "I read it".to_owned(),
        };
        desk.co("team-lead").pass_lints(&pass, &unread)?;
        let github = github();
        let merge = Merge {
            desk: &desk,
            github: &github,
            read: Some(LATER.parse()?),
        };
        Ok(merge.by("team-lead")?.is_ok())
    };
    assert!(!merges_once_passed_at("e".repeat(40).parse()?)?);
    assert!(merges_once_passed_at(HEAD.parse()?)?);
    Ok(())
}

/// Break: ask for the holds only as the PRs are read, and one set while the first of several merges is missed.
#[test]
fn a_hold_set_while_one_merges_stops_the_next() -> Outcome {
    let desk = Desk::open()?.approved(URL)?;
    let github = github();
    let request = MergeRequest {
        pr: URL.parse()?,
        sha: HEAD.parse()?,
        unnamed: None,
        read: Some(LATER.parse()?),
        decision: None,
        reverts: None,
    };
    let requests = [request.clone(), request];
    let mut co = desk.co("team-lead");
    let mut attempts = co.merge(github.merging(), &requests, |_, _| ());
    assert!(attempts.next().ok_or("the first")?.merged.is_ok());
    desk.holds.0.replace(Some(vec![Told::hold()?]));
    let second = attempts.next().ok_or("the second")?.merged;
    let refused = second.err().ok_or("a merge of a held PR")?.to_string();
    assert!(
        refused.starts_with("Held while the merges ran: dev-1 holds"),
        "{refused}"
    );
    Ok(())
}

/// Breaks: ask the one task the pull request belongs to, and the closed one that linked it before is missed; compare the
/// links as they are spelled, and one in capitals is missed; judge only as
/// it is read, and a setting written while the first of several merges is missed.
#[test]
fn a_task_that_asks_the_owner_merges_nothing_even_once_closed() -> Outcome {
    let desk = Desk::open()?.approved(URL)?;
    let github = github();
    let request = MergeRequest {
        pr: URL.parse()?,
        sha: HEAD.parse()?,
        unnamed: None,
        read: Some(LATER.parse()?),
        decision: None,
        reverts: None,
    };
    let requests = [request.clone(), request.clone()];
    let earlier = desk.open_task("Another")?;
    let linked = PrLinked {
        url: pull(&URL.replace("/company/", "/Company/")).into(),
        author: String::new(),
    };
    let asks = MergesWithoutOwner {
        on: false,
        decision: None,
        word: None,
    };
    desk.write_to(&earlier, "manager", linked)?;
    let mut co = desk.co("team-lead");
    let mut attempts = co.merge(github.merging(), &requests, |_, _| ());
    assert!(attempts.next().ok_or("the first")?.merged.is_ok());
    desk.write_to(&earlier, "manager", asks)?;
    let second = attempts.next().ok_or("the second")?.merged;
    let says = format!(
        "{OWNER} merges {URL}: {earlier} asks {OWNER} about each merge (co task merges). "
    );
    let second = second.err().ok_or("a merge")?.to_string();
    assert!(second.starts_with(&says), "{second}");

    desk.write_to(&earlier, "manager", step(Step::Done, "stopped: dry run"))?;
    let mut co = desk.co("team-lead");
    let state = co.state(&github, &request.pr)?;
    let refused = co
        .mergeable(&github, &request, &state)
        .err()
        .ok_or("a merge")?;
    let says = format!("{earlier} asks {OWNER} about each merge");
    assert!(refused.to_string().contains(&says), "{refused}");
    Ok(())
}

/// Break: look for a stop before the doer's last look, and one set during it is missed.
#[test]
fn a_hold_set_during_the_last_look_stops_the_merge() -> Outcome {
    let desk = Desk::open()?.approved(URL)?;
    let doer = HeldAtTheLook {
        github: github(),
        holds: &desk.holds,
        hold: Told::hold()?,
    };
    let request = MergeRequest {
        pr: URL.parse()?,
        sha: HEAD.parse()?,
        unnamed: None,
        read: Some(LATER.parse()?),
        decision: None,
        reverts: None,
    };
    let mut co = desk.co("team-lead");
    let attempt = co
        .merge(doer.merging(), slice::from_ref(&request), |_, _| ())
        .next();
    let refused = attempt
        .ok_or("the attempt")?
        .merged
        .err()
        .ok_or("a merge of a held PR")?;
    assert!(
        refused.to_string().starts_with("Held while the merges ran"),
        "{refused}"
    );
    Ok(())
}

/// Break: look for a stop before the merge is announced, and one set meanwhile is missed.
#[test]
fn a_hold_set_while_a_merge_is_announced_stops_it() -> Outcome {
    let desk = Desk::open()?.approved(URL)?;
    let github = github();
    let request = MergeRequest {
        pr: URL.parse()?,
        sha: HEAD.parse()?,
        unnamed: None,
        read: Some(LATER.parse()?),
        decision: None,
        reverts: None,
    };
    let hold = Told::hold()?;
    let holds =
        |_: &MergeRequest, _| drop(desk.holds.0.replace(Some(vec![hold.clone()])));
    let mut co = desk.co("team-lead");
    let attempt = co
        .merge(github.merging(), slice::from_ref(&request), holds)
        .next();
    let refused = attempt
        .ok_or("the attempt")?
        .merged
        .err()
        .ok_or("a merge of a held PR")?;
    assert!(
        refused.to_string().starts_with("Held while the merges ran"),
        "{refused}"
    );
    Ok(())
}

/// Break: ask for the owner's stop only as the PRs are read, and one said while the first of several merges is missed;
/// ask for it only right before a merge, and the refusal comes after the PR's own stops.
#[test]
fn nothing_merges_while_the_owners_stop_of_all_work_stands() -> Outcome {
    let desk = Desk::open()?.approved(URL)?;
    let merge = |github: &FakeGitHub| {
        let merge = Merge {
            desk: &desk,
            github,
            read: None,
        };
        merge.by("team-lead")
    };
    let first = github();
    let request = MergeRequest {
        pr: URL.parse()?,
        sha: HEAD.parse()?,
        unnamed: None,
        read: None,
        decision: None,
        reverts: None,
    };
    let requests = [request.clone(), request];
    let mut co = desk.co("team-lead");
    let mut attempts = co.merge(first.merging(), &requests, |_, _| ());
    assert!(attempts.next().ok_or("the first")?.merged.is_ok());
    desk.staff(Change::Held {
        at: BETWEEN.parse()?,
        entry: "p1".to_owned(),
        words: "stop all work".to_owned(),
        except: Default::default(),
    })?;
    let second = attempts.next().ok_or("the second")?.merged;
    let refused = second
        .err()
        .ok_or("a merge while all work is stopped")?
        .to_string();
    assert_eq!(
        refused,
        format!(
            "{URL} is not merged, all work is held by {OWNER} since 2026-12-17 10:30 UTC: wait."
        )
    );

    let conflicted = with(|_, merge, _| merge.status = MergeStatus::Dirty)?;
    assert_eq!(merge(&conflicted)?, Err(refused));

    desk.staff(Change::Lifted {
        at: LATER.parse()?,
        entry: "p2".to_owned(),
        words: "go on".to_owned(),
        stops: None,
    })?;
    assert!(merge(&github())?.is_ok());
    Ok(())
}

/// Breaks: merge while any row that a request is for is held; merge one that no row names; or merge nothing while a hold
/// leaves rows out.
#[test]
fn a_hold_lets_a_request_merge_whose_rows_it_all_leaves_out() -> Outcome {
    let merges = |rows: &[&str]| -> Outcome<Result<(), String>> {
        let desk = Desk::open()?.approved(URL)?;
        if let [row, beside @ ..] = rows {
            desk.write_as(
                "developer",
                PrRow {
                    url: URL.parse::<PullRequestRef>()?.into(),
                    row: (*row).to_owned(),
                    beside: beside.iter().map(ToString::to_string).collect(),
                },
            )?;
        }
        desk.staff(Change::Held {
            at: BETWEEN.parse()?,
            entry: "p1".to_owned(),
            words: "stop all but two".to_owned(),
            except: ["Fee", "Page"]
                .map(|row| format!("{}/{row}", desk.id()))
                .into(),
        })?;
        let merge = Merge {
            desk: &desk,
            github: &github(),
            read: None,
        };
        Ok(merge.by("team-lead")?.map(|_| ()))
    };
    for rows in [&["Fee"][..], &["Page", "Fee"]] {
        assert_eq!(merges(rows)?, Ok(()), "{rows:?}");
    }
    for rows in [&[][..], &["Docs"], &["Fee", "Docs"]] {
        let refused = merges(rows)?.err().ok_or("a merge of what is held")?;
        assert!(refused.contains("held by"), "{rows:?}: {refused}");
    }
    Ok(())
}

/// Break: hold the merge for the changes of one whose place another of the role took.
#[test]
fn a_changes_of_a_replaced_reader_stops_no_merge() -> Outcome {
    let desk = Desk::open()?.approved(URL)?.later();
    let github = github();
    let request = MergeRequest {
        pr: URL.parse()?,
        sha: HEAD.parse()?,
        unnamed: None,
        read: Some(LATER.parse()?),
        decision: None,
        reverts: None,
    };
    let requests = [request.clone(), request];
    let mut co = desk.co("team-lead");
    let mut attempts = co.merge(github.merging(), &requests, |_, _| ());
    assert!(attempts.next().ok_or("the first")?.merged.is_ok());
    let at_head = |decision| Verdict {
        sha: Some(commit_id(HEAD)),
        ..verdict_of("developer", decision)
    };
    desk.write_as("peer", at_head(Decision::Changes))?;
    desk.write_as("architect", at_head(Decision::Approve))?;
    let second = attempts.next().ok_or("the second")?.merged;
    let refused = second.err().map(|why| why.to_string()).unwrap_or_default();
    assert!(!refused.contains("asked for changes"), "{refused}");
    Ok(())
}

/// Break: check the store only as the PRs are read, and changes recorded while the first of several merges is missed;
/// pass a reviewer's changes for a merger that read any; or stop at changes given beside the seats.
#[test]
fn changes_recorded_while_one_merges_stop_the_next() -> Outcome {
    let looked = Some(LATER.parse()?);
    let limit = Some("takes no reviews (a word)".to_owned());
    for (role, read, beside) in [
        ("developer", None, None),
        ("developer", looked, None),
        ("developer", Some(FAR_AHEAD.parse()?), None),
        ("manager", looked, None),
        ("team-lead", looked, None),
        ("developer", None, limit),
    ] {
        let desk = Desk::open()?.approved(URL)?.later();
        let stops = beside.is_none();
        let github = github();
        let request = MergeRequest {
            pr: URL.parse()?,
            sha: HEAD.parse()?,
            unnamed: None,
            read,
            decision: None,
            reverts: None,
        };
        let requests = [request.clone(), request];
        let mut co = desk.co("team-lead");
        let mut attempts = co.merge(github.merging(), &requests, |_, _| ());
        assert!(attempts.next().ok_or("the first")?.merged.is_ok());
        let changes = Verdict {
            sha: Some(commit_id(HEAD)),
            beside,
            ..verdict_of(role, Decision::Changes)
        };
        desk.write_as(role, changes)?;
        let second = attempts.next().ok_or("the second")?.merged;
        let refused = second.err().map(|why| why.to_string());
        let says = |why: &String| why.contains("while the merges ran");
        assert_eq!(
            refused.as_ref().is_some_and(says),
            stops,
            "{role} {read:?}: {refused:?}"
        );
        assert_eq!(refused.is_some(), stops, "{role} {read:?}: {refused:?}");
    }
    Ok(())
}

/// What a repo allows that squashes and rebases: a merge commit too, where `merge` says so.
pub(crate) const fn allowed(merge: bool) -> MergeMethods {
    MergeMethods {
        rebase: true,
        merge,
        squash: true,
    }
}

impl Desk {
    /// How the manager's merge of [`URL`], which joins `parts`, lands in a repo that allows `methods`; or why it does not.
    fn lands(
        &self,
        parts: &[&str],
        methods: MergeMethods,
    ) -> Outcome<Result<MergeMethod, String>> {
        self.lands_on(joining(parts)?, methods)
    }

    /// The same where GitHub stands as `github`.
    fn lands_on(
        &self,
        github: FakeGitHub,
        methods: MergeMethods,
    ) -> Outcome<Result<MergeMethod, String>> {
        Ok(self.landed(github, methods)?.map(|merged| merged.method))
    }

    /// The same, and all else that it says.
    fn landed(
        &self,
        mut github: FakeGitHub,
        methods: MergeMethods,
    ) -> Outcome<Result<Merged, String>> {
        let request = MergeRequest {
            pr: URL.parse()?,
            sha: HEAD.parse()?,
            unnamed: None,
            read: None,
            decision: None,
            reverts: None,
        };
        github
            .merge_state
            .get_mut(URL)
            .ok_or("the merge state")?
            .methods = methods;
        let mut co = self.co("manager");
        let attempt = co
            .merge(github.merging(), slice::from_ref(&request), |_, _| ())
            .next()
            .ok_or("the attempt")?;
        Ok(attempt.merged.map_err(|refused| refused.to_string()))
    }
}

/// Breaks: merge it by the repo's method where a merge commit is allowed, and the heads it joins never count as merged; refuse
/// it where none is, or leave out of its merge line, or of what its merge says, that none of them counts as merged; or take a
/// request that merged before, or of which the head holds nothing, for one that it joins.
#[test]
fn a_joint_request_merges_by_a_merge_commit_where_its_repository_allows_one() -> Outcome {
    let desk = Desk::open()?.approved(URL)?;
    assert_eq!(
        desk.lands(&[pr!(10)], allowed(true))?,
        Ok(MergeMethod::Merge)
    );
    let alone = desk.lands(&[], allowed(false))?;
    let mut stacked = joining(&[pr!(10)])?;
    let own = stacked.head_states[pr!(10)].clone();
    let on_it = Head {
        base: own.branch,
        branch: "on-it".to_owned(),
        ..own
    };
    stacked.head_states.insert(URL.to_owned(), on_it);
    let way = desk
        .co("developer")
        .way(&stacked, &pull(URL), &HEAD.parse()?)?;
    assert_eq!(way.joint, Joint::No, "it stands on the other");
    assert!(alone.is_ok(), "{alone:?}");
    assert_eq!(desk.lands(&[pr!(10)], allowed(false))?, alone);
    for (methods, is_told) in [(allowed(false), true), (allowed(true), false)] {
        let told = desk.landed(joining(&[pr!(10)])?, methods)??.told.concat();
        assert_eq!(told.contains("counts as merged with it"), is_told, "{told}");
    }

    let told = |edit: &dyn Fn(&mut FakeGitHub)| -> Outcome<MergeWay> {
        let mut github = joining(&[pr!(10)])?;
        edit(&mut github);
        let co = desk.co("developer");
        Ok(co.way(&github, &pull(URL), &HEAD.parse()?)?)
    };
    let joint = MergeWay {
        method: AskedMethod::Merge,
        joint: Joint::Whole,
        above: None,
    };
    assert_eq!(told(&|_| ())?, joint, "its merge line");
    let squashed = told(&|github| {
        let state = github.merge_state.get_mut(URL).expect("the merge state");
        state.methods = allowed(false);
    })?;
    assert_eq!(squashed.joint, Joint::Unmerged);
    assert_ne!(squashed.method, AskedMethod::Merge);
    let merged = told(&|github| {
        let part = github.head_states.get_mut(pr!(10)).expect("the part");
        part.state = PrState::Merged;
    })?;
    let apart = told(&|github| github.lacks = mem::take(&mut github.holds))?;
    for way in [merged, apart] {
        assert_eq!(way.joint, Joint::No);
        assert_ne!(way.method, AskedMethod::Merge);
    }
    Ok(())
}

/// Breaks: squash the parts of several members where nobody said that the request is a joint one; take one member's rows, or a
/// row that nobody took, for those of several; or refuse the merge where the repo allows no merge commit.
#[test]
fn a_request_with_rows_of_several_members_merges_by_a_merge_commit() -> Outcome {
    let desk = Desk::open()?.approved(URL)?;
    let theirs = |role: &str| format!("dry-{role} (took; was free (developer))");
    let [one, other] = ["developer", "peer"].map(theirs);
    desk.plan(&[
        ("A", &one, "", "open"),
        ("B", &one, "", "open"),
        ("C", &other, "", "open"),
        ("D", "free (developer)", "", "open"),
    ])?;
    let lands = |rows: [&str; 2], merge| -> Outcome<Result<MergeMethod, String>> {
        let [row, beside] = rows.map(str::to_owned);
        let row = PrRow {
            url: pull(URL).into(),
            row,
            beside: vec![beside],
        };
        desk.write_as("developer", row)?;
        desk.lands(&[], allowed(merge))
    };
    assert_eq!(lands(["A", "C"], true)?, Ok(MergeMethod::Merge));
    let by_the_settings = lands(["A", "B"], true)?;
    assert_ne!(by_the_settings, Ok(MergeMethod::Merge));
    assert_eq!(lands(["A", "D"], true)?, by_the_settings);
    assert_eq!(lands(["A", "C"], false)?, by_the_settings);
    assert!(by_the_settings.is_ok(), "{by_the_settings:?}");
    Ok(())
}

/// Breaks: count the members of the first task that links the request alone, and the parts of two tasks are squashed into one;
/// let its merge line tell the method of the settings, or not that a person merges it; or tell a method where GitHub does not
/// show the request.
#[test]
fn a_request_with_rows_of_two_tasks_merges_by_a_merge_commit() -> Outcome {
    let desk = Desk::open()?.approved(URL)?;
    let theirs = |role: &str| format!("dry-{role} (took; was free (developer))");
    let [one, other] = ["developer", "peer"].map(theirs);
    let of = |row: &str| PrRow {
        url: pull(URL).into(),
        row: row.to_owned(),
        beside: Vec::new(),
    };
    let another = desk.open_task("Another")?;
    desk.plan(&[("A", &one, "", "open")])?;
    desk.plan_of(
        &another,
        &[("B", &one, "", "open"), ("C", &other, "", "open")],
    )?;
    desk.write_as("developer", of("A"))?;
    let told = |merge| -> Outcome<MergeWay> {
        let mut github = joining(&[])?;
        github.merge_state.get_mut(URL).ok_or("PR 9")?.methods = allowed(merge);
        Ok(desk
            .co("developer")
            .way(&github, &pull(URL), &HEAD.parse()?)?)
    };
    let alone = desk.lands(&[], allowed(true))?;
    assert_ne!(alone, Ok(MergeMethod::Merge));
    let by_the_settings = told(true)?;
    assert_ne!(by_the_settings.method, AskedMethod::Merge);
    assert_eq!(by_the_settings.joint, Joint::No, "one member");
    assert!(alone.is_ok(), "{alone:?}");
    let linked = PrLinked {
        url: pull(URL).into(),
        author: String::new(),
    };
    desk.write_to(&another, "manager", linked)?;
    desk.write_to(&another, "manager", of("B"))?;
    assert_eq!(desk.lands(&[], allowed(true))?, alone, "one member");
    desk.write_to(&another, "manager", of("C"))?;
    assert_eq!(desk.lands(&[], allowed(true))?, Ok(MergeMethod::Merge));
    let joint = |method| MergeWay {
        method,
        joint: Joint::Whole,
        above: None,
    };
    assert_eq!(told(true)?, joint(AskedMethod::Merge), "its merge line");
    let none_allowed = joint(by_the_settings.method);
    assert_eq!(told(false)?, none_allowed, "none is allowed");
    let mut github = joining(&[])?;
    github.merge_state.remove(URL).ok_or("PR 9")?;
    let line = desk
        .co("developer")
        .way(&github, &pull(URL), &commit_id(HEAD));
    let why = line.err().ok_or("a method")?.to_string();
    assert!(why.contains("shows no merge state"), "{why}");
    Ok(())
}

/// Breaks: squash the request below another, and the approves of that one count no more; take one onto the main branch, or one
/// beside a fork's branch of the same name, or one from a fork, for one above; do it in a repository whose settings don't ask for it, or where no
/// merge commit is allowed; or let its merge line tell another method, or not for which request.
#[test]
fn a_request_below_another_merges_by_a_merge_commit_where_the_settings_ask() -> Outcome {
    let at = TempDir::new()?;
    let row = |ahead: bool| {
        format!(
            "[[main]]\nrepo = \"{REPO}\"\nworkflows = {{}}\nrepair = \"30m\"\nconflicts_ahead = {ahead}\n"
        )
    };
    let desk = Desk::open()?.approved(URL)?.with_settings(
        at.path(),
        "runs.toml",
        &row(false),
    )?;
    let open = |link: &str, branch: &str, base: &str, fork: bool| OpenPull {
        pr: pull(link),
        title: String::new(),
        body: String::new(),
        draft: true,
        opened: AT.parse().expect("a time"),
        branch: branch.to_owned(),
        base: base.to_owned(),
        fork,
        ours: true,
        lines: 1,
        files: Vec::new(),
        commits: Vec::new(),
    };
    let judged = |base: &str, forks: [bool; 2], merge: bool| -> Outcome<_> {
        let github = || -> Outcome<FakeGitHub> {
            let mut github = joining(&[])?;
            let state = github.merge_state.get_mut(URL).ok_or("PR 9")?;
            state.methods = allowed(merge);
            let both = vec![
                open(URL, "below", "main", forks[0]),
                open(pr!(10), "above", base, forks[1]),
            ];
            github.open_in.insert(REPO.to_owned(), both);
            Ok(github)
        };
        let co = desk.co("developer");
        let way = co.way(&github()?, &pull(URL), &HEAD.parse()?)?;
        Ok((desk.lands_on(github()?, allowed(merge))?, way))
    };
    let by_the_settings = judged("below", [false; 2], true)?;
    assert!(by_the_settings.0.is_ok(), "{by_the_settings:?}");
    assert_ne!(by_the_settings.0, Ok(MergeMethod::Merge));
    fs::write(at.path().join("runs.toml"), row(true))?;
    let below = MergeWay {
        method: AskedMethod::Merge,
        joint: Joint::No,
        above: Some(pull(pr!(10))),
    };
    assert_eq!(
        judged("below", [false; 2], true)?,
        (Ok(MergeMethod::Merge), below)
    );
    for (base, forks, merge) in [
        ("main", [false; 2], true),
        ("below", [true, false], true),
        ("below", [false, true], true),
        ("below", [false; 2], false),
    ] {
        let judged = judged(base, forks, merge)?;
        assert_eq!(judged, by_the_settings, "{base}, {forks:?}, {merge}");
    }
    Ok(())
}

/// PR 9 as a joint request, which links itself and `parts`. Each is open, and its one commit [`OLD`] is in the head's
/// history.
pub(crate) fn joining(parts: &[&str]) -> Outcome<FakeGitHub> {
    let mut github = github();
    github.joins(URL, parts)?;
    Ok(github)
}

/// A GitHub on which one request joins others.
pub(crate) trait Joining {
    /// Has the text of the request at `url` link itself and `parts`, and its head [`HEAD`] hold the one commit of each.
    fn joins(&mut self, url: &str, parts: &[&str]) -> Outcome;
}

impl Joining for FakeGitHub {
    fn joins(&mut self, url: &str, parts: &[&str]) -> Outcome {
        let text = IssueText {
            opened: AT.parse()?,
            body: Some(format!("Holds {url} and {}", parts.join(" and "))),
        };
        self.issue_texts.insert(url.to_owned(), text);
        for part in parts {
            let head = Head {
                sha: commit_id(OLD),
                title: "Keys that turn".to_owned(),
                ready_since: AT.parse()?,
                size: Size {
                    files: 1,
                    added: 1,
                    removed: 0,
                },
                state: PrState::Open,
                draft: false,
                fork: false,
                author: Login::from("bo"),
                member: true,
                base: "main".to_owned(),
                branch: "feature".to_owned(),
                deleted_base: None,
                asked: Vec::new(),
            };
            self.head_states.insert((*part).to_owned(), head);
            self.prs
                .insert((*part).to_owned(), opened(part.parse()?, OLD));
            let repo = part.parse::<PullRequestRef>()?.repo.to_string();
            self.holds.insert((repo, OLD.to_owned(), HEAD.to_owned()));
        }
        Ok(())
    }
}

/// Breaks, each in turn: leave the held parts out of `stops`, and the request merges; hold one for a part that already merged or
/// of which the head holds nothing, and it stands still for nothing; look for the newest commit of a part, and the repair
/// pushed to a held one lets the request merge without it; take a history GitHub does not tell for one without the part, and
/// it merges.
#[test]
fn a_joint_request_stands_still_while_one_it_holds_is_held() -> Outcome {
    let part = pr!(10);
    let desk = Desk::open()?.approved(URL)?;
    desk.holds.0.replace(Some(vec![Told::hold_on(part)?]));
    let merged = |github: &FakeGitHub| -> Outcome<Result<MergeMethod, String>> {
        let request = MergeRequest {
            pr: URL.parse()?,
            sha: HEAD.parse()?,
            unnamed: None,
            read: None,
            decision: None,
            reverts: None,
        };
        let mut co = desk.co("team-lead");
        let mut attempts =
            co.merge(github.merging(), slice::from_ref(&request), |_, _| ());
        let attempt = attempts.next().ok_or("the attempt")?;
        let method = attempt.merged.map(|merged| merged.method);
        Ok(method.map_err(|refused| refused.to_string()))
    };
    let mut github = joining(&[pr!(8), part])?;
    let why = format!(
        "{URL} joins a held request: {} (dev-1 or the manager ends it: co pr unhold {part})",
        Told::hold_on(part)?
    );
    assert_eq!(merged(&github)?, Err(why.clone()));

    let repair = "c".repeat(40);
    github.older.insert(part.to_owned(), vec![commit_id(OLD)]);
    github.prs.get_mut(part).ok_or("the part")?.head_sha = commit_id(&repair);
    github
        .head_states
        .get_mut(part)
        .ok_or("the part's head")?
        .sha = commit_id(&repair);
    let repo = part.parse::<PullRequestRef>()?.repo.to_string();
    github.lacks.insert((repo, repair, HEAD.to_owned()));
    assert_eq!(merged(&github)?, Err(why), "pushed to after it was joined");

    github
        .head_states
        .get_mut(part)
        .ok_or("the part's head")?
        .state = PrState::Merged;
    assert!(merged(&github)?.is_ok(), "the part merged");

    let mut github = joining(&[part])?;
    github.lacks = mem::take(&mut github.holds);
    assert!(merged(&github)?.is_ok(), "nothing of it is joined");

    github.lacks.clear();
    let refused = merged(&github)?.expect_err("nobody tells what the head holds");
    assert!(refused.contains("no compare"), "{refused}");

    desk.holds.0.replace(Some(Vec::new()));
    assert!(merged(&joining(&[part])?)?.is_ok(), "nothing is held");
    Ok(())
}

/// Breaks: merge past a held request that GitHub does not show; stand still for one that nobody holds; or take a request of
/// another repository for a part.
#[test]
fn a_held_request_that_github_does_not_show_stops_the_one_that_links_it() -> Outcome {
    let request = MergeRequest {
        pr: URL.parse()?,
        sha: HEAD.parse()?,
        unnamed: None,
        read: None,
        decision: None,
        reverts: None,
    };
    let merges = |github: &FakeGitHub, held: &[&str]| -> Outcome<Option<String>> {
        let desk = Desk::open()?.approved(URL)?;
        let held: Result<_, _> = held.iter().map(|pr| Told::hold_on(pr)).collect();
        desk.holds.0.replace(Some(held?));
        let mut co = desk.co("team-lead");
        let mut attempts =
            co.merge(github.merging(), slice::from_ref(&request), |_, _| ());
        let merged = attempts.next().ok_or("the attempt")?.merged;
        Ok(merged.err().map(|why| why.to_string()))
    };
    let (part, elsewhere) = (pr!(10), "https://github.com/acme/elsewhere/pull/3");
    let mut unseen = joining(&[part])?;
    unseen.head_states.remove(part);
    assert_eq!(
        merges(&unseen, &[part])?,
        Some(format!(
            "GitHub shows no {part}, which {URL} links and which may not merge yet."
        ))
    );
    assert_eq!(merges(&unseen, &[pr!(8)])?, None, "nobody holds it");
    let other = joining(&[elsewhere])?;
    assert_eq!(merges(&other, &[elsewhere])?, None, "of another repository");
    Ok(())
}

/// The request's own row goes on, and a part's does not. Breaks: ask the stop about the request alone; or take a part that no task links for one that goes on.
#[test]
fn a_request_stands_still_while_the_stop_holds_a_row_of_a_part() -> Outcome {
    let part = pr!(10);
    let cases = [(Some("Page"), true), (Some("Docs"), false), (None, false)];
    for (row, merges) in cases {
        let desk = Desk::open()?.approved(URL)?;
        let named = |url: &str, row: &str| -> Outcome<PrRow> {
            Ok(PrRow {
                url: url.parse::<PullRequestRef>()?.into(),
                row: row.to_owned(),
                beside: Vec::new(),
            })
        };
        desk.write_as("developer", named(URL, "Fee")?)?;
        if let Some(row) = row {
            let link = PrLinked {
                url: part.parse::<PullRequestRef>()?.into(),
                author: String::new(),
            };
            desk.write_as("developer", link)?;
            desk.write_as("developer", named(part, row)?)?;
        }
        desk.staff(Change::Held {
            at: BETWEEN.parse()?,
            entry: "p1".to_owned(),
            words: "stop all but two".to_owned(),
            except: ["Fee", "Page"]
                .map(|row| format!("{}/{row}", desk.id()))
                .into(),
        })?;
        let request = MergeRequest {
            pr: URL.parse()?,
            sha: HEAD.parse()?,
            unnamed: None,
            read: None,
            decision: None,
            reverts: None,
        };
        let github = joining(&[part])?;
        let mut co = desk.co("team-lead");
        let mut attempts =
            co.merge(github.merging(), slice::from_ref(&request), |_, _| ());
        let merged = attempts.next().ok_or("the attempt")?.merged;
        let refused = merged.err().map(|why| why.to_string());
        assert_eq!(refused.is_none(), merges, "{row:?}: {refused:?}");
        let says = format!(
            "{URL} joins a stopped request: {part} is not merged, all work is held by"
        );
        assert!(refused.is_none_or(|why| why.starts_with(&says)), "{row:?}");
    }
    Ok(())
}

/// Break: ask for the parts' holds only as the requests are read, and one set while the first of several merges is
/// missed.
#[test]
fn a_part_held_while_one_merges_stops_the_joint_request() -> Outcome {
    let part = pr!(10);
    let desk = Desk::open()?.approved(URL)?;
    let github = joining(&[part])?;
    let request = || -> Outcome<MergeRequest> {
        Ok(MergeRequest {
            pr: URL.parse()?,
            sha: HEAD.parse()?,
            unnamed: None,
            read: None,
            decision: None,
            reverts: None,
        })
    };
    let requests = [request()?, request()?];
    let mut co = desk.co("team-lead");
    let mut attempts = co.merge(github.merging(), &requests, |_, _| ());
    assert!(attempts.next().ok_or("the first")?.merged.is_ok());
    desk.holds.0.replace(Some(vec![Told::hold_on(part)?]));
    let refused = attempts
        .next()
        .ok_or("the second")?
        .merged
        .expect_err("a held part");
    let refused = refused.to_string();
    assert!(
        refused.starts_with(&format!("Held while the merges ran: dev-1 holds {part}")),
        "{refused}"
    );
    Ok(())
}

/// Breaks: look for the parts' holds alone, and a part whose task asks for the owner merges with the joint request; look
/// only as the requests are read, and a setting written while the first of several merges is missed.
#[test]
fn a_part_whose_task_asks_the_owner_stops_the_joint_request() -> Outcome {
    let part = pr!(10);
    let desk = Desk::open()?.approved(URL)?;
    let github = joining(&[part])?;
    let request = || -> Outcome<MergeRequest> {
        Ok(MergeRequest {
            pr: URL.parse()?,
            sha: HEAD.parse()?,
            unnamed: None,
            read: None,
            decision: None,
            reverts: None,
        })
    };
    let another = desk.open_task("Another")?;
    let linked = PrLinked {
        url: pull(part).into(),
        author: String::new(),
    };
    desk.write_to(&another, "manager", linked)?;
    let requests = [request()?, request()?];
    let says = format!(
        "{OWNER} merges {part}: {another} asks {OWNER} about each merge (co task merges)"
    );
    let mut co = desk.co("team-lead");
    let mut attempts = co.merge(github.merging(), &requests, |_, _| ());
    assert!(attempts.next().ok_or("the first")?.merged.is_ok());
    let asks = MergesWithoutOwner {
        on: false,
        decision: None,
        word: None,
    };
    desk.write_to(&another, "manager", asks)?;
    let second = attempts
        .next()
        .ok_or("the second")?
        .merged
        .expect_err("a part");
    let while_ran = format!("Held while the merges ran: {says}. ");
    assert!(second.to_string().starts_with(&while_ran), "{second}");

    let joins = format!("{URL} joins a request of {OWNER}'s: {says}.");
    let mut co = desk.co("team-lead");
    let mut attempts = co.merge(github.merging(), &requests[1..], |_, _| ());
    let refused = attempts
        .next()
        .ok_or("the attempt")?
        .merged
        .expect_err("a part");
    assert!(refused.to_string().contains(&joins), "{refused}");
    Ok(())
}

#[test]
fn a_repo_that_allows_no_squash_its_row_asks_for_is_refused() -> Outcome {
    let desk = Desk::open()?.approved(URL)?.later();
    let mut github = github();
    let methods = MergeMethods {
        rebase: true,
        merge: true,
        squash: false,
    };
    github
        .merge_state
        .get_mut(URL)
        .ok_or("the merge state")?
        .methods = methods;
    let why = Merge {
        desk: &desk,
        github: &github,
        read: Some(LATER.parse()?),
    }
    .by("manager")?
    .unwrap_err();
    assert!(why.contains("allows no squash"), "{why}");
    Ok(())
}

#[test]
fn a_rebase_gives_way_to_a_merge_commit_and_then_a_squash() {
    let all = MergeMethods {
        rebase: true,
        merge: true,
        squash: true,
    };
    let squash_alone = MergeMethods {
        rebase: false,
        merge: false,
        squash: true,
    };
    let rebase = AskedMethod::Rebase;
    assert_eq!(all.choose(rebase, true), Some(MergeMethod::Rebase));
    assert_eq!(all.choose(rebase, false), Some(MergeMethod::Merge));
    assert_eq!(squash_alone.choose(rebase, true), Some(MergeMethod::Squash));
}
