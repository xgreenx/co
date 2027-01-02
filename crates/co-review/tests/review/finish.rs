//! `co finish`: what ends a row and what keeps it open, who ends it, and which rows that opens.

use std::{
    collections::BTreeSet,
    fs,
    path::Path,
    slice,
    sync::{
        LazyLock,
        Mutex,
    },
};

use co_core::{
    Body,
    Decision,
    Finished,
    MetSaid,
    NamesChange as _,
    PartEnd,
    PrLinked,
    PrRow,
    PrSettled,
    PrState,
    PrTagged,
    ScopePlaces,
    Verdict,
};
use co_fixtures::{
    github::{
        Batch,
        FakeGitHub,
    },
    pr,
    tasks::{
        numbered,
        pull,
    },
};
use co_ledger::{
    Signature,
    gripes::{
        Counts,
        End,
        Gripe,
        Gripes,
        Mend,
        Minutes,
        Named,
        Naming,
        Standing,
        Which,
    },
};
use co_review::{
    company::CompanyError,
    finish::{
        Closed,
        Done,
        Finish,
        How,
        LiveLook,
        MetAnswer,
        Part,
        Proof,
    },
    hindsight::{
        RedRun,
        RowRuns,
        RunsOf,
        TellsRuns,
    },
    pr_row::JoinInto,
};
use co_store::{
    order::Subtask,
    page::{
        Page,
        Told,
    },
    task::{
        Task,
        Tasks as _,
    },
};
use jiff::{
    SignedDuration,
    Timestamp,
};

use crate::fixture::{
    Desk,
    Outcome,
    Refused,
    also,
    approve,
};

/// The pull request that a row of these tests leaves.
const ONE: &str = pr!(21);
const TWO: &str = pr!(22);
/// What was seen of a row live.
const LOOK: &str = "`co next` on the installed program: it names the row";

/// A row of one sentence done, with `results` and a look at it live.
fn done(results: &[Proof]) -> How<'_> {
    static SEEN: LazyLock<LiveLook> = LazyLock::new(|| LOOK.parse().expect("a look"));
    static WHOLE: LazyLock<[Part; 1]> =
        LazyLock::new(|| ["1=done".parse().expect("a part")]);
    How::Done(Done {
        results,
        seen: Some(&SEEN),
        parts: &*WHOLE,
        ..Done::default()
    })
}

/// A task whose plan has `lines`, each with a label, an owner, an `after` cell and a state, and dev-row and dev-two on
/// the staff.
fn desk(lines: &[&str]) -> Outcome<Desk> {
    let desk = Desk::open()?;
    for name in ["dev-row", "dev-two"] {
        desk.hire(name, "developer", "claude")?;
    }
    let table = "| task | owner | after | state |\n|---|---|---|---|\n";
    fs::write(
        desk.path("plan.md"),
        format!("{table}{}\n", lines.join("\n")),
    )?;
    Ok(desk)
}

impl Desk {
    fn task(&self) -> Outcome<Task> {
        Ok(self.store().load(&self.task)?)
    }

    /// `key` links `url`, which then stands as `state`.
    fn settled(&self, key: &str, url: &str, state: PrState) -> Outcome {
        self.linked_by(key, url)?;
        self.reported(url, state)
    }

    /// GitHub reports that `url` stands as `state`.
    pub(crate) fn reported(&self, url: &str, state: PrState) -> Outcome {
        let url = pull(url);
        self.write_as(
            "manager",
            PrSettled {
                url: url.into(),
                state,
            },
        )
    }

    fn linked_by(&self, key: &str, url: &str) -> Outcome {
        let (url, author) = (pull(url), String::new());
        self.write_as(
            key,
            PrLinked {
                url: url.into(),
                author,
            },
        )
    }

    fn ends(&self, key: &str, row: &str, how: How<'_>) -> Result<Finish, CompanyError> {
        self.co(key)
            .finish(self.id(), row, how, None::<&FakeGitHub>)
    }

    /// The end of `row`, which `key` calls and which goes through.
    fn ended(&self, key: &str, row: &str, how: How<'_>) -> Outcome<Closed> {
        match self.ends(key, row, how)? {
            Finish::Closed(closed) => Ok(*closed),
            Finish::Over { row, .. } => Err(format!("{} was over", row.id()).into()),
        }
    }
}

/// The rows that ended with it.
trait OtherRows {
    /// The other rows, each as `T-0001 B`.
    fn other_rows(&self) -> Vec<String>;
}

impl OtherRows for Closed {
    fn other_rows(&self) -> Vec<String> {
        self.others
            .iter()
            .map(|(task, row)| format!("{task} {}", row.id()))
            .collect()
    }
}

/// Break: leave out the event, and the log does not say what the row left; end every row of the plan.
#[test]
fn a_merged_request_of_the_owner_ends_the_row_and_the_log_says_so() -> Outcome {
    let desk = desk(&[
        "| A. one | free (developer) | | open |",
        "| B. two | dev-two | A | open |",
    ])?;
    desk.co("dev-row").take(desk.id(), "A")?;
    desk.settled("dev-row", ONE, PrState::Merged)?;
    let closed = desk.ended("dev-row", "A", done(&[]))?;
    assert_eq!(closed.results, [ONE]);
    assert_eq!(closed.other_rows(), [format!("{} B", desk.task)]);
    let plan = desk.file("plan.md");
    assert!(
        plan.contains("| A. one | dev-row (took; was free (developer)) | | done |"),
        "{plan}"
    );
    assert!(plan.contains("| B. two | dev-two | A | open |"), "{plan}");
    let finished = Finished {
        row: "A".into(),
        results: vec![ONE.into()],
        dropped: None,
        seen: Some(LOOK.into()),
        parts: vec![PartEnd {
            says: "one".into(),
            row: None,
        }],
        met: Vec::new(),
        beside: None,
        asked: Vec::new(),
    };
    let task = desk.task()?;
    let said = task.events.iter().filter(
        |event| matches!(&event.body, Body::Finished(kept) if **kept == finished),
    );
    assert_eq!(said.count(), 1);
    Ok(())
}

