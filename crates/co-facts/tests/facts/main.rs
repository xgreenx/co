//! What names a program by its code.

mod flow;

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
    let code = Code {
        parts: &["src", "../../clippy"],
        without: &[],
    };
    let named = || code.digest_from(&own);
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

/// Breaks: have a file of what is left out change the name; leave another one out of it, or a new one that nobody sorted yet; or
/// name a program while a folder that is to be left out stands nowhere, as after it got another name.
#[test]
fn a_program_is_named_without_what_is_left_out() -> Result<(), Box<dyn Error>> {
    let world = tempfile::tempdir()?;
    let own = world.path().join("crates/co-callers");
    let makes = [
        "src/lib.rs",
        "src/index.rs",
        "src/note.rs",
        "src/lints/asks.rs",
        "src/lints/apart.rs",
        "src/typescript.mjs",
        "../co-facts/src/lib.rs",
        "../co-core/src/solidity.rs",
        "../../clippy/1.0.0/src/main.rs",
    ];
    let reads = [
        "src/apart.rs",
        "src/apart/shelf.rs",
        "src/apart/shelf/older.rs",
    ];
    fs::create_dir_all(own.join("src"))?;
    for part in makes.iter().chain(&reads) {
        let path = own.join(part);
        path.parent().map_or(Ok(()), fs::create_dir_all)?;
        fs::write(path, "one")?;
    }
    let code = Code {
        parts: &[
            "src",
            "../co-facts/src",
            "../co-core/src/solidity.rs",
            "../../clippy",
        ],
        without: &["src/apart.rs", "src/apart"],
    };
    let named = || code.digest_from(&own);
    let first = named()?;
    for part in reads {
        fs::write(own.join(part), "two")?;
        assert_eq!(named()?, first, "{part}");
    }
    fs::write(own.join("src/apart/new.rs"), "one")?;
    assert_eq!(named()?, first);
    for part in makes {
        fs::write(own.join(part), "two")?;
        assert_ne!(named()?, first, "{part}");
        fs::write(own.join(part), "one")?;
    }
    assert_eq!(named()?, first);
    let new = own.join("src/new.rs");
    fs::write(&new, "one")?;
    assert_ne!(named()?, first);
    fs::remove_file(new)?;
    fs::rename(own.join("src/apart"), own.join("src/beside"))?;
    assert!(named().is_err());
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
