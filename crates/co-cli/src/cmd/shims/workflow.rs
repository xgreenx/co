//! What a repository's workflows say of its Solidity: whether one has the format checked, and by which release of Foundry.

use std::{
    fs,
    path::Path,
};

use yaml_rust2::{
    Yaml,
    YamlLoader,
};

/// The folder of a repository's workflows.
const WORKFLOWS: &str = ".github/workflows";
/// The variable by which one names Foundry's release.
const FOUNDRY_RELEASE: &str = "FOUNDRY_VERSION";

/// A step of a workflow that has forge check the format of Solidity.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct SolidityCheck {
    /// What the workflow names as Foundry's release, in its own words; none where it names none.
    pub(crate) foundry: Option<String>,
}

impl SolidityCheck {
    /// The one of the repository in `root`; none where no workflow of it that reads as YAML checks that format.
    pub(crate) fn of(root: &Path) -> Option<SolidityCheck> {
        let workflows = fs::read_dir(root.join(WORKFLOWS)).into_iter().flatten();
        workflows
            .flatten()
            .filter_map(|workflow| fs::read_to_string(workflow.path()).ok())
            .filter_map(|text| YamlLoader::load_from_str(&text).ok())
            .flatten()
            .find_map(|workflow| SolidityCheck::in_workflow(&workflow))
    }

    fn in_workflow(workflow: &Yaml) -> Option<SolidityCheck> {
        let jobs = workflow["jobs"].as_hash()?.values();
        let mut steps = jobs.flat_map(|job| {
            job["steps"]
                .as_vec()
                .into_iter()
                .flatten()
                .map(move |step| (job, step))
        });
        let (job, step) = steps.find(|(_, step)| {
            step["run"].as_str().is_some_and(SolidityCheck::is_run_by)
        })?;
        // The nearest one counts, as it does for GitHub.
        let named = [step, job, workflow]
            .into_iter()
            .find_map(|held| held["env"][FOUNDRY_RELEASE].as_str());
        Some(SolidityCheck {
            foundry: named.map(str::to_owned),
        })
    }

    /// Whether a command of `script` begins with `forge fmt`, behind its variables or not, and has `--check`.
    fn is_run_by(script: &str) -> bool {
        let script = script.replace("\\\n", " ");
        script.split(['\n', ';', '&', '|']).any(|command| {
            let words = command.split_whitespace();
            let mut words = words.skip_while(|word| word.contains('='));
            words.next() == Some("forge")
                && words.next() == Some("fmt")
                && words.any(|word| word == "--check")
        })
    }
}
