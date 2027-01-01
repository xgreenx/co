//! What the owner reads of the four fixed acts, and what stops one, against made-up answers of GitHub.

use std::collections::BTreeMap;

use co_core::Build;
use co_fixtures::github::{
    Answer,
    ScriptedGh,
};
use co_messages::button::{
    Act,
    Buttons,
    Shown,
    fixed::{
        Fixed,
        FixedError,
        Look,
    },
};

const HEAD: &str = "5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c";
const LATER: &str = "5d5d5d5d5d5d5d5d5d5d5d5d5d5d5d5d5d5d5d5d";
const RUN: &str = "https://github.com/acme/deployment/actions/runs/7";

/// GitHub as it answers a test's calls, in order.
struct Desk {
    gh: ScriptedGh,
    buttons: Buttons,
}

impl Desk {
    fn open(answers: &[Answer]) -> Desk {
        Desk {
            gh: ScriptedGh::new(answers),
            buttons: Buttons::of(&Build::compiled()).expect("the sample reads"),
        }
    }

    fn look(&self, act: &Act) -> Look {
        let github = self.gh.gh();
        let fixed = Fixed {
            github: &github,
            buttons: &self.buttons,
        };
        fixed.look(act).expect("GitHub answers")
    }

    /// What the owner reads of `act`, which nothing stops.
    fn shown(&self, act: &Act) -> Shown {
        match self.look(act) {
            Look::Ready(shown) => *shown,
            closed => panic!("closed: {closed:?}"),
        }
    }
}

/// What a button shows of its act.
trait Says {
    /// What it says the act does.
    fn says(&self) -> &str;
}

impl Says for Shown {
    fn says(&self) -> &str {
        let part = self.facts.iter().find(|part| part.name == "What it does");
        &part.expect("each says something").text
    }
}

/// What it says of an act that no entry covers.
const UNKNOWN: &str = "We have no description of what this does. Ask before you press.";

