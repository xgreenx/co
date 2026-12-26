//! The duty that keeps the index of who calls whom at the newest state of main.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fs,
    slice,
    sync::Arc,
    time::Duration,
};

use co_callers::{
    Count,
    Index,
    Shelf,
    TraceShelf,
    Traces,
};
use co_core::{
    At,
    Build,
    PullRequestRef,
    Repo,
    Sha,
};
use co_fixtures::github::{
    FakeGitHub,
    Repo as _,
};
use co_github::{
    Conclusion,
    FetchLogin,
    Mirror,
    Mirrors,
    Source,
    WorkflowRun,
};
use co_watch::{
    callersindex::{
        CallersIndex,
        CallersIndexError,
        IndexNews,
        Reviewed,
        UnderReview,
        Without,
    },
    duty::Duty as _,
    event::GitHubEvent,
    hook::Kind,
    prs::Hears as _,
    standings::OpenRequests,
};
use jiff::Timestamp;
use tempfile::TempDir;

use crate::moves::room;

/// The requests under review.
struct Open(Vec<UnderReview>);

impl Reviewed for Open {
    fn repositories(&self) -> BTreeSet<Repo> {
        self.0
            .iter()
            .map(|request| request.pr.repo.clone())
            .collect()
    }

    fn under_review(&self, _: &Repo) -> Option<Vec<UnderReview>> {
        Some(self.0.clone())
    }
}

/// A folder of indexes, and the runs that GitHub lists.
struct Desk {
    state: TempDir,
    repo: Repo,
}

impl Desk {
    fn new() -> Desk {
        Desk {
            state: tempfile::tempdir().expect("a folder"),
            repo: "o/r".parse().expect("a repository"),
        }
    }

    fn commit(name: &str) -> Sha {
        name.repeat(40).parse().expect("a commit")
    }

    /// One pass, where GitHub lists `runs` on the main branch, each with its commit, its end and the commit its index tells of.
    fn pass(
        &self,
        runs: &[(u64, &str, Conclusion, &str)],
    ) -> Result<(), CallersIndexError> {
        self.pass_with("push", "trunk", runs, &[])
    }

    /// One pass, where `event` started the runs, with the `heads` under review.
    fn pass_with(
        &self,
        event: &str,
        branch: &str,
        runs: &[(u64, &str, Conclusion, &str)],
        heads: &[&str],
    ) -> Result<(), CallersIndexError> {
        let mut github = FakeGitHub::new();
        let mut listed = Vec::new();
        for (id, head, conclusion, told) in runs {
            let (head, told) = (Desk::commit(head), Desk::commit(told));
            let index = Desk::index(&told, "");
            github
                .run_files
                .insert((*id, format!("callers-{head}")), index);
            listed.push(Desk::run(*id, &head, conclusion.clone()));
        }
        let asked = ["o/r", "callers.yml", event, branch].map(str::to_owned);
        github
            .workflow_runs
            .lock()
            .expect("the runs")
            .insert(asked, listed);
        let heads: Vec<Sha> = heads.iter().map(|head| Desk::commit(head)).collect();
        // Their traces are kept already: no repository stands behind them.
        for head in &heads {
            self.traces().keep(&Desk::traces_of(head)).expect("kept");
        }
        assert_eq!(
            self.duty(github, &heads)
                .pass(&mut Without::default(), Timestamp::UNIX_EPOCH)?,
            []
        );
        Ok(())
    }

    fn run(id: u64, head: &Sha, conclusion: Conclusion) -> WorkflowRun {
        WorkflowRun {
            id,
            workflow: "callers.yml".to_owned(),
            head: head.clone(),
            head_repo: "o/r".to_owned(),
            url: format!("https://github.com/o/r/actions/runs/{id}"),
            started: At::from(Timestamp::UNIX_EPOCH),
            changed: At::from(Timestamp::UNIX_EPOCH),
            conclusion: Some(conclusion),
            attempt: 1,
        }
    }

    fn origin(&self) -> Source {
        Source {
            address: format!("file://{}/", self.state.path().join("origin").display()),
            protocol: "file",
            login: FetchLogin::Nobody,
        }
    }

    /// A GitHub on which a run at commit `a` of the main branch of each of `repos` passed.
    fn passing(repos: &[&str]) -> FakeGitHub {
        let mut github = FakeGitHub::new();
        let head = Desk::commit("a");
        for (id, repo) in (1..).zip(repos) {
            github
                .run_files
                .insert((id, format!("callers-{head}")), Desk::index(&head, ""));
            let asked = [*repo, "callers.yml", "push", "trunk"].map(str::to_owned);
            let runs = vec![WorkflowRun {
                head_repo: (*repo).to_owned(),
                ..Desk::run(id, &head, Conclusion::Success)
            }];
            github
                .workflow_runs
                .lock()
                .expect("the runs")
                .insert(asked, runs);
        }
        github
    }