/// A change that was opened before a request showed it leaves that request, as one that was linked alone does. Break: look
/// for the requests of a row among its links.
#[test]
fn a_merged_request_that_shows_a_change_ends_the_row() -> Outcome {
    let desk = desk(&["| A. one | free (developer) | | open |"])?;
    desk.co("dev-row").take(desk.id(), "A")?;
    for body in numbered(ONE) {
        desk.write_as("dev-row", body)?;
    }
    let row = desk.co("dev-row").open_row(desk.id(), "A")?;
    desk.co("dev-row")
        .row_of(desk.id(), &pull(ONE).name(), Some(row))?;
    desk.reported(ONE, PrState::Merged)?;
    let closed = desk.ended("dev-row", "A", done(&[]))?;
    assert_eq!(closed.results, [ONE]);
    Ok(())
}

/// Breaks: hold the end of a row for its open design; or leave the design as what the row made, also where its link names
/// no row.
#[test]
fn a_design_neither_holds_a_row_s_end_nor_is_what_it_leaves() -> Outcome {
    for (merged, named) in [(false, true), (true, true), (false, false), (true, false)] {
        let desk = desk(&["| A. one | free (developer) | | open |"])?;
        desk.co("dev-row").take(desk.id(), "A")?;
        desk.linked_by("dev-row", TWO)?;
        let seat = PrTagged {
            url: pull(TWO).into(),
            importance: "design:developer".to_owned(),
            groups: vec![vec!["developer".to_owned()]],
            holds: ScopePlaces::default(),
            without: Vec::new(),
        };
        let of_row = PrRow {
            url: pull(TWO).into(),
            row: "A".to_owned(),
            beside: Vec::new(),
        };
        if named {
            desk.write_as("dev-row", of_row)?;
        }
        desk.write_as("manager", seat)?;
        if merged {
            desk.reported(TWO, PrState::Merged)?;
        }
        desk.settled("dev-row", ONE, PrState::Merged)?;
        let closed = desk.ended("dev-row", "A", done(&[]))?;
        assert_eq!(closed.results, [ONE], "merged: {merged}, named: {named}");
    }
    Ok(())
}

/// Breaks: let a row go while the request of another task holds its change unmerged; ask for proof once it merged; or
/// settle one that had merged at its record nowhere.
#[test]
fn a_row_waits_for_the_request_of_another_task_that_its_change_went_into() -> Outcome {
    let desk = desk(&[
        "| A. one | free (developer) | | open |",
        "| B. two | free (developer) | | open |",
    ])?;
    let other = desk.open_task("Another")?;
    for url in [ONE, TWO] {
        let (url, author) = (pull(url), String::new());
        desk.write_to(
            &other,
            "manager",
            PrLinked {
                url: url.into(),
                author,
            },
        )?;
    }
    let joins = |row: &str, url: &str, state: PrState| {
        desk.co("dev-row").take(desk.id(), row)?;
        let named = [row.to_owned()];
        let joined = desk.co("dev-row").rows_to_join(
            &pull(url),
            &named,
            JoinInto::Open { at: None },
        )?;
        let joined = Vec::from_iter(joined);
        desk.co("dev-row")
            .rows_go_along(&joined, (&pull(url), state))
    };
    assert_eq!(joins("A", ONE, PrState::Open)?, ["A"]);
    let refused = desk.ends("dev-row", "A", done(&[])).refused();
    assert!(refused.ends_with(&format!("first:\n- {ONE}")), "{refused}");
    desk.reported(ONE, PrState::Merged)?;
    assert_eq!(desk.ended("dev-row", "A", done(&[]))?.results, [ONE]);

    assert_eq!(joins("B", TWO, PrState::Merged)?, ["B"]);
    assert!(desk.task()?.merged(&pull(TWO)));
    assert_eq!(desk.ended("dev-row", "B", done(&[]))?.results, [TWO]);
    Ok(())
}

/// Break: write the event before the look at the state, and a second call rings everybody again.
#[test]
fn a_second_call_writes_nothing() -> Outcome {
    let desk = desk(&["| A. one | dev-row | | open |"])?;
    let result = [Proof::Request(pull(ONE))];
    desk.settled("dev-row", ONE, PrState::Merged)?;
    desk.ended("dev-row", "A", done(&result))?;
    let events = desk.task()?.events.len();
    let Finish::Over {
        row,
        at: Some((_, by)),
    } = desk.ends("dev-row", "A", done(&result))?
    else {
        return Err("the row ended twice".into());
    };
    assert_eq!((row.id(), by.as_str()), ("A", "dev-row"));
    assert_eq!(desk.task()?.events.len(), events);
    Ok(())
}

