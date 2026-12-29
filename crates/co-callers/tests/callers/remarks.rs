//! What clippy says of a commit, as the build of its index hears it.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    path::Path,
};

use co_callers::{
    Index,
    Remarks,
    Shelf,
};

use crate::compiled::{
    Outcome,
    Program,
};

/// A library with a crate beside it that uses it, and code of every kind that a check of all compiles. The package `far` is
/// no member of the workspace.
const FILES: [(&str, &str); 10] = [
    (
        "Cargo.toml",
        "[workspace]\nmembers = [\"cup\", \"shop\"]\nexclude = [\"far\"]\nresolver = \"3\"\n",
    ),
    (
        "cup/Cargo.toml",
        "[package]\nname = \"cup\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[dependencies]\nfar = { path = \"../far\" }\n",
    ),
    (
        "cup/src/lib.rs",
        "pub fn fills() -> u32 {\n    \"1\".parse().unwrap()\n}\n",
    ),
    (
        "far/Cargo.toml",
        "[package]\nname = \"far\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
    ),
    (
        "far/src/lib.rs",
        "pub fn far() {\n    let unused_far = 1;\n}\n",
    ),
    (
        "shop/Cargo.toml",
        "[package]\nname = \"shop\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[dependencies]\ncup = { path = \"../cup\" }\n",
    ),
    (
        "shop/src/lib.rs",
        "pub fn sells() -> u32 {\n    cup::fills()\n}\n",
    ),
    (
        "shop/tests/opens.rs",
        "#[test]\nfn opens() {\n    assert_eq!(shop::sells(), 1);\n}\n",
    ),
    (
        "shop/examples/shows.rs",
        "fn main() {\n    shop::sells();\n}\n",
    ),
    (
        "shop/benches/times.rs",
        "fn main() {\n    shop::sells();\n}\n",
    ),
];

impl Program {
    /// What clippy says of the clone as it is now, as a shelf keeps it.
    fn remarks(&self) -> Outcome<Option<Remarks>> {
        let index: Index = self.indexed()?;
        let state = tempfile::tempdir()?;
        let shelf = Shelf::of(state.path(), &"a/kiln".parse()?);
        shelf.keep(&index, None)?;
        // It takes no room among the indexes.
        shelf.keep_only(&BTreeSet::from([index.commit().clone()]), &[].into())?;
        Ok(shelf.remarks(index.commit())?)
    }

    /// The same of a program that a compiler looked at.
    fn told(&self) -> Outcome<Remarks> {
        Ok(self.remarks()?.expect("clippy looked at all of it"))
    }
}

/// Breaks: leave out what stands in a test, an example or a bench; count a crate that is no member; tell a warning twice that
/// the crate and its tests give; tell the compiler's count of them; or tell it once alone.
#[test]
fn a_warning_is_told_wherever_it_stands_and_at_each_commit() -> Outcome {
    let program = Program::of(&FILES)?;
    assert_eq!(program.told()?, Remarks::default());
    for (file, call) in [
        ("cup/src/more.rs", ""),
        ("shop/tests/opens.rs", ""),
        ("shop/examples/shows.rs", ""),
        ("shop/benches/times.rs", ""),
    ] {
        let clean = FILES.iter().find(|(name, _)| *name == file);
        let clean = clean.map(|(_, text)| *text).unwrap_or_default();
        let warned =
            format!("{clean}{call}\npub fn ends() -> u32 {{\n    return 1;\n}}\n");
        program.write(file, &warned)?;
        if file == "cup/src/more.rs" {
            program.write("cup/src/lib.rs", &format!("pub mod more;\n{}", FILES[2].1))?;
        }
        let told = program.told()?;
        let lints: Vec<&String> = told
            .said
            .iter()
            .filter(|text| text.contains("needless_return"))
            .collect();
        assert_eq!(lints.len(), 1, "{file}: {told:?}");
        assert!(lints[0].contains(file), "{told:?}");
        assert!(!told.is_clean());
        // Nothing of that crate changed, so cargo does not compile it again.
        program.write("README.md", file)?;
        assert_eq!(program.told()?, told);
        program.write(file, clean)?;
    }
    assert_eq!(program.told()?, Remarks::default());
    Ok(())
}

