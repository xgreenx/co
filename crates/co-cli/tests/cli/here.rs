//! A version built on this machine: which clippy its program is given, and what is refused before anything is built. The two
//! builds themselves are tested where their fence is.

use std::{
    error::Error,
    fs,
};

use co_callers::MakeError;
use co_cli::cmd::{
    daemon::compiler::Carried,
    update::here::Here,
};
use co_core::{
    Sha,
    System,
};
use co_fixtures::github::Repo as _;
use tempfile::TempDir;

type Outcome<T = ()> = Result<T, Box<dyn Error>>;

/// The commits of a main branch, whose compiler is another than ours, so that each build ends once its files lie there.
struct Main {
    history: TempDir,
    folder: TempDir,
}

impl Main {
    fn new() -> Outcome<Main> {
        let main = Main {
            history: tempfile::tempdir()?,
            folder: tempfile::tempdir()?,
        };
        main.history.path().init("main");
        Ok(main)
    }

    /// A commit that writes `text` to `file` too.
    fn commit(&self, file: &str, text: &str) -> Outcome<Sha> {
        let at = self.history.path();
        let chosen = "[toolchain]\nchannel = \"1.0.0\"\n";
        for (file, text) in [("rust-toolchain.toml", chosen), (file, text)] {
            let file = at.join(file);
            fs::create_dir_all(file.parent().ok_or("no folder")?)?;
            fs::write(file, text)?;
        }
        Ok(at.commit_all(file).parse()?)
    }

    /// The build that `commit` begins with, by its folder, where the program that serves is of `serves` and carries `packed`.
    fn begins_with(
        &self,
        commit: &Sha,
        serves: Option<&str>,
        packed: &'static [u8],
    ) -> Outcome<&'static str> {
        let folder = self.folder.path().join(commit.as_str());
        let here = Here {
            history: self.history.path(),
            folder: &folder,
            toolchain: self.folder.path(),
            carried: Carried {
                packed,
                ..Carried::OURS
            },
            serves,
            runner: &System::default(),
        };
        let refused = here.build(commit).map(drop);
        assert!(
            matches!(&refused, Err(MakeError::OtherCompiler { named }) if named == "1.0.0"),
            "{refused:?}"
        );
        Ok(match folder.join("program").exists() {
            true => "program",
            false => "clippy",
        })
    }
}

#[test]
fn a_version_takes_the_clippy_that_serves_only_where_its_code_is_the_same() -> Outcome {
    let main = Main::new()?;
    let first = main.commit("clippy/src/main.rs", "fn main() {}\n")?;
    let short = &first.as_str()[..8];
    let serves = Some(short);
    let other = main.commit("crates/co-cli/src/main.rs", "fn main() {}\n")?;
    assert_eq!(main.begins_with(&other, serves, b"packed")?, "program");
    // A program that carries none, and one of a commit that nobody knows.
    assert_eq!(main.begins_with(&other, serves, b"")?, "clippy");
    assert_eq!(main.begins_with(&other, None, b"packed")?, "clippy");
    let gone = Some("00000000");
    assert_eq!(main.begins_with(&other, gone, b"packed")?, "clippy");
    for file in ["clippy/src/lints.rs", "crates/co-facts/src/lib.rs"] {
        let changed = main.commit(file, "// other\n")?;
        assert_eq!(
            main.begins_with(&changed, serves, b"packed")?,
            "clippy",
            "{file}"
        );
    }
    Ok(())
}
