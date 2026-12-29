//! `co init`: a company made of an empty folder.

use std::{
    env,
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

use co_core::{
    Home as UserHome,
    company::Settings,
};
use co_fixtures::Program as _;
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
            // Left by a session that is no longer above the command.
            .env("CLAUDE_CODE_SESSION_ID", "0198c0de-0000-7000-8000-000000000000")
            // The build folder may lie in a repository of its own.
            .env("GIT_CEILING_DIRECTORIES", self.home.path().canonicalize()?)
            .output()?)
    }

    /// The git repository `name` below it, with one commit on `branch`.
    fn project(&self, name: &str, branch: &str) -> Result<PathBuf, Box<dyn Error>> {
        let folder = self.folder(name)?;
        let git = |args: &[&str]| self.run(Path::new("git"), &folder, args)?.said();
        git(&["init", "-q", "-b", branch])?;
        git(&["commit", "-q", "--allow-empty", "-m", "Begin"])?;
        Ok(folder)
    }

    /// `co args` in `folder`, where `gh` is the shell script `gh`.
    fn co_by(
        &self,
        gh: &str,
        folder: &Path,
        args: &[&str],
    ) -> Result<Output, Box<dyn Error>> {
        let tools = self.home.path().canonicalize()?.join("tools");
        fs::create_dir_all(&tools)?;
        tools.join("gh").stand_in(&format!("#!/bin/sh\n{gh}\n"))?;
        let path = format!("PATH={}:{}", tools.display(), env::var("PATH")?);
        let words = [&path, env!("CARGO_BIN_EXE_co")];
        let words: Vec<&str> = words.into_iter().chain(args.iter().copied()).collect();
        self.run(Path::new("/usr/bin/env"), folder, &words)
    }

    /// The same, a clone of `origin`.
    fn cloned(&self, name: &str, origin: &str) -> Result<PathBuf, Box<dyn Error>> {
        let folder = self.project(name, "main")?;
        let args = ["remote", "add", "origin", origin];
        self.run(Path::new("git"), &folder, &args)?.said()?;
        Ok(folder)
    }

    /// `co args` in `folder`.
    fn co(&self, folder: &Path, args: &[&str]) -> Result<Output, Box<dyn Error>> {
        self.run(Path::new(env!("CARGO_BIN_EXE_co")), folder, args)
    }

    /// `co init` in `folder`.
    fn init(&self, folder: &Path) -> Result<Output, Box<dyn Error>> {
        self.co(folder, &["init"])
    }
}

/// How a command ended.
trait Ended {
    /// What it printed, once it exited 0.
    fn said(self) -> Result<String, Box<dyn Error>>;
    /// Why it was refused.
    fn refused(self) -> Result<String, Box<dyn Error>>;
}

impl Ended for Output {
    fn said(self) -> Result<String, Box<dyn Error>> {
        match self.status.success() {
            true => Ok(String::from_utf8(self.stdout)?),
            false => Err(String::from_utf8(self.stderr)?.into()),
        }
    }

    fn refused(self) -> Result<String, Box<dyn Error>> {
        match self.status.code() {
            Some(1) => Ok(String::from_utf8(self.stderr)?),
            code => Err(format!("it ended with {code:?}").into()),
        }
    }
}

/// Git's hook runs this after each merge. Breaks: have the sample's `.gitignore` miss a file that an update leaves in `bin`; or ask
/// GitHub, for whom nobody is signed in here.
#[test]
fn an_update_of_a_made_company_keeps_its_program_and_leaves_nothing_to_commit() -> Outcome
{
    let home = Home::with(&[("user.name", "Lin"), ("user.email", "lin@example.com")])?;
    let folder = home.folder("office")?;
    home.init(&folder)?.said()?;
    let program = folder.join("bin/co-current");
    let laid = fs::read(&program)?;

    let said = home
        .run(&folder.join("bin/co"), &folder, &["update", "--keep"])?
        .said()?;

    assert!(said.contains("the version stays"), "{said}");
    assert!(program.is_symlink(), "{said}");
    assert_eq!(fs::read(&program)?, laid);
    let status = home.run(Path::new("git"), &folder, &["status", "--porcelain"])?;
    assert_eq!(status.said()?, "");
    Ok(())
}

