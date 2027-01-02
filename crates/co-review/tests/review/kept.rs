//! What a reviewer reads of a change that they read at an earlier commit.

use std::{
    collections::BTreeSet,
    fs,
    path::PathBuf,
};

use co_callers::{
    Answer,
    Namer,
    Place,
    Reaches,
    Step,
    Upward,
};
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
    two_chats::{
        MARK,
        PART,
        Versions,
    },
};
use co_review::{
    change::Checkout,
    kept::{
        Held,
        Kept,
        Look,
        NotCarried,
        mark,
    },
    reading::{
        Head,
        Printed,
        Reading,
        Room,
    },
};

use crate::fixture::{
    Outcome,
    Tree as _,
};

/// A function `name` of ten lines, `<name>(0);` to `<name>(9);`.
fn function(name: &str) -> String {
    let lines: String = (0..10)
        .map(|line| format!("    {name}({line});\n"))
        .collect();
    format!("fn {name}() {{\n{lines}}}\n\n")
}

/// A function in the twelve lines of `file` from `line` on, which calls what changed.
fn caller(name: &str, file: &str, line: u32) -> Namer {
    Namer {
        step: Step {
            name: name.to_owned(),
            at: Place {
                file: file.to_owned(),
                line,
            },
            body: line..line + 12,
            unsure: false,
        },
        uses: vec!["changed".to_owned()],
        calls: Vec::new(),
    }
}

/// A repository whose commits a reviewer reads one after the other.
struct Case {
    path: PathBuf,
    base: Sha,
    pr: PullRequestRef,
    /// Up to which step up the call stack callers stand whole; none for the change alone.
    callers: Option<WholeSteps>,
    _suite: Suite,
}

impl Case {
    /// Its first commit, where the change begins, holds `files`.
    fn of(files: &[(&str, &str)]) -> Outcome<Case> {
        let suite = Suite::open()?;
        let path = suite.root().join("clone");
        fs::create_dir(&path)?;
        path.run(&["init", "-q", "-b", "main"]);
        for (name, text) in files {
            path.put(name, text)?;
        }
        Ok(Case {
            base: commit_id(&path.commit_all("the base")),
            pr: "https://github.com/acme/shop/pull/7".parse()?,
            callers: Some(WholeSteps::UpTo(1)),
            path,
            _suite: suite,
        })
    }

    /// Commits `files`, each with its text.
    fn commit(&self, files: &[(&str, &str)]) -> Outcome<Sha> {
        for (name, text) in files {
            self.path.put(name, text)?;
        }
        Ok(commit_id(&self.path.commit_all("a step")))
    }

    /// What the reader who has the look `before` is told at `head`, where `callers` call what changed, and their look then.
    fn reads(
        &self,
        head: &Sha,
        callers: Vec<Namer>,
        before: Option<&Look>,
    ) -> Outcome<(String, Look)> {
        let clone = Checkout::at(&*self.path);
        let diff = clone
            .clone()
            .by_function()
            .tree_diff(self.base.as_str(), head.as_str())?;
        let diff = String::from_utf8_lossy(&diff);
        let held = before.map(|look| Held::at(look, &clone, (&self.base, head), &diff));
        let held = held.transpose()?;
        let answer = Answer::Reaches(Reaches {
            index: head.clone(),
            source: Default::default(),
            changed: Vec::new(),
            named: Vec::new(),
            steps: vec![Upward {
                callers,
                types: Vec::new(),
            }],
            users: Vec::new(),
            by_type: Vec::new(),
            heads: Vec::new(),
            outline: Vec::new(),
            gaps: Vec::new(),
        });
        let at = Head {
            clone: &clone,
            commit: head,
            pr: &self.pr,
            copy: None,
        };
        let room = Room {
            length: ReviewLength::default(),
            callers: self.callers,
            taken: 0,
        };
        let beside = at.beside(&*diff, Some(&answer), room, held.as_ref())?;
        let printed = Printed::of(&Env::default());
        let text = Reading::of("", &diff, &beside, printed).parts().concat();
        let look = Look {
            head: head.clone(),
            base: self.base.clone(),
            known: beside.known,
            parts: Vec::new(),
            words: BTreeSet::new(),
            given: None,
        };
        Ok((text, look))
    }
}

