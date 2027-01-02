//! The block around a line, by the lines of the file alone.

use std::{
    ops::Range,
    time::{
        Duration,
        Instant,
    },
};

use co_review::reading::{
    Block,
    Blocks,
    Outside,
};

const TERRAFORM: &str = r#"provider "aws" {
  region = "eu"
}

# The queue.
resource "aws_sqs_queue" "mail" {
  name = "mail"

  redrive_policy = jsonencode({
    count = 3
  })
}

resource "aws_sqs_queue" "dead" {
  name = "dead"
}
"#;

const WORKFLOW: &str = "on: push
jobs:
  test:
    steps:
    - uses: checkout
    - run: |
        make test
        make done
  # It waits.
  release:
    needs: test
";

const MANIFEST: &str = "name = \"top\"

# What it needs.
[dependencies]
serde = \"1\"
tokio = \"1\"

# What its tests need.
[dev-dependencies]
rand = \"1\"
";

const SQL: &str = "CREATE TABLE one (
  id int
);

CREATE INDEX by_id
  ON one (id);
";

const PROSE: &str = "# Title
Some words
and more.

- first
  goes on
- second

| a | b |
|---|---|
| 1 | 2 |
";

const RUST: &str = "use std::fs;

/// Pays.
#[inline]
fn pays(
    to: u8,
) -> bool {
    to > 1
}

fn other() {}
";

const STYLE: &str = "#main {
  color: red;
}

@media print {
  a {
    color: blue;
  }
}
";

fn around(file: &str, text: &str, line: u32) -> Option<Range<u32>> {
    Blocks::of(file, text).around(line).map(|block| block.lines)
}

/// Breaks: end a block at a blank line or at the bracket of its head; leave out the comment that stands on it; take the one of the
/// next; take the head of a block for a comment, as in a style sheet; or lose a list that stands as deep as its name.
#[test]
fn a_block_is_whole_by_the_shape_of_its_file() {
    for (file, text, line, lines) in [
        ("main.tf", TERRAFORM, 2, Some(1..4)),
        ("main.tf", TERRAFORM, 5, Some(5..13)),
        ("main.tf", TERRAFORM, 10, Some(5..13)),
        ("main.tf", TERRAFORM, 12, Some(5..13)),
        ("main.tf", TERRAFORM, 15, Some(14..17)),
        ("ci.yml", WORKFLOW, 1, None),
        ("ci.yml", WORKFLOW, 8, Some(2..12)),
        ("Cargo.toml", MANIFEST, 1, Some(1..2)),
        ("Cargo.toml", MANIFEST, 3, Some(3..7)),
        ("Cargo.toml", MANIFEST, 6, Some(3..7)),
        ("Cargo.toml", MANIFEST, 8, Some(8..11)),
        ("one.sql", SQL, 2, Some(1..4)),
        ("one.sql", SQL, 6, Some(5..7)),
        ("README.md", PROSE, 3, Some(1..4)),
        ("README.md", PROSE, 6, Some(5..7)),
        ("README.md", PROSE, 7, Some(7..8)),
        ("README.md", PROSE, 11, Some(11..12)),
        ("lib.rs", RUST, 1, None),
        ("lib.rs", RUST, 3, Some(3..10)),
        ("lib.rs", RUST, 8, Some(3..10)),
        ("lib.rs", RUST, 9, Some(3..10)),
        ("page.css", STYLE, 1, Some(1..4)),
        ("page.css", STYLE, 8, Some(5..10)),
        ("Dockerfile", "FROM one\nRUN two\n", 2, Some(1..3)),
        ("main.tf", TERRAFORM, 40, None),
        ("main.tf", "", 1, None),
    ] {
        assert_eq!(around(file, text, line), lines, "{file}:{line}");
    }
}

/// The whole of `text` is one block for each of its lines, with another block on both sides of it.
fn is_whole(file: &str, before: &str, text: &str, behind: &str) {
    let first = u32::try_from(before.lines().count()).expect("a number") + 1;
    let end = first + u32::try_from(text.lines().count()).expect("a number");
    let all = format!("{before}{text}{behind}");
    let blocks = Blocks::of(file, &all);
    for line in first..end {
        let block = blocks.around(line).expect("a block");
        assert_eq!(block.lines, first..end, "{file}:{line} of\n{all}");
        assert_eq!(block.of, None, "{file}:{line} of\n{all}");
        assert_eq!(block.unclosed, None, "{file}:{line} of\n{all}");
    }
}