fn commit(sha: &str) -> Answer {
    Answer::ok(format!(r#"{{"sha": "{sha}"}}"#))
}

/// The run [`RUN`] of `roll.yml` at [`HEAD`], from `main` of `from`.
fn run_at(from: &str, event: &str, attempt: u32, status: &str) -> Answer {
    Answer::ok(format!(
        r#"{{"id": 7, "html_url": "{RUN}", "path": ".github/workflows/roll.yml", "head_repository": {{"full_name": "{from}"}}, "head_branch": "main", "head_sha": "{HEAD}", "event": "{event}", "status": "{status}", "conclusion": null, "run_attempt": {attempt}, "run_started_at": "2026-12-03T08:00:00Z", "updated_at": "2026-12-03T08:00:00Z"}}"#
    ))
}

fn waits_for(environment: &str, approvable: bool) -> Answer {
    Answer::ok(format!(
        r#"[{{"environment": {{"id": 31, "name": "{environment}"}}, "current_user_can_approve": {approvable}}}]"#
    ))
}

/// The draft of v1.4.0 with one file of `digest`.
fn draft(text: &str, digest: &str) -> Answer {
    Answer::ok(format!(
        r#"{{"tag_name": "v1.4.0", "name": "Spring", "body": "{text}", "target_commitish": "main", "draft": true, "prerelease": false, "assets": [{{"name": "site.tar.gz", "digest": {digest}}}]}}"#
    ))
}

fn start(network: &str) -> Act {
    let inputs = [("network", network), ("image", "shop")];
    let inputs = inputs.map(|(name, value)| (name.to_owned(), value.to_owned()));
    Act::StartWorkflow {
        repo: "acme/deployment".parse().expect("a repository"),
        workflow: "roll.yml".parse().expect("a workflow's file"),
        branch: "main".into(),
        head: HEAD.parse().expect("a sha"),
        inputs: inputs.into(),
    }
}

fn rerun() -> Act {
    Act::Rerun {
        run: RUN.parse().expect("a run"),
        attempt: 1,
        head: HEAD.parse().expect("a sha"),
    }
}

fn approve_run(environment: &str) -> Act {
    Act::ApproveRun {
        run: RUN.parse().expect("a run"),
        attempt: 1,
        environment: environment.into(),
        head: HEAD.parse().expect("a sha"),
    }
}

fn publish() -> Act {
    Act::PublishRelease {
        repo: "acme/deployment".parse().expect("a repository"),
        release: 9,
        tag: "v1.4.0".into(),
        head: HEAD.parse().expect("a sha"),
        title: "Spring".into(),
        prerelease: false,
        text: "Seeds by weight.".into(),
        files: BTreeMap::from([("site.tar.gz".to_owned(), "sha256:aa".to_owned())]),
    }
}

/// Break: leave the sentence out of what is read.
#[test]
fn a_start_says_what_it_does() {
    for network in ["staging", "production"] {
        let shown = Desk::open(&[commit(HEAD)]).shown(&start(network));
        assert_eq!(
            shown.says(),
            "The network named above gets the image named above."
        );
        assert_eq!(shown.notes, Vec::<String>::new());
    }
}

/// The file of `roll.yml` at a commit, as GitHub gives it; none where the commit has no such file.
fn file(text: Option<&str>) -> Answer {
    let file = text.map_or("null".to_owned(), |text| {
        format!(r#"{{"text": "{}"}}"#, text.replace('\n', "\\n"))
    });
    Answer::ok(format!(
        r#"{{"data": {{"repository": {{"commit": {{"oid": "{HEAD}"}}, "file": {file}}}}}}}"#
    ))
}

const ROLL: &str = "on:
  workflow_dispatch:
    inputs:
      network: {required: true}
      image: {default: shop}
";

/// The act that starts `roll.yml` on `branch` with `network` alone, against `answers`.
fn started(answers: &[Answer], branch: Option<&str>) -> Result<Act, FixedError> {
    let desk = Desk::open(answers);
    let github = desk.gh.gh();
    let fixed = Fixed {
        github: &github,
        buttons: &desk.buttons,
    };
    let workflow = "https://github.com/acme/deployment/actions/workflows/roll.yml";
    let inputs = BTreeMap::from([("network".to_owned(), "staging".to_owned())]);
    fixed.start_of(&workflow.parse().expect("a workflow"), branch, inputs)
}

/// Break: leave the default out, and the owner starts what the button never said.
#[test]
fn a_start_is_read_from_the_workflow_on_its_branch() {
    let main = || Answer::ok(r#"{"default_branch": "main"}"#);
    let act = started(&[main(), commit(HEAD), file(Some(ROLL))], None);
    assert_eq!(act.expect("an act"), start("staging"));
    let act = started(&[commit(HEAD), file(Some(ROLL))], Some("main"));
    assert_eq!(act.expect("an act"), start("staging"));

    let none = Answer::failed("gh: No commit found for SHA: heads/next (HTTP 422)");
    let gone = started(&[none], Some("next"));
    assert!(
        matches!(&gone, Err(FixedError::NoBranch { branch, .. }) if branch == "next"),
        "{gone:?}"
    );
    let gone = started(&[commit(HEAD), file(None)], Some("main"));
    assert!(
        matches!(gone, Err(FixedError::NoWorkflow { .. })),
        "{gone:?}"
    );
}

/// Break: show the start without a look at the branch.
#[test]
fn a_branch_that_moved_stops_the_start() {
    let look = Desk::open(&[commit(LATER)]).look(&start("staging"));
    assert!(
        matches!(&look, Look::Stopped(why) if why.len() == 1),
        "{look:?}"
    );
}

/// Break: compare the commit alone, and a page left open runs a third attempt.
#[test]
fn a_run_is_offered_again_at_the_attempt_that_was_read() {
    let ended = |attempt| run_at("acme/deployment", "push", attempt, "completed");
    assert!(matches!(
        Desk::open(&[ended(1), commit(HEAD)]).look(&rerun()),
        Look::Ready(_)
    ));
    let desk = Desk::open(&[ended(2), commit(HEAD)]);
    assert!(matches!(desk.look(&rerun()), Look::Stopped(why) if why.len() == 1));
    let goes_on = run_at("acme/deployment", "push", 1, "in_progress");
    assert!(
        matches!(Desk::open(&[goes_on, commit(HEAD)]).look(&rerun()), Look::Stopped(why) if why.len() == 1)
    );
}

/// Break: take any environment the run waits for.
#[test]
fn an_approval_is_for_an_environment_the_run_waits_for() {
    let waiting = || run_at("acme/deployment", "workflow_dispatch", 1, "waiting");
    let desk = Desk::open(&[waiting(), waits_for("staging", true), commit(HEAD)]);
    assert!(matches!(desk.look(&approve_run("staging")), Look::Ready(_)));
    for waits in [waits_for("production", true), waits_for("staging", false)] {
        let desk = Desk::open(&[waiting(), waits, commit(HEAD)]);
        assert!(
            matches!(desk.look(&approve_run("staging")), Look::Stopped(why) if why.len() == 1)
        );
    }
}

/// GitHub's compare of two commits that share `sha`.
fn shared(sha: &str) -> Answer {
    Answer::ok(format!(r#"{{"merge_base_commit": {{"sha": "{sha}"}}}}"#))
}

/// Break: compare the attempt alone, and nobody reads that an older state goes over a newer one.
#[test]
fn a_run_older_than_its_branch_says_so() {
    let shown = |answers: [Answer; 2]| {
        let [last, compare] = answers;
        let run = run_at("acme/deployment", "push", 1, "waiting");
        let desk = Desk::open(&[run, waits_for("staging", true), last, compare]);
        let shown = desk.shown(&approve_run("staging"));
        assert_eq!(shown.says(), "Staging gets the image.");
        shown.notes
    };
    assert_eq!(shown([commit(HEAD), shared(HEAD)]), Vec::<String>::new());
    let behind = shown([commit(LATER), shared(HEAD)]);
    assert!(
        matches!(behind.as_slice(), [note] if note.contains(&LATER[..7])),
        "{behind:?}"
    );
}

/// GitHub gives a tag's name as the run's branch, and the workflow is that of the tag's commit. Break: compare the
/// branch's name alone.
#[test]
fn a_run_of_a_tag_named_as_a_branch_is_unknown() {
    let no_branch = Answer::failed("gh: No commit found for SHA: heads/main (HTTP 422)");
    for [last, compare] in [[commit(LATER), shared(LATER)], [no_branch, shared(HEAD)]] {
        let run = run_at("acme/deployment", "push", 1, "waiting");
        let desk = Desk::open(&[run, waits_for("staging", true), last, compare]);
        assert_eq!(desk.shown(&approve_run("staging")).says(), UNKNOWN);
    }
}

/// Break: leave the note out, and the owner takes the image for one that somebody read.
#[test]
fn a_run_started_by_hand_says_that_nobody_knows_its_inputs() {
    for event in ["workflow_dispatch", "repository_dispatch"] {
        let run = run_at("acme/deployment", event, 1, "waiting");
        let desk = Desk::open(&[run, waits_for("staging", true), commit(HEAD)]);
        let shown = desk.shown(&approve_run("staging"));
        assert_eq!(shown.says(), "Staging gets the image.", "{event}");
        assert_eq!(
            shown.notes,
            ["GitHub doesn't tell what the run was started with."],
            "{event}"
        );
        let ended = run_at("acme/deployment", event, 1, "completed");
        let shown = Desk::open(&[ended, commit(HEAD)]).shown(&rerun());
        assert_eq!(shown.says(), UNKNOWN, "{event}");
    }
}

/// A fork's branch has the name of ours, and its workflow says what its author likes. Break: compare the branch's name
/// alone.
#[test]
fn a_run_from_a_fork_is_unknown() {
    let shown = |from| {
        let run = run_at(from, "pull_request", 1, "waiting");
        Desk::open(&[run, waits_for("staging", true), commit(HEAD)])
            .shown(&approve_run("staging"))
    };
    assert_eq!(shown("acme/deployment").says(), "Staging gets the image.");
    let fork = shown("passer-by/deployment");
    assert_eq!(fork.says(), UNKNOWN);
    assert!(
        fork.facts
            .iter()
            .any(|part| part.text == "main of passer-by/deployment")
    );
}

/// Break: leave out that it becomes the latest one.
#[test]
fn a_release_says_what_it_becomes() {
    let none = || Answer::failed("gh: No commit found for SHA: tags/v1.4.0 (HTTP 422)");
    let as_read = || draft("Seeds by weight.", r#""sha256:aa""#);
    let shown = Desk::open(&[as_read(), none(), commit(HEAD)]).shown(&publish());
    assert!(shown.passkey);
    let says = shown.says();
    assert!(
        says.starts_with(
            "This publishes v1.4.0 of acme/deployment as the latest release"
        ),
        "{says}"
    );
}

/// Break: leave the text, a file, the tag, or where GitHub would make it out of the comparison.
#[test]
fn a_draft_that_changed_is_stopped() {
    let none = || Answer::failed("gh: No commit found for SHA: tags/v1.4.0 (HTTP 422)");
    for answers in [
        [
            draft("Seeds by colour.", r#""sha256:aa""#),
            none(),
            commit(HEAD),
        ],
        [
            draft("Seeds by weight.", r#""sha256:bb""#),
            none(),
            commit(HEAD),
        ],
        [draft("Seeds by weight.", "null"), none(), commit(HEAD)],
        [
            draft("Seeds by weight.", r#""sha256:aa""#),
            commit(LATER),
            commit(HEAD),
        ],
        [
            draft("Seeds by weight.", r#""sha256:aa""#),
            none(),
            commit(LATER),
        ],
    ] {
        let look = Desk::open(&answers).look(&publish());
        assert!(
            matches!(&look, Look::Stopped(why) if why.len() == 1),
            "{look:?}"
        );
    }
}

/// Break: show an approval as one of them.
#[test]
fn a_merge_is_none_of_the_four() {
    let approve = Act::Approve {
        pr: "https://github.com/acme/site/pull/12"
            .parse()
            .expect("a pull request"),
        head: HEAD.parse().expect("a sha"),
    };
    let desk = Desk::open(&[Answer::ok("{}")]);
    let fixed = Fixed {
        github: &desk.gh.gh(),
        buttons: &desk.buttons,
    };
    assert!(matches!(fixed.look(&approve), Err(FixedError::PullRequest)));
    assert_eq!(desk.gh.calls().len(), 0);
}

/// Break: take the first of several environments, and the owner lets a run into one nobody named.
#[test]
fn the_act_of_a_run_is_read_as_it_stands_now() {
    let waiting = |names: &[&str]| {
        let one = |name| {
            format!(
                r#"{{"environment": {{"id": 31, "name": "{name}"}}, "current_user_can_approve": true}}"#
            )
        };
        let all: Vec<String> = names.iter().map(one).collect();
        Answer::ok(format!("[{}]", all.join(",")))
    };
    let read = |names: &[&str], named: Option<&str>| {
        let run = run_at("acme/deployment", "workflow_dispatch", 2, "waiting");
        let desk = Desk::open(&[waiting(names), run]);
        let github = desk.gh.gh();
        let fixed = Fixed {
            github: &github,
            buttons: &desk.buttons,
        };
        fixed.approval_of(&RUN.parse().expect("a run"), named)
    };
    let second = |environment: &str| Act::ApproveRun {
        run: RUN.parse().expect("a run"),
        attempt: 2,
        environment: environment.to_owned(),
        head: HEAD.parse().expect("a sha"),
    };
    assert_eq!(
        read(&["production"], None).expect("one waits"),
        second("production")
    );
    let both = ["staging", "production"];
    assert_eq!(
        read(&both, Some("production")).expect("it waits"),
        second("production")
    );
    let several = read(&both, None).expect_err("two wait").to_string();
    assert!(
        several.ends_with("name one: staging, production"),
        "{several}"
    );
    assert!(matches!(
        read(&both, Some("moon")),
        Err(FixedError::NotWaiting(_))
    ));
    assert!(matches!(read(&[], None), Err(FixedError::NotWaiting(_))));

    let desk = Desk::open(&[run_at(
        "acme/deployment",
        "workflow_dispatch",
        1,
        "completed",
    )]);
    let github = desk.gh.gh();
    let fixed = Fixed {
        github: &github,
        buttons: &desk.buttons,
    };
    let again = fixed
        .rerun_of(&RUN.parse().expect("a run"))
        .expect("GitHub answers");
    assert_eq!(again, rerun());
}
