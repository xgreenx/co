//! The way of one member between the pieces of its work, through its own commands: what it takes next, what comes back to it,
//! and in which conversation it goes on with each. No model, request or code stands behind it.

use std::{
    collections::BTreeMap,
    error::Error,
    ffi::OsString,
    fs,
    path::PathBuf,
    process::ExitCode,
};

use co_cli::{
    Company,
    Context,
};
use co_core::{
    Body,
    Build,
    Env,
    PrRow,
    daemon::{
        Request,
        Route as _,
    },
};
use co_fixtures::{
    clock::StoppedAt,
    tasks::{
        TaskFolder,
        linked,
        pull,
        session,
    },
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
    company::action,
    member::Member,
    ran::short_home,
    stand_in::{
        Answer,
        StandIn,
    },
    ten_rows::link_sample,
};

type Outcome<T = ()> = Result<T, Box<dyn Error>>;

/// The member and its session.
const NAME: &str = "dev-2";
const SESSION: &str = "local_dev-2";
/// The name of the conversation that its chat runs, whichever that is.
const CONVERSATION: &str = "claude-first";
/// The request of its first row.
const MENU: &str = "https://github.com/acme/shop/pull/41";
/// Its review of another's.
const REVIEW: &str = "developer/review/acme/shop#42";

/// What tells it that the chat goes on with the piece in another conversation.
const LEAVES: &str = "End your turn now";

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
        way.begins(hour_ago)?;
        Ok(way)
    }

    /// The chat runs an empty conversation since `at`.
    fn begins(&self, at: Timestamp) -> Outcome {
        self.staff(&Change::Began(Began {
            at: at.into(),
            session: SESSION.to_owned(),
            conversation: CONVERSATION.to_owned(),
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

    /// What `co take` of `row` prints at `at`, where the company exchanges the member's conversations.
    fn takes(&self, at: Timestamp, row: &str) -> Outcome<String> {
        let build = self.folder.suite().root().join("build");
        if !build.exists() {
            link_sample(&build);
            let set = build.join("exchange.toml");
            fs::remove_file(&set)?;
            fs::write(set, "for = \"all\"\nbegins = \"exchange-begins.jsonl\"\n")?;
        }
        let env = [
            ("CO_STORE", self.folder.root().as_os_str().to_owned()),
            ("HOME", self.home.path().as_os_str().to_owned()),
            ("CLAUDE_CODE_HOST_SESSION_ID", SESSION.into()),
            ("CLAUDE_CODE_SESSION_ID", CONVERSATION.into()),
        ];
        let env = env.map(|(name, value)| (OsString::from(name), value));
        let env = Env(BTreeMap::from(env));
        let mut out = Vec::new();
        let mut ctx = Context {
            company: Company::new(&env, Build::at(&build), StoppedAt(at)),
            out: &mut out,
        };
        let ran = ctx.run(action(&["take", &self.task, row]))?;
        assert_eq!(ran, ExitCode::SUCCESS);
        Ok(String::from_utf8(out)?)
    }

    /// The first conversation goes for the one of `row` at `at`, under the same name, as the daemon writes it down.
    fn exchanges(&self, at: Timestamp, row: &str) -> Outcome {
        self.begins(at)?;
        let action: Action = format!("developer/work/{}/{row}", self.task).parse()?;
        self.staff(&Change::Holds(Holds {
            at: at.into(),
            session: SESSION.to_owned(),
            conversation: CONVERSATION.to_owned(),
            actions: vec![action.clone()],
            begun: true,
            given: vec![action],
        }))
    }

    /// The first conversation is given a review, as `co pr take` writes it down.
    fn reviews(&self) -> Outcome {
        let mut actions = self.known()?;
        actions.push(REVIEW.parse()?);
        self.staff(&Change::Holds(Holds {
            at: Timestamp::now().into(),
            session: SESSION.to_owned(),
            conversation: CONVERSATION.to_owned(),
            actions,
            begun: false,
            given: Vec::new(),
        }))
    }

    /// What the conversation of the chat knows.
    fn known(&self) -> Outcome<Vec<Action>> {
        let roster = Roster::of(self.folder.store())?;
        Ok(roster.known_to(SESSION, CONVERSATION).to_vec())
    }
}

/// It writes Menu and hands it in, judges somebody's request in the same conversation, and that knows Menu still as it comes
/// back. Page goes on in another one, however often it is taken here. Breaks: leave the conversation after a review; take Menu for
/// a next piece as it comes back; or work on Page over the memory of Menu.
#[test]
fn what_comes_back_finds_the_conversation_that_knows_it() -> Outcome {
    let way = Way::open()?;
    let menu = way.takes(Timestamp::now(), "Menu")?;
    assert!(!menu.contains(LEAVES), "{menu}");
    way.writes(linked(MENU))?;
    way.writes(PrRow {
        url: pull(MENU).into(),
        row: "Menu".to_owned(),
        beside: Vec::new(),
    })?;
    way.reviews()?;

    let back = way.takes(Timestamp::now(), "Menu")?;
    assert!(!back.contains(LEAVES), "{back}");
    let known: [Action; 2] = [
        format!("developer/work/{}/Menu", way.task).parse()?,
        REVIEW.parse()?,
    ];
    assert_eq!(way.known()?, known);

    for _ in 0..2 {
        let page = way.takes(Timestamp::now(), "Page")?;
        assert!(page.contains(LEAVES), "{page}");
        assert_eq!(way.known()?, known);
    }
    Ok(())
}

/// Menu is in review, Page is taken, and Menu comes back while the chat runs the conversation of Page. Breaks: work on Menu over
/// the memory of Page, and have that pass for the conversation of Menu; or send the member away again once the conversation of its
/// row is there, which has the name of the one that it left.
#[test]
fn a_row_that_comes_back_past_the_next_one_brings_its_conversation() -> Outcome {
    let way = Way::open()?;
    let work = |row: &str| -> Outcome<[Action; 1]> {
        Ok([format!("developer/work/{}/{row}", way.task).parse()?])
    };
    way.takes(Timestamp::now(), "Menu")?;
    way.writes(linked(MENU))?;
    way.writes(PrRow {
        url: pull(MENU).into(),
        row: "Menu".to_owned(),
        beside: Vec::new(),
    })?;
    let page = way.takes(Timestamp::now(), "Page")?;
    assert!(page.contains(LEAVES), "{page}");
    let after = |minutes: i64| Timestamp::now() + SignedDuration::from_mins(minutes);
    way.exchanges(after(1), "Page")?;
    let page = way.takes(after(2), "Page")?;
    assert!(!page.contains(LEAVES), "{page}");

    for minutes in [2, 3] {
        let menu = way.takes(after(minutes), "Menu")?;
        assert!(menu.contains(LEAVES), "{menu}");
        assert_eq!(way.known()?, work("Page")?);
    }
    way.exchanges(after(4), "Menu")?;
    let menu = way.takes(after(5), "Menu")?;
    assert!(!menu.contains(LEAVES), "{menu}");
    assert_eq!(way.known()?, work("Menu")?);
    Ok(())
}
