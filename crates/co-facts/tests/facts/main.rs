//! What names a program by its code.

use co_facts::{
    Block,
    Blocks,
    Code,
    Stands,
};
use std::{
    error::Error,
    fs,
};

/// Breaks: leave the source, the pinned packages, the commit of clippy or the compiler's version out of the name; or have
/// what a build leaves change it.
#[test]
fn a_program_is_named_by_all_that_it_is_built_from() -> Result<(), Box<dyn Error>> {
    let world = tempfile::tempdir()?;
    let own = world.path().join("crates/station");
    let clippy = world.path().join("clippy/1.0.0");
    let builds = [clippy.join("target"), clippy.join("source")];
    for folder in [own.join("src"), clippy.join("src")].iter().chain(&builds) {
        fs::create_dir_all(folder)?;
    }
    let parts = [
        own.join("src/lib.rs"),
        clippy.join("src/main.rs"),
        clippy.join("Cargo.toml"),
        clippy.join("Cargo.lock"),
        clippy.join("commit"),
        clippy.join("rust-toolchain.toml"),
    ];
    for part in &parts {
        fs::write(part, "one")?;
    }
    let named = || Code(&["src", "../../clippy"]).digest_from(&own);
    let first = named()?;
    for part in &parts {
        fs::write(part, "two")?;
        assert_ne!(named()?, first, "{}", part.display());
        fs::write(part, "one")?;
    }
    for left in builds {
        fs::write(left.join("left"), "two")?;
    }
    assert_eq!(named()?, first);
    fs::rename(&clippy, world.path().join("clippy/1.0.1"))?;
    assert_ne!(named()?, first, "another compiler");
    Ok(())
}

/// Break: look for each place of a block among all places of another, which takes minutes here: a request's author chooses how
/// often a block stands.
#[test]
fn a_block_that_stands_very_often_is_told_once_and_soon() {
    let stands: Vec<Stands> = (0..5_000)
        .map(|nth| Stands {
            file: "prices.rs".to_owned(),
            line: 1 + nth * 12,
        })
        .collect();
    let blocks = stands.iter().map(|one| Block {
        file: &one.file,
        first: one.line,
        lines: 11,
        stands: &stands,
    });
    let told = Blocks::by_files(blocks);
    let first: Vec<u32> = told.iter().map(Blocks::first).collect();
    assert_eq!(first, [1]);
}
