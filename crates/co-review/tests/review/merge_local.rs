//! `co change merge`: a reviewed change goes into the main branch of a repository that stands on this computer.

use std::{
    cell::{
        Cell,
        RefCell,
    },
    fs,
    os::unix::fs::PermissionsExt as _,
    path::{
        Path,
        PathBuf,
    },
};

use co_core::{
    At,
    ChangeId,
    ChangeName,
    Decision,
    Home,
    LastTest,
    MANAGER,
    PrRow,
    PrState,
    Refusal,
    ReposAdded,
    Scope,
    Sha,
    Subject,
    UnreadFiles,
    Verdict,
    company::{
        Place,
        REPOSITORY,
    },
};
use co_fixtures::{
    store::{
        Clones,
        git,
    },
    tasks::verdict_of,
};
use co_lints::Gap;
use co_review::{
    change::Checkout,
    company::{
        Company,
        CompanyError,
    },
    diff::{
        self,
        DiffAsk,
        Whole,
    },
    lints_pass::LintsPass,
    merge::{
        Files,
        local::{
            AsksBeforeMerge,
            Cleared,
            Local,
            LocalMerge,
        },
    },
    opened::Branch,
    tested::{
        TestRuns,
        Tested,
        Untested,
    },
};
use co_store::{
    roster::{
        Change,
        Session,
    },
    task::Tasks as _,
};

use jiff::Timestamp;

use crate::fixture::{
    Desk,
    Outcome,
    Refused,
};

pub(crate) const SHOP: &str = "this.computer/shop";

/// The run that a change of `build/` asks for in the shop.
const TESTED: &str = "[[gate.merge.tested]]\nrepo = \"this.computer/shop\"\nglobs = [\"build/**\"]\nrun = \"make test\"\n";

/// A project on this computer, `brakes` a branch of it with one commit, and the desk that reviews it.
pub(crate) struct Shop {
    pub(crate) desk: Desk,
    clones: Clones,
    place: Place,
    asks: Machine,
}

/// What a test says of the machine's runs and of the company's settings.
struct Machine {
    /// The last run of any command, by the tree it was over.
    run: Option<(String, LastTest)>,
    /// Each command that was asked for, with its folder.
    asked: RefCell<Vec<(PathBuf, String)>>,
    /// Since when the last one was asked for.
    since: Cell<Option<At>>,
    settings: Files,
}

impl TestRuns for Machine {
    fn last_run(
        &self,
        tree: &str,
        folder: &Path,
        words: &str,
        since: At,
    ) -> Result<Option<LastTest>, Refusal> {
        let asked = (folder.to_owned(), words.to_owned());
        self.asked.borrow_mut().push(asked);
        self.since.set(Some(since));
        let run = self.run.as_ref().filter(|(of, _)| of == tree);
        Ok(run.map(|(_, run)| *run))
    }

    fn whole_run(&self, words: &str) -> String {
        format!("--all \"why\" -- {words}")
    }
}

impl AsksBeforeMerge for Machine {
    fn settings(&self, _: &ChangeName, _: &Sha) -> Result<Files, Refusal> {
        Ok(self.settings.clone())
    }
}

impl Shop {
    pub(crate) fn open() -> Outcome<Shop> {
        Shop::over(Desk::open()?, SHOP)
    }

    /// The desk's project `repo`, whose main branch is `master`.
    pub(crate) fn over(desk: Desk, repo: &str) -> Outcome<Shop> {
        let clones = Clones::open();
        git(clones.dir(), &["init", "-q", "-b", "master", "shop"]);
        let shop = Shop {
            desk,
            clones,
            place: Place {
                repo: repo.parse()?,
                checkout: "shop".to_owned(),
                main: "master".to_owned(),
            },
            asks: Machine {
                run: None,
                asked: RefCell::default(),
                since: Cell::default(),
                settings: Files::Elsewhere,
            },
        };
        let repos = vec![repo.to_owned()];
        shop.desk.write_as("manager", ReposAdded { repos })?;
        shop.commits("shop.txt", "open\n")?;
        shop.git(&["switch", "-q", "-c", "brakes"]);
        shop.commits("brakes.txt", "wide\n")?;
        shop.git(&["switch", "-q", "master"]);
        Ok(shop)
    }

    fn folder(&self) -> PathBuf {
        self.clones.dir().join("shop")
    }

    fn git(&self, args: &[&str]) -> String {
        git(&self.folder(), args).trim().to_owned()
    }

    /// A commit of `name` with `text` where the checkout stands: its commit.
    fn commits(&self, name: &str, text: &str) -> Outcome<String> {
        let file = self.folder().join(name);
        fs::create_dir_all(file.parent().ok_or("no folder")?)?;
        fs::write(file, text)?;
        self.git(&["add", name]);
        self.git(&["commit", "-q", "-m", name]);
        Ok(self.git(&["rev-parse", "HEAD"]))
    }

    /// A commit of `name` on `brakes`: its commit.
    pub(crate) fn pushes(&self, name: &str, text: &str) -> Outcome<String> {
        self.git(&["switch", "-q", "brakes"]);
        let head = self.commits(name, text)?;
        self.git(&["switch", "-q", "master"]);
        Ok(head)
    }

    pub(crate) fn head(&self) -> String {
        self.git(&["rev-parse", "brakes"])
    }

    fn main(&self) -> String {
        self.git(&["rev-parse", "master"])
    }

    /// `brakes` as the developer opens it, from where it left `master`.
    pub(crate) fn opens(&self) -> Outcome<ChangeId> {
        self.opens_as("developer")
    }

    /// The same, opened by the member `key`.
    pub(crate) fn opens_as(&self, key: &str) -> Outcome<ChangeId> {
        let base = self.git(&["merge-base", "master", "brakes"]);
        self.opens_from(key, &base)
    }

    fn opens_from(&self, key: &str, base: &str) -> Outcome<ChangeId> {
        let files = self.git(&["diff", "--name-only", base, "brakes"]);
        let branch = Branch {
            repo: self.place.repo.clone(),
            name: "brakes".to_owned(),
            main: self.place.main.clone(),
            base: base.parse()?,
            head: self.head().parse()?,
            files: files.lines().map(str::to_owned).collect(),
        };
        let mut author = self.desk.co(key);
        let opened = author.open_change(self.desk.id(), &branch, "Brakes hold.")?;
        Ok(opened.change)
    }