/// Breaks: keep no rewrite, or one that the compiler is not sure of; keep each twice, as the crate and its tests give it; or
/// lose from where its files are named.
#[test]
fn a_safe_rewrite_is_kept_for_the_folder_of_its_workspace() -> Outcome {
    let file = "rust/src/lib.rs";
    let program = Program::below(
        "rust",
        &[
            (
                "rust/Cargo.toml",
                "[package]\nname = \"cup\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
            ),
            (file, "pub fn fills() {}\n"),
        ],
    )?;
    assert_eq!(program.told()?.offers, BTreeMap::new());
    let ends = |name: &str| format!("pub fn {name}() -> u32 {{\n    return 1;\n}}\n");
    let unsure = "pub fn fills(rows: &[u8]) {\n    for n in 0..rows.len() {\n        assert!(rows[n] > 0);\n    }\n}\n";
    program.write(file, &format!("{}{}{unsure}", ends("one"), ends("two")))?;
    let told = program.told()?;
    assert_eq!(told.said.len(), 3, "{told:?}");
    let [(folder, remarks)] = &told.offers.into_iter().collect::<Vec<_>>()[..] else {
        return Err("one workspace".into());
    };
    assert_eq!(folder, "rust".as_ref() as &Path);
    assert_eq!(remarks.len(), 2, "{remarks:?}");
    for remark in remarks {
        assert!(remark.contains("needless_return"), "{remark}");
        assert!(remark.contains(r#""file_name":"src/lib.rs""#), "{remark}");
    }
    Ok(())
}

/// Break: hold a crate for clean whose lints alone changed.
#[test]
fn a_lint_that_the_manifest_alone_turns_on_is_told() -> Outcome {
    let program = Program::of(&FILES)?;
    assert!(program.told()?.is_clean());
    let lints = format!("{}\n[lints.clippy]\nunwrap_used = \"warn\"\n", FILES[1].1);
    program.write("cup/Cargo.toml", &lints)?;
    let told = program.told()?;
    assert_eq!(told.said.len(), 1, "{told:?}");
    assert!(
        told.said.iter().all(|text| text.contains("unwrap_used")),
        "{told:?}"
    );
    Ok(())
}

/// Breaks: hold a crate for clean that denies what clippy finds in it; or say that it was not looked at.
#[test]
fn a_lint_that_a_crate_denies_is_told() -> Outcome {
    let program = Program::of(&FILES)?;
    let denies = "#![deny(clippy::all)]\n";
    let ends = "\npub fn ends() -> u32 {\n    return 1;\n}\n";
    program.write("cup/src/lib.rs", &format!("{denies}{}{ends}", FILES[2].1))?;
    let told = program.told()?;
    assert!(told.unread.is_empty(), "{told:?}");
    assert_eq!(told.said.len(), 1, "{told:?}");
    assert!(
        told.said
            .iter()
            .all(|text| text.contains("needless_return")),
        "{told:?}"
    );
    Ok(())
}

/// Break: hold a crate for clean that stands behind one that does not compile.
#[test]
fn what_stands_behind_a_broken_crate_is_no_clean_one() -> Outcome {
    let program = Program::of(&FILES)?;
    program.write(
        "cup/src/lib.rs",
        "pub fn fills() -> u32 {\n    missing()\n}\n",
    )?;
    program.write(
        "shop/src/lib.rs",
        "pub fn sells() -> u32 {\n    return cup::fills();\n}\n",
    )?;
    program.write("far/src/lib.rs", "pub fn far() {}\n")?;
    program.write("cup/build.rs", "fn main() {}\n")?;
    program.write(
        "Cargo.toml",
        &FILES[0].1.replace("\"cup\"", "\"cup\", \"alone\""),
    )?;
    program.write(
        "alone/Cargo.toml",
        "[package]\nname = \"alone\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
    )?;
    program.write("alone/src/lib.rs", "pub fn stands() {}\n")?;
    program.lock()?;
    let told = program.told()?;
    assert!(!told.is_clean());
    assert!(
        told.said.iter().any(|text| text.contains("error[E0425]")),
        "{told:?}"
    );
    let unread: Vec<_> = told.unread.iter().map(|text| &text[..6]).collect();
    assert_eq!(unread, ["`cup`:", "`shop`"], "{told:?}");
    Ok(())
}

/// Breaks: refuse a commit for what a check at its root never looks at, or leave out a warning or an error there; tell of
/// another workspace that cargo can't read; or hold the commit for clean where the workspace at its root has a warning, or
/// was not read and another one was.
#[test]
fn another_workspace_of_a_commit_refuses_nothing() -> Outcome {
    let program = Program::of(&FILES)?;
    let tool = |needs: &str| {
        format!(
            "[package]\nname = \"tool\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[workspace]\n{needs}"
        )
    };
    let warned = "pub fn turns() -> u32 {\n    return 1;\n}\n";
    let brought = "exclude = [\"source\"]\n\n[dependencies]\nbrought = { path = \"source/brought\" }\n";
    program.write("tool/Cargo.toml", &tool(brought))?;
    program.write("tool/src/lib.rs", warned)?;
    program.write("tool/Cargo.lock", "version = 4\n")?;
    let beside = |told: &Remarks, text: &str| {
        let of_tool = told.beside.iter().filter(|beside| beside.contains(text));
        told.beside.len() == 1 && of_tool.count() == 1
    };
    let told = program.told()?;
    assert!(told.is_clean() && told.beside.is_empty(), "{told:?}");

    program.write("tool/Cargo.toml", &tool(""))?;
    program.write(
        "tool/Cargo.lock",
        "version = 4\n\n[[package]]\nname = \"tool\"\nversion = \"0.1.0\"\n",
    )?;
    let told = program.told()?;
    let is_told = beside(&told, "needless_return");
    assert!(told.is_clean() && is_told, "{told:?}");

    program.write("tool/src/lib.rs", "pub fn turns() -> u32 {\n    none\n}\n")?;
    let told = program.told()?;
    let is_told = told.beside.iter().any(|text| text.contains("error[E0425]"));
    assert!(told.is_clean() && is_told, "{told:?}");
    program.write("tool/src/lib.rs", warned)?;

    program.write("cup/src/lib.rs", &warned.replace("turns", "fills"))?;
    let told = program.told()?;
    assert_eq!((told.said.len(), told.unread.len()), (1, 0), "{told:?}");
    assert!(
        !told.is_clean() && beside(&told, "--> src/lib.rs"),
        "{told:?}"
    );

    program.write("Cargo.toml", &FILES[0].1.replace("\"cup\"", "\"none\""))?;
    let told = program.told()?;
    assert!(!told.unread.is_empty() && !told.is_clean(), "{told:?}");
    Ok(())
}

/// Break: hold a commit without a workspace at its root for clean where cargo can't read one of its workspaces.
#[test]
fn without_a_workspace_at_the_root_each_one_counts() -> Outcome {
    let package = |name: &str| {
        format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n")
    };
    let program = Program::below(
        "cup",
        &[
            ("cup/Cargo.toml", &package("cup")),
            ("cup/src/lib.rs", "pub fn fills() {}\n"),
        ],
    )?;
    assert!(program.told()?.is_clean());
    let brought = "\n[dependencies]\nbrought = { path = \"source/brought\" }\n";
    program.write("tool/Cargo.toml", &(package("tool") + brought))?;
    program.write("tool/src/lib.rs", "pub fn turns() {}\n")?;
    program.write("tool/Cargo.lock", "version = 4\n")?;
    let told = program.told()?;
    let unread: Vec<_> = told.unread.iter().map(|text| &text[..8]).collect();
    assert_eq!(unread, ["`tool/`:"], "{told:?}");
    Ok(())
}

/// Breaks: tell a warning that refuses a push as one; or leave out what was not looked at, or how many more there are;
/// or tell what stands in another workspace as what refuses it.
#[test]
fn the_log_of_a_check_refuses_each_warning() {
    let told = |remarks: &Remarks| remarks.refused().to_string();
    assert_eq!(told(&Remarks::default()), "");
    let remarks = Remarks {
        said: ["error[E0425]: no `cup`\n", "warning: unused `lamp`\n"]
            .map(str::to_owned)
            .into(),
        more: 2,
        unread: ["`shop`: no time".to_owned()].into(),
        beside: ["`tool/`: no `source`".to_owned()].into(),
        ..Remarks::default()
    };
    let lines = "error[E0425]: no `cup`\n\nerror: unused `lamp`\n\nerror: not looked at: `shop`: no time\nerror: 2 more \
                 are not shown\nnote: in another workspace, which refuses nothing: `tool/`: no `source`\n";
    assert_eq!(told(&remarks), lines);
}
