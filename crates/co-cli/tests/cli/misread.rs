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
            "echo $H:tests $H:ghost $H:fetch $H:Frontend",
            "echo ${H}:tests ${H}:ghost ${H}:fetch ${H}:Frontend",
        ),
        ("X=$H:lib/x; ls $X > a 2>&1", "X=${H}:lib/x; ls $X > a 2>&1"),
        (
            "echo \"$(git show \"$H:app/x\" | wc -l)\"",
            "echo \"$(git show \"${H}:app/x\" | wc -l)\"",
        ),
        (
            "case $x in a) cat $H:app/b;; esac",
            "case $x in a) cat ${H}:app/b;; esac",
        ),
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
        "echo ====; echo \"open",
        "LIST=\"a b\"; for x in $LIST; do echo \"open",
        "[[ a == b",
    ]);
}

/// Break: leave a non-command `=word` unescaped, miss assignment values or array items, or overlap with `$NAME:path`.
#[test]
fn a_leading_equals_that_cannot_be_a_command_is_escaped() {
    for (line, runs) in [
        ("echo ====", "echo \\===="),
        ("echo === Header ===", "echo \\=== Header \\==="),
        ("[ \"$a\" == \"$b\" ]", "[ \"$a\" \\== \"$b\" ]"),
        ("test \"$a\" == \"$b\"", "test \"$a\" \\== \"$b\""),
        (
            "echo =123 =-x =+1 =.env =a=b =a/b =/api/v1",
            "echo \\=123 \\=-x \\=+1 \\=.env \\=a=b \\=a/b \\=/api/v1",
        ),
        ("echo =$HOME =\"ls\" ='ls'", "echo \\=$HOME \\=\"ls\" \\='ls'"),
        ("SEP=====; echo \"$SEP\"", "SEP=\\====; echo \"$SEP\""),
        (
            "export SEP=====; X+===; echo \"$SEP\"",
            "export SEP=\\====; X+=\\==; echo \"$SEP\"",
        ),
        ("arr=(=== ---)", "arr=(\\=== ---)"),
        ("case $x in ==) echo eq;; esac", "case $x in \\==) echo eq;; esac"),
        (
            "case $x in a|==) echo a;; ===) echo b;; esac",
            "case $x in a|\\==) echo a;; \\===) echo b;; esac",
        ),
        ("echo hi > ===", "echo hi > \\==="),
        ("> === echo hi", "> \\=== echo hi"),
        (
            "[[ \"$a\" == === ]] && [ \"$b\" == \"$c\" ]",
            "[[ \"$a\" == \\=== ]] && [ \"$b\" \\== \"$c\" ]",
        ),
        ("echo ===$REV:crates/a.rs", "echo \\===${REV}:crates/a.rs"),
        ("echo =$REV:crates/a.rs", "echo \\=${REV}:crates/a.rs"),
        ("IFS=,; echo ====", "IFS=,; echo \\===="),
    ] {
        assert_eq!(ran(line), runs, "{line}");
    }
}

/// Break: escape command-like `=cmd`, conditional `==`/`=~`, process substitution `=(…)`, or quoted text.
#[test]
fn a_leading_equals_that_may_be_meant_stays() {
    stays(&[
        "echo =",
        "X==; echo \"$X\"",
        "ls -l =git",
        "file =python3.13 =cargo-clippy =g++ =my_cmd",
        "=ls -la",
        "X=1 =git status",
        "GIT==git",
        "[[ \"$a\" == \"$b\" ]]",
        "[[ \"$a\" =~ ^foo ]]",
        "[[ \"$a\" == \"$b\" && \"$c\" =~ ^d ]]",
        "[[ ( \"$a\" == \"$b\" ) || \"$c\" == \"$d\" ]]",
        "diff -u =(echo a) =(echo b)",
        "echo '====' \"====\" \\==== \"=\"===",
        "echo a==b --flag==bar",
        "bash -c \"echo ====\"",
        "ssh host echo ====",
        "cat <<'EOF'\n====\nEOF",
        "ls # ====",
    ]);
}

