//! Who does each kind of act, as acts.toml says it, and what it can't say.

use std::{
    env,
    fs,
    num::NonZeroU32,
    path::{
        Path,
        PathBuf,
    },
};

use co_core::{
    Account,
    Acts,
    ActsError,
    Build,
    Doer,
    Kind,
    NoDoer,
    ProgramFile,
    ProgramSetup,
    Repo,
};
use tempfile::TempDir;

const KINDS: [Kind; 4] = [Kind::Merge, Kind::Approve, Kind::Apply, Kind::Release];

fn repo(name: &str) -> Repo {
    name.parse().expect("a repository")
}

/// The tables `text` says, for a company with an App or without one.
fn read(text: &str, app: bool) -> Result<Acts, ActsError> {
    let folder = TempDir::new().expect("a folder");
    fs::write(folder.path().join("acts.toml"), text).expect("the file");
    Acts::read(folder.path(), app)
}

/// Why the one doer `text` names is refused, for a company with an App or without one.
fn refused(text: &str, app: bool) -> NoDoer {
    match read(text, app) {
        Err(ActsError::Doer { source, .. }) => source,
        read => panic!("{text}: {read:?}"),
    }
}

/// Break: take a folder that is found from wherever a program starts.
#[test]
fn a_program_s_folders_are_whole_paths() {
    let setup = |text: &str| {
        read(&format!("[program]\n{text}"), true).map(|acts| acts.program().clone())
    };
    let own = setup("path = [\"/opt/tools\"]\nseconds = 600").expect("the tables");
    assert_eq!(own.seconds.map(NonZeroU32::get), Some(600));
    assert_eq!(
        own.path.expect("folders")[0].as_ref(),
        Path::new("/opt/tools")
    );
    assert_eq!(setup("").expect("the tables"), ProgramSetup::default());
    for text in [
        "path = [\"tools\"]",
        "path = [\"~/tools\"]",
        "path = [\"/opt/tools:/tmp\"]",
        "seconds = 0",
        "minutes = 2",
    ] {
        assert!(setup(text).is_err(), "{text}");
    }
}

/// Who does each act.
trait Doers {
    /// Each doer in `repo`: the four kinds of a member, then of a press, then comment and push.
    fn doers(&self, repo: &Repo) -> Vec<String>;
}

impl Doers for Acts {
    fn doers(&self, repo: &Repo) -> Vec<String> {
        let members = KINDS.map(|kind| self.of_member(kind, repo).to_string());
        let press = KINDS.map(|kind| self.of_press(kind, repo).to_string());
        let logins = [self.comment(repo), self.push(repo)]
            .map(|account| Doer::Account(account).to_string());
        [&members[..], &press[..], &logins[..]].concat()
    }
}

/// Break: let a member merge as the App where nobody says so, or a press go as it.
#[test]
fn without_the_file_each_act_goes_as_it_always_did() {
    let folder = TempDir::new().expect("a folder");
    let site = repo("acme/site");
    let with_app = [
        "owner", "app", "app", "app", "owner", "owner", "owner", "owner", "app", "app",
    ];
    for folder in [folder.path().to_owned(), folder.path().join("none")] {
        assert_eq!(
            Acts::read(&folder, true).expect("no file").doers(&site),
            with_app
        );
        assert_eq!(
            Acts::read(&folder, false).expect("no file").doers(&site),
            ["owner"; 10]
        );
    }
    assert_eq!(
        read("", true).expect("an empty file").doers(&site),
        with_app
    );
    let merge_alone = read("[act]\nmerge = \"app\"\n", true).expect("one kind");
    assert_eq!(
        merge_alone.of_member(Kind::Merge, &site),
        &Doer::Account(Account::App)
    );
    assert_eq!(merge_alone.doers(&site)[1..], with_app[1..]);
}

