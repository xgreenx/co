//! What a change longer than a review leaves to its names.

use std::{
    fs,
    path::PathBuf,
};

use co_callers::RustItems;
use co_core::{
    Env,
    PullRequestRef,
    ReviewLength,
    Sha,
    WholeSteps,
};
use co_fixtures::{
    Suite,
    github::Repo as _,
    tasks::commit_id,
};
use co_review::{
    change::Checkout,
    kept::{
        Held,
        Look,
    },
    reading::{
        Beside,
        Head,
        Patches,
        Printed,
        Reading,
        Room,
    },
};

use crate::fixture::{
    Outcome,
    Tree as _,
};

/// A clone with a change of each kind, one commit behind the other.
struct Change {
    path: PathBuf,
    pr: PullRequestRef,
    commits: Vec<Sha>,
    /// The clone goes with it.
    _suite: Suite,
}

/// A change as its reviewer gets it.
struct Given {
    beside: Beside,
    text: String,
}

/// A function of `lines` lines that says `word` in each.
fn function(name: &str, lines: usize, word: &str) -> String {
    let body = format!("    {word}();\n").repeat(lines);
    format!("/// What it does.\nfn {name}() {{\n{body}}}\n\n")
}

impl Change {
    fn of(commits: &[&[(&str, Option<String>)]]) -> Outcome<Change> {
        let suite = Suite::open()?;
        let path = suite.root().join("clone");
        fs::create_dir(&path)?;
        path.run(&["init", "-q", "-b", "main"]);
        let mut done = Vec::new();
        for files in commits {
            for (file, text) in *files {
                let at = path.join(file);
                fs::create_dir_all(at.parent().ok_or("no folder")?)?;
                match text {
                    Some(text) => path.put(file, text)?,
                    None => fs::remove_file(at)?,
                }
            }
            done.push(commit_id(&path.commit_all("a commit")));
        }
        Ok(Change {
            path,
            pr: "https://github.com/acme/shop/pull/7".parse()?,
            commits: done,
            _suite: suite,
        })
    }

    /// What its first commit had, then a change that adds to each kind of file and edits one function.
    fn of_each_kind() -> Outcome<Change> {
        let stood = |word: &str| function("stood", 5, word);
        let tests = function("a_test_whose_whole_name_says_what_it_shows", 300, "tested")
            + &function("another_test", 200, "tested");
        let code = function("added", 400, "added") + &function("small", 3, "added");
        Change::of(&[
            &[("src/a.rs", Some(stood("was")))],
            &[
                ("src/a.rs", Some(stood("is"))),
                ("src/b.rs", Some(code)),
                ("tests/it/main.rs", Some(tests)),
                ("tests/it/case.hex", Some("00ff\n".repeat(2000))),
            ],
        ])
    }

    /// The change from the first commit to the one at `to`, for a review with room for `left` bytes.
    fn given(&self, to: usize, left: usize, held: Option<&Look>) -> Outcome<Given> {
        let clone = Checkout::at(&*self.path);
        let (base, head) = (&self.commits[0], &self.commits[to]);
        let (from, until) = (base.to_string(), head.to_string());
        let plain = String::from_utf8(clone.tree_diff(&from, &until)?)?;
        let whole = clone.clone().by_function().tree_diff(&from, &until)?;
        let whole = String::from_utf8(whole)?;
        let at = Head {
            clone: &clone,
            commit: head,
            pr: &self.pr,
            copy: None,
        };
        let patches = Patches {
            plain: &plain,
            whole: &whole,
            from: Some(base),
        };
        let length = ReviewLength::default();
        let room = Room {
            length,
            callers: Some(WholeSteps::UpTo(1)),
            taken: length.bytes() - left,
        };
        let held = held
            .map(|look| Held::at(look, &clone, (base, head), &plain))
            .transpose()?;
        let beside = at.beside(patches, None, room, held.as_ref())?;
        let text = Reading::of("", &whole, &beside, Printed::of(&Env::default()));
        Ok(Given {
            text: text.parts().concat(),
            beside,
        })
    }

