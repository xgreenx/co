//! `co unreleased` on a company with the sample's settings.

use std::{
    error::Error,
    fs,
    process::{
        Command,
        ExitCode,
    },
};

use co_cli::{
    Company,
    Context,
    cmd::unreleased::UnreleasedArgs,
};
use co_core::{
    Build,
    Env,
    SystemClock,
};
use co_fixtures::github::{
    FakeGitHub,
    Repo as _,
};
use co_github::{
    FileDiff,
    github::pull_request::Compare,
};

/// Breaks: read the settings of the folder that the command runs in and not of the main checkout; list a feature whose switch is
/// on, or whose switch is gone; keep silent of the entry of such a one, of a switch that is off without an entry, or of a file
/// that does not read; or of what this program cannot tell.
#[test]
fn it_lists_what_the_settings_keep_off() -> Result<(), Box<dyn Error>> {
    let home = tempfile::tempdir()?;
    let checkout = home.path().join("company");
    fs::create_dir(&checkout)?;
    let copied = Command::new("cp")
        .arg("-R")
        .args([Build::compiled().path(), &checkout])
        .status()?;
    assert!(copied.success());
    checkout.init("main");
    let env = Env([("HOME".into(), home.path().into())].into());
    let told = || -> Result<String, Box<dyn Error>> {
        let mut out = Vec::new();
        let mut ctx = Context {
            company: Company::new(&env, Build::at(checkout.join("build")), SystemClock),
            out: &mut out,
        };
        assert_eq!(ctx.run(UnreleasedArgs {})?, ExitCode::SUCCESS);
        Ok(String::from_utf8(out)?)
    };
    let off = told()?;
    assert!(
        off.starts_with("Switched off: 30\n- questions about calls: "),
        "{off}"
    );
    assert!(off.contains("On trial: 0\n"), "{off}");
    assert!(
        off.contains("nobody can tell what waits for a version"),
        "{off}"
    );

    let shell = checkout.join("build/shell.toml");
    let memory = checkout.join("build/memory.toml");
    let text = fs::read_to_string(&memory)?;
    fs::write(&memory, text.replace("only_way = false", "only_way = true"))?;
    let off = told()?;
    assert!(off.starts_with("Switched off: 29\n"), "{off}");
    assert!(!off.contains("notes in one place"), "{off}");

    let entries = checkout.join("build/unreleased.toml");
    let text = fs::read_to_string(&entries)?;
    let gone = "[[feature]]\nname = \"old\"\ndoes = \"b\"\nwhy = \"c\"\nneeds = \"d\"\nby = \"e\"\n\
                switch = { file = \"disk.toml\", key = \"gone\" }\n";
    fs::write(&entries, format!("{text}\n{gone}"))?;
    let off = told()?;
    assert!(off.starts_with("Switched off: 29\n"), "{off}");
    assert!(!off.contains("- old: "), "{off}");
    assert!(
        off.contains(
            "\nbuild/unreleased.toml: old: disk.toml has no switch `gone`: take its entry out once this version serves\n"
        ),
        "{off}"
    );

    let second_look = checkout.join("build/second-look.toml");
    let text = fs::read_to_string(&second_look)?;
    let without = text.replace("enforce_reviews = true", "enforce_reviews = false");
    fs::write(&second_look, without)?;
    fs::write(&shell, "clsed = true\n")?;
    let off = told()?;
    assert!(
        off.contains("- `enforce_reviews` of second-look.toml: no entry says why\n"),
        "{off}"
    );
    assert!(
        off.contains(
            "Not read, so what it switches off is missing here: build/shell.toml: "
        ),
        "{off}"
    );
    Ok(())
}

/// Breaks: compare with another commit than the one that serves; or keep silent of who brings the next version.
#[test]
fn it_lists_what_main_has_beyond_the_version_that_serves() -> Result<(), Box<dyn Error>> {
    let mut github = FakeGitHub::default();
    let note = FileDiff {
        filename: "changes/a.changed.md".to_owned(),
        status: "added".to_owned(),
        previous_filename: None,
        blob: None,
        patch: Some(
            "@@ -0,0 +1 @@\n+- **A build names its macOS:** it takes no time.\n"
                .to_owned(),
        ),
        changes: 1,
    };
    let compare = Compare {
        files: vec![note],
        merge_base: String::new(),
    };
    let serves = "1a2b3c4d";
    let pair = (serves.to_owned(), "main".to_owned());
    github.compares.insert(pair, compare);
    assert_eq!(
        UnreleasedArgs::merged(&github, serves, &Build::compiled())?,
        "Merged after 1a2b3c4d, which serves, on with the next version; a member brings it with `co version next`: 1\n\
         - A build names its macOS\n\n"
    );
    Ok(())
}