    /// The verdict `decision` of `key` in `role` on `change` at the head of `brakes`.
    fn judges(
        &self,
        (key, role): (&str, &str),
        change: ChangeId,
        decision: Decision,
    ) -> Outcome {
        let verdict = Verdict {
            subject: Subject::Change(change).into(),
            sha: Some(self.head().parse()?),
            ..verdict_of(role, decision)
        };
        self.desk.write_as(key, verdict)
    }

    /// `brakes` opened, with every approve that it needs.
    fn reviewed(&self) -> Outcome<ChangeId> {
        let change = self.opens()?;
        self.approves(change)?;
        Ok(change)
    }

    pub(crate) fn approves(&self, change: ChangeId) -> Outcome {
        self.judges(("peer", "developer"), change, Decision::Approve)?;
        self.judges(("team-lead", "team-lead"), change, Decision::Approve)
    }

    /// `change` with every check of its merge for `key` behind it.
    pub(crate) fn clears(
        &self,
        key: &str,
        change: ChangeId,
    ) -> Result<Cleared, CompanyError> {
        let places = [self.place.clone()];
        let local = Local {
            places: &places,
            home: &Home::at(self.clones.dir()),
            runs: &self.asks,
            asks: &self.asks,
        };
        self.desk.co(key).clears(&local, change)
    }

    /// The merge of `change`, as the daemon makes it for `key`.
    pub(crate) fn merges(
        &self,
        key: &str,
        change: ChangeId,
    ) -> Result<LocalMerge, CompanyError> {
        let cleared = self.clears(key, change)?;
        cleared.moves()?;
        let daemon = Company {
            session: Session::watcher(),
            ..self.desk.co(key)
        };
        daemon.merged_here(&cleared)?;
        Ok(cleared.told())
    }

    /// Why the team lead's merge of `change` is refused, with `master` where it was and the change open.
    fn refuses(&self, change: ChangeId) -> Outcome<String> {
        let before = self.main();
        let why = self.merges("team-lead", change).refused();
        assert_eq!(self.main(), before, "{why}");
        assert_eq!(self.end_of(change)?, None, "{why}");
        Ok(why)
    }

    /// `brakes` takes in what `master` has.
    fn brakes_follow(&self) {
        self.git(&["switch", "-q", "brakes"]);
        self.git(&["merge", "-q", "--no-edit", "master"]);
        self.git(&["switch", "-q", "master"]);
    }

    /// The files of `glob` go through a filter of the project from now on: the file that each start of it makes.
    fn filters(&self, glob: &str) -> Outcome<PathBuf> {
        let ran = self.clones.dir().join("ran");
        fs::write(
            self.folder().join(".git/info/attributes"),
            format!("{glob} filter=scale\n"),
        )?;
        for side in ["clean", "smudge"] {
            let program = format!("touch '{}'; cat", ran.display());
            self.git(&["config", &format!("filter.scale.{side}"), &program]);
        }
        Ok(ran)
    }

    /// How `change` ended.
    fn end_of(&self, change: ChangeId) -> Outcome<Option<PrState>> {
        let task = self.desk.store().load(&self.desk.task)?;
        let end = task.settled.get(&ChangeName::from(change));
        Ok(end.map(|settled| settled.body.state))
    }
}

/// Breaks: leave the main branch where it is; or leave the end of the change out of the store.
#[test]
fn a_reviewed_change_goes_into_the_main_branch_and_ends() -> Outcome {
    let shop = Shop::open()?;
    let change = shop.reviewed()?;
    let merged = shop.merges("team-lead", change)?;
    assert_eq!(shop.main(), shop.head());
    assert_eq!(merged.head.as_str(), shop.head());
    assert_eq!((merged.main.as_str(), merged.ahead), ("master", None));
    assert_eq!(shop.end_of(change)?, Some(PrState::Merged));
    let checkout = fs::read_to_string(shop.folder().join("brakes.txt"))?;
    assert_eq!(checkout, "wide\n");
    let again = shop.merges("team-lead", change).refused();
    assert!(again.contains("is merged"), "{again}");
    Ok(())
}

/// Breaks: leave out that an origin did not get the merge; or say so of a repository without one.
#[test]
fn a_merge_names_the_checkout_whose_origin_did_not_get_it() -> Outcome {
    let shop = Shop::open()?;
    let merged = shop.merges("team-lead", shop.reviewed()?)?;
    assert_eq!(merged.unpushed, None);

    let shop = Shop::open()?;
    let origin = "https://s3same@gitlab.com/lin/shop.git";
    shop.git(&["remote", "add", "origin", origin]);
    let merged = shop.merges("team-lead", shop.reviewed()?)?;
    assert_eq!(merged.unpushed, Some(shop.folder().canonicalize()?));
    Ok(())
}

/// Breaks: merge the branch as it stands, in place of the commit that was approved.
#[test]
fn a_commit_after_the_last_verdict_stays_out() -> Outcome {
    let shop = Shop::open()?;
    let change = shop.reviewed()?;
    let read = shop.head();
    shop.pushes("brakes.txt", "gone\n")?;
    let merged = shop.merges("team-lead", change)?;
    assert_eq!(shop.main(), read);
    assert_eq!(merged.ahead.as_deref(), Some("brakes"));
    Ok(())
}

/// Breaks: say of a branch that somebody else works on under the same name that the change's commits stay out.
#[test]
fn another_branch_of_the_same_name_is_not_named_at_the_merge() -> Outcome {
    let shop = Shop::open()?;
    let change = shop.reviewed()?;
    let read = shop.head();
    let other = shop.git(&[
        "commit-tree",
        "master^{tree}",
        "-p",
        "master",
        "-m",
        "other",
    ]);
    shop.git(&["update-ref", "refs/heads/brakes", &other]);
    let merged = shop.merges("team-lead", change)?;
    assert_eq!(shop.main(), read);
    assert_eq!(merged.ahead, None);
    Ok(())
}