/// Break: take a row's word for its end: with nothing merged, with an open request, or with one closed unmerged.
#[test]
fn a_row_with_nothing_to_show_or_an_open_request_stays() -> Outcome {
    let desk = desk(&["| A. one | dev-row | | open |"])?;
    let refused = desk.ends("dev-row", "A", done(&[])).refused();
    assert!(
        refused.starts_with(&format!("nothing shows what row A of {} leaves", desk.task)),
        "{refused}"
    );
    desk.linked_by("dev-row", ONE)?;
    let missing = Proof::File(desk.path("report.md"));
    fs::write(desk.path("found.md"), "found\n")?;
    let found = Proof::File(desk.path("found.md"));
    let refused = desk
        .ends("dev-row", "A", done(slice::from_ref(&found)))
        .refused();
    assert_eq!(
        refused,
        format!(
            "row A of {} has open pull requests. Each is merged or closed first:\n- {ONE}",
            desk.task
        )
    );
    desk.settled("dev-row", ONE, PrState::Closed)?;
    let refused = desk
        .ends("dev-row", "A", done(&[Proof::Request(pull(ONE))]))
        .refused();
    assert_eq!(
        refused,
        format!("{ONE} was closed without a merge: name what came in its place.")
    );
    let refused = desk.ends("dev-row", "A", done(&[missing])).refused();
    assert!(refused.starts_with("no file stands at "), "{refused}");
    assert_eq!(
        desk.ended("dev-row", "A", done(slice::from_ref(&found)))?
            .results,
        [found.to_string()]
    );
    Ok(())
}

/// Breaks: hold a row by a request that its owner linked only to review it; let one that the owner opened go; or let one of
/// an outside author go that is linked for the row.
#[test]
fn an_outside_author_s_open_request_holds_the_row_it_is_linked_for_alone() -> Outcome {
    let row = ["| A. one | dev-row | | open |"];
    let linked_for_it = |desk: &Desk, url: &str| {
        let (url, row, beside) = (pull(url), "A".to_owned(), Vec::new());
        desk.write_as(
            "dev-row",
            PrRow {
                url: url.into(),
                row,
                beside,
            },
        )
    };
    let reviewed = desk(&row)?;
    let (url, author) = (pull(ONE), "octocat".to_owned());
    reviewed.write_as(
        "dev-row",
        PrLinked {
            url: url.into(),
            author,
        },
    )?;
    reviewed.settled("dev-row", TWO, PrState::Merged)?;
    linked_for_it(&reviewed, TWO)?;
    assert_eq!(reviewed.ended("dev-row", "A", done(&[]))?.results, [TWO]);

    let desk = desk(&row)?;
    desk.settled("dev-row", TWO, PrState::Merged)?;
    linked_for_it(&desk, TWO)?;
    desk.linked_by("dev-row", ONE)?;
    let held = desk.ends("dev-row", "A", done(&[])).refused();
    assert!(held.contains(&format!("- {ONE}")), "{held}");

    let (url, author) = (pull(ONE), "octocat".to_owned());
    desk.write_as(
        "dev-row",
        PrLinked {
            url: url.into(),
            author,
        },
    )?;
    linked_for_it(&desk, ONE)?;
    let held = desk.ends("dev-row", "A", done(&[])).refused();
    assert!(held.contains(&format!("- {ONE}")), "{held}");
    Ok(())
}

/// Break: hold a row by a request of another row its owner has there, or give one merge to two rows.
#[test]
fn a_request_of_the_owner_s_other_row_holds_no_named_result() -> Outcome {
    let desk = desk(&[
        "| A. one | dev-row | | open |",
        "| B. two | dev-row | | open |",
    ])?;
    desk.settled("dev-row", ONE, PrState::Merged)?;
    desk.linked_by("dev-row", TWO)?;
    let refused = desk.ends("dev-row", "A", done(&[])).refused();
    assert!(
        refused.contains(&format!("- {TWO}\nOne that belongs to another row")),
        "{refused}"
    );
    let one = [Proof::Request(pull(ONE))];
    assert_eq!(desk.ended("dev-row", "A", done(&one))?.results, [ONE]);
    desk.settled("dev-row", TWO, PrState::Merged)?;
    let two = [Proof::Request(pull(TWO))];
    assert_eq!(desk.ended("dev-row", "B", done(&two))?.results, [TWO]);
    Ok(())
}

/// Break: count each request of the owner, whatever row its link names.
#[test]
fn a_request_linked_for_a_row_holds_and_ends_that_row_alone() -> Outcome {
    let desk = desk(&[
        "| A. one | dev-row | | open |",
        "| B. two | dev-row | | open |",
    ])?;
    let linked_for = |url: &str, row: &str| -> Outcome {
        desk.linked_by("dev-row", url)?;
        let (url, row, beside) = (pull(url), row.to_owned(), Vec::new());
        desk.write_as(
            "dev-row",
            PrRow {
                url: url.into(),
                row,
                beside,
            },
        )
    };
    linked_for(ONE, "A")?;
    linked_for(TWO, "B")?;
    let refused = desk.ends("dev-row", "A", done(&[])).refused();
    assert!(refused.contains(ONE) && !refused.contains(TWO), "{refused}");
    desk.reported(ONE, PrState::Merged)?;
    assert_eq!(desk.ended("dev-row", "A", done(&[]))?.results, [ONE]);
    let named = [Proof::Request(pull(ONE))];
    let refused = desk.ends("dev-row", "B", done(&named)).refused();
    assert!(refused.contains(TWO), "{refused}");
    Ok(())
}

