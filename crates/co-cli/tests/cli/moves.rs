//! The way of one member between the pieces of its work, through its own commands: what it takes next, what comes back to it,
//! and in which conversation it goes on with each. No model, request or code stands behind it.

use std::{
    error::Error,
    fs,
    path::PathBuf,
};

use co_core::{
    Body,
    PrRow,
    daemon::{
        Request,
        Route as _,
    },
};
use co_fixtures::tasks::{
    TaskFolder,
    linked,
    pull,
    session,
};
use co_messages::{
    envelope::StandsRoute,
    msg::decisions::DecisionsRoute,
    question::RaisedRoute,
    queue::Item,
};
use co_review::at_rest::{
    Moves,
    MovesRoute,
};
use co_store::{
    action::Action,
    log::LogRow as _,
    raised::TaskQuestions,
    roster::{
        Began,
        Change,
        FOLDER,
        Holds,
        Roster,
    },
    store::StoreError,
};
use jiff::{
    SignedDuration,
    Timestamp,
};
use serde::de::IgnoredAny;
use tempfile::TempDir;

use crate::{
    member::Member,
    ran::short_home,
    stand_in::{
        Answer,
        StandIn,
    },
};

type Outcome<T = ()> = Result<T, Box<dyn Error>>;

/// The member, whom the shipped settings begin anew, and its session.
const NAME: &str = "dev-2";
const SESSION: &str = "local_dev-2";
/// The conversations that it runs, one after the other.
const FIRST: &str = "claude-first";
const SECOND: &str = "claude-second";
/// The request of its first row.
const MENU: &str = "https://github.com/acme/shop/pull/41";
/// Its review of another's.
const REVIEW: &str = "developer/review/acme/shop#42";

/// What tells it that its next piece begins in an empty conversation.
const ANEW: &str = "which begins in an empty conversation";

/// The member at a task with two rows.
struct Way {
    folder: TaskFolder,
    home: TempDir,
    task: String,
}

impl Way {
    fn open() -> Outcome<Way> {
        let folder = TaskFolder::open();
        let task = folder.staffed().id;
        let home = short_home();
        let way = Way { folder, home, task };
        let stand_in = StandIn {
            home: way.home.path(),
            tasks: way.folder.root(),
        };
        stand_in.serve(
            |asked: Request<Option<IgnoredAny>>| match asked.route.as_str() {
                MovesRoute::NAME => Answer::of(&Moves::default()),
                RaisedRoute::NAME => Answer::of(&TaskQuestions::default()),
                StandsRoute::NAME | DecisionsRoute::NAME => Answer::of(&None::<String>),
                _ => Answer::of(&Vec::<Item>::new()),
            },
        );
        way.member().hired(NAME);
        let rows = ["Menu", "Page"]
            .map(|row| format!("| {row}: its part | free (developer) | 5 | open |\n"));
        let head = "| task | owner | points | state |\n|---|---|---|---|\n";
        fs::write(way.plan(), head.to_owned() + &rows.concat())?;
        // The logs hold whole seconds: what is of the moment it began in counts as before it.
        let hour_ago = Timestamp::now() - SignedDuration::from_hours(1);
        way.begins(FIRST, hour_ago)?;
        Ok(way)
    }

    /// The member runs the empty `conversation` since `at`.
    fn begins(&self, conversation: &str, at: Timestamp) -> Outcome {
        self.staff(&Change::Began(Began {
            at: at.into(),
            session: SESSION.to_owned(),
            conversation: conversation.to_owned(),
            empty: true,
        }))
    }

    fn plan(&self) -> PathBuf {
        self.folder.root().join(&self.task).join("plan.md")
    }

    fn member(&self) -> Member<'_> {
        Member {
            home: self.home.path(),
            store: self.folder.root(),
            session: SESSION,
        }
    }

    /// Writes `change` into the staff's log.
    fn staff(&self, change: &Change) -> Outcome {
        let line = change.line()?;
        let store = self.folder.store();
        store.log(FOLDER, "staff", |_| Ok::<_, StoreError>(vec![line.clone()]))?;
        Ok(())
    }

    /// The member's own `body` in the task's log, now as its commands write there.
    fn writes(&self, body: impl Into<Body>) -> Outcome {
        self.folder.clock().set(Timestamp::now());
        self.folder
            .append(&self.task, &session(SESSION), body.into(), None)?;
        Ok(())
    }

    /// What `co take` of `row` prints in `conversation`.
    fn takes(&self, conversation: &str, row: &str) -> Outcome<String> {
        let ran = self
            .member()
            .co(conversation, &["take", &self.task, row], "");
        match ran.code {
            Some(0) => Ok(ran.out),
            _ => Err(ran.err.into()),
        }
    }

    /// The first conversation is given a review, as `co pr take` writes it down.
    fn reviews(&self) -> Outcome {
        let mut actions = self.known(FIRST)?;
        actions.push(REVIEW.parse()?);
        self.staff(&Change::Holds(Holds {
            at: Timestamp::now().into(),
            session: SESSION.to_owned(),
            conversation: FIRST.to_owned(),
            actions,
            begun: false,
            given: Vec::new(),
        }))
    }

    /// What `conversation` knows.
    fn known(&self, conversation: &str) -> Outcome<Vec<Action>> {
        let roster = Roster::of(self.folder.store())?;
        Ok(roster.known_to(SESSION, conversation).to_vec())
    }
}

/// It writes Menu and hands it in, judges somebody's request in the same conversation, and that knows Menu still as it comes
/// back. Page begins in an empty one, which is given Page alone. Breaks: end the conversation with a review; take Menu for a
/// next piece as it comes back; or work on Page over the memory of Menu.
#[test]
fn what_comes_back_finds_the_conversation_that_knows_it() -> Outcome {
    let way = Way::open()?;
    let work = |row: &str| format!("developer/work/{}/{row}", way.task);
    let known = |conversation: &str| -> Outcome<Vec<String>> {
        let known = way.known(conversation)?;
        Ok(known.iter().map(Action::to_string).collect())
    };

    let menu = way.takes(FIRST, "Menu")?;
    assert!(!menu.contains(ANEW), "{menu}");
    way.writes(linked(MENU))?;
    way.writes(PrRow {
        url: pull(MENU).into(),
        row: "Menu".to_owned(),
        beside: Vec::new(),
    })?;
    way.reviews()?;

    let back = way.takes(FIRST, "Menu")?;
    assert!(!back.contains(ANEW), "{back}");
    let first = [work("Menu"), REVIEW.to_owned()];
    assert_eq!(known(FIRST)?, first);

    let page = way.takes(FIRST, "Page")?;
    assert!(page.contains(ANEW), "{page}");
    let again = way.takes(FIRST, "Page")?;
    assert_eq!(
        known(FIRST)?,
        first,
        "taken again before the empty one: {again}"
    );
    way.begins(SECOND, Timestamp::now())?;
    let page = way.takes(SECOND, "Page")?;
    assert!(!page.contains(ANEW), "{page}");
    assert_eq!(known(FIRST)?, first);
    assert_eq!(known(SECOND)?, [work("Page")]);
    Ok(())
}