/// Breaks: let a verdict on an older commit stand for the one it was opened at anew.
#[test]
fn a_change_opened_at_a_newer_commit_waits_for_its_reviews_again() -> Outcome {
    let shop = Shop::open()?;
    let change = shop.reviewed()?;
    shop.pushes("brakes.txt", "gone\n")?;
    assert_eq!(shop.opens()?, change);
    let why = shop.refuses(change)?;
    assert!(why.contains("it needs the approve of"), "{why}");
    Ok(())
}

/// Breaks: ask nobody's position; or tell the refused member nothing of who may.
#[test]
fn only_an_owner_of_the_merge_gate_merges() -> Outcome {
    let shop = Shop::open()?;
    let change = shop.reviewed()?;
    let before = shop.main();
    let why = shop.merges("developer", change).refused();
    assert!(
        why.contains("team-lead") && why.contains("manager"),
        "{why}"
    );
    let why = shop.merges("stranger", change).refused();
    assert!(why.contains("is not a member"), "{why}");
    assert_eq!(shop.main(), before);
    Ok(())
}

/// Breaks: merge with a review missing, or with a reviewer's changes standing.
#[test]
fn a_change_without_each_of_its_reviews_stays() -> Outcome {
    let shop = Shop::open()?;
    let change = shop.opens()?;
    shop.judges(("peer", "developer"), change, Decision::Approve)?;
    let why = shop.refuses(change)?;
    assert!(why.contains("the approve of team-lead"), "{why}");
    shop.approves(change)?;
    shop.judges(("peer", "developer"), change, Decision::Changes)?;
    shop.refuses(change)?;
    Ok(())
}

/// The gate counts, and not what the change's own record says it needs: whoever opened it wrote that by other rules.
/// Breaks: take the groups of the record alone.
#[test]
fn a_review_that_the_gate_asks_for_is_missed_where_the_record_leaves_it_out() -> Outcome {
    let mut shop = Shop::open()?;
    let change = shop.reviewed()?;
    shop.desk = shop.desk.audited("brakes.txt")?;
    let why = shop.refuses(change)?;
    assert!(why.contains("the approve of security-auditor"), "{why}");
    let auditor = ("security-auditor", "security-auditor");
    shop.judges(auditor, change, Decision::Approve)?;
    shop.merges("team-lead", change)?;
    Ok(())
}

/// Breaks: record a change as merged because its commit is there, whoever put it there.
#[test]
fn a_main_branch_that_holds_the_change_already_takes_the_same_reviews() -> Outcome {
    let shop = Shop::open()?;
    let change = shop.opens()?;
    shop.git(&["merge", "-q", "--ff-only", "brakes"]);
    let why = shop.refuses(change)?;
    assert!(why.contains("master holds it already, unread"), "{why}");
    shop.approves(change)?;
    shop.commits("later.txt", "more\n")?;
    let main = shop.main();
    shop.merges("team-lead", change)?;
    assert_eq!(shop.main(), main);
    assert_eq!(shop.end_of(change)?, Some(PrState::Merged));
    Ok(())
}

/// Breaks: merge a change that the main branch does not lead to.
#[test]
fn a_main_branch_that_moved_on_goes_into_the_change_first() -> Outcome {
    let shop = Shop::open()?;
    let change = shop.reviewed()?;
    shop.commits("other.txt", "other\n")?;
    let why = shop.refuses(change)?;
    assert!(why.contains("`git merge master`"), "{why}");
    shop.brakes_follow();
    assert_eq!(shop.opens()?, change);
    shop.approves(change)?;
    shop.merges("team-lead", change)?;
    assert_eq!(shop.main(), shop.head());
    Ok(())
}

/// Breaks: throw away what somebody changed in the checkout; or move the main branch and leave the checkout behind.
#[test]
fn a_file_changed_in_the_checkout_of_the_main_branch_stops_the_merge() -> Outcome {
    let shop = Shop::open()?;
    shop.pushes("shop.txt", "closed\n")?;
    let change = shop.reviewed()?;
    let file = shop.folder().join("shop.txt");
    fs::write(&file, "mine\n")?;
    let why = shop.refuses(change)?;
    assert!(why.contains("shop.txt"), "{why}");
    assert_eq!(fs::read_to_string(&file)?, "mine\n");
    Ok(())
}

/// Breaks: ask for a checkout that stands on the main branch.
#[test]
fn a_main_branch_that_no_checkout_stands_on_moves_too() -> Outcome {
    let shop = Shop::open()?;
    let change = shop.reviewed()?;
    shop.git(&["switch", "-q", "brakes"]);
    shop.merges("team-lead", change)?;
    assert_eq!(shop.main(), shop.head());
    Ok(())
}

/// Breaks: leave the switches of a steady git out of the merge.
#[test]
fn no_hook_of_the_repository_runs_at_the_merge() -> Outcome {
    let shop = Shop::open()?;
    let change = shop.reviewed()?;
    let hooks = shop.folder().join(".git/hooks");
    let ran = shop.clones.dir().join("ran");
    fs::create_dir_all(&hooks)?;
    for hook in ["post-merge", "reference-transaction"] {
        let file = hooks.join(hook);
        fs::write(&file, format!("#!/bin/sh\ntouch {}\n", ran.display()))?;
        fs::set_permissions(&file, fs::Permissions::from_mode(0o755))?;
    }
    shop.merges("team-lead", change)?;
    assert!(!ran.exists());
    Ok(())
}

/// Breaks: take the author's word for the commit that the change starts from.
#[test]
fn commits_that_no_reviewer_was_shown_stop_the_merge() -> Outcome {
    let shop = Shop::open()?;
    let hidden = shop.head();
    shop.pushes("more.txt", "more\n")?;
    let change = shop.opens_from("developer", &hidden)?;
    shop.approves(change)?;
    let why = shop.refuses(change)?;
    assert!(why.contains("does not hold"), "{why}");
    Ok(())
}

