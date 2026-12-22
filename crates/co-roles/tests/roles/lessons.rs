//! The company's role lessons in `knowledge/roles/`, their check against the catalog and the owner's rules,
//! their place in each agent file, the curation list and the digest.

use std::fs;

use co_core::company::OWNER;
use co_fixtures::github::Repo;
use co_ledger::lessons::Table;
use co_roles::knowledge::{FileText, KnowledgeError, OutsideError};
use co_roles::roles::{Bullets, FOLDER, Lessons, Misshapen, rules};
use jiff::Zoned;
use regex::Regex;
use serde::Serialize;

use super::fixture::Outcome;
use super::pinned::{Files, Pinned, approvals};

/// The PR every lesson here cites.
const LINK: &str = "https://github.com/ada/company/pull/5";

/// A lesson line led by `lead`, citing [`LINK`] on 2026-11-01.
fn cited(lead: &str, body: &str) -> String {
    format!("- **{lead}** {body} Evidence: {LINK}, 2026-11-01.")
}

/// One of the owner's rules as a rules file holds it.
#[derive(Serialize)]
struct Rule<'r> {
    id: String,
    statement: &'r str,
}

/// A company with role lessons.
struct Learned {
    company: Pinned,
}

impl Learned {
    fn open() -> Outcome<Learned> {
        Ok(Learned {
            company: Pinned::open()?,
        })
    }

    /// `knowledge/roles/<name>.md` holding `lines`.
    fn write(&self, name: &str, lines: &[String]) -> Outcome {
        let body: String = lines.iter().map(|line| format!("{line}\n")).collect();
        let path = self.company.root.join(FOLDER).join(format!("{name}.md"));
        path.write(&format!("# {name}\n\nCurated lessons.\n\n{body}"))
    }

    /// A rules file of the owner's `statements`, numbered from 1; its glob.
    fn rules(&self, statements: &[&str]) -> Outcome<Vec<String>> {
        let path = self.company.tmp().join("rules.jsonl");
        let mut lines = String::new();
        for (n, &statement) in (1..).zip(statements) {
            let id = format!("LN-{n:02}");
            lines += &(serde_json::to_string(&Rule { id, statement })? + "\n");
        }
        fs::write(&path, lines)?;
        Ok(vec![path.display().to_string()])
    }

    /// The check's problems, against the rules `globs` name.
    fn check(&self, globs: &[String]) -> Outcome<Vec<String>> {
        let owned = match globs.is_empty() {
            true => Vec::new(),
            false => rules(globs)?,
        };
        let catalog = self.company.catalog()?;
        Ok(Lessons(&self.company.root).check(&catalog, &approvals()?, &owned)?)
    }

    /// Everything under `knowledge/` committed as `message`.
    fn commit(&self, message: &str) {
        self.company.root.run(&["add", "knowledge"]);
        self.company.root.run(&["commit", "-qm", message]);
    }
}

#[test]
fn a_lesson_line_parses_and_any_other_bullet_is_refused() {
    let line = format!(
        "- **Read the consumer first.** Take the format from its parser. Evidence: {LINK}, T-0005, 2026-11-01."
    );
    let text = format!("{line}\n- a note without evidence\n");
    let bullets = Bullets::of(FileText {
        path: "knowledge/roles/all.md",
        text: &text,
    });
    let found: Vec<(&str, &str, &str)> = bullets
        .lessons
        .iter()
        .map(|l| (l.lead.as_str(), l.body.as_str(), l.source.as_str()))
        .collect();
    assert_eq!(
        found,
        [(
            "Read the consumer first.",
            "Take the format from its parser.",
            line.as_str()
        )]
    );
    let misshapen = Misshapen {
        file: "knowledge/roles/all.md".to_owned(),
        line: 2,
    };
    assert_eq!(
        misshapen.to_string(),
        "knowledge/roles/all.md:2: not a lesson: `- **Lead.** body. Evidence: <link or task id>, <YYYY-MM-DD>.`"
    );
    assert_eq!(bullets.misshapen, [misshapen]);
}