/// Break: take the list for a doer's table, or keep a name's case.
#[test]
fn a_company_names_where_co_alone_merges() {
    let none = read("", true).expect("an empty file");
    assert_eq!(none.only_co_merges(), []);
    let acts = read("[act]\nonly_co_merges = [\"Acme/Site\"]\n", true).expect("a list");
    assert_eq!(acts.only_co_merges(), [repo("acme/site")]);
    assert_eq!(
        acts.doers(&repo("acme/site")),
        none.doers(&repo("acme/site"))
    );
    assert!(read("[act]\nonly_co_merges = [\"site\"]\n", true).is_err());
}

/// Break: take the repositories where `co` alone merges for these.
#[test]
fn a_company_names_where_a_merge_brings_the_owner_s_approval() {
    let acts =
        read("[act]\nonly_co_merges = [\"acme/site\"]\n", true).expect("another list");
    assert_eq!(acts.approves_as_owner(), []);
    let acts =
        read("[act]\napproves_as_owner = [\"Acme/Site\"]\n", true).expect("a list");
    assert_eq!(acts.approves_as_owner(), [repo("acme/site")]);
    assert_eq!(acts.only_co_merges(), []);
    assert!(read("[act]\napprove = \"owner\"\n", true).is_err());
}

/// Break: keep a name's case.
#[test]
fn a_company_names_the_checks_that_pass_ahead_of_that_approval() {
    let acts =
        read("[act.passed_checks]\n\"Acme/Site\" = [\"Rust\"]\n", true).expect("a table");
    assert_eq!(acts.passed_checks(&repo("acme/site")), ["Rust"]);
    assert_eq!(acts.passed_checks(&repo("acme/shop")), [""; 0]);
    assert_eq!(acts.approves_as_owner(), []);
}

/// Break: read the `*` row before the repository's own.
#[test]
fn a_repository_has_its_own_doer() {
    let sample = Build::compiled().path().join("acts");
    let acts = Acts::read(&sample, true).expect("the sample reads");
    let roll = Doer::Program {
        file: "roll".to_owned().try_into().expect("a file's name"),
        login: Some("acme-roll".into()),
    };
    assert_eq!(acts.of_press(Kind::Apply, &repo("acme/infra")), &roll);
    assert_eq!(roll.to_string(), "program:roll as acme-roll");
    assert_eq!(
        acts.of_press(Kind::Apply, &repo("acme/site")),
        &Doer::Account(Account::Owner)
    );
    assert_eq!(
        acts.of_member(Kind::Release, &repo("ACME-labs/engine")),
        &Doer::Account(Account::Owner)
    );
    assert_eq!(
        acts.of_member(Kind::Release, &repo("acme/site")),
        &Doer::Account(Account::App)
    );
}

/// Break: take the defaults for a file that doesn't read, or drop a key nobody knows.
#[test]
fn a_file_with_something_unknown_names_nobody() {
    for text in [
        "[act",
        "[acts]\nmerge = \"owner\"\n",
        "[act]\nmerges = \"owner\"\n",
        "[act]\nmerge = 1\n",
        "[press]\ncomment = \"owner\"\n",
        "[press]\npush = \"owner\"\n",
    ] {
        let read = read(text, true);
        assert!(
            matches!(read, Err(ActsError::Unparsed { .. })),
            "{text}: {read:?}"
        );
    }
    let folder = TempDir::new().expect("a folder");
    fs::create_dir(folder.path().join("acts.toml"))
        .expect("a folder in the file's place");
    assert!(matches!(
        Acts::read(folder.path(), true),
        Err(ActsError::Unread { .. })
    ));
}

/// Break: give a repository without a row of its own no doer at the first act instead.
#[test]
fn a_table_by_repository_has_a_row_for_the_others() {
    for text in [
        "[act]\nmerge = { \"acme/site\" = \"owner\" }\n",
        "[act]\nmerge = { \"*\" = \"owner\", \"site\" = \"owner\" }\n",
    ] {
        let read = read(text, true);
        assert!(
            matches!(read, Err(ActsError::Repos { .. })),
            "{text}: {read:?}"
        );
    }
}

