//! `co look`: who looks whether a merged row works, and what becomes of the row.

use std::{
    collections::BTreeSet,
    fs,
    sync::LazyLock,
};

use co_core::{
    Assigned,
    Body,
    ChangeId,
    ChangeName,
    ChangeOpened,
    ChangeShown,
    Finished,
    Found,
    LookOpened,
    PrLinked,
    PrRow,
    PrSettled,
    PrState,
    SeenOnce,
    StepTaken,
    TEAM_LEAD,
    TakeSaid,
    TaskId,
};
use co_fixtures::{
    github::FakeGitHub,
    pr,
    tasks::{
        commit_id,
        pull,
    },
};
use co_review::{
    at_rest::Moves,
    finish::{
        Done,
        How,
        LiveLook,
        Part,
        Proof,
    },
    last_look::{
        OpenLooks,
        Rest,
        Saw,
        SeenPart,
        Settled,
    },
    leave::Leaving,
    wanted::Wanted,
};
use co_store::{
    order::{
        Orders,
        Subtask,
    },
    roster::{
        Change,
        Roster,
    },
    task::{
        Looker,
        Tasks as _,
    },
};

use crate::fixture::{
    Desk,
    Outcome,
    Refused,
};

const ONE: &str = pr!(21);
/// Another request, linked while the look is open.
const NEXT: &str = pr!(22);
const SEEN: &str = "the page shows both rows";
const PLAN: &str = "| row | owner | after | state | points |\n|---|---|---|---|---|\n\
    | B. the door | free (developer) | A | open | 1 |\n\
    | C. the roof | free (developer) | | open | 1 |\n";

/// A task whose row A `builder` built from the cell `was`: its request is merged and the look at it open; and rel-1, who
/// built nothing.
fn desk(was: &str) -> Outcome<Desk> {
    let desk = Desk::open()?;
    for (name, role) in [
        ("dev-9", "developer"),
        ("rel-1", "developer"),
        ("dev-3", "developer"),
    ] {
        desk.hire(name, role, "claude")?;
    }
    fs::write(
        desk.path("plan.md"),
        format!("{PLAN}| A. the gate | {was} | | open | 1 |\n"),
    )?;
    desk.co("dev-9").take(desk.id(), alone("A"))?;
    desk.links_gate("dev-9", ONE)?;
    desk.merges_gate(ONE)?;
    desk.write_as("manager", at_gate(&[ONE]))?;
    Ok(desk)
}

impl Desk {
    /// `member` links `url` for row A.
    fn links_gate(&self, member: &str, url: &str) -> Outcome {
        let (url, author) = (pull(url), String::new());
        let named = PrRow {
            url: url.clone().into(),
            row: "A".into(),
            beside: Vec::new(),
        };
        self.write_as(
            member,
            PrLinked {
                url: url.into(),
                author,
            },
        )?;
        self.write_as(member, named)?;
        Ok(())
    }

    /// `url` merges.
    fn merges_gate(&self, url: &str) -> Outcome {
        let merged = PrSettled {
            url: pull(url).into(),
            state: PrState::Merged,
        };
        self.write_as("manager", merged)?;
        Ok(())
    }
}

/// A take of `row` without another beside it.
fn alone(row: &str) -> Wanted {
    Wanted {
        said: TakeSaid {
            alone: Some("the others are somebody else's".into()),
            ..TakeSaid::default()
        },
        ..Wanted::from(row)
    }
}

fn works() -> Found {
    Found::Works(SEEN.into())
}

/// Breaks: let the builder take it; let a second member take it from the first.
#[test]
fn a_look_is_taken_by_one_member_that_did_not_build_the_row() -> Outcome {
    let desk = desk("free (developer)")?;
    let own = desk.co("dev-9").take_look(desk.id(), "A").refused();
    assert!(own.contains("you built row A"), "{own}");
    let early = desk
        .co("rel-1")
        .settle_look(desk.id(), "A", works())
        .refused();
    assert!(early.contains("nobody has the look at row A"), "{early}");

    let (after, _) = desk.co("rel-1").take_look(desk.id(), "A")?;
    let holder = after.open_look("A").and_then(|look| look.holder.as_ref());
    assert_eq!(holder.map(|one| &*one.name), Some("rel-1"));
    let second = desk.co("dev-3").take_look(desk.id(), "A").refused();
    assert!(second.contains("rel-1 has the look at row A"), "{second}");
    let other = desk
        .co("dev-3")
        .settle_look(desk.id(), "A", works())
        .refused();
    assert!(other.contains("rel-1 has the look at row A"), "{other}");
    Ok(())
}

/// Break: let a lead end the look at what it built itself.
#[test]
fn a_lead_ends_a_look_but_not_at_a_row_it_built() -> Outcome {
    let desk = desk("free (developer)")?;
    let lead = Assigned {
        role: TEAM_LEAD.into(),
        member: "local_dev-9".into(),
        name: "dev-9".into(),
        repo: None,
        reviews: String::new(),
    };
    desk.write_as("manager", lead)?;
    let own = desk
        .co("dev-9")
        .settle_look(desk.id(), "A", works())
        .refused();
    assert!(own.contains("nobody has the look at row A"), "{own}");
    desk.co("team-lead").settle_look(desk.id(), "A", works())?;
    assert_eq!(desk.store().load(&desk.task)?.open_look("A"), None);
    Ok(())
}

/// Breaks: let the builder, or anybody once the plan says free, take the row away from its look and end it without one.
#[test]
fn a_row_with_an_open_look_is_neither_let_go_of_nor_taken() -> Outcome {
    let desk = desk("free (developer)")?;
    let left = desk
        .co("dev-9")
        .leave(desk.id(), "A", Leaving::back("it is merged".into(), None)?)
        .refused();
    assert!(left.contains("co look take"), "{left}");
    let plan = desk.file("plan.md");
    let free = plan.replace("dev-9 (took; was free (developer))", "free (developer)");
    fs::write(desk.path("plan.md"), free)?;
    for member in ["dev-9", "dev-3"] {
        let taken = desk.co(member).take(desk.id(), alone("A")).refused();
        assert!(taken.contains("co look take"), "{member}: {taken}");
    }
    assert!(desk.store().load(&desk.task)?.open_look("A").is_some());
    Ok(())
}

/// Break: keep a row waiting for one that is merged until somebody saw that one live.
#[test]
fn a_row_that_waits_for_a_merged_one_begins_beside_its_look() -> Outcome {
    let desk = desk("free (developer)")?;
    desk.co("dev-3").take(desk.id(), alone("B"))?;
    let task = desk.store().load(&desk.task)?;
    assert_eq!(
        task.row_takes.get("B").map(|take| &*take.name),
        Some("dev-3")
    );
    assert!(task.open_look("A").is_some());
    Ok(())
}

