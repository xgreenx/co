//! Verdicts carried over a merge of the base that leaves the PR's own lines as they were, and verdicts whose
//! PR lines read as they are at a later commit.

use std::{
    cell::{
        Cell,
        RefCell,
    },
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fs,
    path::Path,
    sync::{
        Arc,
        Mutex,
        atomic::Ordering,
    },
    thread,
    time::Duration,
};

use co_core::{
    Build,
    Decision,
    Globs,
    Sha,
    Verdict,
    Whole as _,
    daemon::{
        Caller,
        Daemon,
        Handler as _,
        Unanswered,
    },
};
use co_fixtures::{
    github::{
        Asked,
        Batch,
        FakeGitHub,
        REPO,
        Read,
        Repo,
        TRUNK,
        Together,
    },
    pr,
    tasks::{
        URL,
        commit_id,
        pull,
        subject,
    },
};
use co_github::{
    AlwaysReadBy,
    Base,
    COMPARE_FILES,
    Carries,
    Carry,
    CarryError,
    Compare,
    FileDiff,
    GitHub as _,
    GitHubError,
    Hooks,
    KeptCarry,
    Known,
    Lent,
    Lines,
    Merged,
    News,
    ReadBy,
    SecondLook,
    Step,
    Tips,
    carry::{
        FRESH,
        KEPT_COMPARES,
        STANDS,
    },
};
use serde_json::value::{
    RawValue,
    to_raw_value,
};
use tempfile::TempDir;

use crate::{
    repo,
    sha,
};

const GATE_PY: &str = "build/co/gate.py";

fn ten() -> Vec<String> {
    (1..=10).map(|n| format!("line {n}")).collect()
}

/// A PR whose branch `feature` starts from the base `trunk` of a local repository GitHub's reads are answered from;
/// every commit holds the test's name, so no two tests share one.
struct Case {
    repo: TempDir,
    cache: TempDir,
    fork: String,
    github: FakeGitHub,
}

impl Case {
    fn new(name: &str) -> Self {
        let repo = TempDir::new().expect("a folder");
        repo.path().init(TRUNK);
        let mut case = Self {
            github: FakeGitHub::cloned(repo.path()),
            repo,
            cache: TempDir::new().expect("a folder"),
            fork: String::new(),
        };
        case.write(GATE_PY, &ten());
        case.write("test", &[name.to_owned()]);
        case.fork = case.path().commit_all("start");
        case.git(&["checkout", "-q", "-b", "feature"]);
        case
    }

    fn path(&self) -> &Path {
        self.repo.path()
    }

    fn git(&self, args: &[&str]) -> String {
        self.path().run(args)
    }

    fn write(&self, path: &str, lines: &[String]) {
        let at = self.path().join(path);
        fs::create_dir_all(at.parent().expect("a parent")).expect("a folder");
        fs::write(
            at,
            lines.iter().map(|l| format!("{l}\n")).collect::<String>(),
        )
        .expect("a file");
    }

    fn on(&self, branch: &str) {
        self.git(&["checkout", "-q", branch]);
    }

    /// Commits `path` with line `at` (from 1) replaced.
    fn change(&self, path: &str, at: usize, line: &str, message: &str) -> String {
        let text = fs::read_to_string(self.path().join(path)).expect("a file");
        let mut lines: Vec<String> = text.lines().map(str::to_owned).collect();
        lines[at - 1] = line.to_owned();
        self.write(path, &lines);
        self.path().commit_all(message)
    }

    /// Commits a README line on trunk.
    fn main_moves(&self, line: &str) -> String {
        self.on(TRUNK);
        self.write("README.md", &[line.to_owned()]);
        self.path().commit_all(line)
    }

    /// Merges trunk into feature; on a conflict, `gate.py` is resolved to ten lines with `resolve`'s put in.
    fn merge_base(&self, resolve: &[(usize, &str)]) -> String {
        if self.merges(TRUNK) {
            return self.path().head();
        }
        let mut lines = ten();
        for (at, line) in resolve {
            lines[at - 1] = (*line).to_owned();
        }
        self.resolved(&lines)
    }

    /// Merges `branch` into feature; false on a conflict, left to resolve.
    fn merges(&self, branch: &str) -> bool {
        self.on("feature");
        self.path()
            .git(&["merge", "-q", "--no-edit", branch])
            .is_ok()
    }

    fn resolved(&self, lines: &[String]) -> String {
        self.write(GATE_PY, lines);
        self.git(&["add", "-A"]);
        self.git(&["-c", "core.editor=true", "merge", "--continue"]);
        self.path().head()
    }

    /// The PR's head is `sha`, based on trunk.
    fn head(&mut self, sha: &str) {
        self.github.add(URL, sha, &[GATE_PY]);
    }

    /// The PR's head is `sha`, based on trunk at `tip`.
    fn based(&mut self, sha: &str, tip: &str) {
        self.head(sha);
        self.github.prs.get_mut(URL).expect("the PR").base_sha = Some(commit_id(tip));
    }

    fn known(&self) -> Known {
        Known::new(self.cache.path())
    }

    fn carried(&self, sha: &str) -> Vec<String> {
        let heads = self.heads(sha).expect("GitHub answers");
        heads.into_iter().map(String::from).collect()
    }

    fn heads(&self, sha: &str) -> Result<Vec<Sha>, CarryError> {
        Carry::new(&self.github, self.known(), Carry::monotonic())
            .heads(&pull(URL), &commit_id(sha))
    }

    fn kept(&self, sha: &str, verdict: &Verdict) -> bool {
        Carry::new(&self.github, self.known(), Carry::monotonic())
            .kept(&pull(URL), &commit_id(sha), verdict)
            .expect("GitHub answers")
    }
}

fn verdict(sha: &str, base_sha: Option<&str>) -> Verdict {
    Verdict {
        subject: subject(URL).into(),
        sha: Some(commit_id(sha)),
        role: "reviewer".into(),
        decision: Decision::Approve,
        checks: Vec::new(),
        note: String::new(),
        required: Default::default(),
        name: "rev-1".to_owned(),
        base_sha: base_sha.map(commit_id),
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
        since_base: None,
        findings: Vec::new(),
        read: None,
    }
}

fn lines(text: &[&str]) -> Vec<String> {
    text.iter().map(|l| (*l).to_owned()).collect()
}

mod carries {
    use super::*;

    fn case(name: &str) -> (Case, String) {
        let case = Case::new(name);
        let a = case.change(GATE_PY, 3, "x = 1", "the PR's line");
        (case, a)
    }

    /// A clean merge of the base carries every verdict. Breaks: ask for the merge's lines once the branch has answered
    /// that it holds the commit merged in; `contains` false; or the chain carrying nothing.
    #[test]
    fn a_merge_s_base_and_its_lines_are_asked_for_together() {
        let (mut case, a) = case("a_merge_s_base_and_its_lines_are_asked_for_together");
        case.main_moves("main moved");
        let b = case.merge_base(&[]);
        case.head(&b);
        case.github.together =
            vec![Together::new(vec![Read::Contains, Read::Compare], 3)];
        assert_eq!(case.carried(&b), vec![a]);
    }

    /// Break: comparing context lines too.
    #[test]
    fn a_conflict_resolved_in_context_lines_carries() {
        let (mut case, a) = case("a_conflict_resolved_in_context_lines_carries");
        case.on(TRUNK);
        case.change(GATE_PY, 4, "line 4 on main", "main edits the next line");
        let b = case.merge_base(&[(3, "x = 1"), (4, "line 4 on main")]);
        case.head(&b);
        assert_eq!(case.carried(&b), vec![a]);
    }

    /// Break: `kept` true whatever the lines.
    #[test]
    fn one_changed_line_of_the_pr_voids() {
        let (mut case, _) = case("one_changed_line_of_the_pr_voids");
        case.on(TRUNK);
        case.change(GATE_PY, 4, "line 4 on main", "main edits the next line");
        let b = case.merge_base(&[(3, "x = 2"), (4, "line 4 on main")]);
        case.head(&b);
        assert_eq!(case.carried(&b), Vec::<String>::new());
    }

    /// Break: the `contains` check removed.
    #[test]
    fn a_merge_of_a_branch_outside_the_base_voids() {
        let (mut case, _) = case("a_merge_of_a_branch_outside_the_base_voids");
        case.git(&["checkout", "-q", "-b", "other", &case.fork]);
        case.write("README.md", &lines(&["another branch"]));
        case.path().commit_all("other");
        case.on("feature");
        case.git(&["merge", "-q", "--no-edit", "other"]);
        let b = case.path().head();
        case.head(&b);
        assert_eq!(case.carried(&b), Vec::<String>::new());
    }

    /// Break: the chain walking a commit with one parent.
    #[test]
    fn a_commit_on_top_of_the_merge_voids() {
        let (mut case, _) = case("a_commit_on_top_of_the_merge_voids");
        case.main_moves("main moved");
        case.merge_base(&[]);
        let c = case.change("README.md", 1, "and an edit", "after the merge");
        case.head(&c);
        assert_eq!(case.carried(&c), Vec::<String>::new());
    }

    /// The verdicts sit at the first merge, and a read for the second link fails. Without that failure two merges
    /// carry link by link, nearest first, so the latest verdict of a member reads first. Breaks: the chain stopping after
    /// its first link; or returning the heads found before the failure.
    #[test]
    fn a_read_that_fails_voids_the_whole_chain() {
        let (mut case, a) = case("a_read_that_fails_voids_the_whole_chain");
        case.main_moves("main moved 1");
        let b1 = case.merge_base(&[]);
        case.main_moves("main moved 2");
        let b2 = case.merge_base(&[]);
        case.head(&b2);
        assert_eq!(
            case.carried(&b2),
            vec![b1, a],
            "with no failure the chain reaches past the verdicts at b1"
        );
        let (mut case, _) =
            self::case("a_read_that_fails_voids_the_whole_chain, failing");
        case.main_moves("main moved 1");
        case.merge_base(&[]);
        case.main_moves("main moved 2");
        let b2 = case.merge_base(&[]);
        case.head(&b2);
        case.github.fail_after = Some(7);
        case.heads(&b2)
            .expect_err("the read for the second link failed");
        assert!(case.github.reads() > 7);
    }
}

/// The PR is approved at A on its stacked base `stack` (tip S). S lands on trunk by rebase, as a new commit; B merges
/// trunk in, and the PR's base moves to trunk. A merge of the base cannot carry: `merge-base(trunk, A)..A` still holds
/// S. The PR's own lines against trunk's tip at B are those against S at A.
mod restacked {
    use super::*;

    struct Stacked {
        case: Case,
        a: String,
        s: String,
    }

    fn stacked(name: &str) -> Stacked {
        let case = Case::new(name);
        case.git(&["checkout", "-q", "-b", "stack", &case.fork]);
        case.write("stack.txt", &lines(&["the base PR's file"]));
        let s = case.path().commit_all("the base PR");
        case.on("feature");
        case.git(&["merge", "-q", "--ff-only", "stack"]);
        let a = case.change(GATE_PY, 3, "x = 1", "the PR's line");
        case.main_moves("main moved");
        case.git(&["cherry-pick", &s]);
        Stacked { case, a, s }
    }

    impl Stacked {
        /// B is the PR's head, based on trunk at its tip now.
        fn moved(&mut self, b: &str) {
            let tip = self.case.git(&["rev-parse", TRUNK]);
            self.case.based(b, &tip);
        }

        fn given(&self) -> Verdict {
            verdict(&self.a, Some(&self.s))
        }
    }

    /// Break: `kept` comparing against the head instead of the verdict's commit.
    #[test]
    fn the_prs_own_lines_unchanged_carry_every_verdict() {
        let mut pr = stacked("the_prs_own_lines_unchanged_carry_every_verdict");
        let b = pr.case.merge_base(&[]);
        pr.moved(&b);
        assert_eq!(pr.case.carried(&b), Vec::<String>::new());
        assert!(pr.case.kept(&b, &pr.given()));
    }

