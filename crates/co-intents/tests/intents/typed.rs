//! The type of what a call is given.

use super::{
    Says::{
        Holds,
        Not,
        Open,
    },
    says_of,
    told,
    written_in,
};
use co_intents::{
    Answer,
    Check,
    CrateFacts,
    Program,
    Refused,
};
use std::{
    fs,
    sync::LazyLock,
};
use tempfile::TempDir;

/// Calls of `store`, each from a function that is named for how it has the type.
const CODE: &str = "
pub struct Home;
pub struct Row;
pub trait Named {
    fn name(&self) -> String;
}
impl Named for Home {
    fn name(&self) -> String {
        String::new()
    }
}
impl Named for Row {
    fn name(&self) -> String {
        String::new()
    }
}
impl<T: Named + ?Sized> Named for &T {
    fn name(&self) -> String {
        (**self).name()
    }
}
pub struct Shelf<T>(T);
impl<T: Named> Shelf<T> {
    pub fn keep<const N: usize, U>(self, _: [U; N]) -> String {
        store(self.0, 0)
    }
}
pub fn store<T: Named>(what: T, times: usize) -> String {
    what.name().repeat(times)
}
pub fn plain(home: Home) {
    store(home, 1);
}
pub fn lent(home: &&Home) {
    store(home, 1);
}
fn of_two<T: Named>(what: T) {
    store(what, 1);
}
pub fn gives_home() {
    of_two(Home);
}
pub fn gives_row() {
    of_two(Row);
}
fn of_one<T: Named>(what: T) {
    store(what, 1);
}
fn between<'a, U, T: Named>(_: &'a U, what: T) {
    of_one(what);
}
pub fn gives_one() {
    between(&Row, Home);
}
pub fn behind(what: &dyn Named) {
    store(what, 1);
}
pub fn by_nobody<T: Named>(what: T) {
    store(what, 1);
}
fn in_closure<T: Named + Copy>(what: T) {
    let run = move || store(what, 1);
    run();
}
pub fn runs_it() {
    in_closure(&Home);
}
fn in_a_round<T: Named>(what: T, left: usize) {
    if left > 0 {
        in_a_round(what, left - 1);
    } else {
        store(what, 1);
    }
}
pub fn starts_it() {
    in_a_round(Home, 3);
}
async fn in_a_future<T: Named>(what: T) {
    store(what, 1);
}
pub async fn waits_for_it() {
    in_a_future(Home).await;
}
pub fn on_shelves() {
    Shelf(Home).keep([1, 2]);
}
";

static FACTS: LazyLock<Vec<u8>> = LazyLock::new(|| {
    let folder = TempDir::new().expect("a folder");
    fs::write(folder.path().join("typed.rs"), CODE).expect("the code");
    written_in(folder.path(), "typed", "lib", &[])
});

fn run(lines: &str) -> Result<Answer, Refused> {
    let folder = TempDir::new().expect("a folder");
    fs::write(folder.path().join("typed.flow"), &*FACTS).expect("the facts");
    let facts = CrateFacts::read(folder.path()).expect("facts");
    let text = format!("check it\nfind call of typed::store\n{lines}");
    let checks = Check::read(&text).expect("a check");
    checks[0].run(&Program::new(&facts))
}

/// Breaks: take the type parameter of a function for a type of its own, or that of another position; leave out a caller; or say
/// yes or no of what only the running program or a caller that is not there tells.
#[test]
fn a_type_is_the_one_that_each_way_gives() {
    for (
        line,
        [
            keep,
            plain,
            lent,
            two,
            one,
            behind,
            nobody,
            closure,
            round,
            future,
        ],
    ) in [
        (
            "must arg what is Home",
            [
                Holds, Holds, Holds, Not, Holds, Open, Open, Holds, Holds, Holds,
            ],
        ),
        (
            "must arg what is typed::Home or arg what is Row",
            [
                Holds, Holds, Holds, Holds, Holds, Open, Open, Holds, Holds, Holds,
            ],
        ),
        (
            "must not arg what is Row",
            [
                Holds, Holds, Holds, Not, Holds, Open, Open, Holds, Holds, Holds,
            ],
        ),
        (
            "must maybe arg what is Row",
            [Not, Not, Not, Holds, Not, Open, Open, Not, Not, Not],
        ),
        ("must arg times is usize", [Holds; 10]),
        ("must arg 2 is Home", [Not; 10]),
    ] {
        let expected = [
            ("keep", keep),
            ("plain", plain),
            ("lent", lent),
            ("of_two", two),
            ("of_one", one),
            ("behind", behind),
            ("by_nobody", nobody),
            ("in_closure", closure),
            ("in_a_round", round),
            ("in_a_future", future),
        ];
        let answer = run(line).expect("an answer");
        assert_eq!(says_of(answer), told(expected), "{line}");
    }
}

/// Breaks: say a no without the caller that gives the other type, or what is not known without its reason.
#[test]
fn a_type_says_who_gives_it() {
    let text = run("must arg what is Home").expect("one").to_string();
    for said in [
        "it is a `typed::Row` by the call at typed.rs:",
        "its type is behind `dyn`, so only the running program knows it",
        "its type is that of each caller, and nothing here calls typed::by_nobody",
    ] {
        assert!(text.contains(said), "{said}: {text}");
    }
}

/// Breaks: run a check whose type no call is given and no code has; or ask it where no call is.
#[test]
fn a_type_that_is_not_there_is_refused() {
    let Err(refused) = run("must arg what is Hoem") else {
        panic!("it ran");
    };
    let text = refused.to_string();
    assert!(
        text.contains("no type of an argument is called `Hoem`"),
        "{text}"
    );
    for find in ["make of Home", "way out of store"] {
        let text = format!("check it\nfind {find}\nmust arg 1 is Home");
        let misread = Check::read(&text).expect_err("no call").to_string();
        assert!(misread.contains("call of"), "{misread}");
    }
}
