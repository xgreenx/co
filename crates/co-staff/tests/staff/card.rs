//! Each kind of standing member's card over the sample templates against its whole text, kept in `tests/card/`.

use std::{
    error::Error,
    fs,
    os::unix::fs::symlink,
    path::PathBuf,
};

use co_core::{
    At,
    Build,
    company::OWNER,
};
use co_roles::roles::Templates;
use co_staff::card::{
    Card,
    Hears,
    Pinned,
};
use co_store::{
    Template,
    roster::Member,
};
use tempfile::TempDir;

type Outcome = Result<(), Box<dyn Error>>;

/// The main head each card pins.
const PIN: &str = "0123456789abcdef0123456789abcdef01234567";
/// The `co` each card names.
const CO: &str = "/opt/co/bin/co";
/// The persona of the members that have one.
const PERSONA: &str = "You look for the smallest experiment first.";

/// A kept card, with the owner's name filled in.
fn expected(card: &str) -> String {
    Template(card).safe_substitute(&[("owner", &*OWNER)])
}

/// A company with the sample templates, a role with a brief beside those with a card, and the developer's seat.
struct Company(TempDir);

impl Company {
    fn open() -> Result<Company, Box<dyn Error>> {
        let company = Company(TempDir::new()?);
        let build = company.0.path().join("build");
        fs::create_dir(&build)?;
        symlink(
            Build::compiled().path().join("templates"),
            build.join("templates"),
        )?;
        fs::write(
            build.join("limits.toml"),
            "[[limit]]\nmember = \"dev-2\"\nnever = \"reviews\"\nreason = \"a word\"\n",
        )?;
        fs::write(
            build.join("reviews.toml"),
            "task = \"\"\nroles = [\"developer\"]\n",
        )?;
        let briefed =
            "[role.process-contractor]\nbrief = \"build/briefs/process-contractor.md\"\n";
        fs::write(
            build.join("roles.toml"),
            format!("[role.developer]\n\n[role.on-call]\n\n{briefed}"),
        )?;
        Ok(company)
    }

    fn build(&self) -> Build {
        Build::at(self.0.path().join("build"))
    }

    /// `member`'s card, for a session that `hears` of its messages so.
    fn card(&self, member: &Member, hears: Hears) -> Result<String, Box<dyn Error>> {
        self.pinned(member, None, hears)
    }

    /// The same, with the role card's `file` where the checkout serves it.
    fn pinned(
        &self,
        member: &Member,
        file: Option<PathBuf>,
        hears: Hears,
    ) -> Result<String, Box<dyn Error>> {
        let pinned = Pinned {
            pin: PIN.to_owned(),
            file,
        };
        Ok(Card::of(member, &self.build())?.text(&pinned, CO, hears))
    }
}

/// A member hired on the fixtures' day.
fn member(
    name: &str,
    role: &str,
    persona: &str,
    harness: &str,
) -> Result<Member, Box<dyn Error>> {
    Ok(Member {
        session: format!("local_{name}"),
        name: name.to_owned(),
        role: role.to_owned(),
        hired: "2026-12-01T00:00:00+00:00".parse::<At>()?,
        persona: persona.to_owned(),
        harness: harness.to_owned(),
    })
}

/// A developer holds a review seat: it reviews in its own session with typed findings, and its persona closes the
/// card.
#[test]
fn a_developer_reviews_through_its_seat_and_reads_its_persona() -> Outcome {
    let dev = member("dev-1", "developer", PERSONA, "claude")?;
    assert_eq!(
        Company::open()?.card(&dev, Hears::Wait)?,
        expected(include_str!("../card/developer.txt"))
    );
    Ok(())
}

/// Break: leave the limit out, and the member learns of it from no card.
#[test]
fn a_member_that_takes_no_reviews_reads_that_it_fills_no_seat() -> Outcome {
    let company = Company::open()?;
    let says = "dev-2 takes no reviews (a word), so you fill no review seat";
    let card =
        |name| company.card(&member(name, "developer", "", "claude")?, Hears::Wait);
    assert!(card("dev-2")?.contains(says));
    assert!(!card("dev-1")?.contains("you fill no review seat"));
    Ok(())
}

/// A wake's loop has no wait: it ends with its turn.
#[test]
fn a_wake_ends_with_its_turn() -> Outcome {
    let dev = member("dev-1", "developer", PERSONA, "claude")?;
    assert_eq!(
        Company::open()?.card(&dev, Hears::Wake)?,
        expected(include_str!("../card/developer-wake.txt"))
    );
    Ok(())
}

/// The reviewer card reviews in the developer's seat.
#[test]
fn a_reviewer_reviews_in_the_developers_seat() -> Outcome {
    let rev = member("rev-1", "reviewer", "", "claude")?;
    assert_eq!(
        Company::open()?.card(&rev, Hears::Wait)?,
        expected(include_str!("../card/reviewer.txt"))
    );
    Ok(())
}