/// Breaks: print a function again that did not change, or the lines around one that did; leave out a caller that is new, or
/// what changed of one that was read; keep silent of what moved or stands around the change no longer; or hide since when
/// the text tells.
#[test]
fn a_later_look_tells_only_what_is_new() -> Outcome {
    let (one, two, three) = (function("one"), function("two"), function("three"));
    let calls = function("near") + &function("far") + &function("late");
    let case = Case::of(&[("a.rs", &(one.clone() + &two + &three)), ("b.rs", &calls)])?;
    let first =
        one.replace("one(4)", "changed(4)") + &two.replace("two(4)", "changed(4)");
    let head = case.commit(&[("a.rs", &(first.clone() + &three))])?;
    let callers = |late| {
        let mut callers = vec![caller("near", "b.rs", 1)];
        callers.push(match late {
            true => caller("late", "b.rs", 28),
            false => caller("far", "b.rs", 14),
        });
        callers
    };
    let (text, look) = case.reads(&head, callers(false), None)?;
    assert!(!text.contains("Since your look"), "{text}");
    assert!(
        text.contains("near(3)") && text.contains("far(3)"),
        "{text}"
    );

    let second = first.replace("two(7)", "again(7)");
    let calls = calls.replace("near(5);", "near(5);\n    more(5);");
    let next = case.commit(&[("a.rs", &(second + &three)), ("b.rs", &calls)])?;
    let (text, look) = case.reads(&next, callers(true), Some(&look))?;
    assert!(
        text.contains(&format!("Since your look at {head}: ")),
        "{text}"
    );
    assert!(
        text.contains("\n    22 -    two(7);\n    22 +    again(7);\n"),
        "{text}"
    );
    assert!(
        !text.contains("one(") && !text.contains("changed(4)"),
        "{text}"
    );
    assert!(
        text.contains("\n     8 +    more(5);\n") && !text.contains("near(3)"),
        "{text}"
    );
    assert!(
        text.contains("    late(0);") && text.contains("    late(9);"),
        "{text}"
    );
    assert!(!text.contains("far(3)"), "{text}");
    assert!(
        text.contains("No longer around the change, else as you read it: `far` b.rs"),
        "{text}"
    );
    assert!(text.contains("`far` b.rs:14 is at 15"), "{text}");

    // Nothing changed: its reader has all of it, by both looks.
    let (text, _) = case.reads(&next, callers(true), Some(&look))?;
    assert!(text.contains(" 0 lines, and 0 that went"), "{text}");
    assert!(
        !text.contains("(4)") && !text.contains("diff --git"),
        "{text}"
    );
    Ok(())
}

/// Breaks: tell a changed line again since a push moved it, or give it the number that it had.
#[test]
fn a_line_that_only_moved_is_not_new() -> Outcome {
    let text = function("one") + &function("two");
    let case = Case::of(&[("a.rs", &text)])?;
    let changed = text.replace("two(4)", "changed(4)");
    let head = case.commit(&[("a.rs", &changed)])?;
    let (told, look) = case.reads(&head, Vec::new(), None)?;
    assert!(
        told.contains("\n-    two(4);\n19+    changed(4);\n20     two(5);\n"),
        "{told}"
    );
    let moved = changed.replacen("    one(0);\n", "    one(0);\n    more();\n", 1);
    let next = case.commit(&[("a.rs", &moved)])?;
    let (told, _) = case.reads(&next, Vec::new(), Some(&look))?;
    assert!(told.contains("\n     3 +    more();\n"), "{told}");
    assert!(
        !told.contains("changed(4)") && !told.contains("two(5)"),
        "{told}"
    );
    let (told, _) = case.reads(&next, Vec::new(), None)?;
    assert!(told.contains("\n20+    changed(4);\n"), "{told}");
    Ok(())
}

/// Breaks: say nothing where a push takes a part of the change back, so that its reader goes on with code that is no more.
#[test]
fn a_change_taken_back_is_told() -> Outcome {
    let text = function("one") + &function("two");
    let case = Case::of(&[
        ("a.rs", &text),
        ("gone.rs", &function("lost")),
        ("c.rs", "c\n"),
    ])?;
    let changed = text.replace("one(4)", "changed(4)");
    fs::remove_file(case.path.join("gone.rs"))?;
    let head = case.commit(&[("a.rs", &changed), ("c.rs", "d\n")])?;
    let (_, look) = case.reads(&head, Vec::new(), None)?;
    let next = case.commit(&[("a.rs", &text), ("gone.rs", &function("lost"))])?;
    let (told, _) = case.reads(&next, Vec::new(), Some(&look))?;
    assert!(
        told.contains("     6 -    changed(4);\n     6 +    one(4);\n"),
        "{told}"
    );
    assert!(
        told.contains("as they were again: a.rs, gone.rs\n"),
        "{told}"
    );
    Ok(())
}

