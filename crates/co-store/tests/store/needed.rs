//! The reviews that a change needs, as its turn, its open seats and its merge each name them.

use std::{
    error::Error,
    fs,
};

use co_core::{
    Build,
    Config,
    Decision,
    Globs,
    Group,
    PathRule,
    PinnedLine,
    PullRequestRef,
    SET_FILES,
    VersionMove,
    VersionTried,
};
use co_fixtures::tasks::{
    HEAD,
    REPO,
    URL,
    commit_id,
    pull,
};
use co_github::GitHubError;
use co_store::{
    Does,
    Mover,
    roster::Seating,
    task::{
        Asks,
        ByThread,
        ChangedPaths,
        FactsAt,
        Needs,
        NoCarry,
        OwnChecks,
        Seated,
    },
};

use crate::turns::{
    Case,
    On,
};

/// A commit before [`HEAD`].
const OLDER: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
/// The groups that the sample settings ask of every change.
const EVERY: &[&[&str]] = &[&["developer"], &["team-lead"]];

/// What is known of PR 9.
struct Known {
    config: Config,
    /// None where the list of its files may be cut short.
    paths: Option<Vec<String>>,
    /// Whether its author may stand for the reviews that every change needs.
    own: bool,
}

impl ChangedPaths for Known {
    fn paths(&self, _: &PullRequestRef) -> Result<Option<Vec<String>>, GitHubError> {
        Ok(self.paths.clone())
    }
}

/// What each place names as still to be given: the turn, the open seats and the merge, which names nothing before a review
/// counts.
#[derive(Debug, PartialEq)]
struct Lacks {
    turn: Vec<Group>,
    seats: Vec<Group>,
    merge: Option<Vec<Group>>,
}

impl Lacks {
    /// The same `groups` in each place.
    fn all(groups: &[&[&str]]) -> Lacks {
        Lacks {
            turn: named(groups),
            seats: named(groups),
            merge: Some(named(groups)),
        }
    }
}

fn named(groups: &[&[&str]]) -> Vec<Group> {
    let group = |group: &&[&str]| group.iter().map(|role| (*role).to_owned()).collect();
    groups.iter().map(group).collect()
}

impl Known {
    /// The sample settings and a change of `path`.
    fn of(path: &str) -> Known {
        Known {
            config: Config::load(&Build::compiled()).expect("the sample settings"),
            paths: Some(vec![path.to_owned()]),
            own: false,
        }
    }

    /// What PR 9 of `case` lacks, where its files were listed at `sha`.
    fn lacks_at(&self, case: &Case, sha: &str) -> Lacks {
        let (task, pr, sha, head) =
            (case.task(), pull(URL), commit_id(sha), commit_id(HEAD));
        let own = OwnChecks {
            config: &self.config,
            files: self,
            allowed: self.own,
            is_merged: false,
        };
        let now = FactsAt {
            sha: &sha,
            facts: own.facts(&pr, self.paths.as_deref()),
        };
        let mut carry = NoCarry;
        let mut turns = task.turns(&mut carry).by(&now);
        let Ok(turn) = turns.turn(&pr);
        let Ok(seats) = turns.seats(&pr, &Seating::default());
        let merge = turns.missing(&pr, &head, &own).expect("the files are told");
        let open = seats
            .into_iter()
            .filter(|seat| seat.state == Seated::Waiting);
        Lacks {
            turn: turn.expect("an open request").missing,
            seats: open.map(|seat| seat.group).collect(),
            merge,
        }
    }

    fn lacks(&self, case: &Case) -> Lacks {
        self.lacks_at(case, HEAD)
    }
}

impl Case {
    /// Whose move PR 9 waits for by what `now` tells; none for its merge.
    fn mover(&self, now: &dyn Needs) -> Option<Mover> {
        let Ok(turn) = self.task().turns(&mut NoCarry).by(now).turn(&pull(URL));
        turn.expect("an open request").mover(self.at)
    }
}

/// PR 9 with the approves of its author, a peer and the lead, who wrote down that it needs `required`.
fn approved(required: &[&[&str]]) -> Case {
    let mut case = Case::new();
    for who in ["developer", "peer", "team-lead"] {
        case.verdict(who, Decision::Approve, On::pr(HEAD, required));
    }
    case
}

/// Break: read what the last verdict wrote down, and the turn is the merge's while the merge lacks an architect.
#[test]
fn a_rule_added_after_the_last_verdict_names_the_same_reader_everywhere() {
    let case = approved(EVERY);
    let mut known = Known::of("src/till/drawer.rs");
    assert_eq!(known.lacks(&case), Lacks::all(&[]));

    known.config.routing.paths.push(PathRule {
        repo: "*".to_owned(),
        globs: Globs::new(vec!["src/till/**".to_owned()]).expect("a glob"),
        importance: "design".to_owned(),
    });
    assert_eq!(known.lacks(&case), Lacks::all(&[&["architect"]]));
}

/// Break: leave the author's right to the merge alone, and the turn waits for a developer and a lead whom nobody calls.
#[test]
fn an_author_on_own_checks_is_the_only_reader() {
    let known = Known {
        own: true,
        ..Known::of("src/menu.rs")
    };
    let config = &known.config;
    let (head, pr) = (commit_id(HEAD), pull(URL));
    let own = OwnChecks {
        config,
        files: &known,
        allowed: true,
        is_merged: false,
    };
    let now = FactsAt {
        sha: &head,
        facts: own.facts(&pr, known.paths.as_deref()),
    };
    let mut case = Case::new();
    case.verdict("developer", Decision::Changes, On::pr(HEAD, EVERY));
    assert_eq!(case.mover(&now), Some(Mover::Author(Does::Review)));
    let Ok(asks) =
        (case.task().turns(&mut NoCarry).by(&now)).asks(&pr, Some(&head), None);
    assert_eq!(asks, Some(Asks::Own));

    case.verdict("developer", Decision::Approve, On::pr(HEAD, EVERY));
    assert_eq!(known.lacks(&case), Lacks::all(&[]));
    assert_eq!(case.mover(&now), None);
}