    /// Break: `Carry::same` true whatever the lines.
    #[test]
    fn one_changed_line_of_the_pr_carries_nothing() {
        let mut pr = stacked("one_changed_line_of_the_pr_carries_nothing");
        pr.case.on("feature");
        pr.case
            .git(&["merge", "-q", "--no-edit", "--no-commit", TRUNK]);
        let mut changed = ten();
        changed[2] = "x = 2".into();
        pr.case.write(GATE_PY, &changed);
        pr.case.git(&["add", "-A"]);
        pr.case
            .git(&["-c", "core.editor=true", "commit", "-q", "--no-edit"]);
        let b = pr.case.path().head();
        pr.moved(&b);
        assert!(!pr.case.kept(&b, &pr.given()));
    }

    /// Where the base changed the PR's file, a line's place is not comparable. Break: `Carry::same` skipping the
    /// base's own compare.
    #[test]
    fn a_base_that_changed_a_file_of_the_pr_carries_nothing() {
        let mut pr = stacked("a_base_that_changed_a_file_of_the_pr_carries_nothing");
        pr.case.change(
            GATE_PY,
            9,
            "line 9 on main",
            "main edits the PR's file far from its line",
        );
        let b = pr.case.merge_base(&[]);
        pr.moved(&b);
        assert!(!pr.case.kept(&b, &pr.given()));
    }

    /// The oldest verdicts recorded no base tip, so nothing says what their reviewers read.
    #[test]
    fn a_verdict_with_no_recorded_base_tip_carries_nothing() {
        let mut pr = stacked("a_verdict_with_no_recorded_base_tip_carries_nothing");
        let b = pr.case.merge_base(&[]);
        pr.moved(&b);
        assert!(!pr.case.kept(&b, &verdict(&pr.a, None)));
        assert!(
            pr.case.kept(&b, &pr.given()),
            "the same verdict with its base tip carries"
        );
    }
}

mod on_base {
    use super::*;

    impl Case {
        fn on_base(&self, verdict: &Verdict) -> bool {
            Carry::new(&self.github, self.known(), Carry::monotonic())
                .on_base(&pull(URL), verdict)
                .expect("GitHub answers")
        }
    }

    /// Break: ask for the second compare of a pair once the first has answered.
    #[test]
    fn the_two_compares_that_tell_two_patches_apart_go_out_together() {
        let mut case =
            Case::new("the_two_compares_that_tell_two_patches_apart_go_out_together");
        let given = case.change(GATE_PY, 9, "x = 1", "the PR's line");
        let head = case.change(GATE_PY, 5, "y = 1", "one more line of the PR's");
        case.based(&head, &case.fork.clone());
        case.github.together = vec![Together::new(vec![Read::Compare], 2)];
        assert!(!case.kept(&head, &verdict(&given, Some(&case.fork))));
    }

    /// Break: `Carry::on_base` false.
    #[test]
    fn a_verdict_given_before_the_base_moved_on_is_on_it() {
        let mut case = Case::new("a_verdict_given_before_the_base_moved_on_is_on_it");
        let head = case.change(GATE_PY, 9, "x = 1", "the PR's line");
        let tip = case.main_moves("main moved");
        case.based(&head, &tip);
        assert!(case.on_base(&verdict(&head, Some(&case.fork))));
        assert!(case.on_base(&verdict(&head, Some(&tip))));
    }

    /// Break: `Carry::on_base` true.
    #[test]
    fn a_verdict_given_on_another_branch_is_not_on_the_base() {
        let mut case = Case::new("a_verdict_given_on_another_branch_is_not_on_the_base");
        case.git(&["checkout", "-q", "-b", "other"]);
        let other = case.change(GATE_PY, 1, "the other branch's line", "another branch");
        case.on("feature");
        case.git(&["merge", "-q", "--ff-only", "other"]);
        let head = case.change(GATE_PY, 9, "x = 1", "the PR's line");
        case.head(&head);
        assert!(!case.on_base(&verdict(&head, Some(&other))));
        assert!(!case.on_base(&verdict(&head, None)));
    }

    /// Break: `Carry::reads_on` true or false, or the two bases asked the other way round.
    #[test]
    fn a_verdict_reads_on_from_one_given_on_a_base_its_own_holds() {
        let mut case =
            Case::new("a_verdict_reads_on_from_one_given_on_a_base_its_own_holds");
        let head = case.change(GATE_PY, 9, "x = 1", "the PR's line");
        let tip = case.main_moves("main moved");
        case.based(&head, &tip);
        let reads_on = |before: Option<&str>, after: Option<&str>| {
            Carry::new(&case.github, case.known(), Carry::monotonic())
                .reads_on(&pull(URL), &verdict(&head, before), &verdict(&head, after))
                .expect("GitHub answers")
        };
        assert!(reads_on(Some(&case.fork), Some(&tip)));
        assert!(reads_on(Some(&tip), Some(&tip)));
        assert!(!reads_on(Some(&tip), Some(&case.fork)));
        assert!(!reads_on(None, Some(&tip)));
    }

    /// GitHub is asked once whether a tip holds a commit, and a later tip is asked anew. Break: keep no answer of no, or
    /// keep it by the branch.
    #[test]
    fn a_base_without_the_commit_is_asked_once_at_each_tip() {
        const LATER: &str = pr!(99);
        let mut case = Case::new("a_base_without_the_commit_is_asked_once_at_each_tip");
        let tip = case.fork.clone();
        let read_on = case.main_moves("main moved");
        case.on("feature");
        let head = case.change(GATE_PY, 9, "x = 1", "the PR's line");
        case.based(&head, &tip);
        case.github.add(LATER, &head, &[GATE_PY]);
        case.github.prs.get_mut(LATER).expect("the PR").base_sha =
            Some(commit_id(&case.main_moves("main moved again")));
        let given = verdict(&head, Some(&read_on));
        let mut carry = Carry::new(&case.github, case.known(), Carry::monotonic());
        for _ in 0..2 {
            assert!(!carry.on_base(&pull(URL), &given).expect("GitHub answers"));
        }
        let asked = Asked::Contains(REPO.to_owned(), read_on, tip);
        assert_eq!(case.github.count(&asked), 1);
        assert!(carry.on_base(&pull(LATER), &given).expect("GitHub answers"));
    }
}

/// What an answer of GitHub told of a PR.
mod told {
    use super::*;

    /// Its base and its head's parents are asked for no more. Break: keep either one out of `Carry::told`.
    #[test]
    fn a_carry_asks_for_nothing_it_was_told() {
        let mut case = Case::new("a_carry_asks_for_nothing_it_was_told");
        let head = case.change(GATE_PY, 9, "x = 1", "the PR's line");
        let tip = case.main_moves("main moved");
        case.based(&head, &tip);
        let mut carry = Carry::new(&case.github, case.known(), Carry::monotonic());
        carry.told(&pull(URL), &tips(&head, &case.fork, &tip), Duration::ZERO);
        assert!(
            carry
                .heads(&pull(URL), &commit_id(&head))
                .expect("GitHub answers")
                .is_empty()
        );
        let given = verdict(&head, Some(&tip));
        assert!(carry.on_base(&pull(URL), &given).expect("GitHub answers"));
        assert_eq!(case.github.count(&Asked::Parents(head)), 0);
        assert!(
            !case
                .github
                .batched
                .lock()
                .whole()
                .contains_key(&Batch::Tips)
        );
    }

    /// A tip read a moment ago stays the one of its pass, and an answer as old as [`FRESH`] is asked for again. Break: let
    /// the told tip replace it, or date it from when it was told.
    #[test]
    fn a_told_tip_replaces_no_fresh_one_and_ages_from_when_it_was_asked() {
        let mut case =
            Case::new("a_told_tip_replaces_no_fresh_one_and_ages_from_when_it_was_asked");
        let head = case.change(GATE_PY, 9, "x = 1", "the PR's line");
        let old = case.fork.clone();
        let tip = case.main_moves("main moved");
        case.based(&head, &tip);
        let on_tip = verdict(&head, Some(&tip));
        let holds = |first: Option<&str>, age: Duration| {
            let mut carry = Carry::new(&case.github, case.known(), Box::new(|| FRESH));
            for tip in first.into_iter().chain([old.as_str()]) {
                carry.told(&pull(URL), &tips(&head, &case.fork, tip), age);
            }
            carry.on_base(&pull(URL), &on_tip).expect("GitHub answers")
        };
        assert!(!holds(None, Duration::ZERO));
        assert!(holds(Some(&tip), Duration::ZERO));
        assert!(holds(None, FRESH));
    }

    /// A PR moved to another branch within the minute is judged by that one. Break: keep a fresh base whatever its
    /// branch, and a verdict on the old one still counts.
    #[test]
    fn a_told_branch_replaces_a_fresh_one_of_another_name() {
        let mut case = Case::new("a_told_branch_replaces_a_fresh_one_of_another_name");
        let head = case.change(GATE_PY, 9, "x = 1", "the PR's line");
        let old = case.fork.clone();
        let tip = case.main_moves("main moved");
        case.based(&head, &tip);
        let mut carry = Carry::new(&case.github, case.known(), Carry::monotonic());
        let first = tips(&head, &case.fork, &tip);
        carry.told(&pull(URL), &first, Duration::ZERO);
        let mut moved = tips(&head, &case.fork, &old);
        moved.base.branch = "release".to_owned();
        carry.told(&pull(URL), &moved, Duration::ZERO);
        let on_tip = verdict(&head, Some(&tip));
        assert!(!carry.on_base(&pull(URL), &on_tip).expect("GitHub answers"));
    }

    /// Earlier heads are judged by the present base. Break: keep them when the branch changes.
    #[test]
    fn earlier_heads_are_judged_by_the_present_base() {
        let mut case = Case::new("earlier_heads_are_judged_by_the_present_base");
        let a = case.change(GATE_PY, 3, "x = 1", "the PR's line");
        let m = case.main_moves("main moved");
        let b = case.merge_base(&[]);
        case.head(&b);
        case.git(&["branch", "release", &case.fork]);
        let mut carry = Carry::new(&case.github, case.known(), Carry::monotonic());
        let mut now = tips(&b, &a, &m);
        now.parents.push(commit_id(&m));
        carry.told(&pull(URL), &now, Duration::ZERO);
        let heads = |carry: &mut Carry<'_>| {
            carry
                .heads(&pull(URL), &commit_id(&b))
                .expect("GitHub answers")
        };
        assert_eq!(heads(&mut carry), [commit_id(&a)]);
        now.base = Base {
            branch: "release".to_owned(),
            tip: commit_id(&case.fork),
        };
        carry.told(&pull(URL), &now, Duration::ZERO);
        assert!(heads(&mut carry).is_empty());
    }

    /// An answer asked for before the kept one was read tells of an older moment. Break: let it replace the newer one.
    #[test]
    fn a_branch_asked_for_before_the_kept_one_was_read_replaces_nothing() {
        let mut case =
            Case::new("a_branch_asked_for_before_the_kept_one_was_read_replaces_nothing");
        let head = case.change(GATE_PY, 9, "x = 1", "the PR's line");
        let tip = case.main_moves("main moved");
        case.based(&head, &tip);
        let mut carry = Carry::new(&case.github, case.known(), Box::new(|| FRESH));
        carry.told(&pull(URL), &tips(&head, &case.fork, &tip), Duration::ZERO);
        let mut older = tips(&head, &case.fork, &case.fork);
        older.base.branch = "release".to_owned();
        carry.told(&pull(URL), &older, Duration::from_secs(1));
        let on_tip = verdict(&head, Some(&tip));
        assert!(carry.on_base(&pull(URL), &on_tip).expect("GitHub answers"));
    }

    fn tips(head: &str, parent: &str, tip: &str) -> Tips {
        Tips {
            base: Base {
                branch: TRUNK.to_owned(),
                tip: commit_id(tip),
            },
            head: commit_id(head),
            parents: vec![commit_id(parent)],
        }
    }
}

