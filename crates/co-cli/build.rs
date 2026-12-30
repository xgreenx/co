//! Tells `co --version` what the program is built from: for a release build the commit and its time where git knows them,
//! and whether it is the latest state of `main` instead of a numbered version. A development build reads no commit, so
//! none builds the crate again. It carries the sample company's files, which `co init` writes into a new company.

use std::{
    env,
    error::Error,
    fs,
    os::unix::fs::PermissionsExt as _,
    path::{
        Path,
        PathBuf,
    },
    process::Command,
};

/// Set for a build of `main` between two numbers.
const OF_MAIN: &str = "CO_OF_MAIN";

/// The sample company, below the workspace, which `co init` writes into a new company.
const SAMPLE: &str = "sample";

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

    /// The short name, the time and the whole name of its commit; none where the sources lie inside another repository, whose commit names
    /// another program.
    fn commit(&self) -> Option<[String; 3]> {
        let top = fs::canonicalize(self.told(&["rev-parse", "--show-toplevel"])?).ok()?;
        (top == fs::canonicalize(&self.0).ok()?).then_some(())?;
        // Each commit and each checkout adds a line there.
        let log = self
            .0
            .join(self.told(&["rev-parse", "--git-path", "logs/HEAD"])?);
        println!("cargo::rerun-if-changed={}", log.display());
        let name = self.told(&["rev-parse", "--short=8", "HEAD"])?;
        let time = self.told(&["show", "--no-patch", "--format=%cI", "HEAD"])?;
        Some([name, time, self.told(&["rev-parse", "HEAD"])?])
    }
}

/// The sample company's folder.
struct Sample(PathBuf);

impl Sample {
    /// Adds each file below `folder` to `found`, by its path in the sample, in a stable order.
    fn walk(
        &self,
        folder: &Path,
        found: &mut Vec<PathBuf>,
    ) -> Result<(), Box<dyn Error>> {
        let mut entries = fs::read_dir(folder)?.collect::<Result<Vec<_>, _>>()?;
        entries.sort_by_key(fs::DirEntry::file_name);
        for entry in entries {
            let path = entry.path();
            match entry.file_type()?.is_dir() {
                true => self.walk(&path, found)?,
                false => found.push(path.strip_prefix(&self.0)?.to_owned()),
            }
        }
        Ok(())
    }

    /// Writes the sample's files into the program as `SAMPLE`, each by its path in the folder, its text and whether it
    /// runs.
    fn carry(&self) -> Result<(), Box<dyn Error>> {
        println!("cargo::rerun-if-changed={}", self.0.display());
        let mut found = Vec::new();
        self.walk(&self.0, &mut found)?;
        let mut code = String::from(
            "/// The sample company's files, each by its path, its text and whether it runs.\n",
        );
        code.push_str("pub(crate) const SAMPLE: &[(&str, &str, bool)] = &[\n");
        for path in &found {
            let file = self.0.join(path);
            let runs = fs::metadata(&file)?.permissions().mode() & 0o111 != 0;
            code.push_str(&format!(
                "    ({:?}, include_str!({:?}), {runs}),\n",
                path.to_str().ok_or("a sample path is no text")?,
                file.to_str().ok_or("a sample path is no text")?,
            ));
        }
        code.push_str("];\n");
        let out = PathBuf::from(env::var_os("OUT_DIR").ok_or("no OUT_DIR")?);
        fs::write(out.join("sample.rs"), code)?;
        Ok(())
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
    // The clippy is built on the same system and in the same way as the program that carries it.
    println!("cargo::rustc-env=CO_TARGET={}", env::var("TARGET")?);
    println!("cargo::rustc-env=CO_PROFILE={}", env::var("PROFILE")?);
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
    let [name, time, whole] = commit.unwrap_or_default();
    println!("cargo::rustc-env=CO_COMMIT={name}");
    println!("cargo::rustc-env=CO_COMMIT_TIME={time}");
    println!("cargo::rustc-env=CO_COMMIT_WHOLE={whole}");
    Sample(root.join(SAMPLE)).carry()
}
