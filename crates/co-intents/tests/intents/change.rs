//! One check on both ends of a change.

use super::{
    Path,
    TempDir,
    written_in,
};
use co_intents::{
    Answer,
    Bound,
    Came,
    Change,
    Check,
    CrateFacts,
    Outcome,
    Program,
    Replaced,
    Shown,
    Stands,
    Touched,
    TouchedFile,
    Truth,
};
use std::{
    fs,
    ops::Range,
    time::Duration,
};

const BEFORE: &str = "\
pub struct Store;
impl Store {
    pub fn checked(&self) {}
    pub fn write(&self) {}
}
pub fn kept(s: &Store) {
    s.checked();
    s.write();
}
pub fn loses(s: &Store) {
    s.checked();
    s.write();
}
pub fn goes(s: &Store) {
    s.checked();
    s.write();
}
pub fn mended(s: &Store) {
    s.write();
}
";
/// `loses` has its guard no more, `goes` is gone, `mended` has a bad write before the one that was mended, and `comes` came.
const AFTER: &str = "\
pub struct Store;
impl Store {
    pub fn checked(&self) {}
    pub fn write(&self) {}
}
pub fn kept(s: &Store) {
    s.checked();
    s.write();
}
pub fn loses(s: &Store) {
    s.write();
}
pub fn mended(s: &Store) {
    s.write();
    s.checked();
    s.write();
}
pub fn comes(s: &Store) {
    s.write();
}
";
const GUARDED: &str =
    "check it\nfind call of Store::write\nmust after call of Store::checked";

/// The facts of a crate whose first file is `<name>.rs` with this text.
fn facts(name: &str, text: &str) -> CrateFacts {
    let source = TempDir::new().expect("a folder");
    fs::write(source.path().join(format!("{name}.rs")), text).expect("the code");
    CrateFacts::of(written_in(Path::new(source.path()), name, "lib", &[]))
        .expect("the facts")
}

/// What these lines of `shop.rs` came in the place of, where its functions stand.
fn touched(parts: &[(Range<u32>, Range<u32>)]) -> Touched {
    let file = TouchedFile {
        parts: parts
            .iter()
            .map(|(old, new)| Replaced {
                old: old.clone(),
                new: new.clone(),
            })
            .collect(),
        items: vec![1..=1, 2..=5, 3..=3, 4..=4, 6..=9, 10..=12, 13..=17, 18..=20],
        came: Came::Stayed,
    };
    Touched {
        files: [("shop.rs".to_owned(), file)].into(),
        ..Touched::default()
    }
}

/// What lies between [`BEFORE`] and [`AFTER`].
fn all_touched() -> Touched {
    touched(&[
        (11..12, 11..11),
        (14..18, 13..13),
        (19..20, 14..17),
        (21..21, 18..21),
    ])
}

fn since(
    check: &str,
    before: &[CrateFacts],
    after: &[CrateFacts],
    touched: &Touched,
) -> Answer {
    let checks = Check::read(check).expect("a check");
    let head = Program::new(after).changed_by(touched);
    checks[0]
        .run_since(&Program::new(before), &head)
        .expect("an answer")
}

trait Compared {
    fn compared(&self) -> &Change;
    /// Each place that differs: its function, its line, and how it stood and stands.
    fn differs(&self) -> Vec<(&str, u32, &'static str, &'static str)>;
}

impl Compared for Answer {
    fn compared(&self) -> &Change {
        let change = self.change.as_ref().expect("a change");
        change.as_ref().expect("the base runs it")
    }

    fn differs(&self) -> Vec<(&str, u32, &'static str, &'static str)> {
        let said = |stands: &Stands| match stands {
            Stands::Absent => "-",
            Stands::NotRead(_) => "not read",
            Stands::NotMeant => "not meant",
            Stands::Untouched => "untouched",
            Stands::Unclear(_) => "unclear",
            Stands::Is(Truth::Holds) => "yes",
            Stands::Is(Truth::DoesNotHold(_)) => "no",
            Stands::Is(_) => "open",
        };
        let all = self.compared().differs.iter();
        all.map(|one| {
            let function = one.function.rsplit("::").next().unwrap_or_default();
            (function, one.line, said(&one.was), said(&one.is))
        })
        .collect()
    }
}