/// Breaks: ask for no run; take one over other files; or take a failed one, or one whose end
/// nobody knows, for a passed one.
#[test]
fn a_test_that_the_table_asks_for_passes_on_the_very_files_first() -> Outcome {
    let mut shop = Shop::over(Desk::open()?.with_merge_table(TESTED)?, SHOP)?;
    shop.pushes("build/rules.toml", "a = 1\n")?;
    let change = shop.reviewed()?;
    let why = shop.refuses(change)?;
    assert!(why.contains("ask for a run of `make test`"), "{why}");
    assert!(why.contains("T-0001 --all \"why\" -- make test`"), "{why}");
    let tree = |of: &str| shop.git(&["rev-parse", &format!("{of}^{{tree}}")]);
    let (own, other) = (tree("brakes"), tree("master"));
    shop.asks.run = Some((other, LastTest::Passed(7)));
    shop.refuses(change)?;
    shop.asks.run = Some((own.clone(), LastTest::Failed(7)));
    let why = shop.refuses(change)?;
    assert!(why.contains("run 7 of `make test` failed"), "{why}");
    shop.asks.run = Some((own.clone(), LastTest::Unknown(7)));
    let why = shop.refuses(change)?;
    assert!(why.contains("the record of run 7 does not read"), "{why}");
    assert!(why.contains("T-0001 --all \"why\" -- make test`"), "{why}");
    shop.asks.run = Some((own, LastTest::Passed(7)));
    let base = shop
        .git(&["log", "-1", "--format=%cI", "master"])
        .parse::<Timestamp>()?;
    assert_eq!(shop.asks.since.get(), Some(At::from(base)));
    assert_eq!(shop.merges("team-lead", change)?.runs, [7]);
    Ok(())
}

/// Breaks: merge a project whose tests did not run; ask for those of one folder alone; or go by the files of the checkout.
#[test]
fn every_test_of_each_project_runs_before_a_merge() -> Outcome {
    let mut shop = Shop::over(Desk::open()?.asking_every_test("")?, SHOP)?;
    shop.pushes("Cargo.toml", "")?;
    shop.pushes("contracts/foundry.toml", "")?;
    let change = shop.reviewed()?;
    let why = shop.refuses(change)?;
    assert!(why.contains("a run of `cargo test --workspace`"), "{why}");
    assert!(
        why.contains("-- cargo test --workspace` at the top of a checkout"),
        "{why}"
    );
    let row = "Where the project needs another command, build/approvals.toml of the company takes a row \
               `[[gate.merge.tested]]` with `repo = \"this.computer/shop\"`";
    assert!(why.contains(row), "{why}");
    let own = shop.git(&["rev-parse", "brakes^{tree}"]);
    shop.asks.run = Some((own, LastTest::Passed(7)));
    shop.asks.asked.take();
    let cleared = shop.clears("team-lead", change)?;
    assert_eq!(cleared.told().runs, [7, 7]);
    let asked = [
        ("".into(), "cargo test --workspace".to_owned()),
        ("contracts".into(), "forge test".to_owned()),
    ];
    assert_eq!(shop.asks.asked.take(), asked);
    Ok(())
}

/// Breaks: ask for a row about the tests of a list of packages that has none; merge without a word of it; or name it where a row
/// speaks of its folder.
#[test]
fn a_list_of_packages_without_a_test_holds_no_merge_and_is_named() -> Outcome {
    let row = "\n[[gate.merge.tested]]\nrepo = \"this.computer/shop\"\nfolder = \"docs\"\nrun = \"\"\n";
    for (table, is_named) in [("", true), (row, false)] {
        let mut shop = Shop::over(Desk::open()?.asking_every_test(table)?, SHOP)?;
        shop.pushes("Cargo.toml", "")?;
        shop.pushes("docs/requirements.txt", "sphinx\n")?;
        let change = shop.reviewed()?;
        let own = shop.git(&["rev-parse", "brakes^{tree}"]);
        shop.asks.run = Some((own, LastTest::Passed(7)));
        let merge = shop.clears("team-lead", change)?.told();
        assert_eq!(merge.runs, [7]);
        let told = merge.unasked.unwrap_or_default();
        assert_eq!(told.contains("`docs/requirements.txt`"), is_named, "{told}");
    }
    Ok(())
}

/// Breaks: let a row of one folder silence the command of another; merge a project whose tests `co` does not know; print a
/// row that drops the command found beside it; ask for tests where a row says that there are none; or merge without a word
/// about what a row of the whole repository, or a folder of tests, left out, where no run is owed too.
#[test]
fn a_row_of_a_folder_speaks_of_that_folder_alone() -> Outcome {
    let of_folder = |folder: &str, run: &str| {
        format!(
            "\n[[gate.merge.tested]]\nrepo = \"this.computer/shop\"\nfolder = \"{folder}\"\nrun = \"{run}\"\n"
        )
    };
    let merged = |rows: &str| -> Outcome<(String, Option<LocalMerge>)> {
        let mut shop = Shop::over(Desk::open()?.asking_every_test(rows)?, SHOP)?;
        shop.pushes("Cargo.toml", "")?;
        shop.pushes("api/Cargo.toml", "")?;
        shop.pushes("api/Cargo.lock", "")?;
        shop.pushes("api/pyproject.toml", "")?;
        shop.pushes("tests/page/package.json", "{}")?;
        let change = shop.reviewed()?;
        let run = LastTest::Passed(7);
        shop.asks.run = Some((shop.git(&["rev-parse", "brakes^{tree}"]), run));
        match shop.clears("team-lead", change) {
            Ok(cleared) => {
                let asked = shop.asks.asked.take();
                let asked: Vec<String> = asked
                    .iter()
                    .map(|(folder, command)| {
                        let folder: PathBuf = folder.components().collect();
                        format!("{}: {command}", folder.display())
                    })
                    .collect();
                Ok((asked.join(", "), Some(cleared.told())))
            }
            Err(why) => Ok((why.to_string(), None)),
        }
    };
    let left =
        |told: Option<LocalMerge>| told.and_then(|told| told.unasked).unwrap_or_default();

    let (why, _) = merged("")?;
    assert!(why.contains("the tests of `api/pyproject.toml`"), "{why}");
    let both = [
        of_folder("api", "cargo test --workspace"),
        of_folder("api", "<the command of its tests in Python>"),
    ];
    assert!(why.contains(&both.concat()), "{why}");

    let rows = both
        .concat()
        .replace("<the command of its tests in Python>", "make test");
    let (asked, told) = merged(&rows)?;
    assert_eq!(
        asked,
        "api: cargo test --workspace, api: make test, : cargo test --workspace"
    );
    let told = left(told);
    assert!(told.contains("the tests of `tests/page`"), "{told}");
    assert!(!told.contains("in place of"), "{told}");

    let none = [of_folder("api", ""), of_folder("tests/page", "")].concat();
    let (asked, told) = merged(&none)?;
    assert_eq!(asked, ": cargo test --workspace");
    assert_eq!(left(told), "");

    let shop = Shop::over(
        Desk::open()?.asking_every_test(&of_folder("api", ""))?,
        SHOP,
    )?;
    shop.pushes("api/go.mod", "module api\n")?;
    let cleared = shop.clears("team-lead", shop.reviewed()?)?;
    assert!(cleared.told().runs.is_empty());

    let (asked, told) = merged(&[of_folder(".", ""), of_folder("api", "")].concat())?;
    assert_eq!(asked, "");
    let told = left(told);
    assert!(told.contains("the tests of `tests/page`"), "{told}");

    let (asked, told) = merged(TESTED)?;
    assert_eq!(asked, "");
    assert_eq!(told.as_ref().map(|told| told.runs.len()), Some(0));
    let told = left(told);
    assert!(
        told.contains("in place of `cargo test --workspace` at the top")
            && told.contains("the tests of `tests/page`"),
        "{told}"
    );
    let (asked, told) = merged(&TESTED.replace("build/**", "**"))?;
    assert_eq!(asked, ": make test");
    let told = left(told);
    assert!(
        told.contains("in place of `cargo test --workspace` at the top and of `cargo test --workspace` in `api`"),
        "{told}"
    );
    Ok(())
}

