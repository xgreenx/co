//! The contracts of a change, read in a clone of its repository.

use co_fixtures::github::APP_LOGIN;
use std::{
    fs,
    path::Path,
};

use co_core::{
    Build,
    Command,
    CommandRunner,
    Done,
    RunError,
    Sha,
    System,
};
use co_fixtures::{
    store::{
        git,
        repository,
    },
    tasks::REPO,
};
use co_github::github::login::OWNER_LOGIN;
use co_lints::{
    LintRules,
    Linted,
};
use co_watch::lints::{
    Contracts,
    LintAsk,
    NoClone,
};

/// Settings that let the empty file start which stands for a compiler, by its sha256.
const SOLC: &str = "[solc]\n\"0.8.33\" = [\"e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855\"]\n";
const FORGE: &str = r#"{"src":".","remappings":[],"solc":"0.8.33","evm_version":null}"#;
/// What solc prints of a file `End.sol` whose one function, on its second line, ends the contract.
const ENDS: &str = r#"{"sources":{"End.sol":{"id":0,"ast":{"nodeType":"SourceUnit","nodes":[{"nodeType":"ContractDefinition","id":1,"name":"End","src":"0:9:0","abstract":false,"contractKind":"contract","linearizedBaseContracts":[1],"nodes":[{"nodeType":"FunctionDefinition","id":2,"name":"end","src":"0:9:0","kind":"function","visibility":"external","parameters":{"parameters":[]},"body":{"statements":[{"nodeType":"ExpressionStatement","expression":{"nodeType":"FunctionCall","src":"4:5:0","kind":"functionCall","arguments":[],"expression":{"nodeType":"Identifier","name":"selfdestruct","typeDescriptions":{"typeIdentifier":"t_function_selfdestruct_nonpayable$_t_address_payable_$returns$__$"}}}}]}}]}]}}}}"#;

/// Starts git, and stands in for forge and solc.
struct Printed;

impl CommandRunner for Printed {
    fn run(&self, command: &Command<'_>) -> Result<Done, RunError> {
        let program = command.argv().first().expect("a program").clone();
        if program == "git" {
            return System::default().run(command);
        }
        let text = if program.ends_with("forge") {
            FORGE
        } else {
            ENDS
        };
        Ok(Done {
            program,
            code: Some(0),
            signal: None,
            stdout: text.into(),
            stderr: Vec::new(),
        })
    }
}

/// `text` committed as `file` in `clone`: the commit.
fn commit(clone: &Path, file: &str, text: &str) -> Sha {
    fs::write(clone.join(file), text).expect("a file");
    git(clone, &["add", file]);
    git(clone, &["commit", "-q", "-m", file]);
    let head = git(clone, &["rev-parse", "HEAD"]);
    head.trim().parse().expect("a commit")
}

/// Makes `clone` one of [`REPO`], whose default branch is at `main`, with the address that its commits here carry.
fn of_ours(clone: &Path, main: &Sha) {
    let url = format!("https://github.com/{REPO}.git");
    git(clone, &["config", "remote.origin.url", &url]);
    git(clone, &["config", "user.email", "t@t"]);
    let branch = "refs/remotes/origin/main";
    git(clone, &["update-ref", branch, main.as_str()]);
    git(clone, &["symbolic-ref", "refs/remotes/origin/HEAD", branch]);
}

/// Breaks: read the base as it is now, not where the change left it; read a change that touches no contract; say
/// nothing in a folder without the commits, or say it of a change without contracts; or read where the settings ask
/// nothing.
#[test]
fn the_contracts_of_a_change_are_read_in_a_clone_that_holds_it() {
    let folder = tempfile::tempdir().expect("a folder");
    let (home, clone) = (folder.path(), &folder.path().join("clone"));
    let compiler = home.join(".svm/0.8.33");
    fs::create_dir_all(&compiler).expect("a folder");
    fs::write(compiler.join("solc-0.8.33"), "").expect("a file");
    repository(clone);
    let start = commit(clone, "foundry.toml", "\n");
    of_ours(clone, &start);
    let head = commit(clone, "End.sol", "one\ntwo\nthree\n");
    let later = commit(clone, "notes.md", "a note\n");
    git(clone, &["checkout", "-q", "-b", "base", start.as_str()]);
    let base = commit(clone, "End.sol", "another\n");
    fs::create_dir(clone.join("below")).expect("a folder");

    let settings = |text: &str| {
        let build = tempfile::tempdir().expect("a folder");
        let text = format!("{text}{SOLC}");
        fs::write(build.path().join("lints.toml"), text).expect("the settings");
        LintRules::of(&Build::at(build.path())).expect("they read")
    };
    let linted = |folder: &Path,
                  base: &Sha,
                  head: &Sha,
                  rules: &str|
     -> Result<Option<Linted>, NoClone> {
        let contracts = Contracts {
            folder,
            home,
            runner: &Printed,
        };
        let change = LintAsk {
            repo: REPO.parse().expect("a repository"),
            base: base.clone(),
            head: head.clone(),
            pr: None,
        };
        let given = contracts.given(&change, &settings(rules))?;
        Ok(given.map(|given| given.read.linted))
    };
    let below = clone.join("below");
    let nothing = |folder: &Path, base: &Sha, head: &Sha, rules: &str| {
        linted(folder, base, head, rules)
            .expect("a clone that holds it")
            .is_none()
    };
    let read = linted(&below, &base, &head, "").expect("a clone that holds it");
    let read = read.expect("they are read");
    let finds: Vec<String> = read.finds.iter().map(ToString::to_string).collect();
    assert_eq!(finds, ["End.sol:2: selfdestruct ends the contract"]);
    assert_eq!((read.read.len(), read.unread.len()), (2, 0));

    assert!(nothing(&below, &head, &later, ""));
    assert!(nothing(&below, &base, &head, "asked = false\n"));
    assert!(nothing(home, &base, &head, "asked = false\n"));

    let elsewhere: Sha = "1".repeat(40).parse().expect("a commit");
    for (folder, base) in [(home, &base), (below.as_path(), &elsewhere)] {
        let away = || linted(folder, base, &head, "").expect_err("no clone holds it");
        let unread = |file: &str| away().linted(&[file.to_owned()]).unread;
        assert_eq!(
            unread("End.sol"),
            [
                "the contracts: this folder is in no clone that holds the change's commits: ask from one that does"
            ]
        );
        assert_eq!(unread("notes.md"), [""; 0]);
    }
}

