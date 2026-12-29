//! What a workflow or an action reads of who started its run, and the workflows that it calls.

use co_github::{
    ActionFile,
    NoActionFile,
    STARTER_VARIABLE,
};

fn read(text: &str) -> ActionFile {
    ActionFile::read(text).expect(text)
}

/// A workflow with one job that has `field`.
fn job(field: &str) -> String {
    format!("jobs:\n  gate:\n    {field}\n")
}

/// Breaks, each in turn: leave out a kind of the ways to read it; take a condition's value for a plain text; end an
/// expression at the braces of a text in it; or tell the names in one case alone.
#[test]
fn each_way_to_read_who_started_a_run_is_seen() {
    let variable = format!("run: test ${STARTER_VARIABLE} = ada");
    let of_windows = format!("run: 'test $env:{}'", STARTER_VARIABLE.to_lowercase());
    let of_script =
        format!("steps: [{{with: {{script: \"process.env.{STARTER_VARIABLE}\"}}}}]");
    for field in [
        "if: github.triggering_actor == 'ada'",
        "if: github.Triggering_Actor == 'ada'",
        "if: github . triggering_actor == 'ada'",
        "if: github['triggering_actor'] == 'ada'",
        "if: ${{ github.triggering_actor == 'ada' }}",
        "env: {BY: \"${{ github.triggering_actor }}\"}",
        "env: {BY: \"${{ '}}' }} and ${{ GitHub['triggering_actor'] }}\"}",
        "env: {BY: \"${{ format('it''s }} {0}', github.triggering_actor) }}\"}",
        "env: {ALL: \"${{ toJSON(github) }}\"}",
        "env: {ALL: \"${{ ToJson( github ) }}\"}",
        "env: {ALL: \"${{ github.* }}\"}",
        "env: {ONE: \"${{ github[matrix.field] }}\"}",
        "env: {ONE: \"${{ github[format('{0}_actor', 'triggering')] }}\"}",
        "env: {\"${{ github.triggering_actor }}\": 1}",
        "steps: [{run: \"gh run view --json x --jq .triggering_actor\"}]",
        "steps: [{with: {script: \"return (await run()).data.triggering_actor\"}}]",
        &variable,
        &of_windows,
        &of_script,
    ] {
        assert!(read(&job(field)).reads_starter(), "{field}");
    }
}

/// Breaks: look for the names in the text of the file, or take each use of GitHub's context for the whole of it.
#[test]
fn a_file_that_only_speaks_of_the_starter_reads_nothing() {
    let comment =
        format!("# {STARTER_VARIABLE}, github.triggering_actor\n    env: {{A: 1}}");
    for field in [
        "name: Greets the triggering_actor",
        "if: github.actor == 'ada' && github['ref'] == 'main'",
        "env: {ALL: \"${{ toJSON(github.event) }}\"}",
        "env: {ALL: \"${{ toJSON(needs.github) }}\"}",
        "env: {SAYS: \"${{ 'takes github as it is' }}, toJSON(github)\"}",
        &comment,
    ] {
        assert!(!read(&job(field)).reads_starter(), "{field}");
    }
}

/// Breaks: take a step's action for a workflow, or one of the same repository for one of another.
#[test]
fn the_workflows_that_its_jobs_call_are_named() {
    let file = read(
        "jobs:\n  own: {uses: ./.github/workflows/own.yml}\n  build: {uses: 'eve/tools/.github/workflows/build.yml@main'}\n  \
         test: {steps: [{uses: actions/checkout@v4}]}\n",
    );
    let calls: Vec<&str> = file.calls().collect();
    assert_eq!(calls, ["eve/tools/.github/workflows/build.yml@main"]);
}

/// Break: take a text without fields, as a link to a file holds, for a workflow that reads nothing.
#[test]
fn a_text_that_is_no_workflow_is_refused() {
    let link = ActionFile::read("../../shared/gate.yml");
    assert_eq!(link, Err(NoActionFile::NoFields));
    let broken = ActionFile::read("jobs: [\n");
    assert!(matches!(broken, Err(NoActionFile::Yaml(_))), "{broken:?}");
    assert!(!read("# nothing yet\n").reads_starter());
}

/// Breaks: take any YAML for one, or an action for one at the root alone.
#[test]
fn a_workflow_and_an_action_are_told_by_their_place() {
    for path in [
        ".github/workflows/ci.yml",
        ".github/workflows/ci.yaml",
        "action.yml",
        "tools/gate/action.yaml",
    ] {
        assert!(ActionFile::stands_at(path), "{path}");
    }
    for path in [
        ".github/dependabot.yml",
        ".github/workflows/gate.sh",
        "deploy/transaction.yml",
    ] {
        assert!(!ActionFile::stands_at(path), "{path}");
    }
}