    fn duty(&self, github: FakeGitHub, heads: &[Sha]) -> CallersIndex<FakeGitHub> {
        let open = heads.iter().map(|head| UnderReview {
            pr: self.pr(),
            head: head.clone(),
            base: "main".to_owned(),
            ours: true,
        });
        let (news, heard) = IndexNews::of();
        news.hear(&Desk::event("o/r", "callers.yml", false));
        let build = self.state.path().join("build");
        if !build.exists() {
            fs::create_dir(&build).expect("a folder");
            fs::write(build.join("projects.toml"), "").expect("written");
        }
        CallersIndex {
            github: Arc::new(github),
            state: self.state.path().to_owned(),
            mirrors: Mirrors {
                folder: self.state.path().join("copies"),
                source: self.origin(),
            },
            beside: Mirrors {
                folder: self.state.path().join("beside"),
                source: self.origin(),
            },
            newest: BTreeMap::new(),
            build: Build::at(build),
            reviewed: Arc::new(Open(open.collect())),
            heard,
            mains: BTreeMap::new(),
            looked: None,
            without: None,
        }
    }

    /// What GitHub tells of a run of `workflow` in `repo`, which goes on or ended.
    fn event(repo: &str, workflow: &str, going: bool) -> GitHubEvent {
        GitHubEvent {
            delivery: None,
            kind: Kind::WorkflowRun,
            repo: repo.parse().expect("a repository"),
            number: None,
            head: None,
            outside: None,
            going,
            change: None,
            branch: None,
            workflow: Some(workflow.to_owned()),
            base: None,
        }
    }

    fn pr(&self) -> PullRequestRef {
        "https://github.com/o/r/pull/7".parse().expect("a request")
    }

    fn traces(&self) -> TraceShelf {
        TraceShelf::of(self.state.path(), &self.pr())
    }

    /// The index of `commit` with `items`, as a file of a run holds it.
    fn index(commit: &Sha, items: &str) -> String {
        format!(
            r#"{{"commit":"{commit}","items":[{items}],"traits":[],"used":[],"test_modules":[]}}"#
        )
    }

    fn traces_of(head: &Sha) -> Traces {
        let text = format!(
            r#"{{"form":1,"head":"{head}","index":"{head}","behind":0,"items":[],"calls":[]}}"#
        );
        Traces::read(text.as_bytes()).expect("traces")
    }

    /// The commits whose index is kept.
    fn kept(&self) -> Vec<String> {
        self.kept_in("indexes/o/r")
    }

    fn kept_in(&self, folder: &str) -> Vec<String> {
        let Ok(files) = fs::read_dir(self.state.path().join(folder)) else {
            return Vec::new();
        };
        let name = |file: fs::DirEntry| {
            file.file_name().to_string_lossy().chars().take(1).collect()
        };
        let mut kept: Vec<String> =
            files.map(|file| name(file.expect("a file"))).collect();
        kept.sort_unstable();
        kept
    }
}

/// Break: take the newest run whatever its end.
#[test]
fn the_index_of_the_newest_run_that_passed_is_kept() {
    let desk = Desk::new();
    let runs = [
        (1, "a", Conclusion::Success, "a"),
        (2, "b", Conclusion::Success, "b"),
        (3, "c", Conclusion::Failure, "c"),
    ];
    desk.pass(&runs).expect("a pass");
    assert_eq!(desk.kept(), ["b"]);
}

/// Break: keep the file under the run's commit without a look at its own.
#[test]
fn an_index_of_another_commit_is_not_kept() {
    let desk = Desk::new();
    let failed = desk
        .pass(&[(1, "a", Conclusion::Success, "b")])
        .expect_err("it is another's");
    assert!(
        failed.to_string().contains("it is that of bbbb"),
        "{failed}"
    );
    assert_eq!(desk.kept(), Vec::<String>::new());
}

/// Break: fetch the file again though its index is kept: here it would tell of another commit.
#[test]
fn an_index_that_is_kept_is_not_fetched_again() {
    let desk = Desk::new();
    desk.pass(&[(1, "a", Conclusion::Success, "a")])
        .expect("a pass");
    desk.pass(&[(1, "a", Conclusion::Success, "b")])
        .expect("nothing is fetched");
    assert_eq!(desk.kept(), ["a"]);
}

