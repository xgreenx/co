//! `co pr merge` where a manager's merge brings the approval that GitHub still asks for, from the owner's account.

use std::{
    cell::{
        Cell,
        RefCell,
    },
    collections::BTreeMap,
    fs,
    slice,
};

use co_core::{
    Account,
    Acts,
    At,
    Conclusion,
    Decision,
    DecisionId,
    Doer,
    PrLinked,
    PrState,
    PullRequestRef,
    Refusal,
    Repo,
    Sha,
    Verdict,
};
use co_fixtures::{
    github::{
        FakeGitHub,
        OWNER_LOGIN,
        Since,
        TRUNK,
        app,
    },
    tasks::{
        HEAD,
        URL,
        commit_id,
        pull,
        subject,
        verdict_of,
    },
};
use co_github::{
    Act,
    ActError,
    Acting,
    Before,
    Ci,
    GitHubReview,
    HeadRecord,
    HeadRun,
    HeldBack,
    Login,
    MainRow,
    MergeState,
    MergeStatus,
    Push,
    PushKind,
    RequiredRun,
    ReviewDecision,
    ReviewState,
    RollupState,
    Seen,
};
use co_ledger::decisions::{
    Ends,
    Level,
};
use co_review::merge::{
    Asks,
    Files,
    HeadFiles,
    MergeRequest,
    Merging,
    Reading,
    Trunk,
};
use co_sys::FileLock;
use tempfile::TempDir;

use crate::{
    by_itself::{
        job,
        pushed,
    },
    fixture::{
        Answered,
        Desk,
        LATER,
        Outcome,
        SECOND_REPO,
        Told,
        approve,
    },
    merge::{
        AT_ONCE,
        Joining as _,
        Merges,
        OLD,
        github,
        review,
    },
    pins::{
        Case,
        DOCS,
        OF,
    },
};

/// The app the rules of the base take their check from.
const RUNNER: u64 = 15;
/// GitHub Actions, the app that a named check comes from.
const ACTIONS: u64 = 15368;
/// A commit that no push in GitHub's record brought.
const UNSEEN: &str = "cccccccccccccccccccccccccccccccccccccccc";

/// A PR, that of the second repository but for [`Shop::of`], which GitHub lets in once somebody with a say approves it.
pub(crate) struct Shop<'d> {
    pub(crate) github: FakeGitHub,
    pr: PullRequestRef,
    locks: TempDir,
    named: bool,
    /// The checks the company names for the repository.
    checks: Vec<&'static str>,
    /// Where it stands once it is approved.
    clean: MergeState,
    /// The head somebody pushes right after.
    pushed: Option<Sha>,
    /// What the start of the approval meets.
    approval: Seen,
    /// What the start of the merge meets.
    merge: Seen,
    /// Whether the merge goes through, whatever its start met.
    lands: bool,
    /// Whether GitHub refuses to take an approval back.
    keeps: bool,
    /// What GitHub says of the reviews in its first two answers after the approval, the merge blocked still.
    late: Option<ReviewDecision>,
    /// What happens once the approval stands.
    meanwhile: Box<dyn Fn() + 'd>,
    approvals: RefCell<Vec<Sha>>,
    merges: Cell<usize>,
    withdrawn: Cell<usize>,
    /// The main branches whose checks are watched.
    mains: Vec<MainRow>,
    /// The faults the check of the merge's files finds; none where they pass.
    faulty: Option<String>,
    /// What asks something at the merge; none where nothing does.
    asks: Option<Answered>,
}