/// Breaks: end a row by the words given for another; name one that waits, has another request open or is somebody else's.
#[test]
fn a_merged_request_names_each_row_of_its_owner_that_owes_nothing_else() -> Outcome {
    let desk = desk(&[
        "| A. one | dev-row | | open |",
        "| B. two | dev-row | | open |",
        "| C. three | dev-row | | open |",
        "| D. four | dev-row | F | open |",
        "| E. five | dev-two | | open |",
        "| F. six | dev-two | | open |",
    ])?;
    desk.linked_by("dev-row", ONE)?;
    desk.linked_by("dev-row", TWO)?;
    let linked_for = |url: &str, row: &str, beside: &[&str]| {
        let (url, row) = (pull(url), row.to_owned());
        let beside = beside.iter().map(|&one| one.to_owned()).collect();
        desk.write_as(
            "dev-row",
            PrRow {
                url: url.into(),
                row,
                beside,
            },
        )
    };
    linked_for(ONE, "E", &["A", "B", "C", "D"])?;
    linked_for(TWO, "C", &[])?;
    desk.reported(ONE, PrState::Merged)?;
    let closed = desk.ended("dev-row", "A", done(&[]))?;
    assert_eq!(
        closed.beside.iter().map(|row| row.id()).collect::<Vec<_>>(),
        ["B"]
    );
    let named = format!("your row B too. Is that done? co finish {} B\n", desk.task);
    assert!(closed.to_string().contains(&named), "{closed}");
    assert!(
        desk.file("plan.md")
            .contains("| B. two | dev-row | | open |")
    );
    assert_eq!(desk.ended("dev-row", "B", done(&[]))?.results, [ONE]);
    Ok(())
}

/// Break: let any member of the task end a row, or its owner give it up.
#[test]
fn an_owner_or_a_lead_ends_a_row_and_a_lead_alone_gives_one_up() -> Outcome {
    let desk = desk(&[
        "| A. one | dev-row | | open |",
        "| B. two | dev-two | A | open |",
    ])?;
    desk.settled("dev-row", ONE, PrState::Merged)?;
    let refused = desk.ends("dev-two", "A", done(&[])).refused();
    assert!(
        refused.contains("is ended by its owner or the team lead"),
        "{refused}"
    );
    let refused = desk.ends("dev-row", "A", How::Dropped("no use")).refused();
    assert!(refused.contains("gives a row up"), "{refused}");
    let closed = desk.ended("team-lead", "A", How::Dropped("no use"))?;
    assert_eq!(
        (closed.results.len(), closed.other_rows()),
        (0, vec![format!("{} B", desk.task)])
    );
    assert!(
        desk.file("plan.md")
            .contains("| A. one | dev-row | | dropped |")
    );
    Ok(())
}

/// Break: name a row that waits for something else too, one a person holds, or none of another task's.
#[test]
fn only_a_row_that_waited_for_this_one_alone_starts() -> Outcome {
    let desk = desk(&[
        "| A. one | dev-row | | open |",
        "| B. two | dev-two | | open |",
        "| C. three | dev-two | A, B | open |",
        "| D. four | dev-two | A | held (a yes) |",
    ])?;
    let other = desk.open_task("Another")?;
    let plan = format!(
        "| task | owner | after | state |\n|---|---|---|---|\n| E. five | dev-two | {} A | open |\n",
        desk.task
    );
    fs::write(desk.store().root().join(&other).join("plan.md"), plan)?;
    desk.settled("dev-row", ONE, PrState::Merged)?;
    let closed = desk.ended("dev-row", "A", done(&[Proof::Request(pull(ONE))]))?;
    assert_eq!(closed.other_rows(), [format!("{other} E")]);
    Ok(())
}

/// Break: write `done` nowhere and say it is written.
#[test]
fn a_row_of_a_table_without_a_state_is_refused() -> Outcome {
    let desk = desk(&[])?;
    fs::write(
        desk.path("plan.md"),
        "| task | owner |\n|---|---|\n| A. one | dev-row |\n",
    )?;
    desk.settled("dev-row", ONE, PrState::Merged)?;
    let one = [Proof::Request(pull(ONE))];
    let refused = desk.ends("dev-row", "A", done(&one)).refused();
    assert!(refused.contains("has no `state` column"), "{refused}");
    Ok(())
}

/// Break: take every merged request of the owner for what a row leaves, though nobody took the row.
#[test]
fn a_row_that_nobody_took_ends_by_the_merged_request_it_names() -> Outcome {
    let named = format!("| B. two, {TWO} | dev-row | | open |");
    let desk = desk(&["| A. one | dev-row | | open |", &named])?;
    desk.settled("dev-row", ONE, PrState::Merged)?;
    desk.settled("dev-row", TWO, PrState::Merged)?;
    let refused = desk.ends("dev-row", "A", done(&[])).refused();
    assert!(
        refused.starts_with("nothing shows what row A of"),
        "{refused}"
    );
    assert_eq!(desk.ended("dev-row", "B", done(&[]))?.results, [TWO]);
    Ok(())
}

/// Break: read how its requests stand before a row is given up.
#[test]
fn a_row_is_given_up_while_github_is_silent() -> Outcome {
    let desk = desk(&["| A. one | dev-row | | open |"])?;
    desk.linked_by("dev-row", ONE)?;
    let silent = FakeGitHub {
        failing: BTreeSet::from([Batch::PrStates]),
        ..FakeGitHub::default()
    };
    let mut lead = desk.co("team-lead");
    assert!(
        lead.finish(desk.id(), "A", done(&[]), Some(&silent))
            .is_err()
    );
    let given_up = lead.finish(desk.id(), "A", How::Dropped("no use"), Some(&silent))?;
    assert!(matches!(given_up, Finish::Closed(_)));
    Ok(())
}

/// Break: keep a file as typed, and the log names one that nobody finds from another folder.
#[test]
fn a_file_is_kept_by_its_whole_path() -> Outcome {
    let from = |text: &str| -> Outcome<String> {
        Ok(text
            .parse::<Proof>()?
            .from_folder(Path::new("/work/one"))
            .to_string())
    };
    assert_eq!(from("docs/design.md")?, "/work/one/docs/design.md");
    assert_eq!(from("/else/design.md")?, "/else/design.md");
    assert_eq!(from(ONE)?, ONE);
    Ok(())
}