/// Breaks: take a new no for the old one that was mended in the same lines; or count a guard that went as no change.
#[test]
fn a_change_shows_what_is_new_gone_and_otherwise() {
    let (before, after) = ([facts("shop", BEFORE)], [facts("shop", AFTER)]);
    let touched = all_touched();
    let answer = since(GUARDED, &before, &after, &touched);
    let all = [
        ("loses", 11, "yes", "no"),
        ("mended", 14, "-", "no"),
        ("comes", 19, "-", "no"),
        ("mended", 16, "-", "yes"),
        ("goes", 16, "yes", "-"),
        ("mended", 19, "no", "-"),
    ];
    assert_eq!((answer.differs(), answer.compared().same), (all.into(), 1));
    assert_eq!(answer.outcome(), Outcome::No);
    let code = |_: &str, line| Some(format!("    line {line}\n"));
    let text = answer.told_with(Shown::default(), &code).to_string();
    for said in [
        "  was yes     shop.rs:11  shop::loses: now no: ",
        "\n    line 11\n",
        "  gone        shop.rs:19  shop::mended: was no\n",
        "  3 new, 2 gone, 1 otherwise, 0 can't tell; 1 as before\n",
        "all of a function that moved",
    ] {
        assert!(text.contains(said), "{said}: {text}");
    }

    // The place that no line of the change stands around is left out, and a line that went touches its function.
    let chosen = GUARDED.replace("must", "where changed\nmust");
    let answer = since(&chosen, &before, &after, &touched);
    assert_eq!((answer.differs(), answer.compared().same), (all.into(), 0));
    assert!(
        answer.to_string().contains("only touched functions"),
        "{answer}"
    );
}

/// Breaks: tell a place as gone and new for another name of its function, or for the lines that its reason names.
#[test]
fn what_stands_on_untouched_lines_is_as_before() {
    let before = [facts("shop", BEFORE)];
    let after = [facts(
        "shop",
        &BEFORE.replace("pub fn mended", "// More.\npub fn held"),
    )];
    let answer = since(GUARDED, &before, &after, &touched(&[(18..19, 18..20)]));
    assert_eq!((answer.differs(), answer.compared().same), (vec![], 4));
    assert_eq!(answer.outcome(), Outcome::Yes, "{answer}");
}

/// Breaks: take a line above a function or behind it for one of the function; or one in a function of which nothing tells where
/// it ends.
#[test]
fn a_touched_function_is_known_by_its_lines() {
    let code = [facts("shop", AFTER)];
    let asks = GUARDED.replace("must", "where changed\nwhere in loses\nmust");
    let left = |part: (Range<u32>, Range<u32>)| {
        let answer = since(&asks, &code, &code, &touched(&[part]));
        let unclear: usize = answer.unclear.iter().map(|(_, of)| of.len()).sum();
        (answer.places.len(), unclear)
    };
    assert_eq!(left((10..11, 10..10)), (0, 0), "a line right above it");
    assert_eq!(left((12..13, 12..12)), (1, 0), "one before its last brace");
    assert_eq!(left((13..14, 13..13)), (0, 0), "one right behind it");
    assert_eq!(left((10..11, 10..11)), (1, 0), "its first line");
    let mut untold = touched(&[(18..19, 18..19)]);
    for file in untold.files.values_mut() {
        file.items.clear();
    }
    let answer = since(&asks, &code, &code, &untold);
    assert_eq!(
        (answer.places.len(), answer.unclear.len()),
        (0, 1),
        "{answer}"
    );
}

/// Breaks: take a crate without facts for an empty one; or a base that lacks a name of the check for one without places.
#[test]
fn what_one_end_does_not_tell_is_said() {
    let (shop, other) = (facts("shop", AFTER), facts("other", BEFORE));
    let list = "check it\nfind call of Store::write\nwhere in comes";
    let both = [facts("other", BEFORE), shop];
    let mut touched = Touched::default();
    let answer = since(list, std::slice::from_ref(&other), &both, &touched);
    assert!(matches!(&answer.change, Some(Err(_))), "{answer}");
    assert_eq!(answer.outcome(), Outcome::Yes);
    let text = answer.to_string();
    assert!(text.contains("the base does not run it, line 3"), "{text}");

    let before = [other];
    let answer = since(GUARDED, &before, &both, &touched);
    let untold = answer
        .differs()
        .iter()
        .all(|(_, _, was, _)| *was == "not read");
    assert_eq!(
        (untold, answer.compared().differs.len()),
        (true, 5),
        "{answer}"
    );
    assert_eq!(answer.outcome(), Outcome::Open);
    let listed = since(
        "check it\nfind call of Store::write",
        &before,
        &both,
        &touched,
    );
    assert!(
        listed
            .differs()
            .iter()
            .all(|(_, _, was, _)| *was == "not read")
    );
    assert_eq!(listed.outcome(), Outcome::Open, "{listed}");
    let gone = since(GUARDED, &both, &before, &touched);
    assert!(
        gone.differs().iter().all(|(.., is)| *is == "not read"),
        "{gone}"
    );

    touched.files.insert(
        "shop.rs".to_owned(),
        TouchedFile {
            parts: vec![Replaced {
                old: 1..1,
                new: 1..21,
            }],
            came: Came::New,
            ..TouchedFile::default()
        },
    );
    let answer = since(GUARDED, &before, &both, &touched);
    assert!(
        answer.differs().iter().all(|(_, _, was, _)| *was == "-"),
        "{answer}"
    );
    assert_eq!(answer.outcome(), Outcome::No);
}