/// Breaks: leave the line `sample = true` in the settings, or the sample's `bin/co` without its mode, and the new company's
/// program refuses to start; or put a line in with its key, and the comment above it is gone.
#[test]
fn an_empty_folder_becomes_a_company_whose_program_serves_it() -> Outcome {
    let home = Home::with(&[("user.name", "Lin"), ("user.email", "lin@example.com")])?;
    let folder = home.folder("office")?;
    // co reads `~/` as the home the user database records, which holds the test's home.
    let user = UserHome::of_user()?.path().canonicalize()?;
    let checkout = folder.strip_prefix(user)?.to_string_lossy().into_owned();

    let made = home.init(&folder)?;

    assert!(
        made.status.success(),
        "{}",
        String::from_utf8_lossy(&made.stderr)
    );
    let settings = fs::read_to_string(folder.join("build/company.toml"))?;
    for line in [
        "name = \"Lin\"".to_owned(),
        "email = \"lin@example.com\"".to_owned(),
        format!("checkout = \"{checkout}\""),
        format!("work = \"{checkout}-work\""),
        "# What co calls you.\nname =".to_owned(),
        "# Under your home folder:".to_owned(),
    ] {
        assert!(settings.contains(&line), "{line} in {settings}");
    }
    assert!(
        ["sample = true", "repository =", "\nlogin ="]
            .iter()
            .all(|key| !settings.contains(key)),
        "the company stands on this computer alone, and its owner has no account: {settings}"
    );
    let sandbox = fs::read_to_string(folder.join("build/slack/sandbox"))?;
    let table = format!("\"/{checkout}/build/routing.toml\"");
    assert!(sandbox.contains(&table), "{table} in {sandbox}");
    assert!(folder.join("agents/CORE.md").is_file());
    assert!(folder.join(".claude/settings.json").is_file());
    let log = home.run(Path::new("git"), &folder, &["log", "--format=%an %s%n%b"])?;
    let laid = concat!("Laid by co ", env!("CARGO_PKG_VERSION"), " (dev).");
    let log = String::from_utf8(log.stdout)?;
    assert_eq!(log.trim_end(), format!("Lin A company of its own\n{laid}"));
    let tracked = home.run(Path::new("git"), &folder, &["ls-files", "bin"])?;
    let tracked = String::from_utf8(tracked.stdout)?;
    assert!(
        tracked.contains("bin/co\n") && !tracked.contains("co-current"),
        "the program and its link are this computer's: {tracked}"
    );
    let served = home.run(&folder.join("bin/co"), &folder, &["hook", "settings"])?;
    assert!(
        served.status.success(),
        "{}",
        String::from_utf8_lossy(&served.stderr)
    );
    assert!(
        String::from_utf8(served.stdout)?.contains(&format!("$HOME/{checkout}/bin/co"))
    );
    let said = String::from_utf8(made.stdout)?;
    assert!(said.contains("T-0001 is its first task"), "{said}");
    let intake = fs::read_to_string(folder.join(".tasks/T-0001/intake.md"))?;
    assert!(
        intake.contains("- **Goal**: A reviewed change is on the main branch.\n")
            && intake.contains("this.computer/office"),
        "{intake}"
    );
    let events = fs::read_to_string(folder.join(".tasks/T-0001/events.jsonl"))?;
    assert!(
        !events.contains("\"assigned\""),
        "nobody manages it: {events}"
    );
    let plan = fs::read_to_string(folder.join(".tasks/T-0001/plan.md"))?;
    let row = "| First: A reviewed change is on the main branch. | free (developer) |  | none |  |  | 1 | open |";
    assert!(plan.lines().any(|line| line == row), "{plan}");
    Ok(())
}

