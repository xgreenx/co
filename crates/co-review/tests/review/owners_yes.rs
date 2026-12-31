//! `co yes`: the owner approves a change where one member works.

use co_core::{
    ChangeId,
    ChangeName,
    PrState,
    company::OWNER_WORD,
};
use co_review::{
    company::CompanyError,
    owners_yes::OwnersYes,
};
use co_store::task::{
    ByThread,
    NoCarry,
    Tasks as _,
    Turn,
};

use crate::{
    fixture::{
        Desk,
        Outcome,
        Refused as _,
    },
    merge_local::{
        SHOP,
        Shop,
    },
};

impl Shop {
    /// The shop with the developer as its whole staff.
    fn of_one() -> Outcome<Shop> {
        let shop = Shop::open()?;
        shop.desk.hire("developer", "developer", "claude")?;
        Ok(shop)
    }

    /// The owner says yes to `change` at `sha`.
    fn yes(&self, change: ChangeId, sha: &str) -> Outcome<Result<(), CompanyError>> {
        let yes = OwnersYes {
            change: change.into(),
            sha: sha.parse()?,
        };
        Ok(yes.record(self.desk.co("developer")))
    }

    fn turn_of(&self, change: ChangeId) -> Outcome<Turn> {
        let task = self.desk.store().load(&self.desk.task)?;
        let turn = task
            .turns(&mut NoCarry)
            .by(&ByThread)
            .turn(&ChangeName::from(change))?;
        turn.ok_or_else(|| "no turn".into())
    }
}

/// Breaks: take a yes to another commit than the one that is open; refuse a change that its only member can't have reviewed; name no way out where the approve is missing; count the
/// yes for no review group, or as silence; or have the team lead that the settings name decide after it.
#[test]
fn a_change_of_the_only_member_merges_by_the_owners_yes() -> Outcome {
    let shop = Shop::of_one()?;
    let change = shop.opens()?;
    let head = shop.head();
    let why = shop.merges("team-lead", change).refused();
    assert!(
        why.contains(&format!("co yes {change} --sha {head}")),
        "{why}"
    );
    assert!(!shop.turn_of(change)?.is_complete());

    let other = shop.yes(change, &"a".repeat(40))?.refused();
    assert!(other.contains("read what is new there first"), "{other}");
    shop.yes(change, &head)??;
    let turn = shop.turn_of(change)?;
    assert_eq!((turn.is_complete(), turn.missing), (true, vec![]));
    let task = shop.desk.store().load(&shop.desk.task)?;
    let given = task.events.last().ok_or("no event")?;
    assert_eq!(given.session, OWNER_WORD);
    assert_eq!(shop.merges("team-lead", change)?.head.as_str(), head);
    let again = shop.yes(change, &head)?.refused();
    assert!(again.contains(&PrState::Merged.to_string()), "{again}");
    Ok(())
}

/// Breaks: leave a file with the owner after their yes; let a reviewer's approve stand for it; or carry the yes over to the next
/// commit.
#[test]
fn the_owners_yes_is_their_decision_on_a_file_that_the_table_leaves_to_them() -> Outcome {
    let held = "[[gate.merge.asked]]\nrepos = [\"this.computer/shop\"]\nglobs = [\"brakes.txt\"]\nrole = \"security-auditor\"\ncheck = \"not-critical\"\n";
    let desk = || Desk::open()?.with_merge_table(held);
    let several = Shop::over(desk()?, SHOP)?;
    let change = several.opens()?;
    several.approves(change)?;
    let why = several.clears("team-lead", change).refused();
    assert!(
        why.contains("decides on it") && !why.contains("co yes"),
        "{why}"
    );

    let shop = Shop::over(desk()?, SHOP)?;
    shop.desk.hire("developer", "developer", "claude")?;
    let change = shop.opens()?;
    shop.yes(change, &shop.head())??;
    shop.clears("team-lead", change)?;
    let next = shop.pushes("brakes.txt", "wider\n")?;
    shop.opens()?;
    assert!(
        shop.clears("team-lead", change)
            .refused()
            .contains("co yes")
    );
    shop.yes(change, &next)??;
    assert_eq!(shop.merges("team-lead", change)?.head.as_str(), next);
    Ok(())
}

/// Breaks: let developers alone open a change where the manager is the whole staff; or ask for a team lead or a developer
/// there, where the settings name no team lead.
#[test]
fn a_manager_alone_merges_its_change_by_the_owners_yes() -> Outcome {
    let shop = Shop::over(Desk::open()?.without_a_lead(), SHOP)?;
    shop.desk.hire("manager", "manager", "claude")?;
    let change = shop.opens_as("manager")?;
    let why = shop.clears("manager", change).refused();
    assert!(why.contains("co yes"), "{why}");
    shop.yes(change, &shop.head())??;
    assert_eq!(shop.merges("manager", change)?.head.as_str(), shop.head());
    Ok(())
}

/// Breaks: take the yes back once somebody else is on the staff; carry it to the next commit; or go on asking the owner.
#[test]
fn a_member_hired_after_the_yes_reads_the_next_commit() -> Outcome {
    let shop = Shop::of_one()?;
    let change = shop.opens()?;
    shop.yes(change, &shop.head())??;
    shop.desk.hire("peer", "developer", "claude")?;
    shop.clears("team-lead", change)?;

    let next = shop.pushes("brakes.txt", "wider\n")?;
    shop.opens()?;
    let why = shop.clears("team-lead", change).refused();
    assert!(
        why.contains("it needs the approve of") && !why.contains("co yes"),
        "{why}"
    );
    let several = shop.yes(change, &next)?.refused();
    assert!(
        several.contains("developer, peer are on the staff"),
        "{several}"
    );
    shop.approves(change)?;
    shop.clears("team-lead", change)?;
    Ok(())
}

/// Breaks: take a yes to a commit that is no longer the change's, or to a change that no task holds.
#[test]
fn a_yes_is_to_the_commit_that_the_change_stands_at() -> Outcome {
    let shop = Shop::of_one()?;
    let change = shop.opens()?;
    let before = shop.head();
    let next = shop.pushes("brakes.txt", "wider\n")?;
    let early = shop.yes(change, &next)?.refused();
    assert!(early.contains("stands at"), "{early}");
    shop.opens()?;
    let late = shop.yes(change, &before)?.refused();
    assert!(late.contains("stands at"), "{late}");
    shop.yes(change, &next)??;
    let unknown = shop.yes("C-0099".parse()?, &next)?.refused();
    assert!(unknown.contains("no open task holds C-0099"), "{unknown}");
    Ok(())
}