/// Break: end the look and leave the row open, or leave out what was seen.
#[test]
fn a_row_that_works_is_over_with_what_was_seen() -> Outcome {
    let desk = desk("free (developer)")?;
    desk.co("rel-1").take_look(desk.id(), "A")?;
    let Settled::Closed(closed) =
        desk.co("rel-1").settle_look(desk.id(), "A", works())?
    else {
        return Err("the row is open".into());
    };
    assert_eq!(closed.results, [ONE]);
    assert!(closed.others.is_empty(), "B could begin before");
    let plan = desk.file("plan.md");
    assert!(
        plan.contains(
            "| A. the gate | dev-9 (took; was free (developer)) | | done | 1 |"
        ),
        "{plan}"
    );
    let task = desk.store().load(&desk.task)?;
    assert_eq!(task.open_look("A"), None);
    let again = desk
        .co("rel-1")
        .settle_look(desk.id(), "A", works())
        .refused();
    assert!(again.contains("no look at row A"), "{again}");
    Ok(())
}

/// Breaks: leave the row its builder's; let it wait its turn; or keep the finding from whoever takes it.
#[test]
fn a_row_that_does_not_work_is_free_before_all_others_until_it_is_taken() -> Outcome {
    let desk = desk("free (developer)")?;
    let first = |desk: &Desk| -> Outcome<Option<Subtask>> {
        let task = desk.store().load(&desk.task)?;
        let rows = desk.store().plan(&desk.task)?.open_rows();
        let placed = Orders::default().placed_all([(&task, rows)]);
        Ok(placed.into_iter().next().map(|one| one.key))
    };
    let named = |row: &str| -> Outcome<Option<Subtask>> {
        Ok(Some(format!("{}/{row}", desk.task).parse()?))
    };
    assert_eq!(first(&desk)?, named("B")?);

    desk.co("rel-1").take_look(desk.id(), "A")?;
    let found = Found::Fails("the second row is missing".into());
    let Settled::Freed { task: after, row } =
        desk.co("rel-1").settle_look(desk.id(), "A", found)?
    else {
        return Err("the row is over".into());
    };
    assert_eq!(row.owner, "free (developer)");
    let left = after.row_lefts.get("A").ok_or("what was seen")?;
    assert_eq!(left.back.as_deref(), Some("the second row is missing"));
    assert_eq!(left.done, ONE);
    assert_eq!(first(&desk)?, named("A")?);

    desk.co("dev-3").take(desk.id(), alone("A"))?;
    assert_eq!(first(&desk)?, named("B")?, "it is in somebody's hand");
    Ok(())
}

/// Breaks: list a row that a look opened again like one that nobody built; show all that was found, however long; or go on
/// saying so once somebody has it.
#[test]
fn a_row_that_does_not_work_is_listed_with_what_was_found() -> Outcome {
    let desk = desk("free (developer)")?;
    let listed = |row: &str| -> Outcome<Option<String>> {
        let roster = Roster::of(desk.store())?;
        let co = desk.co("dev-3");
        let free = co
            .free_rows(co.standing(&roster)?, &Moves::default())?
            .to_string();
        let command = format!("co take {} {row}`", desk.task);
        let line = free.lines().find(|line| line.contains(&command));
        Ok(line.map(str::to_owned))
    };
    desk.co("rel-1").take_look(desk.id(), "A")?;
    let long = "the second row is missing ".repeat(20);
    let found = Found::Fails(long.trim().into());
    desk.co("rel-1").settle_look(desk.id(), "A", found)?;
    let built = listed("A")?.ok_or("it is free")?;
    assert!(
        built.ends_with("is missing the second row is…)")
            && built.contains(" (built; the last look found: the second row is missing "),
        "{built}"
    );
    let never = listed("C")?.ok_or("it is free")?;
    assert!(!never.contains("built"), "{never}");

    desk.co("dev-9").take(desk.id(), alone("A"))?;
    let task = desk.store().load(&desk.task)?;
    assert_eq!(task.reopened("A"), None);
    Ok(())
}

/// Break: hold a row that is meant for one member to the rule of giving back, and its look never ends.
#[test]
fn a_row_of_one_member_alone_stays_theirs_when_it_does_not_work() -> Outcome {
    let desk = desk("only dev-9")?;
    desk.co("rel-1").take_look(desk.id(), "A")?;
    let found = Found::Fails("the second row is missing".into());
    let Settled::Freed { row, .. } =
        desk.co("rel-1").settle_look(desk.id(), "A", found)?
    else {
        return Err("the row is over".into());
    };
    assert_eq!(row.owner, "only dev-9");
    Ok(())
}

/// Breaks: keep the holder; or take a look without a word on what it waits for, or one that could be seen already.
#[test]
fn a_look_that_waits_leaves_its_holder() -> Outcome {
    let desk = desk("free (developer)")?;
    desk.co("rel-1").take_look(desk.id(), "A")?;
    let once = || SeenOnce::Event("somebody pushes".to_owned());
    let past = SeenOnce::At("2020-01-01T00:00:00+00:00".parse()?);
    let far = SeenOnce::At("2099-01-01T00:00:00+00:00".parse()?);
    for (on, seen, why) in [
        (" ", once(), "say what the look waits for"),
        (
            "a push",
            SeenOnce::Event(" ".to_owned()),
            "say what has to happen",
        ),
        ("a push", past, "has passed"),
        ("a push", far, "more than 7 days away"),
    ] {
        let refused = desk.co("rel-1").look_waits(
            desk.id(),
            "A",
            Rest {
                on,
                seen,
                shown: &[],
            },
        );
        let refused = refused.refused();
        assert!(refused.contains(why), "{refused}");
    }
    let (after, _) = desk.co("rel-1").look_waits(
        desk.id(),
        "A",
        Rest {
            on: "a push",
            seen: once(),
            shown: &[],
        },
    )?;
    let look = after.open_look("A").ok_or("the look")?;
    let waits = look.waits.as_ref().ok_or("the wait")?;
    assert_eq!((waits.on.as_str(), &waits.seen), ("a push", &Some(once())));
    assert_eq!(look.holder, None);
    Ok(())
}