/// Breaks: let the row of one language silence another in its folder; name one language alone; or print a row again that stands.
#[test]
fn a_row_speaks_of_the_language_that_its_command_runs() -> Outcome {
    let row = |run: &str| {
        format!(
            "\n[[gate.merge.tested]]\nrepo = \"this.computer/shop\"\nfolder = \"api\"\nrun = \"{run}\"\n"
        )
    };
    let shop = |rows: &str| -> Outcome<Shop> {
        let shop = Shop::over(Desk::open()?.asking_every_test(rows)?, SHOP)?;
        shop.pushes("api/Cargo.toml", "")?;
        shop.pushes("api/Cargo.lock", "")?;
        shop.pushes("api/go.mod", "module api\n")?;
        shop.pushes("api/pyproject.toml", "")?;
        Ok(shop)
    };
    let (cargo, go) = (row("cargo test --workspace"), row("go test ./..."));
    let of_python = row("<the command of its tests in Python>");

    let none = shop("")?;
    let why = none.refuses(none.reviewed()?)?;
    assert!(
        why.contains("`api/pyproject.toml` and `api/go.mod`"),
        "{why}"
    );
    let of_go = row("<the command of its tests in Go>");
    let every = [cargo.as_str(), &of_python, &of_go].concat();
    assert!(why.contains(&every), "{why}");

    let one = shop(&go)?;
    let why = one.refuses(one.reviewed()?)?;
    assert!(why.contains("the tests of `api/pyproject.toml`."), "{why}");
    assert!(why.contains(&[cargo, of_python].concat()), "{why}");

    let mut both = shop(&[go, row("pytest")].concat())?;
    let change = both.reviewed()?;
    let own = both.git(&["rev-parse", "brakes^{tree}"]);
    both.asks.run = Some((own, LastTest::Passed(7)));
    both.clears("team-lead", change)?;
    let asked: Vec<String> = both
        .asks
        .asked
        .take()
        .into_iter()
        .map(|(_, command)| command)
        .collect();
    assert_eq!(asked, ["go test ./...", "pytest", "cargo test --workspace"]);
    Ok(())
}

/// Breaks: ask a named row for nothing at a request; take a run that failed; tell a member to run a stranger's code; or call
/// a commit tested of which no row asks a run.
#[test]
fn a_head_stands_by_the_runs_that_its_files_ask_for() -> Outcome {
    let mut shop = Shop::over(Desk::open()?.with_merge_table(TESTED)?, SHOP)?;
    shop.pushes("build/app.txt", "wide\n")?;
    let (base, head) = (shop.main(), shop.head().parse()?);
    let clone = Checkout::at(shop.folder());
    let desk = Desk::open()?.with_merge_table(TESTED)?;
    let table = &desk.co("manager").config.approvals.merge;
    let stands = |shop: &Shop, paths: &[&str], fork| {
        let untested = Untested {
            repo: &shop.place.repo,
            base: &base,
            head: &head,
            paths,
            clone: &clone,
            task: Some("T-0001"),
            fork,
        };
        untested.stands(table, &shop.asks)
    };
    let built = ["build/app.txt"];
    let Tested::Owed(why) = stands(&shop, &built, false)? else {
        panic!("no run ended on its files")
    };
    assert!(why.contains("ask for a run of `make test`"), "{why}");
    assert!(why.contains("`co run add --task T-0001 "), "{why}");
    let Tested::Owed(why) = stands(&shop, &built, true)? else {
        panic!("no run ended on a stranger's files")
    };
    assert!(!why.contains("co run add"), "{why}");
    assert!(why.contains("the team lead of its task decides"), "{why}");
    assert!(matches!(
        stands(&shop, &["brakes.txt"], false)?,
        Tested::NotAsked(_)
    ));

    let tree = shop.git(&["rev-parse", "brakes^{tree}"]);
    for (last, is_tested) in [
        (LastTest::Failed(7), false),
        (LastTest::Unknown(7), false),
        (LastTest::Passed(7), true),
    ] {
        shop.asks.run = Some((tree.clone(), last));
        let stands = stands(&shop, &built, false)?;
        assert_eq!(
            stands
                == Tested::Passed {
                    runs: vec![7],
                    left: None
                },
            is_tested,
            "{stands}"
        );
    }
    Ok(())
}