#[test]
fn a_file_that_is_not_a_role_is_refused() -> Outcome {
    let learned = Learned::open()?;
    learned.write("nobody", &[cited("Lead.", "Body.")])?;
    assert_eq!(
        learned.check(&[])?,
        ["knowledge/roles/nobody.md: not a role file; role files are `all.md` and `<role>.md` for developer, reviewer"]
    );
    Ok(())
}

/// Break: drop the refusal, and `--rules` with a mistyped glob checks the lessons against none of the owner's rules
/// and passes.
#[test]
fn a_rules_glob_matching_no_file_is_refused() -> Outcome {
    let learned = Learned::open()?;
    let glob = learned.company.tmp().join("nowhere/*.jsonl").display().to_string();
    let refused = rules(std::slice::from_ref(&glob)).err();
    assert!(
        matches!(&refused, Some(KnowledgeError::Outside(OutsideError::NoRules(named))) if *named == glob),
        "{refused:?}"
    );
    Ok(())
}

#[test]
fn a_role_past_its_word_budget_is_refused() -> Outcome {
    let learned = Learned::open()?;
    learned.write("all", &[cited("Shared.", &"word ".repeat(700))])?;
    learned.write("developer", &[cited("Own.", &"word ".repeat(798))])?;
    assert_eq!(
        learned.check(&[])?,
        ["knowledge/roles/developer.md with all.md: 1508 words, over 1500; merge or retire before adding"]
    );
    Ok(())
}

#[test]
fn a_duplicate_within_a_file_or_against_all_md_is_refused() -> Outcome {
    let learned = Learned::open()?;
    learned.write(
        "all",
        &[cited(
            "Fetch every link before posting it.",
            "A cited review id was never looked up.",
        )],
    )?;
    learned.write(
        "developer",
        &[
            cited(
                "Before posting, fetch every link.",
                "A cited review id was never looked up at all.",
            ),
            cited(
                "Size hook output.",
                "Claude Code injects at most ten kilobytes of hook output.",
            ),
        ],
    )?;
    assert_eq!(
        learned.check(&[])?,
        ["knowledge/roles/developer.md:5: duplicates knowledge/roles/all.md:5"]
    );
    Ok(())
}

#[test]
fn a_credential_is_refused() -> Outcome {
    let learned = Learned::open()?;
    learned.write(
        "developer",
        &[cited("Use the token.", &format!("ghp_{} works.", "a".repeat(36)))],
    )?;
    assert_eq!(
        learned.check(&[])?,
        ["knowledge/roles/developer.md: holds a credential (ghp_aa…)"]
    );
    Ok(())
}

#[test]
fn a_lesson_restating_the_owners_rule_is_refused() -> Outcome {
    let learned = Learned::open()?;
    let rule = "Squash every feature branch into one signed commit before merging it into main.";
    let globs = learned.rules(&[rule])?;
    let restated = "Squash every feature branch into one signed commit before merging into main.";
    learned.write("developer", &[cited("Squash first.", restated)])?;
    assert_eq!(
        learned.check(&globs)?,
        [format!("knowledge/roles/developer.md:5: restates rule LN-01: {rule}")]
    );
    Ok(())
}

#[test]
fn a_lesson_contradicting_the_owners_rule_is_refused() -> Outcome {
    let learned = Learned::open()?;
    let rule = "Squash every feature branch into one signed commit before merging it into main.";
    let globs = learned.rules(&[rule])?;
    let contrary = "Never squash feature branches; merge them into main as they are.";
    learned.write("developer", &[cited("Keep history.", contrary)])?;
    let found = learned.check(&globs)?;
    assert_eq!(
        found,
        [format!(
            "knowledge/roles/developer.md:5: contradicts rule LN-01: {rule}"
        )]
    );
    Ok(())
}

