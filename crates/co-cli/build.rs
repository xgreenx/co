//! Tells `co --version` what the program is built from: for a release build the commit and its time where git knows them,
//! and whether it is the latest state of `main` instead of a numbered version. A development build reads no commit, so
//! none builds the crate again.

use std::{
    env,
    error::Error,
    fs,
    path::{
        Path,
        PathBuf,
    },
    process::Command,
};

/// Set for a build of `main` between two numbers.
const OF_MAIN: &str = "CO_OF_MAIN";

/// Names the clippy of ours that the program carries, packed by gzip.
const CLIPPY: &str = "CO_CLIPPY_PACKED";

/// The checkout the crate is built from.
struct Checkout(PathBuf);

impl Checkout {
    /// What git prints for `args`; none without git, or where these sources are no checkout.
    fn told(&self, args: &[&str]) -> Option<String> {
        // A git hook sets both variables, and they name its repository.
        let done = Command::new("git")
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .arg("-C")
            .arg(&self.0)
            .args(args)
            .output()
            .ok()?;
        let told = String::from_utf8(done.stdout).ok()?;
        done.status.success().then(|| told.trim_end().to_owned())
    }

    /// The short name and the time of its commit; none where the sources lie inside another repository, whose commit names
    /// another program.
    fn commit(&self) -> Option<(String, String)> {
        let top = fs::canonicalize(self.told(&["rev-parse", "--show-toplevel"])?).ok()?;
        (top == fs::canonicalize(&self.0).ok()?).then_some(())?;
        // Each commit and each checkout adds a line there.
        let log = self
            .0
            .join(self.told(&["rev-parse", "--git-path", "logs/HEAD"])?);
        println!("cargo::rerun-if-changed={}", log.display());
        let name = self.told(&["rev-parse", "--short=8", "HEAD"])?;
        Some((
            name,
            self.told(&["show", "--no-patch", "--format=%cI", "HEAD"])?,
        ))
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    println!("cargo::rerun-if-changed=build.rs");
    let crates = env::var_os("CARGO_MANIFEST_DIR").ok_or("no CARGO_MANIFEST_DIR")?;
    let root = Path::new(&crates)
        .ancestors()
        .nth(2)
        .ok_or("the crate stands in no workspace")?;
    println!("cargo::rerun-if-env-changed={CLIPPY}");
    let packed = match env::var(CLIPPY) {
        Ok(packed) => {
            println!("cargo::rerun-if-changed={packed}");
            fs::read(&packed).map_err(|error| format!("{CLIPPY}: {packed}: {error}"))?
        }
        Err(_) => Vec::new(),
    };
    let out = env::var_os("OUT_DIR").ok_or("no OUT_DIR")?;
    fs::write(Path::new(&out).join("co-clippy.gz"), packed)?;
    println!("cargo::rerun-if-env-changed={OF_MAIN}");
    let of_main = env::var_os(OF_MAIN).is_some();
    let (built_as, commit) = if env::var("PROFILE")? == "release" {
        let commit = Checkout(root.to_owned()).commit();
        if of_main && commit.is_none() {
            return Err(format!(
                "{OF_MAIN} is set, and git names no commit for these sources"
            )
            .into());
        }
        (if of_main { "main" } else { "version" }, commit)
    } else {
        ("development", None)
    };
    println!("cargo::rustc-env=CO_BUILT_AS={built_as}");
    let (name, time) = commit.unwrap_or_default();
    println!("cargo::rustc-env=CO_COMMIT={name}");
    println!("cargo::rustc-env=CO_COMMIT_TIME={time}");
    Ok(())
}
