//! How the daemon finds a draft in line before it marks it ready.

use std::{
    collections::BTreeSet,
    error::Error,
    fs,
    path::PathBuf,
    sync::Arc,
};

use co_callers::{
    Index,
    NoIndex,
    Shelf,
    Why,
};
use co_cli::cmd::daemon::readies::{
    Readies,
    TurnedBack,
};
use co_core::{
    Build,
    Home,
    LintsPassed,
    PrLinked,
    PullRequestRef,
    Refusal,
    Repo,
    Sha,
    UnreadFiles,
    daemon::Serves,
};
use co_fixtures::{
    Program as _,
    github::{
        Answer,
        Repo as _,
        ScriptedGh,
    },
    tasks::{
        TaskFolder,
        pull,
        session,
    },
};
use co_github::{
    Copies,
    FetchLogin,
    Mirrors,
    Source,
};
use co_lints::{
    Program,
    Reader,
};
use co_run::{
    Lane,
    OfPush,
    Runs,
    Target,
    What,
};
use co_store::{
    settings::Settings,
    store::ReadStore,
};
use co_watch::{
    callersindex::{
        ReviewBase,
        Reviewed,
        UnderReview,
    },
    crowded::{
        Marks as _,
        NewDraft,
        NoDraftRoute,
        Stands,
    },
    duty::PassError,
    guests::{
        Guests,
        READ,
    },
    lints::{
        HeadLooks,
        KeptProgram,
        KeptRuns,
        KeptServed,
        Linter,
        LintsServed,
        ToDraft as _,
    },
};
use jiff::Timestamp;
use tempfile::TempDir;

type Outcome<T = ()> = Result<T, Box<dyn Error>>;

/// The requests under review.
struct Open(Vec<UnderReview>);

impl Reviewed for Open {
    fn repositories(&self) -> BTreeSet<Repo> {
        BTreeSet::new()
    }

    fn under_review(&self, _: &Repo) -> Option<Vec<UnderReview>> {
        Some(self.0.clone())
    }
}

/// Pull request 7 of `acme/station`, a draft that makes a function large, in a company without a task whose lints refuse that.
struct Draft {
    folder: TempDir,
    base: Sha,
    head: Sha,
    /// Whether it is under review.
    is_open: bool,
    /// The company's tasks, where it has one.
    tasks: Option<TaskFolder>,
}

impl Draft {
    fn new() -> Outcome<Draft> {
        let folder = TempDir::new()?;
        let origin = folder.path().join("origin/acme/station.git");
        fs::create_dir_all(&origin)?;
        fs::create_dir(folder.path().join("tasks"))?;
        origin.init("main");
        fs::create_dir(folder.path().join("build"))?;
        let refuses = "[lint.growing-function]\nmode = \"refuse\"\n";
        fs::write(folder.path().join("build/lints.toml"), refuses)?;
        fs::write(origin.join("page.ts"), "function page() {}\n")?;
        let base = origin.commit_all("start").parse()?;
        let large = format!("function page() {{\n{}}}\n", "  go();\n".repeat(201));
        fs::write(origin.join("page.ts"), large)?;
        let head = origin.commit_all("a large function").parse()?;
        Ok(Draft {
            folder,
            base,
            head,
            is_open: false,
            tasks: None,
        })
    }

    /// It among those that are open.
    fn under_review(&self) -> Outcome<UnderReview> {
        Ok(UnderReview {
            name: "https://github.com/acme/station/pull/7".parse()?,
            head: self.head.clone(),
            base: ReviewBase::Branch("main".to_owned()),
            below: None,
            ours: true,
            branch: None,
            draft: true,
            pushed: None,
        })
    }

    /// The home whose queue checks its pushes.
    fn home(&self) -> Home {
        Home::at(self.folder.path().join("home"))
    }

    /// The settings by which the lints refuse it.
    fn refusing(&self) -> Build {
        Build::at(self.folder.path().join("build"))
    }