/// Breaks: end a statement at a blank line in its body, its brackets, a text or a note; take a sign in a note or a text for one of
/// the statement; or end one that holds others at the first of these.
#[test]
fn a_statement_of_sql_is_whole_across_its_blank_lines() {
    let before = "SELECT 'it''s; $$';\n\n";
    let behind = "\nSELECT 2;\n";
    for text in [
        "CREATE FUNCTION one() RETURNS int AS $$\nBEGIN\n  a := 1;\n\n  RETURN a;\nEND;\n$$ LANGUAGE plpgsql;\n",
        "DO $body$\nBEGIN\n\n  PERFORM $$ a; $$;\n\nEND\n$body$;\n",
        "-- Two.\nCREATE TABLE two (\n  id int,\n\n  -- it's a name; or none\n  name text\n);\n",
        "INSERT INTO two VALUES (1, 'a;\n\nb');\n",
        "SELECT 1 /* one;\n\ntwo */ + 1;\n",
        "CREATE PROCEDURE a()\nBEGIN\n  IF b THEN c;\n  END IF;\n\n  CASE d WHEN 1 THEN e; END CASE;\n\n  f;\nEND;\n",
        "CREATE FUNCTION three() RETURNS int\nBEGIN ATOMIC\n  SELECT CASE WHEN true THEN 1 END;\n\n  SELECT 2;\nEND;\n",
    ] {
        is_whole("one.sql", before, text, behind);
    }
    is_whole("one.sql", "\\set it's\n\n", "SELECT 1\n\nFROM two\n", "");
    // Commands of `psql` that send a statement end it.
    is_whole(
        "one.sql",
        "SELECT 'a' AS b \\gset\n\n",
        "SELECT format('%I', a)\n\nFROM two\n\\gexec\n",
        "\n\\if :one\nSELECT 1;\n",
    );
    // A column may have the name of a word that opens a body.
    is_whole("one.sql", "", "CREATE TABLE four (begin int);\n", behind);
}

/// Breaks: end a block at a line of a text or a document that stands at the left edge, take such a line for a bracket, a note or
/// the head of a table, or end one at a word that goes on with it.
#[test]
fn a_block_is_whole_across_what_stands_at_the_left_edge() {
    let terraform = "resource \"a\" \"b\" {\n  policy = <<EOF\n{\n# it's\n\n}\nEOF\n  name = \"<<EOT\"\n}\n";
    is_whole("main.tf", TERRAFORM, terraform, "locals {\n  a = 1\n}\n");
    is_whole("main.tf", "", &terraform.replace("<<EOF", "<<-EOF"), "");
    let shell = "pays() {\n  cat <<'END' | sed \"s/a/b/\"\n  END\n}\nit's\nEND\n  psql -c \"\nSELECT 1\n\" # it's\n}\n";
    is_whole("run.sh", "set -e\n", shell, "echo $((1 << two))\n");
    is_whole(
        "run.sh",
        "a\n",
        "one() {\n  b $'it\\'s'\n}\n",
        "done=0\nc 'd'\n",
    );
    let looped = "for a in 1 2\ndo\n  if b; then\n    c\n  else\n    d\n  fi\ndone\n";
    for line in [1, 2, 8] {
        assert_eq!(around("run.sh", looped, line), Some(1..9), "{line}");
    }
    is_whole(
        "one.py",
        "a = 1\n",
        "def one():\n    \"\"\"One.\n\n# two\n)\n\"\"\"\n    return 1\n",
        "b = 1\n",
    );
    is_whole(
        "one.py",
        "a = 1\n",
        "try:\n    one()\nexcept Two:\n    pass\nfinally:\n    end()\n",
        "b = 1\n",
    );
    is_whole(
        "one.py",
        "a = 1\n",
        "try:\n    one()\nexcept* Two:\n    pass\n",
        "b = 1\n",
    );
    is_whole("run.sh", "a\n", "one() {\n  b\n}\n", "done* c\n");
    is_whole(
        "one.js",
        "a()\n",
        "function one() {\n  a(/[/`]\\/\"/, 4 / 2)\n  return `\n}\n// two\n`\n}\n",
        "b()\n",
    );
    is_whole(
        "one.ts",
        "a()\n",
        "function one() {\n  return `${two(\"}`\", '`').map((a) => { return `\n}\n${a}\n`; })}\n}\n`\n}\n",
        "b()\n",
    );
    is_whole(
        "one.cts",
        "a()\n",
        "function one() {\n  return `\n}\n`\n}\n",
        "b()\n",
    );
    is_whole(
        "one.go",
        "var a = 1\n",
        "func one() string {\n\treturn `\n}\n`\n}\n",
        "var b = 1\n",
    );
    is_whole(
        "one.sol",
        "uint a;\n",
        "/*\none\n*/\nfunction one()\n  public\n{\n  a = 1;\n}\n",
        "uint b;\n",
    );
    is_whole(
        "one.rs",
        "use one;\n",
        "fn one<T>(a: T)\nwhere\n    T: Two,\n{\n    let quote = '\"';\n    let b = r#\"\n}\n\"\n\"#;\n    let c = r###\"\n}\n\"##\n\"###;\n}\n",
        "use two;\n",
    );
    is_whole(
        "one.toml",
        "",
        "[one]\ntwo = [\n[1, 2],\n\n[3],\n]\nthree = \"\"\"\n[four]\n\"\"\"\n",
        "\n[five]\na = 1\n",
    );
    is_whole(
        "one.md",
        "One.\n\n",
        "```sh\n# two\n\n- three\n```\n",
        "\nFour.\n",
    );
    is_whole(
        "one.md",
        "- ```sh\n  one\n  ```\n\n",
        "Two.\n",
        "\n```sh\nthree\n```\n",
    );
}