/// Breaks: tell the functions of one file by their name alone, and one that changed counts as the other.
#[test]
fn two_functions_of_one_name_stay_apart() -> Outcome {
    let twins = function("same") + &function("same");
    let case = Case::of(&[("a.rs", "one\n"), ("b.rs", &twins)])?;
    let callers = || vec![caller("same", "b.rs", 1), caller("same", "b.rs", 14)];
    let head = case.commit(&[("a.rs", "two\n")])?;
    let (_, look) = case.reads(&head, callers(), None)?;
    let at = twins.rfind("same(5)").ok_or("no line")?;
    let changed = format!("{}other(5){}", &twins[..at], &twins[at + 7..]);
    let next = case.commit(&[("b.rs", &changed)])?;
    let (told, _) = case.reads(&next, callers(), Some(&look))?;
    assert!(
        told.contains("    20 -    same(5);\n    20 +    other(5);\n"),
        "{told}"
    );
    assert!(!told.contains("     7 "), "{told}");
    Ok(())
}

/// Breaks: believe git's word that a file is a binary one, and what changed in it counts as read.
#[test]
fn a_file_that_git_calls_binary_is_followed_by_its_lines() -> Outcome {
    let zero = function("zero") + "// \0\n";
    let marked = function("marked");
    let files = [
        (".gitattributes", "marked.rs -diff\n"),
        ("a.rs", "one\n"),
        ("zero.rs", &zero),
        ("marked.rs", &marked),
    ];
    let case = Case::of(&files)?;
    let callers = || {
        vec![
            caller("zero", "zero.rs", 1),
            caller("marked", "marked.rs", 1),
        ]
    };
    let head = case.commit(&[("a.rs", "two\n")])?;
    let (_, look) = case.reads(&head, callers(), None)?;
    let next = case.commit(&[
        ("zero.rs", &zero.replace("zero(5)", "steal(5)")),
        ("marked.rs", &marked.replace("marked(5)", "steal(5)")),
    ])?;
    let (told, _) = case.reads(&next, callers(), Some(&look))?;
    assert_eq!(told.matches("     7 +    steal(5);\n").count(), 2, "{told}");
    Ok(())
}

/// Breaks: say nothing of code that a push deletes, whether its reader had it or not; or tell again what was deleted at the
/// look before.
#[test]
fn a_deletion_is_told_once() -> Outcome {
    let text = function("one") + &function("two") + &function("three");
    let case = Case::of(&[("a.rs", &text), ("b.rs", &function("unread"))])?;
    let without = text.replace(&function("one"), "");
    let head = case.commit(&[("a.rs", &without)])?;
    let (told, look) = case.reads(&head, Vec::new(), None)?;
    assert!(told.contains("-    one(3);"), "{told}");
    fs::remove_file(case.path.join("b.rs"))?;
    let next = case.commit(&[("a.rs", &without.replace(&function("three"), ""))])?;
    let (told, look) = case.reads(&next, Vec::new(), Some(&look))?;
    assert!(
        told.contains("-    three(3);") && told.contains("-    unread(3);"),
        "{told}"
    );
    assert!(!told.contains("one(3)"), "{told}");
    let last = case.commit(&[("c.rs", "c\n")])?;
    let (told, _) = case.reads(&last, Vec::new(), Some(&look))?;
    assert!(!told.contains("(3)") && told.contains("+c\n"), "{told}");
    Ok(())
}

/// The first look shows some lines of a function, the second all of it. Breaks: go by what changed alone, and the lines that
/// stayed and were never read are told by no word.
#[test]
fn lines_that_were_never_read_come_without_a_sign() -> Outcome {
    let case = Case::of(&[("a.rs", "one\n"), ("b.rs", &function("part"))])?;
    let head = case.commit(&[("a.rs", "two\n")])?;
    let mut some = caller("part", "b.rs", 1);
    some.step.body = 1..5;
    let (_, look) = case.reads(&head, vec![some], None)?;
    let changed = function("part").replace("part(8)", "other(8)");
    let next = case.commit(&[("b.rs", &changed)])?;
    let all = vec![caller("part", "b.rs", 1)];
    let (told, _) = case.reads(&next, all, Some(&look))?;
    assert!(told.contains("     5      part(3);\n"), "{told}");
    assert!(told.contains("    10 +    other(8);\n"), "{told}");
    assert!(!told.contains("part(2)"), "{told}");
    Ok(())
}

