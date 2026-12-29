//! A manager's order to start a workflow run again or to end it: who may give one, which runs take none, and how the
//! daemon writes it down from its start to what GitHub showed.

use std::{
    collections::BTreeSet,
    fs,
    path::Path,
    sync::{
        Arc,
        Mutex,
    },
    time::Duration,
};

use co_core::{
    Account,
    Acts,
    At,
    Doer,
    RunRef,
};
use co_fixtures::{
    Suite,
    github::{
        Answer,
        Repo as _,
        ScriptedGh,
        nothing_before,
    },
};
use co_github::{
    Act,
    ActError,
    Acting,
    AskAgain,
    Before,
    FetchLogin,
    HeldBack,
    Mirrors,
    Seen,
    Source,
};
use co_messages::{
    envelope::MessageId,
    msg::{
        order::{
            OnRun,
            RunOrder,
            RunOrderRoute,
        },
        run_order::RunOrders,
    },
};

use crate::{
    door::BOSS,
    resolve::{
        Desk,
        ME,
        start,
    },
};

const RUN: &str = "https://github.com/ada/company/actions/runs/7";
const HEAD: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

fn run() -> RunRef {
    RUN.parse().expect("a run")
}

/// The usual workflow, which calls one of its own repository's.
const CI: (&str, &str) = (
    ".github/workflows/ci.yml",
    "jobs:\n  test:\n    uses: Ada/Company/.github/workflows/test.yml@main\n",
);

/// The repository of run 7 as GitHub serves its commits, with one commit, the run's head.
struct Origin {
    suite: Suite,
    head: String,
}

impl Origin {
    /// The repository whose head holds `files`, each by its path and text.
    fn with(files: &[(&str, &str)]) -> Origin {
        let suite = Suite::open().expect("a folder");
        let at = suite.root().join("work");
        at.init("main");
        for (file, text) in files {
            let path = at.join(file);
            fs::create_dir_all(path.parent().expect("a folder")).expect("a folder");
            fs::write(path, text).expect("a file");
        }
        let head = at.commit_all("workflows");
        let origin = suite.root().join("ada/company.git");
        fs::create_dir_all(&origin).expect("a folder");
        at.run(&["clone", "-q", "--bare", ".", &origin.display().to_string()]);
        Origin { suite, head }
    }

    /// The copies the daemon reads it in.
    fn copies(&self) -> Mirrors {
        Mirrors {
            folder: self.suite.root().join("mirrors"),
            source: Source {
                address: format!("file://{}/", self.suite.root().display()),
                protocol: "file",
                login: FetchLogin::Nobody,
                checkouts: Default::default(),
            },
            forks: Arc::default(),
        }
    }
}

/// Copies of a repository that serves nothing, for orders that read no commit.
fn nowhere() -> Mirrors {
    Mirrors {
        folder: "no copies".into(),
        source: Source {
            address: "file:///no-origin/".to_owned(),
            protocol: "file",
            login: FetchLogin::Nobody,
            checkouts: Default::default(),
        },
        forks: Arc::default(),
    }
}

/// GitHub's answer for run 7 at `head`, with each `"field": value` of `with` in place of the usual one.
fn github_run(head: &str, with: &[(&str, &str)]) -> String {
    let mut fields = vec![
        ("id", "7".to_owned()),
        ("html_url", format!("\"{RUN}\"")),
        ("path", "\".github/workflows/ci.yml\"".to_owned()),
        (
            "head_repository",
            r#"{"full_name": "Ada/company"}"#.to_owned(),
        ),
        ("head_branch", "\"main\"".to_owned()),
        ("head_sha", format!("\"{head}\"")),
        ("event", "\"push\"".to_owned()),
        ("status", "\"completed\"".to_owned()),
        ("conclusion", "\"failure\"".to_owned()),
        ("run_attempt", "2".to_owned()),
        ("run_started_at", "\"2026-12-18T10:00:00Z\"".to_owned()),
        ("updated_at", "\"2026-12-18T10:00:00Z\"".to_owned()),
    ];
    for (name, value) in with {
        let field = fields
            .iter_mut()
            .find(|(field, _)| field == name)
            .expect("a field of a run");
        field.1 = (*value).to_owned();
    }
    let fields: Vec<String> = fields
        .iter()
        .map(|(name, value)| format!("\"{name}\": {value}"))
        .collect();
    format!("{{{}}}", fields.join(", "))
}