/// Breaks: end a text in double quotes at a quote of a command in it, or at one of a document, a note or a text there; or take the
/// `<<` of a sum in it for a document, also of one within a command there.
#[test]
fn a_command_in_a_text_of_a_script_has_texts_of_its_own() {
    for text in [
        "one() {\n  git commit -m \"$(cat <<'EOF'\nsay \"don't\" now :)\nEOF\n)\"\n}\n",
        "one() {\n  a \"$(b <<-EOF\n\tit's\n\tEOF\n)\" 'c'\n}\n",
        "one() {\n  a \"$(b $'it\\'s' '\"' \"c)\" (d) # it's )\n)\"\n}\n",
        "one() {\n  a \"$((1 << two)) $(b <<< c) \\\" it's\"\n}\n",
        "one() {\n  a=\"$(\n b $((1 << two))\n )\"\n  c \"d\"\n}\n",
        "one() {\n  \"$(\n ((a = 1 << two)); b $(c <<EOF\nit's )\nEOF\n)\n)\" \"d\"\n}\n",
    ] {
        is_whole(
            "run.sh",
            "a\n",
            text,
            "two() {\n  b\n}\nthree() {\n  c\n}\n",
        );
    }
    let open = "one() {\n  a \"$(b\n}\n";
    let block = Blocks::of("run.sh", open).around(2).expect("a block");
    assert_eq!((block.lines, block.unclosed), (1..4, Some(2)));
}

/// Breaks: end a `case` at a pattern that stands as deep as it does, or at the `esac` of one within it, which may begin within a word; have it hold what stands
/// behind its `esac`; or take the word for one where it is none.
#[test]
fn a_case_is_whole_whose_patterns_stand_as_deep_as_it() {
    let flat = "case $a in\nb)\n c\n ;;\n*)\n d\n ;;\nesac\n";
    let level = "case $a in\n# b\nb) # then case\nc\n;;\nesac\n";
    let nested = "case $a in\nb)\ncase $c in\nd) e ;;\nesac\n;;\nf) g ;; esac\n";
    for text in [flat, level, nested] {
        is_whole("run.sh", "a\n", text, "b)\nd() {\n  e\n}\n");
    }
    for inner in [
        "x=$(case $c in d) e ;; esac)",
        "x=\"$(case $c in d) e ;; esac)\"",
        "x=\"$(case $c in d) e;;esac)/bin\"",
        "x=$(case $c in d) e ;; esac)$(f)",
        "x=\"$(case $c in\nd) e ;;\nesac)\"",
        "x=\"$(case $c in d) e ;; esac) f\nh\"",
        "x=$(case $c in d) e \"f\nh\" ;;\nesac)",
    ] {
        let text = format!("case $a in\nb)\n{inner}\n;;\nf)\ng\n;;\nesac\n");
        is_whole("run.sh", "a\n", &text, "b)\nd() {\n  e\n}\n");
    }
    let word = format!("echo case in\na\n{flat}");
    assert_eq!(around("run.sh", &word, 2), None);
    let deeper = "case $a in\n  b)\n    c\n    ;;\n  *) d ;;\nesac\n";
    is_whole("run.sh", "a\n", deeper, "b\n");
}

