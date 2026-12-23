//! What `buttons.toml` says an act does, and which act is asked twice.

use std::collections::BTreeMap;
use std::fs;

use co_core::{Build, Buttons, ConfigError, Doing, Meaning, Repo};

fn sample() -> Buttons {
    Build::compiled().buttons().expect("the sample reads")
}

fn repo(name: &str) -> Repo {
    name.parse().expect("a repository")
}

/// What the merge of a deployment request that changes `paths` does on `branch`.
fn merged(branch: &str, paths: &[&str]) -> Meaning {
    let paths: Vec<String> = paths.iter().map(|path| (*path).to_owned()).collect();
    sample().meaning(Doing::Merge {
        repo: &repo("acme/deployment"),
        branch,
        paths: &paths,
    })
}

/// [`merged`] into `main`.
fn merge(paths: &[&str]) -> Meaning {
    merged("main", paths)
}

/// What the start of the sample's workflow on `branch` with `inputs` does.
fn start(branch: &str, inputs: &[(&str, &str)]) -> Meaning {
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

/// Break: take the first entry alone, and mainnet's sentence is lost behind testnet's.
#[test]
fn a_merge_says_what_each_of_its_paths_does() {
    let testnet = "Testnet runs this a few minutes later.";
    let mainnet = "Mainnet runs this a few minutes later.";
    assert_eq!(merge(&["testnet/shop.yaml"]), Meaning::Once(testnet.into()));
    assert_eq!(merge(&["mainnet/shop.yaml"]), Meaning::Twice(mainnet.into()));
    let both = merge(&["testnet/shop.yaml", "mainnet/shop.yaml"]);
    assert_eq!(both, Meaning::Twice(format!("{testnet} {mainnet}")));
}

/// Break: ask for one covered path, and a key's change passes behind testnet's.
#[test]
fn a_merge_with_a_path_nobody_wrote_down_is_unknown() {
    assert_eq!(merge(&["testnet/shop.yaml", "keys/ci.yaml"]), Meaning::Unknown);
    assert_eq!(merge(&[]), Meaning::Unknown);
    assert_eq!(Meaning::Unknown.again(), Some("I don't know what this does."));
}

/// Another branch may be released at each push. Break: compare the repository and the paths alone.
#[test]
fn a_merge_is_known_for_the_branch_of_its_entry() {
    assert_eq!(merged("release", &["testnet/shop.yaml"]), Meaning::Unknown);
}

/// An input left out takes a value nobody read. Break: compare the given inputs alone, or leave the branch out.
#[test]
fn a_start_is_known_with_the_very_inputs_and_branch_of_its_entry() {
    let image = ("image", "shop");
    assert!(matches!(
        start("main", &[("network", "testnet"), image]),
        Meaning::Once(_)
    ));
    assert_eq!(start("main", &[image]), Meaning::Unknown);
    assert_eq!(
        start("main", &[("network", "testnet"), image, ("force", "yes")]),
        Meaning::Unknown
    );
    assert_eq!(start("fix", &[("network", "testnet"), image]), Meaning::Unknown);
}

/// Break: trust the entry's `once`, or look at the inputs alone.
#[test]
fn an_act_that_names_mainnet_is_asked_twice_whatever_its_entry_says() {
    let start = start("main", &[("network", "Mainnet"), ("image", "shop")]);
    assert!(matches!(start, Meaning::Twice(_)), "{start:?}");
    let folder = tempfile::tempdir().expect("a folder");
    for (site, branch, says) in [
        ("acme/site", "main", "Mainnet gets it."),
        ("acme/mainnet-site", "main", "It runs."),
        ("acme/site", "mainnet", "It runs."),
    ] {
        let entry = format!(
            "[[act]]\ndoes = \"rerun\"\nrepository = \"{site}\"\nworkflow = \"roll.yml\"\nbranch = \"{branch}\"\n\
             once = true\nsays = \"{says}\"\n"
        );
        fs::write(folder.path().join("buttons.toml"), entry).expect("the file");
        let rerun = Doing::Rerun {
            repo: &repo(site),
            workflow: "roll.yml",
            branch,
        };
        let meaning = Build::at(folder.path()).buttons().expect("one entry").meaning(rerun);
        assert_eq!(meaning, Meaning::Twice(says.into()));
    }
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
    assert_eq!(into("testnet"), Meaning::Once("Testnet gets the image.".into()));
    assert_eq!(into("mainnet"), Meaning::Unknown);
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
    assert_eq!(build.buttons().expect("no entry").meaning(rerun), Meaning::Unknown);
    assert!(matches!(sample().meaning(rerun), Meaning::Once(_)));
    let entry = "[[act]]\ndoes = \"rerun\"\nrepository = \"acme/site\"\nworkflow = \"tests.yml\"\nbranch = \"main\"\n";
    fs::write(folder.path().join("buttons.toml"), format!("{entry}says = \" \"\n")).expect("the file");
    assert!(matches!(build.buttons(), Err(ConfigError::Empty { .. })));
    fs::write(
        folder.path().join("buttons.toml"),
        format!("{entry}says = \"It runs.\"\ninputs = {{}}\n"),
    )
    .expect("it");
    assert!(matches!(build.buttons(), Err(ConfigError::Toml { .. })));
}
