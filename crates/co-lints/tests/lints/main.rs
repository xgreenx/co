//! co-lints' suite: small files, and the functions it names in them; and the rules between this workspace's crates.

mod apart;
mod change;
mod finds;
mod growth;
mod guards;
mod layers;
mod rules;
mod scripts;
mod solidity;
mod standing;
mod tree;

use co_lints::{
    Free,
    NotRust,
};

/// The functions that `text` holds and that belong on a type, each as `name on Type`.
fn named(text: &str) -> Vec<String> {
    let free = Free::of(text).expect("the text is Rust");
    free.iter()
        .map(|free| format!("{} on {}", free.name, free.on))
        .collect()
}

/// Breaks: read the methods too; or the files' own functions alone, without those inside a function.
#[test]
fn a_free_function_that_takes_an_object_is_named_and_a_method_is_not() {
    let text = "
        fn waits(table: &Table) -> bool { fn holds(cell: &Cell) {} true }
        impl Table {
            fn open(&self) {}
            fn joined(table: &Table) {
                fn inner(row: &mut Row) {}
            }
        }
        trait Reads { fn read(file: &File) {} }
        mod below { async fn get(pool: &PgPool, path: &str) {} }
    ";
    assert_eq!(
        named(text),
        [
            "waits on Table",
            "holds on Cell",
            "inner on Row",
            "get on PgPool"
        ]
    );
}

/// Break: drop a type from the plain ones, or the look inside what holds one value.
#[test]
fn plain_data_a_list_and_what_a_trait_stands_for_are_no_object() {
    let plain = [
        "text: &str",
        "text: impl Into<String>",
        "bytes: &mut &[u8]",
        "rows: &[Row]",
        "rows: Vec<Row>",
        "row: (Row, u8)",
        "row: T",
        "rows: impl IntoIterator<Item = Row>",
        "shown: &dyn Display",
        "shown: Box<dyn Display>",
        "at: Option<Duration>",
        "path: &Path",
        "key: &Pubkey",
        "json: &serde_json::Value",
        "table: &mut toml::Table",
        "value: toml::value::Value",
        "end: fn(&Row)",
    ];
    for first in plain {
        assert_eq!(
            named(&format!("fn f<T: Row>({first}) {{}}")),
            [""; 0],
            "{first}"
        );
    }
    for first in [
        "row: &Row",
        "row: Option<&Row>",
        "row: Arc<Row>",
        "row: &'a crate::plan::Row",
        "row: Row<'_>",
    ] {
        assert_eq!(
            named(&format!("fn f<'a>({first}) {{}}")),
            ["f on Row"],
            "{first}"
        );
    }
}

/// Breaks: go by the name alone, so a type of ours passes; read no group and no other name of a `use`; or take every type
/// of these crates for plain data.
#[test]
fn a_name_that_ours_may_have_too_is_plain_data_by_its_crate() {
    let function = "fn f(first: &Table) {} fn g(first: &Json) {} fn h(first: &Map) {}";
    let uses = [
        (
            "use toml::Table; use serde_json::Value as Json;",
            ["h on Map"].as_slice(),
        ),
        (
            "use {toml::{Table, map::Map}, serde_json::value::{Value as Json}};",
            &["h on Map"],
        ),
        (
            "use crate::plan::{Table, Json};",
            &["f on Table", "g on Json", "h on Map"],
        ),
        ("use toml::*;", &["f on Table", "g on Json", "h on Map"]),
    ];
    for (brought, on) in uses {
        assert_eq!(named(&format!("{brought} {function}")), on, "{brought}");
    }
    assert_eq!(
        named("use toml::Table; fn f(first: &crate::plan::Table) {}"),
        ["f on Table"]
    );
}

/// Breaks: name a function that a macro gets; or spare one whose name stands in a macro's other words, or in a macro that is
/// called inside a function.
#[test]
fn a_function_that_a_macro_gets_by_name_stays_free() {
    let functions = "fn process(row: &Row) {} fn other(row: &Row) {}";
    for given in [
        "sdk::entrypoint!(process);",
        "group!(benches, crate::process,);",
    ] {
        assert_eq!(
            named(&format!("{functions} {given}")),
            ["other on Row"],
            "{given}"
        );
    }
    for given in [
        "table!(process: other);",
        "macro_rules! process { () => {} }",
        "fn a() { run!(process); }",
    ] {
        assert_eq!(
            named(&format!("{functions} {given}")),
            ["process on Row", "other on Row"],
            "{given}"
        );
    }
}

/// Break: name one that takes its first value and makes another of it, or spare one that only borrows it.
#[test]
fn a_function_that_makes_a_value_of_another_is_a_constructor() {
    for made in [
        "Settings",
        "Result<Settings, Refusal>",
        "Vec<Settings>",
        "(u8, Settings)",
        "impl Fn(u8)",
        "Box<dyn Adapter>",
    ] {
        assert_eq!(
            named(&format!("fn f(limits: Limits) -> {made} {{}}")),
            [""; 0],
            "{made}"
        );
        assert_eq!(
            named(&format!("fn f(limits: &Limits) -> {made} {{}}")),
            ["f on Limits"],
            "{made}"
        );
    }
    for told in [
        "",
        "-> String",
        "-> &'static str",
        "-> Option<u8>",
        "-> Vec<String>",
        "-> Result<(), Refusal>",
    ] {
        assert_eq!(
            named(&format!("fn f(kind: Kind) {told} {{}}")),
            ["f on Kind"],
            "{told}"
        );
    }
    assert_eq!(
        named("use serde_json::Value; fn f(kind: Kind) -> Value {}"),
        ["f on Kind"]
    );
}

/// Breaks: read a function without its attributes or those of the module around it; or name one whose first parameter has no name of its own.
#[test]
fn what_a_framework_or_another_signature_asks_for_stays_free() {
    let text = "
        #[tool::handler] fn a(state: Site) {}
        async fn b(State(site): State<Site>) {}
        fn c(_: &Event) {}
        #[test] fn d(site: Site) {}
        #[inline] #[tracing::instrument] fn e(site: &Site) {}
        #[program] pub mod shop { pub fn f(ctx: Context<Buy>) {} mod g { fn h(row: &Row) {} } }
        #[cfg(test)] mod i { fn j(row: &Row) {} }
    ";
    assert_eq!(named(text), ["e on Site", "j on Row"]);
}

/// Break: give the line of the attribute or of the comment above.
#[test]
fn a_function_is_shown_with_its_line() {
    let free = Free::of("/// Says it.\n#[inline]\npub(crate) fn told(way: &Way) {}\n")
        .expect("the text is Rust");
    assert_eq!(
        (free[0].line, free[0].to_string()),
        (3, "fn told belongs on Way".to_owned())
    );
}

/// Break: read a file with a fault as one without functions.
#[test]
fn a_file_that_is_no_rust_says_where() {
    let error: NotRust =
        Free::of("fn a() {}\nfn {}\n").expect_err("the second line has no name");
    assert!(error.to_string().starts_with("line 2: "), "{error}");
}
