//! The check of the roles' pin: what it tells of one that trails its branch, and what of one it can't compare.

use std::{
    fs,
    sync::Arc,
};

use co_core::{
    Build,
    Env,
    Home,
    MANAGER,
    System,
};
use co_fixtures::{
    github::FakeGitHub,
    roles::{
        ORG,
        REVIEWER,
        ROLES,
    },
};
use co_messages::messages::record::Wake;
use co_store::store::ReadStore;
use co_watch::{
    checks::{
        Check,
        Checks,
        ChecksTold,
        OwnChecks,
        OwnCosts,
        TestsOf,
    },
    duty::{
        Duty as _,
        Tell,
    },
};

use crate::duties::store_id;

/// The repository and the commit that [`ROLES`] pins.
const REPO: &str = "ada/personality";
const PIN: &str = "cccccccccccccccccccccccccccccccccccccccc";
const ROW: &str = "[[check]]\nname = \"pin\"\nrole_pin = { branch = \"main\", mend = \"Ask the cook.\" }\nevery = \"1d\"\nto = \"manager\"\n";

/// What a look tells, and why it failed, over a repository whose `main` has `ahead` commits that the pin lacks; none
/// where GitHub does not answer.
fn look(ahead: Option<u64>) -> (Vec<Tell>, Option<String>) {
    let root = tempfile::tempdir().expect("a checkout");
    for folder in ["build", "docs"] {
        fs::create_dir(root.path().join(folder)).expect("a folder");
    }
    let build = Build::at(root.path().join("build"));
    let files = [
        (Build::ROLES, format!("{ROLES}\n{REVIEWER}")),
        (Build::ORG, ORG.to_owned()),
        ("checks.toml", ROW.to_owned()),
    ];
    for (file, text) in files {
        fs::write(build.path().join(file), text).expect("the file");
    }
    let mut github = FakeGitHub::default();
    if let Some(ahead) = ahead {
        let of = (REPO.to_owned(), PIN.to_owned(), "main".to_owned());
        github.aheads.insert(of, ahead);
    }
    let own = OwnChecks {
        tests: TestsOf {
            home: Home::at("/nowhere"),
            store: Arc::new(ReadStore::folder("/nowhere")),
            labels: Box::new(|| Ok(None)),
        },
        costs: Box::new(OwnCosts::of(&Home::at("/nowhere"), &store_id('0'))),
        github: Arc::new(github),
    };
    let checks = Check::all(&build).expect("the check");
    let mut duty = Checks::new(
        checks,
        root.path().to_owned(),
        System::default(),
        Env::current(),
        own,
    );
    let noon = "2026-12-08T12:00:00Z".parse().expect("a time");
    let told = duty.pass(&mut ChecksTold::default(), noon).expect("a pass");
    (told, duty.tried()[0].failed.clone())
}

/// Break: tell of 0 commits, and the manager hears each day of a pin that stands right.
#[test]
fn a_pin_that_trails_is_told_with_its_commits_and_one_that_does_not_is_not() {
    for ahead in [0, 1, 12] {
        let (told, failed) = look(Some(ahead));

        assert_eq!(failed, None);
        let text = format!(
            "main of {REPO} is ahead of our pin by {ahead} commit(s): \
             https://github.com/{REPO}/compare/{PIN}...main. Ask the cook."
        );
        let wanted = (ahead > 0).then(|| Tell::notice(MANAGER, text, Wake::Now));
        assert_eq!(told, Vec::from_iter(wanted));
    }
}

/// Break: take no answer for no commits, and nobody learns that the pin is not looked at.
#[test]
fn a_github_that_does_not_answer_fails_the_look() {
    let (told, failed) = look(None);

    assert!(told.is_empty(), "{told:?}");
    let why = failed.expect("a failed look");
    assert!(why.contains("Not Found"), "{why}");
}
