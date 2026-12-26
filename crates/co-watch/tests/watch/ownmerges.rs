//! Which commits of main came by a merge of the company's own.

use std::sync::Arc;
use std::time::Duration;

use co_core::company::OWNER_LOGIN;
use co_core::{PrState, PullRequestRef, Refusal, Sha};
use co_fixtures::github::{Batch, FakeGitHub};
use co_fixtures::tasks::commit_id;
use co_github::{Landed, Settlement, Title};
use co_messages::messages::mailroom::{History, Mailroom};
use co_messages::messages::record::{Merged, Record};
use co_messages::messages::room::Room;
use co_watch::followmain::Comes as _;
use co_watch::ownmerges::{OwnMerges, Reviewed};

const COMPANY: &str = "acme/company";
const URL: &str = "https://github.com/acme/company/pull/9";
/// The commit that the merge made on main.
const LANDED: &str = "ab";
/// The head that merged.
const HEAD: &str = "cd";

/// What the approves at [`HEAD`] lack; an error where the reviews are not read, and any other head has none.
struct Lacks(Result<Option<&'static str>, &'static str>);

impl Reviewed for Lacks {
    fn lacks(&self, pr: &PullRequestRef, head: &Sha) -> Result<Option<String>, Refusal> {
        assert_eq!((pr.to_string().as_str(), head), (URL, &commit_id(HEAD)));
        self.0.map(|lacks| lacks.map(str::to_owned)).map_err(Refusal::new)
    }
}

/// A merge of the company's own, of which a test changes one thing.
struct Case {
    github: FakeGitHub,
    /// The merge in the log of messages.
    logged: Option<Merged>,
    lacks: Lacks,
}

impl Case {
    fn own() -> Case {
        let pr: PullRequestRef = URL.parse().expect("a pull request");
        let mut github = FakeGitHub::default();
        github.add(URL, commit_id(HEAD).as_str(), &[]);
        github.prs.get_mut(URL).expect("the pull request").base = "main".to_owned();
        let landed = Landed {
            commit: commit_id(LANDED),
            pr: Some(pr.clone()),
        };
        github.merged_in.insert(COMPANY.to_owned(), vec![landed]);
        let settled = Settlement {
            state: PrState::Merged,
            title: Title {
                text: "The menu".to_owned(),
                outside: false,
            },
            at: None,
            by: "acme-app[bot]".to_owned(),
            branch: "menu".to_owned(),
            fork: false,
            head: commit_id(HEAD),
            commit: Some(commit_id(LANDED)),
        };
        github.settled.insert(URL.to_owned(), settled);
        Case {
            github,
            logged: Some(Merged {
                pr,
                at: "2026-12-20T10:00:00+00:00".parse().expect("a moment"),
                head: commit_id(HEAD).to_string(),
                commit: commit_id(LANDED).to_string(),
            }),
            lacks: Lacks(Ok(None)),
        }
    }

    /// It, as `change` leaves it.
    fn with(change: impl FnOnce(&mut Case)) -> Case {
        let mut case = Case::own();
        change(&mut case);
        case
    }

    fn settled(&mut self) -> &mut Settlement {
        self.github.settled.get_mut(URL).expect("the merge")
    }

    /// Why the new commit of main came otherwise.
    fn otherwise(self) -> Option<String> {
        let folder = tempfile::tempdir().expect("a folder");
        let history = History {
            tasks: "9a8b7c".into(),
            log: Vec::new(),
        };
        let start = "2026-12-20T09:00:00+00:00".parse().expect("a moment");
        let mailroom = Mailroom::start(folder.path(), &history, start).expect("a mailroom");
        let room = Arc::new(Room::of(mailroom));
        if let Some(merged) = self.logged {
            room.add(vec![Record::Merged(merged)]).expect("the merge's line");
        }
        let merges = OwnMerges {
            repo: COMPANY.parse().expect("a repository"),
            github: Arc::new(self.github),
            room,
            reviewed: self.lacks,
            patience: Duration::ZERO,
        };
        merges.otherwise(&[commit_id(LANDED)])
    }
}

#[test]
fn a_reviewed_merge_of_a_merge_line_is_the_companys_own_and_so_is_the_owners() {
    assert_eq!(Case::own().otherwise(), None);
    let owners = Case::with(|case| {
        case.settled().by = OWNER_LOGIN.to_string();
        case.logged = None;
        case.lacks = Lacks(Ok(Some("no approval")));
    });
    assert_eq!(owners.otherwise(), None);
}

/// Breaks: take out any one of the conditions.
#[test]
fn every_other_commit_is_named_with_why() {
    let merged_in = |case: &mut Case, landed: Vec<Landed>| case.github.merged_in.insert(COMPANY.to_owned(), landed);
    let cases = [
        (
            Case::with(|case| {
                let commit = commit_id(LANDED);
                merged_in(case, vec![Landed { commit, pr: None }]);
            }),
            "no pull request brought it",
        ),
        (
            Case::with(|case| {
                merged_in(case, Vec::new());
            }),
            "GitHub does not tell how it came",
        ),
        (
            Case::with(|case| {
                case.github.settled.clear();
            }),
            "GitHub does not tell how",
        ),
        (
            Case::with(|case| case.github.prs.get_mut(URL).expect("the pull request").base = "work".to_owned()),
            "it is not the commit by which",
        ),
        (
            Case::with(|case| case.settled().commit = Some(commit_id("ef"))),
            "it is not the commit by which",
        ),
        (Case::with(|case| case.logged = None), "with no merge line"),
        (
            Case::with(|case| case.logged.as_mut().expect("the merge").head = commit_id("ef").to_string()),
            "with no merge line",
        ),
        (
            Case::with(|case| case.lacks = Lacks(Ok(Some("no approval of its newest version by developer")))),
            "with no approval of its newest version by developer",
        ),
        (
            Case::with(|case| case.lacks = Lacks(Err("the log does not read"))),
            "was not read to the end",
        ),
        (
            Case::with(|case| {
                case.github.failing.insert(Batch::Settlements);
            }),
            "was not read to the end",
        ),
        (
            Case::with(|case| {
                case.github.failing.insert(Batch::Bases);
            }),
            "was not read to the end",
        ),
    ];
    for (case, why) in cases {
        let told = case.otherwise();
        assert!(
            told.as_deref().is_some_and(|told| told.contains(why)),
            "{why}: {told:?}"
        );
    }
}
