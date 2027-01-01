//! The company's main branch, written into its settings where origin calls it otherwise and they say nothing of it.

use std::{
    error::Error,
    fs,
    path::Path,
};

use co_command::laid::Places;
use co_core::{
    Build,
    Env,
    GitDir,
    Replace as _,
    company::{
        Settings,
        USUAL_MAIN,
    },
};

use crate::{
    cmd::hook::shelltoml::ShellToml,
    git_in::GitIn,
};

/// The company's settings, in its checkout.
pub(crate) const OWN: &str = "build/company.toml";
/// The table of the settings that names the main branch.
const TABLE: &str = "[company]";

/// What origin answers of its branches, by `git ls-remote --symref`.
struct Origins(String);

impl Origins {
    /// The default branch.
    fn main(&self) -> Option<&str> {
        self.0
            .lines()
            .filter_map(|line| line.strip_prefix("ref: refs/heads/"))
            .find_map(|line| line.strip_suffix("\tHEAD"))
    }

    /// Whether it holds the branch `full`.
    fn holds(&self, full: &str) -> bool {
        self.0.lines().any(|line| {
            line.split_once('\t')
                .is_some_and(|(_, branch)| branch == full)
        })
    }
}

/// Names origin's default branch in the settings of the checkout at `root`, and gives it. None where a line names one
/// already, where the company has no remote, and where origin has the usual branch: co works by that one then.
pub(crate) fn named(root: &Path, env: &Env) -> Result<Option<String>, Box<dyn Error>> {
    let file = root.join(OWN);
    let text = fs::read_to_string(&file)?;
    let settings = Settings::read(&file, &text)?;
    let clone = GitDir::of(root).filter(|_| settings.remote && !settings.names_main);
    let Some(clone) = clone else {
        return Ok(None);
    };
    if clone
        .origin_main()
        .is_some_and(|main| main.name == USUAL_MAIN)
    {
        return Ok(None);
    }
    let usual = format!("refs/heads/{USUAL_MAIN}");
    let asked = ["ls-remote", "--symref", "origin", "HEAD", &usual];
    let origins = Origins(GitIn::of(root, env).git(&asked)?);
    let Some(main) = origins.main().filter(|_| !origins.holds(&usual)) else {
        return Ok(None);
    };
    let line = format!("{TABLE}\nmain = \"{main}\"");
    let text = text.replacen(TABLE, &line, 1);
    let settings = Settings::read(&file, &text)?;
    Places::of(
        &settings,
        ShellToml::folders(&Build::at(root.join("build"))).below_home(),
    )?;
    if settings.main != main {
        return Err(format!("write `main = \"{main}\"` under `{TABLE}`").into());
    }
    file.replace_with(text.as_bytes())?;
    Ok(Some(main.to_owned()))
}
