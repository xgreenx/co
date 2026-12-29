//! How a merged row ends, and what `co look` says of it afterwards.

use std::{
    collections::BTreeSet,
    fs,
    sync::LazyLock,
};

use co_core::{
    Body,
    ChangeId,
    ChangeName,
    ChangeOpened,
    ChangeShown,
    Finished,
    Found,
    Left,
    LookEnded,
    LookOpened,
    LookTaken,
    PrLinked,
    PrRow,
    PrSettled,
    PrState,
    StepTaken,
    Stored,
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
    company::CompanyError,
    finish::{
        Done,
        How,
        LiveLook,
        Part,
        Proof,
    },
    last_look::{
        EndWord,
        Failed,
    },
    leave::Leaving,
    wanted::Wanted,
};
use co_store::{
    order::{
        Orders,
        Subtask,
    },
    roster::Roster,
    task::Tasks as _,
};

use crate::{
    fixture::{
        Desk,
        Outcome,
        Refused,
    },
    hands::Case,
};

const ONE: &str = pr!(21);
/// Another request of the same row.
const NEXT: &str = pr!(22);
/// What a member sees of a row that does not work.
const MISSING: &str = "the second row is missing";
const PLAN: &str = "| row | owner | after | state | points |\n|---|---|---|---|---|\n\
    | B. the door | free (developer) | A | open | 1 |\n\
    | C. the roof | free (developer) | | open | 1 |\n";

/// A task whose row A `dev-9` built from the cell `was`: its request is merged, and nobody ended the row yet; and two
/// members who built nothing.
fn desk(was: &str) -> Outcome<Desk> {
    let desk = Desk::open()?;
    for name in ["dev-9", "rel-1", "dev-3"] {
        desk.hire(name, "developer", "claude")?;
    }
    fs::write(
        desk.path("plan.md"),
        format!("{PLAN}| A. the gate | {was} | | open | 1 |\n"),
    )?;
    desk.co("dev-9").take(desk.id(), alone("A"))?;
    desk.links_gate("dev-9", ONE)?;
    desk.merges_gate(ONE)?;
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

    /// Ends row A, all of whose requests `prs` are merged, as the daemon does.
    fn ends_gate(&self, prs: &[&str]) -> Outcome<Vec<EndWord>> {
        Ok(self.co("manager").end_merged(self.id(), "A", &named(prs))?)
    }

    /// `member` ends row A by hand.
    fn closes_gate(&self, member: &str, results: &[Proof]) -> Outcome {
        let how = by_hand(results);
        self.co(member)
            .finish(self.id(), "A", how, None::<&FakeGitHub>)?;
        Ok(())
    }

    /// `member` says that row A does not work.
    fn gate_fails(&self, member: &str) -> Result<Failed, CompanyError> {
        self.co(member).look_fails(self.id(), "A", MISSING)
    }

    /// The owner's cell of row A while that is open; none once it is done.
    fn gate_owner(&self) -> Outcome<Option<String>> {
        let row = self.store().plan(&self.task)?.open_row("A");
        Ok(row.map(|row| row.owner))
    }

    /// How often `counted` holds for a line of the task's log.
    fn lines(&self, counted: fn(&Body) -> bool) -> Outcome<usize> {
        let task = self.store().load(&self.task)?;
        let events = task.events.iter();
        Ok(events.filter(|event| counted(&event.body)).count())
    }
}

/// The requests that `prs` link.
fn named(prs: &[&str]) -> BTreeSet<ChangeName> {
    prs.iter().map(|pr| pull(pr).into()).collect()
}

/// The first line that a look at row A writes, about `prs`.
fn opened(prs: &[&str]) -> LookOpened {
    LookOpened {
        row: "A".into(),
        requests: named(prs).into(),
    }
}

/// `member` is who looks at row A.
fn taken(member: &str) -> LookTaken {
    LookTaken {
        row: "A".into(),
        name: member.into(),
    }
}

/// What the look at row A `found`.
fn ended(found: Found) -> LookEnded {
    LookEnded {
        row: "A".into(),
        found,
        shown: Vec::new(),
        unsaid: Vec::new(),
    }
}

