//! A pinned line (`[[gate.merge.pins]]`): the reviews that a pull request needs which moves it alone, and whose merge
//! that is.

use std::collections::BTreeSet;

use co_core::{
    Build,
    Config,
    Critical,
    Decision,
    Group,
    HeldBy,
    PrLinked,
    PrState,
    Ruling,
    Sha,
};
use co_fixtures::{
    github::{
        FakeGitHub,
        OWNER_LOGIN,
        ci_at,
        opened,
    },
    tasks::{
        HEAD,
        REPO,
        URL,
        commit_id,
        pull,
        verdict_of,
    },
};
use co_github::{
    ActionsRun,
    CheckStands,
    Compare,
    Conclusion,
    FileDiff,
    HeadCheck,
    JobAttempt,
    Landed,
    MergeMethod,
    Outcome as Outcomes,
    RunEvent,
    RunStatus,
    Settlement,
    Size,
    Title,
};
use co_review::{
    live::{
        Live,
        Read,
        Reads,
    },
    merge::{
        MergeRequest,
        StopKind,
    },
};
use co_store::task::{
    Judge,
    MergedAlready,
    NoReviews,
    Pin,
    Said,
    Task,
};

use crate::{
    fixture::{
        Desk,
        LATER,
        Outcome,
        SECOND_REPO,
        approve,
    },
    merge::{
        Merge,
        github as merging,
    },
    state::Answers,
};

/// A path that the sample tables take a security auditor's and an architect's review for.
pub(crate) const PATH: &str = "build/company.toml";
/// The repository whose commit the line names.
pub(crate) const OF: &str = "acme/site";
/// The commit it named, the one it names now, and the pull request's base.
pub(crate) const WAS: &str = "1111111111111111111111111111111111111111";
pub(crate) const NEW: &str = "2222222222222222222222222222222222222222";
const BASE: &str = "3333333333333333333333333333333333333333";
/// A commit on the line's main between the one it named and the one it names now.
const BETWEEN: &str = "4444444444444444444444444444444444444444";
/// The files of each commit on the line's main.
const TREE: &str = "5555555555555555555555555555555555555555";
/// A request merged into the line's main.
pub(crate) const MERGED: &str = "https://github.com/acme/site/pull/5";
/// A request that no task links.
const UNLINKED: &str = "https://github.com/ada/company/pull/77";
const PINS: &str = r#"
[[gate.merge.pins]]
repo = "ada/company"
path = "build/company.toml"
key = "commit"
of = "acme/site"
requires = ["team-lead"]
"#;

/// A pull request, and what GitHub says of the commit it names.
pub(crate) struct Case {
    pub(crate) files: Vec<FileDiff>,
    /// The commits that main holds, and those that the new one follows.
    pub(crate) main: Vec<&'static str>,
    pub(crate) follows: Vec<&'static str>,
    pub(crate) run: ActionsRun,
    /// The merges after the named commit up to the new one, newest first: each one's request, none for a push, and
    /// who merged it.
    pub(crate) merges: Vec<(Option<&'static str>, &'static str)>,
}

impl Case {
    /// The line moves alone, to a later commit on main whose checks passed.
    pub(crate) fn good() -> Case {
        Case {
            files: vec![FileDiff {
                filename: PATH.to_owned(),
                status: "modified".to_owned(),
                previous_filename: None,
                blob: None,
                patch: Some(moves(WAS, NEW)),
                changes: 2,
            }],
            main: vec![NEW],
            follows: vec![WAS],
            run: ActionsRun {
                path: ".github/workflows/ci.yml".to_owned(),
                head_repo: OF.to_owned(),
                head_branch: "main".to_owned(),
                head_sha: commit_id(NEW),
                status: RunStatus::Completed,
                conclusion: Some(Conclusion::Success),
                event: RunEvent::Other,
                id: 7,
                attempt: 1,
            },
            merges: Vec::new(),
        }
    }

    /// The same move over `merges`.
    fn over(merges: Vec<(Option<&'static str>, &'static str)>) -> Case {
        Case {
            merges,
            ..Case::good().in_docs()
        }
    }

    fn patched(patch: &str, changes: u64) -> Case {
        let mut case = Case::good();
        case.files[0].patch = Some(patch.to_owned());
        case.files[0].changes = changes;
        case
    }