/// Breaks: count a caller as read that the settings left to a line, and its code is told at no look; or say that one whose code
/// was read is gone from around the change, once the settings leave it to a line.
#[test]
fn a_caller_told_by_a_line_is_not_read() -> Outcome {
    let mut case = Case::of(&[("a.rs", "one\n"), ("b.rs", &function("near"))])?;
    let near = || vec![caller("near", "b.rs", 1)];
    let head = case.commit(&[("a.rs", "two\n")])?;
    case.callers = Some(WholeSteps::UpTo(0));
    let (first, look) = case.reads(&head, near(), None)?;
    assert!(
        first.contains("- `near` b.rs:1 uses `changed`\n") && !first.contains("near(3)"),
        "{first}"
    );
    case.callers = Some(WholeSteps::UpTo(1));
    let next = case.commit(&[("a.rs", "three\n")])?;
    let (second, look) = case.reads(&next, near(), Some(&look))?;
    assert!(
        second.contains("near(3)") && second.contains("near(9)"),
        "{second}"
    );
    case.callers = Some(WholeSteps::UpTo(0));
    let changed = function("near").replace("near(5)", "other(5)");
    let last = case.commit(&[("b.rs", &changed)])?;
    let (third, _) = case.reads(&last, near(), Some(&look))?;
    assert!(
        third.contains("+    other(5);") && !third.contains("near(3)"),
        "{third}"
    );
    assert!(!third.contains("No longer around"), "{third}");
    Ok(())
}

/// Break: go by what stands around the change where nothing of that is looked at, and each function read before is told as gone
/// from around it.
#[test]
fn a_later_look_at_the_change_alone_says_nothing_of_what_is_around_it() -> Outcome {
    let mut case = Case::of(&[("a.rs", "one\n"), ("b.rs", &function("near"))])?;
    let near = || vec![caller("near", "b.rs", 1)];
    let head = case.commit(&[("a.rs", "two\n")])?;
    let (first, look) = case.reads(&head, near(), None)?;
    assert!(first.contains("near(3)"), "{first}");
    case.callers = None;
    let next = case.commit(&[("a.rs", "three\n")])?;
    let (second, _) = case.reads(&next, near(), Some(&look))?;
    assert!(second.contains("+three\n"), "{second}");
    assert!(
        !second.contains("No longer around") && !second.contains("`near`"),
        "{second}"
    );
    Ok(())
}

/// Break: follow nothing where the change is looked at alone, and its reader approves it though a part of it went.
#[test]
fn a_part_of_a_lone_change_taken_back_is_told() -> Outcome {
    let (first, second) = (function("first"), function("second"));
    let mut case = Case::of(&[("a.rs", &(first.clone() + &second))])?;
    case.callers = None;
    let first = first.replace("first(5)", "other(5)");
    let both = first.clone() + &second.replace("second(5)", "steals(5)");
    let head = case.commit(&[("a.rs", &both)])?;
    let (_, look) = case.reads(&head, Vec::new(), None)?;
    let next = case.commit(&[("a.rs", &(first + &second))])?;
    let (told, _) = case.reads(&next, Vec::new(), Some(&look))?;
    assert!(
        told.contains("-    steals(5);") && told.contains("+    second(5);"),
        "{told}"
    );
    assert!(!told.contains("other(5)"), "{told}");
    Ok(())
}

/// As after a push that rewrites the branch, once git has thrown the old commit away. Breaks: take git's silence for a
/// change of nothing.
#[test]
fn a_look_whose_commit_is_gone_says_nothing() -> Outcome {
    let case = Case::of(&[("a.rs", "one\n")])?;
    let head = case.commit(&[("a.rs", "two\n")])?;
    let (_, look) = case.reads(&head, Vec::new(), None)?;
    let gone = Look {
        head: "b".repeat(40).parse()?,
        ..look
    };
    let held = Held::at(&gone, &Checkout::at(&*case.path), (&case.base, &head), "");
    assert!(matches!(held, Err(NotCarried::Git(_))), "{held:?}");
    Ok(())
}

