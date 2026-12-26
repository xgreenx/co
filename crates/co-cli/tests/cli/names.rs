//! `co names`, the program: behind git's hook, on a text and on a folder.

use std::{
    env,
    error::Error,
    fs,
    io::Write as _,
    path::Path,
    process::{
        Command,
        Output,
        Stdio,
    },
};

use co_fixtures::Program as _;

type Outcome<T = ()> = Result<T, Box<dyn Error>>;

/// A word of the made-up company's `company.words`.
const NAME: &str = "Lovelace";

/// `co names <args>` with `input` on its standard input.
fn names(args: &[&str], input: &str) -> Outcome<Output> {
    let mut co = Command::new(env!("CARGO_BIN_EXE_co"))
        .arg("names")
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    co.stdin
        .take()
        .ok_or("no standard input")?
        .write_all(input.as_bytes())?;
    Ok(co.wait_with_output()?)
}

/// Break: end 0 with a find, or leave out what to do.
#[test]
fn a_text_that_names_the_company_ends_with_1_and_the_way() -> Outcome {
    let clean = names(&["text"], "What co does.")?;
    assert_eq!(
        (clean.status.code(), clean.stderr.as_slice()),
        (Some(0), &b""[..])
    );
    let found = names(&["text"], &format!("co: a change\n\nAs {NAME} said."))?;
    let said = String::from_utf8(found.stderr)?;
    assert_eq!(found.status.code(), Some(1));
    assert!(said.contains(&format!("text:3: {NAME}\n")), "{said}");
    assert!(
        said.contains(&format!("In place of `{NAME}` write `the owner`.")),
        "{said}"
    );
    Ok(())
}

#[test]
fn a_folder_that_names_the_company_ends_with_1() -> Outcome {
    let folder = tempfile::tempdir()?;
    let path = folder.path().display().to_string();
    fs::write(folder.path().join("a.md"), "What co does.")?;
    assert_eq!(names(&["tree", &path], "")?.status.code(), Some(0));
    fs::write(folder.path().join("a.md"), NAME)?;
    let found = names(&["tree", &path], "")?;
    assert_eq!(found.status.code(), Some(1));
    assert!(String::from_utf8(found.stderr)?.contains(&format!("a.md:1: {NAME}")));
    assert_eq!(
        names(&["tree", "/no/such/folder"], "")?.status.code(),
        Some(1)
    );
    Ok(())
}

/// Break: end 0 whatever the search finds.
#[test]
fn git_sends_nothing_that_its_hook_finds() -> Outcome {
    let home = tempfile::tempdir()?;
    let clone = home.path().join("clone");
    let hooks = home.path().join("hooks");
    fs::create_dir_all(&clone)?;
    fs::create_dir_all(&hooks)?;
    let co = Path::new(env!("CARGO_BIN_EXE_co")).display();
    hooks
        .join("pre-push")
        .script(&format!("#!/bin/sh\nexec '{co}' names push \"$1\"\n"))?;
    let git = |args: &[&str]| -> Outcome<Output> {
        let mut git = Command::new("git");
        git.args(args).current_dir(&clone).env_clear();
        git.env("PATH", env::var_os("PATH").unwrap_or_default());
        git.env("HOME", home.path()).env("GIT_CONFIG_NOSYSTEM", "1");
        Ok(git.output()?)
    };
    let done = |args: &[&str]| -> Outcome {
        let done = git(args)?;
        assert!(
            done.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&done.stderr)
        );
        Ok(())
    };
    let remote = home.path().join("remote.git").display().to_string();
    done(&["init", "-q", "--bare", &remote])?;
    done(&["init", "-q", "-b", "main"])?;
    done(&["config", "core.hooksPath", &hooks.display().to_string()])?;
    done(&["config", "user.name", "Lin"])?;
    done(&["config", "user.email", "1+lin@users.noreply.github.com"])?;
    done(&["remote", "add", "origin", &remote])?;
    done(&[
        "commit",
        "-q",
        "--allow-empty",
        "-m",
        "co: say what it does",
    ])?;
    done(&["push", "-q", "origin", "main"])?;
    done(&[
        "commit",
        "-q",
        "--allow-empty",
        "-m",
        &format!("co: what {NAME} said"),
    ])?;
    let push = git(&["push", "origin", "main"])?;
    let said = String::from_utf8(push.stderr)?;
    assert!(!push.status.success());
    assert!(said.contains(&format!("its text:1: {NAME}")), "{said}");
    done(&["fetch", "-q", "origin"])?;
    let held = String::from_utf8(git(&["log", "--format=%s", "origin/main"])?.stdout)?;
    assert_eq!(held, "co: say what it does\n");
    Ok(())
}