    pub(crate) fn github(&self) -> FakeGitHub {
        let mut github = merging();
        self.tell(&mut github, URL);
        github
    }

    /// Has `github` say this of the pull request at `url`.
    pub(crate) fn tell(&self, github: &mut FakeGitHub, url: &str) {
        let mut pr = opened(pull(url), HEAD);
        pr.base_sha = Some(commit_id(BASE));
        github.prs.insert(url.to_owned(), pr);
        let paths = self
            .files
            .iter()
            .map(|file| file.filename.clone())
            .collect();
        github.files.insert(url.to_owned(), paths);
        for file in &self.files {
            github.patches.extend(
                file.patch
                    .clone()
                    .map(|patch| (file.filename.clone(), patch)),
            );
            github.changes.insert(file.filename.clone(), file.changes);
        }
        let compare = Compare {
            files: self.files.clone(),
            merge_base: BASE.to_owned(),
        };
        github
            .compares
            .insert((BASE.to_owned(), HEAD.to_owned()), compare);
        let held = |commit: &&str, head: &str| {
            (OF.to_owned(), (*commit).to_owned(), head.to_owned())
        };
        let main = self.main.iter().map(|commit| held(commit, "main"));
        let follows = self.follows.iter().map(|commit| held(commit, NEW));
        github.holds = main.chain(follows).collect::<BTreeSet<_>>();
        github.lacks = [(WAS, NEW), (NEW, "main")]
            .map(|(commit, head)| held(&commit, head))
            .into_iter()
            .filter(|pair| !github.holds.contains(pair))
            .collect();
        let jobs = JobAttempt {
            id: 0,
            name: "ci".to_owned(),
            attempt: 1,
            machine: true,
            status: self.run.status.clone(),
            conclusion: self.run.conclusion.clone(),
            started: None,
            ended: None,
        };
        github
            .attempts
            .insert((OF.to_owned(), self.run.id), vec![jobs]);
        let runs = vec![self.run.clone()];
        github
            .head_runs_at
            .insert((OF.to_owned(), NEW.to_owned()), runs);
        let commits = [NEW, BETWEEN].into_iter().map(commit_id);
        let landed = self
            .merges
            .iter()
            .zip(commits)
            .map(|((pr, _), commit)| Landed {
                commit,
                tree: commit_id(TREE),
                parent: Some(commit_id(WAS)),
                pr: pr.map(pull),
            });
        let named = Landed {
            commit: commit_id(WAS),
            tree: commit_id(TREE),
            parent: None,
            pr: None,
        };
        github
            .merged_in
            .insert(OF.to_owned(), landed.chain([named]).collect());
        for (pr, by) in &self.merges {
            let settled = Settlement {
                state: PrState::Merged,
                title: Title {
                    text: "Ship".to_owned(),
                    outside: false,
                },
                at: None,
                by: (*by).to_owned(),
                base: "main".to_owned(),
                branch: "ship".to_owned(),
                fork: false,
                head: commit_id(HEAD),
                size: Some(Size {
                    files: 1,
                    added: 1,
                    removed: 0,
                }),
                commit: None,
            };
            github.settled.extend(pr.map(|pr| (pr.to_owned(), settled)));
        }
    }

    /// The groups it needs, and whose merge it is while nobody reviewed it.
    fn stands(&self) -> Outcome<(Vec<Group>, Ruling)> {
        self.stands_by(PINS)
    }

    /// The groups it needs under the pin table `pins`, and whose merge it is while nobody reviewed it.
    fn stands_by(&self, pins: &str) -> Outcome<(Vec<Group>, Ruling)> {
        let build = Build::compiled();
        let config = Config::load(&build)?;
        let approvals = build.text("approvals.toml")? + pins;
        let config = config.with_merge_gate(&approvals, &build.text("routing.toml")?)?;
        let github = self.github();
        let head: Sha = commit_id(HEAD);
        let reads = Reads {
            github: &github,
            config: &config,
            approvals: &NoReviews,
        };
        let live =
            Live::read(&reads, &pull(URL), Some(&head)).ok_or("no answer of GitHub")?;
        let judge = Judge {
            table: &config.approvals.merge,
            github: &github,
        };
        let ruling =
            judge.over(&pull(URL), &Said::default(), Some(&self.files), &NoReviews)?;
        let Read::Head(at) = live.read else {
            return Err("another head".into());
        };
        Ok((at.required, ruling))
    }
}

