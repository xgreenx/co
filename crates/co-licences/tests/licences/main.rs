//! A made-up checkout whose program links three crates of one repository: `plain` with a licence file, `bare` without a
//! text, and `same` that shares the one of `plain`.

use std::{
    error::Error,
    fs,
    path::PathBuf,
    process::{
        Command,
        Output,
    },
};

use tempfile::TempDir;

type Outcome<T = ()> = Result<T, Box<dyn Error>>;

const TABLE: &str = r#"
accepted = ["Apache-2.0", "MIT"]
[same_as]
"same 0.1.0" = "plain"
[from_repository]
[mit]
crates = ["bare 0.1.0"]
"#;
const GRANT: &str = "Copyright 2020 Ada\n\nPermission is hereby\ngranted, free of charge";
const SOURCE: &str =
    "// Copyright (c) 2019 Bo\n// All rights kept.\n\npub fn here() {}\n";
/// What each crate of the program is called, and its licence.
const CRATES: [(&str, &str); 3] =
    [("bare", "MIT"), ("plain", "Apache-2.0"), ("same", "MIT")];

struct World {
    folder: TempDir,
}

impl World {
    fn new() -> Outcome<World> {
        let world = World {
            folder: tempfile::tempdir()?,
        };
        world.put(
            "others/Cargo.toml",
            "[workspace]\nmembers = [\"*\"]\nexclude = [\".git\"]\nresolver = \"3\"\n",
        )?;
        for (name, license) in CRATES {
            world.put(
                &format!("others/{name}/Cargo.toml"),
                &format!(
                    "[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2024\"\nauthors = [\"Cy\"]\n\
                     license = \"{license}\"\nrepository = \"https://example.com/others\"\n"
                ),
            )?;
            world.put(&format!("others/{name}/src/lib.rs"), "")?;
        }
        world.put("others/plain/LICENSE", GRANT)?;
        world.put("others/plain/src/lib.rs", SOURCE)?;
        world.put("others/plain/tests/of.rs", "// Copyright 2018 Nobody\n")?;
        let others = world.at("others");
        for words in [
            &["init", "--quiet"][..],
            &["add", "."],
            &["commit", "--quiet", "-m", "Others"],
        ] {
            world.ran(Command::new("git").args(words).current_dir(&others))?;
        }
        let from =
            |(name, _)| format!("{name} = {{ git = \"file://{}\" }}\n", others.display());
        let needs: String = CRATES.map(from).concat();
        world.put(
            "co/Cargo.toml",
            "[workspace]\nmembers = [\"crates/*\"]\nresolver = \"3\"\n",
        )?;
        world.put(
            "co/crates/co-cli/Cargo.toml",
            &format!("[package]\nname = \"co-cli\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[dependencies]\n{needs}"),
        )?;
        world.put("co/crates/co-cli/src/lib.rs", "")?;
        world.put("co/licences/crates.toml", TABLE)?;
        world.put("co/licences/mit.txt", "The standard text.\n")?;
        world.ran(
            Command::new("cargo")
                .arg("generate-lockfile")
                .current_dir(world.at("co")),
        )?;
        Ok(world)
    }

    fn at(&self, file: &str) -> PathBuf {
        self.folder.path().join(file)
    }

    fn put(&self, file: &str, text: &str) -> Outcome {
        let path = self.at(file);
        fs::create_dir_all(path.parent().ok_or("no folder")?)?;
        Ok(fs::write(path, text)?)
    }

    /// `command` with a cargo of its own and none of this user's settings of git.
    fn ends(&self, command: &mut Command) -> Outcome<Output> {
        command
            .env("CARGO_HOME", self.at("cargo"))
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1");
        for who in ["AUTHOR", "COMMITTER"] {
            command
                .env(format!("GIT_{who}_NAME"), "Cy")
                .env(format!("GIT_{who}_EMAIL"), "cy@example.com");
        }
        Ok(command.output()?)
    }

    fn ran(&self, command: &mut Command) -> Outcome {
        let done = self.ends(command)?;
        assert!(done.status.success(), "{command:?}: {done:?}");
        Ok(())
    }

    /// The page, or why there is none; it is asked for in a folder of the checkout.
    fn page(&self) -> Outcome<Result<String, String>> {
        let target = "aarch64-apple-darwin";
        let mut program = Command::new(env!("CARGO_BIN_EXE_co-licences"));
        let done = self.ends(program.arg(target).current_dir(self.at("co/crates")))?;
        let (out, err) = (
            String::from_utf8(done.stdout)?,
            String::from_utf8(done.stderr)?,
        );
        match done.status.code() {
            Some(0) => Ok(Ok(out)),
            Some(1) if out.is_empty() => Ok(Err(err)),
            code => Err(format!("{code:?}: {err}").into()),
        }
    }
}