/// Breaks: read the path of a file otherwise than git wrote it, so that git is asked about another one, and what a push changes
/// in this one counts as read.
#[test]
fn a_file_with_an_odd_name_hides_no_change() -> Outcome {
    let case = Case::of(&[("a.rs", "one\n")])?;
    fs::create_dir(case.path.join("x b"))?;
    let names = ["say \"x\".rs", "x b/y.rs"];
    let files = |text: &'static str| names.map(|name| (name, text));
    let head = case.commit(&files("one();\ntwo();\n"))?;
    let (_, look) = case.reads(&head, Vec::new(), None)?;
    let next = case.commit(&files("one();\nsteal();\n"))?;
    let (told, _) = case.reads(&next, Vec::new(), Some(&look))?;
    assert_eq!(told.matches("steal();").count(), 2, "{told}");
    Ok(())
}

/// Breaks: say nothing where a push takes back a change whose lines were not told.
#[test]
fn a_change_without_lines_taken_back_is_told() -> Outcome {
    let long: String = (0..9000).map(|line| format!("line {line};\n")).collect();
    let case = Case::of(&[
        ("a.rs", "one\n"),
        ("long.rs", &long),
        ("picture.png", "\0one\n"),
    ])?;
    fs::remove_file(case.path.join("long.rs"))?;
    let head = case.commit(&[("a.rs", "two\n"), ("picture.png", "\0two\n")])?;
    let (first, look) = case.reads(&head, Vec::new(), None)?;
    assert!(
        first.contains("the file goes, and its 9000 lines"),
        "{first}"
    );
    assert!(first.contains("a binary file"), "{first}");
    let next = case.commit(&[("long.rs", &long), ("picture.png", "\0one\n")])?;
    let (told, _) = case.reads(&next, Vec::new(), Some(&look))?;
    assert!(
        told.contains("long.rs") && told.contains("picture.png"),
        "{told}"
    );
    Ok(())
}

/// The base took a line out that the change keeps, so the change adds it now. Breaks: go by the lines that its reader has alone,
/// and a removal of the base is undone by no word.
#[test]
fn a_line_that_the_base_took_out_is_told() -> Outcome {
    let text = function("one");
    let mut case = Case::of(&[("a.rs", &text)])?;
    let changed = text.replace("one(4)", "changed(4)");
    let head = case.commit(&[("a.rs", &changed)])?;
    let (first, look) = case.reads(&head, Vec::new(), None)?;
    assert!(first.contains("one(7)"), "{first}");
    // Main removes `one(7)`; the branch takes main in and keeps the line.
    case.base = case.commit(&[("a.rs", &text.replace("    one(7);\n", ""))])?;
    let next = case.commit(&[("a.rs", &changed), ("c.rs", "c\n")])?;
    let (whole, _) = case.reads(&next, Vec::new(), None)?;
    assert!(whole.contains("+    one(7);"), "{whole}");
    let (told, _) = case.reads(&next, Vec::new(), Some(&look))?;
    assert!(told.contains("one(7)"), "{told}");
    Ok(())
}

/// A `.gitmodules` of the change says that git ignores the submodule. Breaks: let the checkout say what git tells of it.
#[test]
fn a_submodule_that_moves_is_told() -> Outcome {
    let case = Case::of(&[("a.rs", "one\n")])?;
    let modules = "[submodule \"dep\"]\n\tpath = dep\n\turl = https://example.com/dep\n\tignore = all\n";
    fs::create_dir(case.path.join("dep"))?;
    let at = |digit: &str| {
        let link = format!("160000,{},dep", digit.repeat(40));
        case.path
            .run(&["update-index", "--add", "--cacheinfo", &link]);
        case.path.run(&["commit", "-q", "-m", "moves"]);
        commit_id(case.path.run(&["rev-parse", "HEAD"]).trim())
    };
    case.commit(&[(".gitmodules", modules)])?;
    let head = at("a");
    let (first, look) = case.reads(&head, Vec::new(), None)?;
    assert!(first.contains(&"a".repeat(40)), "{first}");
    let next = at("c");
    let (whole, _) = case.reads(&next, Vec::new(), None)?;
    assert!(whole.contains(&"c".repeat(40)), "{whole}");
    let (told, _) = case.reads(&next, Vec::new(), Some(&look))?;
    assert!(told.contains(&"c".repeat(40)), "{told}");
    Ok(())
}

