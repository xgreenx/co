//! The PATH of a build co starts.

use std::{
    collections::BTreeMap,
    env,
    error::Error,
    ffi::{
        OsStr,
        OsString,
    },
    fs,
    path::Path,
};

use co_core::Env;
use co_fixtures::Program as _;
use co_run::{
    NoFolder,
    PastBuilds as _,
    ProgramFolders,
};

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
    let path = env
        .with_programs(&ProgramFolders::default())
        .0
        .remove(OsStr::new("PATH"));
    let path = path.expect("a PATH").into_string().expect("text");
    assert_eq!(
        path,
        "/usr/bin:/opt/cargo/bin:/home/ada/.cargo/bin:/home/ada/.foundry/bin"
    );
}

/// Breaks: take rustup's folder for the first of the list; leave another one out; or keep it where PATH names it.
#[test]
fn a_compiler_leaves_out_the_folder_that_holds_rustup_alone() -> Result<(), Box<dyn Error>>
{
    let home = tempfile::tempdir()?;
    let at = |below: &str| home.path().join(below).display().to_string();
    let named = ["~/.foundry/bin", "~/.node/bin", "~/.cargo/bin"];
    let folders = ProgramFolders::try_from(named.map(str::to_owned).to_vec())?;
    for (folder, program) in [(".node/bin", "node"), (".cargo/bin", "rustup")] {
        fs::create_dir_all(at(folder))?;
        fs::write(home.path().join(folder).join(program), "")?;
    }
    let env = Env([
        (
            "PATH".into(),
            format!("{}:/usr/bin", at(".cargo/bin")).into(),
        ),
        ("HOME".into(), home.path().into()),
    ]
    .into());
    let env = env.with_compiler(Path::new("/own/bin"), &folders).0;
    let path = env.get(OsStr::new("PATH")).ok_or("no PATH")?;
    let stands = [
        "/own/bin",
        "/usr/bin",
        &at(".foundry/bin"),
        &at(".node/bin"),
    ];
    assert_eq!(path.to_str(), Some(&*stands.join(":")));
    Ok(())
}

/// Break: take a folder that lies elsewhere, or that a shell or PATH would misread.
#[test]
fn a_folder_of_programs_lies_below_the_home() {
    for text in [
        "/usr/bin", "bin", "~", "~/", "~/a//b", "~/../bin", "~/a/./b", "~/a:b", "~/a b",
        "~/$b",
    ] {
        let read = ProgramFolders::try_from(vec!["~/bin".to_owned(), text.to_owned()]);
        let said = read.map_err(|error: NoFolder| error.to_string());
        assert!(
            said.is_err_and(|said| said.contains(&format!("`{text}`"))),
            "{text}"
        );
    }
}
