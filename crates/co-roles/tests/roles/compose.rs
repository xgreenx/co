//! Each role's agent file from the sample templates and the owner's text at the pin, and the drift between the files and what they compose.

use std::fs;

use co_fixtures::roles::ORG;
use co_roles::roles::Member;

use super::{
    fixture::Outcome,
    pinned::{
        Files,
        Pinned,
    },
};

/// The pin a brief names.
const PIN: &str = "cccccccccccccccccccccccccccccccccccccccc";

impl Pinned {
    /// Adds the process contractor's company brief, its row in `docs/org.md` and its role.
    fn contract(&self) -> Outcome {
        self.root
            .join("build/briefs/process-contractor.md")
            .write("# Process contractor\n\nFind where time goes.\n")?;
        let row = "| **Process contractor** | `process-contractor`, a company brief | manager | none | nothing |\n";
        fs::write(self.root.join("docs/org.md"), format!("{ORG}{row}"))?;
        let toml = self.root.join("build/roles.toml");
        let role = "\n[role.process-contractor]\nbrief = \"build/briefs/process-contractor.md\"\nmodel = \"opus\"\n\
                tools = [\"Read\"]\ndescription = \"Finds delays.\"\n";
        Ok(fs::write(&toml, fs::read_to_string(&toml)? + role)?)
    }
}

#[test]
fn agent_inlines_core_card_and_thinking() -> Outcome {
    let company = Pinned::open()?;
    let catalog = company.catalog()?;
    let personality = company.personality(&catalog);
    personality.sync()?;
    let text = company
        .compose(&catalog)
        .agent(catalog.role("reviewer")?, &personality)?;
    assert!(text.starts_with("---\nname: reviewer\n"), "{text}");
    for part in [
        "**LN-59** Answer first.",
        "Verify each finding.",
        "Count the plates before you cook.",
        "| A soup | 8 deep pot |",
    ] {
        assert!(text.contains(part), "{part}");
    }
    assert!(!text.contains("Tests first."));
    Ok(())
}

#[test]
fn only_a_role_with_a_layer_carries_its_bullet_after_the_hierarchy() -> Outcome {
    let company = Pinned::open()?;
    company.edit_roles(
        "description = \"Reviews PRs.\"\n",
        "description = \"Reviews PRs.\"\nlayer = \"**Your layer** (D-1). Hand work down.\"\n",
    )?;
    let catalog = company.catalog()?;
    let personality = company.personality(&catalog);
    personality.sync()?;
    let compose = company.compose(&catalog);
    let reviewer = compose.agent(catalog.role("reviewer")?, &personality)?;
    let developer = compose.agent(catalog.role("developer")?, &personality)?;
    assert!(reviewer.contains(
        "when unsure.\n- **Your layer** (D-1). Hand work down.\n\n> Write short."
    ));
    assert!(developer.contains("when unsure.\n\n> Write short."));
    assert!(!developer.contains("Your layer"));
    Ok(())
}

#[test]
fn drift_names_edited_and_orphaned_agents() -> Outcome {
    let company = Pinned::open()?;
    let catalog = company.catalog()?;
    let personality = company.personality(&catalog);
    personality.sync()?;
    company.compose(&catalog).write(&personality)?;
    assert_eq!(
        company.compose(&catalog).drift(&personality)?,
        Vec::<String>::new()
    );
    let developer = company.root.join(".claude/agents/developer.md");
    fs::write(&developer, fs::read_to_string(&developer)? + "\nedited\n")?;
    company.roles(false)?;
    let org = ORG.replace(", and `reviewer` when reading a colleague's", "");
    fs::write(company.root.join("docs/org.md"), org)?;
    let catalog = company.catalog()?;
    assert_eq!(
        company.compose(&catalog).drift(&personality)?,
        [
            ".claude/agents/developer.md differs from the composed text",
            ".claude/agents/reviewer.md was generated for a role build/roles.toml no longer has",
        ]
    );
    Ok(())
}

#[test]
fn a_read_row_naming_a_missing_file_fails() -> Outcome {
    let company = Pinned::open()?;
    company.edit_roles("roles/HABITS.md", "roles/GONE.md")?;
    let catalog = company.catalog()?;
    let personality = company.personality(&catalog);
    personality.sync()?;
    let refused = company
        .compose(&catalog)
        .agent(catalog.role("reviewer")?, &personality);
    let refused = refused.err().map(|e| e.to_string()).unwrap_or_default();
    assert!(refused.contains("roles/GONE.md"), "{refused}");
    Ok(())
}

#[test]
fn a_role_with_its_own_text_carries_it_in_place_of_core_and_card() -> Outcome {
    let company = Pinned::open()?;
    company.edit_roles(
        "description = \"Reviews PRs.\"\n",
        "description = \"Reviews PRs.\"\ntext = \"build/roles/reviewer.md\"\n",
    )?;
    let catalog = company.catalog()?;
    let personality = company.personality(&catalog);
    personality.sync()?;
    let compose = company.compose(&catalog);
    let refused = compose.agent(catalog.role("reviewer")?, &personality);
    let refused = refused.err().map(|e| e.to_string()).unwrap_or_default();
    assert!(
        refused.contains("its text build/roles/reviewer.md is missing"),
        "{refused}"
    );
    company
        .root
        .join("build/roles/reviewer.md")
        .write("You taste each dish.\n")?;
    let reviewer = compose.agent(catalog.role("reviewer")?, &personality)?;
    let own = "<!-- build/roles/reviewer.md, verbatim -->\n\nYou taste each dish.\n";
    assert!(reviewer.contains(own), "{reviewer}");
    assert!(reviewer.contains("| roles/HABITS.md"), "{reviewer}");
    assert!(
        reviewer.contains("Count the plates before you cook."),
        "{reviewer}"
    );
    for owned in ["**LN-59** Answer first.", "Verify each finding."] {
        assert!(!reviewer.contains(owned), "{owned}");
    }
    let developer = compose.agent(catalog.role("developer")?, &personality)?;
    assert!(developer.contains("**LN-59** Answer first."), "{developer}");
    Ok(())
}