/// Break: fetch whatever run passed, or leave the index of a head that is under review no more.
#[test]
fn a_head_under_review_has_an_index_until_it_moves() {
    let desk = Desk::new();
    let branches = "indexes/o/r/branches";
    let runs = [
        (1, "a", Conclusion::Success, "a"),
        (2, "b", Conclusion::Success, "b"),
    ];

    desk.pass_with("pull_request", "", &runs, &["a"])
        .expect("a pass");
    assert_eq!(desk.kept_in(branches), ["a"]);
    desk.pass_with("pull_request", "", &runs, &["b"])
        .expect("a pass");
    assert_eq!(desk.kept_in(branches), ["b"]);
}

/// Break: take a run by its commit alone, which a fork's request can have too.
#[test]
fn a_run_from_a_fork_gives_no_index() {
    let desk = Desk::new();
    let head = Desk::commit("a");
    desk.traces().keep(&Desk::traces_of(&head)).expect("kept");
    let mut github = FakeGitHub::new();
    let index = Desk::index(&head, "");
    github
        .run_files
        .insert((1, format!("callers-{head}")), index);
    let asked = ["o/r", "callers.yml", "pull_request", ""].map(str::to_owned);
    let forked = WorkflowRun {
        head_repo: "guest/r".to_owned(),
        ..Desk::run(1, &head, Conclusion::Success)
    };
    github
        .workflow_runs
        .lock()
        .expect("the runs")
        .insert(asked, vec![forked]);
    let mut duty = desk.duty(github, slice::from_ref(&head));
    assert_eq!(
        duty.pass(&mut Without::default(), Timestamp::UNIX_EPOCH)
            .expect("a pass"),
        []
    );
    assert_eq!(desk.kept_in("indexes/o/r/branches"), Vec::<String>::new());
}

/// Break: make them of the base's index, or for a request whose head has no index.
#[test]
fn the_traces_of_a_request_are_kept_once_its_head_has_an_index() {
    let desk = Desk::new();
    let origin = desk.state.path().join("origin/o/r.git");
    fs::create_dir_all(origin.join("src")).expect("a folder");
    origin.init("main");
    fs::write(origin.join("src/lib.rs"), "fn size() {\n    1;\n}\n").expect("written");
    origin.commit_all("the base");
    origin.run(&["checkout", "--quiet", "-b", "wider"]);
    fs::write(origin.join("src/lib.rs"), "fn size() {\n    2;\n}\n").expect("written");
    let head: Sha = origin.commit_all("the change").parse().expect("a commit");
    origin.run(&["update-ref", "refs/pull/7/head", head.as_str()]);

    let mut duty = desk.duty(FakeGitHub::new(), slice::from_ref(&head));
    assert_eq!(
        duty.pass(&mut Without::default(), Timestamp::UNIX_EPOCH)
            .expect("a pass"),
        []
    );
    assert!(!desk.traces().holds(&head).expect("a look"));

    let size = r#"{"name":"size","at":{"file":"src/lib.rs","line":1},"first":1,"last":3,"is_type":false,"test":false,
        "entry":["command","fit"],"tested":true,"callers":[]}"#;
    let index = Index::read(Desk::index(&head, size).as_bytes()).expect("an index");
    let shelf = Shelf::of(desk.state.path(), &desk.repo);
    shelf.keep_branch(&index).expect("kept");
    assert_eq!(
        duty.pass(
            &mut Without::default(),
            Timestamp::UNIX_EPOCH + Duration::from_secs(15 * 60)
        )
        .expect("a pass"),
        []
    );
    let traces = desk
        .traces()
        .newest()
        .expect("a look")
        .expect("they are kept");
    assert_eq!((&traces.head, traces.count("size")), (&head, Count::All(1)));
}