    fn look(&self, to: usize, given: &Given) -> Look {
        Look {
            head: self.commits[to].clone(),
            base: self.commits[0].clone(),
            known: given.beside.known.clone(),
            parts: Vec::new(),
            words: [].into(),
            given: None,
        }
    }

    fn code(&self, to: usize) -> String {
        format!("co code --at acme/shop@{}", self.commits[to])
    }
}

impl Given {
    /// How many lines stand of the test data, the tests, the new code and the edited function.
    fn stands(&self) -> [usize; 4] {
        ["+00ff", "+    tested();", "+    added();", "+    is();"]
            .map(|line| self.text.matches(line).count())
    }
}

/// Breaks: let code leave before tests, or an edited place before new code; leave out more than the length asks; go past the
/// length with the names; or print the names where all has room.
#[test]
fn what_readers_ask_for_least_leaves_first() -> Outcome {
    let change = Change::of_each_kind()?;
    let cases = [
        (100_000, [2000, 500, 403, 5]),
        (30_000, [0, 500, 403, 5]),
        (16_000, [0, 200, 403, 5]),
        (11_000, [0, 0, 403, 5]),
        (6_000, [0, 0, 3, 5]),
    ];
    for (left, stands) in cases {
        let given = change.given(1, left, None)?;
        assert_eq!(given.stands(), stands, "{left}: {}", given.text);
        assert!(given.text.len() <= left, "{} of {left}", given.text.len());
        let is_cut = stands != [2000, 500, 403, 5];
        assert_eq!(given.beside.left.is_empty(), !is_cut);
        assert_eq!(given.beside.too_long.is_empty(), !is_cut);
        assert!(!given.text.contains("smaller request"));
    }
    Ok(())
}

/// Breaks: hide the name, the place or the size of what left, or the command that prints it; cut the name of a test; or leave
/// the head of a file as if all of it stood.
#[test]
fn what_left_is_named_with_its_place_its_size_and_its_command() -> Outcome {
    let change = Change::of_each_kind()?;
    let given = change.given(1, 6_000, None)?;
    let code = change.code(1);
    for told in [
        "\ntests/it/case.hex: new, all of it, ".to_owned(),
        format!("`{code} tests/it/case.hex:1-2000`"),
        "\ntests/it/main.rs: new, all of it, ".to_owned(),
        "- `fn a_test_whose_whole_name_says_what_it_shows()` lines 1-304, ".to_owned(),
        "- `fn another_test()` lines 305-508, ".to_owned(),
        "\nsrc/b.rs: new, 1 of its places, ".to_owned(),
        format!("`{code} src/b.rs:1-404`"),
        "- `fn added()` lines 1-404, ".to_owned(),
        "1 places of it stand above by their names alone\n".to_owned(),
    ] {
        assert!(given.text.contains(&told), "{told}: {}", given.text);
    }
    Ok(())
}

/// Breaks: name lines that went by a command that prints what stands now alone; or give one that fails for a file that is gone.
#[test]
fn what_went_is_printed_by_git() -> Outcome {
    let was = function("edited", 300, "was");
    let change = Change::of(&[
        &[
            ("src/a.rs", Some(was)),
            ("tests/gone.rs", Some(function("gone", 300, "gone"))),
        ],
        &[
            ("src/a.rs", Some(function("edited", 300, "is"))),
            ("tests/gone.rs", None),
        ],
    ])?;
    let given = change.given(1, 4_000, None)?;
    let commands = given.text.split('`');
    let commands: Vec<&str> = commands.filter(|said| said.starts_with("git ")).collect();
    assert_eq!(commands.len(), 2, "{}", given.text);
    let printed = commands.iter().map(|command| {
        let words: Vec<&str> = command.split(' ').skip(1).collect();
        change.path.run(&words)
    });
    let printed: String = printed.collect();
    for went in ["-    was();\n", "    gone();\n"] {
        assert_eq!(printed.matches(went).count(), 300, "{went}");
    }
    assert!(
        given
            .text
            .contains(&format!("`{} src/a.rs:", change.code(1))),
        "{}",
        given.text
    );
    Ok(())
}

