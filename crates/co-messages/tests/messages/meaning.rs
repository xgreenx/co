//! What `buttons.toml` says an act does.

use std::{
    collections::BTreeMap,
    fs,
};

use co_core::{
    Build,
    ConfigError,
    Repo,
};
use co_messages::button::{
    Buttons,
    Doing,
    Meaning,
};

fn sample() -> Buttons {
    Buttons::of(&Build::compiled()).expect("the sample reads")
}

fn repo(name: &str) -> Repo {
    name.parse().expect("a repository")
}

/// What the merge of a deployment request that changes `paths` does on `branch`.
fn merged(branch: &str, paths: &[&str]) -> Option<Meaning> {
    let paths: Vec<String> = paths.iter().map(|path| (*path).to_owned()).collect();
    sample().meaning(Doing::Merge {
        repo: &repo("acme/deployment"),
        branch,
        paths: &paths,
    })
}

/// [`merged`] into `main`.
fn merge(paths: &[&str]) -> Option<Meaning> {
    merged("main", paths)
}

/// What the start of the sample's workflow on `branch` with `inputs` does.
fn start(branch: &str, inputs: &[(&str, &str)]) -> Option<Meaning> {
    let inputs = inputs
        .iter()
        .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()));
    sample().meaning(Doing::StartWorkflow {
        repo: &repo("acme/deployment"),
        workflow: "roll.yml",
        branch,
        inputs: &inputs.collect::<BTreeMap<_, _>>(),
    })
}

/// Break: take the first entry alone, and production's sentence is lost behind staging's.
#[test]
fn a_merge_says_what_each_of_its_paths_does() {
    let staging = "Staging runs this a few minutes later.";
    let production = "Production runs this a few minutes later.";
    assert_eq!(
        merge(&["staging/shop.yaml"])
            .map(|meaning| meaning.says)
            .as_deref(),
        Some(staging)
    );
    assert_eq!(
        merge(&["production/shop.yaml"])
            .map(|meaning| meaning.says)
            .as_deref(),
        Some(production)
    );
    let both = merge(&["staging/shop.yaml", "production/shop.yaml"]);
    assert_eq!(
        both.map(|meaning| meaning.says),
        Some(format!("{staging} {production}"))
    );
}

/// Breaks: take the word of the first entry alone, and a merge that reaches production through its second path asks
/// for nothing; or take an entry that says nothing of the passkey for one that leaves it to a click.
#[test]
fn a_merge_takes_the_passkey_as_soon_as_one_of_its_paths_does() {
    let takes = |paths: &[&str]| merge(paths).expect("an entry").passkey;
    assert!(!takes(&["staging/shop.yaml"]));
    assert!(takes(&["production/shop.yaml"]));
    assert!(takes(&["staging/shop.yaml", "production/shop.yaml"]));
}

/// Break: ask for one covered path, and a key's change passes behind staging's.
#[test]
fn a_merge_with_a_path_nobody_wrote_down_is_unknown() {
    assert_eq!(merge(&["staging/shop.yaml", "keys/ci.yaml"]), None);
    assert_eq!(merge(&[]), None);
}

/// Another branch may be released at each push. Break: compare the repository and the paths alone.
#[test]
fn a_merge_is_known_for_the_branch_of_its_entry() {
    assert_eq!(merged("release", &["staging/shop.yaml"]), None);
}

/// An input left out takes a value nobody read. Break: compare the given inputs alone, or leave the branch out.
#[test]
fn a_start_is_known_with_the_very_inputs_and_branch_of_its_entry() {
    let image = ("image", "shop");
    let known = "The network named above gets the image named above.";
    assert_eq!(
        start("main", &[("network", "staging"), image])
            .map(|meaning| meaning.says)
            .as_deref(),
        Some(known)
    );
    assert_eq!(start("main", &[image]), None);
    assert_eq!(
        start("main", &[("network", "staging"), image, ("force", "yes")]),
        None
    );
    assert_eq!(start("fix", &[("network", "staging"), image]), None);
}

/// Break: compare the repository and the workflow alone.
#[test]
fn an_approval_is_known_for_its_environment() {
    let into = |environment| {
        sample().meaning(Doing::ApproveRun {
            repo: &repo("acme/deployment"),
            workflow: "roll.yml",
            branch: "main",
            environment,
        })
    };
    assert_eq!(
        into("staging").map(|meaning| meaning.says).as_deref(),
        Some("Staging gets the image.")
    );
    assert_eq!(into("production"), None);
}

/// Break: read a missing file as an error, or an empty sentence as one.
#[test]
fn without_the_file_nothing_is_known_and_an_entry_says_something() {
    let folder = tempfile::tempdir().expect("a folder");
    let build = Build::at(folder.path());
    let rerun = Doing::Rerun {
        repo: &repo("acme/site"),
        workflow: "tests.yml",
        branch: "main",
    };
    assert_eq!(Buttons::of(&build).expect("no entry").meaning(rerun), None);
    assert!(sample().meaning(rerun).is_some());
    let entry = "[[act]]\ndoes = \"rerun\"\nrepository = \"acme/site\"\nworkflow = \"tests.yml\"\nbranch = \"main\"\n";
    fs::write(
        folder.path().join("buttons.toml"),
        format!("{entry}says = \" \"\n"),
    )
    .expect("the file");
    assert!(matches!(
        Buttons::of(&build),
        Err(ConfigError::Empty { .. })
    ));
    fs::write(
        folder.path().join("buttons.toml"),
        format!("{entry}says = \"It runs.\"\ninputs = {{}}\n"),
    )
    .expect("it");
    assert!(matches!(Buttons::of(&build), Err(ConfigError::Toml { .. })));
}