impl Shop<'_> {
    /// The PR as the company left it: a file the merge table calls routine, every review in, the check passed.
    fn open() -> Outcome<Self> {
        Shop::of(&format!("https://github.com/{SECOND_REPO}/pull/4"))
    }

    /// The same of the PR at `url`.
    pub(crate) fn of(url: &str) -> Outcome<Self> {
        let url = url.to_owned();
        let mut github = github();
        let ci = github.ci.remove(URL).ok_or("PR 9's checks")?;
        let clean = github.merge_state.remove(URL).ok_or("PR 9's merge state")?;
        let activity = github.activities.remove(URL).ok_or("PR 9's activity")?;
        let waits = MergeState {
            status: MergeStatus::Blocked,
            decision: Some(ReviewDecision::ReviewRequired),
            ..clean.clone()
        };
        let text = github.issue_texts.remove(URL).ok_or("PR 9's text")?;
        github.issue_texts.insert(url.clone(), text);
        github.ci.insert(url.clone(), ci);
        github.merge_state.insert(url.clone(), waits);
        github.activities.insert(url.clone(), activity);
        github
            .files
            .insert(url.clone(), vec!["docs/flow.md".to_owned()]);
        github.records.insert(url.clone(), Self::record());
        let done = |by: &str| Seen::Done {
            link: Some(url.clone()),
            by: Some(by.to_owned()),
        };
        Ok(Shop {
            pr: url.parse()?,
            github,
            locks: TempDir::new()?,
            named: true,
            checks: Vec::new(),
            clean,
            pushed: None,
            approval: done(OWNER_LOGIN),
            merge: done("acme[bot]"),
            lands: false,
            keeps: false,
            late: None,
            meanwhile: Box::new(|| ()),
            approvals: RefCell::default(),
            merges: Cell::new(0),
            withdrawn: Cell::new(0),
            mains: Vec::new(),
            faulty: None,
            asks: None,
        })
    }

    /// A branch the App made and the owner pushed to, and the check of the rules passed at [`HEAD`].
    fn record() -> HeadRecord {
        let push = |kind, by, before, after| Push {
            kind,
            by: Some(by),
            before: commit_id(before),
            after: commit_id(after),
        };
        HeadRecord {
            head: commit_id(HEAD),
            own: true,
            by_itself: false,
            pushes: vec![
                push(PushKind::Moved, Login::from(OWNER_LOGIN), OLD, HEAD),
                push(PushKind::BranchCreation, app(), &"0".repeat(40), OLD),
            ],
            required: vec![RequiredRun {
                name: "tests".to_owned(),
                app: Some(RUNNER),
            }],
            runs: vec![HeadRun {
                name: "tests".to_owned(),
                app: Some(RUNNER),
                conclusion: Some(Conclusion::Success),
            }],
        }
    }

    /// The same with `change` in GitHub's record of the head.
    fn recording(change: impl FnOnce(&mut HeadRecord)) -> Outcome<Self> {
        let mut shop = Shop::open()?;
        change(
            shop.github
                .records
                .values_mut()
                .next()
                .ok_or("the record")?,
        );
        Ok(shop)
    }

    /// The desk whose task links the PR, approved there by each reviewer that its repository asks for.
    fn desk(&self) -> Outcome<Desk> {
        let desk = self.unaudited()?;
        let needs = ["developer", "team-lead", "security-auditor"];
        let approves = approve(&self.pr.to_string(), "security-auditor", &needs);
        desk.write_as("security-auditor", approves)?;
        Ok(desk)
    }

    /// The same without the approve of the auditor.
    fn unaudited(&self) -> Outcome<Desk> {
        let url = self.pr.to_string();
        let desk = Desk::open()?.with_second_repo()?;
        let linked = PrLinked {
            url: pull(&url).into(),
            author: String::new(),
        };
        desk.write_as("developer", linked)?;
        desk.approved(&url)
    }

    pub(crate) fn request(&self) -> Outcome<MergeRequest> {
        Ok(MergeRequest {
            pr: self.pr.clone(),
            sha: HEAD.parse()?,
            unnamed: None,
            read: Some(Reading::from(LATER.parse::<At>()?)),
            decision: None,
            reverts: None,
        })
    }

    /// Whether `request` was approved and merged as `key` asked, or why not.
    pub(crate) fn merged(
        &self,
        desk: &Desk,
        key: &str,
        request: &MergeRequest,
    ) -> Outcome<Result<bool, String>> {
        let mut co = desk.co(key);
        let mut attempts = co.merge(self.merging(), slice::from_ref(request), |_, _| ());
        let merged = attempts.next().ok_or("the attempt")?.merged;
        Ok(merged
            .map(|merged| merged.approved)
            .map_err(|why| why.to_string()))
    }

    /// Why the manager's merge was refused before any approval.
    pub(crate) fn refused(&self, desk: &Desk) -> Outcome<String> {
        let why = self
            .merged(desk, "manager", &self.request()?)?
            .err()
            .ok_or("merged")?;
        assert_eq!(*self.approvals.borrow(), [], "{why}");
        assert_eq!(self.merges.get(), 0, "{why}");
        Ok(why)
    }

    /// Why the manager's merge stopped after the one approval it gave.
    fn stopped(&self, desk: &Desk) -> Outcome<String> {
        let why = self
            .merged(desk, "manager", &self.request()?)?
            .err()
            .ok_or("merged")?;
        assert_eq!(*self.approvals.borrow(), [commit_id(HEAD)], "{why}");
        Ok(why)
    }

    /// What the PR's thread holds.
    fn thread(desk: &Desk) -> Outcome<String> {
        desk.held(&format!("threads/{}-4.md", SECOND_REPO.replace('/', "-")))
    }
}