/// The PR stands on another one, `below`, whose head the verdict's commit A holds; both have trunk as their base. The
/// other one is squashed onto trunk, and B merges trunk in.
mod landed {
    use super::*;

    const OTHER: &str = "stack.txt";

    struct Pair {
        case: Case,
        /// The trunk the verdict was given on.
        read_on: String,
        a: String,
    }

    /// `below` changes line 1 of the shared file and adds one of its own, then the PR changes line 9.
    fn pair(name: &str) -> Pair {
        let case = Case::new(name);
        case.git(&["checkout", "-q", "-b", "below"]);
        case.change(GATE_PY, 1, "the other PR's line", "the PR below");
        case.write(OTHER, &lines(&["its file"]));
        case.path().commit_all("its file");
        case.on("feature");
        case.git(&["merge", "-q", "--ff-only", "below"]);
        let a = case.change(GATE_PY, 9, "x = 1", "the PR's line");
        let mut pair = Pair {
            read_on: case.fork.clone(),
            case,
            a,
        };
        pair.head(&pair.a.clone());
        pair
    }

    impl Pair {
        /// The PR's head is `b`, with trunk at its tip now.
        fn head(&mut self, b: &str) {
            let tip = self.case.git(&["rev-parse", TRUNK]);
            self.case.based(b, &tip);
        }

        /// `below` lands on trunk as one commit, after `edit`.
        fn lands(&mut self, edit: impl FnOnce(&Case)) {
            self.case.on(TRUNK);
            self.case.git(&["merge", "-q", "--squash", "below"]);
            edit(&self.case);
            let landed = self.case.path().commit_all("the PR below, as one commit");
            let head = self.case.git(&["rev-parse", "below"]);
            self.case.github.landed.push(Merged {
                number: 6,
                head: sha(&head),
                base: TRUNK.into(),
                landed: sha(&landed),
            });
        }

        /// Trunk merged into the PR, and whether the verdict at A counts there.
        fn kept(&mut self) -> bool {
            assert!(self.case.merges(TRUNK), "a clean merge");
            let b = self.case.path().head();
            self.head(&b);
            self.case.kept(&b, &verdict(&self.a, Some(&self.read_on)))
        }
    }

    /// Break: `Carry::kept` asking `same` alone.
    #[test]
    fn a_verdict_holds_once_the_pr_below_has_landed() {
        let mut pair = pair("a_verdict_holds_once_the_pr_below_has_landed");
        pair.case.main_moves("main moved");
        pair.lands(|_| {});
        pair.case.main_moves("main moved again");
        assert!(pair.kept());
    }

    /// Its new lines would reach trunk through the PR, read by nobody. Break: `Carry::landed` true while no PR below has landed.
    #[test]
    fn an_open_pr_below_keeps_nothing_until_it_lands() {
        let mut pair = pair("an_open_pr_below_keeps_nothing_until_it_lands");
        pair.case.on("below");
        pair.case.write("more.txt", &lines(&["not read yet"]));
        pair.case.path().commit_all("the PR below goes on");
        assert!(pair.case.merges("below"));
        let b = pair.case.path().head();
        pair.head(&b);
        assert!(!pair.case.kept(&b, &verdict(&pair.a, Some(&pair.read_on))));
        pair.lands(|_| {});
        assert!(pair.kept());
    }

    /// The verdict was given on the PR below itself. Break: count one given on the base branch alone.
    #[test]
    fn a_verdict_given_on_the_pr_below_holds_once_that_one_has_landed() {
        let mut pair =
            pair("a_verdict_given_on_the_pr_below_holds_once_that_one_has_landed");
        pair.read_on = pair.case.git(&["rev-parse", "below"]);
        pair.lands(|_| {});
        assert!(pair.kept());
    }

    /// Break: leave out what base the verdict was given on.
    #[test]
    fn an_open_pr_between_keeps_nothing() {
        let mut pair = pair("an_open_pr_between_keeps_nothing");
        pair.case.git(&["checkout", "-q", "-b", "between", "below"]);
        pair.case
            .write("between.txt", &lines(&["in an open PR alone"]));
        let between = pair.case.path().commit_all("the PR between");
        assert!(pair.case.merges("between"));
        pair.a = pair.case.path().head();
        pair.read_on = between;
        pair.lands(|_| {});
        assert!(!pair.kept());
    }

    /// Break: `Carry::landed` true whatever the PR's lines.
    #[test]
    fn one_changed_line_of_the_pr_keeps_nothing() {
        let mut pair = pair("one_changed_line_of_the_pr_keeps_nothing");
        pair.lands(|_| {});
        pair.case.on("feature");
        pair.case.change(GATE_PY, 9, "x = 2", "another line");
        assert!(!pair.kept());
    }

    /// Break: leave out the first of the three moves.
    #[test]
    fn a_file_of_the_pr_changed_by_the_pr_below_since_keeps_nothing() {
        let mut pair =
            pair("a_file_of_the_pr_changed_by_the_pr_below_since_keeps_nothing");
        pair.case.on("below");
        pair.case.change(
            GATE_PY,
            3,
            "later",
            "the PR below edits the shared file again",
        );
        pair.lands(|_| {});
        assert!(!pair.kept());
    }

    /// Break: leave out the second.
    #[test]
    fn a_file_of_the_pr_changed_on_trunk_before_the_landing_keeps_nothing() {
        let mut pair =
            pair("a_file_of_the_pr_changed_on_trunk_before_the_landing_keeps_nothing");
        pair.case.on(TRUNK);
        pair.case
            .change(GATE_PY, 4, "main", "main edits the shared file");
        pair.lands(|_| {});
        assert!(!pair.kept());
    }

    /// Break: leave out the third.
    #[test]
    fn a_file_of_the_pr_changed_on_trunk_after_the_landing_keeps_nothing() {
        let mut pair =
            pair("a_file_of_the_pr_changed_on_trunk_after_the_landing_keeps_nothing");
        pair.lands(|_| {});
        pair.case
            .change(GATE_PY, 4, "main", "main edits the shared file");
        assert!(!pair.kept());
    }

    /// Break: skip the compare of what landed with what the PR below held.
    #[test]
    fn a_pr_below_edited_as_it_landed_keeps_nothing() {
        let mut pair = pair("a_pr_below_edited_as_it_landed_keeps_nothing");
        pair.lands(|case| case.write("slipped.txt", &lines(&["in no PR"])));
        assert!(!pair.kept());
    }

    /// The PR's patch then holds the other's lines too, which only a verdict given on the base read. Break:
    /// `Carry::landed` true whatever the PR's lines.
    #[test]
    fn a_head_without_what_landed_keeps_the_verdict_that_read_the_other_s_lines_alone() {
        let mut pair = pair(
            "a_head_without_what_landed_keeps_the_verdict_that_read_the_other_s_lines_alone",
        );
        pair.case.main_moves("main moved");
        assert!(pair.case.merges(TRUNK));
        let b = pair.case.path().head();
        pair.lands(|_| {});
        pair.head(&b);
        let below = pair.case.git(&["rev-parse", "below"]);
        assert!(!pair.case.kept(&b, &verdict(&pair.a, Some(&below))));
        assert!(pair.case.kept(&b, &verdict(&pair.a, Some(&pair.read_on))));
    }

    /// Break: take the first PR that fits.
    #[test]
    fn two_prs_below_that_fit_keep_nothing() {
        let mut pair = pair("two_prs_below_that_fit_keep_nothing");
        pair.lands(|_| {});
        let same = pair.case.github.landed[0].clone();
        pair.case.github.landed.push(Merged { number: 7, ..same });
        assert!(!pair.kept());
    }

    /// Break: leave out the base's name.
    #[test]
    fn a_pr_below_merged_into_another_branch_keeps_nothing() {
        let mut pair = pair("a_pr_below_merged_into_another_branch_keeps_nothing");
        pair.lands(|_| {});
        pair.case.github.landed[0].base = "release".into();
        assert!(!pair.kept());
    }

    /// Break: count a file with no patch as one that changes nothing.
    #[test]
    fn a_file_of_the_pr_with_no_patch_keeps_nothing() {
        let mut pair = pair("a_file_of_the_pr_with_no_patch_keeps_nothing");
        fs::write(pair.case.path().join("logo.png"), [0, 159, 146, 150]).expect("a file");
        pair.a = pair.case.path().commit_all("the PR's picture");
        pair.lands(|_| {});
        assert!(!pair.kept());
    }
}

mod placed {
    use super::*;

    const STANZA: [&str; 6] = [
        "  name: x",
        "  image: y",
        "  ports: 80",
        "  env: z",
        "  args: w",
        "  tty: true",
    ];

    fn stanzas([first_set, second_set]: [bool; 2]) -> Vec<String> {
        let one = |set: bool| {
            let mut lines = lines(&STANZA[..3]);
            if set {
                lines.push("  readOnly: true".into());
            }
            lines.extend(super::lines(&STANZA[3..]));
            lines
        };
        [
            vec!["first:".to_owned()],
            one(first_set),
            vec!["second:".to_owned()],
            one(second_set),
        ]
        .concat()
    }

    /// The same added line in another place of the file has the same `+` lines. Break: `Carry::same`
    /// comparing without context.
    #[test]
    fn a_push_that_puts_the_prs_line_elsewhere_carries_nothing() {
        let mut case =
            Case::new("a_push_that_puts_the_prs_line_elsewhere_carries_nothing");
        let with =
            |at: usize| [&ten()[..at], &["assert ok".to_owned()], &ten()[at..]].concat();
        case.write(GATE_PY, &with(2));
        let a = case.path().commit_all("the PR adds a line");
        case.write(GATE_PY, &with(8));
        let c = case.path().commit_all("the line moves");
        let fork = case.fork.clone();
        case.based(&c, &fork);
        assert!(!case.kept(&c, &verdict(&a, Some(&fork))));
        assert!(
            case.kept(&a, &verdict(&a, Some(&fork))),
            "the verdict's own commit keeps it"
        );
    }

    /// Two stanzas with the same seven lines, so the context around the line is alike.
    /// Break: `Lines::of` dropping hunk headers for `same`.
    #[test]
    fn a_push_that_moves_the_line_to_a_twin_stanza_carries_nothing() {
        let mut case =
            Case::new("a_push_that_moves_the_line_to_a_twin_stanza_carries_nothing");
        case.on(TRUNK);
        case.write(GATE_PY, &stanzas([false, false]));
        let trunk = case.path().commit_all("two stanzas");
        case.on("feature");
        case.git(&["merge", "-q", "--ff-only", TRUNK]);
        case.write(GATE_PY, &stanzas([true, false]));
        let a = case.path().commit_all("the PR's setting");
        case.write(GATE_PY, &stanzas([false, true]));
        let c = case.path().commit_all("the setting moves");
        case.based(&c, &trunk);
        assert!(!case.kept(&c, &verdict(&a, Some(&trunk))));
    }