/// Breaks: give a look to a member with work; to the row's builder; to who was put to rest; or a second one.
#[test]
fn who_comes_to_rest_gets_a_look_that_it_did_not_build() -> Outcome {
    let desk = desk("free (developer)")?;
    let free = [Subtask {
        task: desk.id().clone(),
        row: "A".to_owned(),
    }];
    let gets = |name: &str| -> Outcome<bool> {
        let staff = Roster::of(desk.store())?;
        let member = staff.member(name).ok_or("a member")?;
        let mut co = desk.co("team-lead");
        Ok(co.look_at_rest(member, &staff, &free)?)
    };
    assert!(!gets("dev-9")?, "its builder");
    desk.co("rel-1").take(desk.id(), alone("C"))?;
    assert!(!gets("rel-1")?, "it has a row to work on");
    let now = desk.store().now();
    let rest =
        Roster::of(desk.store())?.put_to_rest("dev-3", "local_lead", "a test", now)?;
    desk.staff(rest)?;
    assert!(!gets("dev-3")?, "it was put to rest");
    let called = Roster::of(desk.store())?.call("dev-3", "local_lead", now)?;
    desk.staff(called)?;
    assert!(gets("dev-3")?);
    assert!(!gets("dev-3")?, "it has one");
    let task = desk.store().load(&desk.task)?;
    let look = task.open_look("A").ok_or("the look")?;
    let holder = look.holder.as_ref().ok_or("a holder")?;
    assert_eq!(holder.name, "dev-3");
    Ok(())
}

/// Break: try each look by a write of its own, which is refused to who built the row.
#[test]
fn a_look_that_a_member_built_costs_it_no_write() -> Outcome {
    let desk = desk("free (developer)")?;
    let staff = Roster::of(desk.store())?;
    let builder = staff.member("dev-9").ok_or("a member")?;
    let free = vec![
        Subtask {
            task: desk.id().clone(),
            row: "A".to_owned(),
        };
        3
    ];
    let writes = || fs::read_to_string(desk.store().root().join(".lock"));
    let before = writes()?;
    assert!(!desk.co("team-lead").look_at_rest(builder, &staff, &free)?);
    assert_eq!(writes()?, before);
    Ok(())
}

/// Break: ask the open tasks alone who has a look.
#[test]
fn a_look_in_a_closed_task_keeps_its_member_from_another() -> Outcome {
    let desk = desk("free (developer)")?;
    desk.co("rel-1").take_look(desk.id(), "A")?;
    let closed = StepTaken {
        step: "done".to_owned(),
        note: "the work is done".to_owned(),
    };
    desk.write_as("manager", closed)?;
    let staff = Roster::of(desk.store())?;
    let busy = desk.busy()?;
    let holder = &staff.member("rel-1").ok_or("a member")?.session;
    assert!(busy.contains(holder));
    Ok(())
}

/// Breaks: give the look to its builder, or over the head of who has it; or name a new piece to who has a look.
#[test]
fn a_look_is_given_where_nobody_else_has_it() -> Outcome {
    let desk = desk("free (developer)")?;
    let staff = Roster::of(desk.store())?;
    let member = |name: &str| staff.member(name).cloned().ok_or("a member");
    let given = |name: &str, from: Option<&Looker>| -> Outcome<bool> {
        let mut co = desk.co("team-lead");
        Ok(co.give_look(desk.id(), "A", &member(name)?, from).is_ok())
    };
    assert!(!given("dev-9", None)?, "its builder");
    assert!(given("dev-3", None)?);
    let task = desk.store().load(&desk.task)?;
    let holder = task.open_look("A").and_then(|look| look.holder.clone());
    let holder = holder.ok_or("a holder")?;
    assert_eq!((holder.name.as_str(), holder.given), ("dev-3", true));
    assert!(!given("rel-1", None)?, "dev-3 has it");
    let busy = desk.busy()?;
    assert!(
        busy.contains(&holder.member),
        "who has a look is not at rest"
    );
    assert!(given("rel-1", Some(&holder))?);
    Ok(())
}

/// Break: let its builder end a row whose look is open.
#[test]
fn its_builder_does_not_end_a_row_that_somebody_looks_at() -> Outcome {
    let desk = desk("free (developer)")?;
    let ended = desk.co("dev-9").finish(
        desk.id(),
        "A",
        How::Done(Done::default()),
        None::<&FakeGitHub>,
    );
    let refused = ended.refused();
    assert!(
        refused.contains("row A of") && refused.contains("co look works"),
        "{refused}"
    );
    Ok(())
}

/// Breaks: end a row while a request of it is open; or leave out what merged since its look opened.
#[test]
fn a_row_ends_once_each_request_is_in_and_names_them_all() -> Outcome {
    let desk = desk("free (developer)")?;
    desk.co("rel-1").take_look(desk.id(), "A")?;
    desk.links_gate("dev-9", NEXT)?;
    let early = desk
        .co("rel-1")
        .settle_look(desk.id(), "A", works())
        .refused();
    assert!(
        early.contains("has open pull requests") && early.contains(NEXT),
        "{early}"
    );
    let task = desk.store().load(&desk.task)?;
    assert!(task.open_look("A").is_some(), "the look stays open");

    desk.merges_gate(NEXT)?;
    let Settled::Closed(closed) =
        desk.co("rel-1").settle_look(desk.id(), "A", works())?
    else {
        return Err("the row is open".into());
    };
    assert_eq!(closed.results, [ONE, NEXT]);
    Ok(())
}

/// Breaks: hold a row that does not work until its open request is in; or leave out what merged since its look opened.
#[test]
fn a_row_that_does_not_work_is_let_go_of_with_each_merge() -> Outcome {
    for (merged, done) in [(false, ONE.to_owned()), (true, format!("{ONE}, {NEXT}"))] {
        let desk = desk("free (developer)")?;
        desk.co("rel-1").take_look(desk.id(), "A")?;
        desk.links_gate("dev-9", NEXT)?;
        if merged {
            desk.merges_gate(NEXT)?;
        }
        let found = Found::Fails("the second row is missing".into());
        let Settled::Freed { task, .. } =
            desk.co("rel-1").settle_look(desk.id(), "A", found)?
        else {
            return Err("the row is over".into());
        };
        let left = task.row_lefts.get("A").ok_or("what was seen")?;
        assert_eq!(left.done, done);
    }
    Ok(())
}