    /// How it stands for one who asked at `head`, where the commits are fetched from the folder `origin` and the lints go by
    /// `build`.
    fn stands(
        &self,
        head: &Sha,
        origin: &str,
        build: Build,
    ) -> Outcome<Result<Stands, Refusal>> {
        let at = |name: &str| -> PathBuf { self.folder.path().join(name) };
        let open = self.is_open.then(|| self.under_review()).transpose()?;
        let open = open.into_iter().collect();
        let github = ScriptedGh::new(&[Answer::ok(format!(
            r#"{{"url":"https://github.com/acme/station/pull/7","headRefOid":"{}","baseRefName":"main","baseRefOid":"{}","author":{{"login":"ada"}},"changedFiles":1,"state":"OPEN","headRefName":"next","isDraft":true}}"#,
            self.head, self.base
        ))]);
        let tasks = self.tasks.as_ref();
        let tasks = tasks.map_or_else(|| at("tasks"), |tasks| tasks.root().to_owned());
        let reads = [env!("CARGO_BIN_EXE_co"), "free-functions"].map(str::to_owned);
        let linter = Linter {
            copies: Arc::new(Copies::of(Mirrors {
                folder: at("copies"),
                source: Source {
                    address: format!("file://{}/", at(origin).display()),
                    protocol: "file",
                    login: FetchLogin::Nobody,
                    checkouts: Default::default(),
                },
                forks: Arc::default(),
            })),
            reader: Reader(Arc::new(Program(reads.to_vec()))),
            guests: {
                let program = Program(reads.to_vec());
                let reads = move |_| Ok(Reader(Arc::new(program.clone())));
                Arc::new(Guests::by(READ, reads))
            },
            state: at("state"),
            build: build.clone(),
        };
        let reviewed: Arc<dyn Reviewed> = Arc::new(Open(open));
        let readies = Readies {
            github: Arc::new(github.gh()),
            lints: LintsServed {
                linter: linter.clone(),
                reviewed: Arc::clone(&reviewed),
                looks: HeadLooks::default(),
            },
            kept: KeptServed {
                linter,
                reviewed,
                runs: Arc::new(KeptRuns::by(
                    Arc::new(KeptProgram(Vec::new())),
                    KeptRuns::TIME,
                )),
            },
            store: Arc::new(ReadStore::folder(tasks)),
            settings: Settings::of(&Build::compiled())?,
            build,
            home: self.home(),
            main: self.folder.path().to_owned(),
            acts: false,
        };
        let pr: PullRequestRef = "https://github.com/acme/station/pull/7".parse()?;
        Ok(readies.stands(&pr, head))
    }
}

/// Break: go on without the lints where they did not look, and a draft that none of them read is marked ready.
#[test]
fn a_draft_that_the_lints_did_not_read_does_not_stand_yet() -> Outcome {
    let draft = Draft::new()?;
    let unread = draft.stands(&draft.head, "nowhere", Build::compiled())?;
    assert!(unread.is_err(), "{unread:?}");
    let read = draft.stands(&draft.head, "origin", Build::compiled())?;
    assert!(matches!(read, Ok(Stands::Free)), "{read:?}");
    Ok(())
}

/// Break: mark a draft ready while a push to its branch is still checked, whose commits would then stand on a ready request.
#[test]
fn a_draft_whose_branch_waits_for_a_push_does_not_stand_yet() -> Outcome {
    let draft = Draft::new()?;
    let what = What {
        repo: Some("acme/station".parse()?),
        lane: Lane::Away,
        push: Some(OfPush::Sends(Target {
            remote: "origin".to_owned(),
            refs: BTreeSet::from(["refs/heads/next".to_owned()]),
        })),
        ..What::of("ada", draft.folder.path(), ["git", "push"])
    };
    let push = Runs::home(&draft.home())?.add(what, Timestamp::now().into())?;
    let waits = draft.stands(&draft.head, "origin", Build::compiled())?;
    assert!(matches!(waits, Ok(Stands::Unbuilt)), "{waits:?}");
    drop(push);
    let free = draft.stands(&draft.head, "origin", Build::compiled())?;
    assert!(matches!(free, Ok(Stands::Free)), "{free:?}");
    Ok(())
}

