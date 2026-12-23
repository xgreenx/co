//! The places of a Bash line that zsh misreads: each surely misread one is put right, and what may be meant as written
//! stays.

use co_cli::cmd::hook::misread::Misread;

/// `line` as it runs.
fn ran(line: &str) -> String {
    Misread::of(line).put_right(line)
}

fn stays(lines: &[&str]) {
    for line in lines {
        assert_eq!(ran(line), *line);
    }
}

/// Break: a letter left out of the modifiers, or the letters after a spreader unread.
#[test]
fn a_path_after_a_variable_keeps_its_first_letter() {
    for (line, runs) in [
        ("git show $REV:crates/a.rs", "git show ${REV}:crates/a.rs"),
        ("git show \"$REV:src/a.rs\"", "git show \"${REV}:src/a.rs\""),
        ("git push origin $S:refs/heads/x", "git push origin ${S}:refs/heads/x"),
        (
            "echo $H:tests $H:ghost $H:fetch",
            "echo ${H}:tests ${H}:ghost ${H}:fetch",
        ),
        ("X=$H:lib/x; ls $X > a 2>&1", "X=${H}:lib/x; ls $X > a 2>&1"),
        (
            "echo \"$(git show \"$H:app/x\" | wc -l)\"",
            "echo \"$(git show \"${H}:app/x\" | wc -l)\"",
        ),
        ("case $x in a) cat $H:app/b;; esac", "case $x in a) cat ${H}:app/b;; esac"),
    ] {
        assert_eq!(ran(line), runs);
    }
}

/// Break: put braces around any variable before a colon.
#[test]
fn a_modifier_that_may_be_meant_stays() {
    stays(&[
        "echo $f:h $f:t $f:r $f:e \"$f:t\"",
        "echo $f:h:t $f:t:r",
        "echo $f:s/a/b/ $f:gs/a/b/",
        "echo $f:t.md $f:r_old $f:h/x",
        "echo ${f:t} ${f}:crates $f:build $f:/x $f:8080",
    ]);
}

/// Break: any one of the quotes, the backslash, the comment or the heredoc unread.
#[test]
fn text_that_zsh_does_not_expand_stays() {
    stays(&[
        "echo '$H:crates'",
        "echo \\$H:crates \"\\$H:crates\"",
        "ls # it's $H:crates",
        "cat <<'EOF'\n$H:crates\nEOF",
        "cat <<EOF\n$H:crates\nEOF",
        "echo \"$(awk '{print $H:crates}' a)\"",
        "echo $'it\\'s $H:crates'",
    ]);
    assert_eq!(
        ran("cat <<-'EOF' > a\n\t$H:crates\n\tEOF\ncat $H:crates"),
        "cat <<-'EOF' > a\n\t$H:crates\n\tEOF\ncat ${H}:crates",
        "the command after a heredoc is read again"
    );
}

/// Break: the reader or the interpreter unseen, or seen in another command of the line.
#[test]
fn text_handed_to_another_program_stays() {
    stays(&[
        "bash -c \"git show $H:crates/x\"",
        "/bin/zsh -lc \"git show $H:crates/x\"",
        "python3.13 -I -c \"$H:crates\"",
        "ssh host \"cat $H:crates\"",
        "gawk \"$H:crates\" a",
        "docker exec c cat $H:crates",
    ]);
    assert_eq!(
        ran("git show $H:crates/x | python3 -c 'pass'"),
        "git show ${H}:crates/x | python3 -c 'pass'"
    );
    assert_eq!(ran("bash a.sh $H:crates/x"), "bash a.sh ${H}:crates/x");
}

/// Break: put a line right as far as it reads.
#[test]
fn a_line_that_does_not_read_to_its_end_stays() {
    stays(&[
        "cat $H:crates; echo \"open",
        "cat $H:crates; echo 'open",
        "cat $H:crates; echo $(ls",
        "cat $H:crates; echo ${x",
        "cat $H:crates; cat <<'EOF'\ntext",
        "cat $H:crates; echo $((1 + 2)",
        "cat $H:crates; echo `ls",
        "cat $H:crates \\",
    ]);
}

/// Break: the list left as one word.
#[test]
fn a_list_the_line_itself_sets_is_split() {
    for (line, runs) in [
        (
            "L=\"a b c\"; for x in $L; do echo $x; done",
            "L=\"a b c\"; for x in ${=L}; do echo $x; done",
        ),
        (
            "L='a b' && for x in $L\ndo echo $x; done",
            "L='a b' && for x in ${=L}\ndo echo $x; done",
        ),
        (
            "L=\"a b\"; for i in 1 2; do for x in $L; do echo $x; done; done; echo \"$L\"",
            "L=\"a b\"; for i in 1 2; do for x in ${=L}; do echo $x; done; done; echo \"$L\"",
        ),
    ] {
        assert_eq!(ran(line), runs);
    }
}

/// Break: any one of the conditions on the list, or on what else names the variable.
#[test]
fn a_list_that_may_hold_anything_else_stays() {
    stays(&[
        "for x in $L; do echo $x; done",
        "L=$(ls); for x in $L; do echo $x; done",
        "L=\"a $b\"; for x in $L; do echo $x; done",
        "L=\"a *\"; for x in $L; do echo $x; done",
        "L=\"a\"; for x in $L; do echo $x; done",
        "L=\"a b\"; L=$1; for x in $L; do echo $x; done",
        "L=\"a b\"; read L; for x in $L; do echo $x; done",
        "L=\"a b\" ls; for x in $L; do echo $x; done",
        "L=\"a b\" | cat; for x in $L; do echo $x; done",
        "(L=\"a b\"); for x in $L; do echo $x; done",
        "for x in $L; do echo $x; done; L=\"a b\"",
        "L=\"a b\"; for x in \"$L\"; do echo $x; done",
        "L=\"a b\"; for x in $L y; do echo $x; done",
        "IFS=,; L=\"a b\"; for x in $L; do echo $x; done",
        "setopt shwordsplit; L=\"a b\"; for x in $L; do echo $x; done",
        "L=\"a b\"; ls $L",
    ]);
}
