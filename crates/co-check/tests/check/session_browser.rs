//! The session browser check over a testnet that starts healthy: the newest image is served, and it holds the Chrome of
//! the base PR merged two days ago. Each test changes one part.

use std::collections::BTreeMap;

use co_check::{LiveToml, SessionBrowser};
use co_core::{At, Build, Command, CommandRunner, Done, RunError};
use co_fixtures::github::FakeGitHub;
use co_github::{ActionsRun, Conclusion, Job, ListedPr, Login, PrState};
use jiff::{SignedDuration, Timestamp};

const REPO: &str = "acme-labs/browser-tests";
const CHROME: &str = "158.0.8127.36";
const NEWER: &str = "158.0.8127.100";
const NEW: &str = "sha256:aaaaaaaa";
const OLD: &str = "sha256:bbbbbbbb";
/// The commits the served image, an older one, and the two base PRs were built at.
const SERVED: &str = "5555555555555555555555555555555555555555";
const OLDER: &str = "0000000000000000000000000000000000000000";
const BASE: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const NEXT_BASE: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

const NOW: Timestamp = Timestamp::constant(1_797_940_800, 0);

/// The moment so many days and hours before [`NOW`].
fn ago(days: i64, hours: i64) -> Timestamp {
    NOW - SignedDuration::from_hours(24 * days + hours)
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

/// A base PR by Dependabot at `head`, open since `opened`.
fn base_pr(number: u64, head: &str, opened: Timestamp) -> ListedPr {
    ListedPr {
        reference: format!("https://github.com/{REPO}/pull/{number}")
            .parse()
            .expect("a PR link"),
        author: Login::from("app/dependabot"),
        head_sha: head.parse().expect("a sha"),
        files: vec!["README.md".into(), "session-browser/Dockerfile".into()],
        state: PrState::Open,
        opened: At::from(opened),
        merged: None,
    }
}

fn merged(at: Timestamp, pr: ListedPr) -> ListedPr {
    ListedPr {
        state: PrState::Merged,
        merged: Some(At::from(at)),
        ..pr
    }
}

/// The testnet's cluster and registry, and the repository the browser is built in.
struct Testnet {
    /// The digest each pod runs.
    pods: Vec<&'static str>,
    /// The registry's images; none when `aws` does not answer.
    images: Option<Vec<Pushed>>,
    /// The repository's PRs; none when GitHub does not answer.
    prs: Option<Vec<ListedPr>>,
    /// What the build at each commit prints; a commit not here has no run.
    builds: BTreeMap<&'static str, String>,
}

impl Testnet {
    fn healthy() -> Testnet {
        let printed = format!("check\tGoogle Chrome {CHROME} \n");
        Testnet {
            pods: vec![NEW],
            images: Some(vec![
                Pushed::new(NEW, SERVED, ago(5, 0)),
                Pushed::new(OLD, OLDER, ago(30, 0)),
            ]),
            prs: Some(vec![merged(ago(2, 0), base_pr(1, BASE, ago(4, 0)))]),
            builds: [SERVED, OLDER, BASE, NEXT_BASE]
                .map(|commit| (commit, printed.clone()))
                .into(),
        }
    }

    fn prs(self, prs: impl IntoIterator<Item = ListedPr>) -> Testnet {
        Testnet {
            prs: Some(prs.into_iter().collect()),
            ..self
        }
    }

    /// With the build at `commit` printing `chrome`.
    fn built(mut self, commit: &'static str, chrome: &str) -> Testnet {
        self.builds.insert(commit, format!("Google Chrome {chrome}\n"));
        self
    }

    /// With the build at `commit` failing before it made an image.
    fn broken(mut self, commit: &'static str) -> Testnet {
        self.builds.insert(commit, "red\n".into());
        self
    }

    fn github(&self) -> FakeGitHub {
        let mut github = FakeGitHub::default();
        if let Some(prs) = &self.prs {
            github.newest.insert(REPO.into(), prs.clone());
        }
        for (id, (commit, log)) in (1..).zip(&self.builds) {
            let run = ActionsRun {
                path: ".github/workflows/session-browser.yml".into(),
                head_repo: REPO.into(),
                head_branch: "main".into(),
                head_sha: commit.parse().expect("a sha"),
                status: "completed".into(),
                conclusion: Some(Conclusion::Success),
                event: "push".into(),
                id,
                attempt: 1,
            };
            github.head_runs_at.insert((REPO.into(), (*commit).into()), vec![run]);
            // One job builds and the other is skipped: GitHub lists no steps for it and keeps no log.
            let [built, skipped] = [10 * id, 10 * id + 1];
            let job = |id, name: &str| Job {
                id,
                name: name.into(),
                status: "completed".into(),
            };
            github
                .jobs
                .insert((REPO.into(), id), vec![job(skipped, "check"), job(built, "push")]);
            github.steps.insert((REPO.into(), skipped), BTreeMap::new());
            let steps = BTreeMap::from([("Build".to_owned(), "success".to_owned())]);
            github.steps.insert((REPO.into(), built), steps);
            github.logs.insert((REPO.into(), built), log.clone());
        }
        github
    }

    /// Whether every value holds at [`NOW`], and the printed report.
    fn check(&self) -> (bool, String) {
        let live = LiveToml::of(&Build::compiled()).expect("live.toml reads");
        let report = SessionBrowser {
            place: &live.session_browser,
            github: &self.github(),
            runner: self,
        }
        .check(NOW);
        (report.holds(), report.to_string())
    }

    /// Checks that every value holds.
    #[track_caller]
    fn holds(&self) {
        let (holds, printed) = self.check();
        assert!(holds, "{printed}");
    }

    /// Checks that each line of `lines` is printed, and that only they fail.
    #[track_caller]
    fn fails(&self, lines: &[&str]) {
        let (holds, printed) = self.check();
        assert!(!holds, "{printed}");
        let failed: Vec<&str> = printed.lines().filter(|line| !line.starts_with("ok ")).collect();
        assert_eq!(failed, lines);
    }

    fn replica_sets() -> String {
        let set = |name: &str, created: Timestamp| {
            format!(
                r#"{{"metadata": {{"name": "{name}", "creationTimestamp": "{created}",
                    "ownerReferences": [{{"kind": "Deployment", "name": "session-browser"}}]}}}}"#
            )
        };
        format!(r#"{{"items": [{}, {}]}}"#, set("new", ago(1, 0)), set("old", ago(9, 0)))
    }

    fn pod_list(&self) -> String {
        let pod = |set: &str, digest: &str| {
            format!(
                r#"{{"metadata": {{"name": "p", "creationTimestamp": "{NOW}",
                    "ownerReferences": [{{"kind": "ReplicaSet", "name": "{set}"}}]}},
                    "status": {{"containerStatuses": [{{"imageID": "registry/x@{digest}"}}]}}}}"#
            )
        };
        let mut pods: Vec<String> = self.pods.iter().map(|digest| pod("new", digest)).collect();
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
}

