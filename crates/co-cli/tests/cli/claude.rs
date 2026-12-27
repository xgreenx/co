//! `co claude` on the binary, an `sh` script standing in for Claude Code.

use std::{
    error::Error,
    fs,
    path::Path,
    process::Command,
};

use co_fixtures::Program as _;

use crate::settings::settings;

/// The arguments go on as they are, a flag and a text with spaces too, and claude's own exit code comes back. The
/// settings' variables stand in for the caller's. Break: leave the variables out; let co read claude's flags.
#[test]
fn claude_starts_with_its_arguments_and_the_settings_variables()
-> Result<(), Box<dyn Error>> {
    let home = tempfile::tempdir()?;
    home.path()
        .join("claude")
        .script("#!/bin/sh\nprintf '%s|' \"$@\"\necho \"$HTTPS_PROXY|$NODE_EXTRA_CA_CERTS|$CALLER\"\nexit 7\n")?;
    let co = |path: &str| {
        Command::new(env!("CARGO_BIN_EXE_co"))
            .args(["claude", "-p", "--model", "a-model", "two words"])
            .current_dir(home.path())
            .env_clear()
            .env("HOME", home.path())
            .env("PATH", path)
            .env("HTTPS_PROXY", "http://other:1")
            .env("CALLER", "its own")
            .output()
    };

    let run = co(&format!("{}:/bin", home.path().display()))?;
    let ca = home.path().join(".proxy/ca.pem");
    assert_eq!(
        String::from_utf8(run.stdout)?,
        format!(
            "-p|--model|a-model|two words|http://127.0.0.1:8080|{}|its own\n",
            ca.display()
        )
    );
    assert_eq!(run.status.code(), Some(7));

    let run = co("/nowhere")?;
    assert!(!run.status.success());
    let said = String::from_utf8(run.stderr)?;
    assert!(said.contains("co claude: claude: "), "{said}");
    Ok(())
}

/// In a worktree of the company's checkout claude reads the main checkout's settings and none of the folder, whose copy is
/// older. Breaks: leave the flags out; give the worktree's own file; give them in another repository, or beside those
/// that the caller names; or start without the file.
#[test]
fn claude_reads_the_main_checkout_s_settings_in_each_worktree()
-> Result<(), Box<dyn Error>> {
    let home = tempfile::tempdir()?;
    let root = home.path().canonicalize()?;
    root.join("claude")
        .script("#!/bin/sh\nprintf '%s|' \"$@\"\n")?;
    for folder in ["main/bin", "main/build", "main/.claude"] {
        fs::create_dir_all(root.join(folder))?;
    }
    let program = root.join("main/bin/co-test");
    program.copy_of(Path::new(env!("CARGO_BIN_EXE_co")))?;
    fs::write(root.join("main/bin/co-test.toml"), settings("main"))?;
    fs::write(root.join("main/build/company.toml"), "[company]\n")?;
    let file = root.join("main/.claude/settings.json");
    fs::write(&file, "{}")?;
    let who = ["-c", "user.name=Bo", "-c", "user.email=bo@example.com"];
    for args in [
        &["init", "-q", "main"][..],
        &["init", "-q", "other"],
        &["-C", "main", "add", ".claude"],
        &["-C", "main", "commit", "-q", "-m", "one"],
        &["-C", "main", "worktree", "add", "-q", "../tree"],
    ] {
        let made = Command::new("git")
            .args(who)
            .args(args)
            .current_dir(&root)
            .output()?;
        assert!(
            made.status.success(),
            "{args:?}: {}",
            String::from_utf8(made.stderr)?
        );
    }
    let co = |folder: &str, args: &[&str]| {
        Command::new(&program)
            .arg("claude")
            .args(args)
            .current_dir(root.join(folder))
            .env("HOME", &root)
            .env("PATH", format!("{}:/usr/bin:/bin", root.display()))
            .output()
    };
    let given = format!("--setting-sources|user|--settings|{}|", file.display());
    for (folder, args, says) in [
        ("tree", &["-p"][..], format!("{given}-p|")),
        ("main/build", &["-p"], format!("{given}-p|")),
        ("other", &["-p"], "-p|".to_owned()),
        ("tree", &["--settings=own"], "--settings=own|".to_owned()),
        (
            "tree",
            &["--setting-sources", "project"],
            "--setting-sources|project|".to_owned(),
        ),
    ] {
        let run = co(folder, args)?;
        let said = String::from_utf8(run.stdout)?;
        assert_eq!(
            said,
            says,
            "{folder} {args:?}: {}",
            String::from_utf8(run.stderr)?
        );
    }

    fs::remove_file(&file)?;
    let run = co("tree", &["-p"])?;
    assert!(!run.status.success());
    let said = String::from_utf8(run.stderr)?;
    assert!(said.contains("settings.json is not there"), "{said}");
    Ok(())
}
