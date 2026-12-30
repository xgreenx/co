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
/// What tells it that its row goes on in the stored one.
const BACK: &str = "which goes on in its own conversation";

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

    /// The same at `at`, where the company exchanges the member's conversations.
    fn takes_exchanged(&self, at: Timestamp, row: &str) -> Outcome<String> {
        self.exchanged(at, &["take", &self.task, row])
    }

    /// What the command of `words` prints at `at`, where the company exchanges the member's conversations.
    fn exchanged(&self, at: Timestamp, words: &[&str]) -> Outcome<String> {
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
            ("CLAUDE_CODE_SESSION_ID", FIRST.into()),
        ];
        let env = env.map(|(name, value)| (OsString::from(name), value));
        let env = Env(BTreeMap::from(env));
        let mut out = Vec::new();
        let mut ctx = Context {
            company: Company::new(&env, Build::at(&build), StoppedAt(at)),
            out: &mut out,
        };
        let ran = ctx.run(action(words))?;
        assert_eq!(ran, ExitCode::SUCCESS);
        Ok(String::from_utf8(out)?)
    }

    /// The first conversation goes for the one of `row` at `at`, under the same name, as the daemon writes it down.
    fn exchanges(&self, at: Timestamp, row: &str) -> Outcome {
        self.begins(FIRST, at)?;
        let action: Action = format!("developer/work/{}/{row}", self.task).parse()?;
        self.staff(&Change::Holds(Holds {
            at: at.into(),
            session: SESSION.to_owned(),
            conversation: FIRST.to_owned(),
            actions: vec![action.clone()],
            begun: true,
            given: vec![action],
        }))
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

/// Menu is in review, Page is taken, and Menu comes back while the chat runs the conversation of Page. Breaks: work on Menu over
/// the memory of Page, and have that pass for the conversation of Menu; or send the member away again once the conversation of its
/// row is there, which has the name of the one that it left. Or take a review while Page waits, whose conversation comes first then.
#[test]
fn a_row_that_comes_back_past_the_next_one_brings_its_conversation() -> Outcome {
    let way = Way::open()?;
    let work = |row: &str| -> Outcome<[Action; 1]> {
        Ok([format!("developer/work/{}/{row}", way.task).parse()?])
    };
    way.takes(FIRST, "Menu")?;
    way.writes(linked(MENU))?;
    way.writes(PrRow {
        url: pull(MENU).into(),
        row: "Menu".to_owned(),
        beside: Vec::new(),
    })?;
    let page = way.takes(FIRST, "Page")?;
    assert!(page.contains(ANEW), "{page}");
    let after = |minutes: i64| Timestamp::now() + SignedDuration::from_mins(minutes);
    let review = pull(MENU).to_string();
    let refused = way.exchanged(after(1), &["pr", "take", &review]);
    let refused = refused.expect_err("Page waits for its conversation");
    assert!(refused.to_string().contains("End your turn"), "{refused}");
    way.exchanges(after(1), "Page")?;
    let page = way.takes_exchanged(after(2), "Page")?;
    assert!(!page.contains(ANEW) && !page.contains(BACK), "{page}");

    for minutes in [2, 3] {
        let menu = way.takes_exchanged(after(minutes), "Menu")?;
        assert!(menu.contains(BACK), "{menu}");
        assert_eq!(way.known(FIRST)?, work("Page")?);
    }
    way.exchanges(after(4), "Menu")?;
    let menu = way.takes_exchanged(after(5), "Menu")?;
    assert!(!menu.contains(BACK) && !menu.contains(ANEW), "{menu}");
    assert_eq!(way.known(FIRST)?, work("Menu")?);
    Ok(())
}