impl Merges for Shop<'_> {
    fn github(&self) -> &FakeGitHub {
        &self.github
    }

    fn merging(&self) -> Merging<'_, FakeGitHub, Self> {
        let mut table = match self.named {
            true => format!("[act]\napproves_as_owner = [\"{}\"]\n", self.pr.repo),
            false => String::new(),
        };
        if !self.checks.is_empty() {
            table += &format!(
                "[act.passed_checks]\n\"{SECOND_REPO}\" = {:?}\n",
                self.checks
            );
        }
        let folder = self.locks.path();
        fs::write(folder.join("acts.toml"), table).expect("the table");
        Merging {
            github: &self.github,
            acting: self,
            acts: Acts::read(folder, true).expect("a table"),
            again: AT_ONCE,
            files: Some(self),
            asks: self.asks.as_ref().map(|asks| asks as &dyn Asks),
            trunk: Trunk {
                mains: &self.mains,
                mends: None,
            },
        }
    }
}

impl HeadFiles for Shop<'_> {
    fn checks(&self, _: &Repo) -> bool {
        true
    }

    fn lets(&self, _: &MergeRequest) -> Result<Files, Refusal> {
        Ok(self
            .faulty
            .clone()
            .map_or(Files::Clean("passes".to_owned()), Files::Faulty))
    }
}

impl Acting for Shop<'_> {
    fn before(&self, act: &Act, doer: &Doer, pressed: bool) -> Result<Before, ActError> {
        assert!(!pressed, "nobody pressed {act:?}");
        self.github.before(act, doer, pressed)
    }

    fn start(&self, act: &Act, doer: &Doer, _: &Before) -> Seen {
        let Act::Approve { head, .. } = act else {
            assert!(
                !self.approvals.borrow().is_empty(),
                "merged with no approval"
            );
            self.merges.set(self.merges.get() + 1);
            if let Some(since) = self
                .github
                .since
                .lock()
                .expect("the fake")
                .as_mut()
                .filter(|_| self.lands)
            {
                since
                    .merges
                    .values_mut()
                    .for_each(|merge| merge.state = PrState::Merged);
            }
            return self.merge.clone();
        };
        assert_eq!(*doer, Doer::Account(Account::Owner));
        self.approvals.borrow_mut().push(head.clone());
        if let Seen::Done { .. } = self.approval {
            *self.github.since.lock().expect("the fake") = Some(Since {
                review: GitHubReview {
                    author: OWNER_LOGIN.to_owned(),
                    commit: Some(head.clone()),
                    ..review(7, ReviewState::Approved)
                },
                merges: [(self.pr.to_string(), self.clean.clone())].into(),
                pushed: self.pushed.clone(),
            });
        }
        if let Some(decision) = self.late {
            let late = MergeState {
                status: MergeStatus::Blocked,
                decision: Some(decision),
                ..self.clean.clone()
            };
            let late: BTreeMap<_, _> = [(self.pr.to_string(), late)].into();
            let mut first = self.github.merge_states_first.lock().expect("the fake");
            first.extend([late.clone(), late]);
        }
        (self.meanwhile)();
        self.approval.clone()
    }

    fn seen(&self, act: &Act, _: &Before, _: Option<&str>) -> Seen {
        match act {
            Act::Approve { .. } => self.approval.clone(),
            _ => self.merge.clone(),
        }
    }

    fn waits(&self, _: &Act, _: &Before) -> Option<HeldBack> {
        None
    }

    fn reserve(&self, _: &PullRequestRef) -> Result<FileLock, ActError> {
        let lock = FileLock::try_open(&self.locks.path().join("lock")).expect("a lock");
        lock.ok_or_else(|| ActError::Stands("another run approves it now".to_owned()))
    }

    fn withdraw(&self, act: &Act) -> Result<(), ActError> {
        assert!(matches!(act, Act::Approve { .. }), "{act:?}");
        self.withdrawn.set(self.withdrawn.get() + 1);
        match self.keeps {
            true => Err(ActError::Stands("HTTP 502".to_owned())),
            false => {
                *self.github.since.lock().expect("the fake") = None;
                Ok(())
            }
        }
    }
}