/// Breaks: bring none of the project's other repositories; ask for one that nobody pushed to; pass over a push to its main
/// branch, or take one to another branch for that; or keep one for good.
#[test]
fn the_newest_commit_of_a_repository_beside_one_under_review_comes_after_a_push() {
    let desk = Desk::new();
    let scripts = desk.state.path().join("origin/o/scripts.git");
    fs::create_dir_all(&scripts).expect("a folder");
    scripts.init("trunk");
    let head = Desk::commit("a");
    desk.traces().keep(&Desk::traces_of(&head)).expect("kept");
    let (news, heard) = IndexNews::of();
    let mut duty = CallersIndex {
        heard,
        ..desk.duty(FakeGitHub::new(), slice::from_ref(&head))
    };
    let projects = desk.state.path().join("build/projects.toml");
    fs::write(projects, "shop = [\"o/r\", \"o/scripts\", \"other/*\"]\n")
        .expect("written");
    let copy = desk.state.path().join("beside/o/scripts.git");
    assert!(!Mirror::has_newest(&copy));
    let mut told = Without::default();
    let day = 24 * 60 * 60;
    for (n, after, pushed, there) in [
        (1, 0, None, 1),
        (2, 3600, None, 1),
        (3, 3601, Some("topic"), 1),
        (4, 3602, Some("trunk"), 4),
        (5, 3602 + day - 1, None, 4),
        (6, 3602 + day, None, 6),
    ] {
        fs::write(scripts.join("run.sh"), format!("send {n}\n")).expect("written");
        scripts.commit_all("a script");
        if let Some(branch) = pushed {
            news.hear(&GitHubEvent {
                kind: Kind::Push,
                branch: Some(branch.to_owned()),
                ..Desk::event("o/scripts", "", false)
            });
        }
        let now = Timestamp::UNIX_EPOCH + Duration::from_secs(after);
        duty.pass(&mut told, now).expect("a pass");
        assert!(Mirror::has_newest(&copy));
        let held = copy.run(&["show", &format!("{}:run.sh", Mirror::NEWEST)]);
        assert_eq!(held, format!("send {there}"), "after push {n}");
    }
    copy.run(&["pack-refs", "--all"]);
    assert!(Mirror::has_newest(&copy));
}

/// Breaks: call a pass good while a repository beside does not come, so that nobody hears of it; or wait for a push.
#[test]
fn a_repository_beside_that_does_not_come_is_asked_for_at_the_next_pass() {
    let desk = Desk::new();
    let head = Desk::commit("a");
    desk.traces().keep(&Desk::traces_of(&head)).expect("kept");
    let mut duty = desk.duty(FakeGitHub::new(), slice::from_ref(&head));
    let projects = desk.state.path().join("build/projects.toml");
    fs::write(projects, "shop = [\"o/r\", \"o/scripts\"]\n").expect("written");
    let mut told = Without::default();
    let mut pass = |seconds| {
        duty.pass(
            &mut told,
            Timestamp::UNIX_EPOCH + Duration::from_secs(seconds),
        )
    };
    pass(0).expect_err("nothing stands there");
    pass(60).expect_err("nor now");
    let scripts = desk.state.path().join("origin/o/scripts.git");
    fs::create_dir_all(&scripts).expect("a folder");
    scripts.init("trunk");
    fs::write(scripts.join("run.sh"), "send\n").expect("written");
    scripts.commit_all("a script");
    pass(120).expect("it comes");
    assert!(Mirror::has_newest(
        &desk.state.path().join("beside/o/scripts.git")
    ));
}

/// Break: take requests that are not read yet for none, as at each start of the daemon.
#[test]
fn the_indexes_of_branches_stay_while_the_requests_are_not_known() {
    let desk = Desk::new();
    let runs = [(1, "a", Conclusion::Success, "a")];
    desk.pass_with("pull_request", "", &runs, &["a"])
        .expect("a pass");
    let mut starting = CallersIndex {
        reviewed: Arc::new(OpenRequests::of(room(desk.state.path()))),
        ..desk.duty(FakeGitHub::new(), &[])
    };
    assert_eq!(
        starting
            .pass(&mut Without::default(), Timestamp::UNIX_EPOCH)
            .expect("a pass"),
        []
    );
    assert_eq!(desk.kept_in("indexes/o/r/branches"), ["a"]);
}

/// Break: end the pass at the first index that does not come.
#[test]
fn an_index_that_does_not_come_keeps_no_other_back() {
    let desk = Desk::new();
    let runs = [
        (2, "b", Conclusion::Success, "c"),
        (1, "a", Conclusion::Success, "a"),
    ];
    desk.pass_with("pull_request", "", &runs, &["a", "b"])
        .expect_err("one is another commit's");
    assert_eq!(desk.kept_in("indexes/o/r/branches"), ["a"]);
}

/// Break: take GitHub's word that there is no such workflow for a failure, which a lead would hear of.
#[test]
fn a_repository_without_the_workflow_has_no_index_and_no_failure() {
    let desk = Desk::new();
    let github = FakeGitHub::new();
    github
        .gone_workflows
        .lock()
        .expect("them")
        .insert("callers.yml".to_owned());
    let mut duty = desk.duty(github, &[Desk::commit("a")]);
    let mut told = Without::default();
    assert_eq!(
        duty.pass(&mut told, Timestamp::UNIX_EPOCH).expect("a pass"),
        []
    );
    assert_eq!(desk.kept(), Vec::<String>::new());
    assert_eq!(told, Without([desk.repo].into()));
}

