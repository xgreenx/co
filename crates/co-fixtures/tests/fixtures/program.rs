//! What a test puts at a path and runs.

use std::{
    error::Error,
    fs,
    os::unix::fs::MetadataExt as _,
    process::Command,
};

use co_fixtures::Program as _;

/// Breaks: write each stand-in into a file of its own, which macOS checks at its first start; run it under the name of the
/// program that it links to; leave out its arguments; or keep the text of an earlier one.
#[test]
fn every_stand_in_is_one_program_with_a_text_of_its_own() -> Result<(), Box<dyn Error>> {
    let folder = tempfile::tempdir()?;
    let (one, other) = (folder.path().join("one"), folder.path().join("other"));
    one.stand_in("#!/bin/sh\necho before\n")?;
    for path in [&one, &other] {
        path.stand_in("#!/bin/sh\necho \"$0 $# $2\"\nexit 3\n")?;
        let ran = Command::new(path).args(["a", "b c"]).output()?;
        assert_eq!(ran.status.code(), Some(3), "{ran:?}");
        let said = String::from_utf8(ran.stdout)?;
        assert_eq!(said, format!("{} 2 b c\n", path.display()));
    }
    // Elsewhere the build may lie on another disk, which no link reaches, and nothing checks a new program.
    if cfg!(target_os = "macos") {
        assert_eq!(fs::metadata(&one)?.ino(), fs::metadata(&other)?.ino());
    }
    Ok(())
}

/// A script may be copied and linked. Breaks: keep the text of a stand-in that was here before; or make a stand-in of one for
/// another program than the shell.
#[test]
fn a_script_stands_whole_in_its_file() -> Result<(), Box<dyn Error>> {
    let folder = tempfile::tempdir()?;
    let path = folder.path().join("one");
    path.stand_in("#!/bin/sh\necho before\n")?;
    let text = "#!/usr/bin/env cat\nafter\n";
    assert!(path.stand_in(text).is_err());
    path.script(text)?;
    assert_eq!(fs::read_to_string(&path)?, text);
    assert_eq!(path.text()?, text);
    Ok(())
}