/// Breaks: write the entry after the approval, or leave the commit out of it.
#[test]
fn a_manager_s_merge_brings_the_approval_github_asks_for() -> Outcome {
    let shop = Shop::open()?;
    let desk = shop.desk()?;
    assert_eq!(shop.merged(&desk, "manager", &shop.request()?)?, Ok(true));
    assert_eq!(*shop.approvals.borrow(), [commit_id(HEAD)]);
    assert_eq!((shop.merges.get(), shop.withdrawn.get()), (1, 0));
    let thread = Shop::thread(&desk)?;
    assert!(thread.contains(&format!("approves {HEAD}")), "{thread}");
    Ok(())
}

/// Break: merge the approved request with no facts written, as `Company::land` does for every other merge.
#[test]
fn a_pinned_line_merged_with_the_approval_writes_its_facts() -> Outcome {
    let mut shop = Shop::open()?;
    let url = shop.pr.to_string();
    Case::good().in_docs().tell(&mut shop.github, &url);
    let desk = shop
        .desk()?
        .with_a_line_pinned(SECOND_REPO, DOCS, OF, &[])?;
    assert_eq!(shop.merged(&desk, "manager", &shop.request()?)?, Ok(true));
    let thread = Shop::thread(&desk)?;
    assert!(thread.contains("every check passed there"), "{thread}");
    Ok(())
}

/// Break: approve in every repository.
#[test]
fn only_a_repository_the_company_names_is_approved_there() -> Outcome {
    let shop = Shop {
        named: false,
        ..Shop::open()?
    };
    let why = shop.refused(&shop.desk()?)?;
    assert!(why.contains("approv"), "{why}");
    Ok(())
}

/// Break: ask how the main branch stands only where no approval is missing.
#[test]
fn nothing_is_approved_onto_a_red_main() -> Outcome {
    let mut shop = Shop::open()?;
    shop.mains = MainRow::read(&format!(
        "[[main]]\nrepo = {SECOND_REPO:?}\nrepair = \"30m\"\nstops_merges = true\n\
         workflows = {{ \"ci.yml\" = \"ci\" }}\n"
    ))?;
    let asked = [SECOND_REPO, "ci.yml", "push", TRUNK].map(str::to_owned);
    let red = vec![pushed(7, "ci.yml", Conclusion::Failure)?];
    shop.github.workflow_runs = BTreeMap::from([(asked, red)]).into();
    let failed = vec![job("ci", true, Conclusion::Failure)];
    shop.github
        .attempts
        .insert((SECOND_REPO.to_owned(), 7), failed);
    let why = shop.refused(&shop.desk()?)?;
    assert!(why.contains("--mends"), "{why}");
    Ok(())
}