#[test]
fn a_role_with_a_company_brief_carries_the_brief_and_none_of_the_owners_text() -> Outcome
{
    let company = Pinned::open()?;
    company.contract()?;
    let catalog = company.catalog()?;
    let personality = company.personality(&catalog);
    personality.sync()?;
    let compose = company.compose(&catalog);
    let role = catalog.role("process-contractor")?;
    let text = compose.agent(role, &personality)?;
    assert!(
        text.starts_with("---\nname: process-contractor\n"),
        "{text}"
    );
    let brief = "<!-- build/briefs/process-contractor.md, verbatim -->\n\n# Process contractor\n\nFind where time goes.\n";
    assert!(text.contains(brief), "{text}");
    let you =
        "You are the **Process contractor** of the company, and not a copy of the owner.";
    assert!(text.contains(you), "{text}");
    for owned in [
        "**LN-59** Answer first.",
        "Count the plates before you cook.",
        "| A soup | 8 deep pot |",
        "the owner's copy",
        "agents/CORE.md",
        "roles/THINKING.md",
        "Hierarchy",
    ] {
        assert!(!text.contains(owned), "{owned}");
    }
    let member = Member {
        task: "T-0001",
        name: "proc",
        manager: "local_abc",
        reports: "lead-9",
        runs: 10,
        about: None,
        pin: PIN,
    };
    let refused = compose
        .brief(role, &member)
        .err()
        .map(|e| e.to_string())
        .unwrap_or_default();
    let standing =
        "standing role that runs from its own brief, build/briefs/process-contractor.md";
    assert!(refused.contains(standing), "{refused}");
    Ok(())
}

/// Breaks: give the file to a role that does not name it, or leave it out of one with the owner's card or a brief; or pass over
/// one that is missing.
#[test]
fn a_role_carries_the_files_it_names() -> Outcome {
    let company = Pinned::open()?;
    company.contract()?;
    let build = company.root.join("build");
    let roles = build.join("roles.toml");
    let text = fs::read_to_string(&roles)?;
    let carries = "carries = [\"build/menu.md\"]\n";
    let text = ["reviewer", "process-contractor"]
        .iter()
        .fold(text, |text, role| {
            let head = format!("[role.{role}]\n");
            text.replace(&head, &format!("{head}{carries}"))
        });
    assert_eq!(text.matches(carries).count(), 2, "{text}");
    fs::write(&roles, text)?;
    let catalog = company.catalog()?;
    let personality = company.personality(&catalog);
    personality.sync()?;
    let compose = company.compose(&catalog);
    let prompt = |role: &str| -> Outcome<String> {
        Ok(compose.agent(catalog.role(role)?, &personality)?)
    };
    let missing = prompt("reviewer").err().map(|e| e.to_string());
    let missing = missing.unwrap_or_default();
    assert!(missing.contains("build/menu.md is missing"), "{missing}");
    build.join("menu.md").write("Plan the menu.\n")?;
    let part = "<!-- build/menu.md, verbatim -->\n\nPlan the menu.\n";
    for (role, count) in [("reviewer", 1), ("process-contractor", 1), ("developer", 0)] {
        let prompt = prompt(role)?;
        assert_eq!(prompt.matches(part).count(), count, "{role}: {prompt}");
    }
    Ok(())
}

/// Breaks: leave the shared part out of a prompt or a brief that names it, ask a company that names it nowhere for it, or
/// touch another `$` of a brief.
#[test]
fn a_prompt_carries_the_part_on_what_to_keep_where_its_text_names_it() -> Outcome {
    let company = Pinned::open()?;
    company.contract()?;
    let build = company.root.join("build");
    let template = build.join("templates/agent.md");
    fs::write(&template, fs::read_to_string(&template)? + "\n$keep\n")?;
    let catalog = company.catalog()?;
    let personality = company.personality(&catalog);
    personality.sync()?;
    let compose = company.compose(&catalog);
    let missing = compose.agent(catalog.role("reviewer")?, &personality);
    let missing = missing.err().map(|e| e.to_string()).unwrap_or_default();
    assert!(missing.contains("shared/keep.md"), "{missing}");
    let contractor = catalog.role("process-contractor")?;
    let brief = build.join("briefs/process-contractor.md");
    brief.write("Cook in kitchen $$.\n")?;
    let silent = compose.agent(contractor, &personality)?;
    assert!(silent.ends_with("Cook in kitchen $$.\n"), "{silent}");
    build
        .join("templates/shared/keep.md")
        .write("Write down what burnt.\n")?;
    let reviewer = compose.agent(catalog.role("reviewer")?, &personality)?;
    assert_eq!(
        reviewer.matches("Write down what burnt.").count(),
        1,
        "{reviewer}"
    );
    assert_eq!(compose.agent(contractor, &personality)?, silent);
    brief.write("Cook in `$KITCHEN`, not in `${{ oven }}`.\n\n$keep\n")?;
    let told = compose.agent(contractor, &personality)?;
    let brief = "Cook in `$KITCHEN`, not in `${{ oven }}`.\n\nWrite down what burnt.\n";
    assert!(told.ends_with(brief), "{told}");
    Ok(())
}
