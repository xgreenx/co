//! The session and review briefs, composed from the sample templates.

use std::{
    fs,
    path::Path,
};

use co_core::Build;
use co_roles::roles::{
    Catalog,
    Compose,
    Member,
    Reviewer,
    Templates,
};

use super::{
    fixture::Outcome,
    pinned::Pinned,
};

/// The task pin and the personality commit every brief here names.
const PIN: &str = "cccccccccccccccccccccccccccccccccccccccc";
/// The PR every review brief here reviews.
const PR: &str = "https://github.com/ada/company/pull/5";

/// A session brief has the role's own part and the parts every brief shares, with the member's fields filled in.
#[test]
fn a_session_brief_has_its_roles_part_and_the_shared_ones() -> Outcome {
    let company = Pinned::open()?;
    let catalog = company.catalog()?;
    let member = Member {
        task: "T-0001",
        name: "dev-api",
        manager: "local_abc",
        reports: "lead-9",
        runs: 10,
        about: None,
        pin: PIN,
    };
    let text = company
        .compose(&catalog)
        .brief(catalog.role("developer")?, &member)?;
    for line in [
        "# dev-api, Developer of T-0001",
        "Work on: see `.tasks/T-0001/intake.md`. Runs: 10.",
        "Tests first on T-0001. Every review lists the components the change touches.",
        "- Load a repository's notes before you work in its clone.",
        "- Read a skill's `SKILL.md` when a task needs it.",
    ] {
        assert!(text.contains(line), "{line}: {text}");
    }
    assert!(!text.contains('$'), "{text}");
    Ok(())
}

/// Only a role with another card is sent to the reviewer's card, by the personality commit the PR's pin names.
#[test]
fn a_review_brief_sends_another_card_to_the_reviewers() -> Outcome {
    let company = Pinned::open()?;
    let catalog = company.catalog()?;
    let reviewer = Reviewer {
        pr: PR,
        name: "review-5",
        manager: "local_abc",
        runs: 3,
        pin: PIN,
        personality: &company.commit,
    };
    let card = format!("personality/{}/agents/reviewer.md", company.commit);
    let compose = company.compose(&catalog);
    let peer = compose.review(catalog.role("reviewer")?, &reviewer)?;
    let other = compose.review(catalog.role("developer")?, &reviewer)?;
    assert!(!peer.contains(&card), "{peer}");
    assert!(other.contains(&card), "{other}");
    for text in [&peer, &other] {
        assert!(
            text.contains(&format!("# review-5 reviews {PR} as ")),
            "{text}"
        );
        assert!(
            text.contains("a line `Trigger:` and a line `Fix:`."),
            "{text}"
        );
        assert!(text.contains("as the developer position. A seat reviews in its own session: run `bin/co pr diff"));
        assert!(!text.contains("Decide the round"), "{text}");
        assert!(!text.contains('$'), "{text}");
    }
    Ok(())
}

/// In the small company of `sample` the reviewer has a row of its own, reviews, and records its verdict as a developer,
/// whose review the routes ask. Break: name the position after the reviewer's own row.
#[test]
fn the_sample_s_reviewer_records_as_a_developer() -> Outcome {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../sample");
    let catalog = Catalog::load(&Build::at(root.join("build")))?;
    let role = catalog.reviewer("reviewer")?;
    assert_eq!(
        (role.position.name.as_str(), role.position.cards.len()),
        ("Reviewer", 1)
    );
    let reviewer = Reviewer {
        pr: PR,
        name: "rev-1",
        manager: "local_abc",
        runs: 3,
        pin: PIN,
        personality: PIN,
    };
    let compose = Compose {
        root: &root,
        catalog: &catalog,
    };
    let text = compose.review(role, &reviewer)?;
    assert!(
        text.contains("**Record** your verdict as the developer."),
        "{text}"
    );
    Ok(())
}

/// A template that is missing, or has a field co does not know, fails the check by its path.
#[test]
fn the_check_names_a_template_co_cannot_fill() -> Outcome {
    let company = Pinned::open()?;
    let templates = company.root.join("build/templates");
    fs::remove_file(templates.join("card/stop.md"))?;
    fs::write(templates.join("card/take.md"), "Take $row.\n")?;
    let found = Templates::under(&company.root).check();
    assert_eq!(found.len(), 2, "{found:?}");
    assert!(
        found[0].contains("card/take.md") && found[0].contains("row"),
        "{found:?}"
    );
    assert!(found[1].contains("card/stop.md"), "{found:?}");
    Ok(())
}