/// Break: check the merge's files in `land` alone, after the approval.
#[test]
fn faulty_files_are_never_approved() -> Outcome {
    let mut shop = Shop::open()?;
    shop.faulty = Some("a brief names a stale command.".to_owned());
    let why = shop.refused(&shop.desk()?)?;
    assert!(why.starts_with("a brief names a stale command."), "{why}");
    Ok(())
}

/// Break: ask in `land` alone, after the approval.
#[test]
fn what_waits_for_an_answer_is_never_approved() -> Outcome {
    let mut shop = Shop::open()?;
    shop.asks = Some(Answered::by(None));
    let why = shop.refused(&shop.desk()?)?;
    assert_eq!(why, "Name a key.");
    Ok(())
}

/// Break: ask for a role that owns the merge, not for the manager.
#[test]
fn no_other_member_s_merge_is_approved() -> Outcome {
    let shop = Shop::open()?;
    let desk = shop.desk()?;
    for key in ["developer", "team-lead", "peer"] {
        assert!(shop.merged(&desk, key, &shop.request()?)?.is_err(), "{key}");
    }
    assert_eq!(*shop.approvals.borrow(), []);
    Ok(())
}

/// Break: let a joint request or `--reverts` through.
#[test]
fn a_joint_request_and_a_revert_are_not_approved() -> Outcome {
    let other = format!("https://github.com/{SECOND_REPO}/pull/3");
    let mut joint = Shop::open()?;
    let url = joint.pr.to_string();
    joint.github.joins(&url, &[&other])?;
    let why = joint.refused(&joint.desk()?)?;
    assert!(why.contains("it is a joint request"), "{why}");

    let shop = Shop::open()?;
    let reverts = MergeRequest {
        reverts: Some(other.parse()?),
        ..shop.request()?
    };
    let refused = shop.merged(&shop.desk()?, "manager", &reverts)?;
    assert!(refused.is_err(), "{refused:?}");
    assert_eq!(*shop.approvals.borrow(), []);
    Ok(())
}

/// Breaks: count an approve of an older commit, or a word that asks for changes.
#[test]
fn every_reviewer_has_approved_this_very_commit() -> Outcome {
    for (sha, decision) in [(OLD, Decision::Approve), (HEAD, Decision::Changes)] {
        let shop = Shop::open()?;
        let desk = shop.desk()?;
        let last = Verdict {
            subject: subject(&shop.pr.to_string()).into(),
            sha: Some(commit_id(sha)),
            ..verdict_of("team-lead", decision)
        };
        desk.write_as("team-lead", last)?;
        shop.refused(&desk)?;
    }
    Ok(())
}

/// Break: drop every stop with the approval's.
#[test]
fn any_other_stop_refuses_first() -> Outcome {
    let shop = Shop::open()?;
    let desk = shop.desk()?;
    desk.holds
        .0
        .replace(Some(vec![Told::hold_on(&shop.pr.to_string())?]));
    let why = shop.refused(&desk)?;
    assert!(why.contains("dev-1"), "{why}");

    let mut shop = Shop::open()?;
    shop.github.ci.values_mut().for_each(|ci| ci.draft = true);
    let why = shop.refused(&shop.desk()?)?;
    assert!(why.contains("draft"), "{why}");

    let shop = Shop::open()?;
    let why = shop.refused(&shop.unaudited()?)?;
    assert!(why.contains("security-auditor"), "{why}");
    Ok(())
}

impl Shop<'_> {
    /// One whose request changes a path of the owner's, and its desk.
    fn of_the_owner() -> Outcome<(Self, Desk)> {
        let mut shop = Shop::open()?;
        shop.github
            .files
            .insert(shop.pr.to_string(), vec!["alerts/a.yaml".to_owned()]);
        let desk = shop.desk()?;
        Ok((shop, desk))
    }
}