/// Breaks: end a built row with a link alone, or by a mark that its text only names; ask a row that leaves something to
/// read; lose what was typed.
#[test]
fn a_row_that_changes_a_program_ends_with_what_was_seen_of_it_live() -> Outcome {
    let desk = desk(&[
        "| A. **one** `[build]` | dev-row | | open |",
        "| B. **two** `[no build]` | dev-row | | open |",
        "| C. three | dev-row | | open |",
        "| D. four | dev-row | | open |",
        "| E. **five** `[build]`, unlike a row marked `[no build]` | dev-row | | open |",
    ])?;
    let whole = ["1=done".parse()?];
    let unseen = |results| {
        How::Done(Done {
            results,
            seen: None,
            parts: &whole,
            ..Done::default()
        })
    };
    let page = [Proof::Link("https://example.org/run/7".into())];
    fs::write(desk.path("found.md"), "found\n")?;
    let found = [Proof::File(desk.path("found.md"))];
    let task = &desk.task;
    for left in [&page, &found] {
        let refused = desk.ends("dev-row", "A", unseen(left)).refused();
        let again = format!(
            "\nco finish {task} A --result {} --part 1=done --seen \"<",
            left[0]
        );
        assert!(refused.contains(&again), "{refused}");
    }
    for row in ["C", "E"] {
        let refused = desk.ends("dev-row", row, unseen(&page)).refused();
        assert!(refused.contains("It changes a program"), "{row}: {refused}");
    }
    desk.ended("dev-row", "B", unseen(&page))?;
    desk.ended("dev-row", "D", unseen(&found))?;
    assert_eq!(
        desk.ended("dev-row", "A", done(&page))?.results,
        [page[0].to_string()]
    );
    let index = desk.store().index()?;
    let shown =
        Page::of(desk.store(), &index, &desk.task()?, Told::default())?.to_string();
    assert!(
        shown.contains(&format!("stood\n  A: {LOOK}\n    done: one\n")),
        "{shown}"
    );
    Ok(())
}

/// Breaks: take a link, a word or several lines for what was seen.
#[test]
fn a_link_alone_says_nothing_of_what_was_seen() {
    for text in [
        "",
        "works",
        "https://example.org/run/7",
        "see https://example.org/run/7",
        "ran it\nand it worked well",
    ] {
        assert!(text.parse::<LiveLook>().is_err(), "{text:?}");
    }
    assert!(LOOK.parse::<LiveLook>().is_ok());
}

/// Breaks: end a row with a sentence that nobody answered for; take a number twice or past the last; take a row that is not
/// there, is over or is the one that ends; lose what was typed.
#[test]
fn a_row_ends_once_each_of_its_sentences_is_done_or_has_a_row() -> Outcome {
    let desk = desk(&[
        "| A. **The page opens** `[build]` (item 4. of the list). It shows `a. B` and a link. A test holds each | dev-row | | open |",
        "| B. two | dev-two | | open |",
        "| C. three | dev-two | | done |",
    ])?;
    let page = [Proof::Link("https://example.org/run/7".into())];
    let seen = LOOK.parse()?;
    let end = |parts: &[&str]| -> Outcome<Result<Finish, CompanyError>> {
        let parts = parts
            .iter()
            .map(|part| part.parse())
            .collect::<Result<Vec<Part>, _>>()?;
        let how = How::Done(Done {
            results: &page,
            seen: Some(&seen),
            parts: &parts,
            ..Done::default()
        });
        Ok(desk.ends("dev-row", "A", how))
    };
    let task = &desk.task;
    let refused = end(&["1=done"])?.refused();
    let open = "for these:\n2. It shows a. B and a link.\n3. A test holds each\nWhat is not done";
    assert!(refused.contains(open), "{refused}");
    let again = format!(
        "co finish {task} A --result {} --part 1=done --seen '{LOOK}' --part \"2-3=<done, or the row that has it now>\"",
        page[0]
    );
    assert!(refused.ends_with(&again), "{refused}");
    for (parts, why) in [
        (["1-4=done", "2=B"], "has no sentence 4: there are 3."),
        (["1-3=done", "2=B"], "answers twice for sentence 2."),
        (["1-2=done", "3=A"], "A is no other open row"),
        (["1-2=done", "3=C"], "C is no other open row"),
        (["1-2=done", "3=Nobody"], "Nobody is no other open row"),
    ] {
        let refused = end(&parts)?.refused();
        assert!(refused.contains(why), "{refused}");
    }
    let Finish::Closed(closed) = end(&["1-2=done", "3=B"])?? else {
        return Err("it was over".into());
    };
    assert!(
        closed
            .to_string()
            .contains("\nRow B has now: A test holds each\n"),
        "{closed}"
    );
    let index = desk.store().index()?;
    let shown =
        Page::of(desk.store(), &index, &desk.task()?, Told::default())?.to_string();
    assert!(
        shown.contains(
            "    done: It shows a. B and a link.\n    in B: A test holds each\n"
        ),
        "{shown}"
    );
    Ok(())
}

/// Break: count the sentences of a row's own text alone, and one that was given to it is lost as it ends.
#[test]
fn a_row_answers_for_the_sentence_that_another_gave_it() -> Outcome {
    let desk = desk(&[
        "| A. One. Two | dev-row | | open |",
        "| B. three | dev-two | | open |",
    ])?;
    let page = [Proof::Link("https://example.org/run/7".into())];
    let seen = LOOK.parse()?;
    let end = |key: &str, row: &str, parts: &[Part]| {
        let done = Done {
            results: &page,
            seen: Some(&seen),
            parts,
            ..Done::default()
        };
        desk.ends(key, row, How::Done(done))
    };
    end("dev-row", "A", &["1=done".parse()?, "2=B".parse()?])?;
    let refused = end("dev-two", "B", &["1=done".parse()?]).refused();
    assert!(refused.contains("for these:\n2. Two\n"), "{refused}");
    end("dev-two", "B", &["1-2=done".parse()?])?;
    Ok(())
}