/// Breaks: give the names of very many small functions more room than an eighth of what left; or keep silent that some have no
/// name here.
#[test]
fn the_largest_of_many_small_functions_are_named() -> Outcome {
    let tests: String = (0..900)
        .map(|at| function(&format!("one_of_many_{at}"), 6, "tested"))
        .collect();
    let tests = tests + &function("the_largest", 100, "tested");
    let change = Change::of(&[
        &[("a.md", Some("a\n".to_owned()))],
        &[("tests/it.rs", Some(tests))],
    ])?;
    let given = change.given(1, 30_000, None)?;
    let (names, _) = given
        .text
        .split_once(" smaller ones more\n")
        .ok_or("none is counted")?;
    let named = names.matches("- `fn one_of_many_").count();
    let more: usize = names.rsplit("- ").next().ok_or("no count")?.parse()?;
    assert_eq!(named + more, 900);
    assert!(names.contains("- `fn the_largest()` lines "), "{names}");
    assert!(names.contains("tests/it.rs: new, all of it, "), "{names}");
    Ok(())
}

/// Breaks: go past the length where no piece is long enough to leave by itself, or where even the names have no room.
#[test]
fn many_small_files_fit_too() -> Outcome {
    let names: Vec<String> = (0..300).map(|at| format!("src/f{at}.rs")).collect();
    let files = names.iter().map(|name| {
        let text = function("one", 3, "one") + &function("two", 3, "two");
        (name.as_str(), Some(text))
    });
    let files: Vec<_> = files.collect();
    let change = Change::of(&[&[("a.md", Some("a\n".to_owned()))], &files])?;
    for left in [60_000, 10_000] {
        let given = change.given(1, left, None)?;
        assert!(given.text.len() <= left, "{} of {left}", given.text.len());
        let named = given.text.matches("new, all of it").count();
        let standing = given.text.matches("diff --git").count();
        let more = given.text.split("\n").find_map(|line| {
            let count = line.split_once(" files more, which have no room here by name");
            count?.0.parse::<usize>().ok()
        });
        assert_eq!(named + standing + more.unwrap_or_default(), 300, "{left}");
    }
    Ok(())
}

/// The first look leaves the tests out, then a commit adds a function and edits a test that was not shown. Breaks: name the new
/// function alone; say of what was never shown that it was read, or keep its name silent; say nothing of a test that changed;
/// take a file that left for one that the change gave back; or show again what was read.
#[test]
fn a_later_look_names_again_what_was_never_shown() -> Outcome {
    let stood = |word: &str| function("stood", 5, word);
    let test =
        |word: &str| function("long_test", 300, word) + &function("other", 300, "tested");
    let code = function("added", 300, "added");
    let change = Change::of(&[
        &[("src/a.rs", Some(stood("was")))],
        &[
            ("src/a.rs", Some(stood("is"))),
            ("src/b.rs", Some(code.clone())),
            ("tests/it.rs", Some(test("tested"))),
        ],
        &[("src/b.rs", Some(code + &function("fixed", 20, "fixed")))],
    ])?;
    let first = change.given(1, 12_000, None)?;
    assert_eq!(first.stands(), [0, 0, 300, 5], "{}", first.text);
    let second = change.given(2, 12_000, Some(&change.look(1, &first)))?;
    assert_eq!(
        second.text.matches("fixed();").count(),
        20,
        "{}",
        second.text
    );
    assert_eq!(
        second.text.matches("added();").count(),
        0,
        "{}",
        second.text
    );
    for told in [
        "- `fn long_test()` lines 1-304, ",
        "but for what stands by its name alone",
        "\ntests/it.rs: new, all of it, ",
    ] {
        assert!(second.text.contains(told), "{told}: {}", second.text);
    }
    assert!(
        !second.text.contains("as they were again"),
        "{}",
        second.text
    );
    // With more room a later look shows it.
    let third = change.given(2, 18_000, Some(&change.look(1, &first)))?;
    assert_eq!(
        third.text.matches("    tested();").count(),
        600,
        "{}",
        third.text
    );
    assert!(!third.text.contains("by its name alone"), "{}", third.text);
    Ok(())
}