/// `builder` lets row A go.
fn freed(builder: &str) -> Left {
    Left {
        name: builder.into(),
        row: "A".into(),
        waits: Vec::new(),
        branch: None,
        done: ONE.into(),
        left: MISSING.into(),
        tried: String::new(),
        known: String::new(),
        changes: String::new(),
        because: None,
        back: Some(MISSING.into()),
        handed_on: Stored::default(),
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

/// Breaks: leave the row open once each of its requests is merged; end it a second time; open a look at it; or keep the row
/// that waits for it from beginning.
#[test]
fn a_row_is_done_at_its_last_merge_and_nobody_is_asked_to_look() -> Outcome {
    let desk = desk("free (developer)")?;
    for _ in 0..2 {
        desk.ends_gate(&[ONE])?;
    }
    let plan = desk.file("plan.md");
    let over = "| A. the gate | dev-9 (took; was free (developer)) | | done | 1 |";
    assert!(plan.contains(over), "{plan}");
    assert_eq!(desk.lines(|body| matches!(body, Body::Finished(_)))?, 1);
    assert_eq!(desk.lines(|body| matches!(body, Body::LookOpened(_)))?, 0);
    desk.co("dev-3").take(desk.id(), alone("B"))?;
    Ok(())
}

/// Break: write that a row is done into a table that has no column for it.
#[test]
fn a_row_that_can_not_say_that_it_is_done_ends_with_no_merge() -> Outcome {
    let desk = desk("free (developer)")?;
    let plan = desk.file("plan.md");
    let bare = plan.replace("| after | state |", "| after | note |");
    assert_ne!(bare, plan);
    fs::write(desk.path("plan.md"), &bare)?;
    assert_eq!(desk.ends_gate(&[ONE])?, []);
    assert_eq!(desk.file("plan.md"), bare);
    assert_eq!(desk.lines(|body| matches!(body, Body::Finished(_)))?, 0);
    Ok(())
}

/// Each way in which a row that was done is open again beside the merges that it ended with. Breaks: end it anew with those;
/// or leave it open once another request is merged.
#[test]
fn the_merges_that_a_row_ended_with_end_it_once() -> Outcome {
    let by_plan = |desk: &Desk| -> Outcome {
        let open = desk.file("plan.md").replace("| done |", "| open |");
        fs::write(desk.path("plan.md"), open)?;
        Ok(())
    };
    let by_word = |desk: &Desk| -> Outcome {
        desk.gate_fails("rel-1")?;
        desk.co("dev-9").take(desk.id(), alone("A"))?;
        Ok(())
    };
    for opens in [&by_plan as &dyn Fn(&Desk) -> Outcome, &by_word] {
        let desk = desk("free (developer)")?;
        desk.ends_gate(&[ONE])?;
        opens(&desk)?;
        assert_eq!(desk.ends_gate(&[ONE])?, []);
        assert!(desk.gate_owner()?.is_some(), "it stays open");

        desk.links_gate("dev-9", NEXT)?;
        desk.merges_gate(NEXT)?;
        assert!(!desk.ends_gate(&[ONE, NEXT])?.is_empty());
        assert_eq!(desk.gate_owner()?, None);
    }
    Ok(())
}

/// Breaks: leave a row closed that its builder has more for; or keep it open for good where nothing more comes.
#[test]
fn a_done_row_opens_again_for_what_its_builder_says_is_to_come() -> Outcome {
    let desk = desk("free (developer)")?;
    desk.ends_gate(&[ONE])?;
    desk.co("dev-9").look_later(desk.id(), "A", "the bell")?;
    let builder = "dev-9 (took; was free (developer))";
    assert_eq!(desk.gate_owner()?.as_deref(), Some(builder));
    assert!(!desk.ends_gate(&[ONE])?.is_empty());
    assert_eq!(desk.gate_owner()?, None);
    Ok(())
}

/// An earlier version opened a look at each merged row. Breaks: hold up its row, for its builder or for the daemon; or refuse
/// what a member says of it now.
#[test]
fn an_open_look_of_an_older_log_holds_up_nothing() -> Outcome {
    let looked = || -> Outcome<Desk> {
        let desk = desk("free (developer)")?;
        desk.write_as("manager", opened(&[ONE]))?;
        desk.write_as("rel-1", taken("rel-1"))?;
        Ok(desk)
    };
    let left = looked()?;
    let back = Leaving::back("somebody else goes on".into(), None)?;
    left.co("dev-9").leave(left.id(), "A", back)?;
    left.co("dev-3").take(left.id(), alone("A"))?;

    let closed = looked()?;
    closed.closes_gate("dev-9", &[ONE.parse()?])?;
    assert_eq!(closed.gate_owner()?, None);

    let merged = looked()?;
    assert!(!merged.ends_gate(&[ONE])?.is_empty());
    let failed = merged.gate_fails("dev-3")?;
    assert!(matches!(failed, Failed::Freed(_)), "{failed:?}");
    let task = merged.store().load(&merged.task)?;
    let look = task.ended_look("A").ok_or("what was found")?;
    assert_eq!(look.by.as_deref(), Some("dev-3"));
    Ok(())
}

/// Break: forget what a look of an older log showed of a row.
#[test]
fn what_a_look_of_an_older_log_showed_is_read() -> Outcome {
    let desk = desk("free (developer)")?;
    desk.write_as("manager", opened(&[ONE]))?;
    desk.write_as("rel-1", taken("rel-1"))?;
    desk.ends_gate(&[ONE])?;
    desk.write_as("rel-1", ended(Found::Works("both rows show".into())))?;
    let task = desk.store().load(&desk.task)?;
    let [("A", look)] = task.closing_looks()[..] else {
        return Err("one look closed the row".into());
    };
    assert!(look.to_string().ends_with("that it works: both rows show"));
    assert_eq!(desk.gate_owner()?, None);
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
    let of = |row: &str| -> Outcome<Option<Subtask>> {
        Ok(Some(format!("{}/{row}", desk.task).parse()?))
    };
    desk.ends_gate(&[ONE])?;
    assert_eq!(first(&desk)?, of("B")?);

    let Failed::Freed(row) = desk.gate_fails("rel-1")? else {
        return Err("the row is over".into());
    };
    assert_eq!(row.owner, "free (developer)");
    let task = desk.store().load(&desk.task)?;
    let left = task.row_lefts.get("A").ok_or("what was seen")?;
    assert_eq!(left.back.as_deref(), Some(MISSING));
    assert_eq!(left.done, ONE);
    assert_eq!(first(&desk)?, of("A")?);

    desk.co("dev-3").take(desk.id(), alone("A"))?;
    assert_eq!(first(&desk)?, of("B")?, "it is in somebody's hand");
    Ok(())
}

/// Breaks: list a row that does not work like one that nobody built; show all that was found, however long; or go on saying so
/// once somebody has it.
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
    desk.ends_gate(&[ONE])?;
    let long = "the second row is missing ".repeat(20);
    desk.co("rel-1").look_fails(desk.id(), "A", &long)?;
    let built = listed("A")?.ok_or("it is free")?;
    assert!(
        built.ends_with("is missing the second row is…)")
            && built.contains(" (built, and does not work: the second row is missing "),
        "{built}"
    );
    let never = listed("C")?.ok_or("it is free")?;
    assert!(!never.contains("built"), "{never}");

    desk.co("dev-9").take(desk.id(), alone("A"))?;
    let task = desk.store().load(&desk.task)?;
    assert_eq!(task.reopened("A"), None);
    Ok(())
}

/// Break: offer a row to its role that is meant for one member.
#[test]
fn a_row_of_one_member_alone_stays_theirs_when_it_does_not_work() -> Outcome {
    let desk = desk("only dev-9")?;
    desk.ends_gate(&[ONE])?;
    desk.gate_fails("rel-1")?;
    assert_eq!(desk.gate_owner()?.as_deref(), Some("only dev-9"));
    desk.co("dev-9").take(desk.id(), alone("A"))?;
    Ok(())
}

/// Break: leave out what merged for the row beside what it ended with.
#[test]
fn a_row_that_does_not_work_is_let_go_of_with_each_merge() -> Outcome {
    let desk = desk("free (developer)")?;
    desk.ends_gate(&[ONE])?;
    desk.links_gate("dev-9", NEXT)?;
    desk.merges_gate(NEXT)?;
    desk.gate_fails("rel-1")?;
    let task = desk.store().load(&desk.task)?;
    let left = task.row_lefts.get("A").ok_or("what was seen")?;
    assert_eq!(left.done, format!("{ONE}, {NEXT}"));
    Ok(())
}

/// Breaks, each in turn: free a row that its builder still has; one that was given up; one that no request built; or take a
/// word that says nothing.
#[test]
fn a_row_fails_only_once_its_merges_ended_it() -> Outcome {
    let open = desk("free (developer)")?;
    let refused = open.gate_fails("rel-1").refused();
    assert!(refused.contains("is not done yet"), "{refused}");
    open.ends_gate(&[ONE])?;
    let empty = open.co("rel-1").look_fails(open.id(), "A", " ").refused();
    assert!(empty.contains("say what does not work"), "{empty}");

    let dropped = desk("free (developer)")?;
    let how = How::Dropped("nobody needs a gate");
    dropped
        .co("team-lead")
        .finish(dropped.id(), "A", how, None::<&FakeGitHub>)?;
    let refused = dropped.gate_fails("rel-1").refused();
    assert!(refused.contains("was given up"), "{refused}");

    let bare = desk("free (developer)")?;
    let plan = bare.file("plan.md");
    let roof = "| C. the roof | free (developer) | | open |";
    assert!(plan.contains(roof), "{plan}");
    let done = plan.replace(roof, &roof.replace("open", "done"));
    fs::write(bare.path("plan.md"), done)?;
    let refused = bare.co("rel-1").look_fails(bare.id(), "C", MISSING);
    let refused = refused.refused();
    assert!(refused.contains("has no merged request"), "{refused}");
    Ok(())
}

/// Breaks, each in turn: go by the last line of each kind, and by no order; take a second line of a kind; or let one free the
/// row before it says what fails.
#[test]
fn a_member_hands_in_the_whole_word_that_a_row_fails_or_none_of_it() -> Outcome {
    let desk = desk("free (developer)")?;
    desk.ends_gate(&[ONE])?;
    let case = Case::of(desk)?;
    let says = |bodies: &[Body]| -> Outcome<bool> {
        let lines: Result<Vec<String>, _> = bodies
            .iter()
            .map(|body| case.event("rel-1", body.clone()))
            .collect();
        Ok(case.adds("rel-1", &case.log(), &lines?.join("\n"))?.is_ok())
    };
    let opened = || Body::from(opened(&[ONE]));
    let taken = || Body::from(taken("rel-1"));
    let fails = || Body::from(ended(Found::Fails(MISSING.into())));
    let works = || Body::from(ended(Found::Works("the gate opens".into())));
    let left = || Body::from(freed("dev-9"));

    assert!(says(&[opened(), taken(), fails(), left()])?, "the whole");
    assert!(says(&[opened(), taken(), fails()])?, "nobody has the row");
    for (why, said) in [
        ("the end first", vec![fails(), opened(), taken(), left()]),
        (
            "two ends",
            vec![opened(), taken(), works(), fails(), left()],
        ),
        ("freed first", vec![left(), opened(), taken(), fails()]),
        (
            "freed twice",
            vec![opened(), taken(), fails(), left(), left()],
        ),
        ("no end", vec![opened(), taken(), left()]),
        ("it works", vec![opened(), taken(), works(), left()]),
        ("freed alone", vec![left()]),
    ] {
        assert!(!says(&said)?, "{why}");
    }
    Ok(())
}

/// Breaks: refuse what a member says of a row in a closed task; or open a row there that nobody can take.
#[test]
fn a_row_that_fails_in_a_closed_task_stays_done() -> Outcome {
    let desk = desk("free (developer)")?;
    desk.ends_gate(&[ONE])?;
    let closed = StepTaken {
        step: "done".to_owned(),
        note: "the work is done".to_owned(),
    };
    desk.write_as("manager", closed)?;

    let failed = desk.gate_fails("rel-1")?;
    assert!(matches!(failed, Failed::Broken(_)), "{failed:?}");
    let task = desk.store().load(&desk.task)?;
    assert_eq!(task.failed_looks().count(), 1);
    assert_eq!(desk.gate_owner()?, None);
    Ok(())
}

/// The lead ends the row that a member's word freed. Break: refuse the next word on it, as nobody has the row.
#[test]
fn a_done_row_that_nobody_holds_opens_again_where_it_fails() -> Outcome {
    let desk = desk("free (developer)")?;
    desk.ends_gate(&[ONE])?;
    desk.gate_fails("rel-1")?;
    desk.closes_gate("team-lead", &[ONE.parse()?])?;
    assert_eq!(desk.gate_owner()?, None);

    let failed = desk.gate_fails("rel-1")?;
    assert!(matches!(failed, Failed::Freed(_)), "{failed:?}");
    assert_eq!(desk.gate_owner()?.as_deref(), Some("free (developer)"));
    let task = desk.store().load(&desk.task)?;
    assert_eq!(task.failed_rows().collect::<Vec<_>>(), ["A"]);
    Ok(())
}

/// The daemon applies what a member's command hands to it. Breaks, each in turn: refuse the whole word of a member that built
/// nothing; take a part of it, one under another name, one about a request that the row does not have, or one that opens a row
/// with no finding.
#[test]
fn the_daemon_takes_the_word_that_a_row_fails_as_a_whole() -> Outcome {
    let applied = || -> Outcome<Desk> {
        let mut desk = desk("free (developer)")?;
        desk.ends_gate(&[ONE])?;
        desk.applied_for("local_rel-1")?;
        Ok(desk)
    };
    let whole = applied()?;
    whole.gate_fails("rel-1")?;
    assert_eq!(whole.gate_owner()?.as_deref(), Some("free (developer)"));

    let shut = || ended(Found::Fails("the gate is shut".into()));
    let parts: [&[Body]; 5] = [
        &[opened(&[ONE]).into()],
        &[opened(&[ONE]).into(), taken("rel-1").into()],
        &[opened(&[ONE]).into(), taken("dev-3").into(), shut().into()],
        &[opened(&[NEXT]).into(), taken("rel-1").into(), shut().into()],
        &[
            opened(&[ONE]).into(),
            taken("rel-1").into(),
            ended(Found::Works("it opens".into())).into(),
        ],
    ];
    for part in parts {
        let desk = applied()?;
        let handed = desk.write_all_as("rel-1", part);
        assert!(handed.is_err(), "{part:?}");
        let task = desk.store().load(&desk.task)?;
        assert!(task.ended_look("A").is_none(), "{part:?}");
    }
    Ok(())
}

/// Breaks: end the row without a word to its builder, or to the lead that the builder has no row left; leave out what merged,
/// which nothing else tells the builder; or say it again at the next pass.
#[test]
fn the_builder_and_the_lead_hear_once_that_a_merged_row_is_done() -> Outcome {
    let desk = desk("free (developer)")?;
    let words = desk.ends_gate(&[ONE])?;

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

    let again = desk.ends_gate(&[ONE])?;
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

        let requests = BTreeSet::from([ChangeName::from(change)]);
        let words = desk.co("manager").end_merged(desk.id(), "A", &requests)?;
        let builder = words.iter().find(|word| word.member == "local_dev-9");
        let text = &builder.ok_or("the builder hears nothing")?.text;
        assert!(text.starts_with(&format!("{named} merged. ")), "{text}");
    }
    Ok(())
}

