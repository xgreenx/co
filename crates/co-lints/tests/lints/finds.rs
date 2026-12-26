//! What the checks of a change name in small files.

use co_lints::{
    Edited,
    Find,
    Lint,
};

/// The change of a file of the library from `before` to `after`.
fn edited<'c>(before: &'c str, after: &'c str) -> Edited<'c> {
    Edited {
        path: "crates/oven/src/lib.rs",
        before: Some(before),
        after: Some(after),
    }
}

/// What the lint `name` finds in `file`.
fn finds(name: &str, file: &Edited<'_>) -> Vec<Find> {
    let (found, unread) = Lint::in_file(Lint::ALL, file);
    assert_eq!(unread, None, "it is Rust");
    let own = found.into_iter().filter(|one| one.lint.as_str() == name);
    own.map(|one| one.find).collect()
}

/// Each find as `line: what it says`.
fn told(finds: &[Find]) -> Vec<String> {
    finds
        .iter()
        .map(|Find { line, says, .. }| format!("{line}: {says}"))
        .collect()
}

/// A module and an `impl` are two levels of the six; `body` stands on the fifth.
fn deep(body: &str) -> String {
    format!(
        "mod a {{ impl Oven {{ fn heats(&self) {{ let all = |tray: Tray| {{ for bun in tray {{\n{body}\n}} }}; }} }} }}\nfn cools() {{}}"
    )
}

/// Breaks: count no `impl` or module; name a block inside a named one; name one at the bound; or take one bound for both.
#[test]
fn a_block_past_the_bound_is_named_once_with_its_function() {
    let named = |name: &str, body: &str| told(&finds(name, &edited("", &deep(body))));
    let six = "if bun.cold { oven.heat(bun); }";
    let seven = "if bun.cold { loop { if hot { break; } } }";
    let says = |bound: usize| {
        format!("2: a block in `heats` stands more than {bound} levels deep")
    };
    assert_eq!(named("nested-deep", "oven.heat(bun);"), [""; 0]);
    assert_eq!(named("nested-deep", six), [says(5)]);
    assert_eq!(named("nested-too-deep", six), [""; 0]);
    assert_eq!(named("nested-deep", seven), [says(5)]);
    assert_eq!(named("nested-too-deep", seven), [says(6)]);
}

/// Breaks: name a deep block that stood, though its line moved; or miss one beside another in the same function.
#[test]
fn a_deep_block_that_stood_is_not_asked_about_again() {
    let before = deep("if hot { bake(); }");
    let named = |body: &str| finds("nested-deep", &edited(&before, &deep(body)));
    assert_eq!(named("cool();\nif hot { burn(); }"), []);
    let find = Find {
        line: 3,
        key: "heats 2".to_owned(),
        says: "a block in `heats` stands more than 5 levels deep".to_owned(),
    };
    assert_eq!(named("if hot { bake(); }\nif cold { heat(); }"), [find]);
}
