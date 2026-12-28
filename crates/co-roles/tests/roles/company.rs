//! A written company's catalog: `build/roles.toml` and `docs/org.md` in a temporary folder.

use std::{
    error::Error,
    fs,
    path::PathBuf,
};

use co_core::Build;
use co_fixtures::roles::{
    ORG,
    REVIEWER,
    ROLES,
};
use co_roles::roles::{
    Catalog,
    CatalogError,
};
use tempfile::TempDir;

use super::fixture::Outcome;

/// The process contractor's row, a position whose card is a company brief.
const CONTRACTOR: &str = "| **Process contractor** | `process-contractor`, a company brief | manager | none | nothing |\n";

/// A company folder holding a build folder and its `docs/org.md`.
struct Company {
    folder: TempDir,
}

impl Company {
    /// A company with the developer's and the reviewer's roles on [`ORG`].
    fn open() -> Outcome<Company> {
        let company = Company {
            folder: TempDir::new()?,
        };
        fs::create_dir_all(company.build())?;
        fs::create_dir_all(company.folder.path().join("docs"))?;
        company.org(ORG)?;
        company.roles(true)?;
        Ok(company)
    }

    /// Its build folder.
    fn build(&self) -> PathBuf {
        self.folder.path().join("build")
    }

    /// `docs/org.md` written as `text`.
    fn org(&self, text: &str) -> Outcome {
        Ok(fs::write(self.folder.path().join("docs/org.md"), text)?)
    }

    /// `build/roles.toml` with the developer's role, and the reviewer's when `reviewer`.
    fn roles(&self, reviewer: bool) -> Outcome {
        let text = if reviewer {
            format!("{ROLES}{REVIEWER}")
        } else {
            ROLES.to_owned()
        };
        Ok(fs::write(self.build().join("roles.toml"), text)?)
    }

    /// The process contractor's row in `docs/org.md` and its role, `entry` naming its card or brief.
    fn contract(&self, entry: &str) -> Outcome {
        fs::create_dir_all(self.build().join("briefs"))?;
        fs::write(
            self.build().join("briefs/process-contractor.md"),
            "# Process contractor\n\nFind where time goes.\n",
        )?;
        self.org(&format!("{ORG}{CONTRACTOR}"))?;
        let roles = self.build().join("roles.toml");
        let role = format!(
            "\n[role.process-contractor]\n{entry}\nmodel = \"opus\"\ntools = [\"Read\"]\ndescription = \"Finds delays.\"\n"
        );
        Ok(fs::write(
            &roles,
            format!("{}{role}", fs::read_to_string(&roles)?),
        )?)
    }

    /// Its catalog, or why it does not load.
    fn catalog(&self) -> Result<Catalog, CatalogError> {
        Catalog::load(&Build::at(self.build()))
    }
}

/// A brief role keeps its brief's path, takes the brief's name as its card and its position's name as its title.
#[test]
fn a_role_with_a_company_brief_carries_its_brief_card_and_title() -> Outcome {
    let company = Company::open()?;
    company.contract("brief = \"build/briefs/process-contractor.md\"")?;
    let catalog = company.catalog()?;
    let role = catalog.role("process-contractor")?;
    assert_eq!(
        (role.brief.as_str(), role.card.as_str(), role.title.as_str()),
        (
            "build/briefs/process-contractor.md",
            "process-contractor",
            "Process contractor"
        )
    );
    let reviewer = catalog.role("reviewer")?;
    assert_eq!(
        (reviewer.brief.as_str(), reviewer.title.as_str()),
        ("", "Reviewer")
    );
    Ok(())
}

#[test]
fn a_role_with_both_a_card_and_a_brief_or_neither_fails() -> Outcome {
    for entry in [
        "card = \"developer\"\nbrief = \"build/briefs/process-contractor.md\"",
        "",
    ] {
        let company = Company::open()?;
        company.contract(entry)?;
        let refused = company
            .catalog()
            .err()
            .map(|e| e.to_string())
            .unwrap_or_default();
        assert!(
            refused.contains(
                "a personality `card` or a company `brief`, not both or neither"
            ),
            "{entry:?}: {refused:?}"
        );
    }
    Ok(())
}

