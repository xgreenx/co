//! `recall.toml` and `projects.toml`, as the ledger reads them.

use co_fixtures::tasks::repositories;
use std::fs;

use co_core::Build;
use co_ledger::{
    Guide,
    ProjectName,
    Projects,
};

/// `recall.toml` lists a folder, whose Markdown files read by name, and a file; one that is not there takes only itself
/// from the search, and a company without the table has no guides. Break: read the folder's other files, or refuse.
#[test]
fn the_guides_read_a_folder_and_a_file() {
    let company = tempfile::tempdir().expect("a folder");
    let at = |path: &str| company.path().join(path);
    for folder in ["build", "docs"] {
        fs::create_dir(at(folder)).expect("a folder");
    }
    let build = Build::at(at("build"));
    assert_eq!(Guide::all(&build).expect("no recall.toml"), []);
    for (file, text) in [
        ("docs/shop.md", "# Shop\n"),
        ("docs/bikes.md", "# Bikes\n"),
        ("docs/price.csv", "1,2\n"),
        ("KEYS.md", "# Keys\n"),
        (
            "build/recall.toml",
            "guides = [\"docs\", \"GONE.md\", \"KEYS.md\"]\n",
        ),
    ] {
        fs::write(at(file), text).expect("a file");
    }
    let guides = Guide::all(&build).expect("recall.toml reads");
    let files: Vec<(&str, &str)> = guides
        .iter()
        .map(|one| (one.file.as_str(), one.text.as_str()))
        .collect();
    assert_eq!(
        files,
        [
            ("docs/bikes.md", "# Bikes\n"),
            ("docs/shop.md", "# Shop\n"),
            ("KEYS.md", "# Keys\n")
        ]
    );
}

/// A folder has one name however `recall.toml` spells it. Break: join the spelling as it stands.
#[test]
fn a_guide_is_named_by_its_plain_path() {
    let company = tempfile::tempdir().expect("a folder");
    let at = |path: &str| company.path().join(path);
    for folder in ["build", "docs"] {
        fs::create_dir(at(folder)).expect("a folder");
    }
    fs::write(at("docs/keys.md"), "# Keys\n").expect("a file");
    for spelt in [
        "docs",
        "docs/",
        "./docs",
        "docs//keys.md",
        "./docs/./keys.md",
    ] {
        fs::write(at("build/recall.toml"), format!("guides = [\"{spelt}\"]\n"))
            .expect("a file");
        let guides = Guide::all(&Build::at(at("build"))).expect("recall.toml reads");
        let files: Vec<&str> = guides.iter().map(|one| one.file.as_str()).collect();
        assert_eq!(files, ["docs/keys.md"], "{spelt}");
    }
}

/// Break: match a glob against the repository's name as GitHub spells it, or give a repository its first project alone.
#[test]
fn a_repository_is_part_of_each_project_that_names_it() {
    let projects = Projects::of(&Build::compiled()).expect("projects.toml reads");
    let of = |repo: &str| -> Vec<String> {
        let repo = repo.parse().expect("a repository");
        projects.of_repo(&repo).map(ToString::to_string).collect()
    };
    assert_eq!(of("acme-labs/core-contracts"), ["core"]);
    assert_eq!(of("Acme-Labs/Indexer"), ["core", "site"]);
    assert_eq!(of("acme/infra"), Vec::<String>::new());
    let beside = projects.beside(&"acme-labs/indexer".parse().expect("a repository"));
    let beside: Vec<&str> = beside.iter().map(|repo| repo.as_str()).collect();
    assert_eq!(beside, ["acme/site"]);
    let named = projects.named();
    let named: Vec<&str> = named.iter().map(|repo| repo.as_str()).collect();
    assert_eq!(named, ["acme-labs/indexer", "acme/garden", "acme/site"]);
    assert!("acme.site".parse::<ProjectName>().is_ok());
    assert!("Core".parse::<ProjectName>().is_err());
}

/// Break: give the account of a repository named in full, or a glob over accounts, which GitHub knows for none.
#[test]
fn an_account_is_named_by_a_glob_over_its_repositories() {
    let build = tempfile::tempdir().expect("a folder");
    let text = "site = [\"acme/site\", \"*/docs\", \"Acme-Labs/in*\"]\n";
    fs::write(build.path().join("projects.toml"), text).expect("a file");
    let projects = Projects::of(&Build::at(build.path())).expect("it reads");
    assert_eq!(projects.owners(), ["acme-labs"].into());
}

/// A project written as a table names the day its record begins and the files from before it, one that is gone as gone;
/// it is told for its own repositories alone, and a project written as a list has none. Breaks: tell it for any
/// repository; leave the file that is gone among those to read.
#[test]
fn a_project_names_the_texts_from_before_its_record() {
    let build = Build::compiled();
    let projects = Projects::of(&build).expect("projects.toml reads");
    let older = |repos: &[&str]| -> Vec<String> {
        let older = projects.older(&repositories(repos), &build);
        older
            .expect("a home")
            .iter()
            .map(ToString::to_string)
            .collect()
    };
    let garden = "garden began before its record, which begins 2026-11-21; read first: docs/keys.md; gone: docs/plants.md";
    assert_eq!(older(&["acme/site", "Acme/Garden"]), [garden]);
    assert_eq!(older(&["acme/site", "acme/shop"]), Vec::<String>::new());
}

/// Break: read a table without its files, and a project says that it began earlier with nothing to read.
#[test]
fn a_project_from_before_its_record_names_its_files() {
    let company = tempfile::tempdir().expect("a folder");
    let written = |earlier: &str| {
        let text = format!(
            "[garden]\nrepositories = [\"acme/garden\"]\nrecord_begins = \"2026-11-21\"\n{earlier}\n"
        );
        fs::write(company.path().join("projects.toml"), text).expect("a file");
        Projects::of(&Build::at(company.path())).map(drop)
    };
    assert!(written("earlier = [\"docs/keys.md\"]").is_ok());
    let refused = written("earlier = []").expect_err("no file").to_string();
    assert_eq!(refused, "projects.toml: garden: earlier is empty");
    assert!(written("").is_err());
}
