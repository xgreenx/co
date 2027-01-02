//! What stays of the builds of a folder: the last one of the checkout's own packages, and all of the others.

use std::{
    collections::BTreeSet,
    error::Error,
    fs,
    path::{
        Path,
        PathBuf,
    },
    process::Command,
};

use co_callers::LastBuild;
use serde::Deserialize;
use tempfile::TempDir;

use crate::compiled::Written as _;

type Outcome<T = ()> = Result<T, Box<dyn Error>>;

/// Whether cargo took a part as an earlier build left it.
#[derive(Deserialize)]
struct Part {
    fresh: bool,
}

/// How cargo builds it: its words, and the folder of the profile.
struct Way {
    words: &'static [&'static str],
    profile: &'static str,
}

const TESTS: Way = Way {
    words: &["test", "--no-run", "--test", "all"],
    profile: "debug",
};
const PROGRAM: Way = Way {
    words: &["build", "--profile", "work"],
    profile: "work",
};

/// As an index is made.
const CHECK: Way = Way {
    words: &[
        "check",
        "--bins",
        "--tests",
        "--examples",
        "--benches",
        "--lib",
    ],
    profile: "debug",
};

/// A workspace of a program with a test and a build script, and of the package that it uses.
struct Shop {
    _folder: TempDir,
    way: Way,
    code: PathBuf,
    target: PathBuf,
}

impl Shop {
    fn new(way: Way) -> Outcome<Shop> {
        let folder = tempfile::tempdir()?;
        let at = folder.path().canonicalize()?;
        let shop = Shop {
            code: at.join("code"),
            target: at.join("target"),
            _folder: folder,
            way,
        };
        for (file, text) in [
            (
                "Cargo.toml",
                "[workspace]\nresolver = \"3\"\nmembers = [\"shop\", \"lend\"]\n[profile.work]\ninherits = \"release\"\nincremental = true\n",
            ),
            (
                "shop/Cargo.toml",
                "[package]\nname = \"shop\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[dependencies]\nlend = { path = \"../lend\" }\n",
            ),
            ("shop/build.rs", "fn main() {}\n"),
            ("shop/src/lib.rs", "pub use lend::lends;\n"),
            ("shop/src/main.rs", "fn main() {\n    shop::lends();\n}\n"),
            (
                "shop/tests/all.rs",
                "#[test]\nfn lends() {\n    shop::lends();\n}\n",
            ),
            ("lend/src/lib.rs", "pub fn lends() {}\n"),
        ] {
            shop.code.put(file, text)?;
        }
        shop.lends_by("0.1.0")?;
        Ok(shop)
    }

    /// Gives the package that the program uses another version, by which cargo names both anew.
    fn lends_by(&self, version: &str) -> Outcome {
        self.code.put(
            "lend/Cargo.toml",
            &format!(
                "[package]\nname = \"lend\"\nversion = \"{version}\"\nedition = \"2024\"\n"
            ),
        )?;
        self.code.lock()
    }

    /// Builds it, and answers what cargo told.
    fn builds(&self) -> Outcome<Vec<u8>> {
        let done = Command::new(env!("CARGO"))
            .args(self.way.words)
            .args(["-p", "shop", "--offline", "--message-format=json"])
            .current_dir(&self.code)
            .env("CARGO_TARGET_DIR", &self.target)
            .output()?;
        let said = String::from_utf8_lossy(&done.stderr);
        assert!(done.status.success(), "{said}");
        Ok(done.stdout)
    }

    /// How many folders the package `name` has, one for each part.
    fn parts(&self, name: &str) -> Outcome<usize> {
        Ok(fs::read_dir(self.build().join(name))?.count())
    }

    fn of_profile(&self, name: &str) -> PathBuf {
        self.target.join(self.way.profile).join(name)
    }

    fn last<'s>(&'s self, told: &'s [u8]) -> LastBuild<'s> {
        LastBuild {
            target: &self.target,
            profile: self.way.profile,
            told,
        }
    }

    fn build(&self) -> PathBuf {
        self.of_profile("build")
    }
}

/// How many parts cargo compiled, by what it `told`.
fn compiled(told: &[u8]) -> usize {
    told.split(|byte| *byte == b'\n')
        .filter_map(|line| serde_json::from_slice::<Part>(line).ok())
        .filter(|part| !part.fresh)
        .count()
}

/// Breaks: keep what an earlier build compiled of an own package; remove a part that the last one took, so that the next compiles
/// it again, the program among them; remove what a package from elsewhere has; or keep the incremental files.
#[test]
fn of_own_packages_the_last_build_alone_stays() -> Outcome {
    for way in [TESTS, PROGRAM] {
        let shop = Shop::new(way)?;
        shop.builds()?;
        let once = shop.parts("shop")?;
        let elsewhere = shop.build().join("elsewhere/0a16d811315df890");
        fs::create_dir_all(&elsewhere)?;
        shop.lends_by("0.2.0")?;
        let told = shop.builds()?;
        assert!(shop.parts("shop")? > once, "cargo named nothing anew");
        assert!(shop.of_profile("incremental").exists());

        shop.last(&told).stays_alone()?;

        assert_eq!(shop.parts("shop")?, once);
        assert_eq!(shop.parts("lend")?, 1);
        assert!(elsewhere.exists());
        assert!(!shop.of_profile("incremental").exists());
        assert_eq!(compiled(&shop.builds()?), 0, "the next build compiled");
    }
    Ok(())
}

/// Breaks: remove what an earlier build compiled of a package from a registry; keep that of one which a commit names; or remove a
/// program, a test or a build script that the last one took, so that each build compiles it again.
#[test]
fn of_a_registry_s_packages_each_build_stays() -> Outcome {
    for (from, stay) in [
        ("registry+https://example.invalid/index#lend@0.2.0", 2),
        ("git+https://example.invalid/lend?rev=2#lend@0.2.0", 1),
    ] {
        let shop = Shop::new(CHECK)?;
        shop.builds()?;
        shop.lends_by("0.2.0")?;
        let told = String::from_utf8(shop.builds()?)?;
        let lend = format!("path+file://{}/lend#0.2.0", shop.code.display());
        assert!(told.contains(&lend), "{told}");

        shop.last(told.replace(&lend, from).as_bytes())
            .stays_of_commits(&BTreeSet::new())?;

        assert_eq!(shop.parts("lend")?, stay, "{from}");
        assert!(shop.of_profile("incremental").exists());
        assert_eq!(compiled(&shop.builds()?), 0, "the next build compiled");
    }
    Ok(())
}

/// Break: follow a link that a build left in the place of a folder.
#[test]
fn a_link_in_place_of_the_folder_is_not_followed() -> Outcome {
    let shop = Shop::new(TESTS)?;
    let told = shop.builds()?;
    let moved = shop.code.join("moved");
    fs::rename(shop.build(), &moved)?;
    std::os::unix::fs::symlink(&moved, shop.build())?;
    let left: &Path = &moved.join("shop/left");
    fs::create_dir(left)?;

    shop.last(&told).stays_alone()?;

    assert!(left.exists());
    Ok(())
}