/// Breaks: merge a project whose tests nobody knows; leave the row out of a refusal; ask for more than the row of a project
/// says; or keep a change of the company's own settings, which their check tries.
#[test]
fn a_project_whose_tests_nobody_knows_names_them_in_a_row() -> Outcome {
    let shop = Shop::over(Desk::open()?.asking_every_test("")?, SHOP)?;
    let change = shop.reviewed()?;
    let why = shop.refuses(change)?;
    assert!(
        why.contains("co knows no command that runs the tests of this.computer/shop"),
        "{why}"
    );
    assert!(why.contains("`repo = \"this.computer/shop\"`"), "{why}");
    shop.pushes("package.json", "{")?;
    let why = shop.refuses(shop.reviewed()?)?;
    assert!(why.contains("package.json does not read"), "{why}");
    assert!(why.contains("`repo = \"this.computer/shop\"`"), "{why}");

    let shop = Shop::over(Desk::open()?.asking_every_test(TESTED)?, SHOP)?;
    shop.pushes("Cargo.toml", "")?;
    let change = shop.reviewed()?;
    shop.merges("team-lead", change)?;

    let own = Shop::over(Desk::open()?.asking_every_test("")?, &REPOSITORY)?;
    let change = own.reviewed()?;
    own.merges("team-lead", change)?;
    Ok(())
}

/// Breaks: leave the merge table's paths of the owner to the company; or hear no approve that lifts one.
#[test]
fn a_path_that_the_table_leaves_to_the_owner_stops_the_merge() -> Outcome {
    let asked = "[[gate.merge.asked]]\nrepos = [\"this.computer/shop\"]\nglobs = [\"brakes.txt\"]\nrole = \"security-auditor\"\ncheck = \"not-critical\"\n";
    let shop = Shop::over(Desk::open()?.with_merge_table(asked)?, SHOP)?;
    let change = shop.reviewed()?;
    let why = shop.refuses(change)?;
    assert!(why.contains("brakes.txt: it is"), "{why}");
    let lifts = Verdict {
        subject: Subject::Change(change).into(),
        sha: Some(shop.head().parse()?),
        checks: vec!["not-critical".to_owned()],
        ..verdict_of("security-auditor", Decision::Approve)
    };
    shop.desk.write_as("security-auditor", lifts)?;
    shop.merges("team-lead", change)?;
    Ok(())
}

/// Break: let whoever owns the merge gate merge what a manager is to judge.
#[test]
fn a_path_that_the_table_leaves_to_a_manager_is_merged_by_the_manager() -> Outcome {
    let desk = Desk::open()?.judged_by_a_manager("this.computer/shop")?;
    let shop = Shop::over(desk, SHOP)?;
    let change = shop.reviewed()?;
    let why = shop.refuses(change)?;
    assert!(why.contains("a manager merges it"), "{why}");
    shop.merges("manager", change)?;
    assert_eq!(shop.main(), shop.head());
    Ok(())
}

/// Breaks: ask nothing of the company's own settings; or ask it of another repository's change.
#[test]
fn a_fault_of_the_company_s_settings_stops_its_own_change_alone() -> Outcome {
    let fault = Files::Faulty("routing.toml does not read".to_owned());
    let desk = Desk::open()?.asking_no_run()?;
    let mut own = Shop::over(desk, &REPOSITORY)?;
    own.asks.settings = fault.clone();
    let change = own.reviewed()?;
    let why = own.refuses(change)?;
    assert!(why.contains("routing.toml does not read"), "{why}");
    own.asks.settings = Files::Clean("it passes".to_owned());
    own.merges("team-lead", change)?;

    let mut shop = Shop::open()?;
    shop.asks.settings = fault;
    let change = shop.reviewed()?;
    shop.merges("team-lead", change)?;
    Ok(())
}

/// Breaks: merge a place that a lint refuses, also where the main branch holds it already; or merge before the lints looked.
#[test]
fn a_change_merges_once_the_lints_let_it() -> Outcome {
    let shop = Shop::open()?;
    let change = shop.reviewed()?;
    let refuses = |gap: &Gap| {
        shop.desk.lints.0.replace(Some(gap.clone()));
        shop.refuses(change)
    };
    let find = Gap::Author("fn next belongs on Row".to_owned());
    for gap in [&find, &Gap::NotYet("the lints have not looked".to_owned())] {
        let why = refuses(gap)?;
        assert!(why.contains(gap.why()), "{why}");
    }
    shop.git(&["merge", "-q", "--ff-only", "brakes"]);
    let why = refuses(&find)?;
    assert!(why.contains(find.why()), "{why}");
    shop.desk.lints.0.take();
    shop.merges("team-lead", change)?;
    Ok(())
}

/// Breaks: take the pass of a change's files from another than its team lead, or for a change that is merged; or keep the
/// change from its merge after it.
#[test]
fn a_file_that_the_team_lead_lets_pass_holds_no_change() -> Outcome {
    let shop = Shop::open()?;
    let change = shop.reviewed()?;
    let gap = Gap::Tool("no such crate".to_owned());
    shop.desk.lints.0.replace(Some(gap));
    let why = shop.refuses(change)?;
    assert!(why.contains("`co pr pass C-0001 --file"), "{why}");

    let lints = ["free-function".to_owned()].into();
    let unread = UnreadFiles([("a.rs".to_owned(), lints)].into());
    let pass = LintsPass {
        change: change.into(),
        sha: None,
        files: vec!["a.rs".to_owned()],
        because: "the crate comes tomorrow".to_owned(),
    };
    let passes = |key: &str| shop.desk.co(key).pass_lints(&pass, &unread);
    assert!(passes("developer").is_err());
    shop.refuses(change)?;
    assert_eq!(passes("team-lead")?, unread);
    shop.merges("team-lead", change)?;
    let why = passes("team-lead").refused();
    assert!(why.contains("C-0001 is no open change"), "{why}");
    Ok(())
}