/// GitHub's side of the acts: each start is kept, and each look shows what the test set.
#[derive(Default)]
struct Hands {
    started: Mutex<Vec<Act>>,
    doers: Mutex<Vec<Doer>>,
    shows: Mutex<Option<Seen>>,
}

impl Hands {
    fn showing(seen: Seen) -> Arc<Hands> {
        Arc::new(Hands {
            shows: Mutex::new(Some(seen)),
            ..Hands::default()
        })
    }

    fn shows(&self, seen: Seen) {
        *self.shows.lock().expect("the look") = Some(seen);
    }

    fn started(&self) -> Vec<Act> {
        self.started.lock().expect("the starts").clone()
    }

    fn doers(&self) -> Vec<Doer> {
        self.doers.lock().expect("the doers").clone()
    }
}

impl Acting for Hands {
    fn before(&self, _: &Act, _: &Doer, pressed: bool) -> Result<Before, ActError> {
        Ok(Before {
            pressed,
            ..nothing_before(start().into())
        })
    }

    fn start(&self, act: &Act, doer: &Doer, before: &Before) -> Seen {
        self.started.lock().expect("the starts").push(act.clone());
        self.doers.lock().expect("the doers").push(doer.clone());
        self.seen(act, before, None)
    }

    fn seen(&self, _: &Act, _: &Before, _: Option<&str>) -> Seen {
        self.shows
            .lock()
            .expect("the look")
            .clone()
            .expect("a look the test set")
    }

    fn waits(&self, _: &Act, _: &Before) -> Option<HeldBack> {
        None
    }
}

/// The run started again, as GitHub shows it.
fn runs() -> Seen {
    Seen::Runs {
        link: RUN.to_owned(),
        waits: false,
    }
}

/// GitHub doesn't show the run's new attempt yet.
fn unknown() -> Seen {
    Seen::Unknown {
        why: "no new attempt yet".to_owned(),
        until: Some(At::from(start())),
    }
}

/// The order `does` on `run`, in answer to `re`.
fn ordered(does: OnRun, run: Option<RunRef>, re: Option<MessageId>) -> RunOrder {
    RunOrder { does, run, re }
}

impl Desk {
    /// The answer to orders over this desk, with GitHub's run answered `github`, its commits read in `copies` and its
    /// acts by `hands`, in a company with the App.
    fn orders(
        &self,
        github: &ScriptedGh,
        hands: &Arc<Hands>,
        copies: Mirrors,
    ) -> RunOrders {
        RunOrders {
            sending: self.sending.clone(),
            staff: Arc::clone(&self.sending.staff),
            github: Arc::new(github.gh()),
            acting: hands.clone(),
            acts: Arc::new(
                Acts::read(Path::new("no folder"), true).expect("the usual doers"),
            ),
            deploys: Arc::new(|| {
                Some(BTreeSet::from([(run().repo, "deploy.yml".to_owned())]))
            }),
            stops: Arc::new(|| BTreeSet::from([(run().repo, "ci.yml".to_owned())])),
            again: AskAgain {
                times: 0,
                apart: Duration::ZERO,
            },
            copies,
        }
    }

    /// `who`'s `order`.
    fn order(
        &self,
        orders: RunOrders,
        who: &'static str,
        order: &RunOrder,
    ) -> Result<Seen, String> {
        Desk::ask::<RunOrderRoute, _>(Arc::new(orders), who, order)
    }

    /// The orders without an end, by number.
    fn open_orders(&self) -> Vec<u32> {
        self.room
            .read(|mailroom| mailroom.open_orders().map(|order| order.n).collect())
    }

    fn next(&self) -> u32 {
        self.room.read(|mailroom| mailroom.next_order())
    }
}