    /// The move rides in a merge of main on the same base. Break: `Lines::of` dropping hunk headers for
    /// `same`, with the merge's check alone left to refuse it.
    #[test]
    fn a_merge_of_main_that_moves_the_line_to_a_twin_stanza_carries_nothing() {
        let mut case = Case::new(
            "a_merge_of_main_that_moves_the_line_to_a_twin_stanza_carries_nothing",
        );
        case.on(TRUNK);
        case.write(GATE_PY, &stanzas([false, false]));
        let trunk = case.path().commit_all("two stanzas");
        case.on("feature");
        case.git(&["merge", "-q", "--ff-only", TRUNK]);
        case.write(GATE_PY, &stanzas([true, false]));
        let a = case.path().commit_all("the PR's setting");
        let tip = case.main_moves("main moved");
        case.on("feature");
        case.git(&["merge", "-q", "--no-edit", "--no-commit", TRUNK]);
        case.write(GATE_PY, &stanzas([false, true]));
        case.git(&["add", "-A"]);
        case.git(&["-c", "core.editor=true", "commit", "-q", "--no-edit"]);
        let b = case.path().head();
        case.based(&b, &tip);
        assert_eq!(case.carried(&b), Vec::<String>::new());
        assert!(!case.kept(&b, &verdict(&a, Some(&trunk))));
    }
}

/// The PR is approved at A, main changes the same file, and the author solves the conflict in a merge.
mod solved {
    use super::*;

    const OWN: &str = "assert ok";

    /// `lines` with `added` before line `at`, from 1.
    fn with(mut lines: Vec<String>, at: usize, added: &[&str]) -> Vec<String> {
        lines.splice(at - 1..at - 1, added.iter().map(|line| (*line).to_owned()));
        lines
    }

    /// Whether an approve of `approved` counts once main holds `main` and the merge is solved as `solved`.
    fn kept(name: &str, [approved, main, solved]: [Vec<String>; 3]) -> bool {
        let mut case = Case::new(name);
        case.write(GATE_PY, &approved);
        let a = case.path().commit_all("the PR's change");
        case.on(TRUNK);
        case.write(GATE_PY, &main);
        let tip = case.path().commit_all("main's change");
        assert!(!case.merges(TRUNK), "a conflict");
        let b = case.resolved(&solved);
        case.based(&b, &tip);
        case.kept(&b, &verdict(&a, Some(&case.fork)))
    }

    /// The PR replaces line 5 as main replaces line 6 and adds two lines at the top. Break: `Edits::moves` without what
    /// main adds above, or without what it takes out.
    #[test]
    fn each_line_of_the_pr_at_its_place_keeps_the_approve() {
        let edited = |edits: &[(usize, &str)]| {
            let mut lines = ten();
            for (at, line) in edits {
                lines[at - 1] = (*line).to_owned();
            }
            lines
        };
        let top = |lines: Vec<String>| with(lines, 1, &["one", "two"]);
        let name = "each_line_of_the_pr_at_its_place_keeps_the_approve";
        let approved = edited(&[(5, OWN)]);
        let main = top(edited(&[(6, "main")]));
        let solved = top(edited(&[(5, OWN), (6, "main")]));
        assert!(kept(name, [approved.clone(), main.clone(), solved]));
        for (what, edits) in [
            (
                "the PR's line in place of another",
                &[(4, OWN), (6, "main")][..],
            ),
            ("main's line gone", &[(5, OWN)]),
            (
                "one more line of the PR",
                &[(5, OWN), (6, "main"), (9, "more")],
            ),
            ("the PR's line edited", &[(5, "assert true"), (6, "main")]),
        ] {
            let solved = top(edited(edits));
            assert!(
                !kept(what, [approved.clone(), main.clone(), solved]),
                "{what}"
            );
        }
        let elsewhere = with(main.clone(), 9, &[OWN]);
        assert!(!kept("elsewhere", [approved, main, elsewhere]));
    }

    /// The file holds one line twice, the PR takes the first of the two out, and so does main. The author then takes out
    /// the second as well.
    #[test]
    fn a_second_equal_line_taken_out_is_not_what_was_read() {
        let mut case = Case::new("a_second_equal_line_taken_out_is_not_what_was_read");
        let mut twice = ten();
        twice[4] = "check".to_owned();
        twice[6] = "check".to_owned();
        let without = |out: &[usize]| -> Vec<String> {
            let left = twice.iter().enumerate().filter(|(at, _)| !out.contains(at));
            left.map(|(_, line)| line.clone()).collect()
        };
        case.on(TRUNK);
        case.write(GATE_PY, &twice);
        case.fork = case.path().commit_all("two checks");
        case.on("feature");
        case.git(&["merge", "-q", "--ff-only", TRUNK]);
        case.write(GATE_PY, &without(&[4]));
        let a = case.path().commit_all("the PR takes one check out");
        case.on(TRUNK);
        case.write(GATE_PY, &without(&[3, 4, 5]));
        case.write("other", &["more".to_owned()]);
        let tip = case.path().commit_all("main takes one check out");
        let b = match case.merges(TRUNK) {
            true => {
                case.write(GATE_PY, &without(&[3, 4, 5, 6]));
                case.path().commit_all("no check is left")
            }
            false => case.resolved(&without(&[3, 4, 5, 6])),
        };
        case.based(&b, &tip);
        assert!(
            !case.kept(&b, &verdict(&a, Some(&case.fork))),
            "no check is left, and the approve stands"
        );
    }

    /// The PR adds a file and edits one that main edited too, over a merge that main brought other files with. Breaks:
    /// tell a file that main alone changed, one whose lines only moved, or the new file as an old one.
    #[test]
    fn a_step_names_what_the_pr_changes_otherwise() {
        let mut case = Case::new("a_step_names_what_the_pr_changes_otherwise");
        case.write("kept.txt", &lines(&["the PR's"]));
        case.write("gone.txt", &lines(&["the PR's"]));
        case.path().commit_all("two files");
        let a = case.change(GATE_PY, 9, OWN, "the PR's line");
        case.on(TRUNK);
        case.write(GATE_PY, &with(ten(), 1, &["one"]));
        case.write("main.txt", &lines(&["main's"]));
        let tip = case.path().commit_all("main's change");
        assert!(case.merges(TRUNK));
        let merged = case.path().head();
        fs::remove_file(case.path().join("gone.txt")).expect("removed");
        case.write("new.toml", &lines(&["more"]));
        case.change(GATE_PY, 4, "x = 1", "one more line and a file");
        let b = case.path().head();
        case.based(&b, &tip);
        let given = verdict(&a, Some(&case.fork));
        let all_read = Globs::new(vec!["*.toml".to_owned()]).expect("a glob");
        let looking = |enforce_reviews| SecondLook {
            enforce_reviews,
            all_read: all_read.clone(),
            ..SecondLook::default()
        };
        let mut carry = Carry::new(&case.github, case.known(), Carry::monotonic())
            .looking(looking(false));
        let names = |names: &[&str]| {
            names
                .iter()
                .map(|name| (*name).to_owned())
                .collect::<BTreeSet<_>>()
        };
        let step = Step {
            changed: names(&[GATE_PY, "gone.txt"]),
            new: names(&["new.toml"]),
            all_read: Some("new.toml".to_owned()),
            others: names(&[]),
        };
        let (pr, b) = (pull(URL), commit_id(&b));
        assert_eq!(
            Carries::step(&mut carry, &pr, &b, &given).expect("told"),
            Some(step)
        );
        let mut carry = Carry::new(&case.github, case.known(), Carry::monotonic())
            .looking(looking(true));
        assert_eq!(
            Carries::step(&mut carry, &pr, &b, &given).expect("told"),
            None
        );
        let merged = carry.step(&pr, &commit_id(&merged), &given);
        assert_eq!(merged.expect("told"), Some(Step::default()));
    }

    /// The request edited `gate.py` and took `one` to `two` before the verdict; then it edits `gate.py` again, takes `two`
    /// to `three`, and touches three files of main: one edited, one removed, one moved. Breaks: tell an old file that it
    /// touches for the first time as one it changed before, or the old path of a move as none.
    #[test]
    fn a_file_of_main_that_a_step_touches_first_is_new_to_the_request() {
        let mut case =
            Case::new("a_file_of_main_that_a_step_touches_first_is_new_to_the_request");
        case.on(TRUNK);
        for file in ["one", "edited", "removed", "moved"] {
            case.write(file, &with(ten(), 5, &[file]));
        }
        case.fork = case.path().commit_all("four files");
        case.on("feature");
        case.git(&["merge", "-q", "--ff-only", TRUNK]);
        case.git(&["mv", "one", "two"]);
        let a = case.change(GATE_PY, 9, OWN, "the PR's line and a move");
        case.git(&["mv", "two", "three"]);
        case.git(&["mv", "moved", "to"]);
        case.git(&["rm", "-q", "removed"]);
        case.write("edited", &ten());
        let b = case.change(GATE_PY, 4, "x = 1", "one more line and three files");
        let fork = case.fork.clone();
        case.based(&b, &fork);
        let mut carry = Carry::new(&case.github, case.known(), Carry::monotonic())
            .looking(SecondLook {
                enforce_reviews: false,
                ..SecondLook::default()
            });
        let given = verdict(&a, Some(&fork));
        let step = Carries::step(&mut carry, &pull(URL), &commit_id(&b), &given)
            .expect("told")
            .expect("shown");
        assert_eq!(
            Vec::from_iter(&step.changed),
            [GATE_PY, "one", "two"],
            "touched before"
        );
        assert_eq!(
            Vec::from_iter(&step.new),
            ["edited", "moved", "removed", "three", "to"],
            "touched for the first time"
        );
    }

    /// A step of a changed `gate.py`, a new `new.toml`, which all read, and a new `new.sol`, by who judged it before.
    /// Breaks: leave a file of others among the new ones or find `all_read` in it, call a position that no entry of the
    /// file names, or let `only_read_by` win over `always_read_by`.
    #[test]
    fn a_step_sets_the_files_of_others_apart() {
        let mut case = Case::new("a_step_sets_the_files_of_others_apart");
        let a = case.change(GATE_PY, 9, OWN, "the PR's line");
        case.write("new.toml", &lines(&["more"]));
        case.write("new.sol", &lines(&["contract"]));
        case.change(GATE_PY, 4, "x = 1", "one more line and two files");
        let b = case.path().head();
        let fork = case.fork.clone();
        case.based(&b, &fork);
        let globs = |glob: &str| Globs::new(vec![glob.to_owned()]).expect("a glob");
        let by = |glob: &str, roles: &[&str]| ReadBy {
            files: globs(glob),
            roles: roles.iter().map(|role| (*role).to_owned()).collect(),
        };
        let second_look = SecondLook {
            enforce_reviews: false,
            all_read: globs("*.toml"),
            only_read_by: vec![
                by("new.*", &["developer"]),
                by("*.toml", &["architect"]),
                by("build/**", &[]),
            ],
            always_read_by: vec![AlwaysReadBy {
                files: globs("*.sol"),
                paths: Vec::new(),
                roles: vec!["security-auditor".to_owned()],
            }],
        };
        let mut carry = Carry::new(&case.github, case.known(), Carry::monotonic())
            .looking(second_look);
        let names = |names: &[&str]| {
            names
                .iter()
                .map(|name| (*name).to_owned())
                .collect::<BTreeSet<_>>()
        };
        for (role, new, all_read, others) in [
            (
                "developer",
                &["new.sol", "new.toml"][..],
                Some("new.toml"),
                &[GATE_PY][..],
            ),
            (
                "architect",
                &["new.toml"],
                Some("new.toml"),
                &[GATE_PY, "new.sol"],
            ),
            (
                "security-auditor",
                &["new.sol"],
                Some("new.sol"),
                &[GATE_PY, "new.toml"],
            ),
            ("team-lead", &[], None, &[GATE_PY, "new.sol", "new.toml"]),
        ] {
            let given = Verdict {
                role: role.into(),
                ..verdict(&a, Some(&case.fork))
            };
            let step = Carries::step(&mut carry, &pull(URL), &commit_id(&b), &given);
            assert_eq!(
                step.expect("told"),
                Some(Step {
                    changed: names(&[]),
                    new: names(new),
                    all_read: all_read.map(str::to_owned),
                    others: names(others),
                }),
                "{role}"
            );
        }
    }