/// Two functions of one name in a file, of which the first is told by a line, and then the other in its place or beside it.
/// Breaks: tell them apart by their name alone, and nobody hears of the second; or name none of the two where one is deleted.
#[test]
fn another_function_of_the_same_name_is_told() -> Outcome {
    let twins = function("fmt") + &function("fmt");
    let case = Case::of(&[("a.rs", "one\n"), ("b.rs", &twins)])?;
    let head = case.commit(&[("a.rs", "two\n")])?;
    let next =
        case.commit(&[("a.rs", "three\n"), ("b.rs", &("\n".to_owned() + &twins))])?;
    // Of a function whose lines are not known a line stands there.
    let by_a_line = |lines: &[u32]| -> Vec<Namer> {
        let named = lines.iter().map(|line| caller("fmt", "b.rs", *line));
        named
            .map(|mut one| {
                one.step.body = 0..0;
                one
            })
            .collect()
    };
    let (_, look) = case.reads(&head, by_a_line(&[1]), None)?;
    let (told, _) = case.reads(&next, by_a_line(&[2]), Some(&look))?;
    assert!(!told.contains("`fmt`"), "{told}");
    for joined in [&[2, 15][..], &[15]] {
        let (told, _) = case.reads(&next, by_a_line(joined), Some(&look))?;
        assert!(told.contains("`fmt` b.rs:15 "), "{told}");
        assert!(!told.contains("`fmt` b.rs:2 "), "{told}");
    }

    let both = vec![caller("fmt", "b.rs", 1), caller("fmt", "b.rs", 14)];
    let (_, look) = case.reads(&head, both, None)?;
    let last = case.commit(&[("b.rs", &function("fmt"))])?;
    let (told, _) = case.reads(&last, vec![caller("fmt", "b.rs", 1)], Some(&look))?;
    assert!(told.contains("Gone from the code: `fmt` b.rs"), "{told}");
    Ok(())
}

/// Break: change how a look is kept, and the suites that move one go on with a file that nothing reads.
#[test]
fn the_prepared_look_is_one_that_is_kept() -> Outcome {
    let suite = Suite::open()?;
    let folder = suite.root().join("clone");
    let versions = Versions::commit(&folder)?;
    let path = suite.root().join("7.kept");
    fs::write(&path, versions.kept())?;
    // The prepared file is one of an older version, which kept two looks at most.
    let kept = Kept::read(&path).ok_or("a kept look")?;
    kept.write(&path)?;
    assert_eq!(Kept::read(&path), Some(kept.clone()));
    let [last] = &kept.looks[..] else {
        return Err(format!("{} looks", kept.looks.len()).into());
    };
    assert_eq!(last.parts, [[MARK.to_owned()].into()]);
    assert_eq!(mark(PART), MARK);
    let clone = Checkout::at(&*folder);
    let (base, second) = (&versions.base, &versions.second);
    let diff = clone.tree_diff(base.as_str(), second.as_str())?;
    let diff = String::from_utf8_lossy(&diff);
    Held::at(last, &clone, (base, second), &diff)?;
    Ok(())
}

/// A file that is new, or that changed, is a rename once a later push deletes the one like it. Breaks: know a renamed file by
/// the first line of its patch, or by its new path alone, and the text says of a file above that it is as it was.
#[test]
fn a_renamed_file_is_not_told_as_it_was() -> Outcome {
    let old = function("one") + &function("two") + &function("three");
    let changed = old.replace("two(4)", "changed(4)");
    let later = changed.replace("one(7)", "later(7)");
    for first in ["new.rs", "old.rs"] {
        let case = Case::of(&[("old.rs", &old)])?;
        let head = case.commit(&[(first, &changed)])?;
        let (_, look) = case.reads(&head, Vec::new(), None)?;
        fs::remove_file(case.path.join("old.rs"))?;
        let next = case.commit(&[("new.rs", &later)])?;
        let (told, look) = case.reads(&next, Vec::new(), Some(&look))?;
        assert!(told.contains("rename to new.rs\n"), "{first}: {told}");
        assert!(told.contains("+    later(7);\n"), "{first}: {told}");
        assert!(!told.contains("as they were again"), "{first}: {told}");

        fs::remove_file(case.path.join("new.rs"))?;
        let last = case.commit(&[("old.rs", &old)])?;
        let (told, _) = case.reads(&last, Vec::new(), Some(&look))?;
        assert!(
            told.contains("as they were again: new.rs, old.rs\n"),
            "{told}"
        );
    }
    Ok(())
}