/// Breaks: count a piece as saved though the line that names it takes as much, so that a rename a little over the length leaves
/// without a changed line.
#[test]
fn as_much_of_many_small_edits_stands_as_has_room() -> Outcome {
    let names: Vec<String> = (0..400).map(|at| format!("src/f{at}.rs")).collect();
    let files = |word: &str| -> Vec<_> {
        let files = names.iter();
        files
            .map(|name| (name.as_str(), Some(function("edited", 1, word))))
            .collect()
    };
    let change = Change::of(&[&files("was"), &files("is")])?;
    let all = change.given(1, 300_000, None)?.text.len();
    for (share, stands) in [(97, 350), (50, 100)] {
        let left = all * share / 100;
        let given = change.given(1, left, None)?;
        let edited = given.text.matches("+    is();").count();
        assert!((stands..400).contains(&edited), "{edited} at {share}");
        let named = given.text.matches(" bytes, `fn edited()`").count();
        assert_eq!(named + edited, 400, "at {share}");
        assert!(given.text.len() <= left, "{} of {left}", given.text.len());
    }
    Ok(())
}

/// Breaks: take a piece of which its reader has one line for one that they have whole, so that what comes into it since goes
/// past the length, or stands nowhere.
#[test]
fn what_comes_into_a_shown_file_keeps_the_length() -> Outcome {
    let long = "    added();\n".repeat(3_000);
    let cases = [
        (
            "src/a.rs",
            "fn shown() {\n    first();\n",
            "}\n",
            "in fn shown()",
        ),
        (
            "src/a.sol",
            "contract A {\n    first();\n",
            "}\n",
            "added();",
        ),
        ("tests/case.hex", "00\n01\n", "02\n", "added();"),
        ("src/a.py", "def shown():\n    first()\n", "\n", "added();"),
    ];
    for (file, head, end, name) in cases {
        let change = Change::of(&[
            &[("a.md", Some("a\n".to_owned()))],
            &[(file, Some(format!("{head}{end}")))],
            &[(file, Some(format!("{head}{long}{end}")))],
        ])?;
        let first = change.given(1, 8_000, None)?;
        assert_eq!(first.beside.left, [""; 0], "{file}");
        let second = change.given(2, 8_000, Some(&change.look(1, &first)))?;
        let text = &second.text;
        assert!(text.len() <= 8_000, "{file}: {}", text.len());
        assert!(text.contains(&format!("- `{name}` lines 3-300")), "{text}");
        assert!(
            text.contains(" prints the change as at a first look, "),
            "{text}"
        );
        assert_eq!(text.matches("first()").count(), 0, "{text}");
    }
    Ok(())
}

