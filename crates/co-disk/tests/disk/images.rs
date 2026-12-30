//! Docker's images: which go, and what a registry and Docker have to say first.

use std::sync::Mutex;

use co_core::{
    Clock as _,
    Command,
    CommandRunner,
    Done,
    RunError,
    SystemClock,
};
use co_disk::{
    Disk,
    KindName,
    Ran,
    Run,
    RunLog,
    Users,
};
use co_sys::LSOF;

use crate::Home;

/// The images Docker holds, a line for each as `docker image inspect` prints it.
const IMAGES: &str = r#"{"Id":"sha256:aa","RepoTags":[],"RepoDigests":["postgres@sha256:aa"]}
{"Id":"sha256:bb","RepoTags":["postgres:18"],"RepoDigests":["postgres@sha256:bb"]}
{"Id":"sha256:cc","RepoTags":[],"RepoDigests":["postgres@sha256:cc"]}
{"Id":"sha256:dd","RepoTags":["engine:1"],"RepoDigests":["engine@sha256:dd"]}
{"Id":"sha256:ee","RepoTags":[]}
{"Id":"sha256:ff","RepoTags":[],"RepoDigests":["postgres@sha256:ff","rust@sha256:391b75c3f92c9be38199a8c5b93a4e05394f1b33e288aac99f327706f918a578"]}
"#;

/// Their sizes, as `docker image ls` prints them: one of two names twice.
const SIZES: &str = "sha256:aa 3.61GB
sha256:bb 441MB
sha256:bb 441MB
sha256:cc 28.5kB
sha256:dd 132MB
sha256:ee 0B
sha256:ff 1.15GB
";

/// A Docker with those images, a container made from the last and one from the second, and a registry that lost the third.
#[derive(Default)]
struct Docker {
    /// The images it was told to remove, each call whole.
    removed: Mutex<Vec<String>>,
}

impl CommandRunner for Docker {
    fn run(&self, command: &Command) -> Result<Done, RunError> {
        let said = command.argv().join(" ");
        let (code, stdout) = match said.as_str() {
            said if said.strip_prefix(LSOF) == Some(" -nP -w -Fpcfn") => {
                (0, "p1\ncinit\nn/\n")
            }
            "docker ps --all --quiet --no-trunc" => (0, "c1\nc2\n"),
            "docker inspect --format {{.Image}} {{.Name}} {{json .Mounts}} c1 c2" => (
                0,
                "sha256:ff /ada-shop-rust []\nsha256:bb /ada-shop-pg []\n",
            ),
            "docker image ls --no-trunc --format {{.ID}} {{.Size}}" => (0, SIZES),
            "docker image inspect --format {{json .}} sha256:aa sha256:bb sha256:cc sha256:dd sha256:ee sha256:ff" => {
                (0, IMAGES)
            }
            "docker manifest inspect postgres@sha256:aa" => (0, "{}"),
            "docker manifest inspect postgres@sha256:cc" => (1, ""),
            said if said.starts_with("docker image rm ") => {
                self.removed
                    .lock()
                    .expect("one call at a time")
                    .push(said.to_owned());
                (0, "")
            }
            said if said.starts_with("docker run ") => {
                (0, "/disk: 1 KiB (1024 bytes) trimmed\n")
            }
            said => panic!("nobody asks this: {said}"),
        };
        Ok(Done {
            program: command.argv()[0].clone(),
            code: Some(code),
            signal: None,
            stdout: stdout.into(),
            stderr: Vec::new(),
        })
    }
}

/// Breaks: count the download for the size; go by an image's first name alone; remove one that a container was made from,
/// or while nobody can say, one the settings do not name, or one no registry confirms; let Docker remove its parents too;
/// or name another container than the one that keeps it.
#[test]
fn an_image_goes_only_where_its_registry_holds_it_and_no_container_was_made_from_it() {
    let mut home = Home::new();
    home.rules.clones.clear();
    home.rules.images = vec!["postgres".to_owned(), "rust".to_owned()];
    let docker = Docker::default();
    let disk = Disk {
        rules: &home.rules,
        home: home.folder.path(),
        runner: &docker,
        unpressed: None,
    };
    let users = Users::now(&docker, None);
    let look = disk.look(SystemClock.now().into(), &users).expect("a look");
    let seen = look
        .kinds
        .into_iter()
        .find(|kind| kind.kind == KindName::Images);
    let seen = seen.expect("the images");
    let goes: Vec<_> = seen
        .goes
        .iter()
        .map(|image| (image.name.as_str(), image.bytes))
        .collect();
    assert_eq!(
        goes,
        [
            ("postgres@sha256:aa", 3_610_000_000),
            ("postgres@sha256:cc", 28_500)
        ]
    );
    let stays: Vec<_> = seen
        .stays
        .iter()
        .map(|stay| (stay.name.as_str(), stay.why.as_str()))
        .collect();
    assert_eq!(
        stays,
        [
            ("engine@sha256:dd", "we don't know what it is, so it stays"),
            (
                "postgres@sha256:bb",
                "the container ada-shop-pg was made from it"
            ),
            (
                "rust@sha256:391b75c3f92c9be38199a8c5b93a4e05394f1b33e288aac99f327706f918a578",
                "the clean-up itself needs it"
            ),
            ("sha256:ee", "we don't know what it is, so it stays"),
        ]
    );

    // Docker went off after it named its images.
    let off = Users {
        docker_off: true,
        ..Users::default()
    };
    let look = disk
        .look(SystemClock.now().into(), &Ok(off))
        .expect("a look");
    let unknown = look
        .kinds
        .into_iter()
        .find(|kind| kind.kind == KindName::Images);
    assert_eq!(unknown.expect("the images").goes, []);

    let log = RunLog::at(home.path("runs.jsonl"));
    let run = Run {
        disk: &disk,
        asked_by: None,
        log: &log,
        users: &|| Users::now(&docker, None),
        stopped: &|| false,
        clock: &SystemClock,
    };
    run.free(&[seen]).expect("a run");
    let Ran { went, stays, .. } = log.last().expect("the log").expect("a run");
    assert_eq!(
        (went[0].kind, went[0].things, went[0].bytes),
        (KindName::Images, 1, 3_610_000_000)
    );
    assert_eq!(
        stays[0].stay.why,
        "its registry does not confirm that it holds it"
    );
    let removed = docker.removed.into_inner().expect("no call failed");
    assert_eq!(removed, ["docker image rm --no-prune sha256:aa"]);
}
