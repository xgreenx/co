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
use tempfile::TempDir;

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

/// A clone whose pushes the search reads first, beside the repository `origin` that holds its first commit.
struct Hooked {
    home: TempDir,
}

impl Hooked {
    fn new() -> Outcome<Hooked> {
        let hooked = Hooked {
            home: tempfile::tempdir()?,
        };
        let hooks = hooked.home.path().join("hooks");
        fs::create_dir_all(&hooks)?;
        fs::create_dir_all(hooked.home.path().join("clone"))?;
        let co = Path::new(env!("CARGO_BIN_EXE_co")).display();
        hooks
            .join("pre-push")
            .script(&format!("#!/bin/sh\nexec '{co}' names push \"$1\"\n"))?;
        hooked.done(&["init", "-q", "-b", "main"])?;
        hooked.done(&["config", "core.hooksPath", &hooks.display().to_string()])?;
        hooked.done(&["config", "user.name", "Lin"])?;
        hooked.done(&["config", "user.email", "1+lin@users.noreply.github.com"])?;
        let origin = hooked.bare("remote")?;
        hooked.done(&["remote", "add", "origin", &origin])?;
        hooked.commits("co: say what it does")?;
        hooked.done(&["push", "-q", "origin", "main"])?;
        Ok(hooked)
    }

    /// The address of a new repository `name`.
    fn bare(&self, name: &str) -> Outcome<String> {
        let address = self.home.path().join(name).display().to_string();
        self.done(&["init", "-q", "--bare", &address])?;
        Ok(address)
    }

    /// `git <args>` in the clone.
    fn git(&self, args: &[&str]) -> Outcome<Output> {
        let mut git = Command::new("git");
        git.args(args)
            .current_dir(self.home.path().join("clone"))
            .env_clear();
        git.env("PATH", env::var_os("PATH").unwrap_or_default());
        git.env("HOME", self.home.path())
            .env("GIT_CONFIG_NOSYSTEM", "1");
        Ok(git.output()?)
    }

    fn done(&self, args: &[&str]) -> Outcome {
        let done = self.git(args)?;
        assert!(
            done.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&done.stderr)
        );
        Ok(())
    }

    /// One more commit, with the text `says`.
    fn commits(&self, says: &str) -> Outcome {
        self.done(&["commit", "-q", "--allow-empty", "-m", says])
    }

    /// A push that the search refuses, for the name in a commit's text.
    fn refused(&self, args: &[&str]) -> Outcome {
        let push = self.git(args)?;
        let said = String::from_utf8(push.stderr)?;
        assert!(!push.status.success(), "{args:?} went");
        assert!(said.contains(&format!("its text:1: {NAME}")), "{said}");
        Ok(())
    }
}

/// Break: end 0 whatever the search finds.
#[test]
fn git_sends_nothing_that_its_hook_finds() -> Outcome {
    let hooked = Hooked::new()?;
    hooked.commits(&format!("co: what {NAME} said"))?;
    hooked.refused(&["push", "origin", "main"])?;
    hooked.done(&["fetch", "-q", "origin"])?;
    let held = hooked.git(&["log", "--format=%s", "origin/main"])?.stdout;
    assert_eq!(String::from_utf8(held)?, "co: say what it does\n");
    Ok(())
}

/// What `origin` holds is no news to it, also where a push names it by its address. Breaks: read the whole history of such
/// a push; take what `origin` holds for known at another address; or take for known what went to a remote's other address
/// for pushes.
#[test]
fn a_push_to_an_address_is_searched_for_what_is_new_there() -> Outcome {
    let hooked = Hooked::new()?;
    hooked.commits(&format!("co: what {NAME} said"))?;
    hooked.done(&["push", "-q", "--no-verify", "origin", "main"])?;
    hooked.commits("co: say it shorter")?;
    let there = hooked.home.path().join("remote").display().to_string();
    hooked.done(&["push", "-q", &there, "HEAD:refs/heads/try"])?;

    let elsewhere = hooked.bare("elsewhere")?;
    hooked.refused(&["push", &elsewhere, "HEAD:refs/heads/try"])?;

    hooked.commits(&format!("co: what {NAME} says now"))?;
    hooked.refused(&["push", &there, "HEAD:refs/heads/more"])?;

    // `origin` is pushed elsewhere, so what git saw it hold may lie there alone.
    hooked.done(&["config", "remote.origin.pushurl", &elsewhere])?;
    hooked.done(&[
        "push",
        "-q",
        "--no-verify",
        "origin",
        "HEAD:refs/heads/more",
    ])?;
    hooked.refused(&["push", &there, "HEAD:refs/heads/more"])
}
