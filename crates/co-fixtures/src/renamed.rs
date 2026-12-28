//! The sample company with another name for each role and for its main branch.

use std::{
    env,
    ffi::OsStr,
    fs,
    io,
    os::unix::fs::symlink,
    path::{
        Path,
        PathBuf,
    },
    process::{
        Command,
        Output,
    },
};

use co_core::company::USUAL_MAIN;
use tempfile::TempDir;

use crate::{
    Program as _,
    github::Repo as _,
};

/// Each role's key, and what this company calls it.
pub const CALLED: [(&str, &str); 10] = [
    ("manager", "chef"),
    ("team-lead", "captain"),
    ("developer", "cook"),
    ("reviewer", "taster"),
    ("architect", "menu-maker"),
    ("security-auditor", "doorkeeper"),
    ("performance-engineer", "timekeeper"),
    ("code-owner", "cellarer"),
    ("release-operator", "waiter"),
    ("on-call", "night-watch"),
];

/// What this company calls its main branch.
pub const TRUNK: &str = "trunk";
/// The line of its settings that says so.
const NAMES_TRUNK: &str = "main = \"trunk\"\n";

/// A scope that each text is in, so that the texts of a change are read from GitHub.
const SCOPES: &str = r#"
comment = '^//'
[[scope]]
name = "text"
files = ['\.md$']
added = ['.']
"#;
/// One question for the author of a change and one for its reviewer.
const QUESTIONS: &str = r#"
author = "Show it."
reviewer = "Before your verdict."
asked_at_once = { small = 1, large = 1, lines = 100 }
closing = { name = "claim", text = "Which claim did you check?", card = "cards/developer.md:9" }
[[set]]
name = "text"
scopes = ["text"]
[[set.question]]
name = "reader"
text = "Who reads it?"
card = "cards/developer.md:4"
"#;

/// Its folder: the sample's tables, and `bin` with the settings that a program there serves.
pub struct Renamed(TempDir);

impl Renamed {
    /// The company, its roles renamed as [`CALLED`] says and its main branch as [`TRUNK`].
    pub fn open() -> io::Result<Renamed> {
        let company = Renamed(TempDir::new()?);
        let sample = Path::new(env!("CARGO_MANIFEST_DIR"));
        for tables in ["build", "docs"] {
            Self::copy(&sample.join(tables), &company.at(tables))?;
        }
        fs::create_dir(company.at("bin"))?;
        let settings = fs::read_to_string(company.at("build/company.toml"))?;
        let section = "[company]\n";
        let settings = settings.replacen(section, &format!("{section}{NAMES_TRUNK}"), 1);
        assert!(settings.contains(NAMES_TRUNK), "no {section}");
        fs::write(company.at("build/company.toml"), &settings)?;
        fs::write(
            company.at("bin/co.toml"),
            settings.replacen("sample = true\n", "", 1),
        )?;
        let mut roles = fs::read_to_string(company.at("build/roles.toml"))?;
        for (key, called) in CALLED {
            let row = format!("[role.{key}]\n");
            assert!(roles.contains(&row), "no {row}");
            roles = roles.replacen(&row, &format!("{row}called = {called:?}\n"), 1);
        }
        fs::write(company.at("build/roles.toml"), roles)?;
        Ok(company)
    }

    /// The company without a repository on GitHub: its settings name none.
    pub fn alone() -> io::Result<Renamed> {
        let company = Renamed::open()?;
        company.leaves_github()?;
        Ok(company)
    }

    /// Takes the repository on GitHub out of the settings that its program goes by.
    pub fn leaves_github(&self) -> io::Result<()> {
        let file = self.at("bin/co.toml");
        let settings = fs::read_to_string(&file)?;
        let left = |line: &&str| !line.starts_with("repository = ");
        let alone: Vec<&str> = settings.lines().filter(left).collect();
        assert_eq!(alone.len() + 1, settings.lines().count(), "{settings}");
        fs::write(&file, alone.join("\n"))
    }

