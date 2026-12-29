//! The commands that run every test of a repository, told from the files of a commit.

use co_callers::{
    Files,
    FoundTests,
    OwnTests,
    OwnTestsError,
};
use co_core::{
    Sha,
    System,
};
use co_fixtures::github::Repo as _;
use tempfile::TempDir;

use crate::code::write;

/// The commands of a commit that holds `files`, each with the folder it starts in.
fn told(files: &[(&str, &str)]) -> Result<Vec<(String, String)>, OwnTestsError> {
    let own = found(files)?.own.into_iter();
    Ok(own
        .map(|OwnTests { folder, command }| (folder, command))
        .collect())
}

/// The projects of such a commit.
fn found(files: &[(&str, &str)]) -> Result<FoundTests, OwnTestsError> {
    let folder = TempDir::new().expect("a folder");
    folder.path().init("trunk");
    for (file, text) in files {
        write(folder.path(), file, text);
    }
    let commit = folder.path().commit_all("a change");
    // What the checkout holds beside the commit counts for nothing.
    write(folder.path(), "foundry.toml", "");
    OwnTests::of(&Files {
        clone: folder.path(),
        commit: &commit.parse().expect("a commit"),
        runner: &System::default(),
    })
}

/// Breaks: leave out a test that is new, or whose text differs; or name one that moved, that is gone, or that is none.
#[test]
fn a_commit_names_the_tests_that_it_brought_or_edited() {
    let folder = TempDir::new().expect("a folder");
    folder.path().init("trunk");
    let commit = |files: &[(&str, &str)]| -> Sha {
        for (file, text) in files {
            write(folder.path(), file, text);
        }
        let commit = folder.path().commit_all("a change");
        commit.parse().expect("a commit")
    };
    let from = commit(&[(
        "tests/shop.rs",
        "#[test]\nfn it_opens() {}\n\n#[test]\nfn it_shuts() {}\n\n#[test]\nfn it_goes() {}\n\nfn helps() {}\n",
    )]);
    let to = commit(&[
        (
            "tests/shop.rs",
            "// It moves them.\n#[test]\nfn it_opens() {}\n\n#[test]\nfn it_shuts() {\n    helps();\n}\n\nfn helps() {\n    drop(1);\n}\n",
        ),
        (
            "tests/new.rs",
            "mod deep {\n    #[test]\n    fn it_sells() {}\n}\n",
        ),
        ("tests/odd.rs", "#[test] fn {"),
    ]);
    let files = Files {
        clone: folder.path(),
        commit: &to,
        runner: &System::default(),
    };
    let tests = files.tests_since(&from).expect("the tests");
    assert_eq!(
        tests.into_iter().collect::<Vec<_>>(),
        ["it_sells", "it_shuts"]
    );
}

const TESTED: &str = r#"{"scripts":{"test":"vitest run"}}"#;

/// Breaks: know one kind of project alone; name no folder; take a library's project, or the files of a test, for one of the
/// repository; or pass over its own package in a folder `lib`.
#[test]
fn each_project_of_a_commit_names_its_command_and_folder() {
    let own = told(&[
        ("Cargo.toml", ""),
        ("Cargo.lock", ""),
        ("crates/shop/Cargo.toml", ""),
        ("crates/shop/tests/old/Cargo.toml", ""),
        ("crates/shop/tests/old/Cargo.lock", ""),
        ("contracts/foundry.toml", ""),
        ("contracts/lib/std/foundry.toml", ""),
        ("contracts/lib/std/package.json", TESTED),
        ("contracts/lib/std/tool/Cargo.toml", ""),
        ("contracts/lib/std/tool/Cargo.lock", ""),
        ("market/hardhat.config.ts", ""),
        ("market/contracts/Shop.sol", ""),
        ("vendor/bytes/Cargo.toml", ""),
        ("vendor/bytes/Cargo.lock", ""),
        ("web/lib/parts/package.json", TESTED),
        ("page/package.json", TESTED),
        ("page/node_modules/vite/package.json", TESTED),
    ]);
    let own = own.expect("the commands");
    let own: Vec<(&str, &str)> = own
        .iter()
        .map(|(folder, command)| (folder.as_str(), command.as_str()))
        .collect();
    assert_eq!(
        own,
        [
            ("", "cargo test --workspace"),
            ("contracts/", "forge test"),
            ("page/", "npm test"),
            ("web/lib/parts/", "npm test"),
        ]
    );
}