#[test]
fn a_card_in_two_org_rows_fails() -> Outcome {
    let company = Company::open()?;
    company.org(&format!(
        "{ORG}| **Peer** | `reviewer` | team lead | 8 review | verdicts |\n"
    ))?;
    let refused = company
        .catalog()
        .err()
        .map(|e| e.to_string())
        .unwrap_or_default();
    assert!(
        refused.contains("card \"reviewer\" is in 2 rows"),
        "{refused:?}"
    );
    Ok(())
}

#[test]
fn a_card_in_org_without_a_role_fails() -> Outcome {
    let company = Company::open()?;
    company.roles(false)?;
    let refused = company
        .catalog()
        .err()
        .map(|e| e.to_string())
        .unwrap_or_default();
    assert!(refused.contains("Developer: reviewer"), "{refused:?}");
    Ok(())
}

/// Breaks: take the names of today alone; or a text that is no name, which would stand in the head of the role's agent file.
#[test]
fn a_role_runs_on_any_model_that_has_a_name() -> Outcome {
    let company = Company::open()?;
    let roles = company.build().join("roles.toml");
    let text = fs::read_to_string(&roles)?;
    let named = |model: &str| -> Result<_, Box<dyn Error>> {
        let row = format!("model = {model:?}");
        fs::write(&roles, text.replacen("model = \"opus\"", &row, 1))?;
        Ok(company.catalog())
    };
    for (model, id) in [
        ("opus", None),
        ("opus[1m]", None),
        ("inherit", None),
        ("claude-opus-7", Some("claude-opus-7")),
        (
            "Acme/small_2:latest@eu.1[1m]",
            Some("Acme/small_2:latest@eu.1[1m]"),
        ),
    ] {
        let catalog = named(model)?.map_err(|e| format!("{model}: {e}"))?;
        assert_eq!(catalog.role("developer")?.model_id(), id, "{model}");
    }
    for model in [
        "",
        "-opus",
        "opus\ntools: Bash",
        "opus 5",
        "opus[2m]",
        "[1m]",
    ] {
        let refused = named(model)?.err().map(|e| e.to_string());
        let refused = refused.ok_or(model)?;
        assert!(
            refused.starts_with(&format!("role developer: {model:?} is no model's name")),
            "{refused}"
        );
    }
    Ok(())
}

/// Break: let the reader pass over a key it does not know, and a misspelt setting leaves the role at its default.
#[test]
fn a_role_with_a_key_nobody_reads_is_refused() -> Outcome {
    let company = Company::open()?;
    let roles = company.build().join("roles.toml");
    let text = fs::read_to_string(&roles)?;
    let with = |line: &str| {
        fs::write(
            &roles,
            text.replacen("model = \"opus\"", &format!("model = \"opus\"\n{line}"), 1),
        )
    };
    with(
        "effort = \"high\"\nuser_servers = true\nrecords = true\nevery = \"monday 09:30\"",
    )?;
    company.catalog()?;
    for (line, named) in [("efort = \"high\"", "efort"), ("effort = \"hgih\"", "hgih")] {
        with(line)?;
        let refused = company
            .catalog()
            .err()
            .map(|e| e.to_string())
            .unwrap_or_default();
        assert!(refused.contains(named), "{refused:?}");
    }
    Ok(())
}

/// The role a review runs by, the developer where the company has no reviewer, and a role whose position works in the
/// review step take a lens. Break: ask the review step of the first too.
#[test]
fn only_a_role_that_reviews_in_org_takes_a_lens() -> Outcome {
    let company = Company::open()?;
    company.org(&format!(
        "{ORG}| **Architect** | `architect` | team lead | 5, 8 review | designs |\n"
    ))?;
    let roles = company.build().join("roles.toml");
    let architect = REVIEWER
        .replace("reviewer", "architect")
        .replace("Reviewer", "Architect");
    fs::write(
        &roles,
        format!("{}\n{architect}", fs::read_to_string(&roles)?),
    )?;
    let catalog = Catalog::load(&Build::at(company.build()))?;
    assert_eq!(catalog.reviewer("architect")?.key, "architect");
    let refused = catalog.reviewer("developer").err().map(|e| e.to_string());
    assert_eq!(
        refused,
        Some("developer does not review a PR in docs/org.md; --lens takes reviewer, architect".to_owned())
    );
    company.org(&ORG.replace("`developer`, and `reviewer`", "`developer`, also"))?;
    company.roles(false)?;
    assert_eq!(company.catalog()?.reviewer("developer")?.key, "developer");
    Ok(())
}