/// Break: leave out a placeholder of the sample, or carry the program's own fixtures, and the company names a stranger's
/// account or none at all.
#[test]
fn a_new_company_names_its_owner_and_no_other_account() -> Outcome {
    let home = Home::with(&[("user.name", "Lin"), ("user.email", "lin@example.com")])?;
    let folder = home.folder("office")?;

    let made = home.init(&folder)?;

    assert!(
        made.status.success(),
        "{}",
        String::from_utf8_lossy(&made.stderr)
    );
    let listed = home.run(Path::new("git"), &folder, &["ls-files", "-z"])?;
    let files = String::from_utf8(listed.stdout)?;
    let mut read = 0;
    for file in files.split('\0').filter(|file| !file.is_empty()) {
        let text = fs::read_to_string(folder.join(file))?;
        for word in ["ada/", "acme/", "acme-labs/", "your-login", "your-company"] {
            assert!(!text.contains(word), "{file} holds {word}");
        }
        read += 1;
    }
    assert!(read > 10, "the sample's files are written: {files}");
    let words = fs::read_to_string(folder.join("build/company.words"))?;
    assert!(words.lines().any(|line| line == "office"), "{words}");
    Ok(())
}

/// Break: leave the address to git's commit, and it fails in a folder full of files that the next `co init` refuses.
#[test]
fn where_git_knows_no_address_no_company_is_made() -> Outcome {
    let home = Home::with(&[("user.name", "Lin"), ("user.useConfigOnly", "true")])?;
    let folder = home.folder("office")?;

    let refused = home.init(&folder)?;

    assert_eq!(refused.status.code(), Some(1));
    let said = String::from_utf8(refused.stderr)?;
    assert!(said.contains("git config --global user.email"), "{said}");
    assert_eq!(fs::read_dir(&folder)?.count(), 0, "nothing is written");
    Ok(())
}

/// Break: leave out the check, or ask after the folder is written, and an old git leaves a company without its first task.
#[test]
fn an_old_git_makes_no_company() -> Outcome {
    let home = Home::with(&[("user.name", "Lin"), ("user.email", "lin@example.com")])?;
    let folder = home.folder("office")?;
    let bin = home.folder("bin")?;
    bin.join("git")
        .script("#!/bin/sh\necho 'git version 2.39.5 (Apple Git-154)'\n")?;
    let path = format!("PATH={}:/usr/bin:/bin", bin.display());
    let co = env!("CARGO_BIN_EXE_co");

    let refused = home.run(Path::new("/usr/bin/env"), &folder, &[&path, co, "init"])?;

    let said = refused.refused()?;
    assert!(
        said.starts_with("co: git 2.39 is too old, co needs 2.42 or later: "),
        "{said}"
    );
    assert_eq!(said.lines().count(), 1, "{said}");
    assert_eq!(fs::read_dir(&folder)?.count(), 0, "nothing is written");
    Ok(())
}

/// A new git stands on PATH, and Apple's is old. Breaks: ask the git of PATH alone, or ask Apple's after the folder is
/// written, and each run of a commit in the company ends with git's usage.
#[cfg(target_os = "macos")]
#[test]
fn an_old_git_of_apple_s_makes_no_company() -> Outcome {
    let home = Home::with(&[("user.name", "Lin"), ("user.email", "lin@example.com")])?;
    let folder = home.folder("office")?;
    let bin = home.folder("bin")?;
    bin.join("git")
        .script("#!/bin/sh\necho 'git version 2.52.0'\n")?;
    // Apple's stub at /usr/bin/git starts the git of the tools that this variable names, and asks them for their xcrun.
    let developer = home.folder("tools")?;
    let tools = developer.join("usr/bin");
    fs::create_dir_all(&tools)?;
    for tool in ["git", "xcrun"] {
        tools
            .join(tool)
            .script("#!/bin/sh\necho 'git version 2.39.5 (Apple Git-154)'\n")?;
    }
    let developer = format!("DEVELOPER_DIR={}", developer.display());
    let path = format!("PATH={}:/usr/bin:/bin", bin.display());
    let co = env!("CARGO_BIN_EXE_co");
    let words = [developer.as_str(), &path, co, "init"];

    let refused = home.run(Path::new("/usr/bin/env"), &folder, &words)?;

    let said = refused.refused()?;
    assert!(
        said.starts_with("co: Apple's git 2.39 is too old, co needs 2.42 or later"),
        "{said}"
    );
    assert_eq!(said.lines().count(), 1, "{said}");
    assert_eq!(fs::read_dir(&folder)?.count(), 0, "nothing is written");
    Ok(())
}

