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
        })
    );
    assert_eq!(
        blocks.around(205),
        Some(Block {
            lines: 204..206,
            of: whole,
        })
    );

    let flat: String = (1..=400)
        .map(|nth| format!("  key{nth} = \"value\"\n"))
        .collect();
    let text = format!("locals {{\n{flat}}}\n");
    let Block { lines, of } = Blocks::of("main.tf", &text).around(200).expect("a part");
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
    let item = |nth: u32| format!("    {{\n      \"id\": {nth}\n    }},\n");
    let items: String = (0..10_000).map(item).collect();
    let text = format!("{{\n  \"all\": [\n{items}  ]\n}}\n");
    let begins = Instant::now();
    let blocks = Blocks::of("all.json", &text);
    for nth in 0..10_000 {
        let first = nth * 3 + 3;
        let block = blocks.around(first + 1).expect("a block");
        assert_eq!(block.lines, first..first + 3);
        assert_eq!(block.of, Some(1..30_005));
    }
    for name in ["# a note\n", "\n"] {
        let run = name.repeat(40_000);
        let text = format!("jobs:\n{run}  one:\n    two: 2\n{run}");
        let blocks = Blocks::of("ci.yml", &text);
        let block = blocks.around(40_003).expect("a block");
        assert_eq!(block.lines, 40_002..40_004, "{name}");
        assert_eq!(block.of, Some(1..40_004), "{name}");
        for line in 40_100..80_000 {
            assert_eq!(blocks.around(line), None, "{name}");
        }
    }
    let took = begins.elapsed();
    assert!(took < Duration::from_secs(5), "{took:?}");
}