impl Desk {
    /// The owner's decision for its task, which `settles` says.
    pub(crate) fn decides(&self, settles: &str) -> Outcome<DecisionId> {
        let level = Level::Task {
            task: self.id().clone(),
            rows: Vec::new(),
        };
        self.decision_on("2026-12-17", level, Ends::Task, settles)
    }
}

/// Breaks: take a path of the owner's without a decision, or a decision that doesn't link the request.
#[test]
fn a_path_of_the_owner_s_needs_a_decision_that_links_it() -> Outcome {
    for (settles, approved) in [
        (None, false),
        (Some("who merges"), false),
        (Some("may merge"), true),
    ] {
        let (shop, desk) = Shop::of_the_owner()?;
        let url = shop.pr.to_string();
        let settles = settles.map(|settles| match approved {
            true => format!("{url} {settles}"),
            false => settles.to_owned(),
        });
        let decision = settles.map(|settles| desk.decides(&settles)).transpose()?;
        let request = MergeRequest {
            read: Some(Reading {
                at: LATER.parse()?,
                decision,
            }),
            decision,
            ..shop.request()?
        };
        let merged = shop.merged(&desk, "manager", &request)?;
        assert_eq!(merged.is_ok(), approved, "{merged:?}");
        assert_eq!(shop.approvals.borrow().len(), usize::from(approved));
    }
    Ok(())
}

/// A decision that does not link the request counts once an architect and a security auditor said that it covers the change
/// and its merger read it. Breaks: approve before it is read; refuse it once it was; or print less than the whole command.
#[test]
fn a_decision_that_does_not_link_it_counts_once_it_is_read() -> Outcome {
    let (shop, desk) = Shop::of_the_owner()?;
    let url = shop.pr.to_string();
    let yes = desk.decides("alerts may change")?;
    for role in ["architect", "security-auditor"] {
        let covers = Verdict {
            subject: subject(&url).into(),
            checks: vec![format!("covers:{yes}")],
            ..verdict_of(role, Decision::Approve)
        };
        desk.write_as(role, covers)?;
    }
    let mut request = MergeRequest {
        decision: Some(yes),
        ..shop.request()?
    };
    let why = shop
        .merged(&desk, "manager", &request)?
        .err()
        .ok_or("merged")?;
    assert_eq!(*shop.approvals.borrow(), [], "{why}");
    assert!(why.contains("It settles: alerts may change"), "{why}");
    let command = format!("`co pr merge {url} --at {HEAD} --decision {yes} --read ");
    let (_, read) = why.split_once(&command).ok_or(why.clone())?;
    let read = read.trim_end().strip_suffix('`').ok_or("the end")?;
    request.read = Some(read.parse()?);
    assert_eq!(shop.merged(&desk, "manager", &request)?, Ok(true));
    assert_eq!(shop.approvals.borrow().len(), 1);
    Ok(())
}

/// Break: approve what somebody outside opened.
#[test]
fn a_request_the_app_did_not_open_is_not_approved() -> Outcome {
    for opener in [Login::from("bo"), Login::from(OWNER_LOGIN)] {
        let mut shop = Shop::open()?;
        shop.github
            .ci
            .values_mut()
            .for_each(|ci| ci.opener = opener.clone());
        shop.refused(&shop.desk()?)?;
    }
    Ok(())
}

/// Breaks, one for each: leave the question out of [`HeadRecord::proves`]. The last pushes are those a commit's author
/// doesn't show: an account that wrote the owner's name into its commit.
#[test]
fn github_s_own_record_bears_the_commit_out() -> Outcome {
    type Change = fn(&mut HeadRecord);
    let cases: [(&str, Change); 11] = [
        ("is", |record| record.head = commit_id(OLD)),
        ("another repository", |record| record.own = false),
        ("by itself", |record| record.by_itself = true),
        ("mallory pushed", |record| {
            record.pushes[0].by = Some(Login::from("mallory"));
        }),
        ("ghost pushed", |record| record.pushes[1].by = None),
        ("who pushed", |record| record.pushes.truncate(1)),
        ("who pushed", |record| {
            record.pushes[1].after = commit_id(UNSEEN)
        }),
        ("names none", |record| record.required.clear()),
        ("from any app", |record| record.required[0].app = None),
        ("hasn't passed", |record| {
            record.runs[0].app = Some(RUNNER + 1)
        }),
        ("hasn't passed", |record| {
            record.runs[0].conclusion = Some(Conclusion::Skipped);
        }),
    ];
    for (says, change) in cases {
        let shop = Shop::recording(change)?;
        let why = shop.refused(&shop.desk()?)?;
        assert!(why.contains(says), "{says}: {why}");
    }
    Ok(())
}