/// Break: drop the check for an empty folder, and a folder's own files are committed into a company.
#[test]
fn a_folder_that_holds_files_becomes_no_company() -> Outcome {
    let home = Home::with(&[("user.name", "Lin")])?;
    let folder = home.folder("office")?;
    fs::write(folder.join("notes.txt"), "mine")?;

    let refused = home.init(&folder)?;

    assert_eq!(refused.status.code(), Some(1));
    assert!(String::from_utf8(refused.stderr)?.contains("is not empty"));
    assert!(!folder.join(".git").exists());
    Ok(())
}

/// Two projects, the first with the branch `master`, stand in the settings of a new company and in its first task, and a
/// third joins later. Breaks: name each project's branch `main`; leave a project's folder out of the first task; or take a
/// folder of a name that the settings hold already.
#[test]
fn a_company_works_on_projects_of_this_computer() -> Outcome {
    let home = Home::with(&[("user.name", "Lin"), ("user.email", "lin@example.com")])?;
    let shop = home.project("shop", "master")?;
    home.project("my site", "main")?;
    home.project("later", "trunk")?;
    let folder = home.folder("office")?;

    let made = home.co(
        &folder,
        &["init", "--project", "../shop", "--project", "../my site"],
    )?;

    let said = made.said()?;
    assert!(
        said.contains(&format!(
            "this.computer/shop is {}: its reviewed changes go into `master`.",
            shop.display()
        )),
        "{said}"
    );
    let company = folder.join("build/company.toml");
    let named = |name: &str| -> Result<Option<(String, String)>, Box<dyn Error>> {
        let settings = Settings::read(&company, &fs::read_to_string(&company)?)?;
        let place = settings
            .places
            .iter()
            .find(|place| place.repo.as_str() == name);
        Ok(place.map(|place| (place.checkout.clone(), place.main.clone())))
    };
    let below = |name: &str| -> Result<String, Box<dyn Error>> {
        let user = UserHome::of_user()?.path().canonicalize()?;
        let project = home.home.path().canonicalize()?.join(name);
        Ok(project.strip_prefix(user)?.to_string_lossy().into_owned())
    };
    assert_eq!(
        named("this.computer/shop")?,
        Some((below("shop")?, "master".to_owned()))
    );
    assert_eq!(
        named("this.computer/my-site")?,
        Some((below("my site")?, "main".to_owned()))
    );
    let intake = fs::read_to_string(folder.join(".tasks/T-0001/intake.md"))?;
    for repository in ["office", "shop", "my-site"] {
        let repository = format!("this.computer/{repository}");
        assert!(intake.contains(&repository), "{repository} in {intake}");
    }
    let status = home.run(Path::new("git"), &shop, &["status", "--porcelain"])?;
    assert_eq!(status.said()?, "", "the project gets no file");

    let joined = home.co(&folder, &["init", "--project", "../later"])?;
    assert!(joined.said()?.contains("commit it"));
    assert_eq!(
        named("this.computer/later")?,
        Some((below("later")?, "trunk".to_owned()))
    );
    let before = fs::read_to_string(&company)?;
    let again = home.co(&folder, &["init", "--project", "../later"])?;
    assert!(again.refused()?.contains("names this.computer/later twice"));
    assert_eq!(fs::read_to_string(&company)?, before);
    Ok(())
}