/// Breaks: start a compiler where somebody else's commit is in the change, or in the base alone; pass over one that the
/// default branch holds; or start it in a clone that can't tell what that branch holds.
#[test]
fn no_compiler_starts_on_what_others_wrote_before_the_default_branch_holds_it() {
    let folder = tempfile::tempdir().expect("a folder");
    let (home, clone) = (folder.path(), &folder.path().join("clone"));
    let compiler = home.join(".svm/0.8.33");
    fs::create_dir_all(&compiler).expect("a folder");
    fs::write(compiler.join("solc-0.8.33"), "").expect("a file");
    repository(clone);
    let main = commit(clone, "foundry.toml", "\n");
    of_ours(clone, &main);
    let build = tempfile::tempdir().expect("a folder");
    fs::write(build.path().join("lints.toml"), SOLC).expect("the settings");
    let rules = LintRules::of(&Build::at(build.path())).expect("they read");
    // Why nothing was read; none where it was.
    let unread = |base: &Sha, head: &Sha| {
        let contracts = Contracts {
            folder: clone,
            home,
            runner: &Printed,
        };
        let change = LintAsk {
            repo: REPO.parse().expect("a repository"),
            base: base.clone(),
            head: head.clone(),
            pr: None,
        };
        let given = contracts.given(&change, &rules);
        let given = given.expect("a clone that holds it");
        let linted = given.expect("it touches a contract").read.linted;
        assert_eq!(linted.read.is_empty(), !linted.unread.is_empty());
        linted.unread.into_iter().next()
    };
    let says = |why: Option<String>, words: &str| {
        let why = why.expect("it is not read");
        assert!(why.contains("no compiler reads them here"), "{why}");
        assert!(why.contains(words), "{why}");
    };

    let by_github = |login: &str| format!("1+{login}@users.noreply.github.com");
    for (mail, is_ours) in [
        (by_github("grace"), false),
        ("grace@example.com".to_owned(), false),
        ("t@t".to_owned(), true),
        (by_github(&OWNER_LOGIN), true),
        (by_github(APP_LOGIN), true),
    ] {
        git(clone, &["checkout", "-q", "--detach", main.as_str()]);
        fs::write(clone.join("End.sol"), "one\ntwo\nthree\n").expect("a file");
        git(clone, &["add", "End.sol"]);
        let author = format!("--author=Somebody <{mail}>");
        git(clone, &["commit", "-q", "-m", "a contract", &author]);
        let theirs = git(clone, &["rev-parse", "HEAD"]);
        let theirs: Sha = theirs.trim().parse().expect("a commit");
        let after = commit(clone, "End.sol", "one\ntwo\nfour\n");
        // In the change itself, then in what it goes into alone.
        for (base, head) in [(&main, &theirs), (&theirs, &after)] {
            let why = unread(base, head);
            assert_eq!(why.is_none(), is_ours, "{mail}: {why:?}");
            if !is_ours {
                says(why, "a commit of somebody outside the company");
            }
        }
        of_ours(clone, &theirs);
        assert_eq!(unread(&theirs, &after), None, "{mail}");
        of_ours(clone, &main);
    }

    let ours = git(clone, &["rev-parse", "HEAD"]);
    let ours: Sha = ours.trim().parse().expect("a commit");
    assert_eq!(unread(&main, &ours), None);
    git(clone, &["symbolic-ref", "-d", "refs/remotes/origin/HEAD"]);
    says(unread(&main, &ours), "git remote set-head origin");
    let other = "https://github.com/grace/menu.git";
    git(clone, &["config", "remote.origin.url", other]);
    says(unread(&main, &ours), "is not the request's repository");
}