/// Breaks: read a part without a number or without how it stands; count a range from its end.
#[test]
fn a_part_names_sentences_and_how_they_stand() {
    for text in [
        "done",
        "=done",
        "1=",
        "0=done",
        "3-1=done",
        "one=done",
        "1=two words",
        "1,=done",
        "2-3=<done, or the row that has it now>",
    ] {
        assert!(text.parse::<Part>().is_err(), "{text}");
    }
    let part: Part = "4,1-3,6=T-0002/Menu".parse().expect("a part");
    assert_eq!(part.to_string(), "1-4,6=T-0002/Menu");
}

/// A queue in which the same command of `dev-row` for row A ended red so often, after ten minutes' wait.
#[derive(Debug)]
struct Red(usize);

impl TellsRuns for Red {
    fn runs(&self, of: RunsOf<'_>) -> RowRuns {
        let times = if (of.owner, of.row) == ("dev-row", "A") {
            self.0
        } else {
            0
        };
        let run = RedRun {
            command: "cargo test".into(),
            took: SignedDuration::from_mins(2),
        };
        RowRuns {
            red: vec![run; times],
            waited: SignedDuration::from_mins(10),
        }
    }
}

/// Row A of `dev-row`, on whose request a reviewer took a yes back, and whose tests ended red five times.
fn hard() -> Outcome<Desk> {
    let desk = desk(&[
        "| A. one | free (developer) | | open |",
        "| B. two | dev-row | | open |",
    ])?;
    desk.co("dev-row").take(desk.id(), also("A"))?;
    desk.linked_by("dev-row", ONE)?;
    desk.write_as(
        "dev-row",
        PrRow {
            url: pull(ONE).into(),
            row: "A".into(),
            beside: Vec::new(),
        },
    )?;
    let yes = Verdict {
        decision: Decision::Approve,
        name: "ada".into(),
        ..approve(ONE, "reviewer", &[])
    };
    desk.write_as("peer", yes.clone())?;
    let desk = desk.later();
    desk.write_as(
        "peer",
        Verdict {
            decision: Decision::Changes,
            ..yes
        },
    )?;
    desk.reported(ONE, PrState::Merged)?;
    Ok(desk)
}

/// Breaks: end the row though something is unanswered; print the list without the command that answers; lose what was
/// answered.
#[test]
fn a_row_that_went_wrong_ends_once_its_owner_said_what_of_each() -> Outcome {
    let desk = hard()?;
    let runs = Red(5);
    let seen: LiveLook = LOOK.parse()?;
    let parts = ["1=done".parse()?];
    let end = |met: &[MetAnswer]| {
        let done = Done {
            results: &[],
            seen: Some(&seen),
            parts: &parts,
            met,
            runs: Some(&runs),
        };
        desk.ends("dev-row", "A", How::Done(done))
    };
    let refused = end(&[]).refused();
    assert!(
        refused.contains("\n1. `cargo test` ended red 5 times: 10 min\n"),
        "{refused}"
    );
    assert!(
        refused.contains(&format!("\n2. ada took a yes on {ONE} back: 0 min\n")),
        "{refused}"
    );
    assert!(
        refused.ends_with(" --met \"1=<N-…, fault what, or once why>\" --met \"2=<N-…, fault what, or once why>\""),
        "{refused}"
    );
    let one = "1=once the runner had no disk left".parse()?;
    let refused = end(slice::from_ref(&one)).refused();
    assert!(!refused.contains("\n1. "), "{refused}");
    assert!(
        refused.contains(" --met '1=once the runner had no disk left' ")
            && refused.ends_with(" --met \"2=<N-…, fault what, or once why>\""),
        "{refused}"
    );
    assert!(desk.file("plan.md").contains("| open |"));
    let Finish::Closed(closed) = end(&[one, "2=once ada read an old commit".parse()?])?
    else {
        return Err("the row was over".into());
    };
    let said = closed
        .task
        .events
        .iter()
        .rev()
        .find_map(|event| match &event.body {
            Body::Finished(finished) => Some(&finished.met),
            _ => None,
        });
    let said = said.ok_or("no end")?;
    assert_eq!(said[0].what, "`cargo test` ended red 5 times: 10 min");
    assert_eq!(
        said[0].said,
        MetSaid::Once("the runner had no disk left".into())
    );
    assert_eq!(said.len(), 2);
    Ok(())
}

impl Desk {
    /// Row A of [`hard`], ended by its owner with `met` said of what went wrong.
    fn ended_with(&self, met: &[&str]) -> Result<Finish, CompanyError> {
        let met: Vec<MetAnswer> = met
            .iter()
            .map(|text| text.parse().expect("an answer"))
            .collect();
        let done = Done {
            results: &[],
            seen: Some(&LOOK.parse().expect("a look")),
            parts: &["1=done".parse().expect("a part")],
            met: &met,
            runs: Some(&Red(5)),
        };
        self.ends("dev-row", "A", How::Done(done))
    }

    /// The gripes, by id.
    fn gripes(&self) -> Outcome<Vec<Gripe>> {
        let gripes = Gripes::of(self.store())?;
        let mut gripes: Vec<Gripe> = gripes.by_cost().into_iter().cloned().collect();
        gripes.sort_by_key(|gripe| gripe.id);
        Ok(gripes)
    }

    /// `text` named by `by` as a gripe of its own.
    fn griped(&self, by: &str, text: &str) -> Outcome {
        self.griped_as(by, text, None)
    }