    /// `name` in the company's folder.
    pub fn at(&self, name: &str) -> PathBuf {
        self.0.path().join(name)
    }

    /// The company whose program is a copy of `program`, as a checkout on [`TRUNK`]: a program finds the main checkout by the
    /// repository that its tables lie in, and a task's pin on origin's main there. It asks about each change and holds an
    /// approve until it has, so that a text which the program cannot read from GitHub stops it.
    pub fn serving(program: &Path) -> io::Result<Renamed> {
        let company = Renamed::open()?;
        for (table, text) in [("scopes.toml", SCOPES), ("questions.toml", QUESTIONS)] {
            fs::write(company.at("build").join(table), text)?;
        }
        let outside = fs::read_to_string(company.at("build/outside.toml"))?;
        let held = outside.replacen("\nmode = \"off\"\n", "\nmode = \"held\"\n", 1);
        assert_ne!(held, outside, "the sample asks nothing about calls");
        fs::write(company.at("build/outside.toml"), held)?;
        let folder = company.at(".");
        folder.init(TRUNK);
        folder.commit_all("the company");
        folder.holds_origins(TRUNK, "HEAD");
        company.at("bin/co").copy_of(program)?;
        Ok(company)
    }

    /// Has a copy of `program` serve the company, as `co update` leaves a version: under a name of its own, with its
    /// settings beside it, and `bin/co-current` a link to it. Its settings are the sample of its own version where that
    /// lies beside it, `<program>.toml`, as a version reads only the keys it knows; else the company's. That sample's main
    /// branch is `main`, so origin has one at the same commit.
    pub fn serves(&self, program: &Path) -> io::Result<()> {
        self.at("bin/co-serving").copy_of(program)?;
        let own = program.with_extension("toml");
        let settings = match fs::read_to_string(&own) {
            Ok(sample) => {
                let main = format!("refs/remotes/origin/{USUAL_MAIN}");
                self.at(".").run(&["update-ref", &main, "HEAD"]);
                sample.replacen("sample = true\n", "", 1)
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                fs::read_to_string(self.at("bin/co.toml"))?
            }
            Err(e) => return Err(e),
        };
        fs::write(self.at("bin/co-serving.toml"), settings)?;
        symlink("co-serving", self.at("bin/co-current"))
    }

    /// The version that serves tries `bin/co` as it tries the next version before it installs it: by its own trial, on a
    /// store under `home`. It is started by `lead`, a program and its arguments, where that names one.
    pub fn tried_by_serving(&self, lead: &[&str], home: &Path) -> io::Result<Output> {
        let serving = self.at("bin/co-current");
        let mut argv = lead.iter().map(OsStr::new).chain([serving.as_os_str()]);
        Command::new(argv.next().unwrap_or_default())
            .args(argv)
            .args(["update", "try", "co"])
            .current_dir(self.at("bin"))
            .env("HOME", home)
            .output()
    }

    /// Runs `tests` of the running suite, each by its whole name, as a program of this company.
    pub fn passes(&self, tests: &[&str]) -> io::Result<()> {
        let suite = self.at("bin/co");
        suite.copy_of(&env::current_exe()?)?;
        let done = Command::new(&suite).arg("--exact").args(tests).output()?;
        let said = String::from_utf8_lossy(&done.stdout);
        let passed = format!("ok. {} passed;", tests.len());
        assert!(done.status.success() && said.contains(&passed), "{said}");
        Ok(())
    }

    fn copy(from: &Path, to: &Path) -> io::Result<()> {
        fs::create_dir_all(to)?;
        for entry in fs::read_dir(from)? {
            let entry = entry?;
            let to = to.join(entry.file_name());
            match entry.file_type()?.is_dir() {
                true => Self::copy(&entry.path(), &to)?,
                false => drop(fs::copy(entry.path(), &to)?),
            }
        }
        Ok(())
    }
}