/// Breaks: go by the row's last take alone, in the take of a look or in a lead's word on it.
#[test]
fn whoever_took_the_row_once_does_not_look_at_it() -> Outcome {
    let desk = Desk::open()?;
    for name in ["dev-9", "dev-3"] {
        desk.hire(name, "developer", "claude")?;
    }
    let row = "| A. the gate | free (developer) | | open | 1 |\n";
    fs::write(desk.path("plan.md"), format!("{PLAN}{row}"))?;
    desk.co("dev-3").take(desk.id(), alone("A"))?;
    desk.links_gate("dev-3", ONE)?;
    let on = Leaving::back("somebody else goes on".into(), Some("dev-9".into()))?;
    desk.co("dev-3").leave(desk.id(), "A", on)?;
    desk.co("dev-9").take(desk.id(), alone("A"))?;
    desk.merges_gate(ONE)?;
    desk.write_as("manager", at_gate(&[ONE]))?;
    let taken = desk.co("dev-3").take_look(desk.id(), "A").refused();
    assert!(taken.contains("you built row A"), "{taken}");

    let lead = Assigned {
        role: TEAM_LEAD.into(),
        member: "local_dev-3".into(),
        name: "dev-3".into(),
        repo: None,
        reviews: String::new(),
    };
    desk.write_as("manager", lead)?;
    let said = desk
        .co("dev-3")
        .settle_look(desk.id(), "A", works())
        .refused();
    assert!(said.contains("nobody has the look at row A"), "{said}");
    Ok(())
}

/// The look at row A about `prs`.
fn at_gate(prs: &[&str]) -> LookOpened {
    LookOpened {
        row: "A".into(),
        requests: prs
            .iter()
            .map(|pr| pull(pr).into())
            .collect::<BTreeSet<_>>()
            .into(),
    }
}

/// Breaks: leave the row open beside its look; end it a second time; drop who has the look; or, once it was seen to work,
/// end the row again.
#[test]
fn a_row_is_done_at_its_last_merge_and_its_look_goes_on() -> Outcome {
    let desk = desk("free (developer)")?;
    desk.co("rel-1").take_look(desk.id(), "A")?;
    for _ in 0..2 {
        desk.co("manager").end_merged(desk.id(), at_gate(&[ONE]))?;
    }
    let plan = desk.file("plan.md");
    let over = "| A. the gate | dev-9 (took; was free (developer)) | | done | 1 |";
    assert!(plan.contains(over), "{plan}");
    let task = desk.store().load(&desk.task)?;
    let ends = || {
        let events = task.events.iter();
        events.filter(|event| matches!(event.body, Body::Finished(_)))
    };
    assert_eq!(ends().count(), 1);
    let look = task.open_look("A").ok_or("the look")?;
    assert!(look.holder.is_some());

    let seen = desk.co("rel-1").settle_look(desk.id(), "A", works())?;
    assert!(matches!(seen, Settled::Seen { .. }), "{seen:?}");
    let task = desk.store().load(&desk.task)?;
    assert_eq!(task.open_look("A"), None);
    assert_eq!(task.closing_looks().len(), 1);
    assert!(desk.file("plan.md").contains(over));
    Ok(())
}

/// Breaks: end the row without a word to its builder, or to the lead that the builder has no row left; leave out what merged,
/// which nothing else tells the builder; or say it again at the next pass.
#[test]
fn the_builder_and_the_lead_hear_once_that_a_merged_row_is_done() -> Outcome {
    let desk = desk("free (developer)")?;
    let words = desk.co("manager").end_merged(desk.id(), at_gate(&[ONE]))?;

    let to = |member: &str| -> Vec<&str> {
        let own = words.iter().filter(|word| word.member == member);
        own.map(|word| word.text.as_str()).collect()
    };
    let builder = to("local_dev-9");
    assert_eq!(builder.len(), 1, "{words:?}");
    assert!(
        builder[0].starts_with(&format!("{ONE} merged. "))
            && builder[0].contains("row A done.")
            && builder[0].contains("Clean up"),
        "{words:?}"
    );
    assert_eq!(to("local_team-lead").len(), 1, "{words:?}");
    assert_eq!(words.len(), 2, "{words:?}");

    let again = desk.co("manager").end_merged(desk.id(), at_gate(&[ONE]))?;
    assert_eq!(again, []);
    Ok(())
}

/// Breaks: leave the change without a name where no pull request shows it; or name it by its number once one does.
#[test]
fn the_builder_hears_which_change_merged_without_a_pull_request() -> Outcome {
    for (link, named) in [(None, "C-0001"), (Some(ONE), ONE)] {
        let desk = Desk::open()?;
        desk.hire("dev-9", "developer", "claude")?;
        fs::write(
            desk.path("plan.md"),
            format!("{PLAN}| A. the gate | free (developer) | | open | 1 |\n"),
        )?;
        desk.co("dev-9").take(desk.id(), alone("A"))?;
        let change: ChangeId = "C-0001".parse()?;
        let opened = ChangeOpened {
            change,
            repo: pull(ONE).repo,
            branch: "gate".to_owned(),
            base: commit_id("b"),
            head: commit_id("c"),
        };
        desk.write_as("dev-9", opened)?;
        let row = PrRow {
            url: ChangeName::from(change).into(),
            row: "A".into(),
            beside: Vec::new(),
        };
        desk.write_as("dev-9", row)?;
        if let Some(link) = link {
            let url = pull(link);
            desk.write_as("dev-9", ChangeShown { change, url })?;
        }
        let merged = PrSettled {
            url: ChangeName::from(change).into(),
            state: PrState::Merged,
        };
        desk.write_as("manager", merged)?;

        let look = LookOpened {
            row: "A".into(),
            requests: BTreeSet::from([ChangeName::from(change)]).into(),
        };
        let words = desk.co("manager").end_merged(desk.id(), look)?;
        let builder = words.iter().find(|word| word.member == "local_dev-9");
        let text = &builder.ok_or("the builder hears nothing")?.text;
        assert!(text.starts_with(&format!("{named} merged. ")), "{text}");
    }
    Ok(())
}

/// Breaks: leave a look out of the queue once its row is done; keep who has it, what it waits for or how to see it from the
/// reader; or tell of a task whose texts stay with its members.
#[test]
fn the_queue_tells_each_open_look() -> Outcome {
    let desk = desk("free (developer)")?;
    let queue = |kept: bool| -> Outcome<String> {
        Ok(OpenLooks::of(desk.store(), |_| kept)?.to_string())
    };
    desk.co("manager").end_merged(desk.id(), at_gate(&[ONE]))?;
    let free = queue(false)?;
    let command = format!("free, `co look take {} A`\n", desk.task);
    assert!(free.starts_with("1 look is open:\n"), "{free}");
    assert!(free.contains(&command), "{free}");

    desk.co("rel-1").take_look(desk.id(), "A")?;
    let held = queue(false)?;
    assert!(held.contains(": rel-1 has it since "), "{held}");
    let once = SeenOnce::Event("somebody pushes".to_owned());
    desk.co("rel-1").look_waits(
        desk.id(),
        "A",
        Rest {
            on: "a push",
            seen: once,
            shown: &[],
        },
    )?;
    let waits = queue(false)?;
    assert!(
        waits.contains("; it waits for: a push, to be seen "),
        "{waits}"
    );
    let kept = queue(true)?;
    assert_eq!(
        kept,
        "No look is open.\n1 more at tasks whose texts stay with their members.\n"
    );

    desk.co("rel-1").take_look(desk.id(), "A")?;
    desk.co("rel-1").settle_look(desk.id(), "A", works())?;
    assert_eq!(queue(false)?, "No look is open.\n");
    Ok(())
}