#[test]
fn lessons_load_after_the_owners_text_framed_below_it() -> Outcome {
    let learned = Learned::open()?;
    learned.write("all", &[cited("Fetch every link.", "Look each up before posting.")])?;
    learned.write(
        "developer",
        &[cited("Size hook output.", "Claude Code injects at most 10 KB.")],
    )?;
    let company = &learned.company;
    let catalog = company.catalog()?;
    let personality = company.personality(&catalog);
    personality.sync()?;
    let compose = company.compose(&catalog);
    let developer = compose.agent(catalog.role("developer")?, &personality)?;
    let reviewer = compose.agent(catalog.role("reviewer")?, &personality)?;
    let owned = developer
        .find("Count the plates before you cook.")
        .ok_or("no text of the owner")?;
    let lessons = developer.find("## Company lessons").ok_or("no lessons")?;
    assert!(owned < lessons);
    let rank = format!("They rank last: below the gate, your brief and {OWNER}'s text above.");
    assert!(developer.contains(&rank));
    assert!(developer.contains("### Every role\n\n- **Fetch every link.**"));
    assert!(developer.contains("### Developer\n\n- **Size hook output.**"));
    assert!(reviewer.contains("**Fetch every link.**"));
    assert!(!reviewer.contains("Size hook output"));
    Ok(())
}

#[test]
fn no_lessons_no_section() -> Outcome {
    let company = Pinned::open()?;
    let catalog = company.catalog()?;
    let personality = company.personality(&catalog);
    personality.sync()?;
    let developer = company
        .compose(&catalog)
        .agent(catalog.role("developer")?, &personality)?;
    assert!(!developer.contains("## Company lessons"));
    Ok(())
}

#[test]
fn each_new_lesson_lists_its_duplicates_and_nearest_rules_and_skips_none_and_judged_rows() -> Outcome {
    let learned = Learned::open()?;
    learned.write(
        "all",
        &[cited(
            "Fetch every link before posting it.",
            "A cited review id was never looked up.",
        )],
    )?;
    let rows = format!(
        "| role | member | trigger | lesson | evidence | date | curator |\n|---|---|---|---|---|---|---|\n\
         | reviewer | peer | | none | | 2026-11-01 | |\n\
         | developer | dev | posted a bad link | Fetch every link before posting it: a cited review id was never looked \
         up. | {LINK} | 2026-11-01 | |\n\
         | developer | dev | old | Already judged. | x | 2026-10-01 | accepted |\n"
    );
    let rows = Table::from(rows.as_str());
    let rule = "Open each link in a review comment before posting the comment to the pull request.";
    let owned = rules(&learned.rules(&[rule])?)?;
    let catalog = learned.company.catalog()?;
    let text = Lessons(&learned.company.root).candidates(&catalog, rows.lessons(), &owned)?;
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(
        lines[..2],
        [
            "2 developer dev: Fetch every link before posting it: a cited review id was never looked up.",
            "  duplicates knowledge/roles/all.md:5 (1.00): Fetch every link before posting it.",
        ]
    );
    let near = Regex::new(&format!(r"^  rule LN-01 \(0\.\d\d\): {}$", regex::escape(rule)))?;
    assert!(near.is_match(lines[2]), "{}", lines[2]);
    assert!(!text.contains("none"));
    assert!(!text.contains("Already judged"));
    Ok(())
}

#[test]
fn the_digest_lists_added_and_retired_lessons_by_role() -> Outcome {
    let learned = Learned::open()?;
    learned.write("developer", &[cited("Old way.", "Do it the old way.")])?;
    learned.commit("Seed lessons");
    learned.write("developer", &[cited("New way.", "Do it the new way.")])?;
    learned.commit("Curate T-0007");
    let lessons = Lessons(&learned.company.root);
    let digest = lessons.digest("2000-01-01")?;
    let lines: Vec<&str> = digest.lines().collect();
    assert_eq!(lines.first(), Some(&"Lessons since 2000-01-01"));
    let changes: Vec<[&str; 2]> = lines
        .iter()
        .filter(|line| line.starts_with("  "))
        .map(|line| line.splitn(6, ' ').collect::<Vec<_>>())
        .filter_map(|parts| Some([*parts.get(2)?, *parts.get(5)?]))
        .collect();
    assert_eq!(
        changes,
        [
            ["+", "Old way. Do it the old way.  (Seed lessons)"],
            ["+", "New way. Do it the new way.  (Curate T-0007)"],
            ["-", "Old way. Do it the old way.  (Curate T-0007)"],
        ]
    );
    let tomorrow = Zoned::now().date().tomorrow()?.to_string();
    assert_eq!(
        lessons.digest(&tomorrow)?,
        format!("No lesson changed since {tomorrow}.\n")
    );
    Ok(())
}