    /// The PR touched `bin/co` and `src/till/a`, which the path rules of its repository and of another one name, and
    /// `notes` before the verdict, and changes each again. Breaks: call the auditor by its files alone, for a file that no rule
    /// names, or by a rule of another repository or importance; or call another position.
    #[test]
    fn who_is_called_first_for_a_kind_of_file_is_called_again() {
        let build = TempDir::new().expect("a folder");
        let second_look = "enforce_reviews = false\n[[always_read_by]]\nimportance = [\"gate\"]\n\
                           roles = [\"security-auditor\"]\n";
        let routing = "[triage]\nquestion = []\n[review]\nalways = []\n\
                       importance = { gate = [], design = [] }\n\
                       [[review.path]]\nrepo = \"ada/company\"\nglobs = [\"bin/**\"]\nimportance = \"gate\"\n\
                       [[review.path]]\nrepo = \"ada/company\"\nglobs = [\"docs/**\"]\nimportance = \"design\"\n\
                       [[review.path]]\nrepo = \"acme/site\"\nglobs = [\"src/**\"]\nimportance = \"gate\"\n\
                       [escalation]\nrounds = 3\nnext = {}\ntopic = {}\n";
        let roles = Build::compiled().text(Build::ROLES).expect("the roles");
        for (name, text) in [
            (Build::ROLES, roles.as_str()),
            ("routing.toml", routing),
            (SecondLook::FILE, second_look),
        ] {
            fs::write(build.path().join(name), text).expect("written");
        }
        let second_look = SecondLook::of(&Build::at(build.path())).expect("read");

        let mut case =
            Case::new("who_is_called_first_for_a_kind_of_file_is_called_again");
        let files = ["bin/co", "docs/a", "src/till/a", "notes"];
        for file in files {
            case.write(file, &ten());
        }
        let a = case.path().commit_all("four files");
        let fork = case.fork.clone();
        for (file, called) in files.into_iter().zip([true, false, false, false]) {
            case.on("feature");
            case.git(&["checkout", "-q", "--detach", &a]);
            let b = case.change(file, 4, "x = 1", file);
            case.based(&b, &fork);
            for role in ["security-auditor", "developer"] {
                let given = Verdict {
                    role: role.into(),
                    ..verdict(&a, Some(&fork))
                };
                let mut carry =
                    Carry::new(&case.github, case.known(), Carry::monotonic())
                        .looking(second_look.clone());
                let step = Carries::step(&mut carry, &pull(URL), &commit_id(&b), &given)
                    .expect("told")
                    .expect("shown");
                assert_eq!(Vec::from_iter(step.files()), [file]);
                let called = called && role == "security-auditor";
                assert_eq!(step.all_read.is_some(), called, "{role} for {file}");
            }
        }
    }

    /// Both add lines at one place. Those of the PR stand before main's or after them, never among them or around
    /// them. Break: let a line stand anywhere between the two, or judge each line of the PR alone.
    #[test]
    fn lines_that_both_add_at_one_place_stand_together() {
        let own = ["own 1", "own 2"];
        let (approved, main) =
            (with(ten(), 5, &own), with(ten(), 5, &["main 1", "main 2"]));
        for (order, keeps) in [
            (["own 1", "own 2", "main 1", "main 2"], true),
            (["main 1", "main 2", "own 1", "own 2"], true),
            (["main 1", "own 1", "own 2", "main 2"], false),
            (["own 1", "main 1", "main 2", "own 2"], false),
            (["own 2", "own 1", "main 1", "main 2"], false),
        ] {
            let solved = with(ten(), 5, &order);
            let name = order.join(", ");
            assert_eq!(
                kept(&name, [approved.clone(), main.clone(), solved]),
                keeps,
                "{name}"
            );
        }
    }
}

/// The PR only adds a line, and the resolution puts it in another place of the file, so the
/// PR's own lines read alike while it does something else. Break: the second comparison dropped from `kept`.
#[test]
fn a_pr_line_the_resolution_moves_elsewhere_in_its_file_voids() {
    let mut case =
        Case::new("a_pr_line_the_resolution_moves_elsewhere_in_its_file_voids");
    case.write(
        GATE_PY,
        &[&ten()[..5], &["assert ok".to_owned()], &ten()[5..]].concat(),
    );
    case.path().commit_all("the PR adds a line");
    case.on(TRUNK);
    case.change(GATE_PY, 5, "line 5 on main", "main edits next to it");
    assert!(!case.merges(TRUNK));
    let mut resolved = vec![ten()[0].clone(), "assert ok".into()];
    resolved.extend(ten()[1..4].iter().cloned());
    resolved.push("line 5 on main".into());
    resolved.extend(ten()[5..].iter().cloned());
    let b = case.resolved(&resolved);
    case.head(&b);
    assert_eq!(case.carried(&b), Vec::<String>::new());
}

/// GitHub resolves a short name to a tag first. Break: `contains` asked about the base's bare name.
#[test]
fn the_base_is_read_as_its_branch_never_a_tag_of_its_name() {
    let mut case = Case::new("the_base_is_read_as_its_branch_never_a_tag_of_its_name");
    let a = case.change(GATE_PY, 3, "x = 1", "the PR's line");
    case.main_moves("main moved");
    let b = case.merge_base(&[]);
    case.git(&["tag", TRUNK, &case.fork]);
    case.head(&b);
    assert_eq!(case.carried(&b), vec![a]);
}

mod files {
    use super::*;

    fn compare(patch: &str, changes: u64) -> Compare {
        Compare {
            files: vec![FileDiff {
                filename: GATE_PY.into(),
                status: "modified".into(),
                previous_filename: None,
                blob: None,
                patch: Some(patch.into()),
                changes,
            }],
            merge_base: String::new(),
        }
    }

    /// A PR whose file `test`, holding `content`, moved to `moved`; and the commit of the move.
    fn moved(name: &str, content: &[u8]) -> (Case, String) {
        let case = Case::new(name);
        case.on(TRUNK);
        fs::write(case.path().join("test"), content).expect("a file");
        case.path().commit_all("the file");
        case.on("feature");
        case.git(&["merge", "-q", "--ff-only", TRUNK]);
        case.git(&["mv", "test", "moved"]);
        let a = case.path().commit_all("the PR moves the file");
        (case, a)
    }

    /// Break: `FileDiff::moved` always None.
    #[test]
    fn a_file_the_pr_only_moved_carries() {
        let (mut case, a) = moved("a_file_the_pr_only_moved_carries", b"one\ntwo\n");
        case.main_moves("main moved");
        let b = case.merge_base(&[]);
        case.head(&b);
        assert_eq!(case.carried(&b), vec![a]);
    }

    /// GitHub counts no changed line in a binary file, so a push that edits a moved one reads as the same move but for
    /// its blob. Break: `Lines::of` leaving the blob out.
    #[test]
    fn a_push_that_edits_a_moved_binary_file_carries_nothing() {
        let mut binary: Vec<u8> = (0..4096_u32).map(|n| (n % 251) as u8).collect();
        let (mut case, a) = moved(
            "a_push_that_edits_a_moved_binary_file_carries_nothing",
            &binary,
        );
        let tip = case.git(&["rev-parse", TRUNK]);
        let given = verdict(&a, Some(&tip));
        case.git(&[
            "commit",
            "-q",
            "--allow-empty",
            "-m",
            "a push that changes nothing",
        ]);
        let same = case.path().head();
        case.based(&same, &tip);
        assert!(case.kept(&same, &given));
        binary[9] = 0;
        fs::write(case.path().join("moved"), &binary).expect("a file");
        let edited = case.path().commit_all("a push that edits the file");
        case.based(&edited, &tip);
        let compare = case
            .github
            .compare(&repo(REPO), TRUNK, &edited)
            .expect("a compare");
        let file = &compare.files[0];
        assert_eq!(
            (file.status.as_str(), file.changes, &file.patch),
            ("renamed", 0, &None)
        );
        assert!(!case.kept(&edited, &given));
    }

    /// Break: `Lines::of` skipping a file with no patch.
    #[test]
    fn a_file_with_no_patch_that_is_no_move_is_an_error() {
        let hidden = |status: &str, blob: Option<&str>, changes: u64| {
            let mut compare = compare("", changes);
            let file = &mut compare.files[0];
            file.status = status.into();
            file.blob = blob.map(str::to_owned);
            file.patch = None;
            Lines::of(&compare, false)
        };
        assert!(hidden("renamed", Some("b"), 0).is_ok());
        for (status, blob, changes) in [
            ("renamed", None, 0),
            ("renamed", Some("b"), 9000),
            ("modified", Some("b"), 0),
            ("added", Some("b"), 0),
        ] {
            let read = hidden(status, blob, changes);
            assert!(
                matches!(read, Err(GitHubError::NoPatch { .. })),
                "{status} {blob:?} {changes}: {read:?}"
            );
        }
    }

    /// Break: `Lines::of` leaving a moved file out.
    #[test]
    fn a_file_the_merge_itself_moves_voids() {
        let mut case = Case::new("a_file_the_merge_itself_moves_voids");
        case.change(GATE_PY, 3, "x = 1", "the PR's line");
        case.main_moves("main moved");
        case.on("feature");
        case.git(&["merge", "-q", "--no-edit", "--no-commit", TRUNK]);
        case.git(&["mv", "test", "renamed"]);
        case.git(&["-c", "core.editor=true", "commit", "-q", "--no-edit"]);
        let b = case.path().head();
        case.head(&b);
        assert_eq!(case.carried(&b), Vec::<String>::new());
    }

    /// Break: `Lines::of` keeping only `+` and `-` lines.
    #[test]
    fn a_lost_last_newline_counts() {
        let kept = Lines::of(&compare("@@ -10 +10 @@\n-line 10\n+x = 1", 2), false)
            .expect("lines");
        let lost = Lines::of(
            &compare(
                "@@ -10 +10 @@\n-line 10\n+x = 1\n\\ No newline at end of file",
                2,
            ),
            false,
        )
        .expect("lines");
        assert_ne!(kept, lost);
    }

    /// GitHub cuts a long patch short and keeps its count. Break: `Lines::of` not counting.
    #[test]
    fn a_patch_with_fewer_lines_than_its_count_is_an_error() {
        let cut = Lines::of(&compare("@@ -10 +10 @@\n-line 10\n+x = 1", 40), false);
        assert!(matches!(cut, Err(GitHubError::CutPatch { files }) if files == GATE_PY));
    }
}

/// Break: the `FRESH` checks removed, or a failed read kept.
#[test]
fn a_read_that_failed_is_asked_again_after_a_minute() {
    let cache = TempDir::new().expect("a folder");
    let mut github = FakeGitHub::new();
    github.parents_fail = true;
    let clock = Cell::new(Duration::ZERO);
    let sha = "d".repeat(40);
    let mut carry =
        Carry::new(&github, Known::new(cache.path()), Box::new(|| clock.get()));
    carry
        .heads(&pull(URL), &commit_id(&sha))
        .expect_err("the read failed");
    carry
        .heads(&pull(URL), &commit_id(&sha))
        .expect_err("the read failed");
    assert_eq!(github.count(&Asked::Parents(sha.clone())), 1);
    clock.set(FRESH);
    carry
        .heads(&pull(URL), &commit_id(&sha))
        .expect_err("the read failed");
    assert_eq!(github.count(&Asked::Parents(sha)), 2);
}