impl CommandRunner for Testnet {
    fn run(&self, command: &Command) -> Result<Done, RunError> {
        let line = command.argv().join(" ");
        let answer = match line.as_str() {
            "kubectl --context acme-testnet -n e2e-sessions get replicasets -o json" => Some(Self::replica_sets()),
            "kubectl --context acme-testnet -n e2e-sessions get pods -o json" => Some(self.pod_list()),
            "aws ecr describe-images --profile acme-testnet --region eu-central-1 --repository-name \
             session-browser --filter tagStatus=TAGGED --output json" => self.images.as_deref().map(Self::image_list),
            _ => panic!("no such read: {line}"),
        };
        let program = command.argv()[0].clone();
        Ok(Done {
            program,
            code: Some(if answer.is_some() { 0 } else { 255 }),
            signal: None,
            stdout: answer.unwrap_or_default().into_bytes(),
            stderr: b"no session".to_vec(),
        })
    }
}

#[test]
fn the_newest_image_and_chrome_hold() {
    let printed = "ok     image: expected current, read current\n\
                   ok     base PR: expected in time, read in time\n\
                   ok     Chrome: expected current, read current\n";
    assert_eq!(Testnet::healthy().check(), (true, printed.to_owned()));
}

#[test]
fn a_push_has_a_day_to_reach_the_pods() {
    let unserved = |hours| Testnet {
        pods: vec![OLD],
        images: Some(vec![
            Pushed::new(NEW, SERVED, ago(0, hours)),
            Pushed::new(OLD, OLDER, ago(9, 0)),
        ]),
        ..Testnet::healthy()
    };
    unserved(23).holds();
    let pushed = ago(0, 24);
    unserved(24).fails(&[&format!(
        "DIFF   image: expected current, read {OLD}; {NEW} was pushed at {pushed}"
    )]);
}

