//! Who has which piece of work, and where the chat of its member goes on with it, as the logs of a store tell it.

use std::{
    collections::BTreeSet,
    error::Error,
    fs,
    slice,
};

use co_core::{
    At,
    Body,
    ChangeName,
    ChangeOpened,
    ChangeShown,
    Decision,
    PrCoworkers,
    PrOutside,
    PrSettled,
    PrState,
    TakeSaid,
    Taken,
    Verdict,
};
use co_fixtures::tasks::{
    TaskFolder,
    commit_id,
    linked,
    pull,
    session,
    subject,
    verdict_of,
};
use co_store::{
    action::Action,
    assignments::{
        Assignment,
        Assignments,
        Goes,
        Room,
    },
    log::LogRow as _,
    roster::{
        Assigned,
        Began,
        CLAUDE,
        Change,
        FOLDER,
        Holds,
        Released,
        Rest,
        Roster,
        Why,
    },
};
use jiff::SignedDuration;

type Outcome<T = ()> = Result<T, Box<dyn Error>>;

const URL: &str = "https://github.com/acme/site/pull/7";
const NUMBER: &str = "C-0001";
/// Who builds the row and opens its request.
const BUILDER: &str = "local_builder";
const READER: &str = "local_reader";
const OTHER: &str = "local_other";
/// In a conversation that knows the review, whatever else that knows.
const ANY: Goes = Goes::Itself { room: Room::Any };
/// In one that knows nothing else.
const APART: Goes = Goes::Itself { room: Room::Apart };
/// In the one that was begun for it.
const OWN: Goes = Goes::Itself { room: Room::Own };

/// A task with a row that its builder took and whose request is linked, and a staff of developers whose chats all change their
/// conversation. Each line is written a minute after the one before.
struct Case {
    folder: TaskFolder,
    task: String,
}

impl Case {
    fn open() -> Outcome<Case> {
        let folder = TaskFolder::open();
        let task = folder.create("Menu", &session("local_manager")).id;
        let case = Case { folder, task };
        for session in [BUILDER, READER, OTHER] {
            case.staff(Change::Hired {
                at: case.now(),
                session: session.to_owned(),
                name: session.replace("local_", ""),
                role: "developer".to_owned(),
                harness: CLAUDE.to_owned(),
            })?;
            case.begins(session, "first")?;
        }
        case.plan("builder (took; was free (developer))")?;
        case.takes(BUILDER, "Menu", None)?;
        case.write(BUILDER, linked(URL))?;
        Ok(case)
    }

    fn now(&self) -> At {
        self.folder.clock().pass(SignedDuration::from_mins(1));
        self.folder.store().reading().now().into()
    }

    fn staff(&self, change: Change) -> Outcome {
        let line = change.line()?;
        self.folder
            .store()
            .write(|write| write.add_lines(FOLDER, slice::from_ref(&line), "staff"))?;
        Ok(())
    }

    fn write(&self, by: &str, body: impl Into<Body>) -> Outcome {
        self.now();
        self.folder
            .append(&self.task, &session(by), body.into(), None)?;
        Ok(())
    }

    /// The plan has the row, whose owner cell is `owner`.
    fn plan(&self, owner: &str) -> Outcome {
        let plan = format!(
            "| row | owner | state |\n|---|---|---|\n| Menu | {owner} | open |\n"
        );
        fs::write(self.folder.root().join(&self.task).join("plan.md"), plan)?;
        Ok(())
    }

    /// `by` takes `row`, whose own conversation is another than `leaves`.
    fn takes(&self, by: &str, row: &str, leaves: Option<&str>) -> Outcome {
        let taken = Taken {
            role: "developer".to_owned(),
            member: by.to_owned(),
            name: by.replace("local_", ""),
            row: row.to_owned(),
            repos: Vec::new(),
            word: None,
            leaves: leaves.map(str::to_owned),
            said: TakeSaid::default(),
        };
        self.write(by, taken)
    }

    fn begins(&self, session: &str, conversation: &str) -> Outcome {
        self.staff(Change::from(Began {
            at: self.now(),
            session: session.to_owned(),
            conversation: format!("{session}-{conversation}"),
            empty: true,
        }))
    }

