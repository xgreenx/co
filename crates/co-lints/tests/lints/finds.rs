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

fn forms(before: &str, after: &str) -> Vec<String> {
    told(&finds("stored-form", &edited(before, after)))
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

/// `before` and `after` are the fields of one type that is written and read.
fn fields(attribute: &str, before: &str, after: &str) -> Vec<String> {
    let oven = |fields: &str| {
        format!(
            "#[derive(Serialize, Deserialize)]\n{attribute}\nstruct Oven {{\nheat: u8,\n{fields}\n}}"
        )
    };
    forms(&oven(before), &oven(after))
}

/// Breaks: ask about a field that reads as none where it is missing; or not about one with a reader of its own.
#[test]
fn a_field_that_has_to_be_there_is_named() {
    let required = ["5: `Oven` got the required field `trays`"];
    for field in [
        "trays: Vec<Tray>,",
        "#[serde(with = \"trays\")] trays: Option<u8>,",
        "#[serde(rename = \"default\")] trays: u8,",
    ] {
        assert_eq!(fields("", "", field), required, "{field}");
    }
    for field in [
        "trays: Option<u8>,",
        "#[serde(default)] trays: Vec<Tray>,",
        "#[serde(default = \"none\")] trays: Vec<Tray>,",
        "#[serde(skip)] trays: Vec<Tray>,",
        "#[serde(flatten)] trays: Trays,",
        "#[cfg_attr(feature = \"wide\", serde(default))] trays: Vec<Tray>,",
    ] {
        assert_eq!(fields("", "", field), [""; 0], "{field}");
    }
    assert_eq!(
        fields("#[serde(default)]", "", "trays: Vec<Tray>,"),
        [""; 0]
    );
    assert_eq!(fields("", "trays: u8,", "trays: u16,"), [""; 0], "it stood");
}

/// Break: go by the type as it is after the change, though the version before reads by its own.
#[test]
fn any_field_is_named_where_the_version_before_refuses_what_it_does_not_know() {
    let strict = "#[serde(deny_unknown_fields)]";
    assert_eq!(
        fields(strict, "", "trays: Option<u8>,"),
        ["5: `Oven` got the field `trays`, which the version before refuses"]
    );
    assert_eq!(
        fields(strict, "", "trays: u8,"),
        ["5: `Oven` got the required field `trays`"]
    );
    assert_eq!(
        fields(strict, "", "#[serde(skip)] trays: u8,"),
        [""; 0],
        "it is not stored"
    );
    let oven = |attribute: &str, field: &str| {
        format!("#[derive(Serialize, Deserialize)] {attribute} struct Oven {{ {field} }}")
    };
    assert_eq!(
        forms(&oven("", ""), &oven(strict, "trays: Option<u8>")),
        [""; 0]
    );
}

/// Breaks: give a find for each part of one type; name the fields of a new kind beside it; or ask where the version before takes any kind.
#[test]
fn what_one_type_got_is_one_find_with_its_kinds_and_their_fields() {
    let heat = |kinds: &str| {
        format!("#[derive(Serialize, Deserialize)]\nenum Heat {{\n{kinds}\n}}")
    };
    let before = heat("Low,\nHigh { by: u8 },");
    assert_eq!(
        forms(
            &before,
            &heat("Low,\nHigh { by: u8, to: u8 },\nFull { at: u8 },\nOff,")
        ),
        ["4: `Heat` got the required field `High.to`, and the kinds `Full`, `Off`"]
    );
    let open = |kinds: &str| heat(&format!("{kinds}#[serde(other)] Else,"));
    assert_eq!(forms(&open("Low,"), &open("Low, High,")), [""; 0]);
}

/// Breaks: ask about a type that is written or read alone, one for tests, or one that is new; or take two of one name in
/// two modules for each other.
#[test]
fn a_type_that_is_not_stored_is_passed_over() {
    let oven = |attribute: &str, fields: &str| {
        format!("mod a {{ {attribute} struct Oven {{ {fields} }} }}")
    };
    let both = "#[derive(Serialize, Deserialize)]";
    let one = forms(&oven(both, ""), &oven(both, "trays: u8"));
    assert_eq!(one, ["1: `Oven` got the required field `trays`"]);
    for attribute in [
        "#[derive(Deserialize)]",
        "#[derive(Serialize)]",
        "#[cfg(test)] #[derive(Serialize, Deserialize)]",
    ] {
        let finds = forms(&oven(attribute, ""), &oven(attribute, "trays: u8"));
        assert_eq!(finds, [""; 0], "{attribute}");
    }
    let other = format!("mod b {{ {both} struct Oven {{ trays: u8 }} }}");
    let beside = format!("{} {other}", oven(both, ""));
    assert_eq!(forms(&oven(both, ""), &beside), [""; 0]);
    let (before, after) = (oven(both, ""), oven(both, "trays: u8"));
    let tests = Edited {
        path: "crates/oven/tests/bakes.rs",
        ..edited(&before, &after)
    };
    assert_eq!(finds("stored-form", &tests), []);
}