/// Breaks: refuse what a look saw in a closed task, and it stays open for good; or open a row there that nobody can take.
#[test]
fn a_look_that_fails_in_a_closed_task_ends_and_opens_no_row() -> Outcome {
    let desk = desk("free (developer)")?;
    desk.co("manager").end_merged(desk.id(), at_gate(&[ONE]))?;
    desk.co("rel-1").take_look(desk.id(), "A")?;
    let closed = StepTaken {
        step: "done".to_owned(),
        note: "the work is done".to_owned(),
    };
    desk.write_as("manager", closed)?;

    let found = Found::Fails("the second row is missing".into());
    let settled = desk.co("rel-1").settle_look(desk.id(), "A", found)?;

    assert!(matches!(settled, Settled::Broken { .. }), "{settled:?}");
    let task = desk.store().load(&desk.task)?;
    assert_eq!(task.open_look("A"), None);
    assert!(desk.store().plan(&desk.task)?.open_row("A").is_none());
    Ok(())
}

/// Breaks: leave a row open that another's requests built; end it with no request; end one that waits for nothing of them,
/// or a part of the named ones before a refusal; take the word of who built none of it; or have its builder look at it.
#[test]
fn a_row_that_another_one_built_ends_with_its_requests() -> Outcome {
    let named = |desk: &Desk, rows: &[&str]| -> Outcome<Vec<Subtask>> {
        let rows = rows.iter().map(|row| {
            Ok(Subtask {
                task: desk.id().clone(),
                row: (*row).to_owned(),
            })
        });
        rows.collect()
    };
    let desk = desk("free (developer)")?;
    let says = |member: &str, rows: &[&str]| -> Outcome<_> {
        let rows = named(&desk, rows)?;
        Ok(desk.co(member).look_built(desk.id(), "A", &rows))
    };
    let other = says("dev-3", &["B"])?.refused();
    assert!(other.contains("only who built row A"), "{other}");
    let early = says("dev-9", &["B", "C"])?.refused();
    assert!(early.contains("/C does not wait for"), "{early}");
    let open = |row: &str| -> Outcome<bool> {
        Ok(desk.store().plan(&desk.task)?.open_row(row).is_some())
    };
    assert!(open("B")?, "a refusal ends none");

    let over = says("dev-9", &["B"])??;
    let [one] = over.as_slice() else {
        return Err(format!("one row: {over:?}").into());
    };
    assert_eq!(
        (&*one.closed.results, open("B")?),
        (&[ONE.to_owned()][..], false)
    );
    assert!(open("C")?);
    let task = desk.store().load(&desk.task)?;
    let look = task.open_look("B").ok_or("the look")?;
    assert_eq!(look.requests, BTreeSet::from([pull(ONE).into()]));
    let own = desk.co("dev-9").take_look(desk.id(), "B").refused();
    assert!(own.contains("you built row B"), "{own}");
    desk.co("rel-1").take_look(desk.id(), "B")?;
    let twice = says("dev-9", &["B"])?.refused();
    assert!(twice.contains("is over already"), "{twice}");
    Ok(())
}

/// Breaks: have the daemon refuse the word of a row's builder on a row that is nobody's; or let that builder look at a row
/// of another task, which has no request of theirs.
#[test]
fn the_daemon_ends_what_a_builder_built_in_any_task() -> Outcome {
    let mut desk = desk("free (developer)")?;
    let other = desk.open_task("The garden")?;
    fs::write(
        desk.store().root().join(&other).join("plan.md"),
        format!(
            "| row | owner | after | state | points |\n|---|---|---|---|---|\n\
             | D. the fence | free (developer) | {} A | open | 1 |\n",
            desk.task
        ),
    )?;
    let other: TaskId = other.parse()?;
    let rows = [(desk.id().clone(), "B"), (other, "D")];
    desk.applied_for("local_dev-9")?;
    let built = rows.each_ref().map(|(task, row)| Subtask {
        task: task.clone(),
        row: (*row).to_owned(),
    });
    let over = desk.co("dev-9").look_built(desk.id(), "A", &built)?;
    assert_eq!(over.len(), 2, "{over:?}");

    for (task, row) in &rows {
        let own = desk.co("dev-9").take_look(task, row).refused();
        assert!(own.contains(&format!("you built row {row}")), "{own}");
    }
    Ok(())
}

/// Breaks: take the claim that a row was built beside another from who built none of it, with a request of its own choice,
/// of a row that does not wait for that one, or for a row given up.
#[test]
fn the_daemon_holds_the_claim_of_a_builder_against_the_plan() -> Outcome {
    let end = |row: &str, request: &str| Finished {
        row: row.to_owned(),
        results: vec![request.to_owned()],
        dropped: None,
        seen: None,
        parts: Vec::new(),
        met: Vec::new(),
        beside: Some("T-0001/A".to_owned()),
    };
    let dropped = Finished {
        dropped: Some("nobody wants it".to_owned()),
        ..end("B", ONE)
    };
    for (giver, member, end, may) in [
        ("local_dev-3", "dev-3", end("B", ONE), false),
        ("local_dev-9", "dev-9", end("B", NEXT), false),
        ("local_dev-9", "dev-9", end("C", ONE), false),
        ("local_dev-9", "dev-9", dropped, false),
        ("local_dev-9", "dev-9", end("B", ONE), true),
    ] {
        let mut desk = desk("free (developer)")?;
        assert_eq!(desk.task, "T-0001");
        desk.applied_for(giver)?;
        let handed = desk.write_as(member, end.clone());
        assert_eq!(handed.is_ok(), may, "{member}, {end:?}: {handed:?}");
        if let Err(why) = handed {
            assert!(why.to_string().contains("which is not its own"), "{why}");
        }
    }
    Ok(())
}

