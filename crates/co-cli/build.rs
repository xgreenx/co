//! Names the build for `co --version`: the package's version, and for a release build the commit where git knows it. A
//! development build reads no commit, so none builds the crate again.

use std::env;
use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// The checkout the crate is built from.
struct Checkout(PathBuf);

impl Checkout {
    /// What `git rev-parse` prints for `args`; none without git, or where these sources are no checkout.
    fn told(&self, args: &[&str]) -> Option<String> {
        // A git hook sets both variables, and they name its repository.
        let done = Command::new("git")
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .arg("-C")
            .arg(&self.0)
            .arg("rev-parse")
            .args(args)
            .output()
            .ok()?;
        let told = String::from_utf8(done.stdout).ok()?;
        done.status.success().then(|| told.trim_end().to_owned())
    }

    /// Its commit; none where the sources lie inside another repository, whose commit names another program.
    fn commit(&self) -> Option<String> {
        let top = fs::canonicalize(self.told(&["--show-toplevel"])?).ok()?;
        (top == fs::canonicalize(&self.0).ok()?).then_some(())?;
        // Each commit and each checkout adds a line there.
        let log = self.0.join(self.told(&["--git-path", "logs/HEAD"])?);
        println!("cargo::rerun-if-changed={}", log.display());
        self.told(&["--short=10", "HEAD"])
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    println!("cargo::rerun-if-changed=build.rs");
    let crates = env::var_os("CARGO_MANIFEST_DIR").ok_or("no CARGO_MANIFEST_DIR")?;
    let root = Path::new(&crates)
        .ancestors()
        .nth(2)
        .ok_or("the crate stands in no workspace")?;
    let version = env::var("CARGO_PKG_VERSION")?;
    let version = if env::var("PROFILE")? == "release" {
        match Checkout(root.to_owned()).commit() {
            Some(commit) => format!("{version} ({commit})"),
            None => version,
        }
    } else {
        format!("{version} (dev)")
    };
    println!("cargo::rustc-env=CO_VERSION={version}");
    Ok(())
}
