//! How the daemon finds a draft in line before it marks it ready.

use std::{
    collections::BTreeSet,
    error::Error,
    fs,
    path::PathBuf,
    sync::Arc,
};

use co_cli::cmd::daemon::readies::Readies;
use co_core::{
    Build,
    PullRequestRef,
    Refusal,
    Repo,
    Sha,
};
use co_fixtures::github::{
    Answer,
    Repo as _,
    ScriptedGh,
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
use co_store::{
    settings::Settings,
    store::ReadStore,
};
use co_watch::{
    callersindex::{
        Reviewed,
        UnderReview,
    },
    crowded::{
        Marks as _,
        Stands,
    },
    lints::{
        Linter,
        LintsServed,
    },
};
use tempfile::TempDir;

type Outcome<T = ()> = Result<T, Box<dyn Error>>;

/// Nothing is under review.
struct NoneOpen;

impl Reviewed for NoneOpen {
    fn repositories(&self) -> BTreeSet<Repo> {
        BTreeSet::new()
    }

    fn under_review(&self, _: &Repo) -> Option<Vec<UnderReview>> {
        Some(Vec::new())
    }
}

/// Pull request 7 of `acme/station`, a draft that makes a function large, in a company without a task whose lints refuse that.
struct Draft {
    folder: TempDir,
    base: Sha,
    head: Sha,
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
        Ok(Draft { folder, base, head })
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
        let github = ScriptedGh::new(&[Answer::ok(format!(
            r#"{{"url":"https://github.com/acme/station/pull/7","headRefOid":"{}","baseRefName":"main","baseRefOid":"{}","author":{{"login":"ada"}},"changedFiles":1,"state":"OPEN","headRefName":"next","isDraft":true}}"#,
            self.head, self.base
        ))]);
        let reads = [env!("CARGO_BIN_EXE_co"), "free-functions"].map(str::to_owned);
        let readies = Readies {
            github: Arc::new(github.gh()),
            lints: LintsServed {
                linter: Linter {
                    copies: Arc::new(Copies::of(Mirrors {
                        folder: at("copies"),
                        source: Source {
                            address: format!("file://{}/", at(origin).display()),
                            protocol: "file",
                            login: FetchLogin::Nobody,
                        },
                        forks: Arc::default(),
                    })),
                    reader: Reader(Arc::new(Program(reads.to_vec()))),
                    state: at("state"),
                    build: build.clone(),
                },
                reviewed: Arc::new(NoneOpen),
            },
            store: Arc::new(ReadStore::folder(at("tasks"))),
            settings: Settings::of(&Build::compiled())?,
            build,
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