/// Breaks: take a folder without a commit for a project; take the commit of a checkout without a branch for one; or make
/// the company in the project's own folder.
#[test]
fn what_is_no_project_beside_the_company_makes_none() -> Outcome {
    let home = Home::with(&[("user.name", "Lin"), ("user.email", "lin@example.com")])?;
    let folder = home.folder("office")?;
    let plain = home.folder("plain")?;
    let bare = home.folder("bare")?;
    home.run(Path::new("git"), &bare, &["init", "-q"])?.said()?;
    let shop = home.project("shop", "main")?;
    let inside = shop.join("office");
    fs::create_dir(&inside)?;
    let part = shop.join("part");
    fs::create_dir(&part)?;
    let loose = home.project("loose", "main")?;
    home.run(Path::new("git"), &loose, &["checkout", "-q", "--detach"])?
        .said()?;
    let named = |project: &Path| project.to_string_lossy().into_owned();

    for (company, project, why) in [
        (&folder, named(&plain), "is no git repository with a commit"),
        (&folder, named(&bare), "is no git repository with a commit"),
        (&folder, named(&loose), "stands on no branch"),
        (&folder, named(&part), "is a folder of the repository"),
        (&folder, named(&folder.join("none")), "is unknown"),
        (
            &folder,
            "/".to_owned(),
            "is no git repository with a commit",
        ),
        (&inside, named(&shop), "lie in one another"),
    ] {
        let refused = home
            .co(company, &["init", "--project", &project])?
            .refused()?;
        assert!(refused.contains(why), "{project}: {refused}");
        assert_eq!(fs::read_dir(company)?.count(), 0, "nothing is written");
    }
    let refused = home.init(&shop)?.refused()?;
    let command = format!("`co init --project {}`", shop.display());
    assert!(refused.contains(&command), "{refused}");
    Ok(())
}

/// A `gh` that is signed in as `ada-lin`, for the one call that asks it.
const SIGNED_IN: &str = "[ \"$*\" = 'api user --jq .login' ] && echo ada-lin";

/// A clone of GitHub is worked on there: its name is in the first task, the settings get no row for it, and the owner's
/// account is the one that `gh` is signed in with. A second one joins without a change of the settings. Once its remote is
/// renamed, by the command that co names, the first is a project of this computer. One company goes through it all, since
/// macOS looks for seconds at each copy of the program. Breaks: take each project for one of this computer; ask one of GitHub
/// for a branch; leave the account out; write the settings anew for one of GitHub; or look at each remote of a clone.
#[test]
fn a_clone_of_github_is_a_project_there_until_its_remote_is_renamed() -> Outcome {
    let home = Home::with(&[("user.name", "Lin"), ("user.email", "lin@example.com")])?;
    let git =
        |folder: &Path, args: &[&str]| home.run(Path::new("git"), folder, args)?.said();
    let shop = home.cloned("shop", "git@github.com:Ada/Shop.git")?;
    git(&shop, &["checkout", "-q", "--detach"])?;
    home.cloned("till", "https://github.com/ada/till")?;
    let folder = home.folder("office")?;
    let company = folder.join("build/company.toml");
    let args = ["init", "--project", "../shop"];

    let made = home.co_by(SIGNED_IN, &folder, &args)?.said()?;

    let there = "ada/shop is on GitHub: its changes are pull requests there.";
    assert!(made.contains(there), "{made}");
    assert!(!made.contains("does not know your account"), "{made}");
    let before = fs::read_to_string(&company)?;
    let settings = Settings::read(&company, &before)?;
    let places = settings.places.iter().map(|place| place.repo.as_str());
    assert_eq!(places.collect::<Vec<_>>(), ["this.computer/office"]);
    assert_eq!(settings.owner_login.as_deref(), Some("ada-lin"));
    let intake = fs::read_to_string(folder.join(".tasks/T-0001/intake.md"))?;
    assert!(intake.contains("ada/shop"), "{intake}");

    let joined = home
        .co(&folder, &["init", "--project", "../till"])?
        .said()?;

    let next = "`bin/co task repos <task> add ada/till`.\n";
    assert!(joined.ends_with(next), "{joined}");
    assert!(!joined.contains("commit it"), "{joined}");
    assert!(!joined.contains("does not know your account"), "{joined}");
    assert_eq!(fs::read_to_string(&company)?, before);

    let rename = ["remote", "rename", "origin", "upstream"];
    let named = format!("`git -C {} {}`", shop.display(), rename.join(" "));
    assert!(made.contains(&named), "{made}");
    git(&shop, &rename)?;
    git(&shop, &["checkout", "-q", "main"])?;

    let here = home.co(&folder, &args)?.said()?;

    assert!(
        here.contains("this.computer/shop is ") && here.contains("commit it"),
        "{here}"
    );
    assert!(!here.contains("pushed"), "it has no origin: {here}");
    let row = "[[repository]]\nname = \"this.computer/shop\"\n";
    let settings = fs::read_to_string(&company)?;
    assert!(settings.contains(row), "{settings}");
    Ok(())
}

