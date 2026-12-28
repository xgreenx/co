//! The PATH of a build co starts.

use std::{
    collections::BTreeMap,
    env,
    ffi::{
        OsStr,
        OsString,
    },
    fs,
};

use co_core::Env;
use co_fixtures::Program as _;
use co_run::PastBuilds as _;

/// What co starts leaves the shim of cargo behind and keeps the shim of git before it, so a build under co finds the
/// real cargo and its git still searches a push. Breaks: leave the folder of cargo's shim on the PATH of a build; or
/// drop git's shim with it.
#[test]
fn a_build_co_starts_passes_cargo_s_shim_alone() {
    let dir = tempfile::tempdir().expect("a folder");
    let [shims, builds, bin] =
        ["shims", "builds", "bin"].map(|name| dir.path().join(name));
    for (folder, program, text) in [
        (&shims, "git", "#!/bin/sh\n# co shim\nexit 1\n"),
        (&builds, "cargo", "#!/bin/sh\n# co shim\nexit 2\n"),
        (&bin, "cargo", "#!/bin/sh\n"),
    ] {
        fs::create_dir(folder).expect("a folder");
        folder.join(program).script(text).expect("a program");
    }
    let path = env::join_paths([&shims, &builds, &bin]).expect("a PATH");
    let env = Env(BTreeMap::from([(OsString::from("PATH"), path)]));
    let kept = env::join_paths([&shims, &bin]).expect("a PATH");
    let built = env.without_builds();
    assert_eq!(built.0.get(OsStr::new("PATH")), Some(&kept));
}

/// A folder that PATH names keeps its place before those of rustup and Foundry. Breaks: put them before the caller's own; or
/// leave out where `CARGO_HOME` has cargo.
#[test]
fn the_folders_of_cargo_and_forge_stand_behind_the_others() {
    let given = [
        ("PATH", "/usr/bin"),
        ("HOME", "/home/ada"),
        ("CARGO_HOME", "/opt/cargo"),
    ];
    let env = Env(given
        .map(|(name, value)| (name.into(), value.into()))
        .into());
    let path = env.with_programs().0.remove(OsStr::new("PATH"));
    let path = path.expect("a PATH").into_string().expect("text");
    assert_eq!(
        path,
        "/usr/bin:/opt/cargo/bin:/home/ada/.cargo/bin:/home/ada/.foundry/bin"
    );
}
