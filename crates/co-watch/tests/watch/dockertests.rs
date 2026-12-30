//! The check that removes what tests of closed tasks left in Docker: what goes, and all that stays.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fs,
    sync::{
        Arc,
        Mutex,
    },
    time::Duration,
};

use co_core::{
    Build,
    Command,
    CommandRunner,
    Done,
    Env,
    Home,
    RunError,
};
use co_docker::Labels;
use co_fixtures::{
    github::FakeGitHub,
    tasks::{
        TaskFolder,
        session,
        step,
    },
};
use co_store::{
    store::ReadStore,
    task::Step,
};
use co_watch::{
    checks::{
        Check,
        Checks,
        ChecksTold,
        LabelsNow,
        OwnChecks,
        OwnCosts,
        TestsOf,
    },
    dockerkeep::DockerNews,
    duty::Duty as _,
};
use jiff::{
    SignedDuration,
    Timestamp,
};

use crate::duties::store_id;

/// What Docker holds, what it was asked, and what it was told to remove.
#[derive(Default)]
struct Held {
    /// Each container's `inspect`, by its id.
    containers: BTreeMap<String, String>,
    /// The labels of each image, by its id.
    images: BTreeMap<String, String>,
    /// The ids it does not remove.
    refuses: BTreeSet<String>,
    /// Whether it lists something else than containers.
    broken: bool,
    asked: Vec<String>,
    gone: Vec<String>,
}

/// A Docker of the test's own.
#[derive(Clone, Default)]
struct Docker(Arc<Mutex<Held>>);

impl Docker {
    fn held<T>(&self, read: impl FnOnce(&mut Held) -> T) -> T {
        read(&mut self.0.lock().expect("what it holds"))
    }
}

impl CommandRunner for Docker {
    fn run(&self, command: &Command) -> Result<Done, RunError> {
        let words = command.argv();
        // `docker --config <folder> --host <socket>`, then what it is asked.
        assert!(
            words[4].ends_with("docker.sock"),
            "another Docker: {words:?}"
        );
        let asked: Vec<&str> = words[5..].iter().map(String::as_str).collect();
        let said = self.held(|held| {
            held.asked.push(asked.join(" "));
            match asked.as_slice() {
                ["ps", ..] if held.broken => Some("a table".to_owned()),
                ["ps", ..] => {
                    Some(held.containers.keys().map(|id| format!("{id}\n")).collect())
                }
                ["container", "inspect", "--", id] => held.containers.get(*id).cloned(),
                ["image", "inspect", "--", id] => held.images.get(*id).cloned(),
                ["container", "rm", id] if !held.refuses.contains(*id) => {
                    held.containers.remove(*id);
                    held.gone.push((*id).to_owned());
                    Some(String::new())
                }
                ["info", ..] => Some("6.8.0".to_owned()),
                _ => None,
            }
        });
        Ok(Done {
            program: "docker".to_owned(),
            code: Some(i32::from(said.is_none())),
            signal: None,
            stdout: said.unwrap_or_default().into_bytes(),
            stderr: b"it is in use".to_vec(),
        })
    }
}

/// A company with the task T-0001, closed, and T-0002, open, whose tests left containers.
struct Company {
    tasks: TaskFolder,
    docker: Docker,
    /// When T-0001 was closed.
    closed: Timestamp,
}

/// An image without a label.
const PLAIN: &str = "plain";

impl Company {
    fn new() -> Company {
        let tasks = TaskFolder::open();
        let lead = session("local_lead");
        for title in ["Closed", "Open"] {
            tasks.create(title, &lead);
        }
        let company = Company {
            docker: Docker::default(),
            closed: Timestamp::UNIX_EPOCH,
            tasks,
        };
        company.docker.held(|held| {
            let image = r#"[{"Config":{"Labels":null}}]"#;
            held.images.insert(PLAIN.to_owned(), image.to_owned());
        });
        company.steps(Step::Done)
    }

    /// T-0001 takes `step`.
    fn steps(mut self, next: Step) -> Company {
        let lead = session("local_lead");
        let taken =
            self.tasks
                .append("T-0001", &lead, step(next, "finished: tried"), None);
        let taken = taken.expect("a step");
        self.closed = Timestamp::from(taken.steps.last().expect("the step").at);
        self
    }

