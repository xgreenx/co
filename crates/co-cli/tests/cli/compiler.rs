//! The index that the daemon has this program compile, in a sandbox that `sandbox-exec` starts, which macOS
//! alone has.

use std::{
    error::Error,
    fs,
};

use co_cli::cmd::daemon::compiler::OwnCompiler;
use co_core::{
    Build,
    Env,
    Home,
};
use co_fixtures::github::Repo as _;
use co_watch::callersindex::Compiles as _;

type Outcome = Result<(), Box<dyn Error>>;

/// The daemon's own way, with the real compiler. Breaks: have cargo call another program than this one; read the folder's
/// files in place of the commit's; compile outside of the sandbox; hand a build script the
/// daemon's tokens; build on a full disk, or keep there what a build
/// left; keep what a commit left that does not compile for an index; or tell more than its first error.
#[test]
fn this_program_compiles_the_index_of_a_commit() -> Outcome {
    let world = tempfile::tempdir()?;
    let clone = world.path().join("station");
    fs::create_dir_all(clone.join("src"))?;
    clone.init("main");
    let outside = world.path().join("outside");
    fs::write(&outside, "a secret")?;
    fs::write(
        clone.join("Cargo.toml"),
        "[package]\nname = \"station\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
    )?;
    fs::write(
        clone.join("Cargo.lock"),
        "version = 4\n\n[[package]]\nname = \"station\"\nversion = \"0.1.0\"\n",
    )?;
    fs::write(
        clone.join("src/main.rs"),
        "fn main() {\n    depart();\n}\n\nfn depart() {}\n",
    )?;
    fs::write(
        clone.join("build.rs"),
        format!(
            "fn main() {{\n    assert!(std::env::var_os(\"STATION_TOKEN\").is_none());\n    assert!(std::fs::read({outside:?}).is_err());\n}}\n"
        ),
    )?;
    let good = clone.commit_all("a train").parse()?;
    fs::write(clone.join("src/main.rs"), "fn main() {\n    arrive();\n}\n")?;
    let bad = clone.commit_all("a call of nothing").parse()?;
    let mut env = Env::current();
    env.0.insert("STATION_TOKEN".into(), "a secret".into());
    let compiler = OwnCompiler {
        folder: world.path().join("compiled"),
        program: env!("CARGO_BIN_EXE_co").into(),
        home: Home::at(world.path()),
        build: Build::at(world.path().join("build")),
        env,
    };
    let repo = "acme/station".parse()?;
    let index = compiler.index(&repo, &clone, &good)?;
    assert_eq!(index.commit(), &good);
    let written = String::from_utf8(index.written()?)?;
    assert!(written.contains("depart"), "{written}");
    let left = compiler.folder.join("acme/station");
    assert!(left.exists(), "the next build goes on from this one");
    let why = compiler
        .index(&repo, &clone, &bad)
        .expect_err("it calls nothing");
    assert_eq!(
        why,
        "error[E0425]: cannot find function `arrive` in this scope, at src/main.rs:2:5"
    );
    // No disk has so much room.
    let lanes = "programs = [\"cargo\"]\nprograms_need_gb = 1000000000\n";
    fs::create_dir_all(world.path().join("build"))?;
    fs::write(world.path().join("build/lanes.toml"), lanes)?;
    let why = compiler
        .index(&repo, &clone, &good)
        .expect_err("the disk is full");
    assert!(
        why.ends_with("no build starts with fewer than 1000000005"),
        "{why}"
    );
    assert!(!left.exists(), "what the builds left goes");
    Ok(())
}
