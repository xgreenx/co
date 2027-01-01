//! Which commits of main came by a merge of the company's own.

use std::sync::Arc;

use co_core::{
    PrState,
    PullRequestRef,
    Refusal,
    Sha,
};
use co_fixtures::{
    github::{
        Batch,
        FakeGitHub,
        OWNER_LOGIN,
        ci_at,
    },
    tasks::commit_id,
};
use co_github::{
    Ci,
    Landed,
    RollupState,
    Settlement,
    Size,
    Title,
};
use co_watch::{
    followmain::Comes as _,
    ownmerges::{
        OwnMerges,
        Reviewed,
    },
};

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
        self.0
            .map(|lacks| lacks.map(str::to_owned))
            .map_err(Refusal::new)
    }
}

/// A merge of the company's own, of which a test changes one thing.
struct Case {
    github: FakeGitHub,
    lacks: Lacks,
}

impl Case {
    fn own() -> Case {
        let pr: PullRequestRef = URL.parse().expect("a pull request");
        let mut github = FakeGitHub::default();
        github
            .ci
            .insert(URL.to_owned(), ci_at(HEAD, None, "menu", "main"));
        let landed = Landed {
            commit: commit_id(LANDED),
            tree: commit_id(LANDED),
            parent: None,
            pr: Some(pr),
        };
        github.merged_in.insert(COMPANY.to_owned(), vec![landed]);
        let settled = Settlement {
            state: PrState::Merged,
            title: Title {
                text: "The menu".to_owned(),
                outside: false,
            },
            at: None,
            by: OWNER_LOGIN.to_string(),
            base: "main".to_owned(),
            branch: "menu".to_owned(),
            fork: false,
            head: commit_id(HEAD),
            size: Some(Size {
                files: 1,
                added: 1,
                removed: 0,
            }),
            commit: Some(commit_id(LANDED)),
        };
        github.settled.insert(URL.to_owned(), settled);
        Case {
            github,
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

    fn ci(&mut self) -> &mut Ci {
        self.github.ci.get_mut(URL).expect("the checks")
    }

    /// Why the new commit of main came otherwise.
    fn otherwise(self) -> Option<String> {
        let merges = OwnMerges {
            repo: COMPANY.parse().expect("a repository"),
            github: Arc::new(self.github),
            reviewed: self.lacks,
        };
        merges.otherwise(&[commit_id(LANDED)])
    }
}

#[test]
fn a_reviewed_merge_is_the_companys_own() {
    assert_eq!(Case::own().otherwise(), None);
}

/// The owner's login merged each. Breaks: take out any one of the conditions; let the login stand for them.
#[test]
fn every_other_commit_is_named_with_why() {
    let merged_in = |case: &mut Case, landed: Vec<Landed>| {
        case.github.merged_in.insert(COMPANY.to_owned(), landed)
    };
    let cases = [
        (
            Case::with(|case| {
                let commit = commit_id(LANDED);
                let tree = commit.clone();
                let pr = None;
                merged_in(
                    case,
                    vec![Landed {
                        commit,
                        tree,
                        parent: None,
                        pr,
                    }],
                );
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
            Case::with(|case| case.ci().base = "work".to_owned()),
            "it is not the commit by which",
        ),
        (
            Case::with(|case| case.settled().commit = Some(commit_id("ef"))),
            "it is not the commit by which",
        ),
        (
            Case::with(|case| case.ci().head = commit_id("ef")),
            "GitHub tells the checks of",
        ),
        (
            Case::with(|case| {
                case.ci().state = Some(RollupState::Failure);
                case.ci().failing = vec!["ci".to_owned()];
            }),
            "with checks FAILED: ci",
        ),
        (
            Case::with(|case| case.ci().required = vec!["ci".to_owned()]),
            "with checks none at this head",
        ),
        (
            Case::with(|case| {
                case.lacks =
                    Lacks(Ok(Some("no approval of its newest version by developer")))
            }),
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
                case.github.failing.insert(Batch::Checks);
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