    /// The container `name` with `labels`, written as JSON, off [`PLAIN`]; its id ends in `number`.
    fn container(&self, number: u8, name: &str, status: &str, labels: &str) -> String {
        let id = format!("{number:064x}");
        let text = format!(
            r#"[{{"Name":"/{name}","Image":"{PLAIN}","State":{{"Status":"{status}"}},"Config":{{"Image":"postgres:18","Env":["PASSWORD=hush"],"Labels":{{{labels}}}}}}}]"#
        );
        self.docker
            .held(|held| held.containers.insert(id.clone(), text));
        id
    }

    /// The container `id` was made from the image `image`.
    fn off(&self, id: &str, image: &str) {
        let made_from = |image: &str| format!(r#""Image":"{image}","State""#);
        self.docker.held(|held| {
            let text = held.containers.get_mut(id).expect("the container");
            *text = text.replace(&made_from(PLAIN), &made_from(image));
        });
    }

    /// One pass of the check `hours` after T-0001 was closed: what it tells, and why it failed.
    fn looks(&self, hours: i64, removes: bool) -> (Vec<String>, Option<String>) {
        let labels = Labels {
            test_of: "test-of".to_owned(),
            keep: "keep".to_owned(),
            member: None,
        };
        self.looks_by(Some(labels), hours, removes)
    }

    /// The same, where the company gives `labels`.
    fn looks_by(
        &self,
        labels: Option<Labels>,
        hours: i64,
        removes: bool,
    ) -> (Vec<String>, Option<String>) {
        let mut duty = self.duty(Box::new(move || Ok(labels.clone())), removes);
        let now = self.closed + SignedDuration::from_hours(hours);
        let tells = duty.pass(&mut ChecksTold::default(), now).expect("a pass");
        let told = tells.into_iter().map(|tell| tell.text).collect();
        (told, duty.tried()[0].failed.clone())
    }

    /// The check, by the labels that `labels` reads at each look.
    fn duty(&self, labels: LabelsNow, removes: bool) -> Checks<Docker> {
        let build = tempfile::tempdir().expect("a build");
        let row = format!(
            "[[check]]\nname = \"tests\"\nevery = \"1d\"\nto = \"team-lead\"\n\
             docker_tests = {{ closed_for = \"24h\", removes = {removes} }}\n"
        );
        fs::write(build.path().join("checks.toml"), row).expect("the row");
        let checks = Check::all(&Build::at(build.path().to_owned())).expect("the check");
        let tests = TestsOf {
            home: Home::at("/home/ada"),
            store: Arc::new(ReadStore::folder(self.tasks.root())),
            labels,
        };
        let (news, heard) = DockerNews::of();
        news.answered();
        let duty = Checks::new(
            checks,
            build.path().to_owned(),
            self.docker.clone(),
            Env::current(),
            OwnChecks {
                tests,
                costs: Box::new(OwnCosts::of(&Home::at("/nowhere"), &store_id('0'))),
                github: Arc::new(FakeGitHub::default()),
            },
        );
        duty.hearing(Some(heard))
    }

    /// The ids of the containers that went.
    fn gone(&self) -> Vec<String> {
        self.docker.held(|held| held.gone.clone())
    }
}

const OF_CLOSED: &str = r#""test-of":"T-0001""#;

/// Breaks: remove a container's volumes with it; take the label's presence for enough, or a task nobody knows for a
/// closed one; leave out the other label; or keep a container for one state alone, `running`.
#[test]
fn a_stopped_container_of_a_closed_task_goes_and_all_else_stays() {
    let company = Company::new();
    let goes = [
        company.container(1, "left", "exited", OF_CLOSED),
        company.container(2, "unstarted", "created", OF_CLOSED),
    ];
    company.container(3, "runs", "running", OF_CLOSED);
    company.container(
        4,
        "stays",
        "exited",
        &format!(r#"{OF_CLOSED},"keep":"for the talk""#),
    );
    company.container(5, "open", "exited", r#""test-of":"T-0002""#);
    company.container(6, "unknown", "exited", r#""test-of":"T-0099""#);
    company.container(7, "no task", "exited", r#""test-of":"../T-0001""#);
    company.container(8, "unlabelled", "exited", "");
    company.container(9, "empty", "exited", r#""test-of":"""#);
    for (number, state) in (10..).zip(["paused", "restarting", "removing"]) {
        company.container(number, "busy", state, OF_CLOSED);
    }

    let (told, failed) = company.looks(24, true);

    assert_eq!(failed, None);
    assert_eq!(
        told,
        [
            "Removed the container left (postgres:18) of T-0001.\nRemoved the container unstarted (postgres:18) of T-0001."
        ]
    );
    assert_eq!(company.gone(), goes);
    let asked = company.docker.held(|held| held.asked.clone());
    let kinds: BTreeSet<&str> = asked
        .iter()
        .filter_map(|asked| asked.split(' ').next())
        .collect();
    assert_eq!(
        kinds,
        BTreeSet::from(["container", "image", "ps"]),
        "{asked:?}"
    );
    let removals = asked.iter().filter(|asked| asked.contains(" rm "));
    assert!(
        removals.eq(&goes.map(|id| format!("container rm {id}"))),
        "{asked:?}"
    );
}

/// Break: count from the first closing.
#[test]
fn a_task_counts_as_closed_a_day_after_its_last_closing() {
    let company = Company::new();
    company.container(1, "left", "exited", OF_CLOSED);
    company.tasks.clock().pass(Duration::from_secs(48 * 3600));
    let company = company.steps(Step::Execution);
    assert_eq!(company.looks(48, true), (Vec::new(), None));
    let company = company.steps(Step::Done);
    assert_eq!(company.looks(23, true), (Vec::new(), None));
    assert_eq!(company.looks(24, true).0.len(), 1);
}

/// Break: look at the container's own labels alone.
#[test]
fn a_label_that_came_with_the_image_removes_nothing() {
    let company = Company::new();
    let image = format!(r#"[{{"Config":{{"Labels":{{{OF_CLOSED}}}}}}}]"#);
    company
        .docker
        .held(|held| held.images.insert("labelled".to_owned(), image));
    company.off(
        &company.container(1, "theirs", "exited", OF_CLOSED),
        "labelled",
    );
    company.off(
        &company.container(2, "orphan", "exited", OF_CLOSED),
        "no such image",
    );
    let (told, _) = company.looks(24, true);
    assert_eq!(
        told,
        [
            "Kept the container theirs (postgres:18) of T-0001: the label came with its image.\nKept the container orphan \
          (postgres:18) of T-0001: its image is gone, so nobody can tell whether the label is its own."
        ]
    );
    assert_eq!(company.gone(), Vec::<String>::new());
}

/// Breaks: end at the first refusal, and the rest stays; or drop what went before a fault.
#[test]
fn one_that_docker_does_not_remove_is_told_and_the_rest_go() {
    let company = Company::new();
    let held = company.container(1, "held", "exited", OF_CLOSED);
    company.container(2, "left", "exited", OF_CLOSED);
    company.docker.held(|docker| docker.refuses.insert(held));
    let (told, failed) = company.looks(24, true);
    assert_eq!(failed, None);
    assert!(
        told[0].starts_with("Docker kept the container held (postgres:18) of T-0001: "),
        "{told:?}"
    );
    assert!(
        told[0].ends_with("\nRemoved the container left (postgres:18) of T-0001."),
        "{told:?}"
    );

    company.container(3, "next", "exited", OF_CLOSED);
    company.docker.held(|docker| docker.refuses.clear());
    let odd = format!("{:064x}", 4);
    company
        .docker
        .held(|docker| docker.containers.insert(odd, "no container".to_owned()));
    let (told, _) = company.looks(24, true);
    assert!(told[0].contains("Removed the container next"), "{told:?}");
    assert!(
        told[0].contains("\nThen it stopped: Docker's answer does not read"),
        "{told:?}"
    );
}

/// Break: remove first and ask whether it may after.
#[test]
fn a_check_that_only_says_removes_nothing() {
    let company = Company::new();
    company.container(1, "left", "exited", OF_CLOSED);
    let (told, _) = company.looks(24, false);
    assert_eq!(
        told,
        ["Would remove the container left (postgres:18) of T-0001."]
    );
    assert_eq!(company.gone(), Vec::<String>::new());
}

/// Breaks: take a list that does not read for an empty one, or a task that does not read for an unknown one.
#[test]
fn a_list_or_a_task_that_does_not_read_is_a_failed_check() {
    let company = Company::new();
    company.container(1, "left", "exited", OF_CLOSED);
    company.docker.held(|docker| docker.broken = true);
    assert!(
        company
            .looks(24, true)
            .1
            .is_some_and(|why| why.contains("no id"))
    );
    company.docker.held(|docker| docker.broken = false);
    fs::write(
        company.tasks.root().join("T-0001/events.jsonl"),
        "no event\n",
    )
    .expect("a broken log");
    assert!(
        company
            .looks(24, true)
            .1
            .is_some_and(|why| why.contains("events.jsonl"))
    );
    assert_eq!(company.gone(), Vec::<String>::new());
}

/// Break: take a company without labels for one whose tests leave nothing, and nobody learns that none is removed.
#[test]
fn a_company_that_gives_no_labels_has_a_failed_check() {
    let company = Company::new();
    company.container(1, "left", "exited", OF_CLOSED);
    let (told, failed) = company.looks_by(None, 24, true);
    assert!(told.is_empty(), "{told:?}");
    let why = failed.expect("a failure");
    assert!(
        why.contains("needs the labels of `[container]` in shell.toml"),
        "{why}"
    );
    assert!(company.docker.held(|held| held.asked.is_empty()));
}

/// Break: read the labels once as the check starts, and it goes on failing after the company gave them.
#[test]
fn labels_given_later_count_from_the_next_look() {
    let company = Company::new();
    let labels = Labels {
        test_of: "test-of".to_owned(),
        keep: "keep".to_owned(),
        member: None,
    };
    let given = Arc::new(Mutex::new(None));
    let read = Arc::clone(&given);
    let mut duty = company.duty(
        Box::new(move || Ok(read.lock().expect("the labels").clone())),
        false,
    );
    let mut told = ChecksTold::default();
    let now = company.closed + SignedDuration::from_hours(25);

    duty.pass(&mut told, now).expect("a pass");
    assert!(duty.tried()[0].failed.is_some(), "no labels");

    *given.lock().expect("the labels") = Some(labels);
    duty.pass(&mut told, now + SignedDuration::from_hours(25))
        .expect("a pass");
    assert_eq!(duty.tried()[0].failed, None);
}

/// Break: let it run where nobody keeps Docker's machine, and a daemon over a copy of the store removes real containers.
#[test]
fn it_waits_where_nothing_is_heard_of_docker() {
    let company = Company::new();
    let build = tempfile::tempdir().expect("a build");
    let row = "[[check]]\nname = \"tests\"\nevery = \"1d\"\nto = \"team-lead\"\n\
               docker_tests = { closed_for = \"24h\", removes = true }\n";
    fs::write(build.path().join("checks.toml"), row).expect("the row");
    let checks = Check::all(&Build::at(build.path().to_owned())).expect("the check");
    let tests = TestsOf {
        home: Home::at("/home/ada"),
        store: Arc::new(ReadStore::folder(company.tasks.root())),
        labels: Box::new(|| Ok(None)),
    };
    let mut duty = Checks::new(
        checks,
        build.path().to_owned(),
        company.docker.clone(),
        Env::current(),
        OwnChecks {
            tests,
            costs: Box::new(OwnCosts::of(&Home::at("/nowhere"), &store_id('0'))),
            github: Arc::new(FakeGitHub::default()),
        },
    );
    let tells = duty
        .pass(&mut ChecksTold::default(), Timestamp::now())
        .expect("a pass");
    assert!(tells.is_empty() && duty.tried().is_empty());
    assert!(company.docker.held(|held| held.asked.is_empty()));
}