#[test]
fn a_newer_push_gives_an_unserved_one_no_more_time() {
    let images = vec![
        Pushed::new("sha256:cccccccc", SERVED, ago(0, 1)),
        Pushed::new(NEW, SERVED, ago(0, 25)),
        Pushed::new(OLD, OLDER, ago(9, 0)),
    ];
    let testnet = Testnet {
        pods: vec![OLD],
        images: Some(images),
        ..Testnet::healthy()
    };
    let pushed = ago(0, 25);
    testnet.fails(&[&format!(
        "DIFF   image: expected current, read {OLD}; {NEW} was pushed at {pushed}"
    )]);
}

#[test]
fn an_image_that_ecr_does_not_hold_is_not_current() {
    for images in [vec![], vec![Pushed::new(OLD, OLDER, ago(0, 1))]] {
        let testnet = Testnet {
            images: Some(images),
            ..Testnet::healthy()
        };
        testnet.fails(&[
            &format!("DIFF   image: expected current, read {NEW}, which ECR does not hold"),
            &format!("UNREAD Chrome: expected current, read {NEW} has 0 tags in ECR"),
        ]);
    }
}

#[test]
fn the_next_base_pr_has_8_days_to_come() {
    let newest = |days, hours| Testnet::healthy().prs([merged(ago(2, 0), base_pr(1, BASE, ago(days, hours)))]);
    newest(7, 23).holds();
    let opened = At::from(ago(8, 0));
    let late = format!("DIFF   base PR: expected in time, read https://github.com/{REPO}/pull/1 at {opened}");
    newest(8, 0).fails(&[&late]);
}

#[test]
fn an_open_base_prs_chrome_has_3_days_and_a_merged_ones_a_day() {
    let late =
        format!("DIFF   Chrome: expected current, read {CHROME}; https://github.com/{REPO}/pull/1 brought {NEWER}");
    let open = |days, hours| base_pr(1, BASE, ago(days, hours));
    let after = |hours| merged(ago(0, hours), base_pr(1, BASE, ago(7, 0)));
    for (in_time, due) in [(open(2, 23), open(3, 0)), (after(23), after(24))] {
        Testnet::healthy().prs([in_time]).built(BASE, NEWER).holds();
        Testnet::healthy().prs([due]).built(BASE, NEWER).fails(&[&late]);
    }
}

#[test]
fn a_base_pr_that_a_newer_one_replaced_still_waits() {
    let replaced = ListedPr {
        state: PrState::Closed,
        ..base_pr(1, BASE, ago(3, 1))
    };
    let testnet = Testnet::healthy()
        .prs([base_pr(2, NEXT_BASE, ago(0, 1)), replaced])
        .built(BASE, NEWER)
        .built(NEXT_BASE, NEWER);
    let waits =
        format!("DIFF   Chrome: expected current, read {CHROME}; https://github.com/{REPO}/pull/1 brought {NEWER}");
    testnet.fails(&[&waits]);
}

#[test]
fn a_base_pr_closed_with_no_image_built_brings_no_chrome() {
    let closed = ListedPr {
        state: PrState::Closed,
        ..base_pr(2, NEXT_BASE, ago(7, 0))
    };
    let before = merged(ago(8, 0), base_pr(1, BASE, ago(9, 0)));
    let testnet = Testnet::healthy().broken(NEXT_BASE).prs([closed, before]);
    testnet.holds();
    let waits =
        format!("DIFF   Chrome: expected current, read {CHROME}; https://github.com/{REPO}/pull/1 brought {NEWER}");
    testnet.built(BASE, NEWER).fails(&[&waits]);
}

#[test]
fn a_base_pr_in_its_time_decides_no_chrome() {
    let prs = [base_pr(2, NEXT_BASE, ago(0, 1)), base_pr(1, BASE, ago(4, 0))];
    Testnet::healthy().prs(prs.clone()).built(NEXT_BASE, NEWER).holds();
    Testnet::healthy().prs(prs).broken(NEXT_BASE).holds();
}