/// Breaks: leave a row open that another's requests built; end it with no request; end one that waits for nothing of them,
/// or a part of the named ones before a refusal; or take the word of who built none of it.
#[test]
fn a_row_that_another_one_built_ends_with_its_requests() -> Outcome {
    let rows_of = |desk: &Desk, rows: &[&str]| -> Outcome<Vec<Subtask>> {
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
        let rows = rows_of(&desk, rows)?;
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
    assert_eq!(task.ended_with("B"), named(&[ONE]));
    let twice = says("dev-9", &["B"])?.refused();
    assert!(twice.contains("is over already"), "{twice}");
    Ok(())
}

/// Break: ask for a request of the row's own, or for a member that took it, before it can fail.
#[test]
fn a_row_that_another_one_built_fails_like_any_other() -> Outcome {
    let mut desk = desk("free (developer)")?;
    let door = [Subtask {
        task: desk.id().clone(),
        row: "B".to_owned(),
    }];
    desk.co("dev-9").look_built(desk.id(), "A", &door)?;
    desk.applied_for("local_rel-1")?;
    desk.co("rel-1").look_fails(desk.id(), "B", MISSING)?;
    let row = desk.store().plan(&desk.task)?.open_row("B");
    assert_eq!(row.ok_or("a row")?.owner, "free (developer)");
    Ok(())
}

/// Break: have the daemon refuse the word of a row's builder on a row that is nobody's, in its own task or in another.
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
        let plan = desk.store().plan(task.as_str())?;
        assert!(plan.open_row(row).is_none(), "{row}");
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
    let plan = desk.file("plan.md");
    let taken = "| B. the door | dev-3 (took; was free (developer)) |";
    let plan = plan.replace("| B. the door | free (developer) |", taken);
    fs::write(desk.path("plan.md"), plan)?;
    let door = [Subtask {
        task: desk.id().clone(),
        row: "B".to_owned(),
    }];
    let taken = desk.co("dev-9").look_built(desk.id(), "A", &door).refused();
    assert!(taken.contains("is dev-3's"), "{taken}");
    Ok(())
}
