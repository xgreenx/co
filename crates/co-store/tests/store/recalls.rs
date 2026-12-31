//! Who reads a request again after a push, by the files that each approve names.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    convert::Infallible,
    time::Duration,
};

use co_core::{
    Decision,
    PullRequestRef,
    Sha,
    Verdict,
};
use co_fixtures::tasks::{
    commit_id,
    pull,
    subject,
};
use co_github::{
    Step,
    Tips,
};
use co_store::task::Carries;

use crate::turns::{
    Case,
    On,
    id,
};

const URL: &str = "https://github.com/ada/company/pull/9";
const FIRST: &str = "0123456789abcdef0123456789abcdef01234567";
const SECOND: &str = "89abcdef0123456789abcdef0123456789abcdef";
const HEAD: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const SEATS: &[&[&str]] = &[
    &["developer"],
    &["security-auditor"],
    &["architect"],
    &["team-lead"],
];

/// A push that changed `files` since each earlier commit; those in `new` are new, and every reviewer reads `all_read`.
/// Of `files` the security auditor reads none that `not_auditor` names, and nobody one of `nobody`.
#[derive(Clone, Copy, Default)]
struct Pushed {
    not_auditor: &'static [&'static str],
    nobody: &'static [&'static str],
    files: &'static [&'static str],
    new: &'static [&'static str],
    all_read: Option<&'static str>,
}

impl Carries for Pushed {
    type Error = Infallible;

    fn heads(&mut self, _: &PullRequestRef, _: &Sha) -> Result<Vec<Sha>, Infallible> {
        Ok(Vec::new())
    }

    fn kept(
        &mut self,
        _: &PullRequestRef,
        _: &Sha,
        _: &Verdict,
    ) -> Result<bool, Infallible> {
        Ok(false)
    }

    fn step(
        &mut self,
        _: &PullRequestRef,
        _: &Sha,
        verdict: &Verdict,
    ) -> Result<Option<Step>, Infallible> {
        let names = |names: &[&str]| {
            names
                .iter()
                .map(|name| (*name).to_owned())
                .collect::<BTreeSet<_>>()
        };
        let mut others = names(self.nobody);
        if verdict.role == *"security-auditor" {
            others.extend(names(self.not_auditor));
        }
        Ok(Some(Step {
            changed: names(self.files).difference(&others).cloned().collect(),
            new: names(self.new),
            all_read: self.all_read.map(str::to_owned),
            others,
        }))
    }

    fn on_base(&mut self, _: &PullRequestRef, _: &Verdict) -> Result<bool, Infallible> {
        Ok(true)
    }

    fn reads_on(
        &mut self,
        _: &PullRequestRef,
        _: &Verdict,
        _: &Verdict,
    ) -> Result<bool, Infallible> {
        Ok(true)
    }

    fn hold(&mut self, _: bool) {}

    fn expect(&mut self, _: &[&PullRequestRef]) {}

    fn told(&mut self, _: &PullRequestRef, _: &Tips, _: Duration) {}
}

impl Case {
    /// `who`'s approve at `sha`, which names `back`.
    fn approves(&mut self, who: &str, sha: &str, back: &[&str]) -> &mut Case {
        let role = self
            .task()
            .members
            .get(&id(who))
            .cloned()
            .unwrap_or_default();
        let verdict = Verdict {
            back: back.iter().map(|glob| (*glob).to_owned()).collect(),
            ..On::pr(sha, SEATS).ballot(&role, Decision::Approve)
        };
        self.by(who, verdict)
    }

    fn refuses(&mut self, who: &str, sha: &str) -> &mut Case {
        self.verdict(who, Decision::Changes, On::pr(sha, SEATS))
    }

    /// Whom `pushed` calls again at [`HEAD`], and why.
    fn called(&self, mut pushed: Pushed) -> BTreeMap<String, String> {
        let task = self.task();
        let Ok(looks) = task
            .turns(&mut pushed)
            .looks(&pull(URL), &commit_id(HEAD), None);
        let called = looks.iter().filter_map(|look| {
            let member = look.voice.member;
            let member = member.strip_prefix("local_").unwrap_or(member);
            Some((member.to_owned(), look.recall.as_ref()?.to_string()))
        });
        called.collect()
    }

    /// The members whose verdict counts at [`HEAD`] after `pushed`.
    fn counted(&self, mut pushed: Pushed) -> BTreeSet<String> {
        let task = self.task();
        let Ok(ballots) =
            task.turns(&mut pushed)
                .ballots(&subject(URL), Some(&commit_id(HEAD)), None);
        ballots
            .everyones()
            .map(|((voice, _), _)| voice.member.replace("local_", ""))
            .collect()
    }
}

fn whys(whys: &[(&str, &str)]) -> BTreeMap<String, String> {
    whys.iter()
        .map(|(who, why)| ((*who).to_owned(), (*why).to_owned()))
        .collect()
}