#[test]
fn the_newest_due_base_pr_decides() {
    let prs = [base_pr(1, BASE, ago(9, 0)), base_pr(2, NEXT_BASE, ago(4, 0))];
    Testnet::healthy().prs(prs.clone()).broken(BASE).holds();
    let brought =
        format!("DIFF   Chrome: expected current, read {CHROME}; https://github.com/{REPO}/pull/2 brought {NEWER}");
    Testnet::healthy().prs(prs).built(NEXT_BASE, NEWER).fails(&[&brought]);
}

#[test]
fn a_chrome_no_newer_than_the_served_one_is_no_move() {
    for brought in [CHROME, "158.0.8127.4", "99.0.9000.99"] {
        Testnet::healthy()
            .prs([base_pr(1, BASE, ago(4, 0))])
            .built(BASE, brought)
            .holds();
    }
}

#[test]
fn another_authors_pr_and_one_of_another_file_are_no_base_prs() {
    let pr = || base_pr(1, BASE, ago(1, 0));
    let by_someone = ListedPr {
        author: Login::from("someone"),
        ..pr()
    };
    let of_another_file = ListedPr {
        files: vec!["package.json".into()],
        ..pr()
    };
    for other in [by_someone, of_another_file] {
        Testnet::healthy()
            .prs([other])
            .fails(&["DIFF   base PR: expected in time, read none"]);
    }
}

#[test]
fn what_does_not_answer_is_unread_and_the_other_values_still_are() {
    let due = || Testnet::healthy().prs([base_pr(1, BASE, ago(4, 0))]);
    let no_aws = Testnet { images: None, ..due() };
    no_aws.fails(&[
        "UNREAD image: expected current, read aws exited Some(255): no session",
        "UNREAD Chrome: expected current, read aws exited Some(255): no session",
    ]);
    let no_github = Testnet { prs: None, ..due() };
    let (_, printed) = no_github.check();
    let unread = |name: &str| {
        printed
            .lines()
            .any(|line| line.starts_with(&format!("UNREAD {name}: ")))
    };
    assert!(
        unread("base PR") && unread("Chrome") && printed.starts_with("ok     image: "),
        "{printed}"
    );
}

#[test]
fn a_build_that_does_not_name_one_chrome_is_unread() {
    let due = || Testnet::healthy().prs([base_pr(1, BASE, ago(4, 0))]);
    let mut no_run = due();
    no_run.builds.remove(BASE);
    for (testnet, why) in [
        (
            no_run,
            format!("no completed run of .github/workflows/session-browser.yml at {BASE}"),
        ),
        (due().broken(BASE), format!("the build at {BASE} prints no Chrome")),
        (due().broken(SERVED), format!("the build at {SERVED} prints no Chrome")),
        (
            due().built(BASE, &format!("{CHROME} Google Chrome {NEWER}")),
            format!("the build at {BASE} prints 2 Chrome versions"),
        ),
    ] {
        testnet.fails(&[&format!("UNREAD Chrome: expected current, read {why}")]);
    }
}

#[test]
fn pods_that_run_no_one_image_leave_the_image_and_the_chrome_unread() {
    for (pods, why) in [
        (vec![NEW, OLD], "the pods run 2 images"),
        (vec![], "session-browser has no pod"),
    ] {
        let testnet = Testnet {
            pods,
            ..Testnet::healthy().prs([base_pr(1, BASE, ago(4, 0))])
        };
        testnet.fails(&[
            &format!("UNREAD image: expected current, read {why}"),
            &format!("UNREAD Chrome: expected current, read {why}"),
        ]);
    }
}

#[test]
fn an_image_with_two_tags_names_no_commit() {
    let two_tags = Pushed {
        tags: vec![SERVED, OLDER],
        ..Pushed::new(NEW, SERVED, ago(5, 0))
    };
    let testnet = Testnet {
        images: Some(vec![two_tags]),
        ..Testnet::healthy().prs([base_pr(1, BASE, ago(4, 0))])
    };
    testnet.fails(&[&format!(
        "UNREAD Chrome: expected current, read {NEW} has 2 tags in ECR"
    )]);
}
