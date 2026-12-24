//! The commands a Bash line runs, and what the line does after each.

use co_usage::shell::{Ran, Then};

/// Break: keep a variable set before a program as the program; `cargo` is not seen.
#[test]
fn a_line_reads_as_the_commands_it_runs() {
    let ran = |line: &str| -> Vec<String> {
        Ran::all(line)
            .into_iter()
            .map(|ran| [vec![ran.program], ran.args].concat().join(" "))
            .collect()
    };
    assert_eq!(
        ran("A=1 B='x y' cargo test 'a; b' | tail -5"),
        ["cargo test a; b", "tail -5"]
    );
    assert_eq!(ran("if true; then /usr/bin/df -g /; fi"), ["true", "df -g /", "fi"]);
    assert_eq!(
        ran("cat <<-EOF > x\n\tdon't\n\tEOF\nls && (pwd)"),
        ["cat <<-EOF > x", "ls", "pwd"]
    );
    assert_eq!(
        ran("nice -n 15 cargo test 2>&1 \\\n  --quiet; env -i -u B --unset C A=1 ls -a"),
        ["cargo test --quiet", "ls -a"]
    );
}

/// Break: read the operators with their parentheses; the first pipe's end reads as another end.
#[test]
fn a_command_knows_what_the_line_does_after_it() {
    let then: Vec<Then> = Ran::all("(a | b) && c ||\n d |& e; f &")
        .into_iter()
        .map(|ran| ran.then)
        .collect();
    assert_eq!(
        then,
        [Then::Pipe, Then::And, Then::Other, Then::Pipe, Then::Other, Then::Other]
    );
}