/// Break: take a sign that nothing closes for the beginning of a text, and the rest of the file belongs to one block.
#[test]
fn a_sign_that_nothing_closes_begins_nothing() {
    for (file, open) in [
        ("main.tf", "a = 1 # <<EOF\nb = <<EOF\n"),
        ("run.sh", "echo it's\n"),
        ("one.js", "a = b`\n"),
    ] {
        is_whole(file, open, "one {\n  two\n}\n", "three\n");
    }
    is_whole("one.md", "```\none\n\n", "two\n", "\nthree\n");
}

/// Breaks: take a quote, a tick or a bracket of a pattern in a `${…}` for one of the code there; or take a `/` that divides for the
/// beginning of a pattern.
#[test]
fn a_pattern_in_a_hole_of_a_template_begins_no_text() {
    for hole in [
        r#"<a b="${c.replace(/"/g, "&quot;")}">"#,
        "${c.replace(/'/g, '')} it's",
        "${c.split(/[/}`]\\//)}",
        "${a / b} ${'c'} / ${d}",
    ] {
        let text = format!("function one() {{\n  return `${{two}}\n}}\n{hole}`\n}}\n");
        is_whole("one.ts", "a()\n", &text, "b()\n");
    }
}

/// Break: keep silent where a block may end too early, as nothing closes what a line of it opens, or where a part stands for all of
/// a file whose blocks have no shape; or say so of a sign that opens nothing.
#[test]
fn a_block_that_may_be_cut_says_so() {
    for (file, text, line, lines, unclosed) in [
        ("main.tf", "one {\n  a = <<EOF\nb\n}\n", 1, 1..3, Some(2)),
        ("main.tf", "a = <<EOF\nb = <<EOF\n", 2, 2..3, Some(2)),
        ("one.sql", "SELECT $a$ b;\n\nc;\n", 1, 1..2, Some(1)),
        ("run.sh", "one() {\n  a \"b\n}\n", 2, 1..4, Some(2)),
        ("run.sh", "one() {\n  a $((1 << two))\n}\n", 2, 1..4, None),
        ("one.py", "def one():\n    a = 'b\\\nc'\n", 1, 1..3, Some(2)),
        ("one.js", "one(() => {\n  a = `${`b`\n", 1, 1..3, Some(2)),
        ("one.json", "{\n  \"a\": [\n    1\n  ,\n", 3, 1..5, Some(1)),
        (
            "one.py",
            "def one(\n    a: int,\n) -> int:\n    return a\n",
            1,
            1..5,
            None,
        ),
        (
            "one.py",
            "def one(\n        a, b):\n    return a\n",
            1,
            1..4,
            None,
        ),
        ("one.py", "one(\n    a=1,\n    b=2)\n", 1, 1..4, None),
        (
            "one.ts",
            "const a = (\n  b: string,\n): string =>\n  b + 1;\n",
            1,
            1..5,
            None,
        ),
        ("one.yml", "a: [\n  b,\n  c]\n", 1, 1..4, None),
        ("run.sh", "a=(\n  b\n  c)\n", 1, 1..4, None),
        ("one.toml", "[one]\na = [\n1,\n", 2, 1..4, Some(2)),
        ("one.md", "```\none\n\ntwo\n", 2, 1..3, Some(1)),
    ] {
        let block = Blocks::of(file, text).around(line).expect("a block");
        assert_eq!((block.lines, block.unclosed), (lines, unclosed), "{text}");
    }
    let long = "A line of a file without a shape.\n".repeat(200);
    let blocks = Blocks::of("one.txt", &long);
    let part = blocks.around(100).expect("a block");
    assert_eq!(part.of, Some(1..201));
    assert_eq!(blocks.head(&(1..201)), None);

    let edge = Blocks::of("one.sol", "contract One {\nuint a;\n}\n");
    assert_eq!(edge.opens(1), None);
}