/// A patch that takes the commit `from` out of the line and puts in `to`.
fn moves(from: &str, to: &str) -> String {
    format!(
        "@@ -1,2 +1,2 @@\n repository = \"{OF}\"\n-commit = \"{from}\"\n+commit = \"{to}\""
    )
}

/// How a move stands whose new commit's checks on main go on: by default its request held main's last commit and the same
/// files, and passed `ci` and `browsers`.
struct Early {
    main: RunStatus,
    conclusion: Option<Conclusion>,
    /// Whether a job there failed.
    red: bool,
    checks: Vec<(&'static str, CheckStands)>,
    head_tree: &'static str,
    /// The commit of main that the request's head holds.
    on: &'static str,
}

impl Early {
    fn ended(outcome: Option<Outcomes>) -> CheckStands {
        CheckStands::Ended {
            outcome,
            started: None,
            ended: None,
        }
    }

    fn good() -> Early {
        let passed = Early::ended(Some(Outcomes::Passed));
        Early {
            main: RunStatus::InProgress,
            conclusion: None,
            red: false,
            checks: vec![("ci", passed), ("browsers", passed)],
            head_tree: TREE,
            on: WAS,
        }
    }

    /// The same, but that `browsers` stands so.
    fn browsers(stands: CheckStands) -> Early {
        let mut early = Early::good();
        early.checks[1].1 = stands;
        early
    }