/// Break: mark a draft ready that a lint refuses, or leave out what it found.
#[test]
fn a_draft_that_a_lint_refuses_is_held() -> Outcome {
    let draft = Draft::new()?;
    let held = draft.stands(&draft.head, "origin", draft.refusing())?;
    let Ok(Stands::Held(why)) = held else {
        panic!("its function is large: {held:?}");
    };
    assert!(why.contains("page.ts:1: `page`"), "{why}");
    Ok(())
}

/// Breaks: mark a draft ready whose merge the lints keep: before its build, or once the compiler refused it; or keep one in
/// line whose build failed and may fail again.
#[test]
fn a_draft_waits_for_its_build_and_is_held_where_it_does_not_compile() -> Outcome {
    let mut draft = Draft::new()?;
    draft.is_open = true;
    let refuses = "[lint.unused-code]\nmode = \"refuse\"\n";
    fs::write(draft.folder.path().join("build/lints.toml"), refuses)?;
    let stands = || draft.stands(&draft.head, "origin", draft.refusing());
    let unbuilt = stands()?;
    assert!(matches!(unbuilt, Ok(Stands::Unbuilt)), "{unbuilt:?}");

    let state = draft.folder.path().join("state");
    let shelf = Shelf::of(&state, &"acme/station".parse()?);
    let not_now = NoIndex::NotNow {
        why: "the disk is full".to_owned(),
        again: Timestamp::MAX,
    };
    shelf.keep_none(&draft.head, Some(&draft.base), not_now)?;
    let later = stands()?;
    let Ok(Stands::Held(why)) = later else {
        panic!("its build failed: {later:?}");
    };
    assert!(why.contains("the disk is full"), "{why}");

    let base = format!(r#"{{"commit":"{}","items":[],"unread":{{}}}}"#, draft.base);
    shelf.keep(&Index::read(base.as_bytes())?, None)?;
    let never = NoIndex::Never(Why::Hindered("error: no `go`".to_owned()));
    shelf.keep_none(&draft.head, Some(&draft.base), never)?;
    let broken = stands()?;
    let Ok(Stands::Held(why)) = broken else {
        panic!("it does not compile: {broken:?}");
    };
    assert!(why.contains("`page.ts`: error: no `go`"), "{why}");
    Ok(())
}

/// Breaks: mark a draft ready before a kept check that refuses has looked, or where the change keeps that from looking; or hold
/// one for a check that tells alone.
#[test]
fn a_draft_waits_for_a_kept_check_that_refuses() -> Outcome {
    let mut draft = Draft::new()?;
    draft.is_open = true;
    let build = draft.folder.path().join("build");
    fs::write(build.join("lints.toml"), "")?;
    let kept = build.join("intents/acme/station");
    fs::create_dir_all(&kept)?;
    let check = "because https://example.com/1\nsaid no at 1a2b3c src/main.rs:4\ncheck it stops\nfind  call of stop\nmust  in warm\n";
    fs::write(kept.join("stops-once.txt"), check)?;
    let strength = |strength: &str| {
        let line = format!("[\"acme/station\"]\nstops-once = \"{strength}\"\n");
        fs::write(build.join("intents/strength.toml"), line)
    };
    let stands = || draft.stands(&draft.head, "origin", draft.refusing());

    strength("told")?;
    let told = stands()?;
    assert!(matches!(told, Ok(Stands::Free)), "{told:?}");
    strength("refuse")?;
    let unbuilt = stands()?;
    assert!(matches!(unbuilt, Ok(Stands::Unbuilt)), "{unbuilt:?}");

    let state = draft.folder.path().join("state");
    let shelf = Shelf::of(&state, &"acme/station".parse()?);
    let base = format!(r#"{{"commit":"{}","items":[],"unread":{{}}}}"#, draft.base);
    shelf.keep(&Index::read(base.as_bytes())?, None)?;
    let never = NoIndex::Never(Why::Hindered("error: no `go`".to_owned()));
    shelf.keep_none(&draft.head, Some(&draft.base), never)?;
    let broken = stands()?;
    let Ok(Stands::Held(why)) = broken else {
        panic!("the change keeps the check from looking: {broken:?}");
    };
    assert!(why.contains("stops-once: error: no `go`"), "{why}");
    Ok(())
}

/// Break: hold a draft in line for a file that its team lead let pass.
#[test]
fn a_file_let_pass_holds_no_draft_in_line() -> Outcome {
    let mut draft = Draft::new()?;
    draft.is_open = true;
    let refuses = "[lint.unused-code]\nmode = \"refuse\"\n";
    fs::write(draft.folder.path().join("build/lints.toml"), refuses)?;
    let state = draft.folder.path().join("state");
    let not_now = NoIndex::NotNow {
        why: "the disk is full".to_owned(),
        again: Timestamp::MAX,
    };
    Shelf::of(&state, &"acme/station".parse()?).keep_none(
        &draft.head,
        Some(&draft.base),
        not_now,
    )?;
    let tasks = TaskFolder::open();
    let task = tasks.staffed().id;
    let url = pull("https://github.com/acme/station/pull/7");
    let linked = PrLinked {
        url: url.clone().into(),
        author: String::new(),
    };
    tasks.append(&task, &session("local_developer"), linked.into(), None)?;
    draft.tasks = Some(tasks);
    let is_kept = || -> Outcome<bool> {
        let stands = draft.stands(&draft.head, "origin", draft.refusing())??;
        Ok(matches!(stands, Stands::Held(why) if why.contains("the disk is full")))
    };
    assert!(is_kept()?);

    let lints = ["unused-code".to_owned()].into();
    let passed = LintsPassed {
        url: url.into(),
        sha: None,
        files: UnreadFiles([("page.ts".to_owned(), lints)].into()),
        because: "it is freed tomorrow".to_owned(),
    };
    let tasks = draft.tasks.as_ref().ok_or("the tasks")?;
    tasks.append(&task, &session("local_team-lead"), passed.into(), None)?;
    assert!(!is_kept()?);
    Ok(())
}

/// The place for one more draft, or why there is none.
struct Places(Option<&'static str>);

impl Serves for Places {
    type Route = NoDraftRoute;
    type Error = PassError;

    fn serve(&self, _: NewDraft) -> Result<Option<String>, PassError> {
        Ok(self.0.map(str::to_owned))
    }
}

/// Breaks: open the request to its reviewers in place of turning it back; turn one back from a daemon that serves no
/// company; or turn it back beside as many drafts as may be.
#[test]
fn a_request_is_turned_back_by_the_company_s_daemon_alone() -> Outcome {
    let folder = TempDir::new()?;
    let (co, calls) = (folder.path().join("co"), folder.path().join("calls"));
    co.script(&format!(
        "#!/bin/sh\necho \"$*\" >> '{}'\n",
        calls.display()
    ))?;
    let url = "https://github.com/acme/station/pull/7";
    let turns = |acts: bool, full: Option<&'static str>| {
        let turned = TurnedBack {
            co: co.display().to_string(),
            main: folder.path().to_owned(),
            acts,
            places: Arc::new(Places(full)),
        };
        turned.to_draft(&pull(url))
    };
    assert!(turns(false, None).is_err());
    turns(true, Some("it has 3 drafts"))?;
    assert!(!calls.exists());
    turns(true, None)?;
    let called = fs::read_to_string(&calls)?;
    assert_eq!(called, format!("gh-app gh pr ready --undo {url}\n"));
    Ok(())
}

/// Break: mark a commit ready that its author did not ask for.
#[test]
fn a_draft_with_a_later_commit_is_held() -> Outcome {
    let draft = Draft::new()?;
    let Ok(Stands::Held(why)) = draft.stands(&draft.base, "origin", Build::compiled())?
    else {
        panic!("its last commit is another");
    };
    assert!(why.starts_with("you asked at"), "{why}");
    Ok(())
}