/// Break: take a line of a text in YAML that looks like a note for one on the name below that text.
#[test]
fn a_note_in_a_text_of_yaml_belongs_to_the_text() {
    let text = "one:\n  run: |\n    a\n\n    # b\n  # c\n  env: d\ntwo: >-\n  # e\n# f\nthree:\n  a: 1\n";
    let blocks = Blocks::of("ci.yml", text);
    let lines = |line| blocks.around(line).map(|block| block.lines);
    assert_eq!(lines(5), Some(1..8));
    assert_eq!(lines(9), Some(8..10));
    assert_eq!(lines(10), Some(10..13));
}

/// The fastest run of each of two sizes, one four times the other.
struct Fastest([Duration; 2]);

impl Fastest {
    /// As many rounds always run, so that one slow run of the small size hides no growth.
    const LEAST: usize = 3;
    /// As many run at most while the large size seems to take too long.
    const MOST: usize = 20;

    /// By the times that `takes` gives for the small size, at 0, and for the large one, at 1. A busy machine only ever adds time, so
    /// more rounds bring both nearer to what they take on a quiet one.
    fn of(mut takes: impl FnMut(usize) -> Duration) -> Self {
        let mut fastest = Self([Duration::MAX; 2]);
        for round in 1..=Self::MOST {
            for (size, fastest) in fastest.0.iter_mut().enumerate() {
                *fastest = takes(size).min(*fastest);
            }
            if round >= Self::LEAST && fastest.grows_with_the_size() {
                break;
            }
        }
        fastest
    }

    /// Whether the large size takes about four times as long as the small one, not sixteen times.
    fn grows_with_the_size(&self) -> bool {
        let [small, large] = self.0;
        large < small * 8
    }
}

/// Holds that the time of `reads` grows with the size of the text, not with its square.
fn grows_with_the_text(
    name: &str,
    sizes: [usize; 2],
    text: impl Fn(usize) -> String,
    reads: impl Fn(usize, &str),
) {
    let texts = sizes.map(|size| (size, text(size)));
    let fastest = Fastest::of(|nth| {
        let (size, text) = &texts[nth];
        let begins = Instant::now();
        reads(*size, text);
        begins.elapsed()
    });
    let [small, large] = fastest.0;
    assert!(
        fastest.grows_with_the_size(),
        "{name}: {small:?} at {}, {large:?} at {}",
        sizes[0],
        sizes[1]
    );
}

/// Breaks: judge by rounds that all ran while the machine was busy; or let time that grows with the square pass, in later rounds or
/// where the first run of the small size was slow.
#[test]
fn a_busy_machine_hides_no_growth_and_makes_none() {
    let times = |small: u64, large: u64| [small, large].map(Duration::from_millis);
    let grows = |busy: usize, slowed: [Duration; 2], quiet: [Duration; 2]| {
        let mut runs = [0; 2];
        Fastest::of(|size| {
            runs[size] += 1;
            if runs[size] <= busy {
                slowed[size]
            } else {
                quiet[size]
            }
        })
        .grows_with_the_size()
    };
    assert!(grows(Fastest::MOST - 1, times(10, 90), times(10, 40)));
    assert!(!grows(0, times(10, 160), times(10, 160)));
    assert!(!grows(Fastest::LEAST - 1, times(40, 160), times(10, 160)));
}