/// Breaks: merge over the owner's stop of all work.
#[test]
fn a_stop_of_all_work_holds_the_merge() -> Outcome {
    let shop = Shop::open()?;
    let change = shop.reviewed()?;
    shop.desk.staff(Change::Held {
        at: "2026-12-17T10:00:00+00:00".parse()?,
        entry: "P-1".to_owned(),
        words: "stop".to_owned(),
        except: Default::default(),
    })?;
    let why = shop.refuses(change)?;
    assert!(why.contains("all work is"), "{why}");
    Ok(())
}

/// Breaks: ask who may merge first, and a change that is merged hears that it is not.
#[test]
fn a_merged_change_says_so_under_a_stop_of_all_work() -> Outcome {
    let shop = Shop::open()?;
    let change = shop.reviewed()?;
    shop.merges("team-lead", change)?;
    shop.desk.staff(Change::Held {
        at: "2026-12-17T10:00:00+00:00".parse()?,
        entry: "P-1".to_owned(),
        words: "stop".to_owned(),
        except: Default::default(),
    })?;
    let why = shop.merges("team-lead", change).refused();
    assert!(why.ends_with("is merged."), "{why}");
    Ok(())
}

/// Breaks: merge in a repository that a server holds.
#[test]
fn a_change_of_a_repository_elsewhere_is_told_where_it_merges() -> Outcome {
    let mut shop = Shop::open()?;
    let change = shop.reviewed()?;
    shop.place.repo = "this.computer/till".parse()?;
    let why = shop.refuses(change)?;
    assert!(why.contains("co init --project"), "{why}");
    Ok(())
}

/// `brakes` holds the branch `below` and takes back what that did to `shop.txt`. Once `master` holds `below` too, the merge
/// changes a file that the difference its reviewers read leaves out. Breaks: judge the files from the commit that the
/// change was opened from, wherever the main branch stands.
#[test]
fn a_file_changed_back_after_the_main_branch_changed_it_is_read_first() -> Outcome {
    let mut shop = Shop::open()?;
    shop.desk = shop.desk.audited("shop.txt")?;
    shop.git(&["switch", "-q", "-c", "below"]);
    shop.commits("shop.txt", "closed\n")?;
    shop.git(&["switch", "-q", "brakes"]);
    shop.git(&["merge", "-q", "--no-edit", "below"]);
    shop.commits("shop.txt", "open\n")?;
    shop.git(&["switch", "-q", "master"]);
    let change = shop.reviewed()?;
    shop.git(&["merge", "-q", "--ff-only", "below"]);
    let why = shop.refuses(change)?;
    assert!(why.contains("its reviewers read it from"), "{why}");

    assert_eq!(shop.opens()?, change);
    shop.approves(change)?;
    let why = shop.refuses(change)?;
    assert!(why.contains("the approve of security-auditor"), "{why}");
    let auditor = ("security-auditor", "security-auditor");
    shop.judges(auditor, change, Decision::Approve)?;
    shop.merges("team-lead", change)?;
    assert_eq!(shop.main(), shop.head());
    Ok(())
}

/// Whoever read the change whole is asked again once `master` took in a part of it. Breaks: show what changed since that
/// read: the head is the same, so it is nothing.
#[test]
fn a_reviewer_who_is_asked_again_is_shown_what_the_new_base_adds() -> Outcome {
    let shop = Shop::open()?;
    let older = shop.main();
    shop.commits("shop.txt", "closed\n")?;
    shop.brakes_follow();
    shop.pushes("shop.txt", "open\n")?;
    let change = shop.opens_from("developer", &older)?;
    let read = Verdict {
        subject: Subject::Change(change).into(),
        sha: Some(shop.head().parse()?),
        base_sha: Some(older.parse()?),
        read: Some(Scope::Whole),
        ..verdict_of("developer", Decision::Approve)
    };
    shop.desk.write_as("peer", read)?;
    assert_eq!(shop.opens()?, change);
    let task = shop.desk.store().load(&shop.desk.task)?;
    let opened = task.unshown(&Subject::Change(change)).ok_or("no change")?;
    let (shown, clone) = (diff::Change::from(opened), Checkout::at(shop.folder()));
    let since = shop.desk.co("peer").diff(&DiffAsk {
        change: &shown,
        clone: &clone,
        whole: &Whole::of(&shown, &clone)?,
        since: true,
        on_behalf: None,
    })?;
    assert!(since.diff.contains("+++ b/shop.txt"), "{since}");
    Ok(())
}

/// Breaks: read git's list of files with its quotes, and no glob holds the name.
#[test]
fn a_file_whose_name_git_quotes_needs_its_reviewer_too() -> Outcome {
    let mut shop = Shop::open()?;
    shop.desk = shop.desk.audited("guard/**")?;
    shop.pushes("guard/a\"b.txt", "wide\n")?;
    let change = shop.reviewed()?;
    let why = shop.refuses(change)?;
    assert!(why.contains("the approve of security-auditor"), "{why}");
    Ok(())
}

/// Breaks: count an approve given on the difference from another commit, since the head is the same.
#[test]
fn a_change_opened_from_another_commit_waits_for_its_reviews_again() -> Outcome {
    let shop = Shop::open()?;
    let older = shop.main();
    shop.commits("shop.txt", "closed\n")?;
    shop.brakes_follow();
    let change = shop.opens_from("developer", &older)?;
    shop.approves(change)?;
    let why = shop.refuses(change)?;
    assert!(why.contains("its reviewers read it from"), "{why}");

    assert_eq!(shop.opens()?, change);
    let why = shop.refuses(change)?;
    assert!(why.contains("it needs the approve of"), "{why}");
    shop.approves(change)?;
    // The same commit once more asks nobody again.
    assert_eq!(shop.opens()?, change);
    shop.merges("team-lead", change)?;
    Ok(())
}

/// Breaks: let the manager's own approve go missing for whoever merges; or ask the manager for it beside the merge.
#[test]
fn a_file_that_the_manager_reads_is_merged_by_the_manager() -> Outcome {
    let mut shop = Shop::open()?;
    shop.desk = shop.desk.read_by(MANAGER, "brakes.txt")?;
    let change = shop.reviewed()?;
    let why = shop.refuses(change)?;
    assert!(why.contains("the approve of manager"), "{why}");
    shop.merges("manager", change)?;
    assert_eq!(shop.main(), shop.head());
    Ok(())
}