    fn griped_as(&self, by: &str, text: &str, counts: Option<Counts>) -> Outcome {
        let naming = Naming {
            at: self.store().now().into(),
            by: by.into(),
            row: None,
            text: text.into(),
            minutes: None,
            counts,
        };
        let gripes = Gripes::of(self.store())?;
        let named = gripes.name(Which::New, naming, &self.config().approvals, |_| {
            unreachable!("no gripe ended")
        })?;
        let Named::Recorded { line, .. } = named else {
            return Err("a new gripe is recorded".into());
        };
        self.store()
            .write(|write| write.add_rows(slice::from_ref(&line), "gripe"))?;
        Ok(())
    }
}

/// Breaks: record the end without the id of the gripe; leave the lost minutes or the row out; read the list once for all
/// answers, so that two new gripes take one id.
#[test]
fn a_fault_goes_on_the_list_of_gripes_and_its_id_into_the_end() -> Outcome {
    let desk = hard()?;
    let Finish::Closed(closed) = desk.ended_with(&[
        "1=fault the tests need a disk",
        "2=fault verdicts read stale commits",
    ])?
    else {
        return Err("the row was over".into());
    };
    let gripes = desk.gripes()?;
    let [disk, stale, _] = &gripes[..] else {
        return Err(format!("{gripes:?}").into());
    };
    let said = closed
        .task
        .events
        .iter()
        .rev()
        .find_map(|event| match &event.body {
            Body::Finished(finished) => {
                Some(finished.met.iter().map(|end| end.said.clone()).collect())
            }
            _ => None,
        });
    assert_eq!(
        said,
        Some(vec![MetSaid::Fault(disk.id), MetSaid::Fault(stale.id)])
    );
    assert_eq!(disk.text(), "the tests need a disk");
    assert_eq!((disk.minutes(), stale.minutes()), (Minutes(10), Minutes(0)));
    let first = &disk.named[0];
    assert_eq!(first.by, "dev-row");
    assert_eq!(
        first.row.as_ref().map(ToString::to_string),
        Some(format!("{}/A", desk.id()))
    );
    Ok(())
}

/// Breaks: record a fault beside one that says the same; write the first fault though the second is refused; refuse the
/// one named by its id.
#[test]
fn a_fault_near_a_gripe_ends_nothing_until_its_member_says_which_it_is() -> Outcome {
    let desk = hard()?;
    desk.griped("ada", "tests need too much disk")?;
    let once = "2=once ada read an old commit";
    let refused = desk
        .ended_with(&["1=fault the tests need a disk", once])
        .refused();
    assert!(
        refused.contains("\n1. `cargo test` ended red 5 times: 10 min\n   G-0001: tests need too much disk\n"),
        "{refused}"
    );
    let new = [
        "1=new fault the oven has no door",
        "2=fault the tests need a disk",
    ];
    assert!(desk.ended_with(&new).refused().contains("   G-0001: "));
    assert!(
        desk.ended_with(&["1=G-0007", once])
            .refused()
            .contains("G-0007 is no gripe")
    );
    assert_eq!(desk.gripes()?[0].named.len(), 1);
    assert_eq!(desk.gripes()?.len(), 1, "a refused end records no gripe");

    desk.ended_with(&["1=G-0001", once])?;
    let gripes = desk.gripes()?;
    assert_eq!(gripes[0].named.len(), 2);
    assert_eq!(gripes[0].minutes(), Minutes(10));
    Ok(())
}

/// Breaks: a gripe of its own for each row's waits; one whose mend is done stays over though rows wait again; one that
/// the manager ended with a no opens at the next row.
#[test]
fn co_counts_what_the_runs_of_every_row_waited_on_one_gripe() -> Outcome {
    let rows = ["A. one", "B. two", "C. three"]
        .map(|row| format!("| {row} | dev-row | | open |"));
    let desk = desk(&rows.each_ref().map(String::as_str))?;
    for row in ["A", "B", "C"] {
        desk.co("dev-row").take(desk.id(), also(row))?;
    }
    let page = [Proof::Link("https://example.org/run/7".into())];
    let end = |row: &str| {
        let done = Done {
            results: &page,
            seen: Some(&LOOK.parse().expect("a look")),
            parts: &["1=done".parse().expect("a part")],
            runs: Some(&Red(0)),
            ..Done::default()
        };
        desk.ends("dev-row", row, How::Done(done))
    };
    let answered = |end: End| -> Outcome {
        let signature = Signature {
            by: "manager",
            at: desk.store().now().into(),
        };
        let waits = desk.gripes()?.remove(0).id;
        let (_, line) = Gripes::of(desk.store())?.end(
            waits,
            end,
            signature,
            &desk.config().approvals,
        )?;
        Ok(desk
            .store()
            .write(|write| write.add_rows(slice::from_ref(&line), "gripe ended"))?)
    };
    end("A")?;
    let mend: Subtask = format!("{}/A", desk.id()).parse()?;
    answered(End::Subtask { subtask: mend })?;
    end("B")?;
    let opened = desk.gripes()?;
    assert_eq!((opened.len(), opened[0].minutes()), (1, Minutes(20)));
    let standing = opened[0].standing(|subtask| Mend::of(desk.store(), subtask))?;
    assert_eq!(standing, Standing::Open);

    let reason = "one more machine came".to_owned();
    answered(End::No { reason })?;
    end("C")?;
    let held = desk.gripes()?;
    assert_eq!((held.len(), held[0].minutes()), (1, Minutes(20)));
    Ok(())
}