/// Breaks: compare lines of a file that git does not keep; or tell a change from a check that one end did not finish.
#[test]
fn what_is_not_kept_or_not_finished_is_not_compared() {
    let code = [facts("shop", AFTER)];
    let touched = Touched {
        unkept: ["shop.rs".to_owned()].into(),
        ..Touched::default()
    };
    let answer = since(GUARDED, &code, &code, &touched);
    assert_eq!(
        (answer.compared().same, answer.outcome()),
        (0, Outcome::Open),
        "{answer}"
    );

    let checks = Check::read(GUARDED).expect("a check");
    let bound = Bound {
        time: Duration::ZERO,
        ..Bound::default()
    };
    let program = Program::new(&code);
    let answer = checks[0].run_since_within(&program, &program, bound);
    assert_eq!(answer.expect("an answer").outcome(), Outcome::Unfinished);
}

#[test]
fn a_list_of_a_change_ends_by_what_differs() {
    let (before, after) = ([facts("shop", BEFORE)], [facts("shop", AFTER)]);
    let list = "check it\nfind call of Store::write";
    let ends = |after: &[CrateFacts], touched: &Touched| {
        since(list, &before, after, touched).outcome()
    };
    assert_eq!(ends(&after, &all_touched()), Outcome::Yes);
    assert_eq!(ends(&before, &Touched::default()), Outcome::Open);
}

/// Breaks: leave out a crash that went from a line which the change left alone.
#[test]
fn a_crash_that_another_line_mended_is_told() {
    let text = "pub type By = u8;\npub fn part(of: &[u8], at: usize, by: By) -> u8 {\n    of[at] / by\n}\n";
    let before = [facts("shop", text)];
    let after = [facts(
        "shop",
        &text.replace("= u8;", "= std::num::NonZeroU8;"),
    )];
    let touched = touched(&[(1..2, 1..2)]);
    let answer = since("check it\nfind crash", &before, &after, &touched);
    assert_eq!(
        (answer.differs(), answer.compared().same),
        (vec![("part", 3, "yes", "-")], 1),
        "{answer}"
    );
}

/// Breaks: give each name and place that was not read a line of its own; or leave out that an end was not read whole.
#[test]
fn what_was_not_read_takes_one_line_for_each_end() {
    let left_out = |count: usize| -> String {
        let all = (0..count).map(|at| {
            format!("#[cfg(windows)]\nfn left{at}(s: &Store) {{\n    s.checked();\n    s.write();\n}}\n")
        });
        all.collect()
    };
    let before = [facts("shop", &(BEFORE.to_owned() + &left_out(9)))];
    let after = [facts("shop", &(AFTER.to_owned() + &left_out(1)))];
    let answer = since(GUARDED, &before, &after, &all_touched());
    assert_eq!(answer.compared().not_read.named.len(), 18, "{answer}");
    let text = answer.to_string();
    let unread: Vec<_> = text
        .lines()
        .filter(|line| line.contains("not read"))
        .collect();
    let names = "2 names of the check or on a way to a place (`checked`, `write`) in shop.rs: needs #[cfg(windows)]; tests";
    assert_eq!(
        unread,
        [
            format!("  not read at the base: {names}"),
            format!("  not read at the head: {names}"),
        ]
    );
    let same = since(GUARDED, &before, &before, &Touched::default());
    assert_eq!(same.outcome(), Outcome::Open, "{same}");
}