/// A member merges as the owner already. Break: refuse it for `*` alone.
#[test]
fn beside_an_app_no_member_approves_as_the_owner() {
    let every = "[act]\napprove = \"owner\"\n";
    let one = "[act]\napprove = { \"*\" = \"app\", \"acme/site\" = \"owner\" }\n";
    for text in [every, one] {
        assert!(matches!(refused(text, true), NoDoer::OwnApproval), "{text}");
    }
    read(every, false).expect("without an App there is one account");
}

/// Break: ask the checkout's folder alone, and a file removed there moves each act to the owner's account.
#[test]
fn an_app_is_there_where_either_folder_has_its_settings() {
    let [beside, build] = [(); 2].map(|()| TempDir::new().expect("a folder"));
    let has = || Acts::has_app(beside.path(), build.path()).expect("both read");
    assert!(!has());
    for folder in [&beside, &build] {
        let file = folder.path().join("app.toml");
        fs::write(&file, "").expect("the App's settings");
        assert!(has());
        fs::remove_file(file).expect("it goes");
    }
}

/// Break: take "app" for the owner's account.
#[test]
fn without_an_app_none_is_named() {
    for text in [
        "[act]\nmerge = \"app\"\n",
        "[act]\npush = \"app\"\n",
        "[press]\nmerge = \"app\"\n",
    ] {
        assert!(matches!(refused(text, false), NoDoer::NoApp), "{text}");
    }
}

/// Break: read a member's approval as a merge is read.
#[test]
fn a_program_stands_for_a_members_merge_and_no_other_call() {
    read("[act]\nmerge = \"program:roll\"\n", true).expect("a merge");
    for kind in ["approve", "apply", "release", "comment", "push"] {
        let text = format!("[act]\n{kind} = \"program:roll\"\n");
        assert!(matches!(refused(&text, true), NoDoer::Word(_)), "{kind}");
    }
    for kind in ["merge", "approve", "apply", "release"] {
        read(&format!("[press]\n{kind} = \"program:roll\"\n"), true).expect("a press");
    }
}

/// Break: join whatever follows `program:` to the folder.
#[test]
fn a_doer_is_an_account_or_a_file_of_the_folder() {
    let file = |doer: &str| refused(&format!("[press]\nmerge = {doer:?}\n"), true);
    for name in [
        "", ".", "..", "../roll", "/bin/sh", "sub/roll", "roll/", ".roll", "-roll",
        "ro\nll",
    ] {
        let doer = format!("program:{name}");
        assert!(matches!(file(&doer), NoDoer::File(_)), "{doer:?}");
    }
    for word in ["", "App", "apps", "manager", "program", "roll"] {
        assert!(matches!(file(word), NoDoer::Word(_)), "{word:?}");
    }
    for login in ["", "a b", "acme_roll", "a/b"] {
        let doer = format!("program:roll as {login}");
        assert!(matches!(file(&doer), NoDoer::Login(_)), "{doer:?}");
    }
    let name: ProgramFile = "roll".to_owned().try_into().expect("a file's name");
    assert_eq!(name.within(Path::new("/acts")), PathBuf::from("/acts/roll"));
}

/// This test's program has no such folder, though the checkout's tables stand in `build/acts`. Break: read the tables
/// from `build`.
#[test]
fn the_folder_is_the_one_beside_the_program() {
    assert_eq!(
        Acts::beside(Path::new("/bin/co-1a2b")),
        PathBuf::from("/bin/co-1a2b.acts")
    );
    let build = Build::compiled();
    let in_build =
        Acts::read(&build.path().join("acts"), true).expect("the sample reads");
    let installed = Acts::installed(&build).expect("no folder");
    assert!(!Acts::beside(&env::current_exe().expect("a path")).exists());
    let infra = repo("acme/infra");
    assert_ne!(
        in_build.of_press(Kind::Apply, &infra),
        installed.of_press(Kind::Apply, &infra)
    );
}