/// Breaks: know the gripe of the waits by its text alone; or no longer know one that a line without its kind began.
#[test]
fn the_gripe_of_the_waits_is_known_by_its_kind() -> Outcome {
    let ends = |text: &str, counts: Option<Counts>| -> Outcome<Vec<usize>> {
        let desk = desk(&["| A. one | dev-row | | open |"])?;
        desk.co("dev-row").take(desk.id(), also("A"))?;
        desk.griped_as("co", text, counts)?;
        let done = Done {
            results: &[Proof::Link("https://example.org/run/7".into())],
            seen: Some(&LOOK.parse().expect("a look")),
            parts: &["1=done".parse().expect("a part")],
            runs: Some(&Red(0)),
            ..Done::default()
        };
        desk.ends("dev-row", "A", How::Done(done))?;
        Ok(desk.gripes()?.iter().map(|one| one.named.len()).collect())
    };
    assert_eq!(ends("the runs stood in line", Some(Counts::Queue))?, [2]);
    assert_eq!(ends("waits in the queue of runs", None)?, [2]);
    assert_eq!(ends("the runs stood in line", None)?, [1, 1]);
    Ok(())
}

/// The queue as [`Red`] has it, with the command and what it was asked for.
#[derive(Debug, Default)]
struct Asked {
    command: String,
    since: Mutex<Vec<(Timestamp, Timestamp)>>,
}

impl TellsRuns for Asked {
    fn runs(&self, of: RunsOf<'_>) -> RowRuns {
        let mut since = self.since.lock().expect("one thread");
        since.push((of.since, of.rowless_since));
        let run = RedRun {
            command: self.command.clone(),
            took: SignedDuration::from_mins(1),
        };
        RowRuns {
            red: vec![run; 5],
            ..RowRuns::default()
        }
    }
}

/// Breaks: ask for the runs that name no row from the take on, and the second of two rows counts those of the first
/// again; store a command with a credential in it.
#[test]
fn a_row_counts_no_run_of_the_row_before_and_stores_no_credential() -> Outcome {
    let desk = desk(&[
        "| A. one | dev-row | | open |",
        "| B. two | dev-row | | open |",
    ])?;
    desk.co("dev-row").take(desk.id(), "A")?;
    desk.co("dev-row").take(desk.id(), also("B"))?;
    let desk = desk.later();
    let runs = Asked {
        command: format!("cargo test --token ghp_{}", "a1B2".repeat(9)),
        ..Asked::default()
    };
    for row in ["A", "B"] {
        let done = Done {
            results: &[Proof::Link("https://example.org/run/7".into())],
            seen: Some(&LOOK.parse()?),
            parts: &["1=done".parse()?],
            met: &["1=once the runner had no disk left".parse()?],
            runs: Some(&runs),
        };
        desk.ends("dev-row", row, How::Done(done))?;
    }
    let task = desk.task()?;
    let mut ends = task.events.iter().filter_map(|event| match &event.body {
        Body::Finished(end) => Some((Timestamp::from(event.at), end)),
        _ => None,
    });
    let (first, end) = ends.next().ok_or("no end")?;
    assert_eq!(
        end.met[0].what,
        "`a command that holds a credential` ended red 5 times: 5 min"
    );
    let since = runs.since.lock().expect("one thread");
    assert_eq!(since[0].0, since[0].1);
    assert_eq!(since[1].1, first);
    assert!(first > since[1].0, "the end comes after the take");
    Ok(())
}

/// The watcher ends row A at its merge. Break: look for ends that the member wrote itself, and the runs of A count for B.
#[test]
fn a_row_counts_no_run_from_before_an_end_that_somebody_else_wrote() -> Outcome {
    let desk = desk(&[
        "| A. one | dev-row | | open |",
        "| B. two | dev-row | | open |",
    ])?;
    desk.co("dev-row").take(desk.id(), "A")?;
    desk.co("dev-row").take(desk.id(), also("B"))?;
    let desk = desk.later();
    let end = Finished {
        row: "A".to_owned(),
        results: Vec::new(),
        dropped: None,
        seen: None,
        parts: Vec::new(),
        met: Vec::new(),
        beside: None,
        asked: Vec::new(),
    };
    desk.write_as("manager", end)?;
    let ended = desk.task()?.events.last().ok_or("the end")?.at;
    let runs = Asked::default();
    let done = Done {
        results: &[Proof::Link("https://example.org/run/7".into())],
        seen: Some(&LOOK.parse()?),
        parts: &["1=done".parse()?],
        met: &["1=once the runner had no disk left".parse()?],
        runs: Some(&runs),
    };
    desk.ends("dev-row", "B", How::Done(done))?;
    let since = runs.since.lock().expect("one thread");
    assert_eq!(since[0].1, Timestamp::from(ended));
    Ok(())
}

/// Break: ask whoever ends the row, and a lead has to say why another's tests were red.
#[test]
fn only_the_owner_of_a_row_is_asked_what_went_wrong() -> Outcome {
    let desk = hard()?;
    let runs = Red(5);
    let done = How::Done(Done {
        runs: Some(&runs),
        seen: Some(&LOOK.parse()?),
        parts: &["1=done".parse()?],
        ..Done::default()
    });
    desk.ended("team-lead", "A", done)?;
    Ok(())
}

/// Break: take any text for an answer, and `nothing` ends every row again.
#[test]
fn an_answer_is_a_note_or_a_reason_of_a_few_words() {
    for text in [
        "1=N-0001",
        "1=G-0001",
        "2=once the runner had no disk",
        "2=fault the runner's disk is small",
        "2=new fault the runner's disk is small",
    ] {
        let answer: MetAnswer = text.parse().expect("an answer");
        assert_eq!(answer.to_string(), text);
    }
    for text in [
        "1=nothing",
        "1=once",
        "1=once bad luck",
        "1=fault bad luck",
        "1=new gripe the disk is small",
        "1=oncethe runner had none",
        "N-0001",
        "x=N-0001",
    ] {
        assert!(text.parse::<MetAnswer>().is_err(), "{text}");
    }
}