    /// What the merge check finds.
    fn pin(self) -> Outcome<Pin> {
        let mut case = Case {
            merges: vec![(Some(MERGED), "ada")],
            ..Case::good()
        };
        case.run.status = self.main;
        case.run.conclusion = self.conclusion;
        let mut github = case.github();
        if self.red {
            let jobs = github.attempts.values_mut().next().ok_or("the jobs")?;
            let mut failed = jobs[0].clone();
            failed.name = "WebKit".to_owned();
            failed.status = RunStatus::Completed;
            failed.conclusion = Some(Conclusion::Failure);
            jobs.push(failed);
        }
        let head = Landed {
            commit: commit_id(HEAD),
            tree: commit_id(self.head_tree),
            parent: Some(commit_id(self.on)),
            pr: None,
        };
        github
            .merged_in
            .entry(OF.to_owned())
            .or_default()
            .push(head);
        let held = |commit: &str| (OF.to_owned(), commit.to_owned(), HEAD.to_owned());
        github.lacks.insert(held(WAS));
        github.lacks.remove(&held(self.on));
        github.holds.insert(held(self.on));
        let mut ci = ci_at(HEAD, None, "ship", "main");
        let checks = self.checks.into_iter();
        ci.checks = checks
            .map(|(name, stands)| HeadCheck {
                name: name.to_owned(),
                stands,
            })
            .collect();
        github.ci.insert(MERGED.to_owned(), ci);
        let build = Build::compiled();
        let approvals = build.text("approvals.toml")? + PINS;
        let config = Config::load(&build)?
            .with_merge_gate(&approvals, &build.text("routing.toml")?)?;
        let judge = Judge {
            table: &config.approvals.merge,
            github: &github,
        };
        Ok(judge.pin(&REPO.parse()?, &case.files, &MergedAlready)?)
    }
}

/// Breaks, each in turn, of `Commit::prove_early`: do not ask for the request's checks, or for `ci` or `browsers` alone;
/// take a skipped check for one that passed; do not ask for the last commit of main in its head; take its head's files
/// for the same; or ask no more whether a job on main is red,
/// or whether its run is over.
#[test]
fn a_pinned_line_moves_before_the_checks_on_main_end_where_its_files_passed_before()
-> Outcome {
    let Pin::Proven(proven) = Early::good().pin()? else {
        return Err("not proven".into());
    };
    let told = proven.to_string();
    let stands = format!(
        "but every one passed before the merge on the same files, at the head of {MERGED}"
    );
    assert!(told.contains(&stands), "{told}");

    let red = Early {
        red: true,
        ..Early::good()
    };
    let over = Early {
        main: RunStatus::Completed,
        conclusion: Some(Conclusion::Failure),
        ..Early::good()
    };
    let mut own = Early::good();
    own.checks[0].1 = Early::ended(Some(Outcomes::Failed));
    let mut none = Early::good();
    none.checks.truncate(1);
    let mut twice = Early::good();
    twice.checks.push(("browsers", CheckStands::Runs(None)));
    let moved = Early {
        on: BETWEEN,
        ..Early::good()
    };
    let other = Early {
        head_tree: WAS,
        ..Early::good()
    };
    let unpassed = "`browsers` has not passed at the head of";
    let cases = [
        ("a red job on main", red, "is red on main"),
        (
            "`ci` ended on main without a red job",
            over,
            "that ended in success, the newest",
        ),
        (
            "its own ci failed",
            own,
            "`ci` has not passed at the head of",
        ),
        (
            "its browsers failed",
            Early::browsers(Early::ended(Some(Outcomes::Failed))),
            unpassed,
        ),
        (
            "its browsers were skipped",
            Early::browsers(Early::ended(None)),
            unpassed,
        ),
        (
            "its browsers run",
            Early::browsers(CheckStands::Runs(None)),
            unpassed,
        ),
        ("a second run goes on", twice, unpassed),
        ("no browsers ran", none, unpassed),
        ("main moved on", moved, "the commit before it on main"),
        ("other files", other, "had other files at its head"),
    ];
    for (case, early, why) in cases {
        let Pin::Unproven(told) = early.pin()? else {
            return Err(format!("{case}: moved").into());
        };
        assert!(told.contains(why), "{case}: {told}");
    }
    Ok(())
}

/// Breaks: leave out a condition of `FileDiff::swapped`, of `PinMove::made`, of `Judge::pinned` or of
/// `Commit::prove`, and its case needs the team lead alone.
#[test]
fn a_pinned_line_moves_on_its_own_review_only_to_a_later_commit_with_passed_checks()
-> Outcome {
    let (needs, ruling) = Case::good().stands()?;
    assert_eq!(needs, [["team-lead"]]);
    assert_eq!(ruling, Ruling::Company);

    let mut beside = Case::good();
    let mut other = beside.files[0].clone();
    other.filename = "docs/flow.md".to_owned();
    beside.files.push(other);
    let mut elsewhere = Case::good();
    elsewhere.files[0].filename = "build/reviews.toml".to_owned();
    let mut new_file = Case::good();
    new_file.files[0].status = "added".to_owned();
    let mut fork = Case::good();
    fork.run.head_repo = "guest/site".to_owned();
    let mut branch = Case::good();
    branch.run.head_branch = "side".to_owned();
    let mut red = Case::good();
    red.run.conclusion = Some(Conclusion::Failure);
    let mut runs = Case::good();
    runs.run.status = RunStatus::InProgress;
    runs.run.conclusion = None;
    let whole = moves(WAS, NEW);
    let cases = [
        ("another file beside it", beside),
        ("another file", elsewhere),
        ("a new file", new_file),
        (
            "the repository too",
            Case::patched(
                &format!(
                    "-repository = \"{OF}\"\n+repository = \"guest/site\"\n-commit = \"{WAS}\"\n+commit = \"{NEW}\""
                ),
                4,
            ),
        ),
        (
            "another key",
            Case::patched(&whole.replace("commit", "repository"), 2),
        ),
        (
            "a comment behind it",
            Case::patched(&(whole.clone() + " # new"), 2),
        ),
        ("a branch's name", Case::patched(&moves(WAS, "main"), 2)),
        (
            "two lines put in",
            Case::patched(&whole.replace("\n-", "\n+"), 2),
        ),
        (
            "a line that the patch does not show",
            Case::patched(&whole, 3),
        ),
        (
            "an older commit",
            Case {
                follows: vec![],
                ..Case::good()
            },
        ),
        (
            "a commit off main",
            Case {
                main: vec![],
                ..Case::good()
            },
        ),
        ("a run of a fork", fork),
        ("a run of a branch", branch),
        ("a red run", red),
        ("a run that goes on", runs),
    ];
    for (what, case) in cases {
        let (needs, ruling) = case.stands()?;
        assert!(
            needs.contains(&vec!["security-auditor".to_owned()]),
            "{what}: {needs:?}"
        );
        assert!(
            needs.contains(&vec!["developer".to_owned()]),
            "{what}: {needs:?}"
        );
        let asked = matches!(
            &ruling,
            Ruling::Owner(Critical::Path {
                why: HeldBy::Asked { .. },
                ..
            })
        );
        assert!(asked, "{what}: {ruling:?}");
    }
    Ok(())
}

/// Break: give `Judge::pinned` the line's empty group as it stands, and the move waits for a group nobody fills.
#[test]
fn a_pinned_line_that_requires_no_role_moves_on_no_review() -> Outcome {
    let unreviewed = PINS.replace(r#"requires = ["team-lead"]"#, "requires = []");
    let (needs, ruling) = Case::good().stands_by(&unreviewed)?;
    assert!(needs.is_empty(), "{needs:?}");
    assert_eq!(ruling, Ruling::Company);

    let (needs, _) = Case {
        main: vec![],
        ..Case::good()
    }
    .stands_by(&unreviewed)?;
    assert!(
        needs.contains(&vec!["security-auditor".to_owned()]),
        "{needs:?}"
    );
    Ok(())
}

/// Break: give `PinnedLine::requires` a default, and a pin whose table forgot the key moves on no review.
#[test]
fn a_pinned_line_without_its_roles_does_not_read() -> Outcome {
    let build = Build::compiled();
    let config = Config::load(&build)?;
    let approvals =
        build.text("approvals.toml")? + &PINS.replace("requires = [\"team-lead\"]\n", "");
    let read = config.with_merge_gate(&approvals, &build.text("routing.toml")?);
    let Err(error) = read else {
        return Err("a pin without `requires` was read".into());
    };
    assert!(error.to_string().contains("requires"), "{error}");
    Ok(())
}

/// A path the merge tests' table asks no test run for.
pub(crate) const DOCS: &str = "docs/site.toml";

impl Case {
    /// The same move in [`DOCS`].
    pub(crate) fn in_docs(mut self) -> Case {
        self.files[0].filename = DOCS.to_owned();
        self
    }

    /// What the review stop of PR 9's merge says on `desk`, if it has one.
    fn unreviewed(&self, desk: &Desk) -> Outcome<Option<String>> {
        Case::unreviewed_on(desk, &self.github())
    }

    /// The same where `github` answers.
    fn unreviewed_on(desk: &Desk, github: &FakeGitHub) -> Outcome<Option<String>> {
        let request = MergeRequest {
            pr: URL.parse()?,
            sha: HEAD.parse()?,
            unnamed: None,
            read: None,
            decision: None,
            reverts: None,
        };
        let mut co = desk.co("team-lead");
        let state = co.state(github, &request.pr)?;
        let stops = co.stops(github, &request, &state)?;
        let mut review = stops
            .into_iter()
            .filter(|stop| stop.kind == StopKind::Review);
        Ok(review.next().map(|stop| stop.why))
    }

    /// The method PR 9 merged by when the team lead asks, having read all before `read`, or why it was refused; and
    /// its thread.
    fn merged(
        &self,
        desk: &Desk,
        read: Option<&str>,
    ) -> Outcome<(Result<MergeMethod, String>, String)> {
        let github = self.github();
        let read = read.map(str::parse).transpose()?;
        let merged = Merge {
            desk,
            github: &github,
            read,
        }
        .by("team-lead")?;
        Ok((merged, desk.held(&Task::thread_path(&pull(URL)))?))
    }
}

/// Breaks: keep `Company::stops`' review stop for a proven move that asks no role, and it asks for an approval; leave
/// out `Company::proven`, and the thread holds no facts.
#[test]
fn a_pinned_line_that_asks_no_role_needs_no_approval_and_its_merge_writes_the_facts()
-> Outcome {
    let desk = Desk::open()?.with_a_line_pinned(REPO, DOCS, OF, &[])?;
    let case = Case::good().in_docs();
    assert_eq!(case.unreviewed(&desk)?, None);
    let (merged, thread) = case.merged(&desk, None)?;
    assert!(merged.is_ok(), "{merged:?}");
    for fact in [
        format!("It moves the `commit` line of {DOCS} to {OF}@{NEW}"),
        "it changes that line and nothing else".to_owned(),
        format!("{NEW} is on main of {OF}"),
        format!("it is only ahead of {WAS}"),
        "every check passed there".to_owned(),
        format!("each merge since {WAS} had its reviews"),
    ] {
        assert!(thread.contains(&fact), "{fact} in {thread}");
    }

    let led = Desk::open()?.with_a_line_pinned(REPO, DOCS, OF, &["team-lead"])?;
    let lacks = case
        .unreviewed(&led)?
        .ok_or("no review stop for the team lead's line")?;
    assert_eq!(
        lacks,
        format!("{URL} has no approval of its newest version.")
    );
    Ok(())
}

/// Break: go by the table alone, and an architect and a security auditor are missing from a merge that is the company's.
#[test]
fn the_state_of_a_proven_move_misses_nobody_on_the_decision_it_names() -> Outcome {
    let path = "live/site.toml";
    let url = format!("https://github.com/{SECOND_REPO}/pull/2");
    let desk = Desk::open()?.with_a_line_pinned(SECOND_REPO, path, OF, &[])?;
    let linked = PrLinked {
        url: pull(&url).into(),
        author: "developer".to_owned(),
    };
    desk.write_as("developer", linked)?;
    let yes = desk.say_yes()?;
    assert!(desk.co("developer").decides(desk.id(), &pull(&url), yes)?);
    let untested = approve(&url, "team-lead", &["team-lead"]);
    desk.write_as("team-lead", untested)?;
    let asks = |mut case: Case| -> Outcome<bool> {
        path.clone_into(&mut case.files[0].filename);
        let mut github = Answers::passing().github(&url)?;
        case.tell(&mut github, &url);
        let state = desk.co("manager").stands(&github, &pull(&url))?;
        Ok(state.to_string().contains(&format!("covers:{yes}")))
    };
    assert!(!asks(Case::good())?, "the line alone moves");
    let unproven = Case {
        main: Vec::new(),
        ..Case::good()
    };
    assert!(asks(unproven)?, "to a commit that is not on main");
    Ok(())
}

/// Breaks: have `Company::lacks_at` tell what the approves lack alone, and the first needs one; let it judge the pinned
/// line of a request that no task links, and the last needs none.
#[test]
fn a_merged_move_of_a_pinned_line_lacks_what_its_merge_asked_for() -> Outcome {
    let lacks = |desk: &Desk, case: &Case| -> Outcome<Option<String>> {
        let github = case.github();
        Ok(desk
            .co("team-lead")
            .lacks_at(&github, &pull(URL), &commit_id(HEAD))?)
    };
    let desk = Desk::open()?.with_a_line_pinned(REPO, DOCS, OF, &[])?;
    let case = Case::good().in_docs();
    assert_eq!(lacks(&desk, &case)?, None);

    let none = "no approval of its newest version";
    let red = Case {
        run: ActionsRun {
            conclusion: Some(Conclusion::Failure),
            ..Case::good().run
        },
        ..Case::good().in_docs()
    };
    let why = lacks(&desk, &red)?.ok_or("a red commit moved on no review")?;
    assert!(
        why.starts_with(&format!("{none}, since its pinned line's fact fails: ")),
        "{why}"
    );

    let led = Desk::open()?.with_a_line_pinned(REPO, DOCS, OF, &["team-lead"])?;
    assert_eq!(lacks(&led, &case)?.as_deref(), Some(none));

    let github = {
        let mut github = case.github();
        case.tell(&mut github, UNLINKED);
        github
    };
    let unlinked =
        desk.co("team-lead")
            .lacks_at(&github, &pull(UNLINKED), &commit_id(HEAD))?;
    assert_eq!(unlinked.as_deref(), Some(none));
    Ok(())
}

/// Break: drop the objections from `State::unread`, and the move merges over the developer's changes.
#[test]
fn a_reviewers_standing_changes_stop_a_pinned_line_that_asks_no_role_until_read()
-> Outcome {
    let desk = Desk::open()?.with_a_line_pinned(REPO, DOCS, OF, &[])?;
    desk.write_as("developer", verdict_of("developer", Decision::Changes))?;
    let desk = desk.later();
    let (merged, thread) = Case::good().in_docs().merged(&desk, None)?;
    let Err(why) = merged else {
        return Err(format!("merged over the changes: {merged:?}").into());
    };
    assert!(why.contains("still asking for changes"), "{why}");
    assert!(!thread.contains("every check passed there"), "{thread}");
    let (merged, _) = Case::good().in_docs().merged(&desk, Some(LATER))?;
    assert!(merged.is_ok(), "{merged:?}");
    Ok(())
}

/// Break: let `Company::stops` lift the review stop on any pinned move, and each of these needs no approval.
#[test]
fn a_pinned_line_whose_fact_fails_needs_its_approvals_and_names_the_fact() -> Outcome {
    let desk = Desk::open()?.with_a_line_pinned(REPO, DOCS, OF, &[])?;
    let red = ActionsRun {
        conclusion: Some(Conclusion::Failure),
        ..Case::good().run
    };
    for (case, fact) in [
        (
            Case::patched(&format!("{}\n+other = 1", moves(WAS, NEW)), 3),
            "it changes more than the `commit` line",
        ),
        (
            Case {
                main: vec![],
                ..Case::good()
            },
            "is not on its repository's main",
        ),
        (
            Case {
                follows: vec![],
                ..Case::good()
            },
            "is not only ahead of",
        ),
        (
            Case {
                run: red,
                ..Case::good()
            },
            "has no run of .github/workflows/ci.yml on main that ended in success",
        ),
    ] {
        let lacks = case.in_docs().unreviewed(&desk)?.ok_or(fact)?;
        assert!(
            lacks.contains("no approval of its newest version") && lacks.contains(fact),
            "{lacks}"
        );
    }
    Ok(())
}

/// Break: take GitHub's silence on the pinned commit for a proven move, and it needs no approval.
#[test]
fn a_pinned_line_needs_its_approvals_while_github_is_silent_on_its_commit() -> Outcome {
    let desk = Desk::open()?.with_a_line_pinned(REPO, DOCS, OF, &[])?;
    let mut case = Case::good().in_docs();
    case.main.clear();
    case.follows.clear();
    let mut github = case.github();
    github.lacks.clear();
    let silent = Case::unreviewed_on(&desk, &github)?.ok_or("no review stop")?;
    assert!(
        silent.contains("GitHub did not say whether its pinned line may move"),
        "{silent}"
    );
    Ok(())
}

/// Breaks: leave out `Judge::unreviewed`, and each of these needs no approval; skip a merge on the owner's account, and
/// the second does too.
#[test]
fn a_pinned_line_needs_its_approvals_over_a_merge_without_its_reviews_and_names_it()
-> Outcome {
    let desk = Desk::open()?.with_a_line_pinned(REPO, DOCS, OF, &[])?;
    let after = || format!("{} merged without the reviews it needed", pull(MERGED));
    for (merges, fact) in [
        (vec![(Some(MERGED), "dev")], after()),
        (vec![(Some(MERGED), OWNER_LOGIN)], after()),
        (
            vec![(None, "")],
            format!("{} came to main through no pull request", commit_id(NEW)),
        ),
    ] {
        let lacks = Case::over(merges)
            .unreviewed(&desk)?
            .ok_or("no review stop")?;
        assert!(
            lacks.contains("no approval of its newest version") && lacks.contains(&fact),
            "{lacks}"
        );
    }
    Ok(())
}

/// Break: judge the pin in `Company::state` with `NoReviews`, and it needs an approval.
#[test]
fn a_pinned_line_moves_on_no_review_over_merges_the_company_approved() -> Outcome {
    let desk = Desk::open()?.with_a_line_pinned(REPO, DOCS, OF, &[])?;
    let linked = PrLinked {
        url: pull(MERGED).into(),
        author: String::new(),
    };
    desk.write_as("developer", linked)?;
    let desk = desk.approved(MERGED)?;
    assert_eq!(
        Case::over(vec![(Some(MERGED), "dev")]).unreviewed(&desk)?,
        None
    );
    Ok(())
}

/// Break: take reviews nobody read for given, and the move over a merge needs no review where no store is at hand.
#[test]
fn a_pinned_line_needs_its_approvals_where_the_reviews_of_a_merge_are_not_read() -> Outcome
{
    let unreviewed = PINS.replace(r#"requires = ["team-lead"]"#, "requires = []");
    let case = Case {
        merges: vec![(Some(MERGED), "dev")],
        ..Case::good()
    };
    let (needs, ruling) = case.stands_by(&unreviewed)?;
    assert!(
        needs.contains(&vec!["security-auditor".to_owned()]),
        "{needs:?}"
    );
    assert_ne!(ruling, Ruling::Company);
    Ok(())
}