/// Break: take the attempt from the order's count, or leave the order open once GitHub shows the new attempt.
#[test]
fn a_manager_s_order_starts_the_run_again_and_ends_with_what_github_showed() {
    let desk = Desk::new();
    let origin = Origin::with(&[CI]);
    let github = ScriptedGh::new(&[Answer::ok(github_run(&origin.head, &[]))]);
    let hands = Hands::showing(runs());
    let seen = desk.order(
        desk.orders(&github, &hands, origin.copies()),
        BOSS,
        &ordered(OnRun::Again, Some(run()), None),
    );
    assert_eq!(seen, Ok(runs()));
    let again = Act::Rerun {
        run: run(),
        attempt: 2,
        head: origin.head.parse().expect("a sha"),
    };
    assert_eq!(hands.started(), [again]);
    assert_eq!((desk.open_orders(), desk.next()), (Vec::new(), 2));
}

/// Break: drop the manager's check, and a developer's order starts the run.
#[test]
fn a_member_who_is_no_manager_orders_nothing() {
    let desk = Desk::new();
    let github = ScriptedGh::new(&[Answer::ok(github_run(HEAD, &[]))]);
    let hands = Hands::showing(runs());
    let refused = desk.order(
        desk.orders(&github, &hands, nowhere()),
        ME,
        &ordered(OnRun::Stop, Some(run()), None),
    );
    assert_eq!(
        refused,
        Err("only a manager orders a run started again or stopped".to_owned())
    );
    assert_eq!((hands.started(), desk.next()), (Vec::new(), 1));
}

/// A company that names no workflow of the repository in `[[stops]]` of runs.toml has no run stopped, and GitHub is not asked; a start again
/// needs no such word.
///
/// Break: stop a run wherever a manager orders it, or refuse a start again there too.
#[test]
fn a_stop_needs_the_company_s_word() {
    let desk = Desk::new();
    let origin = Origin::with(&[CI]);
    let github = ScriptedGh::new(&[Answer::ok(github_run(&origin.head, &[]))]);
    let hands = Hands::showing(runs());
    let unnamed = || {
        let mut orders = desk.orders(&github, &hands, origin.copies());
        orders.stops = Arc::new(BTreeSet::new);
        orders
    };
    let started = desk.order(unnamed(), BOSS, &ordered(OnRun::Again, Some(run()), None));
    assert_eq!((started, hands.started().len()), (Ok(runs()), 1));
    let orders = unnamed();
    let refused = desk.order(orders, BOSS, &ordered(OnRun::Stop, Some(run()), None));
    assert_eq!(
        refused,
        Err("a run of ada/company is stopped only where `[[stops]]` in runs.toml names its workflow".to_owned())
    );
    assert_eq!(hands.started().len(), 1, "the stop started nothing");
}

/// A stop of a run whose workflow `[[stops]]` doesn't name, as a release's, is refused before anything is cancelled,
/// though its repository names others.
///
/// Break: name repositories alone in `stops`.
#[test]
fn a_stop_of_a_workflow_that_is_not_named_is_refused() {
    let desk = Desk::new();
    let origin = Origin::with(&[CI]);
    let github = ScriptedGh::new(&[Answer::ok(github_run(&origin.head, &[]))]);
    let hands = Hands::showing(runs());
    let mut orders = desk.orders(&github, &hands, origin.copies());
    orders.stops = Arc::new(|| BTreeSet::from([(run().repo, "release.yml".to_owned())]));
    let refused = desk.order(orders, BOSS, &ordered(OnRun::Stop, Some(run()), None));
    assert_eq!(
        refused,
        Err(format!(
            "{} is of ci.yml, which `[[stops]]` in runs.toml doesn't name: its owner stops it",
            run()
        ))
    );
    assert_eq!((hands.started(), desk.next()), (Vec::new(), 1));
}