/// Breaks: start each package's tests with npm; look for the lock file in the package's own folder alone; or ask for the
/// tests of a package below one that has its own.
#[test]
fn the_nearest_lock_file_names_what_starts_a_package_s_tests() {
    for (lock, command) in [
        ("pnpm-lock.yaml", "pnpm test"),
        ("yarn.lock", "yarn test"),
        ("bun.lock", "bun run test"),
        ("bun.lockb", "bun run test"),
        ("package-lock.json", "npm test"),
    ] {
        let own = told(&[
            (lock, ""),
            ("package.json", "{}"),
            ("web/app/package.json", TESTED),
            ("web/app/part/package.json", TESTED),
        ]);
        assert_eq!(
            own.expect("the commands"),
            [("web/app/".to_owned(), command.to_owned())]
        );
    }
}

/// Breaks: take npm's placeholder or an empty script for tests; or pass over a package that does not read.
#[test]
fn a_package_without_tests_names_no_command_and_a_broken_one_is_refused() {
    for script in [
        r#"{"scripts":{"test":"echo \"Error: no test specified\" && exit 1"}}"#,
        r#"{"scripts":{"test":" "}}"#,
        r#"{"scripts":{"build":"vite"}}"#,
        "{}",
    ] {
        let own = told(&[("package.json", script), ("README.md", "a shop")]);
        assert_eq!(own.expect("the commands"), []);
    }
    let broken = told(&[("web/package.json", "{")]).expect_err("it does not read");
    assert!(
        broken
            .to_string()
            .starts_with("web/package.json does not read"),
        "{broken}"
    );
}

/// Breaks: pass over a project in a language without a known command; pass over one below a folder of tests; name a
/// member of a workspace, an installed package or a library of contracts; name a project below one of
/// its language; or let one at the top hide another language below it.
#[test]
fn a_project_that_no_command_tests_is_named_by_its_folder() {
    let told = found(&[
        ("Cargo.toml", ""),
        ("Cargo.lock", ""),
        ("crates/shop/tests/help/Cargo.toml", ""),
        ("crates/shop/tests/old/Cargo.toml", ""),
        ("crates/shop/tests/old/Cargo.lock", ""),
        ("go.mod", "module shop"),
        ("relay/plugins/setup.py", ""),
        ("relay/pyproject.toml", ""),
        ("tests/page/package.json", TESTED),
        ("tests/page/part/package.json", TESTED),
        ("web/node_modules/tests/package.json", TESTED),
        ("contracts/foundry.toml", ""),
        ("contracts/lib/std/test/package.json", TESTED),
    ])
    .expect("the projects");
    let unknown: Vec<(&str, &str)> = told
        .unknown
        .iter()
        .map(|(folder, file)| (folder.as_str(), file.as_str()))
        .collect();
    assert_eq!(unknown, [("", "go.mod"), ("relay/", "pyproject.toml")]);
    let beside: Vec<&str> = told.beside.iter().map(String::as_str).collect();
    assert_eq!(beside, ["crates/shop/tests/old/", "tests/page/"]);
}

/// Breaks: ask for the tests of what only names packages of Python; pass over one whose tests stand below it, or beside a file
/// that describes the project; take an installed package's test for its own; or name one that is part of a project above it.
#[test]
fn a_list_of_python_packages_is_a_project_where_a_python_test_stands() {
    let told = found(&[
        ("docs/conf.py", ""),
        ("docs/node_modules/kit/test_kit.py", ""),
        ("docs/requirements.txt", "sphinx"),
        ("relay/requirements.txt", ""),
        ("relay/tests/test_relay.py", ""),
        ("sign/requirements.txt", ""),
        ("sign/wheel_test.py", ""),
        ("site/pyproject.toml", ""),
        ("site/docs/requirements.txt", ""),
        ("site/requirements.txt", ""),
        ("tests/test_all.py", ""),
    ])
    .expect("the projects");
    let unknown = [
        ("relay/", "requirements.txt"),
        ("sign/", "requirements.txt"),
        ("site/", "pyproject.toml"),
    ];
    let unknown = unknown.map(|(folder, file)| (folder.to_owned(), file.to_owned()));
    assert_eq!(told.unknown, unknown.into());
    assert_eq!(told.untested, ["docs/requirements.txt".to_owned()].into());
}
