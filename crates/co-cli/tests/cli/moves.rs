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
    PrSettled,
    PrState,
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
use co_messages::queue::Item;
use co_review::at_rest::{
    Moves,
    MovesRoute,
};
use co_store::{
    action::Action,
    log::LogRow as _,
    roster::{
        Began,
        Change,
        FOLDER,
        Holds,
        Roster,
    },
    store::StoreError,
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
/// The conversation that it runs.
const FIRST: &str = "claude-first";
/// The request of its first row.
const MENU: &str = "https://github.com/acme/shop/pull/41";
/// A request that it reviews, and the action of that.
const OTHERS: &str = "https://github.com/acme/shop/pull/42";
const REVIEW: &str = "developer/review/acme/shop#42";

/// What tells it that its next piece begins in an empty conversation.
const ANEW: &str = "which begins in an empty conversation";

/// The member at a task with three rows.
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
        stand_in.serve(|asked: Request<Option<IgnoredAny>>| {
            match asked.route == MovesRoute::NAME {
                true => Answer::of(&Moves::default()),
                false => Answer::of(&Vec::<Item>::new()),
            }
        });
        way.member().hired(NAME);
        let rows = ["Menu", "Page", "Sign"]
            .map(|row| format!("| {row}: its part | free (developer) | 5 | open |\n"));
        let head = "| task | owner | points | state |\n|---|---|---|---|\n";
        fs::write(way.plan(), head.to_owned() + &rows.concat())?;
        way.staff(&Change::Began(Began {
            at: "2026-12-22T08:01:00+00:00".parse()?,
            session: SESSION.to_owned(),
            conversation: FIRST.to_owned(),
            empty: true,
        }))?;
        Ok(way)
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

    /// The member's own `body` in the task's log.
    fn writes(&self, body: impl Into<Body>) -> Outcome {
        self.folder
            .append(&self.task, &session(SESSION), body.into(), None)?;
        Ok(())
    }

    /// What `co take` of `row` prints in the first conversation.
    fn takes(&self, row: &str) -> Outcome<String> {
        let ran = self.member().co(FIRST, &["take", &self.task, row], "");
        match ran.code {
            Some(0) => Ok(ran.out),
            _ => Err(ran.err.into()),
        }
    }

    /// The first conversation is given a review, as `co pr take` writes it down.
    fn reviews(&self) -> Outcome {
        let mut actions = self.known()?;
        actions.push(REVIEW.parse()?);
        self.staff(&Change::Holds(Holds {
            at: self.folder.store().now().into(),
            session: SESSION.to_owned(),
            conversation: FIRST.to_owned(),
            actions,
        }))
    }

    /// What the first conversation knows.
    fn known(&self) -> Outcome<Vec<Action>> {
        let roster = Roster::of(self.folder.store())?;
        Ok(roster.known_to(SESSION, FIRST).to_vec())
    }

    /// `row` ends in the plan, and its request `url` is merged.
    fn ends(&self, row: &str, url: &str) -> Outcome {
        let plan = fs::read_to_string(self.plan())?;
        let line = plan
            .lines()
            .find(|line| line.starts_with(&format!("| {row}:")))
            .ok_or("no such row")?;
        let ended = line.replace("| open |", "| done |");
        fs::write(self.plan(), plan.replace(line, &ended))?;
        self.merges(url)
    }

    fn merges(&self, url: &str) -> Outcome {
        self.writes(PrSettled {
            url: pull(url).into(),
            state: PrState::Merged,
        })
    }
}

/// It writes Menu and hands it in, judges somebody's request, and takes Page meanwhile: all in one conversation, which knows
/// Menu as that comes back. Sign begins in an empty one, since nothing before it can come back any more. Breaks: begin Page in
/// an empty one; forget the review; or keep the conversation past the end of all.
#[test]
fn what_may_come_back_finds_the_conversation_that_knows_it() -> Outcome {
    let way = Way::open()?;
    let work = |row: &str| format!("developer/work/{}/{row}", way.task);

    let menu = way.takes("Menu")?;
    assert!(!menu.contains(ANEW), "{menu}");
    way.writes(linked(MENU))?;
    way.writes(PrRow {
        url: pull(MENU).into(),
        row: "Menu".to_owned(),
        beside: Vec::new(),
    })?;

    way.writes(linked(OTHERS))?;
    way.reviews()?;

    let page = way.takes("Page")?;
    assert!(!page.contains(ANEW), "{page}");
    let known: Vec<String> = way.known()?.iter().map(Action::to_string).collect();
    assert_eq!(known, [work("Menu"), REVIEW.to_owned(), work("Page")]);

    let back = way.takes("Menu")?;
    assert!(!back.contains(ANEW), "{back}");

    way.ends("Menu", MENU)?;
    way.ends("Page", OTHERS)?;
    let sign = way.takes("Sign")?;
    assert!(sign.contains(ANEW), "{sign}");
    assert_eq!(way.known()?.len(), 3, "the empty one is given Sign");
    Ok(())
}