/// Breaks: work a pinned line's reviews out anew, and a developer and a lead are asked beside the one that judged it; or
/// wait for a lead once that one approved.
#[test]
fn a_change_of_a_pinned_file_alone_needs_what_its_reviews_wrote_down() {
    let mut known = Known::of("pin.toml");
    known.config.approvals.merge.pins.push(PinnedLine {
        repo: REPO.parse().expect("a repository"),
        path: "pin.toml".to_owned(),
        key: "commit".to_owned(),
        of: REPO.parse().expect("a repository"),
        requires: vec!["security-auditor".to_owned()],
    });
    let auditor: &[&[&str]] = &[&["security-auditor"]];
    assert_eq!(known.lacks(&approved(auditor)), Lacks::all(auditor));

    let mut case = Case::new();
    for who in ["developer", "security-auditor"] {
        case.verdict(who, Decision::Approve, On::pr(HEAD, auditor));
    }
    assert_eq!(known.lacks(&case), Lacks::all(&[]));
}

/// Break: take a list cut short for no files, and what was asked for by a file on it is dropped.
#[test]
fn files_cut_short_leave_what_was_written_down_else_what_every_change_needs() {
    let known = Known {
        paths: None,
        ..Known::of("src/menu.rs")
    };
    let architect: &[&[&str]] = &[&["architect"]];
    assert_eq!(known.lacks(&approved(architect)), Lacks::all(architect));

    let mut case = Case::new();
    case.verdict("developer", Decision::Approve, On::pr(HEAD, &[]));
    let lacks = known.lacks(&case);
    assert_eq!((lacks.turn, lacks.seats), (named(EVERY), named(EVERY)));
}

/// Break: go by files of any commit, and the verdicts at the head are judged by what another commit changed.
#[test]
fn files_of_another_commit_tell_nothing_of_this_one() {
    let case = approved(&[&["architect"]]);
    let known = Known::of("src/menu.rs");
    let old = known.lacks_at(&case, OLDER);
    assert_eq!(
        (old.turn, old.seats),
        (named(&[&["architect"]]), named(&[&["architect"]]))
    );
    assert_eq!(
        case.mover(&ByThread),
        Some(Mover::Reviewers(named(&[&["architect"]])))
    );
}

/// Breaks: wait for a lead whom no setting asks for; take a need of nothing for one that nobody named; or merge what a
/// reader refuses.
#[test]
fn settings_that_ask_for_nothing_leave_nothing_but_the_merge()
-> Result<(), Box<dyn Error>> {
    let mut known = Known::of("src/menu.rs");
    let folder = tempfile::tempdir()?;
    let sample = Build::compiled();
    // No text of a repository goes in unread, so the rule that lets some go without a developer goes too.
    let texts = "[[review.texts]]\nrepo = \"ada/company\"\nglobs = [\"texts/**\"]\n";
    for name in SET_FILES {
        let text = sample.text(name)?.replace(texts, "");
        let text =
            text.replace(r#"requires = { "*" = [["team-lead"]] }"#, "requires = {}");
        fs::write(folder.path().join(name), text)?;
    }
    known.config = Config::load(&Build::at(folder.path()))?;
    known.config.routing.always.clear();
    let mut case = Case::new();
    case.verdict("developer", Decision::Approve, On::pr(HEAD, EVERY));
    case.verdict("peer", Decision::Changes, On::pr(HEAD, EVERY));
    assert_eq!(known.lacks(&case).merge, None);
    case.verdict("peer", Decision::Approve, On::pr(HEAD, EVERY));
    assert_eq!(known.lacks(&case), Lacks::all(&[]));
    Ok(())
}

/// PR 9 moves the company to a version that the daemon tried at [`HEAD`]. Breaks: ask for the reviews of its paths all the
/// same, in one of the three places; let the trial of one commit count at another; or ask for none once the settings name the
/// repository no more, or a fact failed.
#[test]
fn a_tried_version_needs_no_review_at_the_commit_that_was_tried() {
    let tried = |head: &str| VersionTried {
        url: pull(URL).into(),
        head: commit_id(head),
        moves: VersionMove {
            of: REPO.parse().expect("a repository"),
            from: commit_id("1"),
            to: commit_id("2"),
            back: false,
        },
        fails: None,
    };
    let mut known = Known::of("build/co/Cargo.lock");
    let mut case = Case::new();
    case.verdict("developer", Decision::Approve, On::pr(HEAD, EVERY));
    case.by("manager", tried(HEAD));
    let asked = known.lacks(&case);
    assert_ne!(asked.seats, Vec::<Group>::new());
    assert_ne!(asked.merge, Some(Vec::new()));
    let repo = REPO.parse().expect("a repository");
    known.config.approvals.merge.unreviewed_versions.push(repo);
    assert_eq!(known.lacks(&case), Lacks::all(&[]));
    let failed = VersionTried {
        fails: Some("it is not ahead".to_owned()),
        ..tried(HEAD)
    };
    case.by("manager", failed);
    assert_eq!(known.lacks(&case), asked);

    let mut moved = Case::new();
    moved.by("manager", tried(OLDER));
    assert_eq!(known.lacks(&moved).merge, None);
    assert_eq!(known.lacks_at(&moved, OLDER).seats, Vec::<Group>::new());
}