/// A held carry reuses an answer older than `FRESH`, still reads one it never read, and reads again once let go.
/// Break: `fresh` ignoring `held`.
#[test]
fn a_held_carry_reuses_an_answer_past_a_minute() {
    let cache = TempDir::new().expect("a folder");
    let mut github = FakeGitHub::new();
    github.parents_fail = true;
    let clock = Cell::new(Duration::ZERO);
    let (sha, other) = ("d".repeat(40), "e".repeat(40));
    let mut carry =
        Carry::new(&github, Known::new(cache.path()), Box::new(|| clock.get()));
    carry
        .heads(&pull(URL), &commit_id(&sha))
        .expect_err("the read failed");
    carry.hold(true);
    clock.set(FRESH * 2);
    carry
        .heads(&pull(URL), &commit_id(&sha))
        .expect_err("the read failed");
    carry
        .heads(&pull(URL), &commit_id(&other))
        .expect_err("the read failed");
    assert_eq!(github.count(&Asked::Parents(sha.clone())), 1);
    assert_eq!(github.count(&Asked::Parents(other)), 1);
    carry.hold(false);
    carry
        .heads(&pull(URL), &commit_id(&sha))
        .expect_err("the read failed");
    assert_eq!(github.count(&Asked::Parents(sha)), 2);
}

/// A held carry reuses the PR's base branch and tip read over a minute ago, and reads them again once let go. Break:
/// `base` ignoring `held`.
#[test]
fn a_held_carry_reuses_the_pr_s_base_past_a_minute() {
    let cache = TempDir::new().expect("a folder");
    let (sha, given, tip) = ("d".repeat(40), "e".repeat(40), "f".repeat(40));
    let mut github = FakeGitHub::new();
    github.add(URL, &sha, &[GATE_PY]);
    let given = verdict(&given, Some(&tip));
    let clock = Cell::new(Duration::ZERO);
    let mut carry =
        Carry::new(&github, Known::new(cache.path()), Box::new(|| clock.get()));
    carry
        .kept(&pull(URL), &commit_id(&sha), &given)
        .expect("GitHub answers");
    carry.hold(true);
    clock.set(FRESH * 2);
    carry
        .kept(&pull(URL), &commit_id(&sha), &given)
        .expect("GitHub answers");
    assert_eq!(github.pulls(), 1);
    carry.hold(false);
    carry
        .kept(&pull(URL), &commit_id(&sha), &given)
        .expect("GitHub answers");
    assert_eq!(github.pulls(), 2);
}

/// The first question that needs a base reads those of all expected PRs in one query, and each answers its own PR's
/// questions; a question that needs none reads none, and a PR nobody expected is read as well. Break: read the asked
/// PR's base alone, or read them in `expect`.
#[test]
fn the_bases_of_the_expected_prs_are_read_once_at_the_first_need() {
    let cache = TempDir::new().expect("a folder");
    let known = Known::new(cache.path());
    let [second, third] = [10, 11].map(|n| format!("https://github.com/{REPO}/pull/{n}"));
    let (sha, given, tip) = ("d".repeat(40), "e".repeat(40), "f".repeat(40));
    let mut github = FakeGitHub::new();
    for url in [URL, &second, &third] {
        github.add(url, &sha, &[GATE_PY]);
    }
    let (repo, own) = (REPO.parse().expect("a repo"), sha.parse().expect("a sha"));
    known.keep_parents(&repo, &own, &[given.parse().expect("a sha")]);
    let mut carry = Carry::new(&github, known, Carry::monotonic());
    carry.expect(&[&pull(URL), &pull(&second)]);
    assert_eq!(
        carry.heads(&pull(URL), &commit_id(&sha)).expect("no merge"),
        Vec::<Sha>::new()
    );
    assert_eq!(github.pulls(), 0, "a head that is no merge needs no base");

    let given = verdict(&given, Some(&tip));
    for (url, reads) in [(URL, 1), (&second, 1), (&third, 2)] {
        carry
            .kept(&pull(url), &commit_id(&sha), &given)
            .expect("GitHub answers");
        assert_eq!(github.pulls(), reads, "{url}");
    }
}

/// Break: keep the bases GitHub named alone, and each expected PR sends the whole query again while it is refused or
/// leaves one out.
#[test]
fn a_base_query_that_fails_or_leaves_a_pr_out_is_sent_once_a_minute() {
    let given = verdict(&"e".repeat(40), Some(&"f".repeat(40)));
    let (sha, second) = ("d".repeat(40), format!("https://github.com/{REPO}/pull/10"));
    for (failing, whys) in [(BTreeSet::from([Batch::Tips]), 1), (BTreeSet::new(), 2)] {
        let cache = TempDir::new().expect("a folder");
        let github = FakeGitHub {
            failing,
            ..FakeGitHub::new()
        };
        let clock = Cell::new(Duration::ZERO);
        let mut carry =
            Carry::new(&github, Known::new(cache.path()), Box::new(|| clock.get()));
        carry.expect(&[&pull(URL), &pull(&second)]);
        for (at, queries) in [(Duration::ZERO, 1), (FRESH, 2)] {
            clock.set(at);
            let told = [URL, &second].map(|url| {
                let error = carry
                    .kept(&pull(url), &commit_id(&sha), &given)
                    .expect_err("GitHub names no base");
                error.source.to_string()
            });
            assert_eq!(
                BTreeSet::from(told).len(),
                whys,
                "a refused query's own error is every PR's"
            );
            assert_eq!(github.pulls(), queries);
        }
    }
}

/// Break: take a PR GitHub names no base of for one that carries nothing, and a verdict that may count reads as gone.
#[test]
fn a_pr_with_no_base_named_is_not_read() {
    let cache = TempDir::new().expect("a folder");
    let github = FakeGitHub::new();
    let mut carry = Carry::new(&github, Known::new(cache.path()), Carry::monotonic());
    let given = verdict(&"e".repeat(40), Some(&"f".repeat(40)));
    carry
        .kept(&pull(URL), &commit_id(&"d".repeat(40)), &given)
        .expect_err("no base is named");
}

/// Break: refuse every expected PR for the account whose limit is used up.
#[test]
fn a_paused_accounts_bases_leave_the_others_named() {
    let cache = TempDir::new().expect("a folder");
    let (sha, elsewhere) = ("d".repeat(40), "https://github.com/elsewhere/shop/pull/10");
    let mut github = FakeGitHub::new();
    github.add(URL, &sha, &[]);
    github.add(elsewhere, &sha, &[]);
    github.paused.insert("elsewhere".to_owned());
    let mut carry = Carry::new(&github, Known::new(cache.path()), Carry::monotonic());
    carry.expect(&[&pull(URL), &pull(elsewhere)]);
    let given = verdict(&"e".repeat(40), Some(&"f".repeat(40)));
    let error = carry
        .kept(&pull(elsewhere), &commit_id(&sha), &given)
        .expect_err("its account is paused");
    assert!(error.source.limited(), "{error}");
    let named = carry.kept(&pull(URL), &commit_id(&sha), &given);
    assert!(named.is_ok(), "{named:?}");
    assert_eq!(github.pulls(), 1, "one query names all");
}

/// A daemon that answers `answers` questions of a carry, then none.
struct Lends {
    carry: KeptCarry,
    answers: Cell<usize>,
    /// The last question.
    asked: RefCell<String>,
}

impl Daemon for Lends {
    fn ask_line(
        &self,
        route: &str,
        ask: &RawValue,
        _: Duration,
    ) -> Result<Box<RawValue>, Unanswered> {
        assert_eq!(self.carry.routes(), [route]);
        *self.asked.borrow_mut() = ask.get().to_owned();
        let left = self
            .answers
            .get()
            .checked_sub(1)
            .ok_or(Unanswered::NotRunning)?;
        self.answers.set(left);
        let caller = Caller {
            pid: 1,
            pid_version: 1,
        };
        Ok(to_raw_value(&self.carry.handle(&caller, route, ask))?)
    }
}

/// What a long-running process keeps of GitHub's answers while events tell it what moved.
mod announced {
    use super::*;

    const SECOND: Duration = Duration::from_secs(1);

    /// A kept carry whose time a test sets.
    struct Kept {
        github: Arc<FakeGitHub>,
        carry: KeptCarry,
        time: Arc<Mutex<Duration>>,
    }

    impl Kept {
        fn of(github: FakeGitHub, cache: &TempDir) -> Kept {
            let github = Arc::new(github);
            let time = Arc::new(Mutex::new(Duration::ZERO));
            let clock = time.clone();
            let clock = Box::new(move || *clock.lock().expect("no panic"));
            Kept {
                carry: KeptCarry::new(github.clone(), Known::new(cache.path()), clock),
                github,
                time,
            }
        }

        fn at(&self, time: Duration) {
            *self.time.lock().expect("no panic") = time;
        }

        fn hear(&self, news: News<'_>) {
            self.carry.hear(&repo(REPO), news);
        }

        /// Whether the PR's base is at `tip`, and how often GitHub was asked for a base so far.
        fn based_on(&self, tip: &str) -> (bool, usize) {
            let given = verdict(&"b".repeat(40), Some(&tip.repeat(40)));
            let on = self.carry.lend(|carry| carry.on_base(&pull(URL), &given));
            (on.expect("GitHub answers"), self.github.pulls())
        }
    }

    /// A PR on a base branch whose tip GitHub names as a commit of `f`s, and that holds no other commit.
    fn one_pr() -> FakeGitHub {
        let mut github = FakeGitHub::new();
        github.add(URL, &"d".repeat(40), &[GATE_PY]);
        github.prs.get_mut(URL).expect("the PR").base_sha =
            Some(commit_id(&"f".repeat(40)));
        github
    }

    /// A command asks the daemon each question once and reckons nothing. Breaks: ask the daemon the same twice; ask one
    /// that is gone again; or let a verdict count without its answer.
    #[test]
    fn a_command_asks_the_daemon_once_and_counts_nothing_without_an_answer() {
        let given = verdict(&"b".repeat(40), Some(&"f".repeat(40)));
        for lenient in [false, true] {
            let cache = TempDir::new().expect("a folder");
            let daemon = Lends {
                carry: Kept::of(one_pr(), &cache).carry,
                answers: Cell::new(1),
                asked: RefCell::default(),
            };
            let mut carry = Lent::new(&daemon, Carry::monotonic());
            if lenient {
                carry = carry.lenient();
            }
            for _ in 0..2 {
                assert!(carry.on_base(&pull(URL), &given).expect("an answer"));
            }
            daemon.answers.set(0);
            let gone = carry.reads_on(&pull(URL), &given, &given);
            daemon.answers.set(1);
            for told in [gone, carry.reads_on(&pull(URL), &given, &given)] {
                match (lenient, told) {
                    (true, told) => assert!(!told.expect("a record is made")),
                    (false, told) => {
                        let why = told.expect_err("no answer came").to_string();
                        assert!(
                            why.contains(URL)
                                && why.contains("co's daemon did not tell it"),
                            "{why}"
                        );
                    }
                }
            }
            assert_eq!(
                daemon.answers.get(),
                1,
                "a daemon that was gone is asked nothing more"
            );
            assert!(
                carry
                    .on_base(&pull(URL), &given)
                    .expect("what it told stands")
            );
        }
    }

    /// A merge counts nothing that was read before it began, however fresh or borne out by events. Breaks: leave
    /// `since` out of `Carry::fresh`, of `Carry::known_base`, or of the ask.
    #[test]
    fn a_merge_has_the_base_read_from_its_beginning_on() {
        let given = verdict(&"b".repeat(40), Some(&"f".repeat(40)));
        for events in [false, true] {
            let cache = TempDir::new().expect("a folder");
            let kept = Kept::of(one_pr(), &cache);
            if events {
                kept.hear(News::Other);
            }
            assert_eq!(kept.based_on("f"), (true, 1));
            kept.at(5 * SECOND);
            let merge = |age| {
                let on = kept
                    .carry
                    .lend_anew(age, |carry| carry.on_base(&pull(URL), &given));
                (on.expect("GitHub answers"), kept.github.pulls())
            };
            assert_eq!(merge(SECOND), (true, 2), "read before it began");
            assert_eq!(merge(SECOND), (true, 2), "read since");
            assert_eq!(kept.based_on("f"), (true, 2), "the others take its answer");
        }
        let daemon = Lends {
            carry: Kept::of(one_pr(), &TempDir::new().expect("a folder")).carry,
            answers: Cell::new(0),
            asked: RefCell::default(),
        };
        for (carry, dated) in [
            (Lent::new(&daemon, Carry::monotonic()), false),
            (Lent::new(&daemon, Carry::monotonic()).anew(), true),
        ] {
            let mut carry = carry;
            carry.on_base(&pull(URL), &given).expect_err("no answer");
            assert_eq!(daemon.asked.borrow().contains("\"since\""), dated);
        }
    }