/// Each seat approved the first commit, and each names a file of its own.
fn approved() -> Case {
    let mut case = Case::new();
    case.approves("peer", FIRST, &["src/**"])
        .approves("security-auditor", FIRST, &["src/keys.rs"])
        .approves("architect", FIRST, &["docs/design.md"])
        .approves("team-lead", FIRST, &["docs/**"]);
    case
}

/// Breaks: call one whose files did not change, leave out one whose did, or let its approve count.
#[test]
fn whose_files_changed_reads_again_and_the_others_stand() {
    let case = approved();
    let pushed = Pushed {
        files: &["src/main.rs"],
        ..Pushed::default()
    };
    assert_eq!(case.called(pushed), whys(&[("peer", "named src/main.rs")]));
    let counted = case.counted(pushed);
    assert_eq!(
        counted,
        ["architect", "security-auditor", "team-lead"]
            .map(str::to_owned)
            .into()
    );
}

/// Break: look at the lists first.
#[test]
fn a_new_file_and_one_that_all_read_call_everybody() {
    let case = approved();
    let everybody = |why: &str| {
        whys(&[
            ("architect", why),
            ("peer", why),
            ("security-auditor", why),
            ("team-lead", why),
        ])
    };
    let new = Pushed {
        new: &["src/new.rs"],
        ..Pushed::default()
    };
    assert_eq!(case.called(new), everybody("new src/new.rs"));
    let setting = Pushed {
        files: &["Cargo.toml"],
        all_read: Some("Cargo.toml"),
        ..Pushed::default()
    };
    assert_eq!(case.called(setting), everybody("all read Cargo.toml"));
    assert!(case.counted(setting).is_empty());
}

/// Whoever asked for a change last, else the team lead. Breaks: call nobody, call each, or call one more though that
/// reviewer approved the head already.
#[test]
fn a_file_that_nobody_named_is_read_by_one() {
    let pushed = Pushed {
        files: &["web/page.ts"],
        ..Pushed::default()
    };
    let why = "nobody named web/page.ts";
    let mut case = approved();
    assert_eq!(case.called(pushed), whys(&[("team-lead", why)]));
    case.refuses("architect", SECOND);
    case.approves("architect", SECOND, &["docs/design.md"]);
    assert_eq!(case.called(pushed), whys(&[("architect", why)]));
    case.approves("architect", HEAD, &["docs/design.md"]);
    assert_eq!(case.called(pushed), whys(&[]));
}

/// Breaks: call an approve without a list for a file that nobody reads, or not at all the one that names the file.
#[test]
fn a_file_that_nobody_reads_calls_only_who_named_it() {
    let mut case = approved();
    let pushed = Pushed {
        files: &["changes/a.md"],
        nobody: &["changes/a.md"],
        ..Pushed::default()
    };
    case.approves("peer", FIRST, &[]);
    assert_eq!(case.called(pushed), whys(&[]));
    assert_eq!(case.counted(pushed).len(), 4);
    case.approves("architect", FIRST, &["changes/**"]);
    assert_eq!(
        case.called(pushed),
        whys(&[("architect", "named changes/a.md")])
    );
}

/// Break: let the auditor, who last asked for a change, be the one that reads for all a file that its position leaves
/// to others: then nobody reads it.
#[test]
fn a_file_that_nobody_named_goes_to_a_position_that_reads_it() {
    let mut case = approved();
    case.refuses("security-auditor", FIRST);
    case.approves("security-auditor", FIRST, &["src/keys.rs"]);
    let pushed = Pushed {
        files: &["web/tests/page.log", "web/page.ts"],
        not_auditor: &["web/tests/page.log"],
        ..Pushed::default()
    };
    assert_eq!(
        case.called(pushed),
        whys(&[
            ("security-auditor", "nobody named web/page.ts"),
            ("team-lead", "nobody named web/tests/page.log"),
        ])
    );
}

/// Breaks: call who asked for a change though another's review lifted that; or call it for the approve it gave before.
#[test]
fn whose_changes_another_lifted_reads_nothing_again() {
    let mut case = approved();
    case.refuses("peer", SECOND);
    let pushed = Pushed {
        files: &["src/main.rs"],
        ..Pushed::default()
    };
    assert!(case.called(pushed).contains_key("peer"));
    let given = case.at;
    let lifting = Verdict {
        lifts: [(id("peer"), given)].into(),
        back: vec!["web/**".to_owned()],
        ..On::pr(SECOND, SEATS).ballot("developer", Decision::Approve)
    };
    case.by("other", lifting);
    assert!(!case.called(pushed).contains_key("peer"));
    assert!(!case.counted(pushed).contains("peer"));
}