/// Breaks: hold every change while any row goes on; or merge one of a row that the stop holds.
#[test]
fn a_stop_that_lets_a_row_go_on_holds_the_changes_of_the_others() -> Outcome {
    let shop = Shop::open()?;
    let change = shop.reviewed()?;
    let of_row = PrRow {
        url: change.into(),
        row: "Lock".to_owned(),
        beside: Vec::new(),
    };
    shop.desk.write_as("local_developer", of_row)?;
    let stops = |row: &str| {
        shop.desk.staff(Change::Held {
            at: "2026-12-17T10:00:00+00:00".parse()?,
            entry: "P-1".to_owned(),
            words: "stop".to_owned(),
            except: [format!("{}/{row}", shop.desk.task)].into(),
        })
    };
    stops("Door")?;
    let why = shop.refuses(change)?;
    assert!(why.contains("all work is"), "{why}");
    stops("Lock")?;
    shop.merges("team-lead", change)?;
    Ok(())
}

/// Breaks: move the main branch wherever it stands by then.
#[test]
fn a_main_branch_that_moves_after_the_checks_stays_where_it_went() -> Outcome {
    let shop = Shop::open()?;
    let change = shop.reviewed()?;
    let cleared = shop.clears("team-lead", change)?;
    shop.commits("other.txt", "other\n")?;
    let moved = shop.main();
    shop.git(&["switch", "-q", "brakes"]);
    cleared.moves().expect_err("the main branch moved on");
    assert_eq!(shop.main(), moved);
    Ok(())
}

/// Breaks: start the filter; lay the file as the filter stored it; or tell nobody the way in.
#[test]
fn a_file_that_a_filter_makes_is_merged_by_hand_and_then_recorded() -> Outcome {
    let shop = Shop::open()?;
    let change = shop.reviewed()?;
    let ran = shop.filters("brakes.txt")?;
    let why = shop.refuses(change)?;
    let by_hand = format!("`git merge --ff-only {}`", shop.head());
    assert!(
        why.contains("brakes.txt goes through the filter `scale`")
            && why.contains(&by_hand),
        "{why}"
    );
    assert!(!ran.exists());
    shop.git(&["merge", "-q", "--ff-only", &shop.head()]);
    shop.merges("team-lead", change)?;
    assert_eq!(shop.end_of(change)?, Some(PrState::Merged));
    Ok(())
}

/// Git LFS names its files in the `.gitattributes` that the project commits. Break: ask for the attributes of no commit.
#[test]
fn a_filter_that_the_project_commits_is_found() -> Outcome {
    let shop = Shop::open()?;
    shop.commits(".gitattributes", "brakes.txt filter=scale\n")?;
    shop.brakes_follow();
    let change = shop.reviewed()?;
    let why = shop.refuses(change)?;
    assert!(why.contains("goes through the filter `scale`"), "{why}");
    Ok(())
}

/// git looks at the text of each file with a new time. Breaks: leave the filters on for the files that stay as they are.
#[test]
fn no_filter_runs_for_a_file_that_the_change_leaves_alone() -> Outcome {
    let shop = Shop::open()?;
    let change = shop.reviewed()?;
    let ran = shop.filters("shop.txt")?;
    fs::write(shop.folder().join("shop.txt"), "open\n")?;
    shop.merges("team-lead", change)?;
    assert!(!ran.exists());
    Ok(())
}

/// Breaks: lay the files with the line ends of the commit, or take a file with the project's own for a changed one.
#[test]
fn the_files_of_the_checkout_keep_the_line_ends_of_the_project() -> Outcome {
    let shop = Shop::open()?;
    shop.pushes("shop.txt", "closed\n")?;
    let change = shop.reviewed()?;
    shop.git(&["config", "core.autocrlf", "true"]);
    let file = shop.folder().join("shop.txt");
    fs::remove_file(&file)?;
    shop.git(&["checkout", "-q", "--", "shop.txt"]);
    fs::write(&file, "open\r\n")?;
    shop.merges("team-lead", change)?;
    assert_eq!(fs::read_to_string(&file)?, "closed\r\n");
    Ok(())
}

/// `git replace` shows another commit in the place of one. Break: lay the files of that one.
#[test]
fn the_checkout_gets_the_files_of_the_commit_that_was_read() -> Outcome {
    let shop = Shop::open()?;
    let change = shop.reviewed()?;
    shop.git(&["switch", "-q", "-c", "other"]);
    let other = shop.commits("brakes.txt", "gone\n")?;
    shop.git(&["switch", "-q", "master"]);
    shop.git(&["replace", &shop.head(), &other]);
    shop.merges("team-lead", change)?;
    let laid = fs::read_to_string(shop.folder().join("brakes.txt"))?;
    assert_eq!(laid, "wide\n");
    Ok(())
}

/// Breaks: merge as the settings of the branch say, which leaves the main branch where it is.
#[test]
fn a_branch_whose_settings_squash_takes_the_very_commit() -> Outcome {
    let shop = Shop::open()?;
    let change = shop.reviewed()?;
    shop.git(&["config", "branch.master.mergeOptions", "--squash"]);
    shop.merges("team-lead", change)?;
    assert_eq!(shop.main(), shop.head());
    Ok(())
}

/// The folder that git lists on the main branch is a clone by now, with a `master` of its own. Breaks: take git's good end
/// for the move of the main branch.
#[test]
fn a_merge_that_ended_elsewhere_records_nothing() -> Outcome {
    let shop = Shop::open()?;
    let change = shop.reviewed()?;
    shop.git(&["switch", "-q", "brakes"]);
    shop.git(&["worktree", "add", "-q", "../beside", "master"]);
    fs::remove_dir_all(shop.clones.dir().join("beside"))?;
    git(
        shop.clones.dir(),
        &["clone", "-q", "-b", "master", "shop", "beside"],
    );
    let why = shop.refuses(change)?;
    assert!(why.contains("git ended well"), "{why}");
    Ok(())
}