/// A start again and a stop go by the login the company merges with, which the App's rights don't widen.
///
/// Break: act as whoever starts a workflow.
#[test]
fn an_order_acts_by_the_login_that_merges() {
    let desk = Desk::new();
    let origin = Origin::with(&[CI]);
    let github = ScriptedGh::new(&[Answer::ok(github_run(&origin.head, &[]))]);
    let hands = Hands::showing(runs());
    let seen = desk.order(
        desk.orders(&github, &hands, origin.copies()),
        BOSS,
        &ordered(OnRun::Again, Some(run()), None),
    );
    assert_eq!(seen, Ok(runs()));
    assert_eq!(hands.doers(), [Doer::Account(Account::Owner)]);
}

/// A start again changes who GitHub names as the attempt's starter, so it is refused where a workflow or a script of
/// the head names who started the run, where a workflow or an action of any folder hands the whole context on to a
/// script, where a workflow calls one of another repository, and where the files can't be
/// read; a stop, which changes no starter, ends the same runs.
///
/// Break: start any run again without reading its workflows, look for the variable in `.github/` alone or in one
/// case, look for the field or the whole context in `.github/` alone, or let the whole context pass.
#[test]
fn a_start_again_is_refused_where_its_workflows_read_the_starter_or_go_unread() {
    let starter = "jobs:\n  gate:\n    if: github.Triggering_Actor == 'ada'\n";
    // The variable's name in two pieces, as co's own source holds it.
    let script = format!("test \"${}{}\" = ada\n", "GITHUB_TRIGGERING", "_ACTOR");
    let windows = format!(
        "if ($env:{}{} -eq 'ada') {{ exit 1 }}\n",
        "github_triggering", "_actor"
    );
    let whole = "jobs:\n  gate:\n    env:\n      CTX: ${{ ToJson( github ) }}\n    steps:\n      - run: scripts/gate.py\n";
    let reads = "import json, os\nassert json.loads(os.environ['CTX'])['triggering_actor'] == 'ada'\n";
    let named = "names who started the run";
    let action = "runs:\n  using: composite\n  steps:\n    - run: test \"${{ github.triggering_actor }}\" = ada\n      shell: sh\n";
    let hands_on = "runs:\n  using: node20\n  main: gate.js\n  env:\n    CTX: ${{ toJSON(github) }}\n";
    let cases: [(&[(&str, &str)], &str); 10] = [
        (&[(".github/workflows/ci.yml", starter)], named),
        (&[CI, ("scripts/gate.sh", &script)], named),
        (&[CI, ("scripts/gate.ps1", &windows)], named),
        (&[CI, (".github/actions/gate/action.yml", starter)], named),
        (&[CI, ("tools/gate/action.yml", action)], named),
        (&[CI, ("ci/setup/action.yaml", hands_on)], named),
        (
            &[
                (".github/workflows/ci.yml", whole),
                ("scripts/gate.py", reads),
            ],
            named,
        ),
        (
            &[(
                ".github/workflows/ci.yml",
                "jobs:\n  build:\n    uses: 'eve/tools/.github/workflows/build.yml@main'\n",
            )],
            "another repository",
        ),
        (
            &[(".github/workflows/ci.yml", "jobs: [\n")],
            "can't be read: .github/workflows/ci.yml",
        ),
        (
            &[CI, (".github/workflows/gate.yml", "on: push\0\n")],
            "no text of .github/workflows/gate.yml",
        ),
    ];
    for (files, said) in cases {
        let desk = Desk::new();
        let origin = Origin::with(files);
        let answer = || {
            Answer::ok(github_run(
                &origin.head,
                &[("status", r#""in_progress""#), ("conclusion", "null")],
            ))
        };
        let github = ScriptedGh::new(&[answer(), answer()]);
        let hands = Hands::showing(runs());
        let orders = || desk.orders(&github, &hands, origin.copies());
        let refused =
            desk.order(orders(), BOSS, &ordered(OnRun::Again, Some(run()), None));
        let why = refused.expect_err(said);
        assert!(why.contains(said), "{said}: {why}");
        assert!(hands.started().is_empty(), "{said}");
        let stopped =
            desk.order(orders(), BOSS, &ordered(OnRun::Stop, Some(run()), None));
        assert_eq!(stopped, Ok(runs()), "{said}");
    }

    let desk = Desk::new();
    let origin = Origin::with(&[CI]);
    let github = ScriptedGh::new(&[Answer::ok(github_run(HEAD, &[]))]);
    let hands = Hands::showing(runs());
    let refused = desk.order(
        desk.orders(&github, &hands, origin.copies()),
        BOSS,
        &ordered(OnRun::Again, Some(run()), None),
    );
    let why = refused.expect_err("a head GitHub doesn't serve");
    assert!(why.contains("can't be read"), "{why}");
    assert!(hands.started().is_empty());
}

/// Break: drop any one refusal, and its run starts; or keep the ref GitHub writes behind a workflow path.
#[test]
fn a_run_of_a_fork_one_that_waits_for_a_person_a_deployment_or_one_started_by_hand_takes_no_order()
 {
    let cases: [(&[(&str, &str)], &str); 7] = [
        (
            &[("head_repository", r#"{"full_name": "eve/company"}"#)],
            "another repository",
        ),
        (
            &[("conclusion", r#""action_required""#)],
            "approval of its first run",
        ),
        (
            &[("status", r#""waiting""#), ("conclusion", "null")],
            "an environment's approval",
        ),
        (
            &[("path", r#"".github/workflows/deploy.yml""#)],
            "which deploys",
        ),
        (
            &[("path", r#"".github/workflows/deploy.yml@refs/heads/main""#)],
            "which deploys",
        ),
        (&[("event", r#""workflow_dispatch""#)], "started by hand"),
        (&[("event", r#""repository_dispatch""#)], "started by hand"),
    ];
    for (with, said) in cases {
        let desk = Desk::new();
        let github = ScriptedGh::new(&[Answer::ok(github_run(HEAD, with))]);
        let hands = Hands::showing(runs());
        let refused = desk.order(
            desk.orders(&github, &hands, nowhere()),
            BOSS,
            &ordered(OnRun::Again, Some(run()), None),
        );
        let why = refused.expect_err(said);
        assert!(why.contains(said), "{said}: {why}");
        assert_eq!((hands.started(), desk.next()), (Vec::new(), 1), "{said}");
    }
}

/// Break: take a list of deployments that does not read for an empty one, and a failed deployment is started again.
#[test]
fn no_order_is_taken_while_nobody_can_tell_what_deploys() {
    for does in [OnRun::Again, OnRun::Stop] {
        let desk = Desk::new();
        let github = ScriptedGh::new(&[Answer::ok(github_run(HEAD, &[]))]);
        let hands = Hands::showing(runs());
        let orders = RunOrders {
            deploys: Arc::new(|| None),
            ..desk.orders(&github, &hands, nowhere())
        };
        let refused = desk.order(orders, BOSS, &ordered(does, Some(run()), None));
        let why = refused.expect_err("a refusal");
        assert!(why.contains("deploys.toml does not read"), "{why}");
        assert_eq!((hands.started(), desk.next()), (Vec::new(), 1));
    }
}

/// A stop needs no inputs, so a run started by hand ends on a manager's order like any other.
///
/// Break: refuse every order on a run whose inputs GitHub doesn't tell again.
#[test]
fn a_run_started_by_hand_is_stopped() {
    let desk = Desk::new();
    let github = ScriptedGh::new(&[Answer::ok(github_run(
        HEAD,
        &[
            ("event", r#""workflow_dispatch""#),
            ("status", r#""in_progress""#),
            ("conclusion", "null"),
        ],
    ))]);
    let hands = Hands::showing(runs());
    assert_eq!(
        desk.order(
            desk.orders(&github, &hands, nowhere()),
            BOSS,
            &ordered(OnRun::Stop, Some(run()), None)
        ),
        Ok(runs())
    );
    assert_eq!(hands.started().len(), 1);
}

/// A program that names GitHub's field, as co's own code does, reads nothing from a run, nor does a workflow that names it
/// in a comment or a title, so its repository's runs start again.
///
/// Breaks: look for the field in every file of the head, or in the workflows' text.
#[test]
fn a_start_again_goes_where_only_a_program_or_a_comment_names_the_field() {
    let desk = Desk::new();
    let speaks = format!(
        "# No job reads {}{} or toJSON(github).\nname: Greets the triggering_actor\n",
        "GITHUB_TRIGGERING", "_ACTOR"
    );
    let origin = Origin::with(&[
        CI,
        (".github/workflows/greet.yml", &speaks),
        (
            "src/runs.rs",
            "struct Run {\n    triggering_actor: String,\n}\n",
        ),
    ]);
    let github = ScriptedGh::new(&[Answer::ok(github_run(&origin.head, &[]))]);
    let hands = Hands::showing(runs());
    let seen = desk.order(
        desk.orders(&github, &hands, origin.copies()),
        BOSS,
        &ordered(OnRun::Again, Some(run()), None),
    );
    assert_eq!(seen, Ok(runs()));
}

/// Break: take the order's own link over the message's, and an answer to one ask stops another run; or take a message
/// sent to another member.
#[test]
fn an_order_in_answer_to_a_message_acts_on_the_run_that_message_names() {
    let desk = Desk::new();
    let github = ScriptedGh::new(&[Answer::ok(github_run(HEAD, &[]))]);
    let hands = Hands::showing(Seen::Done {
        link: None,
        by: None,
    });
    let asked = desk.send(ME, "boss", &format!("Please stop {RUN}: it hangs."));
    let other: RunRef = "https://github.com/ada/company/actions/runs/8"
        .parse()
        .expect("a run");
    let orders = || desk.orders(&github, &hands, nowhere());
    let refused = desk.order(
        orders(),
        BOSS,
        &ordered(OnRun::Stop, Some(other), Some(asked)),
    );
    assert!(refused.expect_err("another run").contains("not for"));
    assert!(hands.started().is_empty());

    let done = desk.order(orders(), BOSS, &ordered(OnRun::Stop, None, Some(asked)));
    assert_eq!(
        done,
        Ok(Seen::Done {
            link: None,
            by: None
        })
    );
    assert!(
        matches!(hands.started()[..], [Act::Cancel { ref run, attempt: 2, .. }] if *run == self::run())
    );

    let none = desk.send(ME, "boss", "Please stop the hanging run.");
    let refused = desk.order(orders(), BOSS, &ordered(OnRun::Stop, None, Some(none)));
    assert!(refused.expect_err("no run").contains("names no run"));

    let elsewhere = desk.send(ME, "lead-1", &format!("Please stop {RUN}."));
    let refused =
        desk.order(orders(), BOSS, &ordered(OnRun::Stop, None, Some(elsewhere)));
    assert!(
        refused
            .expect_err("not the boss's")
            .contains("was not sent to you")
    );
    assert_eq!(hands.started().len(), 1);
}

/// Break: let a second order on the run start while the first has no end, or leave the first open once GitHub shows
/// what became of it.
#[test]
fn a_second_order_on_a_run_waits_for_the_first_to_end() {
    let desk = Desk::new();
    let origin = Origin::with(&[CI]);
    let github = ScriptedGh::new(&[Answer::ok(github_run(&origin.head, &[]))]);
    let hands = Hands::showing(unknown());
    let orders = || desk.orders(&github, &hands, origin.copies());
    assert_eq!(
        desk.order(orders(), BOSS, &ordered(OnRun::Again, Some(run()), None)),
        Ok(unknown())
    );
    assert_eq!(desk.open_orders(), [1]);

    let busy = desk.order(orders(), BOSS, &ordered(OnRun::Stop, Some(run()), None));
    assert!(busy.expect_err("the first is open").contains("order 1"));
    assert_eq!(hands.started().len(), 1);

    hands.shows(runs());
    assert_eq!(
        desk.order(orders(), BOSS, &ordered(OnRun::Stop, Some(run()), None)),
        Ok(runs())
    );
    assert_eq!(
        (desk.open_orders(), desk.next(), hands.started().len()),
        (Vec::new(), 3, 2)
    );
}
