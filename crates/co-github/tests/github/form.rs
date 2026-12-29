//! What a workflow's file asks of whoever starts it by hand.

use std::collections::BTreeMap;

use co_github::{
    FormError,
    StartForm,
    WorkflowRef,
};

const APPLY: &str = "
name: Apply
on:
  push:
  workflow_dispatch:
    inputs:
      network: {type: choice, required: true, options: [staging, production]}
      dry: {type: boolean, default: true}
      batch: {type: number, default: 20}
      note: {required: false}
      reason: {required: true}
";

fn values(inputs: &[(&str, &str)]) -> BTreeMap<String, String> {
    let owned = |(name, value): &(&str, &str)| ((*name).to_owned(), (*value).to_owned());
    inputs.iter().map(owned).collect()
}

/// What `APPLY` starts with where it is given `inputs`.
fn filled(inputs: &[(&str, &str)]) -> Result<BTreeMap<String, String>, FormError> {
    StartForm::read(APPLY)
        .expect("a form")
        .filled(values(inputs))
}

/// Break: leave a default out, and nobody reads that the run is a dry one.
#[test]
fn an_input_left_out_has_its_default() {
    let given = [("network", "staging"), ("reason", "the new splitter")];
    let whole = [("batch", "20"), ("dry", "true")];
    assert_eq!(filled(&given), Ok(values(&[given, whole].concat())));
    let wet = filled(&[given.as_slice(), &[("dry", "false")]].concat()).expect("inputs");
    assert_eq!(wet["dry"], "false");
    let empty = [("dry", ""), ("note", "")];
    assert_eq!(
        filled(&[given.as_slice(), &empty].concat()),
        Ok(values(&[given, whole].concat()))
    );
}

/// Break: ask only for what the workflow requires, and the button doesn't say how such an input stands.
#[test]
fn a_choice_without_a_default_is_named_though_the_workflow_does_not_require_it() {
    for kind in ["type: boolean", "type: choice, options: [slow, fast]"] {
        let file = format!("on: {{workflow_dispatch: {{inputs: {{pace: {{{kind}}}}}}}}}");
        let form = StartForm::read(&file).expect("a form");
        for given in [values(&[]), values(&[("pace", "")])] {
            assert_eq!(
                form.filled(given),
                Err(FormError::Missing("pace".to_owned())),
                "{kind}"
            );
        }
    }
}

/// Break: take the inputs as they are typed, and GitHub refuses the start after the owner's press.
#[test]
fn inputs_github_would_refuse_are_refused_first() {
    let unknown = filled(&[("net", "staging")]);
    assert!(
        matches!(&unknown, Err(FormError::Unknown { name, has }) if name == "net" && has == "batch, dry, network, note, reason"),
        "{unknown:?}"
    );
    let missing = |name: &str| Err(FormError::Missing(name.to_owned()));
    assert_eq!(filled(&[("network", "staging")]), missing("reason"));
    assert_eq!(
        filled(&[("network", "staging"), ("reason", "")]),
        missing("reason")
    );
    for (name, value) in [("network", "devnet"), ("dry", "yes")] {
        let mut given = values(&[("network", "staging"), ("reason", "new")]);
        given.insert(name.to_owned(), value.to_owned());
        let other = StartForm::read(APPLY).expect("a form").filled(given);
        assert!(
            matches!(&other, Err(FormError::Value { name: of, .. }) if of == name),
            "{other:?}"
        );
    }
}

/// Break: read the event's name in one of its three forms alone.
#[test]
fn only_a_workflow_that_starts_by_hand_has_a_form() {
    for on in [
        "workflow_dispatch",
        "[push, workflow_dispatch]",
        "{push: , workflow_dispatch: }",
    ] {
        let form = StartForm::read(&format!("on: {on}")).expect("a form");
        assert_eq!(form.filled(BTreeMap::new()), Ok(BTreeMap::new()), "{on}");
    }
    for on in ["push", "[push]", "{push: }", ""] {
        assert_eq!(
            StartForm::read(&format!("on: {on}")),
            Err(FormError::NotByHand),
            "{on}"
        );
    }
    assert!(matches!(
        StartForm::read("on: ["),
        Err(FormError::Unread(_))
    ));
}

/// Break: take what follows the file for a part of it.
#[test]
fn a_workflow_is_named_by_its_link() {
    let link = "https://github.com/acme/deployment/actions/workflows/roll.yml";
    let workflow: WorkflowRef = link.parse().expect("a workflow");
    assert_eq!(
        (workflow.to_string().as_str(), workflow.path().as_str()),
        (link, ".github/workflows/roll.yml")
    );
    for other in [
        "roll.yml",
        "https://github.com/acme/deployment",
        &format!("{link}?query=x"),
        &format!("{link}/badge"),
    ] {
        assert!(other.parse::<WorkflowRef>().is_err(), "{other}");
    }
}
