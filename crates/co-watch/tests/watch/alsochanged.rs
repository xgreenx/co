//! The requests under review that change functions of the files a row names.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fs,
};

use co_callers::{
    TraceShelf,
    Traces,
};
use co_core::{
    Build,
    Config,
    PullRequestRef,
    Repo,
    ReposAdded,
    Sha,
    TakeSaid,
    Taken,
};
use co_fixtures::tasks::{
    TaskFolder,
    session,
};
use co_store::task::Tasks as _;
use co_watch::{
    alsochanged::{
        AlsoChanged,
        Author,
        Changing,
        NamedFiles,
    },
    callersindex::{
        ReviewBase,
        Reviewed,
        UnderReview,
    },
};
use tempfile::TempDir;

const OVEN: &str = "crates/oven/src/heat.rs";
const MENU: &str = "crates/menu/src/list.rs";

/// The requests under review of one repository, and the folder that keeps their traces.
struct Bakery {
    state: TempDir,
    open: Vec<UnderReview>,
}

impl Reviewed for Bakery {
    fn repositories(&self) -> BTreeSet<Repo> {
        [Bakery::repo()].into()
    }

    fn under_review(&self, repo: &Repo) -> Option<Vec<UnderReview>> {
        (*repo == Bakery::repo()).then(|| self.open.clone())
    }
}

impl Bakery {
    fn open() -> Bakery {
        Bakery {
            state: tempfile::tempdir().expect("a folder"),
            open: Vec::new(),
        }
    }

    fn repo() -> Repo {
        "ada/bakery".parse().expect("a repository")
    }

    fn request(number: u32) -> PullRequestRef {
        let link = format!("https://github.com/ada/bakery/pull/{number}");
        link.parse().expect("a request")
    }

    /// Puts the request `number` under review.
    fn reviews(&mut self, number: u32) {
        self.open.push(UnderReview {
            name: Bakery::request(number).into(),
            head: "a".repeat(40).parse::<Sha>().expect("a commit"),
            base: ReviewBase::Branch("main".to_owned()),
            below: Some(format!("ada/{number}")),
            ours: true,
            branch: None,
            draft: false,
            pushed: None,
        });
    }

    /// The same, with an index by which it `changes` these names, each in its file, and calls `fit` of the oven.
    fn changes(&mut self, number: u32, changes: &[(&str, &str)]) {
        self.reviews(number);
        let item = |name: &str, file: &str, changed: bool| {
            format!(
                r#"{{"name":"{name}","at":{{"file":"{file}","line":1}},"body":{{"start":1,"end":2}},"changed":{changed}}}"#
            )
        };
        let mut items: Vec<String> = changes
            .iter()
            .map(|(name, file)| item(name, file, true))
            .collect();
        items.push(item("fit", OVEN, false));
        let head = "a".repeat(40);
        let text = format!(
            r#"{{"form":1,"head":"{head}","index":"{head}","behind":0,"items":[{}],"calls":[]}}"#,
            items.join(",")
        );
        let traces = Traces::read(text.as_bytes()).expect("traces");
        TraceShelf::of(self.state.path(), &Bakery::request(number))
            .keep(&traces)
            .expect("kept");
    }

    fn also_changed(&self, files: &[&str], known: &[u32]) -> AlsoChanged {
        let named = NamedFiles {
            repos: [Bakery::repo()].into(),
            files: files.iter().map(|&file| file.to_owned()).collect(),
            known: known
                .iter()
                .map(|&number| Bakery::request(number))
                .collect(),
            taker: "local_ada".to_owned(),
        };
        named
            .also_changed(self, self.state.path())
            .expect("the traces read")
    }
}

fn changing(number: u32, functions: &[&str]) -> Changing {
    let names = functions.iter().map(|&name| name.to_owned()).collect();
    Changing {
        request: Bakery::request(number),
        author: None,
        functions: BTreeMap::from([(OVEN.to_owned(), names)]),
        below: None,
    }
}

/// Breaks: name a request by the files it changes though none of their functions is the row's; name a function that it only
/// calls; take a folder for the files in it; or name the member's own request.
#[test]
fn a_request_is_named_by_the_functions_it_changes_in_the_files_of_the_row() {
    let mut bakery = Bakery::open();
    bakery.changes(7, &[("Oven::warm", OVEN), ("Menu::add", MENU)]);
    bakery.changes(8, &[("Menu::add", MENU)]);
    bakery.changes(9, &[("Oven::cool", OVEN)]);
    bakery.reviews(10);

    assert_eq!(
        bakery.also_changed(&[OVEN], &[9]),
        AlsoChanged(vec![Changing {
            below: Some("ada/7".to_owned()),
            ..changing(7, &["Oven::warm"])
        }])
    );
    assert_eq!(
        bakery.also_changed(&[OVEN], &[]).0.len(),
        2,
        "the one that the member does not know is named"
    );
    assert_eq!(
        bakery.also_changed(&["crates/oven"], &[]),
        AlsoChanged::default()
    );
    assert_eq!(bakery.also_changed(&[], &[]), AlsoChanged::default());
}

