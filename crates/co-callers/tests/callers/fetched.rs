//! `clippy/fetch.sh`, which brings clippy's source and leaves one that it brought before.

use std::{
    error::Error,
    fs,
    process::Command,
};

use co_fixtures::github::Repo as _;

/// Breaks: go by the commit alone, so that a folder which the script names anew never comes; or bring the source at each
/// call.
#[test]
fn a_source_stays_until_the_script_that_brought_it_changes() -> Result<(), Box<dyn Error>>
{
    let home = tempfile::tempdir()?;
    let compiler = home.path().join("compiler");
    fs::create_dir_all(compiler.join("src/tools/clippy"))?;
    fs::create_dir_all(compiler.join("src/more"))?;
    compiler.init("main");
    fs::write(compiler.join("src/tools/clippy/lib.rs"), "")?;
    fs::write(compiler.join("src/more/lib.rs"), "")?;
    let commit = compiler.commit_all("a compiler");

    let version = home.path().join("clippy/1.0.0");
    fs::create_dir_all(&version)?;
    fs::write(version.join("commit"), commit)?;
    let script = home.path().join("clippy/fetch.sh");
    let text = include_str!("../../../../clippy/fetch.sh");
    let instead = format!("url.file://{}.insteadOf", compiler.display());
    let fetch = |text: &str| -> Result<(), Box<dyn Error>> {
        fs::write(&script, text)?;
        let done = Command::new("sh")
            .arg(&script)
            .arg("1.0.0")
            .env("GIT_CONFIG_COUNT", "1")
            .env("GIT_CONFIG_KEY_0", &instead)
            .env("GIT_CONFIG_VALUE_0", "https://github.com/rust-lang/rust")
            .output()?;
        let said = String::from_utf8_lossy(&done.stderr);
        assert!(done.status.success(), "{said}");
        Ok(())
    };
    let source = version.join("source/src");
    let built = source.join("tools/clippy/built");

    fetch(text)?;
    assert!(source.join("tools/clippy/lib.rs").exists());
    fs::write(&built, "")?;
    fetch(text)?;
    assert!(built.exists(), "the same script brought it anew");
    assert!(!source.join("more").exists());

    let folder = "/src/tools/clippy/";
    let more = text.replace(folder, &format!("{folder} /src/more/"));
    assert_ne!(more, text);
    fetch(&more)?;
    assert!(source.join("more/lib.rs").exists());
    Ok(())
}