    /// The conversation of `session` knows `actions`, by the daemon's word where it `begun` it for them.
    fn knows(
        &self,
        session: &str,
        conversation: &str,
        begun: bool,
        actions: &[&str],
    ) -> Outcome {
        let actions = actions.iter().map(|action| self.action(action));
        self.staff(Change::Holds(Holds {
            at: self.now(),
            session: session.to_owned(),
            conversation: format!("{session}-{conversation}"),
            actions: actions.collect::<Outcome<_>>()?,
            begun,
            given: Vec::new(),
        }))
    }

    /// The work on the row that `typed` names, or the review under the name that it is.
    fn action(&self, typed: &str) -> Outcome<Action> {
        Ok(match typed.parse::<ChangeName>() {
            Ok(change) => Action::review("developer", change),
            Err(_) => format!("developer/work/{}/{typed}", self.task).parse()?,
        })
    }

    fn assigns(&self, session: &str, name: &str) -> Outcome {
        self.staff(Change::from(Assigned {
            at: self.now(),
            action: self.action(name)?,
            session: session.to_owned(),
            group: vec!["developer".to_owned()],
        }))
    }

    /// `session` has the review from the seat of a security auditor too.
    fn assigns_another(&self, session: &str, name: &str) -> Outcome {
        self.staff(Change::from(Assigned {
            at: self.now(),
            action: Action::review("security-auditor", name.parse::<ChangeName>()?),
            session: session.to_owned(),
            group: vec!["security-auditor".to_owned()],
        }))
    }

    fn releases(&self, session: &str, name: &str) -> Outcome {
        self.staff(Change::from(Released {
            at: self.now(),
            action: self.action(name)?,
            session: session.to_owned(),
            group: vec!["developer".to_owned()],
            why: Why::GivenBack,
        }))
    }

    fn have(&self) -> Outcome<Assignments> {
        let store = &**self.folder.store().reading();
        let roster = Roster::of(store)?;
        let chats: BTreeSet<String> = [BUILDER, READER, OTHER].map(str::to_owned).into();
        Ok(Assignments::of(store, (&roster, &chats))?)
    }

    /// Who has the review.
    fn reader(&self) -> Outcome<Option<Assignment>> {
        let have = self.have()?;
        Ok(have.iter().find(|one| one.group.is_some()).cloned())
    }

    /// Who has the review, by session.
    fn reads(&self) -> Outcome<Option<String>> {
        Ok(self.reader()?.map(|one| one.session))
    }

    /// What the chat of `session` goes on with next.
    fn next(&self, session: &str) -> Outcome<Option<String>> {
        let next = self
            .have()?
            .next(session)
            .map(|one| one.kept_by.to_string());
        Ok(next)
    }

    fn judges(&self, by: &str, decision: Decision) -> Outcome {
        let verdict = Verdict {
            subject: subject(URL).into(),
            ..verdict_of("developer", decision)
        };
        self.write(by, verdict)
    }
}

/// Breaks: let a seat stay with who gave it back, or whose verdict, or whose request's end came since; keep the second member
/// out; or end the seat that somebody has again after their verdict.
#[test]
fn a_seat_is_whose_the_log_gave_it_last_until_it_ends() -> Outcome {
    let case = Case::open()?;
    assert_eq!(case.reads()?, None);
    case.assigns(READER, URL)?;
    assert_eq!(case.reads()?.as_deref(), Some(READER));
    case.releases(READER, URL)?;
    assert_eq!(case.reads()?, None);
    case.assigns(READER, URL)?;
    case.assigns(OTHER, URL)?;
    assert_eq!(case.reads()?.as_deref(), Some(OTHER));
    case.judges(OTHER, Decision::Changes)?;
    assert_eq!(case.reads()?, None);
    case.assigns(OTHER, URL)?;
    let again = case.reader()?.ok_or("a reader")?;
    assert_eq!(again.since, again.took, "the first look is over");
    case.write(
        BUILDER,
        PrSettled {
            url: pull(URL).into(),
            state: PrState::Merged,
        },
    )?;
    assert_eq!(case.reads()?, None);
    Ok(())
}

/// Break: end each seat that a member has of a change with one of them.
#[test]
fn who_lets_one_of_two_seats_go_keeps_the_other() -> Outcome {
    let case = Case::open()?;
    case.assigns(READER, URL)?;
    case.assigns_another(READER, URL)?;
    case.releases(READER, URL)?;
    let left = case.reader()?.ok_or("a reader")?;
    assert_eq!(left.group, Some(vec!["security-auditor".to_owned()]));
    Ok(())
}