/// Breaks: end a row that a member took since; or forget whom it was meant for.
#[test]
fn a_row_that_another_one_built_is_told_to_whom_it_was_meant_for() -> Outcome {
    for (cell, meant) in [("only dev-3", &["dev-3"][..]), ("free (developer)", &[])] {
        let desk = desk("free (developer)")?;
        let plan = desk.file("plan.md");
        let before = "| B. the door | free (developer) |";
        assert!(plan.contains(before), "{plan}");
        let row = format!("| B. the door | {cell} |");
        fs::write(desk.path("plan.md"), plan.replace(before, &row))?;
        let door = [Subtask {
            task: desk.id().clone(),
            row: "B".to_owned(),
        }];
        let over = desk.co("dev-9").look_built(desk.id(), "A", &door)?;
        assert_eq!(over.first().ok_or("the row")?.meant, meant, "{cell}");
    }
    let desk = desk("free (developer)")?;
    desk.co("dev-3").take(desk.id(), alone("B"))?;
    let door = [Subtask {
        task: desk.id().clone(),
        row: "B".to_owned(),
    }];
    let taken = desk.co("dev-9").look_built(desk.id(), "A", &door).refused();
    assert!(taken.contains("is dev-3's"), "{taken}");
    Ok(())
}

/// Breaks: leave a done row closed that does not work, or that its builder has more for.
#[test]
fn a_done_row_opens_again_where_it_fails_or_more_comes() -> Outcome {
    let owner = |desk: &Desk| -> Outcome<String> {
        let plan = desk.store().plan(&desk.task)?;
        let row = plan.open_row("A").ok_or("the row is closed")?;
        Ok(row.owner)
    };
    for was in ["free (developer)", "only dev-9"] {
        let failed = desk(was)?;
        failed
            .co("manager")
            .end_merged(failed.id(), at_gate(&[ONE]))?;
        failed.co("rel-1").take_look(failed.id(), "A")?;
        let found = Found::Fails("the second row is missing".into());
        let settled = failed.co("rel-1").settle_look(failed.id(), "A", found)?;
        assert!(matches!(settled, Settled::Freed { .. }), "{settled:?}");
        assert_eq!(owner(&failed)?, was);
        failed.co("dev-9").take(failed.id(), alone("A"))?;
    }

    let more = desk("free (developer)")?;
    more.co("manager").end_merged(more.id(), at_gate(&[ONE]))?;
    more.co("dev-9")
        .look_later(more.id(), "A", "the second row")?;
    assert_eq!(owner(&more)?, "dev-9 (took; was free (developer))");
    let task = more.store().load(&more.task)?;
    assert_eq!(task.open_look("A"), None);
    Ok(())
}

/// Break: hand out the look at a row that the owner's hold or a person stops.
#[test]
fn nobody_takes_the_look_at_a_row_that_is_held() -> Outcome {
    let desk = desk("free (developer)")?;
    let plan = desk.file("plan.md");
    let gate = "| A. the gate | dev-9 (took; was free (developer)) | |";
    let held = plan.replace(
        &format!("{gate} open |"),
        &format!("{gate} held (the printer) |"),
    );
    assert_ne!(held, plan);
    fs::write(desk.path("plan.md"), held)?;
    let person = desk.co("rel-1").take_look(desk.id(), "A").refused();
    assert!(person.contains("held (the printer)"), "{person}");

    fs::write(desk.path("plan.md"), plan)?;
    desk.staff(Change::Held {
        at: "2026-01-01T00:00:00+00:00".parse()?,
        entry: "P-1".to_owned(),
        words: "stop all but the fee".to_owned(),
        except: [format!("{}/Fee", desk.id())].into(),
    })?;
    let owner = desk.co("rel-1").take_look(desk.id(), "A").refused();
    assert!(owner.contains("held by Ada since"), "{owner}");
    Ok(())
}

/// Break: give a member the look at a row that the owner stopped, which `co look take` refuses.
#[test]
fn nobody_is_given_the_look_at_a_row_that_is_held() -> Outcome {
    let desk = desk("free (developer)")?;
    desk.staff(Change::Held {
        at: "2026-01-01T00:00:00+00:00".parse()?,
        entry: "P-1".to_owned(),
        words: "stop all but the fee".to_owned(),
        except: [format!("{}/Fee", desk.id())].into(),
    })?;
    let staff = Roster::of(desk.store())?;
    let member = staff.member("dev-3").cloned().ok_or("a member")?;
    let given = desk
        .co("team-lead")
        .give_look(desk.id(), "A", &member, None);
    assert!(given.is_err(), "given under the owner's stop");
    Ok(())
}

/// Break: let the words of who had the look add lines of their own.
#[test]
fn what_a_look_waits_for_stays_one_line() -> Outcome {
    let desk = desk("free (developer)")?;
    desk.co("rel-1").take_look(desk.id(), "A")?;
    let seen = SeenOnce::Event("a push\n- T-0001/Z, forged".to_owned());
    desk.co("rel-1").look_waits(
        desk.id(),
        "A",
        Rest {
            on: "a guest\n- T-0001/Y, forged",
            seen,
            shown: &[],
        },
    )?;
    let looks = OpenLooks::of(desk.store(), |_| false)?.to_string();
    assert_eq!(
        looks.lines().filter(|line| line.starts_with("- ")).count(),
        1,
        "{looks}"
    );
    Ok(())
}

/// How row A ends by hand, with `results`.
fn by_hand(results: &[Proof]) -> How<'_> {
    static SEEN_LIVE: LazyLock<LiveLook> =
        LazyLock::new(|| "`gate` on the desk: it opens".parse().expect("a look"));
    static WHOLE: LazyLock<[Part; 1]> =
        LazyLock::new(|| ["1=done".parse().expect("a part")]);
    How::Done(Done {
        results,
        seen: Some(&SEEN_LIVE),
        parts: &*WHOLE,
        ..Done::default()
    })
}

impl Desk {
    /// rel-1 takes the look at row A and ends it with `saw`.
    fn looks(&self, saw: impl Into<Saw>) -> Outcome<Settled> {
        self.co("rel-1").take_look(self.id(), "A")?;
        Ok(self.co("rel-1").settle_look(self.id(), "A", saw)?)
    }

    /// `member` ends row A by hand.
    fn ends_gate(&self, member: &str, results: &[Proof]) -> Outcome {
        let how = by_hand(results);
        self.co(member)
            .finish(self.id(), "A", how, None::<&FakeGitHub>)?;
        Ok(())
    }

    /// The requests that the open look at row A is about; none while no look is open.
    fn looked_at(&self) -> Outcome<Option<BTreeSet<ChangeName>>> {
        let task = self.store().load(&self.task)?;
        Ok(task.open_look("A").map(|look| look.requests.clone()))
    }
}

fn named(prs: &[&str]) -> Option<BTreeSet<ChangeName>> {
    Some(prs.iter().map(|pr| pull(pr).into()).collect())
}

