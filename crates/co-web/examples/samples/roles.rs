//! `page.roles`: how two roles of the company are set up.

use std::{
    fs,
    path::Path,
};

use co_core::{
    Build,
    Config,
    PathRule,
    StaffLimits,
    daemon::Serves as _,
};
use co_fixtures::{
    github::Repo as _,
    settings::configured,
    store,
};
use co_page::roles::{
    Commits,
    RoleSetups,
    Setups,
};
use co_store::settings::Settings;

use crate::{
    Company,
    Member,
    Outcome,
};

const ROLES: &str = include_str!("roles/roles.toml");
const ORG: &str = include_str!("roles/org.md");
const DEVELOPER: &str = include_str!("roles/developer.md");
const REVIEWER: &str = include_str!("roles/reviewer.md");
/// The checkout's files that hold the roles.
const FILES: [&str; 3] = ["build/roles.toml", "docs/org.md", ".claude/agents"];
const MEMBERS: [Member; 4] = [
    ("developer", "local_dev", "dev-1"),
    ("developer", "local_dev2", "dev-2"),
    ("developer", "local_dev3", "dev-3"),
    ("reviewer", "local_rev", "rev-1"),
];

/// The company's own checkout.
struct Checkout<'a>(&'a Path);

impl Checkout<'_> {
    fn write(&self, path: &str, text: &str) -> Outcome {
        let path = self.0.join(path);
        fs::create_dir_all(path.parent().unwrap_or(self.0))?;
        Ok(fs::write(path, text)?)
    }

    /// Commits the roles as they stand at `at` with `message`, and moves origin's `main` there; the commit.
    fn commit(&self, at: &str, message: &str) -> Outcome<String> {
        self.0.git(&[&["add"], &FILES[..]].concat())?;
        let committed = store::command(self.0)
            .envs(["GIT_AUTHOR_DATE", "GIT_COMMITTER_DATE"].map(|date| (date, at)))
            .args(["commit", "-qm", message])
            .status()?;
        if !committed.success() {
            return Err(format!("git commit: {committed}").into());
        }
        self.0
            .git(&["update-ref", "refs/remotes/origin/main", "HEAD"])?;
        Ok(self.0.git(&["rev-parse", "HEAD"])?.trim().to_owned())
    }
}

/// Every pull request takes the reviewer; what touches money or a sign-in takes the reviewer or the auditor.
fn reviewed() -> Outcome<Settings> {
    let mut config = Config::load(&Build::compiled())?;
    let routing = &mut config.routing;
    let reviewer = "reviewer".to_owned();
    routing.always = vec![vec![reviewer.clone()]];
    routing.importance.clear();
    let either = vec![reviewer, "auditor".to_owned()];
    routing.importance.insert("security".into(), vec![either]);
    routing.paths = vec![PathRule {
        repo: "acme/site".into(),
        globs: vec!["pay/**".to_owned(), "login/**".to_owned()].try_into()?,
        importance: "security".into(),
    }];
    Ok(configured(config, StaffLimits::default()))
}

/// One developer read the prompt of today, one an earlier one, and one that nobody knows.
pub(crate) fn sample() -> Outcome<Setups> {
    let company = Company::of(&MEMBERS)?;
    company.set("page.toml", "unnamed = [\"T-0008\"]\n")?;
    let home = company.home.path();
    let checkout = Checkout(home);
    checkout.write("build/roles.toml", ROLES)?;
    checkout.write("docs/org.md", ORG)?;
    checkout.write("skills/plain-words/SKILL.md", "")?;
    checkout.write(".claude/agents/reviewer.md", REVIEWER)?;
    checkout.write(
        ".claude/agents/developer.md",
        "# Developer\n\nYou build the shop.\n",
    )?;
    home.init("main");
    home.git(&[
        "remote",
        "add",
        "origin",
        "https://github.com/acme/site.git",
    ])?;
    let earlier = checkout.commit("2026-05-01T06:00:00+00:00", "Write the roles (#3)")?;
    checkout.write(".claude/agents/developer.md", DEVELOPER)?;
    let today =
        checkout.commit("2026-05-03T15:00:00+00:00", "Ask for the test first (#8)")?;
    checkout.write(
        "personality/.keep",
        &format!("{today} dev-1\n{earlier} dev-2\n{today} rev-1\n"),
    )?;
    let route = RoleSetups {
        main: home.to_owned(),
        settings: reviewed()?,
        build: company.build(),
        skills: home.join("skills"),
        staff: company.staff(),
        screens: company.screens(),
        commits: Commits::default(),
    };
    Ok(route.serve(())?)
}
