//! The containers a Bash line starts without a label: each gets the task's, and any other command stays as it is.

use co_cli::cmd::hook::labelled::Unlabelled;
use co_docker::Labels;

/// `line` as it runs for a member at work on T-0001.
fn ran(line: &str) -> String {
    let labels = Labels {
        test_of: "shop.test-of".to_owned(),
        keep: "shop.keep".to_owned(),
        member: None,
    };
    Unlabelled::of(line, &labels).labelled(line, "T-0001")
}

/// Breaks: look at the line's first command alone; take the value of `--context` for docker's command; read a comment's
/// apostrophe as a quote; or miss the end of a heredoc behind tabs.
#[test]
fn a_container_without_a_label_gets_the_task_s() {
    let label = "--label shop.test-of=T-0001";
    for (line, runs) in [
        (
            "docker run --rm postgres:18",
            format!("docker run {label} --rm postgres:18"),
        ),
        (
            "docker create redis",
            format!("docker create {label} redis"),
        ),
        (
            "cd /tmp && PORT=1 docker --context colima container run -d redis",
            format!(
                "cd /tmp && PORT=1 docker --context colima container run {label} -d redis"
            ),
        ),
        (
            "ID=\"$(docker run -d redis)\"; docker logs $ID; docker run alpine",
            format!(
                "ID=\"$(docker run {label} -d redis)\"; docker logs $ID; docker run {label} alpine"
            ),
        ),
        (
            "for i in 1 2; do timeout 60 /opt/bin/docker run x; done",
            format!("for i in 1 2; do timeout 60 /opt/bin/docker run {label} x; done"),
        ),
        (
            "docker run x <<EOF\ndocker run y\nEOF",
            format!("docker run {label} x <<EOF\ndocker run y\nEOF"),
        ),
        (
            "ls # it's\ndocker run x",
            format!("ls # it's\ndocker run {label} x"),
        ),
        (
            "docker run x <<-EOF\n\ty\n\tEOF\ndocker run z",
            format!("docker run {label} x <<-EOF\n\ty\n\tEOF\ndocker run {label} z"),
        ),
    ] {
        assert_eq!(ran(line), runs);
    }
}

/// Breaks: label one that has a label; read a word of another program, or a text, as docker's command; or label a line whose
/// heredoc has no end.
#[test]
fn a_labelled_container_and_any_other_command_stay() {
    for line in [
        "docker run --label shop.test-of=T-0002 redis",
        "docker run -d --label=shop.keep=trial redis",
        "docker run --label \"shop.keep=the long trial\" redis",
        "docker ps --all",
        "docker context create other",
        "docker volume create shop",
        "docker compose run shop",
        "echo docker run redis",
        "npm run build && docker ps",
        "git commit -m 'docker run redis'",
        "docker run 'redis",
        "docker run x <<EOF",
        "docker run x <<EOF\ny",
    ] {
        assert_eq!(ran(line), line);
    }
}
