//! A pinned line (`[[gate.merge.pins]]`): the reviews that a pull request needs which moves it alone, and whose merge
//! that is.

use std::collections::BTreeSet;

use co_core::{Build, Config, Critical, Group, HeldBy, Ruling, Sha};
use co_fixtures::github::{FakeGitHub, opened};
use co_fixtures::tasks::{HEAD, URL, commit_id, pull};
use co_github::{ActionsRun, Compare, Conclusion, FileDiff, JobAttempt, RunEvent, RunStatus};
use co_review::live::{Live, Read};
use co_store::task::{Judge, Said};

use crate::fixture::Outcome;

/// A path that the sample tables take a security auditor's and an architect's review for.
const PATH: &str = "build/company.toml";
/// The repository whose commit the line names.
const OF: &str = "acme/site";
/// The commit it named, the one it names now, and the pull request's base.
const WAS: &str = "1111111111111111111111111111111111111111";
const NEW: &str = "2222222222222222222222222222222222222222";
const BASE: &str = "3333333333333333333333333333333333333333";
const PINS: &str = r#"
[[gate.merge.pins]]
repo = "ada/company"
path = "build/company.toml"
key = "commit"
of = "acme/site"
requires = ["team-lead"]
"#;

/// A pull request, and what GitHub says of the commit it names.
struct Case {
    files: Vec<FileDiff>,
    /// The commits that main holds, and those that the new one follows.
    main: Vec<&'static str>,
    follows: Vec<&'static str>,
    run: ActionsRun,
}

impl Case {
    /// The line moves alone, to a later commit on main whose checks passed.
    fn good() -> Case {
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
        }
    }

    fn patched(patch: &str, changes: u64) -> Case {
        let mut case = Case::good();
        case.files[0].patch = Some(patch.to_owned());
        case.files[0].changes = changes;
        case
    }

    fn github(&self) -> FakeGitHub {
        let mut github = FakeGitHub::default();
        let mut pr = opened(pull(URL), HEAD);
        pr.base_sha = Some(commit_id(BASE));
        github.prs.insert(URL.to_owned(), pr);
        let paths = self.files.iter().map(|file| file.filename.clone()).collect();
        github.files.insert(URL.to_owned(), paths);
        let compare = Compare {
            files: self.files.clone(),
            merge_base: BASE.to_owned(),
        };
        github.compares.insert((BASE.to_owned(), HEAD.to_owned()), compare);
        let held = |commit: &&str, head: &str| (OF.to_owned(), (*commit).to_owned(), head.to_owned());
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
        github.attempts.insert((OF.to_owned(), self.run.id), vec![jobs]);
        let runs = vec![self.run.clone()];
        github.head_runs_at.insert((OF.to_owned(), NEW.to_owned()), runs);
        github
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
        let live = Live::read(&github, &config, &pull(URL), Some(&head)).ok_or("no answer of GitHub")?;
        let judge = Judge {
            table: &config.approvals.merge,
            github: &github,
        };
        let ruling = judge.over(&pull(URL), &Said::default(), Some(&self.files))?;
        let Read::Head(at) = live.read else {
            return Err("another head".into());
        };
        Ok((at.required, ruling))
    }
}

/// A patch that takes the commit `from` out of the line and puts in `to`.
fn moves(from: &str, to: &str) -> String {
    format!("@@ -1,2 +1,2 @@\n repository = \"{OF}\"\n-commit = \"{from}\"\n+commit = \"{to}\"")
}

/// Breaks: leave out a condition of `FileDiff::swapped`, of `PinMove::made`, of `Judge::pinned` or of
/// `Commit::prove`, and its case needs the team lead alone.
#[test]
fn a_pinned_line_moves_on_its_own_review_only_to_a_later_commit_with_passed_checks() -> Outcome {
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
        ("another key", Case::patched(&whole.replace("commit", "repository"), 2)),
        ("a comment behind it", Case::patched(&(whole.clone() + " # new"), 2)),
        ("a branch's name", Case::patched(&moves(WAS, "main"), 2)),
        ("two lines put in", Case::patched(&whole.replace("\n-", "\n+"), 2)),
        ("a line that the patch does not show", Case::patched(&whole, 3)),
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
        assert!(needs.contains(&vec!["developer".to_owned()]), "{what}: {needs:?}");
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

    let (needs, _) = Case { main: vec![], ..Case::good() }.stands_by(&unreviewed)?;
    assert!(needs.contains(&vec!["security-auditor".to_owned()]), "{needs:?}");
    Ok(())
}

/// Break: give `PinnedLine::requires` a default, and a pin whose table forgot the key moves on no review.
#[test]
fn a_pinned_line_without_its_roles_does_not_read() -> Outcome {
    let build = Build::compiled();
    let config = Config::load(&build)?;
    let approvals = build.text("approvals.toml")? + &PINS.replace("requires = [\"team-lead\"]\n", "");
    let read = config.with_merge_gate(&approvals, &build.text("routing.toml")?);
    let Err(error) = read else {
        return Err("a pin without `requires` was read".into());
    };
    assert!(error.to_string().contains("requires"), "{error}");
    Ok(())
}