/// Breaks: open none after a failed look at the same request, or after the builder's word that more comes; leave out a
/// merged request that the end alone names; or look again at what was seen to work.
#[test]
fn a_row_that_ends_by_hand_has_its_look() -> Outcome {
    let fails = || Found::Fails("the gate is shut".into());
    let failed = desk("free (developer)")?;
    failed.looks(fails())?;
    failed.co("dev-9").take(failed.id(), alone("A"))?;
    assert_eq!(failed.looked_at()?, None);
    failed.ends_gate("dev-9", &[ONE.parse()?])?;
    assert_eq!(failed.looked_at()?, named(&[ONE]));

    let more = desk("free (developer)")?;
    more.co("dev-9").look_later(more.id(), "A", "the bell")?;
    more.merges_gate(NEXT)?;
    more.ends_gate("dev-9", &[NEXT.parse()?])?;
    assert_eq!(more.looked_at()?, named(&[ONE, NEXT]));

    let works = desk("free (developer)")?;
    works.looks(self::works())?;
    let open = works.file("plan.md").replace("| done |", "| open |");
    fs::write(works.path("plan.md"), open)?;
    works.ends_gate("dev-9", &[ONE.parse()?])?;
    assert_eq!(works.looked_at()?, None);
    Ok(())
}

/// The end and the look that it opens stand in one write. Breaks, each in turn: ask the row alone whether it ended;
/// or take the look about the linked requests alone.
#[test]
fn the_daemon_takes_the_look_that_the_end_of_a_row_opens() -> Outcome {
    let mut failed = desk("free (developer)")?;
    failed.looks(Found::Fails("the gate is shut".into()))?;
    failed.co("dev-9").take(failed.id(), alone("A"))?;
    failed.applied_for("local_dev-9")?;
    failed.ends_gate("dev-9", &[ONE.parse()?])?;
    assert_eq!(failed.looked_at()?, named(&[ONE]));

    let mut more = desk("free (developer)")?;
    more.co("dev-9").look_later(more.id(), "A", "the bell")?;
    more.merges_gate(NEXT)?;
    more.applied_for("local_dev-9")?;
    more.ends_gate("dev-9", &[NEXT.parse()?])?;
    assert_eq!(more.looked_at()?, named(&[ONE, NEXT]));
    Ok(())
}

/// Breaks: open a look at a row that was given up.
#[test]
fn a_row_that_is_given_up_has_no_look() -> Outcome {
    let desk = desk("free (developer)")?;
    desk.co("dev-9").look_later(desk.id(), "A", "the bell")?;
    let how = How::Dropped("nobody needs a gate");
    desk.co("team-lead")
        .finish(desk.id(), "A", how, None::<&FakeGitHub>)?;
    assert_eq!(desk.looked_at()?, None);
    Ok(())
}

/// The lead ends the row that a failed look freed. Break: refuse what the next look sees, as nobody has the row.
#[test]
fn a_done_row_that_nobody_holds_opens_again_where_it_fails() -> Outcome {
    let desk = desk("free (developer)")?;
    desk.looks(Found::Fails("the gate is shut".into()))?;
    desk.ends_gate("team-lead", &[ONE.parse()?])?;
    assert!(desk.store().plan(&desk.task)?.open_row("A").is_none());

    let settled = desk.looks(Found::Fails("it is shut still".into()))?;
    assert!(matches!(settled, Settled::Freed { .. }), "{settled:?}");
    let row = desk
        .store()
        .plan(&desk.task)?
        .open_row("A")
        .ok_or("a row")?;
    assert_eq!(row.owner, "free (developer)");
    let task = desk.store().load(&desk.task)?;
    assert_eq!(task.failed_rows().collect::<Vec<_>>(), ["A"]);
    Ok(())
}

impl Desk {
    /// Row A says `parts` and is done, with an open look that rel-1 has.
    fn looks_at(&self, parts: &str) -> Outcome {
        let plan = self.file("plan.md").replace("A. the gate", parts);
        fs::write(self.path("plan.md"), plan)?;
        self.co("manager").end_merged(self.id(), at_gate(&[ONE]))?;
        self.co("rel-1").take_look(self.id(), "A")?;
        Ok(())
    }

    /// The last look at row A, which ended: its words, each part with what it showed, and the parts without a word.
    fn look_told(&self) -> Outcome<(String, Vec<String>, Vec<String>)> {
        let task = self.store().load(&self.task)?;
        let look = task.ended_look("A").ok_or("an ended look")?;
        let (Found::Works(said) | Found::Fails(said)) = &look.found;
        let shown = look
            .shown
            .iter()
            .map(|part| format!("{} {}", part.says, part.saw));
        Ok((said.clone(), shown.collect(), look.unsaid.clone()))
    }
}

/// It works, by what `parts` say.
fn seen(parts: &[&str]) -> Outcome<Saw> {
    let parts = parts.iter().map(|part| part.parse());
    Ok(Saw {
        found: works(),
        parts: Some(parts.collect::<Result<_, _>>()?),
    })
}

const GATE: &str = "A. the gate opens. It shuts again. It rings.";

/// Breaks: refuse the end while a part has no word; lose its name; paste what the parts showed into the member's words; or
/// take a number that is not there.
#[test]
fn a_look_ends_with_the_parts_that_nothing_was_said_of() -> Outcome {
    let desk = desk("free (developer)")?;
    desk.looks_at(GATE)?;
    let mut looker = desk.co("rel-1");
    let refused = looker
        .settle_look(desk.id(), "A", seen(&["1-4=yes"])?)
        .refused();
    assert!(refused.contains("has no part 4: there are 3"), "{refused}");

    looker.settle_look(desk.id(), "A", seen(&["1-2=yes"])?)?;
    let (said, shown, unsaid) = desk.look_told()?;
    assert_eq!(said, SEEN);
    assert_eq!(shown, ["the gate opens. yes", "It shuts again. yes"]);
    assert_eq!(unsaid, ["It rings."]);
    Ok(())
}