/// Breaks: say nothing of the push to another host; print the address of that origin, which holds a credential here; go on
/// without a word where `gh` names no account, in a new company or in one that stands; or take what `gh` printed as it failed.
#[test]
fn a_company_hears_of_the_push_and_of_the_login_that_are_left_to_its_owner() -> Outcome {
    let home = Home::with(&[("user.name", "Lin"), ("user.email", "lin@example.com")])?;
    let shop = home.cloned("shop", "https://s3same@gitlab.com/lin/shop.git")?;
    home.cloned("till", "https://github.com/ada/till")?;
    home.cloned("later", "https://github.com/ada/later")?;
    let folder = home.folder("office")?;
    let args = ["init", "--project", "../shop", "--project", "../till"];
    let login = "`login = \"<your login>\"` under `[owner]`";

    let made = home.co_by("echo nobody; exit 4", &folder, &args)?.said()?;

    let push = format!("`git -C {} push origin main`", shop.display());
    assert!(
        made.contains("this.computer/shop is ") && made.contains(&push),
        "{made}"
    );
    assert!(!made.contains("s3same"), "{made}");
    assert!(made.contains(login), "{made}");
    let settings = fs::read_to_string(folder.join("build/company.toml"))?;
    assert!(!settings.contains("\nlogin ="), "{settings}");
    let joined = home.co(&folder, &["init", "--project", "../later"])?;
    let joined = joined.said()?;
    assert!(joined.contains(login), "{joined}");
    Ok(())
}

/// A folder may be called as the sample's own, and a name may hold a quote. Breaks: read what is put in once more; or put a
/// name into the settings without its quotes.
#[test]
fn a_company_may_be_called_as_the_sample_calls_it() -> Outcome {
    let home = Home::with(&[
        ("user.name", r#""Lin \"Owner\" Ek""#),
        ("user.email", "lin@example.com"),
    ])?;
    let folder = home.folder("your-company-2")?;

    home.init(&folder)?.said()?;

    let company = folder.join("build/company.toml");
    let settings: toml::Table = fs::read_to_string(&company)?.parse()?;
    let name = settings["owner"]["name"].as_str();
    assert_eq!(name, Some(r#"Lin "Owner" Ek"#));
    let words = fs::read_to_string(folder.join("build/company.words"))?;
    assert!(
        words.lines().any(|line| line == "your-company-2"),
        "{words}"
    );
    let user = UserHome::of_user()?.path().canonicalize()?;
    let checkout = folder.strip_prefix(user)?.to_string_lossy().into_owned();
    let hooks = fs::read_to_string(folder.join(".claude/settings.json"))?;
    assert!(
        hooks.contains(&format!("$HOME/{checkout}/bin/co\\\"")),
        "{hooks}"
    );
    Ok(())
}