/// Break: miss plain literal scalar assignments, braced `${LIST}`, or multi-variable `for … in` headers.
#[test]
fn a_loop_over_a_plain_word_list_splits_it() {
    for (line, runs) in [
        (
            "LIST=\"a b c\"; for x in $LIST; do echo \"$x\"; done",
            "LIST=\"a b c\"; for x in ${=LIST}; do echo \"$x\"; done",
        ),
        (
            "LIST='a b c'; for x in ${LIST}; do echo \"$x\"; done",
            "LIST='a b c'; for x in ${=LIST}; do echo \"$x\"; done",
        ),
        (
            "export LIST=\"a b\"; for x in $LIST; do echo \"$x\"; done",
            "export LIST=\"a b\"; for x in ${=LIST}; do echo \"$x\"; done",
        ),
        (
            "A=\"one two\"; B='three four'; for x in $A $B; do echo \"$x\"; done",
            "A=\"one two\"; B='three four'; for x in ${=A} ${=B}; do echo \"$x\"; done",
        ),
        (
            "LIST=\"a b\"; if true; then for x in $LIST; do echo \"$x\"; done; fi",
            "LIST=\"a b\"; if true; then for x in ${=LIST}; do echo \"$x\"; done; fi",
        ),
        (
            "LIST=\"a b\"; (for x in $LIST; do echo \"$x\"; done)",
            "LIST=\"a b\"; (for x in ${=LIST}; do echo \"$x\"; done)",
        ),
        (
            "LIST=\"a b\" && for x in $LIST; do echo \"$x\"; done",
            "LIST=\"a b\" && for x in ${=LIST}; do echo \"$x\"; done",
        ),
    ] {
        assert_eq!(ran(line), runs, "{line}");
    }
}

/// Break: split an array, command output, quoted or unset variable, or a branch-dependent assignment.
#[test]
fn a_loop_whose_variable_may_be_an_array_or_unknown_stays() {
    stays(&[
        "for x in $LIST; do echo \"$x\"; done",
        "for d in $path; do echo \"$d\"; done",
        "LIST=(a b c); for x in $LIST; do echo \"$x\"; done",
        "LIST=\"a b\"; LIST+=(c); for x in $LIST; do echo \"$x\"; done",
        "LIST=$(git diff --name-only); for f in $LIST; do echo \"$f\"; done",
        "LIST=\"$OTHER a\"; for x in $LIST; do echo \"$x\"; done",
        "LIST=\"one\"; for x in $LIST; do echo \"$x\"; done",
        "LIST=a\\ b; for x in $LIST; do echo \"$x\"; done",
        "L=\"'a /p/x b'\"; for f in $L",
        "L='a \"b\" c'; for f in $L; do echo \"$f\"; done",
        "L='a \\ b'; for f in $L; do echo \"$f\"; done",
        "L=\"a \\\"b\\\" c\"; for f in $L; do echo \"$f\"; done",
        "L=\"a \\\\ b\"; for f in $L; do echo \"$f\"; done",
        "LIST=$'a\\nb\\nc'\nfor x in $LIST\ndo echo \"$x\"\ndone",
        "L=\"a\nb\"; for f in $L; do echo \"$f\"; done",
        "L=\"a b\"'c d'; for f in $L; do echo \"$f\"; done",
        "L='a $x b'; for f in $L; do echo \"$f\"; done",
        "L=\"a;b c\"; for f in $L; do echo \"$f\"; done",
        "L=\"a # b\"; for f in $L; do echo \"$f\"; done",
        "L=\"~/a ~/b\"; for f in $L; do echo \"$f\"; done",
        "L=\"a *.rs\"; for f in $L; do echo \"$f\"; done",
        "L=\"a b?.rs\"; for f in $L; do echo \"$f\"; done",
        "L=\"a [ab].rs\"; for f in $L; do echo \"$f\"; done",
        "IFS=,; L=\"a b\"; for f in $L; do echo \"$f\"; done",
        "IFS=,; L=\"a b,c d\"; for f in $L; do echo \"$f\"; done",
        "L=\"a b\"; for f in $L; do IFS=,; echo \"$f\"; done",
        "unset IFS; L=\"a b\"; for f in $L; do echo \"$f\"; done",
        "LIST=\"a b\"; for x in \"$LIST\"; do echo \"$x\"; done",
        "LIST=\"a b\"; for x in ${=LIST}; do echo \"$x\"; done",
        "LIST=\"a b\"; for x in $LIST/sub; do echo \"$x\"; done",
        "LIST=\"a b\"; echo $LIST",
        "LIST=\"a b\" env; for x in $LIST; do echo \"$x\"; done",
        "(LIST=\"a b\"); for x in $LIST; do echo \"$x\"; done",
        "if cond; then LIST=(a b); else LIST=\"c d\"; fi; for x in $LIST; do echo \"$x\"; done",
        "if cond; then LIST=\"a b\"; fi; for x in $LIST; do echo \"$x\"; done",
        "LIST=\"a b\"; if cond; then LIST=(c d); fi; for x in $LIST; do echo \"$x\"; done",
        "LIST=\"a b\"; unset LIST; for x in $LIST; do echo \"$x\"; done",
        "LIST=\"a b\"; read LIST; for x in $LIST; do echo \"$x\"; done",
        "LIST=\"a b\"; for LIST in 1 2; do for y in $LIST; do echo \"$y\"; done; done",
        "LIST=\"a b\"; echo for x in $LIST",
        "bash -c 'LIST=\"a b\"; for x in $LIST; do echo $x; done'",
    ]);
}
