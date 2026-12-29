//! What serves tests alone and which files code reads, by what the compiler and cargo tell.

use co_callers::{
    Asked,
    Picked,
};
use co_core::System;
use co_fixtures::github::Repo as _;
use std::collections::BTreeSet;

use crate::{
    affected::{
        Base,
        Change,
    },
    compiled::{
        Outcome,
        Program,
        clippy_that,
    },
};

const MARKS: &str = "use proc_macro::TokenStream;

/// Leaves the function as it is, without what it was given.
#[proc_macro_attribute]
pub fn given(_: TokenStream, code: TokenStream) -> TokenStream {
    code
}
";

/// Tests that each read one file, and one that none reads.
const READS: &str = "macro_rules! reads {
    ($name:ident, $file:expr) => {
        #[test]
        fn $name() {
            assert!(!$file.is_empty());
        }
    };
}

reads!(by_a_macro, \"made.txt\");

#[test]
fn raw() {
    assert!(!r#\"raw.txt\"#.is_empty());
}

#[test]
fn escaped() {
    assert!(!\"\\u{65}scaped.txt\".is_empty());
}

#[test]
fn on_two_lines() {
    assert!(!\"two\\
        .txt\".is_empty());
}

#[marks::given(\"given.txt\")]
#[test]
fn by_an_attribute() {}

/// Reads \"told.txt\".
#[test]
fn told() {
    // Nor does it read \"told.txt\".
}
";

fn package(name: &str, rest: &str) -> String {
    format!(
        "[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n{rest}"
    )
}

/// Breaks: read a text as it is written and not as it is meant; miss one that a macro or an attribute is given; or take a
/// comment for a text.
#[test]
fn a_text_names_a_file_however_it_is_written() -> Outcome {
    let base = Base::of(&[
        (
            "Cargo.toml",
            "[workspace]\nmembers = [\"kit\", \"marks\"]\nresolver = \"3\"\n",
        ),
        (
            "kit/Cargo.toml",
            &package("kit", "[dependencies]\nmarks = { path = \"../marks\" }\n"),
        ),
        ("kit/src/lib.rs", READS),
        ("kit/made.txt", "a text\n"),
        ("kit/raw.txt", "a text\n"),
        ("kit/escaped.txt", "a text\n"),
        ("kit/two.txt", "a text\n"),
        ("kit/given.txt", "a text\n"),
        ("kit/told.txt", "a text\n"),
        (
            "marks/Cargo.toml",
            &package("marks", "[lib]\nproc-macro = true\n"),
        ),
        ("marks/src/lib.rs", MARKS),
    ])?;
    for (file, tests) in [
        ("made", &["by_a_macro"][..]),
        ("raw", &["raw"]),
        ("escaped", &["escaped"]),
        ("two", &["on_two_lines"]),
        ("given", &["by_an_attribute"]),
        ("told", &[]),
    ] {
        let picked =
            base.picked(&Change(&format!("kit/{file}.txt"), "a text", "the text"))?;
        assert_eq!(picked, tests, "{file}");
    }
    Ok(())
}

/// The workspace of a package whose build script, by the name `make.rs`, runs `code`.
fn built(code: &str) -> Outcome<Program> {
    Program::of(&[
        (
            "Cargo.toml",
            "[workspace]\nmembers = [\"kit\"]\nresolver = \"3\"\n",
        ),
        ("kit/Cargo.toml", &package("kit", "build = \"make.rs\"\n")),
        ("kit/make.rs", &format!("fn main() {{\n{code}}}\n")),
        ("kit/src/lib.rs", "#[test]\nfn it_stands() {}\n"),
        ("kit/form.txt", "a form\n"),
        ("kit/other.txt", "a form\n"),
        ("top.txt", "a form\n"),
    ])
}

/// Breaks: look for what a build script reads in its own text; look for a script by the name `build.rs`; let one that says
/// nothing read nothing, or all code of its package; or take one that names a variable alone for one that says nothing.
#[test]
fn a_build_script_runs_again_for_what_cargo_was_told() -> Outcome {
    let put_together = "    let form = [\"form\", \"txt\"].join(\".\");\n    println!(\"cargo::rerun-if-changed={form}\");\n";
    let whole_path = "    let home = std::env::var(\"CARGO_MANIFEST_DIR\").unwrap();\n    println!(\"cargo:rerun-if-changed={home}/form.txt\");\n";
    let variable = "    println!(\"cargo::rerun-if-env-changed=FORM\");\n";
    let silent = "    drop(std::fs::read(\"../top.txt\"));\n";
    for (code, runs_again) in [
        (put_together, &["kit/form.txt"][..]),
        (whole_path, &["kit/form.txt"]),
        (variable, &[]),
        (silent, &["kit/form.txt", "kit/other.txt", "top.txt"]),
    ] {
        let program = built(code)?;
        let index = program.indexed()?;
        let base = Base::on(program, index)?;
        for file in ["kit/form.txt", "kit/other.txt", "top.txt"] {
            let found = base.affected(&Change(file, "a form", "the form"))?;
            let Picked::Some { tests, .. } = &found.picked else {
                return Err(format!("{code}: {file}: {found:?}").into());
            };
            assert_eq!(
                !tests.is_empty(),
                runs_again.contains(&file),
                "{code}: {file}"
            );
        }
        let of_itself =
            base.affected(&Change("kit/make.rs", "fn main() {", "fn main() {\n"))?;
        assert!(
            matches!(&of_itself.picked, Picked::Some { tests, .. } if tests.len() == 1),
            "{of_itself:?}"
        );
        let of_code = base.picked(&Change(
            "kit/src/lib.rs",
            "fn it_stands() {}",
            "fn it_stands() {\n}",
        ))?;
        assert!(of_code.is_empty(), "{code}: {of_code:?}");
    }
    Ok(())
}

/// Breaks: say nothing of a build script whose output cargo keeps somewhere else.
#[test]
fn a_build_script_without_its_output_picks_every_test() -> Outcome {
    let program = built("    println!(\"cargo::rerun-if-changed=form.txt\");\n")?;
    let place = tempfile::tempdir()?;
    let clippy = place.path().join("clippy");
    clippy_that(
        "find \"$CARGO_TARGET_DIR\" -path '*/run/stdout' -delete || :",
        &clippy,
    )?;
    let commit = program.path().commit_all("the program").parse()?;
    let mut build = program.build();
    build.clippy = &clippy;
    let index = build.index(&commit, &System::default())?;
    let base = Base::on(program, index)?;
    let found = base.affected(&Change("kit/other.txt", "a form", "the form"))?;
    assert!(
        matches!(&found.picked, Picked::All(why) if why.contains("`kit/make.rs`")),
        "{found:?}"
    );
    Ok(())
}

/// A program whose functions `idle` nobody calls, each in a crate that cargo builds for something else.
fn crates(rules: &str) -> Outcome<BTreeSet<String>> {
    let idle = |name: &str| format!("pub fn {name}() {{}}\n");
    let shared = "pub fn first() {}\n\n#[path = \"../examples/shared.rs\"]\npub mod shared;\n\n#[cfg(any(test, feature = \"far\"))]\npub fn far_idle() {}\n\n#[cfg(feature = \"testnet\")]\npub mod net {\n    pub fn net_idle() {}\n}\n\n#[cfg(feature = \"test-helpers\")]\npub fn helper_idle() {}\n";
    let program = Program::of(&[
        (
            "Cargo.toml",
            "[workspace]\nmembers = [\"kit\", \"examples/shop\"]\nresolver = \"3\"\n",
        ),
        ("callers.toml", rules),
        (
            "kit/Cargo.toml",
            &package(
                "kit",
                "[features]\ndefault = [\"far\", \"testnet\", \"test-helpers\"]\nfar = []\ntestnet = []\ntest-helpers = []\n\n[[test]]\nname = \"plain\"\npath = \"checks/plain.rs\"\nharness = false\n",
            ),
        ),
        (
            "kit/src/lib.rs",
            "pub fn first() {}\n\n#[path = \"../examples/shared.rs\"]\npub mod shared;\n",
        ),
        ("kit/checks/plain.rs", "fn main() {}\n"),
        ("kit/examples/shared.rs", "fn main() {}\n"),
        (
            "examples/shop/Cargo.toml",
            &package("shop", "[dependencies]\nkit = { path = \"../../kit\" }\n"),
        ),
        (
            "examples/shop/src/main.rs",
            "fn main() {\n    kit::first();\n}\n",
        ),
    ])?;
    let before = program.indexed()?;
    let changed = [
        ("kit/src/lib.rs", shared.to_owned()),
        (
            "kit/checks/plain.rs",
            format!("fn main() {{}}\n\n{}", idle("plain_idle")),
        ),
        (
            "kit/examples/shared.rs",
            format!("fn main() {{}}\n\n{}", idle("shared_idle")),
        ),
        (
            "examples/shop/src/main.rs",
            format!(
                "fn main() {{\n    kit::first();\n}}\n\n{}",
                idle("shop_idle")
            ),
        ),
    ];
    for (file, text) in &changed {
        program.write(file, text)?;
    }
    let after = program.indexed()?;
    let touched = changed.iter().map(|(file, _)| *file).collect();
    let finds = after
        .brings(&before, &touched)
        .ok_or("our clippy made both")?;
    let finds = finds.into_iter().filter(|find| find.lint == "no-caller");
    Ok(finds
        .filter_map(|find| Some(find.says.split('`').nth(1)?.to_owned()))
        .collect())
}

/// Breaks: take a program below a folder `examples`, or a file that an example shares with a library, for test code; take a
/// test program without the harness for a program; tell a feature for tests by a part of its name; or take what any of two
/// conditions brings for code that needs the one.
#[test]
fn cargo_and_the_settings_tell_what_serves_tests_alone() -> Outcome {
    let program = |more: &[&str]| -> BTreeSet<String> {
        let own = ["net::net_idle", "shared::shared_idle", "shop_idle"];
        own.iter()
            .chain(more)
            .map(|name| (*name).to_owned())
            .collect()
    };
    assert_eq!(crates("")?, program(&["far_idle"]));
    let named = "[tests]\nfeatures = [\"far\"]\n";
    assert_eq!(crates(named)?, program(&["helper_idle"]));
    Ok(())
}

/// Breaks: take another constant whose name ends alike for the one that names an entry point.
#[test]
fn an_entry_point_is_called_what_its_own_constant_says() -> Outcome {
    let of = |rules: &str| -> Outcome<Vec<String>> {
        let program = Program::of(&[
            ("callers.toml", rules),
            ("Cargo.toml", &package("kit", "")),
            (
                "src/lib.rs",
                "pub trait Duty {\n    fn pass();\n}\n\npub struct Drill;\n\nimpl Drill {\n    pub const FULL_NAME: &'static str = \"the full drill\";\n    pub const NAME: &'static str = \"the drill\";\n    pub const SHORT_NAME: &'static str = \"d\";\n}\n\nimpl Duty for Drill {\n    fn pass() {\n        drop(1);\n    }\n}\n",
            ),
        ])?;
        let base = program.path().commit_all("the program").parse()?;
        let text = std::fs::read_to_string(program.path().join("src/lib.rs"))?;
        program.write("src/lib.rs", &text.replace("drop(1)", "drop(2)"))?;
        let commit = program.path().commit_all("a change").parse()?;
        let index = program.build().index(&commit, &System::default())?;
        let asked = Asked {
            clone: program.path(),
            base,
            head: index.commit().clone(),
        };
        let changed = index.reaches(&asked, None, &System::default())?.changed;
        let ways = changed.iter().flat_map(|one| &one.ways);
        Ok(ways.map(|way| way.entry.name.clone()).collect())
    };
    let named = |constant: &str| {
        format!("[[entry]]\nkind = \"duty\"\ntrait = \"Duty\"\n{constant}")
    };
    assert_eq!(of(&named("name = \"NAME\"\n"))?, ["the drill"]);
    assert_eq!(of(&named("name = \"FULL_NAME\"\n"))?, ["the full drill"]);
    assert_eq!(of(&named(""))?, ["Drill"]);
    let misplaced = "[[entry]]\nkind = \"command\"\ncommand = \"\"\nname = \"NAME\"\n";
    let refused = of(misplaced)
        .expect_err("a command has no such name")
        .to_string();
    assert!(refused.contains("beside a `trait`"), "{refused}");
    Ok(())
}