/// Break: count the time that a reader has from its last take, and each take gives it all of that again.
#[test]
fn a_seat_taken_again_keeps_its_first_moment() -> Outcome {
    let case = Case::open()?;
    case.assigns(READER, URL)?;
    let first = case.reader()?.ok_or("a reader")?;
    case.assigns(READER, URL)?;
    let again = case.reader()?.ok_or("a reader")?;
    assert_eq!(again.since, first.since);
    assert!(again.took > first.took);
    Ok(())
}

/// Breaks: know a seat by the name that it was assigned under, and a change that a request shows gets a second reader; or lose
/// a release under the other name.
#[test]
fn a_change_has_one_reader_under_both_names() -> Outcome {
    let case = Case::open()?;
    let other = "https://github.com/acme/site/pull/8";
    let change = NUMBER.parse()?;
    case.write(
        BUILDER,
        ChangeOpened {
            change,
            repo: pull(URL).repo,
            branch: "brakes".to_owned(),
            base: commit_id("b"),
            head: commit_id("a"),
        },
    )?;
    case.assigns(READER, NUMBER)?;
    assert_eq!(case.reads()?.as_deref(), Some(READER));
    case.write(
        BUILDER,
        ChangeShown {
            change,
            url: pull(other),
        },
    )?;
    let one = case.reader()?.ok_or("a reader")?;
    assert_eq!(one.action, case.action(other)?);
    case.assigns(OTHER, other)?;
    let have = case.have()?;
    let seats = have.iter().filter(|one| one.group.is_some());
    let readers: Vec<&str> = seats.map(|one| one.session.as_str()).collect();
    assert_eq!(readers, [OTHER]);
    case.releases(OTHER, other)?;
    case.assigns(READER, NUMBER)?;
    case.releases(READER, other)?;
    assert_eq!(case.reads()?, None);
    for name in [NUMBER, other] {
        case.assigns(READER, name)?;
    }
    case.releases(READER, other)?;
    assert_eq!(case.reads()?, None, "it had the seat under both");
    Ok(())
}

/// Breaks: go to the newest piece, and a row that was taken in the same turn never gets its conversation; or have the end of a
/// review pull its reader back to a row that only waits for its merge.
#[test]
fn a_row_goes_before_a_review_and_an_end_moves_nobody() -> Outcome {
    let case = Case::open()?;
    let first = format!("{BUILDER}-first");
    case.takes(BUILDER, "Menu", Some(&first))?;
    case.knows(BUILDER, "first", false, &["Bell"])?;
    case.assigns(BUILDER, URL)?;
    let row = case.action("Menu")?.to_string();
    assert_eq!(case.next(BUILDER)?, Some(row));

    let case = Case::open()?;
    case.knows(BUILDER, "first", false, &["Menu"])?;
    case.assigns(BUILDER, URL)?;
    let review = case.action(URL)?.to_string();
    assert_eq!(case.next(BUILDER)?, Some(review));
    case.begins(BUILDER, "second")?;
    case.knows(BUILDER, "second", true, &[URL])?;
    assert_eq!(case.next(BUILDER)?, None, "it is there");
    case.releases(BUILDER, URL)?;
    assert_eq!(
        case.next(BUILDER)?,
        None,
        "the older row is no reason to go"
    );
    let have = case.have()?;
    assert!(
        have.iter().any(|one| one.session == BUILDER),
        "it has the row"
    );
    Ok(())
}

/// Breaks: go to the row while its member rests, and the review that it still ends is not reached; or go nowhere.
#[test]
fn a_member_at_rest_goes_to_its_review_and_to_no_row() -> Outcome {
    let case = Case::open()?;
    let first = format!("{BUILDER}-first");
    case.takes(BUILDER, "Menu", Some(&first))?;
    case.knows(BUILDER, "first", false, &["Bell"])?;
    case.staff(Change::Rest(Rest {
        at: case.now(),
        name: "builder".to_owned(),
        by: "local_manager".to_owned(),
        why: "a test".to_owned(),
        size: None,
    }))?;
    assert_eq!(case.next(BUILDER)?, None);
    case.assigns(BUILDER, URL)?;
    let review = case.action(URL)?.to_string();
    assert_eq!(case.next(BUILDER)?, Some(review));
    Ok(())
}