/// Where the mod brings the messages, a Claude member's card asks for no wait and says what starts its turn; any other
/// member's keeps it. Breaks: ask for the wait there too; or leave it out for a member of another harness.
#[test]
fn a_member_whose_mod_listens_starts_no_wait() -> Outcome {
    let company = Company::open()?;
    for role in ["developer", "process-contractor"] {
        let claude = member("dev-1", role, "", "claude")?;
        let card = company.card(&claude, Hears::Mod)?;
        assert!(!card.contains("msg wait`"), "{card}");
        assert!(
            card.contains("a message for you starts your turn"),
            "{card}"
        );
        assert!(company.card(&claude, Hears::Wait)?.contains("msg wait`"));
    }
    let kimi = member("kimi-1", "developer", PERSONA, "kimi")?;
    assert_eq!(
        company.card(&kimi, Hears::Mod)?,
        company.card(&kimi, Hears::Wait)?
    );
    Ok(())
}

/// A role with no seat types its verdict.
#[test]
fn a_role_without_a_seat_types_its_verdict() -> Outcome {
    let on_call = member("oc-1", "on-call", "", "claude")?;
    assert_eq!(
        Company::open()?.card(&on_call, Hears::Wait)?,
        expected(include_str!("../card/on-call.txt"))
    );
    Ok(())
}

/// A member in another harness reads no skills line, takes no free row and types its verdict.
#[test]
fn a_vendor_member_types_its_verdict_and_takes_no_row() -> Outcome {
    let kimi = member("kimi-1", "developer", PERSONA, "kimi")?;
    assert_eq!(
        Company::open()?.card(&kimi, Hears::Wait)?,
        expected(include_str!("../card/vendor.txt"))
    );
    Ok(())
}

/// A briefed role runs the contractor's loop, its persona as an angle on the brief.
#[test]
fn a_briefed_role_runs_the_contractors_loop_with_its_angle() -> Outcome {
    let pc = member("pc-1", "process-contractor", PERSONA, "claude")?;
    assert_eq!(
        Company::open()?.card(&pc, Hears::Wait)?,
        expected(include_str!("../card/contractor.txt"))
    );
    Ok(())
}

/// A briefed role's wake, with no persona, ends with its turn and closes on the stop step.
#[test]
fn a_briefed_roles_wake_ends_with_its_turn() -> Outcome {
    let pc = member("pc-1", "process-contractor", "", "claude")?;
    assert_eq!(
        Company::open()?.card(&pc, Hears::Wake)?,
        expected(include_str!("../card/contractor-wake.txt"))
    );
    Ok(())
}

/// Breaks: leave the shared part on reading code out of either card that names it; or ask a company for it that names it
/// nowhere.
#[test]
fn a_card_carries_the_part_on_reading_code_where_it_names_it() -> Outcome {
    let company = Company::open()?;
    let templates = company.0.path().join("build/templates");
    fs::remove_file(&templates)?;
    for folder in ["card", "shared"] {
        fs::create_dir_all(templates.join(folder))?;
    }
    let roles = ["developer", "process-contractor"];
    for file in ["card/standing.md", "card/contractor.md"] {
        fs::write(templates.join(file), "${read}2. $run\n3. $code\n")?;
    }
    fs::write(templates.join("shared/code.md"), "Read by its name.\n")?;
    for role in roles {
        let card = company.card(&member("dev-1", role, "", "claude")?, Hears::Wait)?;
        assert!(card.ends_with("3. Read by its name.\n"), "{card}");
    }
    let templates = Templates::of(&company.build());
    let lacks =
        |problems: Vec<String>| problems.iter().any(|one| one.contains("shared/code.md"));
    assert!(!lacks(templates.check()));
    fs::remove_file(company.0.path().join("build/templates/shared/code.md"))?;
    assert!(lacks(templates.check()));
    assert!(Templates::of(&Build::compiled()).check().is_empty());
    Ok(())
}

/// A checkout whose templates cannot be read still tells the member how it gets its messages.
#[test]
fn a_card_without_templates_keeps_its_loop() -> Outcome {
    let company = Company::open()?;
    fs::remove_file(company.0.path().join("build/templates"))?;
    let dev = member("dev-1", "developer", PERSONA, "claude")?;
    let card = company.card(&dev, Hears::Wait)?;
    assert!(
        card.starts_with("2. Company messages come with their text"),
        "{card}"
    );
    assert!(card.contains(&format!("`{CO} msg wait`")), "{card}");
    Ok(())
}

/// Break: name the command where the checkout serves the role card already.
#[test]
fn a_card_names_the_file_of_a_role_card_that_is_served() -> Outcome {
    let company = Company::open()?;
    let member = member("dev-1", "developer", "", "claude")?;
    let file = PathBuf::from("/company/personality/pin.agents/developer.md");
    let card = company.pinned(&member, Some(file), Hears::Wait)?;
    assert!(
        card.contains("1. Read your role card, `/company/personality/pin.agents/developer.md`, in full"),
        "{card}"
    );
    assert!(!card.contains("roles card"), "{card}");
    Ok(())
}
