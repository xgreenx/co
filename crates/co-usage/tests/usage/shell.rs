//! The commands a Bash line runs, and what the line does after each.

use co_usage::shell::{
    Ran,
    Then,
};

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
    assert_eq!(
        ran("if true; then /usr/bin/df -g /; fi"),
        ["true", "df -g /", "fi"]
    );
    assert_eq!(
        ran("cat <<-EOF > x\n\tdon't\n\tEOF\nls && (pwd)"),
        ["cat <<-EOF > x", "ls", "pwd"]
    );
    assert_eq!(
        ran(
            "nice -n 15 cargo test 2>&1 \\\n  --quiet; env -i -u B --unset C -P /bin -C /tmp A=1 ls -a"
        ),
        ["cargo test --quiet", "ls -a"]
    );
}

/// Breaks: end a command at the bracket of a `$(…)` among its words; or take what stands right behind one for a word.
#[test]
fn a_command_goes_on_behind_what_runs_among_its_words() {
    let ran = |line: &str| -> Vec<String> {
        Ran::all(line)
            .into_iter()
            .map(|ran| [vec![ran.program], ran.args].concat().join(" "))
            .collect()
    };
    assert_eq!(
        ran("grep -rn key $(git ls-files) notes | wc -l"),
        ["grep -rn key $ notes", "git ls-files", "wc -l"]
    );
    assert_eq!(
        ran("cat $(a $(b) c)/x.md y; d"),
        ["cat $/x.md y", "a $ c", "b", "d"]
    );
    assert_eq!(ran("diff <(a) <(b) notes"), ["diff notes", "a", "b"]);
    assert_eq!(ran("(a) && b; f() { c; }"), ["a", "b", "f", "c", "}"]);
    let then = |line: &str| {
        Ran::all(line)
            .into_iter()
            .map(|ran| ran.then)
            .collect::<Vec<_>>()
    };
    assert_eq!(then("a $(b) c | d"), [Then::Pipe, Then::Other, Then::Other]);
}

/// Breaks: read a list's name without its brackets; keep the quotes round all its words; or expand `${=NAME}` on a list
/// or on a line naming `IFS`.
#[test]
fn the_words_of_a_list_stand_where_they_are_read() {
    for read in ["${a[@]}", "\"${a[@]}\"", "${a[*]}", "${a[1]}", "$a"] {
        assert_eq!(
            Ran::with_variables(&format!("a=(x 'y z'); cat {read} w"), "/home")
                .trim_end(),
            "a=(x 'y z'); cat x 'y z' w",
            "{read}"
        );
    }
    assert_eq!(
        Ran::with_variables("a=(x 'y z'); cat ${=a} w", "/home").trim_end(),
        "a=(x 'y z'); cat ${=a} w",
    );
    assert_eq!(
        Ran::with_variables("a=(x 'y z'); cat ${=a[@]} w", "/home").trim_end(),
        "a=(x 'y z'); cat ${=a[@]} w",
    );
    assert_eq!(
        Ran::with_variables("a='x y'; cat ${=a} w", "/home").trim_end(),
        "a='x y'; cat x y w",
    );
    assert_eq!(
        Ran::with_variables("a=word; cat ${=a} w", "/home").trim_end(),
        "a=word; cat word w",
    );
    assert_eq!(
        Ran::with_variables("IFS=,; a='x y,z'; cat ${=a} w", "/home").trim_end(),
        "IFS=,; a='x y,z'; cat ${=a} w",
    );
    assert_eq!(
        Ran::with_known_variables("IFS=,; a='x y,z'; cat ${=a} w", "/home").trim_end(),
        "IFS=,; a='x y,z'; cat ${=a} w",
    );
    assert_eq!(
        Ran::with_variables("a='x y,z'; cat ${=a} w; IFS=,", "/home").trim_end(),
        "a='x y,z'; cat ${=a} w; IFS=,",
    );
    assert_eq!(
        Ran::with_variables("IFS=,; a='x y'; cat $a ${=a} w", "/home").trim_end(),
        "IFS=,; a='x y'; cat x y ${=a} w",
    );
    assert_eq!(
        Ran::with_each_value("a=(x 'y z'); a='p q'; cat ${=a} w", false),
        Some(vec![
            "a=(x 'y z'); a='p q'; cat ${=a} w\n".to_owned(),
            "a=(x 'y z'); a='p q'; cat p q w\n".to_owned(),
        ])
    );
    assert_eq!(
        Ran::with_each_value("IFS=,; a='x,y'; a='p,q'; cat ${=a} w", false),
        Some(Vec::new())
    );
    assert_eq!(
        Ran::with_each_value("IFS=,; a='x,y'; a='p,q'; cat $a ${=a} w", false),
        Some(vec![
            "IFS=,; a='x,y'; a='p,q'; cat x,y ${=a} w\n".to_owned(),
            "IFS=,; a='x,y'; a='p,q'; cat p,q ${=a} w\n".to_owned(),
        ])
    );
}

/// Break: count a `$` behind a backslash as the start of `$(`.
#[test]
fn a_bracket_behind_an_escaped_dollar_opens_nothing() {
    let line = "grep \"\\$(\" notes; cat > case <<'END'\n(cd a; make b)\nEND\nls";
    let programs: Vec<String> =
        Ran::all(line).into_iter().map(|ran| ran.program).collect();
    assert_eq!(programs, ["grep", "cat", "ls"]);
}

/// Break: take the program for the first word whatever stands before it, or pass over a `(`.
#[test]
fn a_command_knows_whether_anything_stands_before_its_program() {
    let leads = |line: &str| Ran::all(line).into_iter().last().map(|ran| ran.leads);
    for line in ["a | b", "a | b<notes", "$(a) | b", "a | (b); c"] {
        assert_eq!(leads(line), Some(true), "{line}");
    }
    for line in [
        "a | (b",
        "a | (\n b",
        "a | { b",
        "a | {\n b",
        "a | { C=1; b",
        "a | if b",
        "a | env b",
        "a | C=1 b",
        "a | >notes b",
    ] {
        assert_eq!(leads(line), Some(false), "{line}");
    }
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
        [
            Then::Pipe,
            Then::And,
            Then::Other,
            Then::Pipe,
            Then::Other,
            Then::Other
        ]
    );
}