/// Breaks: leave a crate out; take the text of a licence file for that of one crate alone; tell a notice of the tests; or write
/// the page of the toolchain with its tags.
#[test]
fn the_page_holds_each_crate_with_its_texts_and_notices() -> Outcome {
    let page = World::new()?.page()??;
    let rule = "=".repeat(100);
    let begins = format!(
        "The `co` program for aarch64-apple-darwin contains the code of others listed here, under these licences.\n\n\
         {rule}\nCrates\n{rule}\n\n\
         bare 0.1.0  MIT  https://example.com/others\n\
         plain 0.1.0  Apache-2.0  https://example.com/others\n\
         same 0.1.0  MIT  https://example.com/others\n\n\
         {rule}\nLicence of bare 0.1.0\n{rule}\n\n\
         MIT License\n\nCopyright (c) Cy\n\nThe standard text.\n\n\
         {rule}\nLicence of plain 0.1.0, same 0.1.0\n{rule}\n\n{GRANT}\n\n\
         {rule}\nNotices in the sources of plain 0.1.0\n{rule}\n\n\
         // Copyright (c) 2019 Bo\n// All rights kept.\n\n\
         {rule}\nThe MIT License, for notices above that name it without its text\n{rule}\n\nThe standard text.\n\n\
         {rule}\nRust's standard library\n{rule}\n\nCopyright notices for The Rust Standard Library\n"
    );
    assert!(
        page.starts_with(&begins),
        "{}",
        &page[..begins.len().min(page.len())]
    );
    assert!(
        !page.contains("Nobody") && !page.contains("</p>") && !page.contains("&#34;")
    );
    Ok(())
}

/// Breaks: pass over a licence that nobody accepted, a crate without a text, or a line that no crate needs; or end at the first.
#[test]
fn each_thing_that_is_missing_is_told_at_once() -> Outcome {
    let world = World::new()?;
    let refused = |table: &str| -> Outcome<String> {
        world.put("co/licences/crates.toml", table)?;
        world.page()?.err().ok_or_else(|| "it was taken".into())
    };
    let site = "https://example.com/others";
    let accepts = TABLE.replace("\"Apache-2.0\", \"MIT\"", "\"MIT\", \"Zlib\"");
    assert_eq!(
        refused(&accepts)?,
        format!(
            "licences: plain 0.1.0 ({site}): crates.toml accepts no licence 'Apache-2.0'\n\
             Zlib: in crates.toml, but not in the program\n"
        )
    );
    assert_eq!(
        refused(&TABLE.replace("bare 0.1.0", "bare 0.2.0"))?,
        format!(
            "licences: bare 0.1.0 (MIT, {site}): no text of a licence in its package\n\
             bare 0.2.0: in crates.toml, but not in the program\n"
        )
    );
    assert_eq!(
        refused(&TABLE.replace("bare 0.1.0", "bare 0.1.0\", \"plain 0.1.0"))?,
        "licences: plain 0.1.0: its package holds a licence text, so its line in crates.toml goes\n"
    );
    assert_eq!(
        refused(&TABLE.replace("= \"plain\"", "= \"bare\""))?,
        "licences: same 0.1.0: bare is no crate of its repository with a licence text\n"
    );
    Ok(())
}

/// Break: take a text that names a licence for one that grants it.
#[test]
fn a_file_that_grants_nothing_is_no_text() -> Outcome {
    let world = World::new()?;
    world.put("others/bare/LICENSE", "MIT\n")?;
    let others = world.at("others");
    world.ran(Command::new("git").args(["add", "."]).current_dir(&others))?;
    world.ran(
        Command::new("git")
            .args(["commit", "--quiet", "-m", "A name"])
            .current_dir(&others),
    )?;
    world.ran(
        Command::new("cargo")
            .arg("update")
            .current_dir(world.at("co")),
    )?;
    // Its own file stands beside the standard text.
    let page = world.page()??;
    assert!(
        page.contains("Licence of bare 0.1.0\n") && page.contains("Copyright (c) Cy")
    );
    world.put(
        "co/licences/crates.toml",
        &TABLE.replace("\"bare 0.1.0\"", ""),
    )?;
    let why = world.page()?.err().ok_or("it was taken")?;
    assert!(
        why.contains("bare 0.1.0") && why.contains("no text of a licence"),
        "{why}"
    );
    Ok(())
}