/// Breaks: name the function that went for the one that took its place, or an edit by the line that it begins with; or say of a
/// contract no more than its first line.
#[test]
fn a_piece_has_the_name_of_what_holds_it() -> Outcome {
    let edited = |word: &str| {
        let lines = function("long", 300, "stays");
        lines.replacen("    stays();\n}", &format!("    stays();\n{word}}}"), 1)
    };
    let pay = format!(
        "// SPDX\npragma solidity ^0.8.0;\n\nabstract contract Shop is Base {{\n    uint256 fee;\n\n    /// Pays.\n    function pay(\
         uint256 a) external {{\n{}    }}\n\n    function drain() external {{\n{}    }}\n}}\n",
        "        if (a > 0) { paid(); }\n".repeat(300),
        "        drained();\n".repeat(300)
    );
    let package = |more: &str| format!("{{\n  \"name\": \"a\"{more}\n}}\n");
    let scripts = ",\n  \"postinstall\": \"run\"".repeat(200);
    let change = Change::of(&[
        &[
            ("src/a.rs", Some(function("old_name", 300, "was"))),
            ("src/b.rs", Some(edited(""))),
            ("package.json", Some(package(""))),
        ],
        &[
            ("src/a.rs", Some(function("new_name", 300, "is"))),
            ("src/b.rs", Some(edited(&"    more();\n".repeat(300)))),
            ("src/Shop.sol", Some(pay)),
            ("package.json", Some(package(&scripts))),
        ],
    ])?;
    let given = change.given(1, 5_000, None)?;
    let text = &given.text;
    for told in [
        "- `fn new_name()` lines 1-304, ",
        "- `in fn long()` lines ",
        "- `function pay(uint256 a) external` lines 7-310, ",
        "- `function drain() external` lines 311-",
        "- `\"name\": \"a\"` lines ",
    ] {
        assert!(text.contains(told), "{told}: {text}");
    }
    assert!(!text.contains("- `fn old_name()"), "{text}");
    Ok(())
}

/// Breaks: take the names off the end of the list, whatever they stand for; or give no command for those that went.
#[test]
fn many_small_files_hide_no_large_one() -> Outcome {
    let names: Vec<String> = (0..1_500).map(|at| format!("a/f{at}.md")).collect();
    let files = names.iter();
    let files = files.map(|name| (name.as_str(), Some("one line of prose\n".repeat(8))));
    let mut files: Vec<_> = files.collect();
    files.push(("z/keys.rs", Some(function("signs", 300, "signs"))));
    let change = Change::of(&[&[("a.txt", Some("a\n".to_owned()))], &files])?;
    let given = change.given(1, 20_000, None)?;
    let text = &given.text;
    assert!(text.len() <= 20_000, "{}", text.len());
    assert!(text.contains("z/keys.rs"), "{text}");
    assert!(text.contains("fn signs()"), "{text}");
    let (_, lists) = text
        .split_once("no room here by name: `git ")
        .ok_or("none")?;
    let (lists, _) = lists.split_once('`').ok_or("no end")?;
    let words: Vec<&str> = lists.split(' ').collect();
    assert!(change.path.run(&words).contains("1501 files changed"));
    Ok(())
}

/// Breaks: speak of a list where nothing left.
#[test]
fn a_later_look_without_a_list_speaks_of_none() -> Outcome {
    let code = function("added", 300, "added");
    let change = Change::of(&[
        &[("a.md", Some("a\n".to_owned()))],
        &[("src/b.rs", Some(code.clone()))],
        &[("src/b.rs", Some(code + &function("fixed", 200, "fixed")))],
    ])?;
    let first = change.given(1, 8_000, None)?;
    assert_eq!(first.beside.left, [""; 0]);
    let second = change.given(2, 8_000, Some(&change.look(1, &first)))?;
    let text = &second.text;
    assert_eq!(text.matches("fixed();").count(), 200, "{text}");
    assert!(
        text.contains("more than the 150000 of one review"),
        "{text}"
    );
    assert!(!text.contains("by its name alone"), "{text}");
    assert!(!text.contains("its functions whole"), "{text}");
    Ok(())
}

/// Breaks: leave out a function of an `impl`, a trait or a test; or take the comment above one for another's.
#[test]
fn the_items_of_a_file_have_their_lines() {
    let text = "use a::b;\n\n/// One.\nstruct One;\n\nimpl One {\n    /// Runs.\n    fn runs(&self) {\n    }\n\n    const A: u8 = 1;\n}\n\n\
                #[test]\nfn a_test() {\n}\n";
    let RustItems(items) = RustItems::of(text);
    assert_eq!(items, [3..=4, 7..=9, 11..=11, 14..=16]);
    assert_eq!(RustItems::of("fn {"), RustItems::default());
}