/// Breaks: ask about each of them again after a start; or never, though the workflow came and ran.
#[test]
fn a_repository_without_the_workflow_is_asked_about_once_a_run_of_it_ended() {
    let desk = Desk::new();
    let mut duty = desk.duty(Desk::passing(&["o/r"]), &[Desk::commit("b")]);
    let (news, heard) = IndexNews::of();
    duty.heard = heard;
    let mut told = Without([desk.repo.clone()].into());
    duty.pass(&mut told, Timestamp::UNIX_EPOCH).expect("a pass");
    assert_eq!(desk.kept(), Vec::<String>::new());
    news.hear(&Desk::event("o/r", "callers.yml", false));
    duty.pass(&mut told, Timestamp::UNIX_EPOCH).expect("a pass");
    assert_eq!(
        (desk.kept(), told),
        (vec!["a".to_owned()], Without::default())
    );
}

/// The record gives a pass what the last one that did not fail left. Break: begin from that alone, and the repository
/// whose workflow came goes back among those without one.
#[test]
fn a_failure_at_one_repository_loses_nothing_learned_of_another() {
    let desk = Desk::new();
    let mut github = Desk::passing(&["o/r", "p/q"]);
    let file = (2, format!("callers-{}", Desk::commit("a")));
    github
        .run_files
        .insert(file, Desk::index(&Desk::commit("b"), ""));
    let mut duty = desk.duty(github, &[]);
    let (news, heard) = IndexNews::of();
    duty.heard = heard;
    for repo in ["o/r", "p/q"] {
        news.hear(&Desk::event(repo, "callers.yml", false));
    }
    let record = Without([desk.repo.clone()].into());
    for _ in 0..2 {
        let mut told = record.clone();
        duty.pass(&mut told, Timestamp::UNIX_EPOCH)
            .expect_err("the index of p/q is another commit's");
        assert_eq!(
            (desk.kept(), told),
            (vec!["a".to_owned()], Without::default())
        );
    }
}

/// Breaks: look at every repository at each run's end; or at those alone, and one whose news was lost gets no index.
#[test]
fn a_run_s_end_brings_a_look_at_its_own_repository() {
    let desk = Desk::new();
    let mut duty = desk.duty(Desk::passing(&["o/r", "p/q"]), &[Desk::commit("b")]);
    let (news, heard) = IndexNews::of();
    duty.heard = heard;
    let minute = |at: i64| Timestamp::from_second(at * 60).expect("a time");
    duty.looked = Some(minute(0));
    news.hear(&Desk::event("p/q", "callers.yml", false));
    let kept = |desk: &Desk| (desk.kept().len(), desk.kept_in("indexes/p/q").len());
    let mut told = Without::default();
    duty.pass(&mut told, minute(1)).expect("a pass");
    assert_eq!(kept(&desk), (0, 1));
    duty.pass(&mut told, minute(15)).expect("a pass");
    assert_eq!(kept(&desk), (1, 1));
}

/// Break: look at the first repository alone.
#[test]
fn each_repository_whose_workflow_ran_has_its_index() {
    let desk = Desk::new();
    let mut duty = desk.duty(Desk::passing(&["o/r", "p/q"]), &[]);
    let (news, heard) = IndexNews::of();
    for repo in ["o/r", "p/q"] {
        news.hear(&Desk::event(repo, "callers.yml", false));
    }
    duty.heard = heard;
    assert_eq!(
        duty.pass(&mut Without::default(), Timestamp::UNIX_EPOCH)
            .expect("a pass"),
        []
    );
    assert_eq!(
        (desk.kept(), desk.kept_in("indexes/p/q")),
        (vec!["a".to_owned()], vec!["a".to_owned()])
    );
}

/// Break: ring for a run that goes on, or for another workflow's.
#[test]
fn the_end_of_the_workflow_s_run_brings_the_next_pass() {
    let desk = Desk::new();
    let (news, heard) = IndexNews::of();
    let duty = CallersIndex {
        heard,
        ..desk.duty(FakeGitHub::new(), &[])
    };
    let mut bell = duty.news().expect("news").expect("a bell");
    news.hear(&Desk::event("o/r", "callers.yml", true));
    news.hear(&Desk::event("o/r", "ci.yml", false));
    news.hear(&Desk::event("o/r", "callers.yml", false));
    bell.wait().expect("the end of the run");
    drop(news);
    assert!(bell.wait().is_err(), "it rang once");
}