/// Breaks: send a reader who began another conversation by a `/clear` after the take away from it; let the author read where the
/// work is known; or leave a reader whose conversation knows the review to take it by hand.
#[test]
fn a_reader_goes_where_the_review_is_known_and_an_author_where_nothing_else_is() -> Outcome
{
    let case = Case::open()?;
    case.knows(READER, "first", false, &["Bell"])?;
    case.assigns(READER, URL)?;
    let goes = |case: &Case| -> Outcome<Option<Goes>> {
        Ok(case.reader()?.and_then(|one| one.goes))
    };
    assert_eq!(goes(&case)?, Some(ANY));
    case.begins(READER, "cleared")?;
    assert_eq!(goes(&case)?, None, "its member chose this one");
    case.knows(READER, "cleared", false, &["Bell", URL])?;
    case.assigns(READER, URL)?;
    assert_eq!(goes(&case)?, Some(ANY), "what is new of it is laid there");

    case.knows(BUILDER, "first", false, &["Menu", URL])?;
    case.assigns(BUILDER, URL)?;
    assert_eq!(goes(&case)?, Some(APART));
    Ok(())
}

/// Breaks: send the reader of a coworker's request wherever the review is known; or take a stranger for a coworker.
#[test]
fn the_review_of_a_coworkers_request_has_a_conversation_of_its_own() -> Outcome {
    let case = Case::open()?;
    let opened = PrOutside {
        url: pull(URL),
        author: "ada".to_owned(),
    };
    case.write("co-watch", opened)?;
    case.assigns(READER, URL)?;
    let goes =
        || -> Outcome<Option<Goes>> { Ok(case.reader()?.and_then(|one| one.goes)) };
    assert_eq!(goes()?, Some(ANY));
    case.write("co-watch", PrCoworkers { url: pull(URL) })?;
    assert_eq!(goes()?, Some(OWN));
    Ok(())
}

/// Breaks: leave a reader in a conversation that knows nothing yet, where nothing lays the review; or in one that only its member's
/// take tells of, and the review begins over the memory of that row.
#[test]
fn a_reader_goes_to_the_review_whatever_its_conversation_was_given() -> Outcome {
    let case = Case::open()?;
    let review = case.action(URL)?.to_string();
    case.assigns(READER, URL)?;
    assert_eq!(case.next(READER)?.as_ref(), Some(&review), "it is new");
    case.begins(READER, "cleared")?;
    assert_eq!(case.next(READER)?, None, "it began since");
    case.takes(READER, "Bell", None)?;
    case.assigns(READER, URL)?;
    assert_eq!(case.next(READER)?, Some(review), "it is on a row");
    Ok(())
}

/// Breaks: lose the first of two reviews once the chat came to the second; go back and forth between them while both are open; or
/// leave a conversation that its member began.
#[test]
fn a_reader_of_two_reviews_goes_to_the_first_after_the_second() -> Outcome {
    let other = "https://github.com/acme/site/pull/8";
    for is_cleared in [false, true] {
        let case = Case::open()?;
        case.write(BUILDER, linked(other))?;
        case.assigns(READER, URL)?;
        case.assigns(READER, other)?;
        let [first, second] = [URL, other].map(|url| case.action(url));
        assert_eq!(case.next(READER)?, Some(second?.to_string()));
        case.begins(READER, "second")?;
        case.knows(READER, "second", true, &[other])?;
        assert_eq!(case.next(READER)?, None, "it reads the second");
        if is_cleared {
            case.begins(READER, "cleared")?;
        }
        case.releases(READER, other)?;
        let goes = (!is_cleared).then_some(first?.to_string());
        assert_eq!(case.next(READER)?, goes);
        case.begins(READER, "back")?;
        case.knows(READER, "back", true, &[URL])?;
        assert_eq!(case.next(READER)?, None, "it is there");
    }
    Ok(())
}

/// Breaks: read who has a review off what a conversation knows, which a member writes itself; or let the end of the row make
/// its builder's conversation one that knows nothing of it.
#[test]
fn what_a_conversation_knows_gives_its_member_nothing() -> Outcome {
    let case = Case::open()?;
    case.knows(READER, "first", false, &[URL])?;
    assert_eq!(case.reads()?, None);
    case.knows(BUILDER, "first", false, &["Menu"])?;
    case.plan("free (developer)")?;
    let have = case.have()?;
    assert!(have.iter().all(|one| one.session != BUILDER));
    case.assigns(BUILDER, URL)?;
    let reads = case.reader()?.ok_or("a reader")?;
    assert_eq!(reads.goes, Some(APART));
    Ok(())
}
