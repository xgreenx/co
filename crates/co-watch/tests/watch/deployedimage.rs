//! The check of a deployed image: over a cluster whose three values hold, it tells nothing. Each case changes one part and
//! is told in a line.

use std::{
    collections::BTreeMap,
    fs,
    sync::Arc,
};

use co_core::{
    Build,
    Command,
    CommandRunner,
    Conclusion,
    Done,
    Env,
    Home,
    PrState,
    RunError,
    Sha,
};
use co_fixtures::github::FakeGitHub;
use co_github::{
    ActionsRun,
    JobAttempt,
    Opened,
    RunEvent,
    RunStatus,
};
use co_store::store::ReadStore;
use co_watch::{
    checks::{
        Check,
        Checks,
        ChecksTold,
        OwnChecks,
        OwnCosts,
        TestsOf,
    },
    duty::Duty as _,
};
use jiff::{
    SignedDuration,
    Timestamp,
};

use crate::duties::store_id;

const ROW: &str = r#"
[[check]]
name = "oven"
every = "72h"
to = "manager"

[check.deployed_image]
called = "The oven's screen"
pods = { context = "staging", namespace = "kitchen", deployment = "oven" }
ecr = { repository = "oven", profile = "reads", region = "eu-central-1" }
build = { repo = "ada/oven", workflow = ".github/workflows/oven.yml", base = "oven/Dockerfile", program = "Google Chrome" }
within = { next_base = "192h", merge = "72h", roll = "24h" }
"#;
const HEADING: &str = "The oven's screen:\n";
const REPO: &str = "ada/oven";
const CHROME: &str = "158.0.8127.36";
const NEWER: &str = "158.0.8127.100";
const NEW: &str = "sha256:aaaaaaaa";
const OLD: &str = "sha256:bbbbbbbb";
/// The commits the images were built at, and the heads of the two pull requests that move the base.
const SERVED: &str = "5555555555555555555555555555555555555555";
const OLDER: &str = "0000000000000000000000000000000000000000";
const BASE: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const NEXT_BASE: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

/// The moment of the look.
fn now() -> Timestamp {
    "2026-12-08T12:00:00Z".parse().expect("a time")
}

/// The moment so many hours before the look.
fn ago(hours: i64) -> Timestamp {
    now() - SignedDuration::from_hours(hours)
}

/// So many days, in hours.
const fn days(days: i64) -> i64 {
    days * 24
}

fn sha(commit: &str) -> Sha {
    commit.parse().expect("a commit")
}

/// An image of the registry.
#[derive(Clone)]
struct Pushed {
    digest: &'static str,
    tags: Vec<&'static str>,
    at: Timestamp,
}

impl Pushed {
    fn new(digest: &'static str, commit: &'static str, at: Timestamp) -> Pushed {
        Pushed {
            digest,
            tags: vec![commit],
            at,
        }
    }
}

/// An open pull request that moves the base, opened so many hours ago.
fn open(number: u8, head: &str, hours: i64) -> Opened {
    Opened {
        pr: format!("https://github.com/{REPO}/pull/{number}")
            .parse()
            .expect("a link"),
        head: sha(head),
        state: PrState::Open,
        opened: ago(hours),
        merged: None,
        paths: vec!["README.md".to_owned(), "oven/Dockerfile".to_owned()],
    }
}

/// `pr`, merged so many hours ago.
fn merged(pr: Opened, hours: i64) -> Opened {
    Opened {
        state: PrState::Merged,
        merged: Some(ago(hours)),
        ..pr
    }
}

/// `pr`, closed without a merge.
fn closed(pr: Opened) -> Opened {
    Opened {
        state: PrState::Closed,
        ..pr
    }
}

/// The cluster and the registry, and the repository that the image is built in.
#[derive(Clone)]
struct Staging {
    /// The digest each pod runs.
    pods: Vec<&'static str>,
    /// The registry's images; none when `aws` does not answer.
    images: Option<Vec<Pushed>>,
    /// Dependabot's pull requests; none when GitHub does not answer.
    prs: Option<Vec<Opened>>,
    /// What the build at each commit prints; a commit not here has no run.
    builds: BTreeMap<&'static str, String>,
}

impl CommandRunner for Staging {
    fn run(&self, command: &Command) -> Result<Done, RunError> {
        let words: Vec<&str> = command.argv().iter().map(String::as_str).collect();
        let said = match words[..] {
            [
                "kubectl",
                "--context",
                "staging",
                "-n",
                "kitchen",
                "get",
                "replicasets",
                "-o",
                "json",
            ] => Some(Staging::replica_sets()),
            [
                "kubectl",
                "--context",
                "staging",
                "-n",
                "kitchen",
                "get",
                "pods",
                "-o",
                "json",
            ] => Some(self.pod_list()),
            ["aws", "ecr", "describe-images", ..] => {
                self.images.as_deref().map(Staging::image_list)
            }
            _ => panic!("another call: {words:?}"),
        };
        Ok(Done {
            program: words[0].to_owned(),
            code: Some(if said.is_some() { 0 } else { 255 }),
            signal: None,
            stdout: said.unwrap_or_default().into_bytes(),
            stderr: b"no session for 123456789012 at https://sign.in/?key=1".to_vec(),
        })
    }
}