    /// A merge of several asks the daemon again what it was told a minute ago, but for one that writes. It takes
    /// nothing that the daemon read more than a minute ago. Breaks: keep an answer for as long as the command runs; send the
    /// whole time since the merge began.
    #[test]
    fn what_the_daemon_told_a_command_stands_for_a_minute() {
        let given = verdict(&"b".repeat(40), Some(&"f".repeat(40)));
        let daemon = Lends {
            carry: Kept::of(one_pr(), &TempDir::new().expect("a folder")).carry,
            answers: Cell::new(3),
            asked: RefCell::default(),
        };
        let time = Cell::new(Duration::ZERO);
        let mut carry = Lent::new(&daemon, Box::new(|| time.get())).anew();
        for (at, held, left) in [
            (0, false, 2),
            (59, false, 2),
            (60, true, 2),
            (60, false, 1),
            (185, false, 0),
        ] {
            time.set(at * SECOND);
            carry.hold(held);
            assert!(carry.on_base(&pull(URL), &given).expect("an answer"));
            assert_eq!(daemon.answers.get(), left, "after {at} s");
        }
        let asked = daemon.asked.borrow();
        assert!(
            asked.contains(r#""since":{"secs":60,"nanos":0}"#),
            "{asked}"
        );
    }

    /// The daemon takes the parents of a commit from GitHub alone. Break: keep what an ask names.
    #[test]
    fn parents_that_a_caller_names_count_for_nothing() {
        let cache = TempDir::new().expect("a folder");
        let mut github = one_pr();
        let (head, earlier) = ("d".repeat(40), "b".repeat(40));
        github.parents_of.insert(head.clone(), vec!["c".repeat(40)]);
        let kept = Kept::of(github, &cache);
        let ask = format!(
            r#"{{"pr":"{URL}","asked":{{"heads":"{head}"}},"parents":["{earlier}","{0}"],"base":"{0}"}}"#,
            "f".repeat(40)
        );
        let caller = Caller {
            pid: 1,
            pid_version: 1,
        };
        let ask = RawValue::from_string(ask).expect("an ask");
        let said =
            to_raw_value(&kept.carry.handle(&caller, "carry", &ask)).expect("a reply");
        assert!(!said.get().contains(&earlier), "{said}");
        let known = Known::new(cache.path());
        assert_ne!(
            known.parents(&repo(REPO), &sha(&head)),
            Some(vec![sha(&earlier), sha(&"f".repeat(40))])
        );
    }

    /// Break: let `Announced::follows` be true for a repository no event named, or false for each.
    #[test]
    fn a_base_stands_an_hour_where_events_come_and_a_minute_elsewhere() {
        let cache = TempDir::new().expect("a folder");
        let kept = Kept::of(one_pr(), &cache);
        assert_eq!(kept.based_on("f"), (true, 1));
        kept.at(FRESH);
        kept.hear(News::Other);
        assert_eq!(
            kept.based_on("f"),
            (true, 2),
            "nobody would have told of a change before"
        );
        kept.at(FRESH + STANDS - SECOND);
        kept.hear(News::Push(TRUNK));
        assert_eq!(
            kept.based_on("f"),
            (true, 2),
            "a push to the base moves no PR's base"
        );
        kept.at(FRESH + STANDS);
        assert_eq!(kept.based_on("f"), (true, 3));
    }

    /// Breaks: ask for each repository's own event though the App tells of its account; take an event of the App for one
    /// about an account that it is not on; or forget with the events which accounts it is on.
    #[test]
    fn an_event_of_the_app_tells_of_each_repository_of_its_accounts() {
        let owner = repo(REPO).owner().to_uppercase();
        let elsewhere = "elsewhere".to_owned();
        for (accounts, reads) in [
            (vec![owner, elsewhere.clone()], [1, 1, 2, 2]),
            (vec![elsewhere], [1, 2, 3, 4]),
        ] {
            let cache = TempDir::new().expect("a folder");
            let mut kept = Kept::of(one_pr(), &cache);
            kept.carry = kept.carry.told_by(Hooks::of(&accounts));
            let hears = || kept.carry.hear(&repo("elsewhere/shop"), News::Other);
            let read = |minute| {
                kept.at(minute * FRESH);
                kept.based_on("f").1
            };
            hears();
            let mut asked = vec![read(0), read(1)];
            kept.carry.missed();
            asked.push(read(2));
            hears();
            asked.push(read(3));
            assert_eq!(asked, reads, "{accounts:?}");
        }
    }

    /// Break: let `Announced::moved` or `Announced::contradicts` be false.
    #[test]
    fn an_event_of_the_pr_has_its_base_read_until_the_answer_agrees() {
        let cache = TempDir::new().expect("a folder");
        let kept = Kept::of(one_pr(), &cache);
        let names = |tip: &str| {
            let base = Base {
                branch: TRUNK.to_owned(),
                tip: commit_id(&tip.repeat(40)),
            };
            kept.hear(News::PullRequest(pull(URL).number, Some(&base)));
        };
        kept.hear(News::Other);
        assert_eq!(kept.based_on("f"), (true, 1));
        names("f");
        kept.at(SECOND);
        assert_eq!(kept.based_on("f"), (true, 2), "the event moved it");
        kept.at(SECOND + FRESH);
        assert_eq!(
            kept.based_on("f"),
            (true, 2),
            "the answer agrees with the event"
        );
        names("e");
        kept.at(2 * SECOND + FRESH);
        assert_eq!(kept.based_on("f"), (true, 3));
        kept.at(2 * (SECOND + FRESH));
        assert_eq!(
            kept.based_on("f"),
            (true, 4),
            "the event named another base"
        );
    }

    /// Break: let `Carry::heads` reuse its answer whatever event of the PR came since.
    #[test]
    fn an_event_of_the_pr_has_its_earlier_heads_read_again() {
        let cache = TempDir::new().expect("a folder");
        let (sha, parents) = (
            commit_id(&"d".repeat(40)),
            ["b", "c"].map(|one| commit_id(&one.repeat(40))),
        );
        Known::new(cache.path()).keep_parents(&repo(REPO), &sha, &parents);
        let kept = Kept::of(one_pr(), &cache);
        let look = || {
            let heads = kept.carry.carry().heads(&pull(URL), &sha);
            heads.expect("GitHub answers");
            kept.github.pulls()
        };
        kept.hear(News::Other);
        assert_eq!([look(), look()], [1, 1]);
        kept.at(SECOND);
        kept.hear(News::PullRequest(pull(URL).number, None));
        kept.at(2 * SECOND);
        assert_eq!([look(), look()], [2, 2]);
    }

    /// Break: keep the base that was read a moment before the event, and GitHub is asked for it once more.
    #[test]
    fn what_an_answer_tells_after_an_event_takes_the_place_of_the_base_before() {
        let cache = TempDir::new().expect("a folder");
        let kept = Kept::of(one_pr(), &cache);
        assert_eq!(kept.based_on("f"), (true, 1));
        kept.at(SECOND);
        kept.hear(News::PullRequest(pull(URL).number, None));
        kept.at(2 * SECOND);
        let now = Tips {
            base: Base {
                branch: TRUNK.to_owned(),
                tip: commit_id(&"e".repeat(40)),
            },
            head: commit_id(&"d".repeat(40)),
            parents: Vec::new(),
        };
        kept.carry
            .lend(|carry| carry.told(&pull(URL), &now, Duration::ZERO));
        assert_eq!(kept.based_on("e"), (true, 1));
    }

    /// Who comes later in the same minute is spared a GitHub that refuses; a pass of its own asks it anew. Break: let
    /// `Carry::begun` be zero for each, or now for each.
    #[test]
    fn a_pass_asks_again_for_what_failed_before_it_began() {
        let cache = TempDir::new().expect("a folder");
        let kept = Kept::of(one_pr(), &cache);
        kept.github
            .failing_once
            .lock()
            .expect("no panic")
            .insert(Batch::Tips);
        let given = verdict(&"b".repeat(40), Some(&"f".repeat(40)));
        for look in ["first", "second"] {
            let read = kept.carry.lend(|carry| carry.on_base(&pull(URL), &given));
            read.expect_err(look);
            assert_eq!(kept.github.pulls(), 1, "{look}");
        }
        kept.at(SECOND);
        let read = kept.carry.carry().on_base(&pull(URL), &given);
        assert!(read.expect("GitHub answers"));
        assert_eq!(
            kept.based_on("f"),
            (true, 2),
            "the others find the pass's answer"
        );
    }

    /// Break: leave `KeptCarry::missed` empty.
    #[test]
    fn a_missed_event_ends_what_stood_by_the_events() {
        let cache = TempDir::new().expect("a folder");
        let kept = Kept::of(one_pr(), &cache);
        kept.hear(News::Other);
        assert_eq!(kept.based_on("f"), (true, 1));
        kept.at(FRESH);
        assert_eq!(kept.based_on("f"), (true, 1));
        kept.carry.missed();
        kept.hear(News::Other);
        assert_eq!(
            kept.based_on("f"),
            (true, 2),
            "what came before the next event does not count"
        );
    }

    /// A merge of a branch that is not in the base carries nothing, until a push brings it there. Break: keep the no
    /// through `Announced::pushed`, or keep none.
    #[test]
    fn a_commit_outside_the_base_is_looked_for_again_after_a_push() {
        let mut case =
            Case::new("a_commit_outside_the_base_is_looked_for_again_after_a_push");
        case.git(&["checkout", "-q", "-b", "other", &case.fork]);
        case.write("README.md", &["another branch".to_owned()]);
        let other = case.path().commit_all("other");
        case.on("feature");
        case.write("feature", &["the PR's own".to_owned()]);
        case.path().commit_all("the PR");
        case.git(&["merge", "-q", "--no-edit", "other"]);
        let merge = case.path().head();
        case.head(&merge);
        let kept = Kept::of(case.github, &case.cache);
        let asked = || {
            let heads = kept
                .carry
                .lend(|carry| carry.heads(&pull(URL), &commit_id(&merge)));
            assert!(heads.expect("GitHub answers").is_empty());
            let outside = Asked::Contains(
                REPO.to_owned(),
                other.clone(),
                format!("refs/heads/{TRUNK}"),
            );
            kept.github.count(&outside)
        };
        kept.hear(News::Other);
        assert_eq!(asked(), 1);
        kept.at(FRESH);
        kept.hear(News::Push("feature"));
        assert_eq!(asked(), 1);
        kept.at(2 * FRESH);
        kept.hear(News::Push(TRUNK));
        kept.at(2 * FRESH + SECOND);
        assert_eq!(asked(), 2);
        // GitHub may not know the push yet when it says no a second later: that no is asked for once more, and then stands.
        kept.at(3 * FRESH + 2 * SECOND);
        assert_eq!(asked(), 3);
        kept.at(4 * FRESH + 3 * SECOND);
        assert_eq!(asked(), 3);
    }
}

mod compares {
    use super::*;