/// Breaks: forget what an earlier holder saw; ask of it again; wait with nothing left to see; or take the one part that is
/// left for one without a word.
#[test]
fn a_look_goes_on_about_the_parts_that_nobody_saw() -> Outcome {
    let desk = desk("free (developer)")?;
    desk.looks_at(GATE)?;
    let waits = |shown: &[&str]| -> Outcome<Result<_, _>> {
        let shown: Vec<SeenPart> = shown
            .iter()
            .map(|part| part.parse())
            .collect::<Result<_, _>>()?;
        let rest = Rest {
            on: "a guest",
            seen: SeenOnce::Event("somebody rings".to_owned()),
            shown: &shown,
        };
        Ok(desk.co("rel-1").look_waits(desk.id(), "A", rest).map(drop))
    };
    let refused = waits(&["1-3=yes"])?.refused();
    assert!(refused.contains("co look works"), "{refused}");
    waits(&["1=it swung open", "2=it fell shut"])??;
    let task = desk.store().load(&desk.task)?;
    let plan = desk.store().plan(&desk.task)?;
    let row = plan.of_id("A").next().ok_or("the row")?;
    assert_eq!(task.parts_left(row).to_string(), "3. It rings.\n");
    assert!(plan.open_row("A").is_none());

    let settled = desk.looks(seen(&[])?)?;
    assert!(matches!(settled, Settled::Seen { .. }), "{settled:?}");
    let (_, shown, unsaid) = desk.look_told()?;
    let rings = format!("It rings. {SEEN}");
    assert_eq!(
        shown,
        [
            "the gate opens. it swung open",
            "It shuts again. it fell shut",
            &rings
        ]
    );
    assert!(unsaid.is_empty(), "{unsaid:?}");
    Ok(())
}

/// Break: end a look that failed without the parts that an earlier holder saw work.
#[test]
fn a_look_that_fails_keeps_what_was_seen_before() -> Outcome {
    let desk = desk("free (developer)")?;
    desk.looks_at(GATE)?;
    let rest = Rest {
        on: "a guest",
        seen: SeenOnce::Event("somebody rings".to_owned()),
        shown: &["1=it swung open".parse()?],
    };
    desk.co("rel-1").look_waits(desk.id(), "A", rest)?;
    desk.looks(Found::Fails("it does not ring".to_owned()))?;
    let (said, shown, unsaid) = desk.look_told()?;
    assert_eq!(said, "it does not ring");
    assert_eq!(shown, ["the gate opens. it swung open"]);
    assert!(unsaid.is_empty(), "{unsaid:?}");
    Ok(())
}

/// Break: number a sentence that the row says twice as two parts, and an answer for both is refused.
#[test]
fn a_sentence_that_a_row_says_twice_is_one_part() -> Outcome {
    let desk = desk("free (developer)")?;
    desk.looks_at("A. the gate opens. It rings. It rings.")?;
    desk.co("rel-1")
        .settle_look(desk.id(), "A", seen(&["1-2=yes"])?)?;
    let (_, shown, unsaid) = desk.look_told()?;
    assert_eq!(shown, ["the gate opens. yes", "It rings. yes"]);
    assert!(unsaid.is_empty(), "{unsaid:?}");
    Ok(())
}

/// Break: look again at a row that was given up, and a look that fails opens it for anybody.
#[test]
fn a_row_that_was_given_up_is_not_looked_at_again() -> Outcome {
    let desk = desk("free (developer)")?;
    desk.co("dev-9").look_later(desk.id(), "A", "the bell")?;
    let how = How::Dropped("nobody needs a gate");
    desk.co("team-lead")
        .finish(desk.id(), "A", how, None::<&FakeGitHub>)?;
    let again = desk.co("dev-3").look_again(desk.id(), "A").map(drop);
    let refused = again.refused();
    assert!(refused.contains("was given up"), "{refused}");
    Ok(())
}

/// Breaks: open a second look beside the first; look at an open row; or refuse one that was seen to work.
#[test]
fn a_done_row_is_looked_at_once_more_on_a_word() -> Outcome {
    let desk = desk("free (developer)")?;
    let again = || desk.co("dev-3").look_again(desk.id(), "A").map(drop);
    assert!(again().refused().contains("is open"));
    desk.co("manager").end_merged(desk.id(), at_gate(&[ONE]))?;
    assert!(again().refused().contains("has an open look already"));
    desk.looks(works())?;
    assert_eq!(desk.looked_at()?, None);
    again()?;
    assert_eq!(desk.looked_at()?, named(&[ONE]));
    Ok(())
}

/// Each line of `co look` that a member's command hands to the daemon, which applies it as it stands. Breaks: take one of
/// them from the daemon alone; or, of a look that opens, take one at an open row, a second one, or one about a request that
/// the row does not have.
#[test]
fn the_daemon_takes_what_a_member_says_of_a_look() -> Outcome {
    let applied = |ended: bool, giver: &'static str| -> Outcome<Desk> {
        let mut desk = desk("free (developer)")?;
        if ended {
            desk.co("manager").end_merged(desk.id(), at_gate(&[ONE]))?;
        }
        desk.applied_for(giver)?;
        Ok(desk)
    };
    let opens = |desk: &Desk, by: &str, pr: &str| {
        let taken = desk.write_as(by, at_gate(&[pr]));
        taken.map_or_else(|why| why.to_string(), |()| String::new())
    };
    for ended in [false, true] {
        let desk = applied(ended, "local_dev-9")?;
        desk.co("dev-9").look_later(desk.id(), "A", "the bell")?;
        let early = opens(&desk, "dev-9", ONE);
        assert!(early.contains("is open"), "{early}");

        let desk = applied(ended, "local_rel-1")?;
        desk.co("rel-1").take_look(desk.id(), "A")?;
        let rest = Rest {
            on: "the bell",
            seen: SeenOnce::Event("it rings".to_owned()),
            shown: &[],
        };
        desk.co("rel-1").look_waits(desk.id(), "A", rest)?;
        desk.looks(works())?;
        desk.co("rel-1").look_again(desk.id(), "A")?;
        assert_eq!(desk.looked_at()?, named(&[ONE]));
        let second = opens(&desk, "rel-1", ONE);
        assert!(second.contains("has an open look already"), "{second}");
        let settled = desk.looks(Found::Fails("the gate is shut".into()))?;
        assert!(matches!(settled, Settled::Freed { .. }), "{settled:?}");
    }

    let desk = applied(true, "local_rel-1")?;
    desk.looks(works())?;
    let other = opens(&desk, "rel-1", NEXT);
    assert!(other.contains("is about its merged requests"), "{other}");
    assert_eq!(opens(&desk, "rel-1", ONE), "");
    Ok(())
}

/// Breaks: take a part without its number, or a number without what was seen.
#[test]
fn what_was_seen_names_its_parts_by_number() {
    for text in ["0=a bell", "2", "2=", "a bell", "3-1=a bell", "=a bell"] {
        let error = text.parse::<SeenPart>().expect_err(text);
        assert!(
            error.to_string().contains("`1,3-5=<what it showed>`"),
            "{error}"
        );
    }
    assert!("1,3-5=both a=b show".parse::<SeenPart>().is_ok());
}