/// A branch without a required check, and one whose required check was skipped. Breaks: take a check that has not run yet
/// for passed; take one from any app; or take a skipped one where the company names none.
#[test]
fn a_check_the_company_names_has_passed_at_this_commit() -> Outcome {
    let run = |app, conclusion| HeadRun {
        name: "Rust".to_owned(),
        app: Some(app),
        conclusion,
    };
    let skipped =
        |record: &mut HeadRecord| record.runs[0].conclusion = Some(Conclusion::Skipped);
    for asks in [false, true] {
        let shop = Shop {
            checks: vec!["Rust"],
            ..Shop::recording(|record| {
                skipped(record);
                record.runs.push(run(ACTIONS, Some(Conclusion::Success)));
                if !asks {
                    record.required.clear();
                }
            })?
        };
        let merged = shop.merged(&shop.desk()?, "manager", &shop.request()?)?;
        assert_eq!(merged, Ok(true), "a rule asks: {asks}");
    }
    let passed = || run(ACTIONS, Some(Conclusion::Success));
    for (says, ran) in [
        ("didn't run", vec![]),
        ("didn't run", vec![run(RUNNER, Some(Conclusion::Success))]),
        ("still runs", vec![passed(), run(ACTIONS, None)]),
        (
            "ended as failure",
            vec![passed(), run(ACTIONS, Some(Conclusion::Failure))],
        ),
        (
            "ended as skipped",
            vec![run(ACTIONS, Some(Conclusion::Skipped))],
        ),
    ] {
        let shop = Shop {
            checks: vec!["Rust"],
            ..Shop::recording(|record| {
                record.required.clear();
                record.runs.extend(ran);
            })?
        };
        let why = shop.refused(&shop.desk()?)?;
        assert!(
            why.contains("\"Rust\", which") && why.contains(says),
            "{why}"
        );
    }
    // A job is skipped too where the one it needs failed.
    let shop = Shop {
        checks: vec!["Rust"],
        ..Shop::recording(|record| {
            skipped(record);
            record.runs.push(run(ACTIONS, Some(Conclusion::Failure)));
        })?
    };
    let why = shop.refused(&shop.desk()?)?;
    assert!(why.contains("ended as failure"), "{why}");
    Ok(())
}

/// The merger read of it, and the check that the rules require passed. Break: ask what the merger has not read alone.
#[test]
fn no_check_failed_or_runs_where_he_approves() -> Outcome {
    let failed: fn(&mut Ci) = |ci| ci.failing = vec!["lint".to_owned()];
    let runs: fn(&mut Ci) = |ci| ci.state = Some(RollupState::Pending);
    for (says, change) in [("lint", failed), ("still running", runs)] {
        let mut shop = Shop::open()?;
        shop.github.ci.values_mut().for_each(change);
        let why = shop.refused(&shop.desk()?.later())?;
        assert!(why.contains(says), "{why}");
    }
    Ok(())
}

/// Break: take the lock after the look.
#[test]
fn a_second_run_beside_the_first_approves_nothing() -> Outcome {
    let shop = Shop::open()?;
    let first = shop.reserve(&shop.pr)?;
    let why = shop.refused(&shop.desk()?)?;
    assert!(why.contains("another run"), "{why}");
    drop(first);
    Ok(())
}

