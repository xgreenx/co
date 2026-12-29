//! What only macOS does.

use std::{
    fs,
    path::Path,
};

use co_fixtures::Program as _;

use super::{
    Ended as _,
    Home,
    Outcome,
};

/// A new git stands on PATH, and Apple's is old. Breaks: ask the git of PATH alone, or ask Apple's after the folder is
/// written, and each run of a commit in the company ends with git's usage.
#[test]
fn an_old_git_of_apple_s_makes_no_company() -> Outcome {
    let home = Home::with(&[("user.name", "Lin"), ("user.email", "lin@example.com")])?;
    let folder = home.folder("office")?;
    let bin = home.folder("bin")?;
    bin.join("git")
        .script("#!/bin/sh\necho 'git version 2.52.0'\n")?;
    // Apple's stub at /usr/bin/git starts the git of the tools that this variable names, and asks them for their xcrun.
    let developer = home.folder("tools")?;
    let tools = developer.join("usr/bin");
    fs::create_dir_all(&tools)?;
    for tool in ["git", "xcrun"] {
        tools
            .join(tool)
            .script("#!/bin/sh\necho 'git version 2.39.5 (Apple Git-154)'\n")?;
    }
    let developer = format!("DEVELOPER_DIR={}", developer.display());
    let path = format!("PATH={}:/usr/bin:/bin", bin.display());
    let co = env!("CARGO_BIN_EXE_co");
    let words = [developer.as_str(), &path, co, "init"];

    let refused = home.run(Path::new("/usr/bin/env"), &folder, &words)?;

    let said = refused.refused()?;
    assert!(
        said.starts_with("co: Apple's git 2.39 is too old, co needs 2.42 or later"),
        "{said}"
    );
    assert_eq!(said.lines().count(), 1, "{said}");
    assert_eq!(fs::read_dir(&folder)?.count(), 0, "nothing is written");
    Ok(())
}