    fn github() -> FakeGitHub {
        let mut github = FakeGitHub::new();
        github.compare_any = Some(Compare {
            files: Vec::new(),
            merge_base: String::new(),
        });
        github
    }

    /// `github` with an open PR at each of `urls`, on a base branch whose tip is a commit.
    fn based(mut github: FakeGitHub, urls: &[&str]) -> FakeGitHub {
        for url in urls {
            github.add(url, &"d".repeat(40), &[GATE_PY]);
        }
        for pr in github.prs.values_mut() {
            pr.base_sha = Some(commit_id(&"f".repeat(40)));
        }
        github
    }

    /// GitHub's answer that a compare lists as many files as it lists at most stays for the two commits. The
    /// first look asks for the pair of compares at once, the second for none. Break: keep a whole list alone, and each
    /// look has GitHub compare them again.
    #[test]
    fn a_list_github_cut_short_is_read_once() {
        let file = FileDiff {
            filename: GATE_PY.to_owned(),
            status: "modified".to_owned(),
            previous_filename: None,
            blob: None,
            patch: Some("+x".to_owned()),
            changes: 1,
        };
        let mut github = based(github(), &[URL]);
        github.compare_any = Some(Compare {
            files: vec![file; COMPARE_FILES],
            merge_base: String::new(),
        });
        let github = Arc::new(github);
        let cache = TempDir::new().expect("a folder");
        let carry =
            KeptCarry::new(github.clone(), Known::new(cache.path()), Carry::monotonic());
        let given = verdict(&"e".repeat(40), Some(&"a".repeat(40)));
        for look in ["first", "second"] {
            let kept = carry.lend(|carry| {
                carry.kept(&pull(URL), &commit_id(&"d".repeat(40)), &given)
            });
            assert!(!kept.expect("GitHub answers"), "{look}");
            assert_eq!(github.reads(), 2, "{look}");
        }
    }

    /// Two callers who look at different PRs at once are read at once, and a third finds the answers. Break: hold one
    /// lock through each caller's look, and a compare is asked alone.
    #[test]
    fn looks_at_two_prs_do_not_wait_for_each_other() {
        let second = format!("https://github.com/{REPO}/pull/10");
        let looks = [(URL, "b"), (&second, "c")];
        let mut github = based(github(), &[URL, &second]);
        github.together = vec![Together::new(vec![Read::Compare], 2)];
        let github = Arc::new(github);
        let cache = TempDir::new().expect("a folder");
        let carry =
            KeptCarry::new(github.clone(), Known::new(cache.path()), Carry::monotonic());
        let look = |(url, given): (&str, &str)| {
            let given = verdict(&given.repeat(40), Some(&"a".repeat(40)));
            carry
                .lend(|carry| carry.kept(&pull(url), &commit_id(&"d".repeat(40)), &given))
        };
        thread::scope(|scope| {
            for asked in looks.map(|one| scope.spawn(move || look(one))) {
                assert!(asked.join().expect("no panic").expect("GitHub answers"));
            }
        });
        let reads = github.reads();
        for one in looks {
            assert!(look(one).expect("GitHub answers"));
        }
        assert_eq!(github.reads(), reads);
    }

    /// A carry finds the compares that one before it read, and reads the base again. Break: give each carry compares of
    /// its own, or let the bases be shared too.
    #[test]
    fn carries_of_one_cache_share_the_compares_alone() {
        let github = based(github(), &[URL]);
        let cache = TempDir::new().expect("a folder");
        let known = Known::new(cache.path());
        let given = verdict(&"b".repeat(40), Some(&"a".repeat(40)));
        let compares = || {
            let asked = github.asked.lock().expect("no panic");
            asked
                .iter()
                .filter(|one| matches!(one, Asked::Compare(..)))
                .count()
        };
        let bases = || github.pull_reads.load(Ordering::Relaxed);
        let look = || {
            let mut carry = Carry::new(&github, known.clone(), Carry::monotonic());
            assert!(
                carry
                    .kept(&pull(URL), &commit_id(&"d".repeat(40)), &given)
                    .expect("GitHub answers")
            );
        };
        look();
        let first = (compares(), bases());
        assert!(first.0 > 0, "the first look compares");
        look();
        assert_eq!((compares(), bases()), (first.0, 2 * first.1));
    }

    /// A read ahead that took most of the minute runs again a minute after it began, and not before. Break: run each
    /// one, or count the minute from its end.
    #[test]
    fn a_read_ahead_runs_once_a_minute_from_its_start() {
        let clock = Arc::new(Mutex::new(Duration::ZERO));
        let set = |at| *clock.lock().expect("no panic") = at;
        let time = clock.clone();
        let cache = TempDir::new().expect("a folder");
        let carry = KeptCarry::new(
            Arc::new(github()),
            Known::new(cache.path()),
            Box::new(move || *time.lock().expect("no panic")),
        );
        let second = Duration::from_secs(1);
        let runs = Cell::new(0);
        for (at, ran) in [(Duration::ZERO, 1), (FRESH - second, 1), (FRESH, 2)] {
            set(at);
            carry.ahead(|| {
                runs.set(runs.get() + 1);
                set(at + FRESH - second);
            });
            assert_eq!(runs.get(), ran, "at {at:?}");
        }
    }

    /// A working set larger than `KEPT_COMPARES` keeps keys read again and evicts the oldest unread key. Break: FIFO
    /// eviction, or an unbounded cache.
    #[test]
    fn the_compare_cache_evicts_the_least_recently_used_entry() {
        let github = github();
        let cache = TempDir::new().expect("a folder");
        let mut carry = Carry::new(&github, Known::new(cache.path()), Carry::monotonic());
        let kept = KEPT_COMPARES.get();
        let tip = commit_id("");
        let heads: Vec<Sha> = (1..=kept + 1)
            .map(|n| commit_id(&format!("{n:040x}")))
            .collect();
        let mut read = |head: &Sha| {
            assert!(
                carry
                    .same(
                        &repo(REPO),
                        &tip,
                        head,
                        &verdict(head.as_str(), Some(tip.as_str()))
                    )
                    .expect("a compare")
            );
        };
        for head in &heads[..kept] {
            read(head);
        }
        read(&heads[0]);
        read(&heads[kept]);
        read(&heads[0]);
        read(&heads[1]);
        let asked = |head: &Sha| {
            github.count(&Asked::Compare(
                REPO.into(),
                tip.to_string(),
                head.to_string(),
            ))
        };
        assert_eq!(asked(&heads[0]), 1);
        assert_eq!(asked(&heads[1]), 2);
    }
}

mod known {
    use super::*;

    fn merged(name: &str) -> (Case, String, String, String) {
        let mut case = Case::new(name);
        let a = case.change(GATE_PY, 3, "x = 1", "the PR's line");
        let m = case.main_moves("main moved");
        let b = case.merge_base(&[]);
        case.head(&b);
        (case, a, m, b)
    }

    /// Parents GitHub answers that are no shas reach no route and no cache, and the read fails. Break: `carried` taking
    /// GitHub's words unchecked.
    #[test]
    fn parents_from_github_that_are_no_shas_carry_and_keep_nothing() {
        let (mut case, a, _, b) =
            merged("parents_from_github_that_are_no_shas_carry_and_keep_nothing");
        case.github
            .parents_of
            .insert(b.clone(), vec![a, "warning:".to_owned()]);
        assert!(case.carried(&b).is_empty());
        let asked = Asked::Contains(
            REPO.to_owned(),
            "warning:".to_owned(),
            format!("refs/heads/{TRUNK}"),
        );
        assert_eq!(case.github.count(&asked), 0);
        assert!(
            !case
                .cache
                .path()
                .join("parents")
                .join(REPO)
                .join(&b)
                .exists()
        );
    }

    /// Break: `keep_parents` writing nothing.
    #[test]
    fn another_process_reads_a_commits_parents_from_its_file() {
        let (case, a, m, b) =
            merged("another_process_reads_a_commits_parents_from_its_file");
        assert_eq!(case.carried(&b), vec![a.clone()]);
        assert_eq!(
            case.known().parents(&repo(REPO), &sha(&b)),
            Some(vec![sha(&a), sha(&m)])
        );
        assert_eq!(case.github.count(&Asked::Parents(b.clone())), 1);
        assert_eq!(case.carried(&b), vec![a]);
        assert_eq!(case.github.count(&Asked::Parents(b)), 1);
    }

    /// The words of an entry reach GitHub's routes. Break: `parents` returning every word.
    #[test]
    fn a_kept_entry_that_is_no_list_of_shas_reads_as_none() {
        let home = TempDir::new().expect("a home");
        let known = Known::new(home.path());
        let (merge, parent) = (sha(&"a".repeat(40)), sha(&"b".repeat(40)));
        // Another writer.
        let file = home.path().join("parents").join(REPO).join(merge.as_str());
        fs::create_dir_all(file.parent().expect("a folder")).expect("the folder");
        fs::write(&file, format!("{parent}\n../../x")).expect("a forged entry");
        assert_eq!(known.parents(&repo(REPO), &merge), None);
        known.keep_parents(&repo(REPO), &merge, &[]);
        assert_eq!(
            known.parents(&repo(REPO), &merge),
            Some(Vec::new()),
            "a root commit's entry"
        );
        known.keep_parents(&repo(REPO), &merge, std::slice::from_ref(&parent));
        assert_eq!(known.parents(&repo(REPO), &merge), Some(vec![parent]));
    }

    /// A full disk or an unwritable folder never stops a ballot read. Break: `Known` failing the read.
    #[test]
    fn a_cache_it_cannot_read_or_write_carries_as_before() {
        let (case, a, _, b) = merged("a_cache_it_cannot_read_or_write_carries_as_before");
        let blocked = case.cache.path().join("a file");
        fs::write(&blocked, "").expect("a file");
        let carried = Carry::new(&case.github, Known::new(&blocked), Carry::monotonic())
            .heads(&pull(URL), &commit_id(&b))
            .expect("GitHub answers");
        assert_eq!(carried, vec![commit_id(&a)]);
    }

    /// Any session can write the folder, and the merge gate reads the carry: every comparison still comes from GitHub.
    /// Break: `kept` true whatever the lines.
    #[test]
    fn a_forged_parents_entry_carries_nothing() {
        let mut case = Case::new("a_forged_parents_entry_carries_nothing");
        let a = case.change(GATE_PY, 3, "x = 1", "the PR's line");
        let m = case.main_moves("main moved");
        case.on("feature");
        let c = case.change(GATE_PY, 5, "y = 2", "a second PR line, no merge");
        case.head(&c);
        case.known()
            .keep_parents(&repo(REPO), &sha(&c), &[sha(&a), sha(&m)]);
        assert_eq!(case.carried(&c), Vec::<String>::new());
    }

    /// The PR's commit forged as a merge of the merge that carries it: each carries the other, and the chain carries
    /// nothing. Break: the chain never checking what it visited.
    #[test]
    fn two_forged_entries_naming_each_other_end_the_chain() {
        let (case, a, m, b) =
            merged("two_forged_entries_naming_each_other_end_the_chain");
        case.known()
            .keep_parents(&repo(REPO), &sha(&a), &[sha(&b), sha(&m)]);
        assert_eq!(case.carried(&b), Vec::<String>::new());
    }
}

mod no_carry {
    use co_fixtures::tasks::{
        commit_id,
        pull,
    };
    use co_github::{
        Carries,
        NoCarry,
    };

    use super::verdict;

    #[test]
    fn carries_no_head_and_keeps_no_verdict() {
        let url = "https://github.com/acme/site/pull/1";
        let Ok(heads) = NoCarry.heads(&pull(url), &commit_id("b"));
        let Ok(kept) =
            NoCarry.kept(&pull(url), &commit_id("b"), &verdict("a", Some("c")));
        assert!(heads.is_empty() && !kept);
    }
}