/// Break: count the author's list among those that name a file.
#[test]
fn the_author_s_own_list_names_nothing() {
    let mut case = approved();
    case.approves("developer", HEAD, &["**"]);
    let pushed = Pushed {
        files: &["web/page.ts"],
        ..Pushed::default()
    };
    assert_eq!(
        case.called(pushed),
        whys(&[("team-lead", "nobody named web/page.ts")])
    );
    assert!(!case.counted(pushed).contains("team-lead"));
}

/// Breaks: let an approve that names no file stand; or let one fill the position in which another member asks for a
/// change.
#[test]
fn an_approve_without_a_list_and_one_beside_a_refusal_do_not_stand() {
    let mut case = approved();
    case.approves("peer", FIRST, &[]);
    let pushed = Pushed {
        files: &["docs/plan.md"],
        ..Pushed::default()
    };
    let lead = ("team-lead", "named docs/plan.md");
    assert_eq!(
        case.called(pushed),
        whys(&[("peer", "named no file"), lead])
    );
    case.approves("peer", FIRST, &["src/**"]);
    case.verdict_as(
        "other",
        "developer",
        Decision::Changes,
        On::pr(FIRST, SEATS),
    );
    assert_eq!(
        case.called(pushed),
        whys(&[("other", "asked for a change"), lead])
    );
    assert!(!case.counted(pushed).contains("peer"));
}

/// The checks that an approve names were true of the commit it judged. Break: read them of an approve that stands.
#[test]
fn an_approve_that_stands_says_none_of_its_checks() {
    let mut case = Case::new();
    let verdict = Verdict {
        back: vec!["src/**".to_owned()],
        checks: vec!["not-critical".to_owned()],
        ..On::pr(FIRST, SEATS).ballot("security-auditor", Decision::Approve)
    };
    case.by("security-auditor", verdict)
        .approves("team-lead", FIRST, &["docs/**"]);
    let mut pushed = Pushed {
        files: &["docs/plan.md"],
        ..Pushed::default()
    };
    assert!(case.counted(pushed).contains("security-auditor"));
    let task = case.task();
    let Ok(said) =
        task.turns(&mut pushed)
            .said(&pull(URL), Some(&commit_id(HEAD)), [&task]);
    assert!(!said.holds("security-auditor", "not-critical"));
}

/// The later reader of a role speaks for it alone. Breaks: let the earlier approve fill the role although the later reader
/// has to read again; or ask the earlier one again.
#[test]
fn the_last_reader_of_a_role_speaks_for_it_alone() {
    let mut case = approved();
    let approve = Verdict {
        back: vec!["web/**".to_owned()],
        ..On::pr(SECOND, SEATS).ballot("developer", Decision::Approve)
    };
    case.by("other", approve);
    let of_the_last = Pushed {
        files: &["web/page.ts"],
        ..Pushed::default()
    };
    assert_eq!(
        case.called(of_the_last),
        whys(&[("other", "named web/page.ts")])
    );
    let counted = case.counted(of_the_last);
    assert!(!counted.contains("peer") && !counted.contains("other"));
    let of_the_first = Pushed {
        files: &["src/main.rs"],
        ..Pushed::default()
    };
    assert!(!case.called(of_the_first).contains_key("peer"));
    let counted = case.counted(of_the_first);
    assert!(counted.contains("other") && !counted.contains("peer"));
}

/// Breaks: let the `changes` of an earlier reader hold the request once another of the role approved; or let an approve that
/// came before a `changes` fill the role.
#[test]
fn a_changes_ends_with_the_next_reader_and_so_does_an_approve() {
    let mut case = approved();
    case.refuses("peer", FIRST);
    case.verdict_as("other", "developer", Decision::Approve, On::pr(HEAD, SEATS));
    let pushed = Pushed::default();
    let counted = case.counted(pushed);
    assert!(counted.contains("other") && !counted.contains("peer"));
    let task = case.task();
    assert!(task.asking(&pull(URL), &"developer".into()).is_empty());
    case.refuses("peer", HEAD);
    let counted = case.counted(pushed);
    assert!(counted.contains("peer") && !counted.contains("other"));
}

/// Break: let the author's own approve, given in the role of developer, end the review of that role.
#[test]
fn the_author_s_own_approve_takes_nobody_s_place() {
    let mut case = approved();
    case.approves("developer", HEAD, &["src/**"]);
    let counted = case.counted(Pushed::default());
    assert!(counted.contains("peer") && counted.contains("developer"));
}

/// Break: let another manager's verdict end a manager's `changes`, which holds the merge until its giver ends it.
#[test]
fn no_manager_takes_the_place_of_another() {
    let mut case = approved();
    for (who, decision) in [("boss", Decision::Changes), ("deputy", Decision::Approve)] {
        case.verdict_as(who, "manager", decision, On::pr(HEAD, SEATS));
    }
    let task = case.task();
    let asking = task.asking(&pull(URL), &"manager".into());
    let asking: Vec<&str> = asking.iter().map(|one| one.member).collect();
    assert_eq!(asking, ["local_boss"]);
}