/// Break: look for the end of a text from each sign that begins one, though none stands below or on its line; or read all of the
/// file or of a long line for each text that ends at once.
#[test]
fn many_texts_and_signs_take_no_longer_each() {
    type Text = fn(usize) -> String;
    let sizes = [10_000, 40_000];
    let texts: [(&str, &str, Text); 10] = [
        ("one.js", "escaped quotes", |size| {
            format!("a = \"{}", "\\\"".repeat(size))
        }),
        ("one.js", "open patterns", |size| "=/[".repeat(size)),
        ("one.js", "open patterns in a template", |size| {
            format!("`${{{}", "=/[".repeat(size))
        }),
        ("one.js", "calls on one line", |size| {
            "a(\"b\", /c/);".repeat(size)
        }),
        ("one.rs", "calls", |size| "a(\"b\");\n".repeat(size)),
        ("run.sh", "texts of a name each", |size| {
            (0..size).map(|nth| format!("a <<A{nth}\n")).collect()
        }),
        ("run.sh", "texts on one line", |size| "a <<b ".repeat(size)),
        ("run.sh", "open commands", |size| "a \"$(b\n".repeat(size)),
        ("run.sh", "nested cases", |size| {
            "case a in\n".repeat(size / 2) + &"esac\n".repeat(size / 2)
        }),
        ("one.sql", "signs of a name each", |size| {
            (0..size).map(|nth| format!("$a{nth}$ ")).collect()
        }),
    ];
    for (file, name, text) in texts {
        grows_with_the_text(&format!("{file}, {name}"), sizes, text, |_, text| {
            Blocks::of(file, text).around(1);
        });
    }
    for (file, line) in [
        ("main.tf", "a = <<EOF\n"),
        ("one.sql", "SELECT $a$ || $b;\n"),
        ("one.js", "/* a\n"),
        ("one.toml", "a = [\n"),
    ] {
        let text = |size| line.repeat(size);
        grows_with_the_text(&format!("{file}, {line:?}"), sizes, text, |size, text| {
            let last = u32::try_from(size).expect("a line") - 1;
            assert!(Blocks::of(file, text).around(last).is_some() || file != "one.sql");
        });
    }
}

/// Breaks: print a block past the bound; pass over an inner one that has room; or hide that the lines are a part, and of what.
#[test]
fn of_a_block_above_the_bound_a_part_stands_that_names_it() {
    let step =
        |nth: u32| format!("    - name: step {nth}\n      run: {}\n", "x".repeat(80));
    let steps: String = (1..=100).map(step).collect();
    let text = format!("jobs:\n  test:\n    steps:\n{steps}  small:\n    needs: test\n");
    let blocks = Blocks::of("ci.yml", &text);
    let whole = Some(1..206);
    assert_eq!(
        blocks.around(103),
        Some(Block {
            lines: 102..104,
            of: whole.clone(),
            unclosed: None,
        })
    );
    assert_eq!(
        blocks.around(205),
        Some(Block {
            lines: 204..206,
            of: whole,
            unclosed: None,
        })
    );

    let flat: String = (1..=400)
        .map(|nth| format!("  key{nth} = \"value\"\n"))
        .collect();
    let text = format!("locals {{\n{flat}}}\n");
    let Block { lines, of, .. } =
        Blocks::of("main.tf", &text).around(200).expect("a part");
    assert_eq!(of, Some(1..403));
    assert!(lines.contains(&200), "{lines:?}");
    let held = text
        .lines()
        .skip(lines.start as usize - 1)
        .take(lines.len());
    let size: usize = held.map(|line| line.len() + 9).sum();
    assert!(
        (Outside::MOST / 2..=Outside::MOST).contains(&size),
        "{size}"
    );
}

/// Break: read a file from its beginning, a long block to its end, or a run of comments or of blank lines, for each line that is
/// asked for or read.
#[test]
fn many_lines_of_a_long_file_take_no_longer_each() {
    let items = |size| {
        let item = |nth| format!("    {{\n      \"id\": {nth}\n    }},\n");
        let items: String = (0..size).map(item).collect();
        format!("{{\n  \"all\": [\n{items}  ]\n}}\n")
    };
    grows_with_the_text("items", [2_500, 10_000], items, |size, text| {
        let size = u32::try_from(size).expect("a line");
        let blocks = Blocks::of("all.json", text);
        for nth in 0..size {
            let first = nth * 3 + 3;
            let block = blocks.around(first + 1).expect("a block");
            assert_eq!(block.lines, first..first + 3);
            assert_eq!(block.of, Some(1..size * 3 + 5));
        }
    });
    for name in ["# a note\n", "\n"] {
        let runs = |size| {
            let run = name.repeat(size);
            format!("jobs:\n{run}  one:\n    two: 2\n{run}")
        };
        grows_with_the_text(
            &format!("{name:?}"),
            [10_000, 40_000],
            runs,
            |size, text| {
                let size = u32::try_from(size).expect("a line");
                let blocks = Blocks::of("ci.yml", text);
                let block = blocks.around(size + 3).expect("a block");
                assert_eq!(block.lines, size + 2..size + 4, "{name}");
                assert_eq!(block.of, Some(1..size + 4), "{name}");
                for line in size + 100..size * 2 {
                    assert_eq!(blocks.around(line), None, "{name}");
                }
            },
        );
    }
}
