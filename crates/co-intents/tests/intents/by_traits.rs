//! A call of a trait's function may run that of any type.

use super::{
    Says::{
        Holds,
        Not,
        Open,
    },
    run,
    says,
    says_of,
    told,
    written_with,
};
use co_intents::{
    Check,
    CrateFacts,
    Program,
};
use std::fs;
use tempfile::TempDir;

/// What a line says of the place in `Once::runs`, in `Each::runs` and in `Only::runs`. The first is called once by its own
/// name, the second in a loop, and all three may be what is called in another loop. What holds whichever of them that runs
/// is known.
#[test]
fn what_only_a_call_by_a_trait_leads_to_is_not_known() {
    for (line, once, each, only) in [
        ("must not in a loop", Open, Not, Open),
        ("must in a loop", Not, Holds, Holds),
        ("must maybe in a loop", Open, Holds, Open),
        ("must not in by_traits::any", Open, Open, Open),
        ("must in by_traits::any", Not, Not, Holds),
        ("must maybe in by_traits::any", Open, Open, Open),
        ("must in by_traits::once", Open, Not, Open),
        ("must maybe in by_traits::once", Holds, Not, Not),
        ("must after call of looks", Open, Not, Open),
        ("must not after call of looks", Not, Holds, Holds),
        ("must arg 1 from call of Home::path", Open, Not, Open),
        ("must not arg 1 from call of Home::path", Not, Holds, Holds),
    ] {
        assert_eq!(
            says(&format!("find call of by_traits::starts\n{line}")),
            told([("runs", once), ("runs", each), ("runs", only)]),
            "{line}"
        );
    }
}

/// A place is not listed for sure where only such a call leads from there to it.
#[test]
fn what_is_meant_by_a_call_by_a_trait_alone_is_not_known() {
    let answer = run(
        "check it\nfind call of by_traits::starts\nwhere in by_traits::any\nmust result lost",
    );
    let answer = answer.expect("an answer");
    let unclear: usize = answer.unclear.iter().map(|(_, of)| of.len()).sum();
    assert_eq!((says_of(answer), unclear), (Vec::new(), 3));
}

#[test]
fn a_call_by_a_trait_says_where_it_is() {
    let answer =
        run("check it\nfind call of by_traits::starts\nmust not in a loop").expect("one");
    let text = answer.to_string();
    assert!(
        text.contains("a trait's function is called at cases.rs:"),
        "{text}"
    );
    assert!(text.contains(", which may be Once::runs"), "{text}");
}

/// What a value was looked at for is known by the callers that give it for sure.
#[test]
fn a_value_that_a_call_by_a_trait_gives_is_not_known() {
    for (line, once, each, only) in [
        (
            "must arg 1 at most const by_traits::MOST",
            Holds,
            Not,
            Holds,
        ),
        ("must not arg 1 compared", Not, Open, Open),
    ] {
        assert_eq!(
            says(&format!("find call of by_traits::takes\n{line}")),
            told([("sized", once), ("sized", each), ("sized", only)]),
            "{line}"
        );
    }
}

/// The loop runs the function that the type has in its place.
#[test]
fn what_a_trait_writes_does_not_run_for_a_type_with_its_own() {
    assert_eq!(
        says("find call of by_traits::begins\nmust not in a loop"),
        told([("begun", Holds)])
    );
}

/// The compiler writes what runs the tests, and reads `clippy.toml` before the code.
#[test]
fn what_the_compiler_wrote_stands_in_no_file() {
    let source = TempDir::new().expect("a folder");
    let write = |name: &str, text: &str| {
        fs::write(source.path().join(name), text).expect("a file");
    };
    write("clippy.toml", "too-many-arguments-threshold = 5\n");
    write(
        "tested.rs",
        "pub fn step() {}\n\n#[test]\nfn itself() {\n    step();\n}\n",
    );
    let facts = written_with(source.path(), "tested", &["--test"]);
    let facts = [CrateFacts::of(facts).expect("the facts")];
    let program = Program::new(&facts);
    for find in ["call of itself", "call of step"] {
        let text = format!("check it\nfind {find}\nmust after call of looks_nowhere");
        let text = text.replace("looks_nowhere", "step");
        let checks = Check::read(&text).expect("a check");
        let answer = checks[0].run(&program).expect("an answer").to_string();
        assert!(!answer.contains("clippy.toml"), "{answer}");
        println!("{answer}");
    }
}
