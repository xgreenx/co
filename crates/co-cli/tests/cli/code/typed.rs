//! What is typed as code is answered by the index, like a name.

use super::{
    Asks,
    Of,
    Outcome,
    STOP,
    World,
};
use co_fixtures::github::Repo as _;

/// What stands before the places that a search for letters finds.
const LETTERS: &str = "found by a search for letters";

const KINDS: &str = "enum Kind {
    Push,
    Hook,
}

fn pushes() -> Kind {
    Kind::Push
}

fn hooks() -> Kind {
    Kind::Hook
}
// Kind::Push is a comment.
";

/// A clone with an enum and the two functions that name a variant of it each, by an index that holds `more`.
fn of_kinds(more: &str) -> Outcome<World> {
    let world = World::with(KINDS)?;
    let of = |name, lines, is_type, callers| {
        Of(name, "src/main.rs", lines, is_type, false, callers).written()
    };
    let items = [
        of("Kind", [1, 1, 4], true, &[(1, 7, "Type"), (2, 11, "Type")]),
        of("pushes", [6, 6, 8], false, &[]),
        of("hooks", [10, 10, 12], false, &[]),
    ];
    world.keeps_with(&items, more)?;
    Ok(world)
}

/// The same with a function that the compiler left out.
fn of_skipped() -> Outcome<World> {
    let world = World::with(&(KINDS.to_owned() + "fn skipped() { Kind::Hook; }\n"))?;
    let kind = Of("Kind", "src/main.rs", [1, 1, 4], true, false, &[]).written();
    let skipped = Of("skipped", "src/main.rs", [14, 14, 14], false, false, &[]);
    let skipped = skipped.written().replacen('{', r#"{"off":true,"#, 1);
    world.keeps_with(&[kind, skipped], r#","files":["src/main.rs"]"#)?;
    Ok(world)
}

/// Breaks: look for a definition or a call by its letters; take a function for a type, or one that is no method for one; or read
/// a sentence, or a call of which more is typed than names, as the name alone.
#[test]
fn a_name_typed_as_code_is_answered_like_a_name() -> Outcome {
    let world = World::new()?;
    let caller = "### Who calls it: 1\n- `start` src/main.rs:3: stop();\n";
    for typed in ["fn stop", "pub(crate) async fn stop(", "stop(", "stop()"] {
        let told = world.code(&[typed])?;
        assert_eq!(told.code, Some(0), "{typed}: {told}");
        let code = format!("\n`{typed}` is code: `stop` is told");
        for part in [&*code, STOP, caller] {
            assert!(told.stdout.contains(part), "{part}: {told}");
        }
        assert!(!told.stdout.contains(LETTERS), "{typed}: {told}");
    }
    for (typed, name) in [
        ("struct Kept", "\n## `Kept`, type\n"),
        ("Kept {", "\n## `Kept`, type\n"),
        (".ring(", "\n## `Rings::ring`, function\n"),
        ("self.ring(", "\n## `Kept::ring`, function\n"),
        ("Kept::ring(", "\n## `Kept::ring`, function\n"),
    ] {
        let told = world.code(&["--", typed])?.stdout;
        assert!(told.contains(name), "{typed}: {told}");
        assert!(!told.contains(LETTERS), "{typed}: {told}");
    }
    for typed in [
        "struct stop",
        "self.stop(",
        "type of stop",
        "stop(|one| one)",
        "Kept::stop is gone",
        "Kept::stop|no such words",
    ] {
        let told = world.code(&[typed])?.stdout;
        assert!(told.contains("holds no `"), "{typed}: {told}");
    }
    Ok(())
}

/// Breaks: search for a variant by its letters, tell the enum without a word of what the index lacks, tell the enum of two
/// variants twice, or look for the other lines by the path that was typed, which no code writes.
#[test]
fn a_variant_is_told_by_its_enum_with_all_who_name_it() -> Outcome {
    let world = of_kinds("")?;
    for typed in [
        "Kind::Push",
        "Kind::Push =>",
        "crate::Kind::Push",
        "Kind::Push|Kind::Hook",
    ] {
        let told = world.code(&[typed])?;
        for part in [
            "`, which may be a variant, a field or none at all. `",
            "Kind` follows, with all who name it",
            "- `pushes` src/main.rs:7: Kind::Push\n",
            "- `hooks` src/main.rs:11: Kind::Hook\n",
            "src/main.rs:13: // Kind::Push is a comment.\n",
        ] {
            assert!(told.stdout.contains(part), "{typed}: {part}: {told}");
        }
        assert_eq!(
            told.stdout.matches("\n## `Kind`, type\n").count(),
            1,
            "{told}"
        );
        assert!(!told.stdout.contains(LETTERS), "{typed}: {told}");
    }
    // Without the switch the command would bring this answer once more.
    let told = world.code(&["Kind::Push"])?.stdout;
    assert!(
        told.contains("`co code --text -- Kind::Push` prints"),
        "{told}"
    );
    Ok(())
}

/// Breaks: of two enums of one name tell the one that has no such variant.
#[test]
fn of_types_of_one_name_the_one_with_the_part_is_told() -> Outcome {
    let world = World::with(
        "enum Kind {\n    Pushed,\n}\nmod git {\n    enum Kind {\n        Push,\n    }\n}\n",
    )?;
    let of = |name, lines| Of(name, "src/main.rs", lines, true, false, &[]);
    world.keeps(&[of("Kind", [1, 1, 3]), of("git::Kind", [5, 5, 7])])?;
    let told = world.code(&["Kind::Push"])?.stdout;
    assert!(told.contains("\n## `git::Kind`, type\n"), "{told}");
    assert!(!told.contains("Pushed"), "{told}");
    let none = world.code(&["Kind::Gone"])?.stdout;
    assert!(
        none.contains("Others whose names end with `Kind`"),
        "{none}"
    );
    // Both have a part, so each side of the choice means the two.
    let both = World::with(
        "enum Kind {\n    Push,\n}\nmod git {\n    enum Kind {\n        Push,\n    }\n}\n",
    )?;
    both.keeps(&[of("cart::Kind", [1, 1, 3]), of("git::Kind", [5, 5, 7])])?;
    let told = both.code(&["Kind::Push|Kind::Push =>"])?.stdout;
    for head in ["\n## `cart::Kind`, type\n", "\n## `git::Kind`, type\n"] {
        assert_eq!(told.matches(head).count(), 1, "{told}");
    }
    Ok(())
}

/// Breaks: read the name of a contract's function, which holds what it takes, as a call of any function of that name.
#[test]
fn a_name_with_what_it_takes_is_told_alone() -> Outcome {
    let world = World::with("fn pay() {}\nfn pay() {}\n")?;
    let of = |name, line| Of(name, "src/main.rs", [line; 3], false, false, &[]);
    world.keeps(&[of("Bank::pay(address)", 1), of("Bank::pay(uint256)", 2)])?;
    let told = world.code(&["Bank::pay(address)"])?.stdout;
    assert!(
        told.contains("\n## `Bank::pay(address)`, function\n"),
        "{told}"
    );
    assert!(!told.contains("pay(uint256)"), "{told}");
    assert!(!told.contains("is code"), "{told}");
    Ok(())
}

/// Breaks: search for the letters of a choice whose sides are all names; or answer a part of one by the index and keep silent on
/// the rest.
#[test]
fn a_choice_of_names_is_told_as_each_of_them() -> Outcome {
    let world = World::new()?;
    for typed in ["stop|last", r"fn stop\|last("] {
        let told = world.code(&[typed])?.stdout;
        for part in ["names several", STOP, "    20  fn last() {}\n"] {
            assert!(told.contains(part), "{typed}: {part}: {told}");
        }
        assert!(!told.contains(LETTERS), "{typed}: {told}");
    }
    let mixed = world.code(&["stop|let kept"])?.stdout;
    assert!(mixed.contains(LETTERS), "{mixed}");
    // Of two words in one call each says where its code comes from.
    let both = world.code(&["last", "let kept"])?.stdout;
    for head in [
        "\n## `last`, function\n",
        "\n## `stop`, function, by letters\n",
    ] {
        assert!(both.contains(head), "{head}: {both}");
    }
    Ok(())
}

/// Breaks: search for a path whose type has no such function, or tell another one without a word; or take the type of another
/// repository for one that is known.
#[test]
fn a_path_under_another_owner_is_told_as_that() -> Outcome {
    let world = World::new()?;
    let told = world.code(&["Kept::stop"])?;
    assert_eq!(told.code, Some(0), "{told}");
    let none = "\nThe index holds no `Kept::stop`. This has the name `stop`:\n";
    for part in [none, STOP] {
        assert!(told.stdout.contains(part), "{part}: {told}");
    }
    let other = world.code(&["Command::stop"])?;
    assert_eq!(other.code, Some(1), "{other}");
    assert!(!other.stdout.contains(STOP), "{other}");
    Ok(())
}

/// Breaks: print the lines of a comment in a file that the compiler read, or hide them without their count; or hide those of a
/// file that changed since, where a call may be new, of code that the compiler left out, or where the index names no files.
#[test]
fn letters_in_a_file_that_the_compiler_read_are_counted() -> Outcome {
    let world = of_kinds(r#","files":["src/main.rs"]"#)?;
    let told = world.code(&["Kind"])?.stdout;
    let counted = "\nIn files that the compiler read, 3 more lines hold the letters `Kind`: in a comment or a text, once more in a function that stands above, or in code that was not compiled here, as that of a macro or for another system. `co code --text -- Kind` prints all.\n";
    assert!(told.contains(counted), "{told}");
    assert!(!told.contains("is a comment"), "{told}");
    let unnamed = of_kinds("")?.code(&["Kind"])?.stdout;
    assert!(unnamed.contains("is a comment"), "{unnamed}");
    let off = of_skipped()?.code(&["Kind"])?.stdout;
    assert!(off.contains("fn skipped() { Kind::Hook; }"), "{off}");
    let main = world.clone.join("src/main.rs");
    std::fs::write(&main, KINDS.to_owned() + "fn new() { Kind::Push; }\n")?;
    let since = world.code(&["Kind"])?.stdout;
    assert!(since.contains("fn new() { Kind::Push; }\n"), "{since}");
    assert!(!since.contains("more lines hold the letters"), "{since}");
    Ok(())
}

/// Breaks: of a caller that names the enum first and the variant on a later line, hide that later line in a file that the compiler
/// read.
#[test]
fn each_line_that_names_a_variant_is_told() -> Outcome {
    let world = World::with(
        "enum Kind {\n    Push,\n}\n\nfn what() -> Kind {\n    Kind::Push\n}\n",
    )?;
    let of = |name, lines, is_type, callers| {
        Of(name, "src/main.rs", lines, is_type, false, callers).written()
    };
    let items = [
        of("Kind", [1, 1, 3], true, &[(1, 5, "Type")]),
        of("what", [5, 5, 7], false, &[]),
    ];
    world.keeps_with(&items, r#","files":["src/main.rs"]"#)?;
    let told = world.code(&["Kind::Push"])?.stdout;
    let line = "src/main.rs:6:     Kind::Push  (in `what`)\n";
    assert!(told.contains(line), "{told}");
    Ok(())
}

/// Breaks: tell a function that has the name of a field or a variant in place of the type that holds it.
#[test]
fn a_part_of_a_type_is_told_before_a_function_of_its_name() -> Outcome {
    let world = World::with("struct Around {\n    tests: u8,\n}\n\nfn tests() {}\n")?;
    world.keeps(&[
        Of("Around", "src/main.rs", [1, 1, 3], true, false, &[]),
        Of("Graph::tests", "src/main.rs", [5, 5, 5], false, false, &[]),
    ])?;
    let told = world.code(&["Around::tests"])?.stdout;
    assert!(told.contains("\n## `Around`, type\n"), "{told}");
    assert!(!told.contains("Graph::tests`, function"), "{told}");
    Ok(())
}

/// Breaks: with `--in`, tell a function that stands elsewhere as if its type had none.
#[test]
fn a_function_outside_of_the_place_is_told_as_elsewhere() -> Outcome {
    let world = World::with("struct Kept;\n")?;
    std::fs::write(world.clone.join("src/more.rs"), "fn stop() {}\n")?;
    let head = world.clone.commit_all("more");
    let world = World { head, ..world };
    world.keeps(&[
        Of("Kept", "src/main.rs", [1, 1, 1], true, false, &[]),
        Of("Kept::stop", "src/more.rs", [1, 1, 1], false, false, &[]),
    ])?;
    let told = world.code(&["--in", "src/main.rs", "Kept::stop"])?.stdout;
    assert!(
        told.contains("and 1 elsewhere: `co code Kept::stop`"),
        "{told}"
    );
    assert!(!told.contains("may be a variant"), "{told}");
    Ok(())
}

/// Breaks: of a name that is only listed, as its code is long or as it stands beside the one that is meant, count a call among the
/// comments in place of its line.
#[test]
fn a_call_of_what_is_only_listed_is_told() -> Outcome {
    let long = format!("    // {}\n", "y".repeat(90)).repeat(200);
    let main = format!(
        "fn told() {{\n{long}}}\nfn told() {{\n{long}}}\nfn asks() {{ one.told(); }}\n"
    );
    let world = World::with(&main)?;
    let call = "src/main.rs:405: fn asks() { one.told(); }";
    for first in ["Kept::told", "told"] {
        let of = |name, lines, callers| {
            Of(name, "src/main.rs", lines, false, false, callers).written()
        };
        let items = [
            of(first, [1, 1, 202], &[]),
            of("Rings::told", [203, 203, 404], &[(2, 405, "Named")]),
            of("asks", [405, 405, 405], &[]),
        ];
        world.keeps_with(&items, r#","files":["src/main.rs"]"#)?;
        let told = world.code(&["told"])?.stdout;
        assert!(told.contains(call), "{first}: {told}");
        assert!(!told.contains("In files that the compiler read"), "{told}");
    }
    Ok(())
}

/// A type behind those of `KINDS`, with a field that the compiler leaves out here.
const LAMP: &str = "struct Lamp {
    lines: u8,
    #[cfg(windows)]
    on: bool,
}
";

/// A clone with an enum and a struct whose variants and fields the index tells.
fn of_parts() -> Outcome<World> {
    let world = World::with(&(KINDS.to_owned() + LAMP))?;
    let with = |name, lines, callers, parts: &str| {
        let item = Of(name, "src/main.rs", lines, true, false, callers).written();
        item.replacen('{', &format!(r#"{{"parts":[{parts}],"#), 1)
    };
    let items = [
        with(
            "Kind",
            [1, 1, 4],
            &[(1, 7, "Type"), (2, 11, "Type")],
            r#"{"name":"Push","line":2,"kind":"variant","users":[[1,7]]},
               {"name":"Hook","line":3,"kind":"variant","users":[[2,11]]}"#,
        ),
        Of("pushes", "src/main.rs", [6, 6, 8], false, false, &[]).written(),
        Of("hooks", "src/main.rs", [10, 10, 12], false, false, &[]).written(),
        with(
            "Lamp",
            [14, 14, 18],
            &[],
            r#"{"name":"lines","line":15,"kind":"field","users":[[1,7],[1,8]]}"#,
        ),
    ];
    world.keeps_with(&items, r#","files":["src/main.rs"]"#)?;
    Ok(world)
}

/// Breaks: search for a variant or a field by its letters, or name those who use another one of the type.
#[test]
fn a_variant_and_a_field_are_told_with_those_who_name_them() -> Outcome {
    let world = of_parts()?;
    for typed in ["Kind::Push", "Push", "Kind::Push =>", "crate::Kind::Push"] {
        let told = world.code(&[typed])?;
        assert_eq!(told.code, Some(0), "{typed}: {told}");
        let told = told.stdout;
        for part in [
            "\n## `Kind::Push`, variant\n",
            "- `pushes` src/main.rs:7: Kind::Push\n",
        ] {
            assert!(told.contains(part), "{typed}: {part}: {told}");
        }
        for part in ["- `hooks`", LETTERS, "may be a variant"] {
            assert!(!told.contains(part), "{typed}: {part}: {told}");
        }
    }
    for typed in ["Lamp::lines", ".lines", "self.lines"] {
        let told = world.code(&[typed])?.stdout;
        for part in [
            "\n## `Lamp::lines`, field\n",
            "- `pushes` src/main.rs:7",
            "- `pushes` src/main.rs:8",
        ] {
            assert!(told.contains(part), "{typed}: {part}: {told}");
        }
        assert!(!told.contains(LETTERS), "{typed}: {told}");
    }
    let made = world.code(&["Kind::Hook {"])?.stdout;
    for part in ["\n## `Kind::Hook`, variant\n", "- `hooks` src/main.rs:11"] {
        assert!(made.contains(part), "{part}: {made}");
    }
    Ok(())
}

/// Break: compare those who name a variant with those who use its type, or who name another one, and call the others gone.
#[test]
fn who_names_a_variant_is_a_list_of_its_own_in_a_conversation() -> Outcome {
    let world = of_parts()?;
    let asks = Asks(&world);
    asks.goes_on("{}")?;
    asks.reads(&["Kind"])?;
    for (typed, by) in [("Kind::Push", "- `pushes` "), ("Kind::Hook", "- `hooks` ")] {
        let told = asks.reads(&[typed])?;
        assert!(
            told.contains(&format!("### What names `{typed}`")),
            "{told}"
        );
        assert!(told.contains(by), "{told}");
        assert!(!told.contains("Gone since"), "{told}");
    }
    let again = asks.reads(&["Kind::Push"])?;
    assert!(again.contains("still the same"), "{again}");
    Ok(())
}

/// Break: keep silent on who names a field where many types have one of its name.
#[test]
fn who_names_a_field_of_many_types_is_told() -> Outcome {
    let count = 61;
    let types: String = (0..count)
        .map(|nth| format!("struct T{nth} {{ id: u8 }}\n"))
        .collect();
    let world = World::with(&(types + "fn reads() {}\n"))?;
    let line = count + 1;
    let mut items: Vec<String> = (0..count)
        .map(|nth| {
            let at = nth + 1;
            let item = Of(&format!("T{nth}"), "src/main.rs", [at; 3], true, false, &[]);
            let part = format!(
                r#"{{"parts":[{{"name":"id","line":{at},"kind":"field","users":[[{count},{line}]]}}],"#
            );
            item.written().replacen('{', &part, 1)
        })
        .collect();
    items.push(Of("reads", "src/main.rs", [line; 3], false, false, &[]).written());
    world.keeps_with(&items, r#","files":["src/main.rs"]"#)?;
    let told = world.code(&[".id"])?.stdout;
    assert!(
        told.contains("\n61 variants and fields have the name `id`"),
        "{told}"
    );
    let users = told.matches("- `reads` src/main.rs:62").count();
    assert_eq!(users, 61, "{told}");
    Ok(())
}

/// Break: take a bare word for a field in a history, in place of the folder or the text that it was before.
#[test]
fn a_history_takes_a_field_only_behind_its_type() -> Outcome {
    let world = of_parts()?;
    world.commits(("lines/one.md", "One.\n"), "A folder called as a field")?;
    let folder = world.code(&["--history", "lines"])?.stdout;
    assert!(
        folder.contains("that changed the folder lines/"),
        "{folder}"
    );
    let field = world.code(&["--history", "Lamp::lines"])?.stdout;
    assert!(field.contains("that changed src/main.rs:"), "{field}");
    Ok(())
}

/// Breaks: say of a name that the type does not have that it may be a variant; or deny one that came since the index was made, or
/// tell one that went.
#[test]
fn a_part_that_a_type_lacks_is_denied_as_long_as_its_file_is_the_same() -> Outcome {
    let world = of_parts()?;
    let none = world.code(&["Kind::Pull"])?.stdout;
    assert!(
        none.contains("which is no variant and no field there"),
        "{none}"
    );
    let left_out = world.code(&["Lamp::on"])?.stdout;
    assert!(left_out.contains("which may be a variant"), "{left_out}");
    let main = world.clone.join("src/main.rs");
    std::fs::write(&main, KINDS.replace("    Push,", "    Pull,"))?;
    let came = world.code(&["Kind::Pull"])?.stdout;
    assert!(came.contains("which may be a variant"), "{came}");
    let gone = world.code(&["Kind::Push"])?.stdout;
    assert!(!gone.contains("`Kind::Push`, variant"), "{gone}");
    Ok(())
}
