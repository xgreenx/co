//! The folders a Bash line names to `git grep` by a path with a star: each is searched, and any other word stays as it is.

use std::error::Error;
use std::fs;
use std::path::Path;
use std::process::Command;

use co_cli::cmd::hook::starred::Starred;

/// `line` as it runs.
fn ran(line: &str) -> String {
    Starred::of(line).put_right(line)
}

/// Breaks: look at the line's first command alone; take the value of `-C` for git's command; or lose the sign that leaves
/// a path out.
#[test]
fn a_folder_named_by_a_star_gets_its_files_beside_it() {
    for (line, runs) in [
        (
            "git grep -n x origin/main -- 'crates/*/src' README.md",
            "git grep -n x origin/main -- 'crates/*/src' 'crates/*/src/*' README.md",
        ),
        (
            "cd /tmp && git -C co -c a=b grep x -- \"crates/*/src/\" | head",
            "cd /tmp && git -C co -c a=b grep x -- \"crates/*/src/\" \"crates/*/src/*\" | head",
        ),
        (
            "N=$(git grep -c x -- '*/src' ':!crates/*/tests'); git grep y -- 'a?/b'",
            "N=$(git grep -c x -- '*/src' '*/src/*' ':!crates/*/tests' ':!crates/*/tests/*'); git grep y -- 'a?/b' 'a?/b/*'",
        ),
    ] {
        assert_eq!(ran(line), runs);
        assert_eq!(ran(runs), runs, "once is enough");
    }
}

/// Breaks: read the pattern as a path; take a file for a folder; or change what the shell expands or git reads by a sign of
/// its own.
#[test]
fn any_other_path_and_command_stays() {
    for line in [
        "git grep 'crates/*/src'",
        "git grep -e 'crates/*/src' origin/main",
        "git grep x -- crates/*/src",
        "git grep x -- 'crates/*/Cargo.toml' 'crates/co-*' '*.rs' crates/a/src",
        "git grep x -- 'crates/*/src/*'",
        "git grep x -- ':(glob)crates/*/src' \"$C/*/src\"",
        "git log -- 'crates/*/src'",
        "grep -r x -- 'crates/*/src'",
        "git commit -m \"git grep x -- 'crates/*/src'\"",
        "git grep x -- 'crates/*/src",
    ] {
        assert_eq!(ran(line), line);
    }
}

/// git itself finds nothing by the line as written, and every file below the folder by the one that runs. Break: put one
/// more star behind the path.
#[test]
fn git_finds_the_files_below_the_folder() -> Result<(), Box<dyn Error>> {
    let clone = tempfile::tempdir()?;
    for file in ["crates/a/src/x.rs", "crates/a/src/deep/y.rs", "crates/a/tests/t.rs"] {
        let path = clone.path().join(file);
        fs::create_dir_all(path.parent().unwrap_or(Path::new("/")))?;
        fs::write(path, "needle\n")?;
    }
    let run = |line: &str| -> Result<String, Box<dyn Error>> {
        let done = Command::new("sh")
            .args(["-c", line])
            .current_dir(clone.path())
            .output()?;
        Ok(String::from_utf8(done.stdout)?)
    };
    run("git init -q . && git add crates")?;
    let line = "git grep -l needle -- 'crates/*/src'";
    assert_eq!(run(line)?, "");
    assert_eq!(run(&ran(line))?, "crates/a/src/deep/y.rs\ncrates/a/src/x.rs\n");
    Ok(())
}