impl Staging {
    /// The newest image is served, and it holds the version of the base merged two days ago.
    fn sound() -> Staging {
        Staging {
            pods: vec![NEW, NEW],
            images: Some(vec![
                Pushed::new(OLD, OLDER, ago(days(30))),
                Pushed::new(NEW, SERVED, ago(days(5))),
            ]),
            prs: Some(vec![merged(open(1, BASE, days(4)), days(2))]),
            builds: [SERVED, OLDER, BASE, NEXT_BASE]
                .map(|commit| (commit, format!("check\tGoogle Chrome {CHROME} \n")))
                .into(),
        }
    }

    /// With `prs` as Dependabot's.
    fn prs(self, prs: impl IntoIterator<Item = Opened>) -> Staging {
        Staging {
            prs: Some(prs.into_iter().collect()),
            ..self
        }
    }

    /// With the build at `commit` printing `log`.
    fn built(mut self, commit: &'static str, log: &str) -> Staging {
        self.builds.insert(commit, log.to_owned());
        self
    }

    /// With the build at `commit` printing a newer version.
    fn newer(self, commit: &'static str) -> Staging {
        self.built(commit, &format!("Google Chrome {NEWER}\n"))
    }

    fn replica_sets() -> String {
        let set = |name: &str, created: Timestamp| {
            format!(
                r#"{{"metadata": {{"name": "{name}", "creationTimestamp": "{created}",
                    "ownerReferences": [{{"kind": "Deployment", "name": "oven"}}]}}}}"#
            )
        };
        format!(
            r#"{{"items": [{}, {}]}}"#,
            set("new", ago(1)),
            set("old", ago(days(9)))
        )
    }

    fn pod_list(&self) -> String {
        let pod = |set: &str, digest: &str| {
            format!(
                r#"{{"metadata": {{"name": "p", "ownerReferences": [{{"kind": "ReplicaSet", "name": "{set}"}}]}},
                    "status": {{"containerStatuses": [{{"imageID": "registry/x@{digest}"}}]}}}}"#
            )
        };
        let mut pods: Vec<String> =
            self.pods.iter().map(|digest| pod("new", digest)).collect();
        // A pod of an older ReplicaSet, which is on its way out.
        pods.push(pod("old", "sha256:dddddddd"));
        format!(r#"{{"items": [{}]}}"#, pods.join(", "))
    }

    fn image_list(images: &[Pushed]) -> String {
        let rows: Vec<String> = images
            .iter()
            .map(|Pushed { digest, tags, at }| {
                format!(r#"{{"imageDigest": "{digest}", "imageTags": {tags:?}, "imagePushedAt": "{at}"}}"#)
            })
            .collect();
        format!(r#"{{"imageDetails": [{}]}}"#, rows.join(", "))
    }

    /// GitHub's side. Each build has an older run of the workflow, a newer one of another, a skipped job, whose log is not
    /// there, and an earlier attempt that printed another version.
    fn github(&self) -> FakeGitHub {
        let mut github = FakeGitHub::default();
        if let Some(prs) = &self.prs {
            let of = (REPO.to_owned(), "app/dependabot".to_owned());
            github.opened.insert(of, prs.clone());
        }
        for (id, (commit, log)) in (10..).step_by(10).zip(&self.builds) {
            let run = |id: u64, path: &str| ActionsRun {
                path: path.to_owned(),
                head_repo: REPO.to_owned(),
                head_branch: "main".to_owned(),
                head_sha: sha(commit),
                status: RunStatus::Completed,
                conclusion: Some(Conclusion::Success),
                event: RunEvent::Other,
                id,
                attempt: 2,
            };
            let workflow = ".github/workflows/oven.yml";
            let runs = vec![
                run(id + 2, ".github/workflows/ci.yml"),
                run(id + 1, workflow),
                run(id, workflow),
            ];
            github
                .head_runs_at
                .insert((REPO.to_owned(), (*commit).to_owned()), runs);
            let job = |id, attempt, conclusion| JobAttempt {
                id,
                name: "Build".to_owned(),
                attempt,
                machine: true,
                status: RunStatus::Completed,
                conclusion: Some(conclusion),
                started: None,
                ended: None,
            };
            let jobs = vec![
                job(id + 3, 1, Conclusion::Failure),
                job(id + 4, 2, Conclusion::Skipped),
                job(id + 5, 2, Conclusion::Success),
            ];
            github.attempts.insert((REPO.to_owned(), id + 1), jobs);
            let logs = &mut github.logs;
            logs.insert(
                (REPO.to_owned(), id + 3),
                "Google Chrome 1.2.3.4\n".to_owned(),
            );
            logs.insert((REPO.to_owned(), id + 5), log.clone());
        }
        github
    }

    /// What the check tells; nothing where each value holds.
    fn told(&self) -> String {
        let root = tempfile::tempdir().expect("a build");
        fs::write(root.path().join("checks.toml"), ROW).expect("the row");
        let own = OwnChecks {
            tests: TestsOf {
                home: Home::at("/nowhere"),
                store: Arc::new(ReadStore::folder("/nowhere")),
                labels: Box::new(|| Ok(None)),
            },
            costs: Box::new(OwnCosts::of(&Home::at("/nowhere"), &store_id('0'))),
            github: Arc::new(self.github()),
        };
        let checks = Check::all(&Build::at(root.path())).expect("the check");
        let mut duty = Checks::new(
            checks,
            root.path().to_owned(),
            self.clone(),
            Env::current(),
            own,
        );
        let told = duty
            .pass(&mut ChecksTold::default(), now())
            .expect("a pass");
        assert_eq!(duty.tried()[0].failed, None);
        told.into_iter().map(|tell| tell.text).collect()
    }

    /// Checks that each value holds.
    #[track_caller]
    fn holds(&self) {
        assert_eq!(self.told(), "");
    }

    /// Checks that `lines` are told, and no other.
    #[track_caller]
    fn tells(&self, lines: &[&str]) {
        let lines: Vec<String> = lines.iter().map(|line| format!("- {line}")).collect();
        assert_eq!(self.told(), format!("{HEADING}{}", lines.join("\n")));
    }
}

/// The line on pull request `number`, whose newer version the pods do not run.
fn waits(number: u8) -> String {
    format!(
        "Google Chrome: the pods run {CHROME}; https://github.com/{REPO}/pull/{number} brought {NEWER}"
    )
}

/// Break: give each older image a day of its own, and an image nobody serves is hidden by the next push.
#[test]
fn the_newest_image_has_a_day_to_reach_the_pods() {
    Staging::sound().holds();
    let unserved = |images: Vec<Pushed>| Staging {
        pods: vec![OLD],
        images: Some(images),
        ..Staging::sound()
    };
    let old = Pushed::new(OLD, OLDER, ago(days(9)));
    unserved(vec![old.clone(), Pushed::new(NEW, SERVED, ago(23))]).holds();

    let late = Pushed::new(NEW, SERVED, ago(25));
    let line = format!(
        "image: the pods run {OLD}; {NEW} was pushed at {}",
        late.at.strftime("%Y-%m-%d %H:%MZ")
    );
    unserved(vec![old.clone(), late.clone()]).tells(&[&line]);
    unserved(vec![
        old,
        late,
        Pushed::new("sha256:cccccccc", SERVED, ago(1)),
    ])
    .tells(&[&line]);
}

/// Break: take an image the registry lacks for the newest one.
#[test]
fn an_image_the_registry_does_not_hold_is_told() {
    let staging = Staging {
        images: Some(vec![Pushed::new(OLD, OLDER, ago(1))]),
        ..Staging::sound()
    };
    staging.tells(&[
        &format!("image: the pods run {NEW}, which the registry does not hold"),
        &format!("Google Chrome: does not read: {NEW} has 0 tags in the registry"),
    ]);
}

/// Break: count a PR that moves another file, and base PRs that stopped are never told.
#[test]
fn the_next_base_pr_has_8_days_to_come() {
    let last = |hours| merged(open(1, BASE, hours), days(2));
    Staging::sound().prs([last(days(8) - 1)]).holds();
    let late = last(days(8));
    let line = format!(
        "base: Dependabot opened the last, https://github.com/ada/oven/pull/1, at {}",
        late.opened.strftime("%Y-%m-%d %H:%MZ")
    );
    Staging::sound().prs([late]).tells(&[&line]);
    let of_another_file = Opened {
        paths: vec!["package.json".to_owned()],
        ..open(1, BASE, 1)
    };
    Staging::sound()
        .prs([of_another_file])
        .tells(&["base: Dependabot opened none"]);
}

/// Breaks: take a list that was cut for all there is, and it is told that none was opened, or that nothing is due.
#[test]
fn what_only_older_pull_requests_would_say_does_not_read() {
    let other = |number: usize| Opened {
        paths: vec!["package.json".to_owned()],
        ..open(u8::try_from(number).expect("a number"), BASE, 1)
    };
    let why = "does not read: none of Dependabot's newest 20 says it, and older ones are not read";
    let lines = [format!("base: {why}"), format!("Google Chrome: {why}")];
    Staging::sound()
        .prs((1..=Opened::MOST).map(other))
        .tells(&lines.each_ref().map(String::as_str));

    let with =
        |base: Opened| Staging::sound().prs((2..=Opened::MOST).map(other).chain([base]));
    with(open(1, BASE, 1)).tells(&[&lines[1]]);
    with(open(1, BASE, days(4))).holds();
}

/// Break: compare the versions as text, and 158.0.8127.4 passes for newer than 158.0.8127.36.
#[test]
fn a_base_prs_chrome_has_3_days_and_a_merged_ones_a_day() {
    let base = |hours| open(1, BASE, hours);
    for (in_time, due) in [
        (base(71), base(72)),
        (merged(base(days(7)), 23), merged(base(days(7)), 24)),
    ] {
        Staging::sound().prs([in_time]).newer(BASE).holds();
        Staging::sound().prs([due]).newer(BASE).tells(&[&waits(1)]);
    }
    for brought in ["158.0.8127.4", "99.0.9000.99"] {
        let log = format!("Google Chrome {brought}\n");
        Staging::sound()
            .prs([base(days(4))])
            .built(BASE, &log)
            .holds();
    }
}

/// Break: let the newest base PR alone decide, and one that is closed or still in its time hides the Chrome before it.
#[test]
fn the_newest_due_base_pr_with_a_chrome_decides() {
    let next = |hours| open(2, NEXT_BASE, hours);
    let replaced = Staging::sound().prs([next(1), closed(open(1, BASE, 73))]);
    replaced.newer(BASE).newer(NEXT_BASE).tells(&[&waits(1)]);

    let before = merged(open(1, BASE, days(9)), days(8));
    let without_image = || {
        Staging::sound()
            .prs([closed(next(days(7))), before.clone()])
            .built(NEXT_BASE, "red\n")
    };
    without_image().holds();
    without_image().newer(BASE).tells(&[&waits(1)]);

    let both = || Staging::sound().prs([open(1, BASE, days(9)), next(days(4))]);
    both().built(BASE, "red\n").holds();
    both().newer(NEXT_BASE).tells(&[&waits(2)]);
}

/// Break: end at the first program that does not answer, and the values that read are not told; or print its words
/// whole, and an account and an address with a key go into a message.
#[test]
fn what_does_not_answer_is_told_and_the_other_values_are_still_read() {
    const EXPIRED: &str = "aws exited Some(255): no session for <removed> at <removed>";
    const GONE: &str = "`no pull requests of app/dependabot in ada/oven` failed: gh: Not Found (HTTP 404)";
    let due = || Staging::sound().prs([open(1, BASE, days(4))]);
    Staging {
        images: None,
        ..due()
    }
    .tells(&[
        &format!("image: does not read: {EXPIRED}"),
        &format!("Google Chrome: does not read: {EXPIRED}"),
    ]);
    Staging { prs: None, ..due() }.tells(&[
        &format!("base: does not read: {GONE}"),
        &format!("Google Chrome: does not read: {GONE}"),
    ]);
}

/// Break: take the first of two images, tags or versions, and the check says a value holds that it does not know.
#[test]
fn a_part_that_is_not_one_is_told() {
    let due = || Staging::sound().prs([open(1, BASE, days(4))]);
    for (pods, why) in [
        (vec![NEW, OLD], "the pods run 2 images"),
        (vec![], "oven has no pod"),
    ] {
        Staging { pods, ..due() }.tells(&[
            &format!("image: does not read: {why}"),
            &format!("Google Chrome: does not read: {why}"),
        ]);
    }

    let two_tags = Pushed {
        tags: vec![SERVED, OLDER],
        ..Pushed::new(NEW, SERVED, ago(days(5)))
    };
    let mut no_run = due();
    no_run.builds.remove(BASE);
    for (staging, why) in [
        (
            Staging {
                images: Some(vec![two_tags]),
                ..due()
            },
            format!("{NEW} has 2 tags in the registry"),
        ),
        (
            no_run,
            format!("no completed run of .github/workflows/oven.yml at {BASE}"),
        ),
        (
            due().built(BASE, "red\n"),
            format!("the build at {BASE} prints no Google Chrome"),
        ),
        (
            due().built(SERVED, "red\n"),
            format!("the build at {SERVED} prints no Google Chrome"),
        ),
        (
            due().built(
                BASE,
                &format!("Google Chrome {CHROME} Google Chrome {NEWER}\n"),
            ),
            format!("the build at {BASE} prints 2 versions of Google Chrome"),
        ),
    ] {
        staging.tells(&[&format!("Google Chrome: does not read: {why}")]);
    }
}