/// Break: approve again where the first approval stands and GitHub still asks.
#[test]
fn a_commit_he_approved_already_gets_no_second_approval() -> Outcome {
    let mut shop = Shop::open()?;
    let stands = GitHubReview {
        author: OWNER_LOGIN.to_owned(),
        ..review(3, ReviewState::Approved)
    };
    shop.github.posted.insert(shop.pr.to_string(), vec![stands]);
    let why = shop.refused(&shop.desk()?)?;
    assert!(why.contains("one stands at"), "{why}");
    Ok(())
}

/// Break: go on when the thread can't be written.
#[test]
fn nothing_is_approved_that_the_thread_does_not_tell() -> Outcome {
    let shop = Shop::open()?;
    let desk = shop.desk()?;
    let thread = desk.path(&format!("threads/{}-4.md", SECOND_REPO.replace('/', "-")));
    fs::remove_file(&thread)?;
    fs::create_dir(&thread)?;
    let why = shop.refused(&desk)?;
    assert!(why.contains("its thread can't be written"), "{why}");
    Ok(())
}

/// Breaks: merge by the look from before the approval; leave the approval standing; or keep the commit out of the words.
#[test]
fn a_hold_or_a_push_after_the_approval_stops_the_merge_and_takes_it_back() -> Outcome {
    let shop = Shop::open()?;
    let desk = shop.desk()?;
    let hold = Told::hold_on(&shop.pr.to_string())?;
    let held = Shop {
        meanwhile: Box::new(|| drop(desk.holds.0.replace(Some(vec![hold.clone()])))),
        ..shop
    };
    let why = held.stopped(&desk)?;
    assert!(why.contains("dev-1") && why.contains(HEAD), "{why}");
    assert_eq!((held.merges.get(), held.withdrawn.get()), (0, 1));
    assert!(Shop::thread(&desk)?.contains("stands no more"));

    let pushed = Shop {
        pushed: Some(commit_id(OLD)),
        ..Shop::open()?
    };
    let why = pushed.stopped(&pushed.desk()?)?;
    assert!(why.contains(HEAD), "{why}");
    assert_eq!((pushed.merges.get(), pushed.withdrawn.get()), (0, 1));
    Ok(())
}

/// Break: end the wait at an answer that counts the approval and still calls the merge blocked.
#[test]
fn an_approval_waits_until_github_weighed_it() -> Outcome {
    for decision in [ReviewDecision::ReviewRequired, ReviewDecision::Approved] {
        let shop = Shop {
            late: Some(decision),
            ..Shop::open()?
        };
        let merged = shop.merged(&shop.desk()?, "manager", &shop.request()?)?;
        assert_eq!(
            (merged, shop.withdrawn.get()),
            (Ok(true), 0),
            "{decision:?}"
        );
    }
    Ok(())
}

/// Break: tell that it was taken back though GitHub refused.
#[test]
fn an_approval_that_stays_is_told_with_its_commit() -> Outcome {
    let shop = Shop {
        merge: Seen::NotDone {
            why: "GitHub refused it".to_owned(),
        },
        keeps: true,
        ..Shop::open()?
    };
    let desk = shop.desk()?;
    let why = shop.stopped(&desk)?;
    assert!(why.contains(&format!("{HEAD} STAYS APPROVED")), "{why}");
    assert!(Shop::thread(&desk)?.contains("STAYS APPROVED"));
    Ok(())
}

/// Break: take the approval back without asking GitHub whether the merge went through.
#[test]
fn a_merge_that_broke_off_without_an_answer_is_asked_for_first() -> Outcome {
    for (lands, withdrawn) in [(true, 0), (false, 1)] {
        let shop = Shop {
            lands,
            merge: Seen::Unknown {
                why: "the call broke off".to_owned(),
                until: None,
            },
            ..Shop::open()?
        };
        let why = shop.stopped(&shop.desk()?)?;
        assert_eq!(why.contains("as merged now"), lands, "{why}");
        assert_eq!((shop.merges.get(), shop.withdrawn.get()), (1, withdrawn));
    }
    Ok(())
}