/// Break: read where a row works from its files cell, and the requests of a repository that the member never took are
/// searched once that cell is edited.
#[test]
fn the_requests_of_a_taken_row_are_those_of_the_repository_it_was_taken_for() {
    let folder = TaskFolder::open();
    let id = folder.staffed().id;
    let added = ReposAdded {
        repos: vec!["ada/bakery".to_owned()],
    };
    let taken = Taken {
        role: "developer".to_owned(),
        member: "local_developer".to_owned(),
        name: "dry-developer".to_owned(),
        row: "Oven".to_owned(),
        repos: added.repos.clone(),
        word: None,
        goes_on: false,
        leaves: None,
        said: TakeSaid::default(),
    };
    for (by, body) in [
        ("local_manager", added.into()),
        ("local_developer", taken.into()),
    ] {
        folder
            .append(&id, &session(by), body, None)
            .expect("an event");
    }
    let task = folder.store().load(&id).expect("the task");
    let first = &task.repos[0];
    let text = format!(
        "| task | owner | files | state |\n|---|---|---|---|\n\
         | Oven: it bakes | dry-developer (took; was free (developer)) | {first}: {OVEN} | open |\n"
    );
    fs::write(folder.root().join(&id).join("plan.md"), text).expect("a plan");
    let plan = folder.store().plan(&id).expect("the plan");
    let named = NamedFiles::of(&task, plan.every().iter(), "local_developer");
    assert_eq!(named.repos, [Bakery::repo()].into());
}

/// Breaks: name the member's own request of another task; or leave out one whose author nobody knows.
#[test]
fn a_member_s_own_request_is_not_named_to_it() {
    let found = AlsoChanged(vec![
        changing(7, &["a"]),
        changing(8, &["a"]),
        changing(9, &["a"]),
    ]);
    let whose = |request: &PullRequestRef| match request.number {
        7 => Some(("local_ada", "ada")),
        8 => Some(("local_ben", "ben")),
        _ => None,
    };
    let whose = |request: &PullRequestRef| {
        whose(request).map(|(session, name)| Author { session, name })
    };
    let mut theirs = changing(8, &["a"]);
    theirs.author = Some("ben".to_owned());
    assert_eq!(
        found.by_others("local_ada", whose),
        AlsoChanged(vec![theirs, changing(9, &["a"])])
    );
}

/// Breaks: print a heading over nothing; or name every function of a request that changes many.
#[test]
fn a_request_reads_as_its_link_its_author_and_three_functions_of_each_file() {
    let mut many = changing(7, &["a", "b", "c", "d", "e"]);
    many.author = Some("ben".to_owned());
    many.functions
        .insert("src/z.rs".to_owned(), ["f".to_owned()].into());

    let said = AlsoChanged(vec![many, changing(8, &["a"])]).to_string();

    assert_eq!(
        said.lines().skip(1).collect::<Vec<_>>(),
        [
            "- https://github.com/ada/bakery/pull/7 by ben: `a`, `b`, `c` in crates/oven/src/heat.rs and 2 more there; \
             `f` in src/z.rs",
            "- https://github.com/ada/bakery/pull/8: `a` in crates/oven/src/heat.rs",
        ]
    );
    assert!(said.contains("co pr diff"), "{said}");
    assert_eq!(AlsoChanged::default().to_string(), "");
}

/// The sample company squashes ada/company and rebases the others. Breaks: suggest one of a repository that asks for none, or
/// that rebases, or one that no open task links, or that another can't stand on, though each changes the most; the first in
/// place of the one that changes the most; or none.
#[test]
fn the_ready_request_that_changes_the_most_is_the_one_to_begin_on() {
    let squashed = |number: u32, functions: &[&str]| Changing {
        request: format!("https://github.com/ada/company/pull/{number}")
            .parse()
            .expect("a request"),
        author: Some("ben".to_owned()),
        below: Some(format!("ben/{number}")),
        ..changing(number, functions)
    };
    let most = ["a", "b", "c", "d"];
    let mut unlinked = squashed(10, &most);
    unlinked.author = None;
    let mut outside = squashed(11, &most);
    outside.below = None;
    let mut rebased = changing(9, &["a", "b", "c"]);
    rebased.author = Some("ben".to_owned());
    rebased.below = Some("ben/9".to_owned());
    let found = AlsoChanged(vec![
        squashed(7, &["a"]),
        squashed(8, &["a", "b"]),
        rebased,
        unlinked,
        outside,
    ]);
    let merge = Config::load(&Build::compiled())
        .expect("the build's tables")
        .approvals
        .merge;
    let last = |ahead: &[&str]| {
        let ahead = ahead.iter().map(|repo| repo.parse().expect("a repository"));
        let said = found
            .clone()
            .suggested(&ahead.collect(), &merge)
            .to_string();
        said.lines().last().expect("a line").to_owned()
    };
    assert!(last(&[]).starts_with("- "));
    assert!(last(&["ada/bakery"]).starts_with("- "));
    let said = last(&["ada/bakery", "ada/company"]);
    let base = "on top of https://github.com/ada/company/pull/8, which is ready";
    assert!(said.contains(base), "{said}");
    let begins = "`git fetch origin ben/8 && git switch -c <your branch> FETCH_HEAD`";
    assert!(said.contains(begins), "{said}");
    assert!(said.contains("`gh pr create --base ben/8`"), "{said}");
}
