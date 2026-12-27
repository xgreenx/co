//! `co init`: a company made of an empty folder.

use std::{
    error::Error,
    fs,
    path::{
        Path,
        PathBuf,
    },
    process::{
        Command,
        Output,
    },
};

use tempfile::TempDir;

type Outcome = Result<(), Box<dyn Error>>;

/// A home folder with git's own settings, and a folder below it.
struct Home {
    home: TempDir,
    git: PathBuf,
}

impl Home {
    /// One whose git names `settings`, each a key and its value.
    fn with(settings: &[(&str, &str)]) -> Result<Home, Box<dyn Error>> {
        let home = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR"))?;
        let git = home.path().join("gitconfig");
        let mut text = String::new();
        for (key, value) in settings {
            let (section, name) = key.split_once('.').ok_or("a key has a section")?;
            text.push_str(&format!("[{section}]\n\t{name} = {value}\n"));
        }
        fs::write(&git, text)?;
        Ok(Home { home, git })
    }

    /// The folder `name` below it, made empty.
    fn folder(&self, name: &str) -> Result<PathBuf, Box<dyn Error>> {
        let folder = self.home.path().canonicalize()?.join(name);
        fs::create_dir(&folder)?;
        Ok(folder)
    }

    /// `program args` in `folder`, with this home and its git alone.
    fn run(
        &self,
        program: &Path,
        folder: &Path,
        args: &[&str],
    ) -> Result<Output, Box<dyn Error>> {
        Ok(Command::new(program)
            .args(args)
            .current_dir(folder)
            .env("HOME", self.home.path())
            .env("GIT_CONFIG_GLOBAL", &self.git)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .output()?)
    }

    /// `co init` in `folder`.
    fn init(&self, folder: &Path) -> Result<Output, Box<dyn Error>> {
        self.run(Path::new(env!("CARGO_BIN_EXE_co")), folder, &["init"])
    }
}

/// Break: write the settings with `[app]`, `[launchd]` or `[board]` of the sample, or leave a table of the sample out, and
/// the new company's program refuses to start.
#[test]
fn an_empty_folder_becomes_a_company_whose_program_serves_it() -> Outcome {
    let home = Home::with(&[
        ("user.name", "Lin"),
        ("user.email", "lin@example.com"),
        ("github.user", "lin"),
    ])?;
    let folder = home.folder("office")?;

    let made = home.init(&folder)?;

    assert!(
        made.status.success(),
        "{}",
        String::from_utf8_lossy(&made.stderr)
    );
    let settings = fs::read_to_string(folder.join("bin/co.toml"))?;
    assert!(
        settings.contains("name = \"Lin\"") && settings.contains("checkout = \"office\""),
        "{settings}"
    );
    assert!(folder.join("build/scopes.toml").is_file());
    assert!(
        !folder.join("build/company.toml").exists(),
        "the settings stand beside the program alone"
    );
    let log = home.run(Path::new("git"), &folder, &["log", "--format=%an %s"])?;
    assert_eq!(String::from_utf8(log.stdout)?, "Lin A company of its own\n");
    let tracked = home.run(Path::new("git"), &folder, &["ls-files", "bin"])?;
    assert_eq!(
        String::from_utf8(tracked.stdout)?,
        "",
        "the program and its settings are this computer's"
    );
    let served = home.run(&folder.join("bin/co"), &folder, &["hook", "settings"])?;
    assert!(
        served.status.success(),
        "{}",
        String::from_utf8_lossy(&served.stderr)
    );
    assert!(String::from_utf8(served.stdout)?.contains("$HOME/office/bin/co"));
    // The line `co init` prints for the first task, as its owner types it.
    let said = String::from_utf8(made.stdout)?;
    let line = said
        .lines()
        .find_map(|line| line.strip_prefix("bin/co "))
        .ok_or_else(|| format!("no command for the first task in {said:?}"))?
        .replace("\"<title>\"", "\"First\"")
        .replace("\"<what it is for>\"", "\"What-it-is-for\"");
    assert!(line.contains("--repo this.computer/office"), "{line}");
    let args: Vec<&str> = line.split(' ').map(|arg| arg.trim_matches('"')).collect();
    // Outside a Claude Code session the line names where to type it.
    let opened = home.run(&folder.join("bin/co"), &folder, &args)?;
    let refused = String::from_utf8(opened.stderr)?;
    assert!(
        !opened.status.success() && refused.contains("run inside a Claude Code session"),
        "{refused}"
    );
    Ok(())
}

/// Break: take a login from anywhere but git's `github.user`, and a company is made with a guessed owner.
#[test]
fn without_the_owner_s_github_login_no_company_is_made() -> Outcome {
    let home = Home::with(&[("user.name", "Lin")])?;
    let folder = home.folder("office")?;

    let refused = home.init(&folder)?;

    assert_eq!(refused.status.code(), Some(1));
    let said = String::from_utf8(refused.stderr)?;
    assert!(said.contains("git config --global github.user"), "{said}");
    assert_eq!(fs::read_dir(&folder)?.count(), 0, "nothing is written");
    Ok(())
}

/// Break: drop the check for an empty folder, and a folder's own files are committed into a company.
#[test]
fn a_folder_that_holds_files_becomes_no_company() -> Outcome {
    let home = Home::with(&[("user.name", "Lin"), ("github.user", "lin")])?;
    let folder = home.folder("office")?;
    fs::write(folder.join("notes.txt"), "mine")?;

    let refused = home.init(&folder)?;

    assert_eq!(refused.status.code(), Some(1));
    assert!(String::from_utf8(refused.stderr)?.contains("is not empty"));
    assert!(!folder.join(".git").exists());
    Ok(())
}
