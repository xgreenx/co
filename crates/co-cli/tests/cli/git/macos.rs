//! What only macOS does.

use std::{
    fs,
    path::Path,
};

use co_fixtures::Program as _;

use super::{
    Office,
    Outcome,
};

/// On macOS both ways start the git of the developer tools and not the system's stub, which sets variables of the tools for
/// what it starts. Break: take the look for the tools out of the shim, or `real` out of `co git`.
#[test]
fn git_starts_without_the_system_s_stub() -> Outcome {
    let selected = Path::new("/var/db/xcode_select_link");
    let tools = match selected.is_symlink() {
        true => selected,
        false => Path::new("/Applications/Xcode.app/Contents/Developer"),
    };
    assert!(
        tools.join("usr/bin/git").is_file(),
        "no git in {}",
        tools.display()
    );
    let office = Office::open()?;
    office
        .path("told")
        .script("#!/bin/sh\necho \"by ${SDKROOT:+the stub}\"\n")?;
    fs::write(office.path("clone/a"), "one\n")?;
    assert_eq!(office.refused("clone", &["add", "a"])?, None);
    fs::write(office.path("clone/a"), "two\n")?;
    for args in [&["diff"][..], &["-c", "a.b=c", "diff"]] {
        let out = office
            .command(office.path("main/bin/shims/git"), "clone", args)
            .env(
                "PATH",
                format!("{}:/usr/bin:/bin", office.path("main/bin/shims").display()),
            )
            .env("GIT_EXTERNAL_DIFF", office.path("told"))
            .env_remove("SDKROOT")
            .output()?;
        assert_eq!(String::from_utf8(out.stdout)?, "by \n", "{args:?}");
    }
    Ok(())
}
